//! Automatic updates of an installation built from a checkout
//! (`[updates] auto = true`).
//!
//! Opening the interface starts `sentri update --background` as a separate
//! process, so nothing waits for it: it fetches the branch the checkout is
//! on, fast-forwards, rebuilds when the installed commit is not the current
//! one, and cleans up. The new version is used from the next start. It never
//! asks for anything, never merges or discards local work, and a commit that
//! failed to build is not tried again.

use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use anyhow::{Context, Result};

use crate::clean::{self, Rules};
use crate::doctor::{Facts, Method, Shell};

fn state_file() -> PathBuf {
    sentri_app::paths::data_dir().join("update.state")
}

fn log_file() -> PathBuf {
    sentri_app::paths::data_dir().join("update.log")
}

/// What the last background run left for the next ones.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
struct State {
    /// To show once, when the interface closes.
    message: String,
    /// Commit that did not build.
    failed: String,
}

impl State {
    fn parse(text: &str) -> Self {
        let value = |key: &str| {
            text.lines()
                .find_map(|l| l.strip_prefix(key)?.strip_prefix('='))
                .unwrap_or_default()
                .to_owned()
        };
        Self {
            message: value("message"),
            failed: value("failed"),
        }
    }

    fn load() -> Self {
        Self::parse(&fs::read_to_string(state_file()).unwrap_or_default())
    }

    fn save(&self) {
        let text = format!(
            "message={}\nfailed={}\n",
            self.message.replace('\n', " "),
            self.failed
        );
        let _ = fs::write(state_file(), text);
    }
}

/// Starts a background run and returns at once.
pub fn start(config_path: &Path) {
    let Ok(exe) = std::env::current_exe() else {
        return;
    };
    let mut cmd = Command::new(exe);
    cmd.arg("--config")
        .arg(config_path)
        .args(["update", "--background"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    // Its own group: Ctrl-C or closing SENTRI does not stop a build halfway.
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut cmd, 0);
    if let Err(error) = cmd.spawn() {
        tracing::warn!(%error, "could not start the automatic update");
    }
}

/// The pending message, shown only once.
pub fn take_message() -> Option<String> {
    let mut state = State::load();
    if state.message.is_empty() {
        return None;
    }
    let message = std::mem::take(&mut state.message);
    state.save();
    Some(message)
}

/// `sentri update --background`.
pub fn background(config_path: &Path) -> Result<()> {
    let config = sentri_app::Config::load(config_path)?;
    let facts = Facts::gather(config_path);
    fs::create_dir_all(sentri_app::paths::data_dir())?;
    let lock = File::create(sentri_app::paths::data_dir().join("update.lock"))?;
    if lock.try_lock().is_err() {
        return Ok(()); // Another window is already on it.
    }
    let mut state = State::load();
    if let Method::Installer(r) = facts.method()
        && r.method == "source"
        && Path::new(&r.source).is_dir()
    {
        let outcome = update(Path::new(&r.source), &r.commit, &state.failed, |dir| {
            install(dir, facts.shell)
        });
        match outcome {
            Outcome::Current => {}
            Outcome::Updated(what) => {
                state.failed.clear();
                state.message = format!("SENTRI updated itself: {what}");
            }
            Outcome::Blocked(why) => {
                state.message = format!("SENTRI has a new version but did not update: {why}");
            }
            Outcome::Failed(commit) => {
                state.failed = commit;
                state.message = format!(
                    "The automatic update failed; this version still works. Details: {}",
                    log_file().display()
                );
            }
        }
        state.save();
    }
    clean::apply(&Rules::new(&facts, config.updates.max_build_gb), false);
    Ok(())
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Outcome {
    Current,
    /// Installed: commit and subject.
    Updated(String),
    Blocked(String),
    /// This commit did not build.
    Failed(String),
}

/// Runs git without ever asking for a password or passphrase.
fn git(dir: &Path, args: &[&str]) -> Result<String> {
    let out = Command::new("git")
        .args([
            "-c",
            "http.lowSpeedLimit=1000",
            "-c",
            "http.lowSpeedTime=15",
        ])
        .args(args)
        .current_dir(dir)
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_SSH_COMMAND", "ssh -oBatchMode=yes -oConnectTimeout=10")
        .stdin(Stdio::null())
        .output()
        .context("cannot run git")?;
    if !out.status.success() {
        anyhow::bail!("{}", String::from_utf8_lossy(&out.stderr).trim());
    }
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_owned())
}

/// GitHub addresses over SSH as HTTPS: reading a public repository then
/// needs no key.
fn readable_url(url: &str) -> String {
    url.strip_prefix("git@github.com:")
        .or_else(|| url.strip_prefix("ssh://git@github.com/"))
        .map_or_else(
            || url.to_owned(),
            |path| format!("https://github.com/{path}"),
        )
}

/// Brings the checkout up to date and installs it when `installed` is not
/// its current commit.
fn update(
    dir: &Path,
    installed: &str,
    failed: &str,
    install: impl FnOnce(&Path) -> bool,
) -> Outcome {
    // No branch (detached) or no network: only what is already here counts.
    let fetched = git(dir, &["symbolic-ref", "--short", "HEAD"])
        .and_then(|branch| {
            let url = readable_url(&git(dir, &["remote", "get-url", "origin"])?);
            git(dir, &["fetch", "--quiet", &url, &branch])
        })
        .inspect_err(|error| tracing::warn!(%error, "could not look for updates"))
        .is_ok();
    let behind =
        fetched && git(dir, &["rev-list", "--count", "HEAD..FETCH_HEAD"]).is_ok_and(|n| n != "0");
    let Ok(mut head) = git(dir, &["rev-parse", "HEAD"]) else {
        return Outcome::Current;
    };
    // Installations from before the commit was recorded wait for a new one.
    let stale = !installed.is_empty() && installed != head;
    if !behind && !stale {
        return Outcome::Current;
    }
    let clean = git(dir, &["status", "--porcelain", "--untracked-files=no"])
        .is_ok_and(|changes| changes.is_empty());
    if !clean {
        return Outcome::Blocked(format!("{} has uncommitted changes", dir.display()));
    }
    if behind {
        if git(dir, &["merge", "--ff-only", "--quiet", "FETCH_HEAD"]).is_err() {
            return Outcome::Blocked(format!(
                "{} has commits that are not on GitHub and the other way round; merge them",
                dir.display()
            ));
        }
        head = git(dir, &["rev-parse", "HEAD"]).unwrap_or(head);
    }
    if head == failed || head == installed {
        return Outcome::Current;
    }
    if !install(dir) {
        return Outcome::Failed(head);
    }
    Outcome::Updated(git(dir, &["log", "-1", "--format=%h %s"]).unwrap_or(head))
}

/// Runs the checkout's installer with low priority; its output goes to the
/// update log.
fn install(dir: &Path, shell: Shell) -> bool {
    let mut cmd = match shell {
        Shell::Posix => {
            let mut cmd = Command::new("nice");
            cmd.args(["-n", "15", "./install.sh", "--update", "--quiet"])
                .args(["--no-animation", "--no-modify-path"]);
            cmd
        }
        Shell::PowerShell => {
            let mut cmd = Command::new("powershell");
            cmd.args(["-NoProfile", "-ExecutionPolicy", "Bypass"])
                .args(["-File", "install.ps1", "-Update"]);
            cmd
        }
    };
    let Ok(log) = File::create(log_file()) else {
        return false;
    };
    let Ok(errors) = log.try_clone() else {
        return false;
    };
    cmd.current_dir(dir)
        .stdin(Stdio::null())
        .stdout(log)
        .stderr(errors)
        .status()
        .is_ok_and(|s| s.success())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(dir: &Path, args: &[&str]) -> String {
        let mut all = vec!["-c", "user.name=t", "-c", "user.email=t@example.com"];
        all.extend_from_slice(args);
        git(dir, &all).unwrap()
    }

    fn commit(dir: &Path, text: &str) -> String {
        fs::write(dir.join("file"), text).unwrap();
        run(dir, &["add", "file"]);
        run(dir, &["commit", "-qm", text]);
        run(dir, &["rev-parse", "HEAD"])
    }

    /// A published repository and the checkout SENTRI was installed from.
    fn repositories(root: &Path) -> (PathBuf, PathBuf, String) {
        let (origin, checkout) = (root.join("origin"), root.join("checkout"));
        fs::create_dir(&origin).unwrap();
        run(&origin, &["init", "-q", "-b", "dev"]);
        let first = commit(&origin, "one");
        run(root, &["clone", "-q", "origin", "checkout"]);
        (origin, checkout, first)
    }

    #[test]
    fn new_commits_are_pulled_and_installed_once() {
        let tmp = tempfile::tempdir().unwrap();
        let (origin, checkout, first) = repositories(tmp.path());
        let never = |_: &Path| -> bool { panic!("nothing to install") };
        assert_eq!(update(&checkout, &first, "", never), Outcome::Current);
        assert_eq!(update(&checkout, "", "", never), Outcome::Current);

        let second = commit(&origin, "two");
        let done = update(&checkout, &first, "", |_| true);
        assert!(
            matches!(&done, Outcome::Updated(w) if w.ends_with(" two")),
            "{done:?}"
        );
        assert_eq!(fs::read_to_string(checkout.join("file")).unwrap(), "two");
        assert_eq!(update(&checkout, &second, "", never), Outcome::Current);
    }

    #[test]
    fn a_commit_that_does_not_build_is_not_retried() {
        let tmp = tempfile::tempdir().unwrap();
        let (origin, checkout, first) = repositories(tmp.path());
        let broken = commit(&origin, "broken");
        assert_eq!(
            update(&checkout, &first, "", |_| false),
            Outcome::Failed(broken.clone())
        );
        let never = |_: &Path| -> bool { panic!("already failed") };
        assert_eq!(update(&checkout, &first, &broken, never), Outcome::Current);
        commit(&origin, "fixed");
        assert!(matches!(
            update(&checkout, &first, &broken, |_| true),
            Outcome::Updated(_)
        ));
    }

    #[test]
    fn local_work_is_never_touched() {
        let tmp = tempfile::tempdir().unwrap();
        let (origin, checkout, first) = repositories(tmp.path());
        let never = |_: &Path| -> bool { panic!("must not install") };
        commit(&origin, "two");
        fs::write(checkout.join("file"), "my edit").unwrap();
        assert!(matches!(
            update(&checkout, &first, "", never),
            Outcome::Blocked(_)
        ));
        assert_eq!(
            fs::read_to_string(checkout.join("file")).unwrap(),
            "my edit"
        );

        let mine = commit(&checkout, "mine");
        assert!(matches!(
            update(&checkout, &first, "", never),
            Outcome::Blocked(_)
        ));
        assert_eq!(run(&checkout, &["rev-parse", "HEAD"]), mine);
    }

    #[test]
    fn local_commits_are_installed_even_offline() {
        let tmp = tempfile::tempdir().unwrap();
        let (origin, checkout, first) = repositories(tmp.path());
        fs::remove_dir_all(origin).unwrap();
        commit(&checkout, "local");
        assert!(matches!(
            update(&checkout, &first, "", |_| true),
            Outcome::Updated(_)
        ));
    }

    #[test]
    fn reads_public_repositories_without_a_key() {
        for url in ["git@github.com:a/b.git", "ssh://git@github.com/a/b.git"] {
            assert_eq!(readable_url(url), "https://github.com/a/b.git");
        }
        assert_eq!(readable_url("/srv/b.git"), "/srv/b.git");
    }

    #[test]
    fn state_round_trips() {
        let state = State::parse("message=a=b\nfailed=abc\n");
        assert_eq!(
            (state.message.as_str(), state.failed.as_str()),
            ("a=b", "abc")
        );
        assert_eq!(State::parse(""), State::default());
    }
}
