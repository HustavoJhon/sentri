//! `sentri doctor`: how this installation looks, what is wrong with it, and
//! how to update or remove it the same way it was installed.
//!
//! Gathering facts touches the system; everything else is pure so it can be
//! tested with made-up facts.

use std::ffi::OsStr;
use std::fmt::Write;
use std::path::{Path, PathBuf};

/// The installer, fetched from the default branch.
pub const INSTALLER_URL: &str =
    "https://raw.githubusercontent.com/HustavoJhon/sentri/main/install.sh";
/// The Windows installer, fetched from the default branch.
pub const INSTALLER_PS1_URL: &str =
    "https://raw.githubusercontent.com/HustavoJhon/sentri/main/install.ps1";
pub const REPO_URL: &str = "https://github.com/HustavoJhon/sentri";

/// Which installer and command syntax applies: `install.sh` in a POSIX
/// shell (Linux, macOS, Termux) or `install.ps1` in `PowerShell` (Windows).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shell {
    Posix,
    PowerShell,
}

impl Shell {
    pub const fn current() -> Self {
        if cfg!(windows) {
            Self::PowerShell
        } else {
            Self::Posix
        }
    }

    pub const fn installer(self) -> &'static str {
        match self {
            Self::Posix => "install.sh",
            Self::PowerShell => "install.ps1",
        }
    }

    /// Runs the published installer with `args` (e.g. `--update`).
    pub fn remote_installer(self, flag: &str) -> String {
        match self {
            Self::Posix if flag.is_empty() => format!("curl -fsSL {INSTALLER_URL} | sh"),
            Self::Posix => format!("curl -fsSL {INSTALLER_URL} | sh -s -- {flag}"),
            Self::PowerShell if flag.is_empty() => format!("irm {INSTALLER_PS1_URL} | iex"),
            Self::PowerShell => {
                format!("& ([scriptblock]::Create((irm {INSTALLER_PS1_URL}))) {flag}")
            }
        }
    }
}

/// What the installer recorded (`key=value` lines).
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Receipt {
    /// `release` or `source`.
    pub method: String,
    pub version: String,
    pub bin: PathBuf,
    /// Release tag, checkout directory or repository URL.
    pub source: String,
    /// Shell startup files the installer edited.
    pub path_files: Vec<PathBuf>,
    pub installed_at: String,
    /// Commit it was built from, for checkouts.
    pub commit: String,
}

impl Receipt {
    pub fn parse(text: &str) -> Self {
        let mut r = Self::default();
        for line in text.lines() {
            let line = line.trim();
            if line.starts_with('#') {
                continue;
            }
            let Some((key, value)) = line.split_once('=') else {
                continue;
            };
            match key {
                "method" => value.clone_into(&mut r.method),
                "version" => value.clone_into(&mut r.version),
                "bin" => r.bin = PathBuf::from(value),
                "source" => value.clone_into(&mut r.source),
                "path_files" => {
                    r.path_files = value
                        .split(':')
                        .filter(|f| !f.is_empty())
                        .map(PathBuf::from)
                        .collect();
                }
                "commit" => value.clone_into(&mut r.commit),
                "installed_at" => value.clone_into(&mut r.installed_at),
                _ => {}
            }
        }
        r
    }
}

/// How the running binary got where it is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Method {
    /// `install.sh` or `install.ps1`, with what it recorded.
    Installer(Receipt),
    /// `cargo install` (lives in `~/.cargo/bin` or `$CARGO_HOME/bin`).
    Cargo,
    /// Run from a build directory (`cargo run`, `target/release/sentri`).
    Build,
    Unknown,
}

/// Everything `doctor` reports on, gathered once.
#[derive(Debug, Clone)]
pub struct Facts {
    pub version: String,
    pub exe: PathBuf,
    pub path_var: std::ffi::OsString,
    pub receipt: Option<Receipt>,
    pub cargo_bin: Option<PathBuf>,
    pub config_path: PathBuf,
    pub config_exists: bool,
    /// The configuration failed to load (message).
    pub config_error: Option<String>,
    pub database: PathBuf,
    pub database_bytes: Option<u64>,
    pub cache_dir: PathBuf,
    pub cache_exists: bool,
    pub shell: Shell,
}

impl Facts {
    /// Reads the real system: running binary, PATH, files.
    pub fn gather(config_path: &Path) -> Self {
        let exe = std::env::current_exe()
            .and_then(|e| canonical(&e))
            .unwrap_or_default();
        let receipt = std::fs::read_to_string(sentri_app::paths::install_receipt())
            .ok()
            .map(|t| Receipt::parse(&t));
        let cargo_bin = std::env::var_os("CARGO_HOME")
            .map(PathBuf::from)
            .or_else(|| std::env::home_dir().map(|h| h.join(".cargo")))
            .map(|c| c.join("bin"));
        let config_exists = config_path.is_file();
        let (config_error, database, cache_dir) = match sentri_app::Config::load(config_path) {
            Ok(c) => (
                None,
                c.database_path(),
                c.ui.cache_dir
                    .clone()
                    .unwrap_or_else(sentri_app::images::default_cache_dir),
            ),
            Err(e) => (
                Some(e.to_string()),
                sentri_app::paths::default_database(),
                sentri_app::images::default_cache_dir(),
            ),
        };
        Self {
            version: env!("CARGO_PKG_VERSION").to_owned(),
            path_var: std::env::var_os("PATH").unwrap_or_default(),
            receipt,
            cargo_bin,
            config_path: config_path.to_path_buf(),
            config_exists,
            config_error: config_error.filter(|_| config_exists),
            database_bytes: std::fs::metadata(&database).ok().map(|m| m.len()),
            database,
            cache_exists: cache_dir.is_dir(),
            cache_dir,
            exe,
            shell: Shell::current(),
        }
    }

    pub fn method(&self) -> Method {
        if let Some(r) = &self.receipt
            && same_file(&r.bin, &self.exe)
        {
            return Method::Installer(r.clone());
        }
        if self
            .cargo_bin
            .as_deref()
            .is_some_and(|b| self.exe.parent() == Some(b))
        {
            return Method::Cargo;
        }
        if self
            .exe
            .components()
            .any(|c| c.as_os_str() == OsStr::new("target"))
        {
            return Method::Build;
        }
        Method::Unknown
    }
}

/// `fs::canonicalize` without the `\\?\` prefix Windows adds to it: these
/// paths are shown to people, who copy them into PATH.
fn canonical(path: &Path) -> std::io::Result<PathBuf> {
    let real = std::fs::canonicalize(path)?;
    #[cfg(windows)]
    if let Some(text) = real.to_str() {
        if let Some(share) = text.strip_prefix(r"\\?\UNC\") {
            return Ok(PathBuf::from(format!(r"\\{share}")));
        }
        if let Some(local) = text.strip_prefix(r"\\?\") {
            return Ok(PathBuf::from(local));
        }
    }
    Ok(real)
}

fn same_file(a: &Path, b: &Path) -> bool {
    a == b || canonical(a).is_ok_and(|a| a == b)
}

/// Is `dir` one of PATH's entries?
pub fn dir_on_path(dir: &Path, path_var: &OsStr) -> bool {
    std::env::split_paths(path_var).any(|p| p == dir || same_file(&p, dir))
}

/// Every `sentri` executable on PATH, in lookup order.
pub fn sentri_on_path(path_var: &OsStr) -> Vec<PathBuf> {
    let mut found: Vec<PathBuf> = Vec::new();
    for dir in std::env::split_paths(path_var) {
        let candidate = dir.join(format!("sentri{}", std::env::consts::EXE_SUFFIX));
        if is_executable(&candidate) {
            let real = canonical(&candidate).unwrap_or(candidate);
            if !found.contains(&real) {
                found.push(real);
            }
        }
    }
    found
}

#[cfg(unix)]
fn is_executable(p: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    std::fs::metadata(p).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}

#[cfg(not(unix))]
fn is_executable(p: &Path) -> bool {
    p.is_file()
}

/// Commands that update SENTRI the way it was installed.
pub fn update_commands(method: &Method, shell: Shell) -> Vec<String> {
    match (method, shell) {
        (Method::Installer(r), Shell::Posix)
            if r.method == "source" && Path::new(&r.source).is_dir() =>
        {
            vec![
                format!("cd {} && git pull", shell_quote(&r.source)),
                "./install.sh --update".to_owned(),
            ]
        }
        (Method::Installer(r), Shell::PowerShell)
            if r.method == "source" && Path::new(&r.source).is_dir() =>
        {
            vec![
                format!("cd {}; git pull", ps_quote(&r.source)),
                r".\install.ps1 -Update".to_owned(),
            ]
        }
        (Method::Installer(_), Shell::Posix) => vec![shell.remote_installer("--update")],
        (Method::Installer(_), Shell::PowerShell) => vec![shell.remote_installer("-Update")],
        (Method::Cargo, _) => vec![format!(
            "cargo install --locked --force --git {REPO_URL} sentri-cli"
        )],
        (Method::Build, Shell::Posix) => {
            vec!["git pull && cargo build --release --locked".to_owned()]
        }
        (Method::Build, Shell::PowerShell) => {
            vec!["git pull; cargo build --release --locked".to_owned()]
        }
        (Method::Unknown, _) => vec![shell.remote_installer("")],
    }
}

/// Commands that remove the binary (never personal data).
pub fn uninstall_commands(method: &Method, shell: Shell) -> Vec<String> {
    match (method, shell) {
        (Method::Installer(r), Shell::Posix)
            if r.method == "source" && Path::new(&r.source).is_dir() =>
        {
            vec![format!("{}/install.sh --uninstall", shell_quote(&r.source))]
        }
        (Method::Installer(r), Shell::PowerShell)
            if r.method == "source" && Path::new(&r.source).is_dir() =>
        {
            let script = Path::new(&r.source).join("install.ps1");
            vec![format!(
                "& {} -Uninstall",
                ps_quote(&script.display().to_string())
            )]
        }
        (Method::Installer(_), Shell::Posix) => vec![shell.remote_installer("--uninstall")],
        (Method::Installer(_), Shell::PowerShell) => vec![shell.remote_installer("-Uninstall")],
        (Method::Cargo, _) => vec!["cargo uninstall sentri-cli".to_owned()],
        (Method::Build, _) => vec!["cargo clean   # in the checkout".to_owned()],
        (Method::Unknown, _) => vec!["delete the binary shown above".to_owned()],
    }
}

/// A `PowerShell` single-quoted string.
fn ps_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "''"))
}

fn shell_quote(s: &str) -> String {
    if s.chars()
        .all(|c| c.is_ascii_alphanumeric() || "/._-~+".contains(c))
    {
        s.to_owned()
    } else {
        format!("'{}'", s.replace('\'', r"'\''"))
    }
}

pub fn human_bytes(n: u64) -> String {
    #[allow(clippy::cast_precision_loss)]
    let f = n as f64;
    if n >= 1 << 20 {
        format!("{:.1} MB", f / f64::from(1u32 << 20))
    } else if n >= 1 << 10 {
        format!("{:.1} KB", f / 1024.0)
    } else {
        format!("{n} B")
    }
}

fn line(out: &mut String, mark: &str, label: &str, text: &str) {
    let _ = writeln!(out, "  {mark:<2} {label:<10} {text}");
}

/// The report, and how many problems it found.
pub fn report(facts: &Facts) -> (String, usize) {
    let mut out = String::new();
    let method = facts.method();
    let mut problems = report_binary(&mut out, facts, &method);
    let _ = writeln!(out);
    problems += report_data(&mut out, facts);
    report_commands(&mut out, &method, facts.shell);
    if problems > 0 {
        let _ = writeln!(
            out,
            "\n  {problems} problem(s) found. See docs/installation.md#troubleshooting"
        );
    }
    (out, problems)
}

/// Binary, install method and PATH.
fn report_binary(out: &mut String, facts: &Facts, method: &Method) -> usize {
    let mut problems = 0;
    line(out, "ok", "version", &format!("sentri {}", facts.version));
    line(out, "ok", "binary", &facts.exe.display().to_string());
    let how = match method {
        Method::Installer(r) => {
            let mut s = format!("{} ({}", facts.shell.installer(), r.method);
            if !r.source.is_empty() {
                let _ = write!(s, " from {}", r.source);
            }
            if !r.installed_at.is_empty() {
                let _ = write!(s, ", {}", r.installed_at);
            }
            s.push(')');
            s
        }
        Method::Cargo => "cargo install".to_owned(),
        Method::Build => "a build directory (not installed)".to_owned(),
        Method::Unknown => "unknown (no install record for this binary)".to_owned(),
    };
    line(out, "..", "installed", &how);
    if let Some(r) = &facts.receipt
        && !matches!(method, Method::Installer(_))
    {
        line(
            out,
            "!",
            "record",
            &format!(
                "the installer put SENTRI at {}, but this is another copy",
                r.bin.display()
            ),
        );
    }

    let dir = facts.exe.parent().unwrap_or(Path::new(""));
    let on_path = sentri_on_path(&facts.path_var);
    if dir_on_path(dir, &facts.path_var) {
        line(out, "ok", "PATH", &format!("{} is on PATH", dir.display()));
    } else if !matches!(method, Method::Build) {
        problems += 1;
        line(
            out,
            "x",
            "PATH",
            &format!(
                "{} is not on PATH, so `sentri` alone will not find this binary",
                dir.display()
            ),
        );
        let fix = match facts.shell {
            Shell::Posix => format!(
                "fix: run the installer again, or add `export PATH=\"{}:$PATH\"` to your shell's startup file",
                dir.display()
            ),
            Shell::PowerShell => format!(
                "fix: run the installer again with -AddToPath, or add {} to your user PATH",
                dir.display()
            ),
        };
        line(out, "", "", &fix);
    }
    match on_path.first() {
        Some(first) if *first != facts.exe => {
            line(
                out,
                "!",
                "shadowed",
                &format!("`sentri` runs {} first", first.display()),
            );
        }
        _ => {}
    }
    for other in on_path.iter().filter(|p| **p != facts.exe) {
        line(
            out,
            "..",
            "also",
            &format!("{} (another copy)", other.display()),
        );
    }
    problems
}

/// Configuration, database and cache: never changed, only described.
fn report_data(out: &mut String, facts: &Facts) -> usize {
    let mut problems = 0;
    if facts.config_exists {
        match &facts.config_error {
            None => line(
                out,
                "ok",
                "config",
                &facts.config_path.display().to_string(),
            ),
            Some(e) => {
                problems += 1;
                line(
                    out,
                    "x",
                    "config",
                    &format!("{}: {e}", facts.config_path.display()),
                );
            }
        }
    } else {
        line(
            out,
            "..",
            "config",
            &format!(
                "{} (not created yet; `sentri` opens the setup wizard)",
                facts.config_path.display()
            ),
        );
    }
    match facts.database_bytes {
        Some(n) => line(
            out,
            "ok",
            "database",
            &format!("{} ({})", facts.database.display(), human_bytes(n)),
        ),
        None => line(
            out,
            "..",
            "database",
            &format!("{} (created on first run)", facts.database.display()),
        ),
    }
    line(
        out,
        "..",
        "cache",
        &format!(
            "{}{}",
            facts.cache_dir.display(),
            if facts.cache_exists { "" } else { " (empty)" }
        ),
    );
    problems
}

fn report_commands(out: &mut String, method: &Method, shell: Shell) {
    let _ = writeln!(out, "\n  Update:");
    for c in update_commands(method, shell) {
        let _ = writeln!(out, "    {c}");
    }
    let _ = writeln!(
        out,
        "  Uninstall (keeps configuration, database and cache):"
    );
    for c in uninstall_commands(method, shell) {
        let _ = writeln!(out, "    {c}");
    }
    if matches!(method, Method::Installer(_)) {
        let flag = match shell {
            Shell::Posix => "--purge",
            Shell::PowerShell => "-Purge",
        };
        let _ = writeln!(
            out,
            "    add {flag} to also delete configuration, database and cache"
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn facts(exe: &str, path: &str) -> Facts {
        Facts {
            version: "0.1.0".into(),
            exe: PathBuf::from(exe),
            path_var: path.into(),
            receipt: None,
            cargo_bin: Some(PathBuf::from("/home/u/.cargo/bin")),
            config_path: PathBuf::from("/home/u/.config/sentri/config.toml"),
            config_exists: false,
            config_error: None,
            database: PathBuf::from("/home/u/.local/share/sentri/sentri.db"),
            database_bytes: None,
            cache_dir: PathBuf::from("/home/u/.cache/sentri/images"),
            cache_exists: false,
            shell: Shell::Posix,
        }
    }

    const RECEIPT: &str = "# Written by the SENTRI installer.\nmethod=release\nversion=0.2.0\n\
        bin=/home/u/.local/bin/sentri\ntarget=x86_64-unknown-linux-gnu\nsource=v0.2.0\n\
        path_files=/home/u/.bashrc:/home/u/.profile:\ninstalled_at=2026-12-01T10:00:00Z\n";

    #[test]
    fn parses_the_installer_receipt() {
        let r = Receipt::parse(RECEIPT);
        assert_eq!(r.method, "release");
        assert_eq!(r.version, "0.2.0");
        assert_eq!(r.bin, PathBuf::from("/home/u/.local/bin/sentri"));
        assert_eq!(r.source, "v0.2.0");
        assert_eq!(
            r.path_files,
            [
                PathBuf::from("/home/u/.bashrc"),
                PathBuf::from("/home/u/.profile")
            ]
        );
        assert_eq!(Receipt::parse("garbage\n=\n"), Receipt::default());
    }

    #[test]
    fn tells_installation_methods_apart() {
        let mut f = facts("/home/u/.local/bin/sentri", "/usr/bin");
        assert_eq!(f.method(), Method::Unknown);
        f.receipt = Some(Receipt::parse(RECEIPT));
        assert!(matches!(f.method(), Method::Installer(_)));
        // The record belongs to another copy.
        let mut f2 = f.clone();
        f2.exe = PathBuf::from("/home/u/.cargo/bin/sentri");
        assert_eq!(f2.method(), Method::Cargo);
        f2.exe = PathBuf::from("/src/sentri/target/release/sentri");
        assert_eq!(f2.method(), Method::Build);
    }

    #[test]
    fn update_and_uninstall_follow_the_install_method() {
        let release = Method::Installer(Receipt::parse(RECEIPT));
        let posix = Shell::Posix;
        assert!(update_commands(&release, posix)[0].ends_with("| sh -s -- --update"));
        assert!(uninstall_commands(&release, posix)[0].ends_with("| sh -s -- --uninstall"));
        assert_eq!(
            uninstall_commands(&Method::Cargo, posix),
            ["cargo uninstall sentri-cli"]
        );
        let dir = tempfile::tempdir().unwrap();
        let source = Method::Installer(Receipt {
            method: "source".into(),
            source: dir.path().display().to_string(),
            ..Receipt::default()
        });
        assert_eq!(update_commands(&source, posix)[1], "./install.sh --update");
        assert!(uninstall_commands(&source, posix)[0].ends_with("/install.sh --uninstall"));
    }

    #[test]
    fn windows_gets_powershell_commands() {
        let ps = Shell::PowerShell;
        let release = Method::Installer(Receipt::parse(RECEIPT));
        assert_eq!(
            update_commands(&release, ps),
            [format!(
                "& ([scriptblock]::Create((irm {INSTALLER_PS1_URL}))) -Update"
            )]
        );
        assert!(uninstall_commands(&release, ps)[0].ends_with(" -Uninstall"));
        assert_eq!(
            update_commands(&Method::Unknown, ps),
            [format!("irm {INSTALLER_PS1_URL} | iex")]
        );
        let dir = tempfile::tempdir().unwrap();
        let source = Method::Installer(Receipt {
            method: "source".into(),
            source: dir.path().display().to_string(),
            ..Receipt::default()
        });
        assert_eq!(update_commands(&source, ps)[1], r".\install.ps1 -Update");
        assert!(uninstall_commands(&source, ps)[0].starts_with("& '"));
        assert_eq!(ps_quote(r"C:\it's"), r"'C:\it''s'");

        let mut f = facts("/home/u/.local/bin/sentri", "/usr/bin");
        f.shell = ps;
        f.receipt = Some(Receipt::parse(RECEIPT));
        let (text, _) = report(&f);
        assert!(text.contains("install.ps1 (release"), "{text}");
        assert!(text.contains("-Purge"), "{text}");
    }

    /// A PATH value in this system's syntax (`:` or `;`).
    fn path_of(dirs: &[&str]) -> String {
        std::env::join_paths(dirs).unwrap().into_string().unwrap()
    }

    #[cfg(windows)]
    #[test]
    fn shown_paths_have_no_verbatim_prefix() {
        let dir = tempfile::tempdir().unwrap();
        let shown = canonical(dir.path()).unwrap();
        let text = shown.to_str().unwrap();
        assert!(!text.starts_with(r"\\?\"), "{text}");
        assert!(same_file(dir.path(), &shown));
    }

    #[test]
    fn reports_a_binary_missing_from_path() {
        let (text, problems) = report(&facts(
            "/home/u/.cargo/bin/sentri",
            &path_of(&["/usr/bin", "/bin"]),
        ));
        assert_eq!(problems, 1);
        assert!(text.contains("/home/u/.cargo/bin is not on PATH"));
        assert!(text.contains("cargo uninstall sentri-cli"));
        let (text, problems) = report(&facts(
            "/home/u/.cargo/bin/sentri",
            &path_of(&["/usr/bin", "/home/u/.cargo/bin"]),
        ));
        assert_eq!(problems, 0, "{text}");
        assert!(text.contains("is on PATH"));
    }

    #[test]
    fn finds_every_sentri_on_path_in_order() {
        let name = format!("sentri{}", std::env::consts::EXE_SUFFIX);
        let a = tempfile::tempdir().unwrap();
        let b = tempfile::tempdir().unwrap();
        for d in [&a, &b] {
            let p = d.path().join(&name);
            std::fs::write(&p, "#!/bin/sh\n").unwrap();
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
            }
        }
        // Not executable: ignored (Unix has no other way to tell).
        let c = tempfile::tempdir().unwrap();
        #[cfg(unix)]
        std::fs::write(c.path().join(&name), "").unwrap();
        let path = std::env::join_paths([c.path(), b.path(), a.path(), b.path()]).unwrap();
        let found = sentri_on_path(&path);
        let canon = |d: &tempfile::TempDir| canonical(&d.path().join(&name)).unwrap();
        assert_eq!(found, [canon(&b), canon(&a)]);
        assert!(dir_on_path(a.path(), &path));
        assert!(!dir_on_path(Path::new("/nowhere"), &path));
    }

    #[test]
    fn a_broken_configuration_is_a_problem_and_personal_data_is_listed() {
        let mut f = facts("/home/u/.local/bin/sentri", "/home/u/.local/bin");
        f.config_exists = true;
        f.config_error = Some("expected `=`".into());
        f.database_bytes = Some(3 << 20);
        let (text, problems) = report(&f);
        assert_eq!(problems, 1);
        assert!(text.contains("expected `=`"));
        assert!(text.contains("sentri.db (3.0 MB)"));
        assert!(text.contains("keeps configuration, database and cache"));
    }

    #[test]
    fn quotes_paths_with_spaces() {
        assert_eq!(shell_quote("/a/b"), "/a/b");
        assert_eq!(shell_quote("/a b/it's"), r"'/a b/it'\''s'");
    }
}
