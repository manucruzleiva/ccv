//! Desktop shortcut via the WScript.Shell COM object (through PowerShell).

use crate::ffmpeg::command;
use crate::paths::{app_dir, home_dir, APP_NAME};
use std::process::Stdio;

fn ps_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "''"))
}

pub fn make_shortcut() -> Result<String, String> {
    let home = home_dir();
    let desktop = [home.join("Desktop"), home.join("OneDrive").join("Desktop")]
        .into_iter()
        .find(|d| d.is_dir())
        .ok_or("No se encontro la carpeta Escritorio.")?;
    let lnk = desktop.join(format!("{APP_NAME}.lnk"));
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let (lnk, exe, dir) = (lnk.to_string_lossy(), exe.to_string_lossy(), app_dir().to_string_lossy());
    let ps = format!(
        "$ws = New-Object -ComObject WScript.Shell; $sc = $ws.CreateShortcut({}); \
         $sc.TargetPath = {}; $sc.WorkingDirectory = {}; $sc.IconLocation = {}; $sc.Save()",
        ps_quote(&lnk), ps_quote(&exe), ps_quote(&dir), ps_quote(&format!("{exe},0")),
    );
    let o = command("powershell")
        .args(["-NoProfile", "-NonInteractive", "-Command", &ps])
        .stdin(Stdio::null())
        .output()
        .map_err(|e| e.to_string())?;
    if o.status.success() {
        Ok(lnk.into_owned())
    } else {
        let err = String::from_utf8_lossy(if o.stderr.is_empty() { &o.stdout } else { &o.stderr });
        Err(format!("Error: {}", err.trim()))
    }
}
