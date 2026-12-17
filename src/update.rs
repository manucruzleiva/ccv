//! In-app updates from GitHub Releases. Same contract as the Python build:
//! fixed asset names, the asset is picked by install mode, and nothing is
//! installed unless its SHA-256 matches the release's SHA256SUMS.txt.
//! HTTP goes through Windows' own curl.exe, which keeps TLS out of the exe.

use crate::ffmpeg::command;
use crate::paths::{self, InstallMode, APP_ID, APP_REPO_URL, APP_VERSION};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::Stdio;

pub const CHECK_INTERVAL_S: f64 = 12.0 * 3600.0;
const API_LATEST: &str = "https://api.github.com/repos/manucruzleiva/ccv/releases/latest";
pub const ASSET_SETUP: &str = "ccv-setup.exe";
pub const ASSET_PORTABLE_ZIP: &str = "ccv-portable.zip";
pub const ASSET_ONEFILE: &str = "ccv.exe";
pub const ASSET_SUMS: &str = "SHA256SUMS.txt";

#[derive(Debug, Clone)]
pub struct Release {
    pub version: String,
    pub url: String,
    /// name -> (download url, size in bytes)
    pub assets: HashMap<String, (String, u64)>,
}

/// "v0.8.0" / "0.8.0" -> (0, 8, 0). Pre-releases never count as updates.
pub fn parse_version(s: &str) -> Option<(u32, u32, u32)> {
    let mut it = s.trim().trim_start_matches('v').split('.');
    let v = (it.next()?.parse().ok()?, it.next()?.parse().ok()?, it.next()?.parse().ok()?);
    it.next().is_none().then_some(v)
}

pub fn is_newer(remote: &str, local: &str) -> bool {
    matches!((parse_version(remote), parse_version(local)), (Some(r), Some(l)) if r > l)
}

/// sha256sum format: "<hex>  <name>" or "<hex> *<name>".
pub fn parse_sha256sums(text: &str) -> HashMap<String, String> {
    text.lines()
        .filter_map(|l| {
            let (hash, name) = l.trim().split_once(char::is_whitespace)?;
            (hash.len() == 64 && hash.chars().all(|c| c.is_ascii_hexdigit()))
                .then(|| (name.trim().trim_start_matches('*').to_string(), hash.to_lowercase()))
        })
        .collect()
}

pub fn asset_for(mode: InstallMode) -> Option<&'static str> {
    match mode {
        InstallMode::Installed => Some(ASSET_SETUP),
        InstallMode::PortableDir => Some(ASSET_PORTABLE_ZIP),
        InstallMode::PortableExe => Some(ASSET_ONEFILE),
        InstallMode::Source => None,
    }
}

fn curl() -> std::process::Command {
    let mut c = command("curl.exe");
    if !cfg!(windows) {
        c = command("curl");
    }
    c.args(["-fsSL", "--retry", "2", "-A", &format!("{APP_ID}/{APP_VERSION} (+{APP_REPO_URL})")]);
    c.stdin(Stdio::null());
    c
}

fn get_text(url: &str, timeout_s: u32) -> Result<String, String> {
    let o = curl()
        .args(["--max-time", &timeout_s.to_string(), "-H", "Accept: application/vnd.github+json", url])
        .output()
        .map_err(|e| format!("curl: {e}"))?;
    if !o.status.success() {
        return Err(String::from_utf8_lossy(&o.stderr).trim().to_string());
    }
    Ok(String::from_utf8_lossy(&o.stdout).into_owned())
}

pub fn parse_release(json: &str) -> Result<Release, String> {
    let v: serde_json::Value = serde_json::from_str(json).map_err(|e| e.to_string())?;
    let tag = v["tag_name"].as_str().unwrap_or_default();
    let assets = v["assets"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|a| {
            Some((a["name"].as_str()?.to_string(), (a["browser_download_url"].as_str()?.to_string(), a["size"].as_u64().unwrap_or(0))))
        })
        .collect();
    Ok(Release {
        version: tag.trim_start_matches('v').to_string(),
        url: v["html_url"].as_str().unwrap_or(&format!("{APP_REPO_URL}/releases/latest")).to_string(),
        assets,
    })
}

pub fn check_latest() -> Result<Release, String> {
    parse_release(&get_text(API_LATEST, 8)?)
}

pub fn sha256_file(p: &Path) -> std::io::Result<String> {
    let mut f = std::fs::File::open(p)?;
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 1 << 20];
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    Ok(h.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

pub fn work_dir() -> PathBuf {
    std::env::temp_dir().join(format!("{APP_ID}-update"))
}

/// Downloads this copy's asset and verifies it. `progress(done, total)` is
/// called about every 200 ms.
pub fn download(rel: &Release, mut progress: impl FnMut(u64, u64)) -> Result<PathBuf, String> {
    let name = asset_for(paths::install_mode()).ok_or("Esta copia no se puede actualizar automaticamente.")?;
    let (url, size) = rel.assets.get(name).cloned().ok_or(format!("La release v{} no incluye {name}.", rel.version))?;
    let (sums_url, _) = rel.assets.get(ASSET_SUMS).ok_or(format!("La release v{} no incluye {ASSET_SUMS}.", rel.version))?;
    let expected = parse_sha256sums(&get_text(sums_url, 15)?).remove(name).ok_or(format!("{ASSET_SUMS} no lista {name}."))?;

    let dir = work_dir();
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let dest = dir.join(name);
    let part = dir.join(format!("{name}.part"));
    let mut child = curl()
        .args(["--max-time", "1800", "-o"])
        .arg(&part)
        .arg(&url)
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("curl: {e}"))?;
    let status = loop {
        if let Some(s) = child.try_wait().map_err(|e| e.to_string())? {
            break s;
        }
        progress(std::fs::metadata(&part).map_or(0, |m| m.len()), size);
        std::thread::sleep(std::time::Duration::from_millis(200));
    };
    if !status.success() {
        let mut err = String::new();
        if let Some(mut e) = child.stderr.take() {
            let _ = e.read_to_string(&mut err);
        }
        let _ = std::fs::remove_file(&part);
        return Err(format!("descarga fallida: {}", err.trim()));
    }
    if sha256_file(&part).map_err(|e| e.to_string())? != expected {
        let _ = std::fs::remove_file(&part);
        return Err("El archivo descargado no coincide con su SHA-256; se descarto por seguridad.".into());
    }
    std::fs::rename(&part, &dest).map_err(|e| e.to_string())?;
    Ok(dest)
}

fn ps_quote(p: impl AsRef<std::ffi::OsStr>) -> String {
    format!("'{}'", p.as_ref().to_string_lossy().replace('\'', "''"))
}

/// The PowerShell helper that waits for CCV to exit, swaps the files (or
/// runs the installer silently) and starts CCV again, old or new.
pub fn apply_script(downloaded: &Path, mode: InstallMode, exe: &Path, pid: u32) -> Result<String, String> {
    let work = downloaded.parent().unwrap_or(Path::new("."));
    let mut l = vec![
        "$ErrorActionPreference = 'Stop'".to_string(),
        format!("$log = {}", ps_quote(work.join("update.log"))),
        "function Log($m) { Add-Content -Path $log -Value \"$(Get-Date -Format s) $m\" }".into(),
        format!("try {{ Wait-Process -Id {pid} -Timeout 60 -ErrorAction SilentlyContinue }} catch {{}}"),
        "Start-Sleep -Milliseconds 500".into(),
        "try {".into(),
    ];
    match mode {
        InstallMode::Installed => l.extend([
            format!("  $p = Start-Process -FilePath {} -ArgumentList '/SILENT','/SUPPRESSMSGBOXES','/NORESTART','/SP-' -Wait -PassThru", ps_quote(downloaded)),
            "  Log \"setup exit code $($p.ExitCode)\"".into(),
        ]),
        InstallMode::PortableExe => l.extend([
            "  $ok = $false".into(),
            "  for ($i = 0; $i -lt 20 -and -not $ok; $i++) {".into(),
            format!("    try {{ Move-Item -Force {} {}; $ok = $true }}", ps_quote(downloaded), ps_quote(exe)),
            "    catch { Start-Sleep -Milliseconds 500 }".into(),
            "  }".into(),
            "  if (-not $ok) { throw 'could not replace the exe (still in use)' }".into(),
        ]),
        InstallMode::PortableDir => {
            let app = exe.parent().unwrap_or(Path::new("."));
            l.extend([
                format!("  $stage = {}", ps_quote(work.join("portable"))),
                format!("  $app = {}", ps_quote(app)),
                "  if (Test-Path $stage) { Remove-Item -Recurse -Force $stage }".into(),
                format!("  Expand-Archive -Force -Path {} -DestinationPath $stage", ps_quote(downloaded)),
                // The zip may hold the files at its root or inside ccv/.
                format!("  if (Test-Path (Join-Path $stage '{APP_ID}\\{APP_ID}.exe')) {{ $stage = Join-Path $stage '{APP_ID}' }}"),
                // Keep the current exe and bin/ until the copy succeeded. The
                // portable config (ccv.json) isn't in the zip, so it survives.
                "  $moved = @()".into(),
                "  foreach ($n in @('ccv.exe', 'bin', '_internal')) {".into(),
                "    $p = Join-Path $app $n".into(),
                "    if (Test-Path \"$p.old\") { Remove-Item -Recurse -Force \"$p.old\" }".into(),
                "    if (Test-Path $p) { Rename-Item $p \"$n.old\"; $moved += $n }".into(),
                "  }".into(),
                "  try {".into(),
                "    Copy-Item -Recurse -Force (Join-Path $stage '*') $app".into(),
                "    foreach ($n in $moved) { Remove-Item -Recurse -Force (Join-Path $app \"$n.old\") -ErrorAction SilentlyContinue }".into(),
                "  } catch {".into(),
                "    foreach ($n in $moved) {".into(),
                "      $p = Join-Path $app $n".into(),
                "      if (Test-Path $p) { Remove-Item -Recurse -Force $p }".into(),
                "      Rename-Item \"$p.old\" $n".into(),
                "    }".into(),
                "    throw".into(),
                "  }".into(),
            ]);
        }
        InstallMode::Source => return Err("Esta copia no se puede actualizar automaticamente.".into()),
    }
    l.extend([
        "  Log 'update ok'".into(),
        "} catch { Log \"update FAILED: $_\" }".into(),
        format!("Start-Process -FilePath {}", ps_quote(exe)),
    ]);
    Ok(l.join("\r\n") + "\r\n")
}

/// Starts the helper; the caller must close CCV right after.
pub fn apply(downloaded: &Path) -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let script = apply_script(downloaded, paths::install_mode(), &exe, std::process::id())?;
    let path = downloaded.with_file_name("apply_update.ps1");
    // BOM: Windows PowerShell 5.1 reads BOM-less scripts as ANSI and mangles non-ASCII paths.
    let mut bytes = vec![0xEF, 0xBB, 0xBF];
    bytes.extend_from_slice(script.as_bytes());
    std::fs::write(&path, bytes).map_err(|e| e.to_string())?;
    command("powershell")
        .args(["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-WindowStyle", "Hidden", "-File"])
        .arg(&path)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map(|_| ())
        .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions() {
        assert_eq!(parse_version("v1.0.0"), Some((1, 0, 0)));
        assert_eq!(parse_version("0.8.0-rc1"), None);
        assert_eq!(parse_version("1.0"), None);
        assert!(is_newer("v1.0.0", "0.8.0"));
        assert!(!is_newer("0.8.0", "0.8.0"));
        assert!(!is_newer("1.1.0-beta", "1.0.0"));
    }

    #[test]
    fn sums() {
        let h = "a".repeat(64);
        let m = parse_sha256sums(&format!("{h}  ccv.exe\n{h} *ccv-setup.exe\nnot a line\n"));
        assert_eq!(m["ccv.exe"], h);
        assert_eq!(m["ccv-setup.exe"], h);
        assert_eq!(m.len(), 2);
    }

    #[test]
    fn release_json() {
        let r = parse_release(r#"{"tag_name":"v1.0.0","html_url":"https://x/r","assets":[
            {"name":"ccv.exe","browser_download_url":"https://x/ccv.exe","size":5}]}"#).unwrap();
        assert_eq!(r.version, "1.0.0");
        assert_eq!(r.assets["ccv.exe"], ("https://x/ccv.exe".to_string(), 5));
    }

    #[test]
    fn sha() {
        let p = std::env::temp_dir().join(format!("ccv-sha-{}", std::process::id()));
        std::fs::write(&p, b"abc").unwrap();
        assert_eq!(sha256_file(&p).unwrap(), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
        std::fs::remove_file(p).unwrap();
    }

    #[test]
    fn scripts_quote_paths() {
        let s = apply_script(Path::new("C:/t/ccv-portable.zip"), InstallMode::PortableDir, Path::new("C:/O'Neil/ccv.exe"), 7).unwrap();
        assert!(s.contains("Wait-Process -Id 7"));
        assert!(s.contains("'C:/O''Neil'"));
        assert!(s.ends_with("Start-Process -FilePath 'C:/O''Neil/ccv.exe'\r\n"));
        assert!(apply_script(Path::new("x"), InstallMode::Source, Path::new("y"), 1).is_err());
    }
}
