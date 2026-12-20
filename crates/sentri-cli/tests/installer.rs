//! Tests for `install.sh`, run against throwaway home directories.
//!
//! Every test gets its own HOME, TMPDIR and a hermetic PATH holding only the
//! tools the installer needs, so the real home, shell files and Rust
//! toolchain are never touched. "Published releases" are directories served
//! through `file://` URLs: no network is used.

#![cfg(unix)]

use std::fmt::Write as _;
use std::fs;
use std::io::{BufRead, BufReader};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

use sha2::{Digest, Sha256};
use tempfile::TempDir;

const TOOLS: &[&str] = &[
    "uname",
    "tar",
    "gzip",
    "mktemp",
    "curl",
    "sha256sum",
    "awk",
    "sed",
    "grep",
    "cut",
    "cp",
    "mv",
    "rm",
    "mkdir",
    "chmod",
    "dirname",
    "date",
    "find",
    "head",
    "cat",
    "tr",
    "du",
    "sleep",
    "env",
    "timeout",
    "stty",
    "setsid",
];

const LINUX_X64: &str = "x86_64-unknown-linux-gnu";

/// A fake `sentri` that answers `--version` and `--help`.
fn fake_binary(version: &str) -> String {
    format!(
        "#!{}\ncase \"$1\" in\n  --version) echo \"sentri {version}\" ;;\n  \
         --help) echo usage ;;\nesac\n",
        posix_sh().display()
    )
}

/// A POSIX shell: `/bin/sh`, or the first `sh` on PATH where there is no
/// `/bin` (Termux keeps it in `$PREFIX/bin`).
fn posix_sh() -> PathBuf {
    let bin_sh = PathBuf::from("/bin/sh");
    if bin_sh.is_file() {
        bin_sh
    } else {
        which("sh").expect("a POSIX sh on PATH")
    }
}

fn installer() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../install.sh")
}

fn which(name: &str) -> Option<PathBuf> {
    std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default())
        .chain([PathBuf::from("/usr/bin"), PathBuf::from("/bin")])
        .map(|d| d.join(name))
        .find(|p| p.is_file())
}

/// Writes an executable script. A `#!/bin/sh` line points at this system's
/// sh, so the scripts also run where `/bin` does not exist (Termux).
fn write_exec(path: &Path, body: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    let body = match body.strip_prefix("#!/bin/sh\n") {
        Some(rest) => format!("#!{}\n{rest}", posix_sh().display()),
        None => body.to_owned(),
    };
    fs::write(path, body).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
}

fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .fold(String::new(), |mut s, b| {
            let _ = write!(s, "{b:02x}");
            s
        })
}

struct Sandbox {
    _root: TempDir,
    home: PathBuf,
    tools: PathBuf,
    releases: PathBuf,
    tmp: PathBuf,
    path_extra: Vec<PathBuf>,
}

impl Sandbox {
    fn new() -> Self {
        let root = tempfile::tempdir().unwrap();
        let home = root.path().join("home");
        let tools = root.path().join("tools");
        let releases = root.path().join("releases");
        let tmp = root.path().join("tmp");
        for d in [&home, &tools, &releases, &tmp] {
            fs::create_dir_all(d).unwrap();
        }
        let sandbox = Self {
            _root: root,
            home,
            tools,
            releases,
            tmp,
            path_extra: Vec::new(),
        };
        for tool in TOOLS {
            sandbox.add_tool(tool);
        }
        sandbox
    }

    /// Makes a system tool available on the hermetic PATH.
    fn add_tool(&self, name: &str) {
        if let Some(real) = which(name) {
            let _ = std::os::unix::fs::symlink(real, self.tools.join(name));
        }
    }

    fn bin_dir(&self) -> PathBuf {
        self.home.join(".local/bin")
    }

    fn installed(&self) -> PathBuf {
        self.bin_dir().join("sentri")
    }

    fn read(&self, rel: &str) -> String {
        fs::read_to_string(self.home.join(rel)).unwrap_or_default()
    }

    /// Publishes a release archive for `target` under `latest`.
    fn publish(&self, target: &str, binary: &str) {
        self.publish_at("latest/download", target, binary);
    }

    fn publish_at(&self, dir: &str, target: &str, binary: &str) {
        let out = self.releases.join(dir);
        let stage = self.tmp.join(format!("stage-{target}"));
        let name = format!("sentri-{target}");
        write_exec(&stage.join(&name).join("sentri"), binary);
        fs::create_dir_all(&out).unwrap();
        let archive = out.join(format!("{name}.tar.gz"));
        let status = Command::new("tar")
            .arg("-C")
            .arg(&stage)
            .arg("-czf")
            .arg(&archive)
            .arg(&name)
            .status()
            .unwrap();
        assert!(status.success());
        let sum = sha256_hex(&fs::read(&archive).unwrap());
        let sums = out.join("SHA256SUMS");
        let mut text = fs::read_to_string(&sums).unwrap_or_default();
        let _ = writeln!(text, "{sum}  {name}.tar.gz");
        fs::write(sums, text).unwrap();
    }

    fn command(&self, args: &[&str]) -> Command {
        let mut path = vec![self.tools.clone()];
        path.extend(self.path_extra.iter().cloned());
        let mut cmd = Command::new(posix_sh());
        cmd.arg(installer())
            .args(args)
            .env_clear()
            .env("HOME", &self.home)
            .env("PATH", std::env::join_paths(path).unwrap())
            .env("TMPDIR", &self.tmp)
            .env("SHELL", "/bin/bash")
            .env("TERM", "xterm-256color")
            .env("LANG", "C.UTF-8")
            .env("SENTRI_INSTALL_UNAME_S", "Linux")
            .env("SENTRI_INSTALL_UNAME_M", "x86_64")
            .env("SENTRI_INSTALL_LIBC", "gnu")
            .env(
                "SENTRI_INSTALL_RELEASES_URL",
                format!("file://{}", self.releases.display()),
            )
            .env("SENTRI_INSTALL_FRAME_MS", "0")
            // No terminal to ask in, unless a test provides the answers.
            .env("SENTRI_INSTALL_TTY", self.tmp.join("no-terminal"))
            .stdin(Stdio::null());
        cmd
    }

    fn run_with(&self, args: &[&str], envs: &[(&str, &str)]) -> Run {
        let mut cmd = self.command(args);
        for (k, v) in envs {
            cmd.env(k, v);
        }
        Run(cmd.output().unwrap())
    }

    fn run(&self, args: &[&str]) -> Run {
        self.run_with(args, &[])
    }

    /// Files left in TMPDIR (the installer must clean up after itself).
    fn tmp_leftovers(&self) -> Vec<String> {
        fs::read_dir(&self.tmp)
            .unwrap()
            .filter_map(|e| {
                let name = e.unwrap().file_name().to_string_lossy().into_owned();
                (!name.starts_with("stage-")).then_some(name)
            })
            .collect()
    }
}

struct Run(Output);

impl Run {
    fn code(&self) -> i32 {
        self.0.status.code().unwrap_or(-1)
    }
    fn stdout(&self) -> String {
        String::from_utf8_lossy(&self.0.stdout).into_owned()
    }
    fn stderr(&self) -> String {
        String::from_utf8_lossy(&self.0.stderr).into_owned()
    }
    fn all(&self) -> String {
        format!("{}{}", self.stdout(), self.stderr())
    }
    #[track_caller]
    fn ok(&self) -> &Self {
        assert_eq!(self.code(), 0, "installer failed:\n{}", self.all());
        self
    }
}

fn count(haystack: &str, needle: &str) -> usize {
    haystack.matches(needle).count()
}

// ------------------------------------------------------------ platforms

#[test]
fn picks_the_published_build_for_each_os_and_architecture() {
    for (s, m, target) in [
        ("Linux", "x86_64", "x86_64-unknown-linux-gnu"),
        ("Linux", "amd64", "x86_64-unknown-linux-gnu"),
        ("Linux", "aarch64", "aarch64-unknown-linux-gnu"),
        ("Darwin", "arm64", "aarch64-apple-darwin"),
        ("Darwin", "x86_64", "x86_64-apple-darwin"),
    ] {
        let sb = Sandbox::new();
        // Only this target is published: any other choice fails to download.
        sb.publish(target, &fake_binary("1.2.3"));
        let run = sb.run_with(
            &["--method", "release"],
            &[("SENTRI_INSTALL_UNAME_S", s), ("SENTRI_INSTALL_UNAME_M", m)],
        );
        run.ok();
        assert!(run.stdout().contains(target), "{s}/{m}: {}", run.stdout());
        assert!(sb.installed().is_file());
    }
}

/// Termux: a Linux kernel, but Android's libc. Its `$PREFIX/bin` is on PATH
/// already, so no shell file is touched.
#[test]
fn termux_installs_the_android_build_into_prefix_bin() {
    for (m, target) in [
        ("aarch64", "aarch64-linux-android"),
        ("x86_64", "x86_64-linux-android"),
    ] {
        let mut sb = Sandbox::new();
        let prefix = sb.home.join("../usr");
        fs::create_dir_all(prefix.join("bin")).unwrap();
        sb.path_extra.push(prefix.join("bin"));
        sb.publish(target, &fake_binary("1.2.3"));
        let prefix_s = prefix.to_str().unwrap();
        let envs = [
            ("SENTRI_INSTALL_UNAME_M", m),
            ("SENTRI_INSTALL_UNAME_O", "Android"),
            ("PREFIX", prefix_s),
        ];
        let run = sb.run_with(&["--method", "release"], &envs);
        run.ok();
        let out = run.stdout();
        assert!(out.contains(target), "{out}");
        assert!(out.contains("(Termux)"), "{out}");
        assert!(prefix.join("bin/sentri").is_file());
        assert!(!sb.installed().exists(), "not in ~/.local/bin");
        assert!(out.contains("already on PATH"), "{out}");
        assert_eq!(sb.read(".bashrc"), "");
        // Missing Termux packages are named, not fatal.
        assert!(out.contains("pkg install ca-certificates"), "{out}");
        assert!(out.contains("pkg install termux-tools"), "{out}");

        // Updating reuses $PREFIX/bin; uninstalling finds it there.
        sb.run_with(&["--update"], &envs).ok();
        assert!(prefix.join("bin/sentri").is_file());
        sb.run_with(&["--uninstall"], &envs).ok();
        assert!(!prefix.join("bin/sentri").exists());
    }
}

#[test]
fn termux_hints_use_pkg() {
    let sb = Sandbox::new();
    let prefix = sb.home.join("../usr");
    fs::create_dir_all(prefix.join("etc/tls")).unwrap();
    fs::write(prefix.join("etc/tls/cert.pem"), "certs").unwrap();
    // A Termux without a published build and without Rust.
    let run = sb.run_with(
        &["--method", "source"],
        &[
            ("SENTRI_INSTALL_UNAME_M", "armv7l"),
            ("SENTRI_INSTALL_UNAME_O", "Android"),
            ("PREFIX", prefix.to_str().unwrap()),
        ],
    );
    assert_ne!(run.code(), 0);
    let all = run.all();
    assert!(all.contains("pkg install rust"), "{all}");
    assert!(!all.contains("pkg install ca-certificates"), "{all}");
    assert!(!all.contains("sudo"), "{all}");
}

#[test]
fn unsupported_platforms_get_no_download_and_a_clear_error() {
    for (s, m, libc) in [
        ("FreeBSD", "amd64", "gnu"),
        ("Linux", "riscv64", "gnu"),
        ("Linux", "x86_64", "musl"),
    ] {
        let sb = Sandbox::new();
        sb.publish(LINUX_X64, &fake_binary("1.0.0"));
        let run = sb.run_with(
            &["--method", "release"],
            &[
                ("SENTRI_INSTALL_UNAME_S", s),
                ("SENTRI_INSTALL_UNAME_M", m),
                ("SENTRI_INSTALL_LIBC", libc),
            ],
        );
        assert_eq!(run.code(), 3, "{s}/{m}/{libc}: {}", run.all());
        assert!(run.stderr().contains("No published build"));
        assert!(run.stderr().contains("--method source"));
        assert!(!sb.installed().exists());
    }
}

#[test]
fn installs_a_specific_tag() {
    let sb = Sandbox::new();
    sb.publish(LINUX_X64, &fake_binary("2.0.0"));
    sb.publish_at("download/v1.5.0", LINUX_X64, &fake_binary("1.5.0"));
    sb.run(&["--method", "release", "--tag", "1.5.0"]).ok();
    let out = Command::new(sb.installed())
        .arg("--version")
        .output()
        .unwrap();
    assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "sentri 1.5.0");
}

// ---------------------------------------------------------------- shells

#[test]
fn bash_gets_bashrc_and_the_login_profile() {
    let sb = Sandbox::new();
    sb.publish(LINUX_X64, &fake_binary("1.0.0"));
    let run = sb.run(&["--modify-path"]);
    run.ok();
    assert_eq!(count(&sb.read(".bashrc"), "# >>> sentri PATH >>>"), 1);
    assert_eq!(count(&sb.read(".profile"), "# >>> sentri PATH >>>"), 1);
    assert!(
        sb.read(".bashrc")
            .contains(r#"export PATH="$HOME/.local/bin:$PATH""#)
    );
    // It never claims a source of ~/.bashrc fixes the current terminal.
    assert!(!run.stdout().contains("source ~/.bashrc"));
    assert!(
        run.stdout()
            .contains(r#"export PATH="$HOME/.local/bin:$PATH""#)
    );
}

#[test]
fn bash_login_file_respects_an_existing_bash_profile() {
    let sb = Sandbox::new();
    sb.publish(LINUX_X64, &fake_binary("1.0.0"));
    fs::write(
        sb.home.join(".bash_profile"),
        "[ -f ~/.bashrc ] && . ~/.bashrc\n",
    )
    .unwrap();
    sb.run(&["--modify-path"]).ok();
    assert!(sb.read(".bash_profile").contains("# >>> sentri PATH >>>"));
    assert!(
        !sb.home.join(".profile").exists(),
        "bash ignores .profile when .bash_profile exists"
    );
}

#[test]
fn zsh_gets_zshrc_and_honours_zdotdir() {
    let sb = Sandbox::new();
    sb.publish(LINUX_X64, &fake_binary("1.0.0"));
    sb.run_with(&["--modify-path"], &[("SHELL", "/usr/bin/zsh")])
        .ok();
    assert!(sb.read(".zshrc").contains("# >>> sentri PATH >>>"));
    assert!(!sb.home.join(".bashrc").exists());

    let sb = Sandbox::new();
    sb.publish(LINUX_X64, &fake_binary("1.0.0"));
    let zdot = sb.home.join("zdot");
    sb.run_with(
        &["--modify-path"],
        &[("SHELL", "/bin/zsh"), ("ZDOTDIR", zdot.to_str().unwrap())],
    )
    .ok();
    assert!(
        fs::read_to_string(zdot.join(".zshrc"))
            .unwrap()
            .contains("sentri PATH")
    );
    assert!(!sb.home.join(".zshrc").exists());
}

#[test]
fn fish_gets_its_own_conf_d_snippet() {
    let sb = Sandbox::new();
    sb.publish(LINUX_X64, &fake_binary("1.0.0"));
    let run = sb.run_with(&["--modify-path"], &[("SHELL", "/usr/bin/fish")]);
    run.ok();
    let snippet = sb.read(".config/fish/conf.d/sentri.fish");
    assert!(
        snippet.contains(r#"set -gx PATH "$HOME/.local/bin" $PATH"#),
        "{snippet}"
    );
    assert!(!snippet.contains("export"));
    assert!(run.stdout().contains("fish_add_path"));
    assert!(!sb.home.join(".bashrc").exists());
}

#[test]
fn unknown_shells_are_told_what_to_add_and_nothing_is_written() {
    let sb = Sandbox::new();
    sb.publish(LINUX_X64, &fake_binary("1.0.0"));
    let run = sb.run_with(&[], &[("SHELL", "/bin/tcsh")]);
    run.ok();
    assert!(run.stdout().contains("tcsh"));
    assert!(run.stdout().contains("export PATH="));
    let entries: Vec<_> = fs::read_dir(&sb.home)
        .unwrap()
        .map(|e| e.unwrap().file_name())
        .collect();
    assert_eq!(
        entries,
        [".local"],
        "only ~/.local should exist: {entries:?}"
    );
}

#[test]
fn a_new_bash_session_is_checked_for_the_path() {
    let sb = Sandbox::new();
    sb.add_tool("bash");
    sb.publish(LINUX_X64, &fake_binary("1.0.0"));
    let run = sb.run(&["--modify-path"]);
    run.ok();
    if which("setsid").is_none() {
        // macOS has no setsid: with a terminal around, a shell cannot be
        // started safely, so the installer asks for a new terminal instead.
        let out = run.stdout();
        assert!(
            out.contains("Open a new terminal and run: sentri --version")
                || out.contains("a new bash session finds ~/.local/bin"),
            "{out}"
        );
        return;
    }
    assert!(
        run.stdout()
            .contains("a new bash session finds ~/.local/bin"),
        "{}",
        run.stdout()
    );
}

// ------------------------------------------------------------------ PATH

#[test]
fn nothing_is_edited_when_the_directory_is_already_on_path() {
    let mut sb = Sandbox::new();
    sb.path_extra.push(sb.bin_dir());
    sb.publish(LINUX_X64, &fake_binary("1.0.0"));
    let run = sb.run(&[]);
    run.ok();
    assert!(run.stdout().contains("already on PATH"));
    assert!(!sb.home.join(".bashrc").exists());
    assert!(!sb.home.join(".profile").exists());
    assert!(!run.stdout().contains("open a new"));
}

#[test]
fn running_twice_adds_the_lines_once() {
    let sb = Sandbox::new();
    sb.publish(LINUX_X64, &fake_binary("1.0.0"));
    sb.run(&["--modify-path"]).ok();
    let run = sb.run(&["--modify-path"]);
    run.ok();
    assert_eq!(count(&sb.read(".bashrc"), "# >>> sentri PATH >>>"), 1);
    assert_eq!(count(&sb.read(".profile"), "# >>> sentri PATH >>>"), 1);
    assert!(run.stdout().contains("already adds"));
    let backups = fs::read_dir(&sb.home)
        .unwrap()
        .filter(|e| {
            e.as_ref()
                .unwrap()
                .file_name()
                .to_string_lossy()
                .contains("sentri-backup")
        })
        .count();
    assert_eq!(
        backups, 0,
        "new files need no backup and a second run changes nothing"
    );
}

#[test]
fn a_users_own_path_line_is_respected() {
    let sb = Sandbox::new();
    sb.publish(LINUX_X64, &fake_binary("1.0.0"));
    let mine = "export PATH=\"$HOME/.local/bin:$PATH\"\n";
    fs::write(sb.home.join(".bashrc"), mine).unwrap();
    fs::write(sb.home.join(".profile"), "PATH=~/.local/bin:$PATH\n").unwrap();
    sb.run(&[]).ok();
    assert_eq!(sb.read(".bashrc"), mine);
    assert_eq!(sb.read(".profile"), "PATH=~/.local/bin:$PATH\n");
}

#[test]
fn existing_startup_files_are_backed_up_and_kept() {
    let sb = Sandbox::new();
    sb.publish(LINUX_X64, &fake_binary("1.0.0"));
    let original = "# my settings\nalias ll='ls -l'\n";
    fs::write(sb.home.join(".bashrc"), original).unwrap();
    sb.run(&["--modify-path"]).ok();
    let now = sb.read(".bashrc");
    assert!(now.starts_with(original), "{now}");
    let backup = fs::read_dir(&sb.home)
        .unwrap()
        .map(|e| e.unwrap().path())
        .find(|p| p.to_string_lossy().contains(".bashrc.sentri-backup-"))
        .expect("a backup of .bashrc");
    assert_eq!(fs::read_to_string(backup).unwrap(), original);
}

#[test]
fn no_modify_path_prints_instructions_only() {
    let sb = Sandbox::new();
    sb.publish(LINUX_X64, &fake_binary("1.0.0"));
    let run = sb.run(&["--no-modify-path"]);
    run.ok();
    assert!(!sb.home.join(".bashrc").exists());
    assert!(run.stdout().contains("# >>> sentri PATH >>>"));
}

// --------------------------------------------------------------- output

#[test]
fn piped_output_has_no_escape_sequences() {
    let sb = Sandbox::new();
    sb.publish(LINUX_X64, &fake_binary("1.0.0"));
    let run = sb.run(&[]);
    run.ok();
    assert!(!run.all().contains('\u{1b}'), "{:?}", run.all());
    assert!(run.stdout().contains("S E N T R I"));
}

#[test]
fn a_terminal_gets_colour_and_the_animation() {
    let sb = Sandbox::new();
    sb.publish(LINUX_X64, &fake_binary("1.0.0"));
    let run = sb.run_with(
        &[],
        &[
            ("SENTRI_INSTALL_FORCE_TTY", "1"),
            ("COLUMNS", "100"),
            ("COLORTERM", "truecolor"),
        ],
    );
    run.ok();
    let out = run.stdout();
    assert!(out.contains("\u{1b}[38;2;"), "truecolor Gruvbox");
    assert!(
        out.contains("\u{1b}[?25l"),
        "the cursor is hidden for the animation"
    );
    assert!(out.contains("\u{1b}[?25h"), "and shown again");
    assert!(out.contains("observer ward"));
}

#[test]
fn no_color_disables_colour_and_animation() {
    let sb = Sandbox::new();
    sb.publish(LINUX_X64, &fake_binary("1.0.0"));
    let run = sb.run_with(
        &[],
        &[
            ("SENTRI_INSTALL_FORCE_TTY", "1"),
            ("COLUMNS", "100"),
            ("NO_COLOR", "1"),
        ],
    );
    run.ok();
    assert!(!run.all().contains('\u{1b}'));
}

#[test]
fn ci_and_no_animation_keep_colour_but_skip_the_animation() {
    for (args, envs) in [
        (vec![], vec![("CI", "true")]),
        (vec!["--no-animation"], vec![]),
        (vec![], vec![("SENTRI_NO_ANIMATION", "1")]),
    ] {
        let sb = Sandbox::new();
        sb.publish(LINUX_X64, &fake_binary("1.0.0"));
        let mut envs = envs;
        envs.extend([("SENTRI_INSTALL_FORCE_TTY", "1"), ("COLUMNS", "100")]);
        let run = sb.run_with(&args, &envs);
        run.ok();
        assert!(run.stdout().contains('\u{1b}'), "colour stays");
        assert!(!run.stdout().contains("\u{1b}[?25l"), "{args:?} {envs:?}");
    }
}

#[test]
fn quiet_mode_prints_only_the_result() {
    let sb = Sandbox::new();
    sb.publish(LINUX_X64, &fake_binary("1.0.0"));
    let run = sb.run(&["--quiet", "--modify-path"]);
    run.ok();
    let out = run.stdout();
    assert!(!out.contains("System check"), "{out}");
    assert!(out.contains("sentri 1.0.0 installed at"));
    assert!(out.lines().count() <= 3, "{out}");
}

// ------------------------------------------------------------- failures

#[test]
fn a_missing_release_is_a_download_error() {
    let sb = Sandbox::new();
    let run = sb.run(&["--method", "release"]);
    assert_eq!(run.code(), 4, "{}", run.all());
    assert!(run.stderr().contains("No published build found"));
    assert!(run.stderr().contains("SENTRI was not installed or changed"));
    assert_eq!(sb.tmp_leftovers(), Vec::<String>::new());
}

#[test]
fn an_archive_that_fails_to_download_is_reported() {
    let sb = Sandbox::new();
    sb.publish(LINUX_X64, &fake_binary("1.0.0"));
    fs::remove_file(
        sb.releases
            .join(format!("latest/download/sentri-{LINUX_X64}.tar.gz")),
    )
    .unwrap();
    let run = sb.run(&["--method", "release"]);
    assert_eq!(run.code(), 4, "{}", run.all());
    assert!(run.stderr().contains("Could not download"));
    assert!(!sb.installed().exists());
}

#[test]
fn a_checksum_mismatch_installs_nothing_and_keeps_the_old_binary() {
    let sb = Sandbox::new();
    write_exec(&sb.installed(), &fake_binary("0.9.0"));
    sb.publish(LINUX_X64, &fake_binary("1.0.0"));
    let sums = sb.releases.join("latest/download/SHA256SUMS");
    let tampered = format!("{}  sentri-{LINUX_X64}.tar.gz\n", "0".repeat(64));
    fs::write(&sums, tampered).unwrap();
    let run = sb.run(&["--method", "release"]);
    assert_eq!(run.code(), 5, "{}", run.all());
    assert!(run.stderr().contains("Checksum mismatch"));
    assert_eq!(
        fs::read_to_string(sb.installed()).unwrap(),
        fake_binary("0.9.0")
    );
    assert!(!sb.home.join(".bashrc").exists());
    assert_eq!(sb.tmp_leftovers(), Vec::<String>::new());
}

#[test]
fn an_archive_missing_from_the_checksums_is_refused() {
    let sb = Sandbox::new();
    sb.publish(LINUX_X64, &fake_binary("1.0.0"));
    fs::write(
        sb.releases.join("latest/download/SHA256SUMS"),
        "abc  other.tar.gz\n",
    )
    .unwrap();
    let run = sb.run(&["--method", "release"]);
    assert_eq!(run.code(), 5, "{}", run.all());
    assert!(run.stderr().contains("no entry"));
    assert!(!sb.installed().exists());
}

#[test]
fn auto_mode_never_falls_back_after_a_bad_checksum() {
    let sb = Sandbox::new();
    sb.publish(LINUX_X64, &fake_binary("1.0.0"));
    let sums = sb.releases.join("latest/download/SHA256SUMS");
    fs::write(
        &sums,
        format!("{}  sentri-{LINUX_X64}.tar.gz\n", "f".repeat(64)),
    )
    .unwrap();
    let run = sb.run(&[]);
    assert_eq!(run.code(), 5, "{}", run.all());
}

#[test]
fn a_binary_that_does_not_run_is_not_installed() {
    let sb = Sandbox::new();
    write_exec(&sb.installed(), &fake_binary("0.9.0"));
    sb.publish(
        LINUX_X64,
        "#!/bin/sh\necho 'cannot execute binary file'\nexit 126\n",
    );
    let run = sb.run(&["--method", "release"]);
    assert_eq!(run.code(), 7, "{}", run.all());
    assert!(run.stderr().contains("does not run"));
    assert_eq!(
        fs::read_to_string(sb.installed()).unwrap(),
        fake_binary("0.9.0")
    );
    let leftovers: Vec<_> = fs::read_dir(sb.bin_dir())
        .unwrap()
        .map(|e| e.unwrap().file_name())
        .collect();
    assert_eq!(leftovers, ["sentri"], "the staged copy is removed");
}

#[test]
fn building_from_source_without_rust_explains_how_to_get_it() {
    let sb = Sandbox::new();
    let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let os_release = sb.tmp.join("os-release");
    fs::write(&os_release, "ID=arch\n").unwrap();
    let run = sb.run_with(
        &["--method", "source", "--source-dir", repo.to_str().unwrap()],
        &[("SENTRI_INSTALL_OS_RELEASE", os_release.to_str().unwrap())],
    );
    assert_eq!(run.code(), 6, "{}", run.all());
    assert!(run.stderr().contains("needs Rust"));
    assert!(run.stderr().contains("pacman -S --needed rustup"));
}

#[test]
fn a_broken_cargo_shim_falls_back_to_rustups_toolchain() {
    let sb = Sandbox::new();
    let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    // A version manager's shim that refuses to run, first on PATH.
    write_exec(
        &sb.tools.join("cargo"),
        "#!/bin/sh\necho 'No version is set' >&2\nexit 1\n",
    );
    write_exec(&sb.tools.join("rustc"), "#!/bin/sh\nexit 1\n");
    // rustup's toolchain, too old so that nothing gets built.
    let rustup = sb.home.join(".cargo/bin");
    write_exec(&rustup.join("cargo"), "#!/bin/sh\necho 'cargo 1.50.0'\n");
    write_exec(
        &rustup.join("rustc"),
        "#!/bin/sh\necho 'rustc 1.50.0 (x 2021-01-01)'\n",
    );
    let run = sb.run(&["--method", "source", "--source-dir", repo.to_str().unwrap()]);
    assert_eq!(run.code(), 6, "{}", run.all());
    assert!(
        run.stderr().contains("Rust 1.50.0 is too old"),
        "{}",
        run.all()
    );
}

#[test]
fn bad_options_are_usage_errors() {
    let sb = Sandbox::new();
    assert_eq!(sb.run(&["--method", "magic"]).code(), 2);
    assert_eq!(sb.run(&["--frobnicate"]).code(), 2);
    assert_eq!(
        sb.run(&["--purge"]).code(),
        2,
        "purge only with --uninstall"
    );
    assert_eq!(sb.run(&["--tag"]).code(), 2);
    assert_eq!(sb.run(&["--update"]).code(), 2, "nothing to update yet");
    assert!(sb.run(&["--help"]).ok().stdout().contains("--uninstall"));
}

// ---------------------------------------------------------------- Ctrl+C

/// Starts the installer, waits until it reaches `stage`, interrupts it.
fn interrupt_at(sb: &Sandbox, stage: &str) -> Run {
    let mut child = sb
        .command(&["--method", "release"])
        .env("SENTRI_INSTALL_TEST_HOLD", stage)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stderr = BufReader::new(child.stderr.take().unwrap());
    let mut seen = String::new();
    loop {
        let mut line = String::new();
        assert!(
            stderr.read_line(&mut line).unwrap() > 0,
            "never held: {seen}"
        );
        seen.push_str(&line);
        if line.contains("holding at") {
            break;
        }
    }
    let status = Command::new("kill")
        .args(["-INT", &child.id().to_string()])
        .status()
        .unwrap();
    assert!(status.success());
    let mut rest = String::new();
    std::io::Read::read_to_string(&mut stderr, &mut rest).unwrap();
    let output = child.wait_with_output().unwrap();
    Run(Output {
        status: output.status,
        stdout: output.stdout,
        stderr: format!("{seen}{rest}").into_bytes(),
    })
}

#[test]
fn ctrl_c_after_download_leaves_nothing_behind() {
    let sb = Sandbox::new();
    sb.publish(LINUX_X64, &fake_binary("1.0.0"));
    let run = interrupt_at(&sb, "downloaded");
    assert_eq!(run.code(), 130, "{}", run.all());
    assert!(run.stderr().contains("Interrupted"));
    assert!(run.stderr().contains("Nothing was installed"));
    assert!(!sb.installed().exists());
    assert!(sb.tmp_leftovers().is_empty(), "{:?}", sb.tmp_leftovers());
}

#[test]
fn ctrl_c_before_the_swap_removes_the_staged_copy_and_keeps_the_old_one() {
    let sb = Sandbox::new();
    write_exec(&sb.installed(), &fake_binary("0.9.0"));
    sb.publish(LINUX_X64, &fake_binary("1.0.0"));
    let run = interrupt_at(&sb, "staged");
    assert_eq!(run.code(), 130, "{}", run.all());
    let left: Vec<_> = fs::read_dir(sb.bin_dir())
        .unwrap()
        .map(|e| e.unwrap().file_name())
        .collect();
    assert_eq!(left, ["sentri"]);
    assert_eq!(
        fs::read_to_string(sb.installed()).unwrap(),
        fake_binary("0.9.0")
    );
}

// ------------------------------------------------- personal data, removal

#[test]
fn existing_configuration_and_database_are_kept() {
    let sb = Sandbox::new();
    sb.publish(LINUX_X64, &fake_binary("1.0.0"));
    let cfg = sb.home.join(".config/sentri/config.toml");
    let db = sb.home.join(".local/share/sentri/sentri.db");
    fs::create_dir_all(cfg.parent().unwrap()).unwrap();
    fs::create_dir_all(db.parent().unwrap()).unwrap();
    fs::write(&cfg, "[profile]\nname = \"Ana\"\n").unwrap();
    fs::write(&db, "SQLite format 3").unwrap();
    let run = sb.run(&[]);
    run.ok();
    assert!(run.stdout().contains("existing configuration kept"));
    assert!(run.stdout().contains("existing database kept"));
    assert!(!run.stdout().contains("walks you through setup"));
    assert_eq!(
        fs::read_to_string(&cfg).unwrap(),
        "[profile]\nname = \"Ana\"\n"
    );
    assert_eq!(fs::read_to_string(&db).unwrap(), "SQLite format 3");
}

#[test]
fn the_install_is_recorded_and_update_reuses_it() {
    let sb = Sandbox::new();
    sb.publish(LINUX_X64, &fake_binary("1.0.0"));
    let custom = sb.home.join("apps/bin");
    sb.run(&["--bin-dir", custom.to_str().unwrap()]).ok();
    let receipt = sb.read(".local/share/sentri/install.receipt");
    assert!(receipt.contains("method=release"), "{receipt}");
    assert!(receipt.contains("version=1.0.0"));
    assert!(receipt.contains(&format!("bin={}", custom.join("sentri").display())));

    sb.publish(LINUX_X64, &fake_binary("1.1.0"));
    // The new archive replaces the old line in SHA256SUMS.
    let sums = sb.releases.join("latest/download/SHA256SUMS");
    let last = fs::read_to_string(&sums)
        .unwrap()
        .lines()
        .last()
        .unwrap()
        .to_owned();
    fs::write(&sums, last + "\n").unwrap();
    let run = sb.run(&["--update"]);
    run.ok();
    assert!(
        run.stdout().contains("sentri 1.0.0 → 1.1.0"),
        "{}",
        run.stdout()
    );
    assert!(custom.join("sentri").is_file());
    assert!(
        !sb.installed().exists(),
        "update keeps the original directory"
    );
}

#[test]
fn uninstall_removes_the_binary_and_path_lines_but_keeps_personal_data() {
    let sb = Sandbox::new();
    sb.publish(LINUX_X64, &fake_binary("1.0.0"));
    fs::write(sb.home.join(".bashrc"), "alias ll='ls -l'\n").unwrap();
    sb.run(&[]).ok();
    let cfg = sb.home.join(".config/sentri/config.toml");
    fs::create_dir_all(cfg.parent().unwrap()).unwrap();
    fs::write(&cfg, "x = 1\n").unwrap();
    fs::create_dir_all(sb.home.join(".cache/sentri/images")).unwrap();

    let run = sb.run(&["--uninstall"]);
    run.ok();
    assert!(!sb.installed().exists());
    assert_eq!(sb.read(".bashrc"), "alias ll='ls -l'\n");
    assert!(!sb.read(".profile").contains("sentri"));
    assert!(cfg.is_file(), "configuration kept");
    assert!(sb.home.join(".cache/sentri/images").is_dir(), "cache kept");
    assert!(!sb.home.join(".local/share/sentri/install.receipt").exists());
    assert!(run.stdout().contains("--purge"));
}

#[test]
fn uninstall_purges_only_what_is_asked() {
    let sb = Sandbox::new();
    sb.publish(LINUX_X64, &fake_binary("1.0.0"));
    sb.run(&["--no-modify-path"]).ok();
    for d in [".config/sentri", ".local/share/sentri", ".cache/sentri"] {
        fs::create_dir_all(sb.home.join(d)).unwrap();
        fs::write(sb.home.join(d).join("f"), "x").unwrap();
    }
    sb.run(&["--uninstall", "--purge-cache", "--yes"]).ok();
    assert!(!sb.home.join(".cache/sentri").exists());
    assert!(sb.home.join(".config/sentri/f").exists());
    assert!(sb.home.join(".local/share/sentri/f").exists());
    sb.run(&["--uninstall", "--purge", "--yes"]).ok();
    assert!(!sb.home.join(".config/sentri").exists());
    assert!(!sb.home.join(".local/share/sentri").exists());
}

/// A fake terminal that gives these answers to the installer's questions.
fn terminal_saying(sb: &Sandbox, answers: &str) -> String {
    let tty = sb.tmp.join("terminal");
    fs::write(&tty, answers).unwrap();
    tty.display().to_string()
}

fn personal_data(sb: &Sandbox) {
    for d in [".config/sentri", ".local/share/sentri", ".cache/sentri"] {
        fs::create_dir_all(sb.home.join(d)).unwrap();
        fs::write(sb.home.join(d).join("f"), "x").unwrap();
    }
}

#[test]
fn without_a_terminal_no_startup_file_is_edited() {
    let sb = Sandbox::new();
    sb.publish(LINUX_X64, &fake_binary("1.0.0"));
    let run = sb.run(&[]);
    run.ok();
    assert!(!sb.home.join(".bashrc").exists());
    assert!(!sb.home.join(".profile").exists());
    let out = run.stdout();
    assert!(out.contains("no terminal to ask for permission"), "{out}");
    assert!(out.contains("--modify-path"), "{out}");
    assert!(out.contains("export PATH="), "{out}");
    assert!(out.contains("is not on PATH yet"), "{out}");
    // The tests' file:// releases are announced as not the official ones.
    assert!(out.contains("not the official releases"), "{out}");
}

#[test]
fn the_path_change_is_made_only_after_a_yes() {
    let sb = Sandbox::new();
    sb.publish(LINUX_X64, &fake_binary("1.0.0"));
    let no = terminal_saying(&sb, "n\n");
    let run = sb.run_with(&[], &[("SENTRI_INSTALL_TTY", &no)]);
    run.ok();
    assert!(
        run.stdout()
            .contains("Add ~/.local/bin to PATH in ~/.bashrc and ~/.profile?")
    );
    assert!(run.stdout().contains("you said no"));
    assert!(!sb.home.join(".bashrc").exists());

    let yes = terminal_saying(&sb, "y\n");
    sb.run_with(&[], &[("SENTRI_INSTALL_TTY", &yes)]).ok();
    assert_eq!(count(&sb.read(".bashrc"), "# >>> sentri PATH >>>"), 1);
    assert_eq!(count(&sb.read(".profile"), "# >>> sentri PATH >>>"), 1);
}

#[test]
fn quiet_install_without_a_terminal_prints_only_the_summary() {
    let sb = Sandbox::new();
    sb.publish(LINUX_X64, &fake_binary("1.0.0"));
    let run = sb.run(&["--quiet"]);
    run.ok();
    let out = run.stdout();
    let lines: Vec<&str> = out.lines().collect();
    assert_eq!(lines.len(), 2, "{out}");
    assert!(lines[1].contains("is not on PATH"), "{out}");
}

#[test]
fn end_of_input_at_the_question_is_a_no() {
    let sb = Sandbox::new();
    sb.publish(LINUX_X64, &fake_binary("1.0.0"));
    let eof = terminal_saying(&sb, "");
    let run = sb.run_with(&[], &[("SENTRI_INSTALL_TTY", &eof)]);
    run.ok();
    assert!(run.stdout().contains("you said no"), "{}", run.stdout());
    assert!(!sb.home.join(".bashrc").exists());
}

#[test]
fn updates_never_ask_or_edit_startup_files() {
    let sb = Sandbox::new();
    sb.publish(LINUX_X64, &fake_binary("1.0.0"));
    sb.run(&["--no-modify-path"]).ok();
    let yes = terminal_saying(&sb, "y\n");
    let run = sb.run_with(&["--update"], &[("SENTRI_INSTALL_TTY", &yes)]);
    run.ok();
    assert!(!run.stdout().contains("[Y/n]"), "{}", run.stdout());
    assert!(!sb.home.join(".bashrc").exists());
}

#[test]
fn purging_without_confirmation_removes_nothing() {
    let sb = Sandbox::new();
    sb.publish(LINUX_X64, &fake_binary("1.0.0"));
    sb.run(&["--no-modify-path"]).ok();
    personal_data(&sb);
    let run = sb.run(&["--uninstall", "--purge"]);
    assert_eq!(run.code(), 2, "{}", run.stdout());
    assert!(run.stderr().contains("--yes"), "{}", run.stderr());
    assert!(sb.installed().exists(), "the binary is not removed either");
    assert!(sb.home.join(".local/share/sentri/f").exists());
    assert!(sb.home.join(".config/sentri/f").exists());
}

#[test]
fn purging_asks_and_a_no_cancels_everything() {
    let sb = Sandbox::new();
    sb.publish(LINUX_X64, &fake_binary("1.0.0"));
    sb.run(&["--no-modify-path"]).ok();
    personal_data(&sb);
    let no = terminal_saying(&sb, "\n");
    let run = sb.run_with(
        &["--uninstall", "--purge-data"],
        &[("SENTRI_INSTALL_TTY", &no)],
    );
    run.ok();
    let out = run.stdout();
    assert!(out.contains("Delete these permanently? [y/N]"), "{out}");
    assert!(out.contains("~/.local/share/sentri"), "{out}");
    assert!(out.contains("Nothing was removed"), "{out}");
    assert!(sb.installed().exists());
    assert!(sb.home.join(".local/share/sentri/f").exists());

    let yes = terminal_saying(&sb, "y\n");
    sb.run_with(
        &["--uninstall", "--purge-data"],
        &[("SENTRI_INSTALL_TTY", &yes)],
    )
    .ok();
    assert!(!sb.installed().exists());
    assert!(!sb.home.join(".local/share/sentri").exists());
    assert!(
        sb.home.join(".config/sentri/f").exists(),
        "only data was asked"
    );
}

#[test]
fn uninstall_removes_the_fish_snippet() {
    let sb = Sandbox::new();
    sb.publish(LINUX_X64, &fake_binary("1.0.0"));
    sb.run_with(&["--modify-path"], &[("SHELL", "/usr/bin/fish")])
        .ok();
    assert!(sb.home.join(".config/fish/conf.d/sentri.fish").exists());
    sb.run_with(&["--uninstall"], &[("SHELL", "/usr/bin/fish")])
        .ok();
    assert!(!sb.home.join(".config/fish/conf.d/sentri.fish").exists());
}

#[test]
fn uninstall_points_cargo_installs_to_cargo() {
    let sb = Sandbox::new();
    write_exec(&sb.home.join(".cargo/bin/sentri"), &fake_binary("1.0.0"));
    let run = sb.run(&["--uninstall"]);
    run.ok();
    assert!(run.stdout().contains("cargo uninstall sentri-cli"));
    assert!(
        sb.home.join(".cargo/bin/sentri").exists(),
        "not ours to delete"
    );
}
