//! Default locations of configuration and data (XDG on Linux).

use std::path::PathBuf;

use directories::ProjectDirs;

/// Environment variable overriding the configuration file path.
pub const CONFIG_ENV: &str = "SENTRI_CONFIG";

fn dirs() -> Option<ProjectDirs> {
    ProjectDirs::from("", "", "sentri")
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
        |d| d.data_dir().join("sentri.db"),
    )
}

/// `~/.local/share/sentri`: database, logs and the install record.
pub fn data_dir() -> PathBuf {
    dirs().map_or_else(|| PathBuf::from("."), |d| d.data_dir().to_path_buf())
}

/// Written by `install.sh`: how and where SENTRI was installed.
pub fn install_receipt() -> PathBuf {
    data_dir().join("install.receipt")
}
