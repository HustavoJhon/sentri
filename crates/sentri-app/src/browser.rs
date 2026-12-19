//! Opening a link in the user's browser, the way each system expects it.
//!
//! | System  | Launcher                                   | No browser when      |
//! |---------|--------------------------------------------|----------------------|
//! | Linux   | `xdg-open`                                 | no `DISPLAY`/Wayland |
//! | macOS   | `open`                                     | an SSH session       |
//! | Windows | `rundll32 url.dll,FileProtocolHandler`     | never                |
//! | Termux  | `termux-open-url` (from `termux-tools`)    | never                |
//!
//! No shell is involved: the URL is one argument, so `&`, `;` or quotes in
//! it are never interpreted. Only `http` and `https` links are opened.
//! When there is no local browser the caller shows the link instead.

use std::ffi::OsString;

/// The kind of system, as far as opening a browser is concerned.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Platform {
    /// Linux and the BSDs: a desktop session with `xdg-open`.
    Unix,
    MacOs,
    Windows,
    /// Android, where SENTRI runs inside Termux.
    Termux,
}

impl Platform {
    pub const fn current() -> Self {
        if cfg!(target_os = "android") {
            Self::Termux
        } else if cfg!(target_os = "macos") {
            Self::MacOs
        } else if cfg!(windows) {
            Self::Windows
        } else {
            Self::Unix
        }
    }
}

/// What about the session decides whether a browser can be shown.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Session {
    /// An X11 or Wayland display is set.
    pub display: bool,
    /// Running over SSH (`SSH_CONNECTION` or `SSH_TTY`).
    pub ssh: bool,
}

impl Session {
    pub fn current() -> Self {
        let set = |name: &str| std::env::var_os(name).is_some_and(|v| !v.is_empty());
        Self {
            display: set("DISPLAY") || set("WAYLAND_DISPLAY"),
            ssh: set("SSH_CONNECTION") || set("SSH_TTY"),
        }
    }
}

/// The command that opens a link.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Launcher {
    pub program: &'static str,
    pub args: Vec<OsString>,
}

#[derive(Debug, thiserror::Error)]
pub enum OpenError {
    #[error("refusing to open a link that is not http or https")]
    NotWeb,
    #[error("no local browser ({0})")]
    NoBrowser(&'static str),
    #[error("could not start {program}: {source}")]
    Spawn {
        program: &'static str,
        source: std::io::Error,
    },
}

impl OpenError {
    /// `true` when the link simply has to be shown instead (SSH, a text
    /// console): not a failure worth reporting as one.
    pub const fn is_no_browser(&self) -> bool {
        matches!(self, Self::NoBrowser(_))
    }
}

/// Whether `url` may be handed to a browser.
pub fn is_web(url: &str) -> bool {
    let lower = url.get(..8).unwrap_or(url).to_ascii_lowercase();
    lower.starts_with("https://") || lower.starts_with("http://")
}

/// How to open `url` here, without running anything.
pub fn launcher(platform: Platform, session: Session, url: &str) -> Result<Launcher, OpenError> {
    if !is_web(url) {
        return Err(OpenError::NotWeb);
    }
    let url = OsString::from(url);
    match platform {
        Platform::Unix if !session.display => Err(OpenError::NoBrowser(
            "no graphical session; SSH or a text console",
        )),
        Platform::Unix => Ok(Launcher {
            program: "xdg-open",
            args: vec![url],
        }),
        Platform::MacOs if session.ssh => Err(OpenError::NoBrowser("an SSH session to this Mac")),
        Platform::MacOs => Ok(Launcher {
            program: "open",
            args: vec![url],
        }),
        Platform::Windows => Ok(Launcher {
            program: "rundll32.exe",
            args: vec!["url.dll,FileProtocolHandler".into(), url],
        }),
        Platform::Termux => Ok(Launcher {
            program: "termux-open-url",
            args: vec![url],
        }),
    }
}

/// Opens `url` in the browser of this system. Returns once the launcher has
/// started; it is reaped in the background so it never lingers.
pub fn open(url: &str) -> Result<(), OpenError> {
    let Launcher { program, args } = launcher(Platform::current(), Session::current(), url)?;
    let mut child = std::process::Command::new(program)
        .args(&args)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .map_err(|source| {
            if source.kind() == std::io::ErrorKind::NotFound && program == "termux-open-url" {
                OpenError::NoBrowser("termux-open-url is missing; run `pkg install termux-tools`")
            } else {
                OpenError::Spawn { program, source }
            }
        })?;
    std::thread::spawn(move || child.wait());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const URL: &str = "https://example.com/a?b=1&c=2";

    fn args(l: &Launcher) -> Vec<&str> {
        l.args.iter().map(|a| a.to_str().unwrap()).collect()
    }

    #[test]
    fn each_platform_has_its_own_launcher() {
        let desktop = Session {
            display: true,
            ssh: false,
        };
        let cases = [
            (Platform::Unix, "xdg-open"),
            (Platform::MacOs, "open"),
            (Platform::Windows, "rundll32.exe"),
            (Platform::Termux, "termux-open-url"),
        ];
        for (platform, program) in cases {
            let l = launcher(platform, desktop, URL).unwrap();
            assert_eq!(l.program, program);
            assert_eq!(args(&l).last(), Some(&URL), "the URL is one argument");
        }
        let win = launcher(Platform::Windows, desktop, URL).unwrap();
        assert_eq!(args(&win), ["url.dll,FileProtocolHandler", URL]);
    }

    #[test]
    fn without_a_local_screen_the_link_is_shown_instead() {
        let ssh = Session {
            display: false,
            ssh: true,
        };
        assert!(
            launcher(Platform::Unix, ssh, URL)
                .unwrap_err()
                .is_no_browser()
        );
        assert!(
            launcher(Platform::MacOs, ssh, URL)
                .unwrap_err()
                .is_no_browser()
        );
        // X11 forwarding over SSH still has a display.
        let forwarded = Session {
            display: true,
            ssh: true,
        };
        assert!(launcher(Platform::Unix, forwarded, URL).is_ok());
        // Termux opens Android's browser even from a text-only session.
        assert!(launcher(Platform::Termux, Session::default(), URL).is_ok());
    }

    #[test]
    fn only_web_links_are_opened() {
        let s = Session {
            display: true,
            ssh: false,
        };
        for bad in ["file:///etc/passwd", "javascript:alert(1)", "ftp://x", ""] {
            assert!(matches!(
                launcher(Platform::Unix, s, bad),
                Err(OpenError::NotWeb)
            ));
        }
        assert!(launcher(Platform::Unix, s, "HTTPS://EXAMPLE.COM").is_ok());
    }
}
