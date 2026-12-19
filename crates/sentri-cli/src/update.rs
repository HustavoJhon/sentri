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

use crate::doctor::{Facts, Method, REPO_URL, Shell};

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
pub fn plan(method: &Method, pull: bool, shell: Shell) -> Result<Vec<Step>, String> {
    match method {
        Method::Installer(r) if r.method == "source" => {
            let dir = Path::new(&r.source);
            let installer = shell.installer();
            if !dir.join(installer).is_file() {
                return Err(format!(
                    "SENTRI was built from {}, which no longer holds {installer}. \
                     Clone the repository again and run the installer there.",
                    r.source
                ));
            }
            let mut steps = Vec::new();
            if pull {
                steps.push(Step::new("git", &["pull", "--ff-only"]).within(dir));
            }
            steps.push(
                match shell {
                    Shell::Posix => Step::new("./install.sh", &["--update"]),
                    Shell::PowerShell => powershell(&["-File", "install.ps1", "-Update"]),
                }
                .within(dir),
            );
            Ok(steps)
        }
        Method::Installer(_) => Ok(vec![match shell {
            Shell::Posix => Step::new("sh", &["-c", &shell.remote_installer("--update")]),
            // The installer leaves its result in $LASTEXITCODE when it is
            // not run from a file; pass it on as this process's exit code.
            Shell::PowerShell => powershell(&[
                "-Command",
                &format!("{}; exit $LASTEXITCODE", shell.remote_installer("-Update")),
            ]),
        }]),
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
             `git pull` and `cargo build --release --locked`"
                .to_owned(),
        ),
        Method::Unknown => Err(format!(
            "no installation record for this binary, so it is unclear how to replace it. \
             Install with `{}` (then `sentri update` works), \
             or replace it the way you installed it.",
            shell.remote_installer("")
        )),
    }
}

/// Windows `PowerShell` 5.1 (always present), without profile scripts and
/// allowed to run the downloaded installer for this one process.
fn powershell(args: &[&str]) -> Step {
    let mut all = vec!["-NoProfile", "-ExecutionPolicy", "Bypass"];
    all.extend_from_slice(args);
    Step::new("powershell", &all)
}

/// `sentri update [--check] [--no-pull]`.
pub fn run(config_path: &Path, check: bool, pull: bool) -> Result<()> {
    let facts = Facts::gather(config_path);
    let steps = match plan(&facts.method(), pull, facts.shell) {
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
        let steps = plan(&source_install(dir.path()), true, Shell::Posix).unwrap();
        assert_eq!(steps.len(), 2);
        assert_eq!(steps[0].program, "git");
        assert_eq!(steps[0].args, ["pull", "--ff-only"]);
        assert_eq!(steps[1].program, "./install.sh");
        assert_eq!(steps[1].args, ["--update"]);
        assert!(steps.iter().all(|s| s.dir.as_deref() == Some(dir.path())));
        // Without pulling: only the rebuild.
        let steps = plan(&source_install(dir.path()), false, Shell::Posix).unwrap();
        assert_eq!(steps.len(), 1);
        assert_eq!(steps[0].program, "./install.sh");
    }

    #[test]
    fn a_missing_checkout_is_explained_instead_of_guessed() {
        let dir = tempfile::tempdir().unwrap();
        let err = plan(
            &source_install(&dir.path().join("gone")),
            true,
            Shell::Posix,
        )
        .unwrap_err();
        assert!(err.contains("no longer holds install.sh"), "{err}");
    }

    #[test]
    fn releases_and_cargo_installs_use_their_own_updater() {
        let release = Method::Installer(Receipt {
            method: "release".into(),
            ..Receipt::default()
        });
        let steps = plan(&release, true, Shell::Posix).unwrap();
        assert_eq!(steps[0].program, "sh");
        assert!(steps[0].args[1].ends_with("| sh -s -- --update"));
        let steps = plan(&Method::Cargo, true, Shell::Posix).unwrap();
        assert_eq!(
            steps[0].to_string(),
            format!("cargo install --locked --force --git {REPO_URL} sentri-cli")
        );
    }

    #[test]
    fn build_directories_and_unknown_binaries_are_not_replaced() {
        assert!(
            plan(&Method::Build, true, Shell::Posix)
                .unwrap_err()
                .contains("cargo build")
        );
        assert!(
            plan(&Method::Unknown, true, Shell::Posix)
                .unwrap_err()
                .contains("no installation record")
        );
    }

    #[test]
    fn windows_updates_through_the_powershell_installer() {
        let release = Method::Installer(Receipt {
            method: "release".into(),
            ..Receipt::default()
        });
        let steps = plan(&release, true, Shell::PowerShell).unwrap();
        assert_eq!(steps[0].program, "powershell");
        assert_eq!(
            steps[0].args[..4],
            ["-NoProfile", "-ExecutionPolicy", "Bypass", "-Command"]
        );
        assert!(
            steps[0].args[4].ends_with(" -Update; exit $LASTEXITCODE"),
            "{:?}",
            steps[0]
        );

        let dir = tempfile::tempdir().unwrap();
        // A checkout without install.ps1 cannot be updated on Windows.
        std::fs::write(dir.path().join("install.sh"), "").unwrap();
        let err = plan(&source_install(dir.path()), true, Shell::PowerShell).unwrap_err();
        assert!(err.contains("install.ps1"), "{err}");
        std::fs::write(dir.path().join("install.ps1"), "").unwrap();
        let steps = plan(&source_install(dir.path()), false, Shell::PowerShell).unwrap();
        assert_eq!(steps.len(), 1);
        assert_eq!(steps[0].args[3..], ["-File", "install.ps1", "-Update"]);
        assert_eq!(steps[0].dir.as_deref(), Some(dir.path()));
    }

    #[test]
    fn steps_print_as_shell_commands() {
        let s = Step::new("sh", &["-c", "a | b"]).within(Path::new("/src"));
        assert_eq!(s.to_string(), "(in /src) sh -c 'a | b'");
    }
}
