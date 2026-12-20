//! Default locations of configuration, data and cache, following each
//! system's convention (the `directories` crate):
//!
//! | System          | Configuration                       | Data (database, log)                  | Cache                          |
//! |-----------------|-------------------------------------|---------------------------------------|--------------------------------|
//! | Linux, Termux   | `$XDG_CONFIG_HOME/sentri` (`~/.config/sentri`) | `$XDG_DATA_HOME/sentri` (`~/.local/share/sentri`) | `$XDG_CACHE_HOME/sentri` (`~/.cache/sentri`) |
//! | macOS           | `~/Library/Application Support/sentri` | `~/Library/Application Support/sentri` | `~/Library/Caches/sentri`   |
//! | Windows         | `%APPDATA%\sentri\config`           | `%LOCALAPPDATA%\sentri\data`          | `%LOCALAPPDATA%\sentri\cache`  |
//!
//! Data uses the *local* data directory: on Windows that keeps the database
//! out of the roaming profile, and everywhere else it is the same directory
//! SENTRI has always used, so existing installations keep their data.
//! Nothing is ever stored next to the binary.

use std::path::PathBuf;

use directories::ProjectDirs;

/// Environment variable overriding the configuration file path.
pub const CONFIG_ENV: &str = "SENTRI_CONFIG";

fn dirs() -> Option<ProjectDirs> {
    ProjectDirs::from("", "", "sentri")
}

/// `~/.config/sentri` (see the table above for other systems).
pub fn config_dir() -> PathBuf {
    dirs().map_or_else(|| PathBuf::from("."), |d| d.config_dir().to_path_buf())
}

/// `~/.config/sentri/config.toml` unless `SENTRI_CONFIG` is set.
pub fn config_file() -> PathBuf {
    std::env::var_os(CONFIG_ENV).map_or_else(
        || {
            dirs().map_or_else(
                || PathBuf::from("sentri.toml"),
                |d| d.config_dir().join("config.toml"),
            )
        },
        PathBuf::from,
    )
}

/// `~/.local/share/sentri/sentri.db`.
pub fn default_database() -> PathBuf {
    dirs().map_or_else(
        || PathBuf::from("sentri.db"),
        |d| d.data_local_dir().join("sentri.db"),
    )
}

/// `~/.local/share/sentri`: database, logs and the install record.
pub fn data_dir() -> PathBuf {
    dirs().map_or_else(|| PathBuf::from("."), |d| d.data_local_dir().to_path_buf())
}

/// `~/.cache/sentri`: downloaded images, GitHub responses.
pub fn cache_dir() -> PathBuf {
    dirs().map_or_else(
        || PathBuf::from(".sentri-cache"),
        |d| d.cache_dir().to_path_buf(),
    )
}

/// Written by the installer: how and where SENTRI was installed.
pub fn install_receipt() -> PathBuf {
    data_dir().join("install.receipt")
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    /// Linux users who installed earlier versions keep their files: the
    /// locations must not move.
    #[test]
    fn linux_locations_are_the_xdg_ones_used_so_far() {
        let Some(home) = std::env::var_os("HOME").map(std::path::PathBuf::from) else {
            return;
        };
        let xdg = |var: &str, default: &str| {
            std::env::var_os(var)
                .map(std::path::PathBuf::from)
                .filter(|p| p.is_absolute())
                .unwrap_or_else(|| home.join(default))
                .join("sentri")
        };
        assert_eq!(super::data_dir(), xdg("XDG_DATA_HOME", ".local/share"));
        assert_eq!(
            super::default_database(),
            xdg("XDG_DATA_HOME", ".local/share").join("sentri.db")
        );
        assert_eq!(super::config_dir(), xdg("XDG_CONFIG_HOME", ".config"));
        assert_eq!(super::cache_dir(), xdg("XDG_CACHE_HOME", ".cache"));
    }
}
