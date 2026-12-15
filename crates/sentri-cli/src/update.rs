//! `sentri update`: reinstall SENTRI the way it was installed.
//!
//! The plan (which commands, in which directory) is pure and tested; running
//! it only spawns those commands, in order, stopping at the first failure.
//! Configuration, database and cache are never touched: the installer and
//! `cargo install` only replace the binary.

use std::fmt;
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Result, bail};

use crate::doctor::{Facts, INSTALLER_URL, Method, REPO_URL};

/// One command of the plan.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Step {
    pub program: String,
    pub args: Vec<String>,
    /// Working directory (`None`: the current one).
    pub dir: Option<PathBuf>,
}

impl Step {
    fn new(program: &str, args: &[&str]) -> Self {
        Self {
            program: program.to_owned(),
            args: args.iter().map(|&a| a.to_owned()).collect(),
            dir: None,
        }
    }

    fn within(mut self, dir: &Path) -> Self {
        self.dir = Some(dir.to_path_buf());
        self
    }
}

impl fmt::Display for Step {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let Some(dir) = &self.dir {
            write!(f, "(in {}) ", dir.display())?;
        }
        f.write_str(&self.program)?;
        for a in &self.args {
            if a.contains(' ') {
                write!(f, " '{a}'")?;
            } else {
                write!(f, " {a}")?;
            }
        }
        Ok(())
    }
}

/// The commands that update this installation, or why it cannot be done
/// automatically. `pull`: fetch new commits before rebuilding a checkout.
pub fn plan(method: &Method, pull: bool) -> Result<Vec<Step>, String> {
    match method {
        Method::Installer(r) if r.method == "source" => {
            let dir = Path::new(&r.source);
            if !dir.join("install.sh").is_file() {
                return Err(format!(
                    "SENTRI was built from {}, which no longer holds install.sh. \
                     Clone the repository again and run ./install.sh there.",
                    r.source
                ));
            }
            let mut steps = Vec::new();
            if pull {
                steps.push(Step::new("git", &["pull", "--ff-only"]).within(dir));
            }
            steps.push(Step::new("./install.sh", &["--update"]).within(dir));
            Ok(steps)
        }
        Method::Installer(_) => Ok(vec![Step::new(
            "sh",
            &[
                "-c",
                &format!("curl -fsSL {INSTALLER_URL} | sh -s -- --update"),
            ],
        )]),
        Method::Cargo => Ok(vec![Step::new(
            "cargo",
            &[
                "install",
                "--locked",
                "--force",
                "--git",
                REPO_URL,
                "sentri-cli",
            ],
        )]),
        Method::Build => Err(
            "this binary runs from a build directory; update the checkout with \
             `git pull && cargo build --release --locked`"
                .to_owned(),
        ),
        Method::Unknown => Err(format!(
            "no installation record for this binary, so it is unclear how to replace it. \
             Install with `curl -fsSL {INSTALLER_URL} | sh` (then `sentri update` works), \
             or replace it the way you installed it."
        )),
    }
}

/// `sentri update [--check] [--no-pull]`.
pub fn run(config_path: &Path, check: bool, pull: bool) -> Result<()> {
    let facts = Facts::gather(config_path);
    let steps = match plan(&facts.method(), pull) {
        Ok(steps) => steps,
        Err(why) => bail!("cannot update automatically: {why}"),
    };
    println!("sentri {} at {}", facts.version, facts.exe.display());
    if check {
        println!("Update would run:");
        for s in &steps {
            println!("  {s}");
        }
        return Ok(());
    }
    for s in &steps {
        println!("\n> {s}");
        let mut cmd = Command::new(&s.program);
        cmd.args(&s.args);
        if let Some(dir) = &s.dir {
            cmd.current_dir(dir);
        }
        let status = cmd
            .status()
            .map_err(|e| anyhow::anyhow!("cannot run {}: {e}", s.program))?;
        if !status.success() {
            bail!("`{s}` failed ({status}); the installed binary was not changed by this step");
        }
    }
    println!("\nSENTRI updated. Configuration, database and cache were kept.");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::doctor::Receipt;

    fn source_install(dir: &Path) -> Method {
        Method::Installer(Receipt {
            method: "source".into(),
            source: dir.display().to_string(),
            ..Receipt::default()
        })
    }

    #[test]
    fn a_checkout_is_pulled_and_reinstalled_in_place() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("install.sh"), "").unwrap();
        let steps = plan(&source_install(dir.path()), true).unwrap();
        assert_eq!(steps.len(), 2);
        assert_eq!(steps[0].program, "git");
        assert_eq!(steps[0].args, ["pull", "--ff-only"]);
        assert_eq!(steps[1].program, "./install.sh");
        assert_eq!(steps[1].args, ["--update"]);
        assert!(steps.iter().all(|s| s.dir.as_deref() == Some(dir.path())));
        // Without pulling: only the rebuild.
        let steps = plan(&source_install(dir.path()), false).unwrap();
        assert_eq!(steps.len(), 1);
        assert_eq!(steps[0].program, "./install.sh");
    }

    #[test]
    fn a_missing_checkout_is_explained_instead_of_guessed() {
        let dir = tempfile::tempdir().unwrap();
        let err = plan(&source_install(&dir.path().join("gone")), true).unwrap_err();
        assert!(err.contains("no longer holds install.sh"), "{err}");
    }

    #[test]
    fn releases_and_cargo_installs_use_their_own_updater() {
        let release = Method::Installer(Receipt {
            method: "release".into(),
            ..Receipt::default()
        });
        let steps = plan(&release, true).unwrap();
        assert_eq!(steps[0].program, "sh");
        assert!(steps[0].args[1].ends_with("| sh -s -- --update"));
        let steps = plan(&Method::Cargo, true).unwrap();
        assert_eq!(
            steps[0].to_string(),
            format!("cargo install --locked --force --git {REPO_URL} sentri-cli")
        );
    }

    #[test]
    fn build_directories_and_unknown_binaries_are_not_replaced() {
        assert!(
            plan(&Method::Build, true)
                .unwrap_err()
                .contains("cargo build")
        );
        assert!(
            plan(&Method::Unknown, true)
                .unwrap_err()
                .contains("no installation record")
        );
    }

    #[test]
    fn steps_print_as_shell_commands() {
        let s = Step::new("sh", &["-c", "a | b"]).within(Path::new("/src"));
        assert_eq!(s.to_string(), "(in /src) sh -c 'a | b'");
    }
}
