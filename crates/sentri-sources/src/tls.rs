//! Trusted certificate roots for HTTPS.
//!
//! Everywhere but Android, `reqwest` asks the operating system to verify
//! certificates (Keychain, the Windows store, the distribution's bundle).
//! On Android that verifier needs a handle to the Java VM, which a terminal
//! program in Termux does not have: it would stop SENTRI at the first HTTPS
//! request. There SENTRI trusts the roots it finds in files instead, in this
//! order:
//!
//! 1. the file named by `SSL_CERT_FILE`;
//! 2. Termux's bundle, `$PREFIX/etc/tls/cert.pem` (package `ca-certificates`);
//! 3. Android's own store, `/system/etc/security/cacerts` (one PEM per file).

use std::path::{Path, PathBuf};

use reqwest::{Certificate, ClientBuilder};

/// Applies this system's trusted roots to `builder` (a no-op except on
/// Android).
pub fn platform_roots(builder: ClientBuilder) -> ClientBuilder {
    if cfg!(target_os = "android") {
        let roots = roots_from(&android_candidates());
        if roots.is_empty() {
            tracing::warn!(
                "no CA certificates found; HTTPS will fail. In Termux: pkg install ca-certificates"
            );
        }
        builder.tls_certs_only(roots)
    } else {
        builder
    }
}

/// Where Android keeps CA certificates, most specific first.
fn android_candidates() -> Vec<PathBuf> {
    let mut paths = Vec::new();
    if let Some(file) = std::env::var_os("SSL_CERT_FILE").filter(|v| !v.is_empty()) {
        paths.push(PathBuf::from(file));
    }
    let prefix = std::env::var_os("PREFIX")
        .filter(|v| !v.is_empty())
        .map_or_else(
            || PathBuf::from("/data/data/com.termux/files/usr"),
            PathBuf::from,
        );
    paths.push(prefix.join("etc/tls/cert.pem"));
    paths.push(PathBuf::from("/system/etc/security/cacerts"));
    paths
}

/// The certificates of the first candidate that holds any: a PEM bundle, or
/// a directory of PEM files. Unreadable or malformed files are skipped.
pub fn roots_from(candidates: &[PathBuf]) -> Vec<Certificate> {
    candidates
        .iter()
        .map(|path| {
            if path.is_dir() {
                std::fs::read_dir(path)
                    .into_iter()
                    .flatten()
                    .flatten()
                    .flat_map(|entry| from_file(&entry.path()))
                    .collect()
            } else {
                from_file(path)
            }
        })
        .find(|roots: &Vec<Certificate>| !roots.is_empty())
        .unwrap_or_default()
}

fn from_file(path: &Path) -> Vec<Certificate> {
    std::fs::read(path)
        .ok()
        .and_then(|bytes| Certificate::from_pem_bundle(&bytes).ok())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::roots_from;

    const ROOT: &[u8] = include_bytes!("testdata/isrg-root-x1.pem");

    #[test]
    fn the_first_location_with_certificates_wins() {
        let dir = tempfile::tempdir().unwrap();
        let missing = dir.path().join("missing.pem");
        let empty = dir.path().join("empty.pem");
        std::fs::write(&empty, b"").unwrap();
        let bundle = dir.path().join("bundle.pem");
        std::fs::write(&bundle, [ROOT, ROOT].concat()).unwrap();

        assert_eq!(roots_from(&[missing.clone(), empty, bundle]).len(), 2);
        assert!(roots_from(&[missing]).is_empty());
    }

    #[test]
    fn a_directory_of_pem_files_like_android_s_store() {
        let dir = tempfile::tempdir().unwrap();
        // Android's files carry a text dump of the certificate after the PEM.
        let mut annotated = ROOT.to_vec();
        annotated.extend_from_slice(b"Certificate:\n    Data:\n        Version: 3 (0x2)\n");
        std::fs::write(dir.path().join("6187b673.0"), &annotated).unwrap();
        std::fs::write(dir.path().join("a1b2c3d4.0"), ROOT).unwrap();
        std::fs::write(dir.path().join("broken.0"), b"not a certificate").unwrap();

        assert_eq!(roots_from(&[dir.path().to_path_buf()]).len(), 2);
    }
}
