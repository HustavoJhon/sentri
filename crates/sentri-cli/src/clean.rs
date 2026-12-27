//! `sentri clean`: keeps what SENTRI leaves on disk from growing forever.
//!
//! Only things that can be made again are removed: the build directory of
//! the checkout SENTRI was installed from, cached images, old automatic
//! copies of `config.toml` and an oversized log. The database, the
//! configuration and backups made by hand are never touched.

use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use anyhow::Result;

use crate::doctor::{Facts, Method, human_bytes};

const GB: u64 = 1024 * 1024 * 1024;
const IMAGE_AGE: Duration = Duration::from_secs(30 * 24 * 3600);
const IMAGE_BYTES: u64 = 200 * 1024 * 1024;
const CONFIG_COPIES: usize = 5;
const LOG_BYTES: u64 = 1024 * 1024;

/// What to look at and how much may stay.
#[derive(Debug, Clone)]
pub struct Rules {
    /// The checkout's `target` directory, when built from one.
    pub build: Option<PathBuf>,
    /// The build directory is emptied above this size.
    pub build_limit: u64,
    pub images: PathBuf,
    pub config: PathBuf,
    pub log: PathBuf,
}

impl Rules {
    pub fn new(facts: &Facts, max_build_gb: u64) -> Self {
        let build = match facts.method() {
            Method::Installer(r) if r.method == "source" => Some(Path::new(&r.source))
                .filter(|dir| dir.join("crates/sentri-cli/Cargo.toml").is_file())
                .map(|dir| dir.join("target")),
            _ => None,
        };
        Self {
            build,
            build_limit: max_build_gb.saturating_mul(GB),
            images: facts.cache_dir.clone(),
            config: facts.config_path.clone(),
            log: facts.database.with_file_name("sentri.log"),
        }
    }
}

/// One thing removed (or that would be).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Freed {
    pub what: String,
    pub bytes: u64,
}

/// Size of everything under `dir`, without following links.
fn size(dir: &Path) -> u64 {
    let Ok(entries) = fs::read_dir(dir) else {
        return 0;
    };
    entries
        .flatten()
        .map(|e| match e.metadata() {
            Ok(m) if m.is_dir() => size(&e.path()),
            Ok(m) => m.len(),
            Err(_) => 0,
        })
        .sum()
}

/// Cargo's lock files in a build directory (`target/debug`, `target/release`
/// and `target/<triple>/<profile>`).
fn cargo_locks(dir: &Path, depth: u8) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if kind.is_dir() && depth > 0 && !matches!(&*name, "build" | "deps" | "incremental") {
            out.extend(cargo_locks(&entry.path(), depth - 1));
        } else if kind.is_file() && name.starts_with(".cargo") && name.ends_with("lock") {
            out.push(entry.path());
        }
    }
    out
}

/// Empties a build directory unless a build is using it.
fn clean_build(dir: &Path, limit: u64, dry: bool) -> Result<Option<Freed>, String> {
    // Cargo marks the directories it creates; anything else is left alone.
    let real = fs::symlink_metadata(dir).is_ok_and(|m| m.is_dir());
    if !real || !dir.join("CACHEDIR.TAG").is_file() || !dir.join(".rustc_info.json").is_file() {
        return Ok(None);
    }
    let bytes = size(dir);
    if bytes <= limit {
        return Ok(None);
    }
    let mut held = Vec::new();
    for path in cargo_locks(dir, 2) {
        let file = File::open(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        if file.try_lock().is_err() {
            return Err("a build is running; its directory was left alone".into());
        }
        held.push(file);
    }
    if !dry {
        // Windows cannot delete open files.
        if cfg!(windows) {
            held.clear();
        }
        fs::remove_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    drop(held);
    Ok(Some(Freed {
        what: format!("build files in {}", dir.display()),
        bytes,
    }))
}

/// Names the image cache gives its files: 32 hex digits and `.img`.
fn is_cached_image(name: &str) -> bool {
    name.strip_suffix(".img")
        .is_some_and(|n| n.len() == 32 && n.bytes().all(|b| b.is_ascii_hexdigit()))
}

fn clean_images(dir: &Path, now: SystemTime, dry: bool) -> Option<Freed> {
    let mut files: Vec<(SystemTime, u64, PathBuf)> = fs::read_dir(dir)
        .ok()?
        .flatten()
        .filter(|e| is_cached_image(&e.file_name().to_string_lossy()))
        .filter_map(|e| {
            let m = e.metadata().ok().filter(fs::Metadata::is_file)?;
            Some((m.modified().ok()?, m.len(), e.path()))
        })
        .collect();
    files.sort_by_key(|(modified, ..)| std::cmp::Reverse(*modified));
    let (mut kept, mut bytes, mut count) = (0, 0, 0);
    for (modified, len, path) in files {
        let old = now
            .duration_since(modified)
            .is_ok_and(|age| age > IMAGE_AGE);
        if !old && kept + len <= IMAGE_BYTES {
            kept += len;
        } else if dry || fs::remove_file(&path).is_ok() {
            bytes += len;
            count += 1;
        }
    }
    (count > 0).then(|| Freed {
        what: format!("{count} cached images"),
        bytes,
    })
}

/// Automatic copies (`config.toml.bak-20261227-003019`), all but the newest.
fn clean_config_copies(config: &Path, dry: bool) -> Option<Freed> {
    let prefix = format!("{}.bak-", config.file_name()?.to_string_lossy());
    let mut copies: Vec<PathBuf> = fs::read_dir(config.parent()?)
        .ok()?
        .flatten()
        .filter(|e| {
            e.file_name()
                .to_string_lossy()
                .strip_prefix(&prefix)
                .is_some_and(|s| {
                    s.len() == 15 && s.bytes().all(|b| b.is_ascii_digit() || b == b'-')
                })
        })
        .map(|e| e.path())
        .collect();
    // The date in the name sorts them.
    copies.sort();
    copies.truncate(copies.len().saturating_sub(CONFIG_COPIES));
    let mut bytes = 0;
    let mut count = 0;
    for path in copies {
        let len = fs::metadata(&path).map_or(0, |m| m.len());
        if dry || fs::remove_file(&path).is_ok() {
            bytes += len;
            count += 1;
        }
    }
    (count > 0).then(|| Freed {
        what: format!("{count} old copies of the configuration"),
        bytes,
    })
}

fn clean_log(log: &Path, dry: bool) -> Option<Freed> {
    let bytes = fs::metadata(log).ok().filter(fs::Metadata::is_file)?.len();
    if bytes <= LOG_BYTES {
        return None;
    }
    if !dry {
        fs::OpenOptions::new()
            .write(true)
            .open(log)
            .and_then(|f| f.set_len(0))
            .ok()?;
    }
    Some(Freed {
        what: "the log".into(),
        bytes,
    })
}

/// Applies the rules; `dry` only reports. Also returns what could not be
/// cleaned and why.
pub fn apply(rules: &Rules, dry: bool) -> (Vec<Freed>, Option<String>) {
    let mut freed = Vec::new();
    let mut problem = None;
    if let Some(dir) = &rules.build {
        match clean_build(dir, rules.build_limit, dry) {
            Ok(done) => freed.extend(done),
            Err(e) => problem = Some(e),
        }
    }
    freed.extend(clean_images(&rules.images, SystemTime::now(), dry));
    freed.extend(clean_config_copies(&rules.config, dry));
    freed.extend(clean_log(&rules.log, dry));
    (freed, problem)
}

/// `sentri clean [--check] [--all]`.
pub fn run(config_path: &Path, check: bool, all: bool) -> Result<()> {
    let config = sentri_app::Config::load(config_path)?;
    let facts = Facts::gather(config_path);
    let limit = if all { 0 } else { config.updates.max_build_gb };
    let (freed, problem) = apply(&Rules::new(&facts, limit), check);
    for f in &freed {
        println!("  {:>9}  {}", human_bytes(f.bytes), f.what);
    }
    if let Some(problem) = problem {
        println!("  skipped: {problem}");
    }
    let total = human_bytes(freed.iter().map(|f| f.bytes).sum());
    match (freed.is_empty(), check) {
        (true, _) => println!("Nothing to clean."),
        (false, true) => println!("{total} would be freed; run without --check to do it."),
        (false, false) => println!("{total} freed. Your data and configuration were kept."),
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn build_dir(root: &Path) -> PathBuf {
        let dir = root.join("target");
        fs::create_dir_all(dir.join("debug/build")).unwrap();
        fs::write(dir.join("CACHEDIR.TAG"), "").unwrap();
        fs::write(dir.join(".rustc_info.json"), "{}").unwrap();
        fs::write(dir.join("debug/.cargo-lock"), "").unwrap();
        fs::write(dir.join("debug/build/big"), vec![0; 5000]).unwrap();
        dir
    }

    #[test]
    fn build_files_go_only_above_the_limit_and_when_idle() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = build_dir(tmp.path());
        assert_eq!(clean_build(&dir, 10_000, false), Ok(None));
        assert_eq!(clean_build(&dir, 100, true).unwrap().unwrap().bytes, 5002);
        assert!(dir.exists(), "a dry run deletes nothing");

        let lock = File::open(dir.join("debug/.cargo-lock")).unwrap();
        lock.lock().unwrap();
        assert!(clean_build(&dir, 100, false).is_err(), "a build is running");
        assert!(dir.exists());
        drop(lock);
        assert!(clean_build(&dir, 100, false).unwrap().is_some());
        assert!(!dir.exists());
    }

    #[test]
    fn a_directory_cargo_did_not_create_is_never_deleted() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("target");
        fs::create_dir(&dir).unwrap();
        fs::write(dir.join("thesis.txt"), vec![0; 5000]).unwrap();
        assert_eq!(clean_build(&dir, 0, false), Ok(None));
        assert!(dir.join("thesis.txt").exists());
    }

    #[test]
    fn images_go_when_old_and_other_files_stay() {
        let tmp = tempfile::tempdir().unwrap();
        let image = tmp.path().join(format!("{}.img", "a1".repeat(16)));
        fs::write(&image, "x").unwrap();
        fs::write(tmp.path().join("photo.img"), "mine").unwrap();
        let now = SystemTime::now();
        assert_eq!(clean_images(tmp.path(), now, false), None);
        let later = now + IMAGE_AGE + Duration::from_secs(60);
        assert_eq!(clean_images(tmp.path(), later, false).unwrap().bytes, 1);
        assert!(!image.exists());
        assert!(tmp.path().join("photo.img").exists());
    }

    #[test]
    fn the_newest_configuration_copies_stay() {
        let tmp = tempfile::tempdir().unwrap();
        let config = tmp.path().join("config.toml");
        fs::write(&config, "").unwrap();
        for day in 10..18 {
            fs::write(
                tmp.path()
                    .join(format!("config.toml.bak-202612{day}-120000")),
                "x",
            )
            .unwrap();
        }
        fs::write(tmp.path().join("config.toml.bak-mine"), "x").unwrap();
        assert_eq!(clean_config_copies(&config, false).unwrap().bytes, 3);
        assert!(!tmp.path().join("config.toml.bak-20261212-120000").exists());
        assert!(tmp.path().join("config.toml.bak-20261213-120000").exists());
        assert!(tmp.path().join("config.toml.bak-mine").exists());
        assert!(config.exists());
    }

    #[test]
    fn only_a_large_log_is_emptied() {
        let tmp = tempfile::tempdir().unwrap();
        let log = tmp.path().join("sentri.log");
        fs::write(&log, "line").unwrap();
        assert_eq!(clean_log(&log, false), None);
        fs::write(&log, vec![b'x'; 2 * 1024 * 1024]).unwrap();
        assert!(clean_log(&log, false).is_some());
        assert_eq!(fs::metadata(&log).unwrap().len(), 0);
    }
}
