//! Where things live: the exe folder, bundled ffmpeg, config, logs.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

pub const APP_NAME: &str = "Capture Card Viewer";
pub const APP_ID: &str = "ccv";
pub const APP_VERSION: &str = env!("CARGO_PKG_VERSION");
pub const APP_REPO_URL: &str = "https://github.com/manucruzleiva/ccv";

/// Folder that holds ccv.exe.
pub fn app_dir() -> &'static Path {
    static DIR: OnceLock<PathBuf> = OnceLock::new();
    DIR.get_or_init(|| {
        std::env::current_exe()
            .ok()
            .and_then(|p| p.canonicalize().ok())
            .and_then(|p| p.parent().map(Path::to_path_buf))
            .unwrap_or_else(|| PathBuf::from("."))
    })
}

pub fn home_dir() -> PathBuf {
    std::env::var_os("USERPROFILE")
        .or_else(|| std::env::var_os("HOME"))
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."))
}

/// `bin/` with ffmpeg.exe / ffplay.exe: next to the exe, or in the working
/// directory when running a dev build with `cargo run`.
pub fn bin_dir() -> Option<&'static Path> {
    static DIR: OnceLock<Option<PathBuf>> = OnceLock::new();
    DIR.get_or_init(|| {
        let mut cands = vec![app_dir().join("bin")];
        if let Ok(cwd) = std::env::current_dir() {
            cands.push(cwd.join("bin"));
        }
        cands.into_iter().find(|p| p.is_dir()).or_else(bundled::unpack)
    })
    .as_deref()
}

/// The single-file build carries ffmpeg/ffplay inside the exe and unpacks
/// them once per version under %LOCALAPPDATA%\ccv.
#[cfg(feature = "bundled-ffmpeg")]
mod bundled {
    use std::path::PathBuf;

    // Deflated by build.rs.
    static FILES: [(&str, &[u8]); 2] = [
        ("ffmpeg.exe", include_bytes!(concat!(env!("OUT_DIR"), "/ffmpeg.exe.deflate"))),
        ("ffplay.exe", include_bytes!(concat!(env!("OUT_DIR"), "/ffplay.exe.deflate"))),
    ];

    pub fn unpack() -> Option<PathBuf> {
        let base = std::env::var_os("LOCALAPPDATA").map(PathBuf::from).unwrap_or_else(std::env::temp_dir).join(super::APP_ID);
        let dir = base.join(format!("ffmpeg-{}", super::APP_VERSION));
        std::fs::create_dir_all(&dir).ok()?;
        for (name, packed) in FILES {
            let dst = dir.join(name);
            // A finished unpack is renamed into place, so existing means complete.
            if dst.is_file() {
                continue;
            }
            let bytes = miniz_oxide::inflate::decompress_to_vec(packed).ok()?;
            let part = dir.join(format!("{name}.part"));
            std::fs::write(&part, bytes).ok()?;
            std::fs::rename(&part, &dst).ok()?;
        }
        // Old versions' copies are dead weight (~100 MB each).
        if let Ok(entries) = std::fs::read_dir(&base) {
            for e in entries.flatten() {
                let n = e.file_name().to_string_lossy().into_owned();
                if n.starts_with("ffmpeg-") && e.path() != dir {
                    let _ = std::fs::remove_dir_all(e.path());
                }
            }
        }
        Some(dir)
    }

    #[cfg(test)]
    #[test]
    fn unpacks_what_was_packed() {
        let dir = unpack().unwrap();
        for name in ["ffmpeg.exe", "ffplay.exe"] {
            let want = std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/bin/").to_string() + name).unwrap();
            assert_eq!(std::fs::read(dir.join(name)).unwrap(), want);
        }
    }
}

#[cfg(not(feature = "bundled-ffmpeg"))]
mod bundled {
    pub fn unpack() -> Option<std::path::PathBuf> {
        None
    }
}

/// How this copy was distributed; decides which release asset the updater
/// downloads. Same names as the Python build so old configs and the release
/// workflow keep meaning the same thing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InstallMode {
    /// `cargo run` / debug build: no auto-update.
    Source,
    /// Installed with ccv-setup.exe (Inno Setup leaves unins000.exe).
    Installed,
    /// Unzipped ccv-portable.zip: ccv.exe + bin/ side by side.
    PortableDir,
    /// The lone ccv.exe.
    PortableExe,
}

pub fn detect_install_mode(dir: &Path, debug_build: bool) -> InstallMode {
    if debug_build {
        InstallMode::Source
    } else if dir.join("unins000.exe").exists() {
        InstallMode::Installed
    } else if dir.join("bin").is_dir() || dir.join("_internal").is_dir() {
        InstallMode::PortableDir
    } else {
        InstallMode::PortableExe
    }
}

pub fn install_mode() -> InstallMode {
    detect_install_mode(app_dir(), cfg!(debug_assertions))
}

/// `ccv.portable` next to the exe keeps the config beside it (pendrive mode).
pub fn is_portable_data() -> bool {
    app_dir().join(format!("{APP_ID}.portable")).exists()
}

pub fn home_config_path() -> PathBuf {
    home_dir().join(format!(".{APP_ID}.json"))
}

pub fn config_path() -> PathBuf {
    if is_portable_data() {
        app_dir().join(format!("{APP_ID}.json"))
    } else {
        home_config_path()
    }
}

/// One-time moves kept from the Python app: the pre-rename config file, and
/// seeding a fresh portable config from the profile one (copy, not move).
pub fn migrate_legacy_config() {
    let home = home_config_path();
    let legacy = home_dir().join(".switch_capture.json");
    if legacy.exists() && !home.exists() {
        let _ = std::fs::rename(&legacy, &home);
    }
    let cfg = config_path();
    if is_portable_data() && !cfg.exists() && home.exists() {
        let _ = std::fs::copy(&home, &cfg);
    }
}

/// Scratch folder for logs and the rolling preview frame. Always writable,
/// unlike the install folder can be.
pub fn work_dir() -> PathBuf {
    let d = std::env::temp_dir().join(APP_ID);
    let _ = std::fs::create_dir_all(&d);
    d
}

pub fn latest_frame_path() -> PathBuf {
    work_dir().join("latest_frame.png")
}

pub fn log_path(name: &str) -> PathBuf {
    work_dir().join(format!("last_{name}.log"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn install_mode_detection() {
        let tmp = std::env::temp_dir().join(format!("ccv-mode-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&tmp).unwrap();
        assert_eq!(detect_install_mode(&tmp, true), InstallMode::Source);
        assert_eq!(detect_install_mode(&tmp, false), InstallMode::PortableExe);
        std::fs::create_dir(tmp.join("bin")).unwrap();
        assert_eq!(detect_install_mode(&tmp, false), InstallMode::PortableDir);
        std::fs::write(tmp.join("unins000.exe"), b"").unwrap();
        assert_eq!(detect_install_mode(&tmp, false), InstallMode::Installed);
        std::fs::remove_dir_all(&tmp).unwrap();
    }
}
