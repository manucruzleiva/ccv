//! Finding and talking to ffmpeg / ffplay, and parsing what they print.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::process::{Command, Stdio};

/// Bundled `bin/<name>.exe` when present, otherwise the bare name (PATH).
pub fn tool(name: &str) -> PathBuf {
    if let Some(dir) = crate::paths::bin_dir() {
        for file in [format!("{name}.exe"), name.to_string()] {
            let p = dir.join(file);
            if p.is_file() {
                return p;
            }
        }
    }
    PathBuf::from(name)
}

/// A Command that never flashes a console window on Windows.
pub fn command(program: impl AsRef<std::ffi::OsStr>) -> Command {
    #[allow(unused_mut)]
    let mut c = Command::new(program);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        c.creation_flags(CREATE_NO_WINDOW);
    }
    c
}

fn runs(name: &str) -> bool {
    command(tool(name))
        .arg("-version")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

/// Names of ffmpeg / ffplay that can't be started.
pub fn missing_tools() -> Vec<&'static str> {
    ["ffmpeg", "ffplay"].into_iter().filter(|t| !runs(t)).collect()
}

/// Output of an ffmpeg probe; ffmpeg prints device info on stderr and
/// exits non-zero, which is expected here.
fn probe(args: &[&str]) -> String {
    match command(tool("ffmpeg")).args(args).stdin(Stdio::null()).output() {
        Ok(o) => {
            let mut s = String::from_utf8_lossy(&o.stderr).into_owned();
            s.push_str(&String::from_utf8_lossy(&o.stdout));
            s
        }
        Err(_) => String::new(),
    }
}

/// (video, audio) DirectShow device names.
pub fn list_dshow_devices() -> (Vec<String>, Vec<String>) {
    parse_dshow_devices(&probe(&[
        "-hide_banner", "-list_devices", "true", "-f", "dshow", "-i", "dummy",
    ]))
}

fn quoted(line: &str) -> Option<(&str, &str)> {
    let start = line.find('"')? + 1;
    let len = line[start..].find('"')?;
    Some((&line[start..start + len], &line[start + len + 1..]))
}

fn push_unique(v: &mut Vec<String>, s: &str) {
    if !v.iter().any(|x| x == s) {
        v.push(s.to_string());
    }
}

pub fn parse_dshow_devices(out: &str) -> (Vec<String>, Vec<String>) {
    let (mut video, mut audio) = (Vec::new(), Vec::new());
    // ffmpeg >= 4.4: `[dshow @ ..] "Name" (video)`
    for line in out.lines() {
        if let Some((name, rest)) = quoted(line) {
            match rest.trim_start() {
                r if r.starts_with("(video)") => push_unique(&mut video, name),
                r if r.starts_with("(audio)") => push_unique(&mut audio, name),
                _ => {}
            }
        }
    }
    if video.is_empty() && audio.is_empty() {
        // Older builds: a heading per kind, then one quoted name per line.
        let mut kind = None;
        for line in out.lines() {
            if line.contains("DirectShow video devices") {
                kind = Some(true);
                continue;
            }
            if line.contains("DirectShow audio devices") {
                kind = Some(false);
                continue;
            }
            if line.contains("Alternative name") {
                continue;
            }
            match (kind, quoted(line)) {
                (Some(true), Some((n, _))) => push_unique(&mut video, n),
                (Some(false), Some((n, _))) => push_unique(&mut audio, n),
                _ => {}
            }
        }
    }
    (video, audio)
}

/// `{"1920x1080": 60.0, ...}`: highest fps the card offers per resolution.
pub fn query_supported_formats(device: &str) -> BTreeMap<String, f64> {
    if device.is_empty() {
        return BTreeMap::new();
    }
    let input = format!("video={device}");
    parse_formats(&probe(&[
        "-hide_banner", "-f", "dshow", "-list_options", "true", "-i", &input,
    ]))
}

pub fn parse_formats(out: &str) -> BTreeMap<String, f64> {
    let mut formats = BTreeMap::new();
    for line in out.lines() {
        let Some(i) = line.find("max s=") else { continue };
        let mut toks = line[i + "max s=".len()..].split_whitespace();
        let (Some(res), Some(fps)) = (toks.next(), toks.next()) else { continue };
        let Some(fps) = fps.strip_prefix("fps=").and_then(|f| f.parse::<f64>().ok()) else {
            continue;
        };
        if parse_res(res).is_none() {
            continue;
        }
        let e = formats.entry(res.to_string()).or_insert(fps);
        if *e < fps {
            *e = fps;
        }
    }
    formats
}

/// "1920x1080" -> (1920, 1080)
pub fn parse_res(res: &str) -> Option<(u32, u32)> {
    let (w, h) = res.split_once('x')?;
    Some((w.parse().ok()?, h.parse().ok()?))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Gpu {
    Nvidia,
    Amd,
    Intel,
    Unknown,
}

impl Gpu {
    pub fn name(self) -> &'static str {
        match self {
            Gpu::Nvidia => "nvidia",
            Gpu::Amd => "amd",
            Gpu::Intel => "intel",
            Gpu::Unknown => "unknown",
        }
    }
}

pub fn detect_gpu() -> Gpu {
    if let Ok(o) = command("nvidia-smi").arg("-L").stdin(Stdio::null()).output() {
        if o.status.success() && String::from_utf8_lossy(&o.stdout).contains("GPU") {
            return Gpu::Nvidia;
        }
    }
    // wmic is gone from current Windows 11 installs; CIM is the supported way.
    let o = command("powershell")
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            "(Get-CimInstance Win32_VideoController).Name",
        ])
        .stdin(Stdio::null())
        .output();
    match o {
        Ok(o) => gpu_from_names(&String::from_utf8_lossy(&o.stdout)),
        Err(_) => Gpu::Unknown,
    }
}

pub fn gpu_from_names(names: &str) -> Gpu {
    let s = names.to_lowercase();
    let any = |keys: &[&str]| keys.iter().any(|k| s.contains(k));
    if any(&["nvidia", "geforce", "rtx", "gtx", "quadro"]) {
        Gpu::Nvidia
    } else if any(&["amd", "radeon"]) {
        Gpu::Amd
    } else if s.contains("intel") {
        Gpu::Intel
    } else {
        Gpu::Unknown
    }
}

/// The error lines worth showing from an ffmpeg/ffplay log (last 6, deduped).
/// Broken-pipe noise from closing ffplay is ignored.
pub fn extract_error(log: &str) -> String {
    const BENIGN: [&str; 2] = ["broken pipe", "error code: -32"];
    const KEYS: [&str; 8] = [
        "could not", "i/o error", "no such", "failed", "invalid", "unsupported", "error",
        "permission",
    ];
    let mut out: Vec<&str> = Vec::new();
    for line in log.lines().map(str::trim).filter(|l| !l.is_empty()) {
        let low = line.to_lowercase();
        if BENIGN.iter().any(|b| low.contains(b)) || !KEYS.iter().any(|k| low.contains(k)) {
            continue;
        }
        if !out.contains(&line) {
            out.push(line);
        }
    }
    let skip = out.len().saturating_sub(6);
    out[skip..].join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn devices_new_format() {
        let out = r#"[dshow @ 0x1] "USB Video" (video)
[dshow @ 0x1]   Alternative name "@device_pnp_\\?\usb#vid"
[dshow @ 0x1] "Digital Audio Interface (USB Digital Audio)" (audio)
[dshow @ 0x1] "USB Video" (video)
dummy: Immediate exit requested"#;
        let (v, a) = parse_dshow_devices(out);
        assert_eq!(v, ["USB Video"]);
        assert_eq!(a, ["Digital Audio Interface (USB Digital Audio)"]);
    }

    #[test]
    fn devices_old_format() {
        let out = "[dshow @ 0x1] DirectShow video devices\n[dshow @ 0x1]  \"Cam\"\n\
                   [dshow @ 0x1]     Alternative name \"@dev\"\n\
                   [dshow @ 0x1] DirectShow audio devices\n[dshow @ 0x1]  \"Mic\"\n";
        assert_eq!(parse_dshow_devices(out), (vec!["Cam".into()], vec!["Mic".into()]));
    }

    #[test]
    fn formats() {
        let out = "[dshow @ 0x1]   vcodec=mjpeg  min s=1920x1080 fps=5 max s=1920x1080 fps=30\n\
                   [dshow @ 0x1]   vcodec=mjpeg  min s=1280x720 fps=5 max s=1280x720 fps=60.0002\n\
                   [dshow @ 0x1]   pixel_format=yuyv422  min s=1920x1080 fps=5 max s=1920x1080 fps=60\n";
        let f = parse_formats(out);
        assert_eq!(f["1920x1080"], 60.0);
        assert!((f["1280x720"] - 60.0002).abs() < 1e-9);
        assert_eq!(f.len(), 2);
    }

    #[test]
    fn errors() {
        let log = "frame=1\nCould not set video options\nav_interleaved_write_frame(): Broken pipe\n\
                   Could not set video options\nError opening input: I/O error\n";
        assert_eq!(
            extract_error(log),
            "Could not set video options\nError opening input: I/O error"
        );
        assert_eq!(extract_error(""), "");
    }

    #[test]
    fn gpu_names() {
        assert_eq!(gpu_from_names("NVIDIA GeForce RTX 4070\r\n"), Gpu::Nvidia);
        assert_eq!(gpu_from_names("AMD Radeon(TM) Graphics"), Gpu::Amd);
        assert_eq!(gpu_from_names("Intel(R) UHD Graphics 770"), Gpu::Intel);
        assert_eq!(gpu_from_names(""), Gpu::Unknown);
    }
}
