//! Screenshots: copy the master's rolling frame when the preview runs,
//! otherwise grab one frame straight from the card.

use crate::config::Config;
use crate::ffmpeg::{command, tool};
use crate::paths;
use std::path::{Path, PathBuf};
use std::process::Stdio;

pub struct Shot {
    /// None when only the clipboard was wanted.
    pub file: Option<PathBuf>,
    pub clipboard: bool,
}

pub fn take_screenshot(cfg: &Config, to_clipboard: bool, to_file: bool, preview_running: bool)
    -> Result<Shot, String>
{
    std::fs::create_dir_all(&cfg.screenshot_dir).map_err(|e| e.to_string())?;
    let ts = chrono::Local::now().format("%Y%m%d_%H%M%S_%3f");
    let out = Path::new(&cfg.screenshot_dir).join(format!("switch_{ts}.png"));
    let frame = paths::latest_frame_path();

    if preview_running && frame.exists() {
        std::fs::copy(&frame, &out).map_err(|e| format!("Error copiando frame: {e}"))?;
    } else {
        let vd = cfg.video_device.as_deref().unwrap_or_default();
        let ok = command(tool("ffmpeg"))
            .args(["-hide_banner", "-loglevel", "error", "-y", "-f", "dshow", "-video_size"])
            .arg(&cfg.resolution)
            .arg("-framerate")
            .arg(cfg.framerate_arg())
            .arg("-i")
            .arg(format!("video={vd}"))
            .args(["-frames:v", "1", "-pix_fmt", "rgb24", "-compression_level", "1"])
            .arg(&out)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_ok_and(|s| s.success());
        if !ok || !out.exists() {
            return Err("Error: dispositivo ocupado o config invalida.".into());
        }
    }
    let clipboard = to_clipboard && copy_png_to_clipboard(&out).is_ok();
    if !to_file {
        let _ = std::fs::remove_file(&out);
        return Ok(Shot { file: None, clipboard });
    }
    Ok(Shot { file: Some(out), clipboard })
}

#[cfg_attr(not(windows), allow(dead_code))]
/// PNG -> CF_DIB payload: BITMAPINFOHEADER + bottom-up 24-bit BGR rows,
/// each padded to 4 bytes.
pub fn png_to_dib(png_bytes: &[u8]) -> Result<Vec<u8>, String> {
    let mut dec = png::Decoder::new(png_bytes);
    dec.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = dec.read_info().map_err(|e| e.to_string())?;
    let mut buf = vec![0; reader.output_buffer_size()];
    let info = reader.next_frame(&mut buf).map_err(|e| e.to_string())?;
    let (w, h) = (info.width as usize, info.height as usize);
    let channels = match info.color_type {
        png::ColorType::Rgb => 3,
        png::ColorType::Rgba => 4,
        png::ColorType::Grayscale => 1,
        png::ColorType::GrayscaleAlpha => 2,
        png::ColorType::Indexed => return Err("indexed PNG".into()),
    };
    let stride = (w * 3).div_ceil(4) * 4;
    let mut dib = Vec::with_capacity(40 + stride * h);
    for v in [40u32, w as u32] {
        dib.extend_from_slice(&v.to_le_bytes());
    }
    dib.extend_from_slice(&(h as i32).to_le_bytes()); // positive: bottom-up
    dib.extend_from_slice(&1u16.to_le_bytes()); // planes
    dib.extend_from_slice(&24u16.to_le_bytes()); // bpp
    dib.extend_from_slice(&0u32.to_le_bytes()); // BI_RGB
    dib.extend_from_slice(&((stride * h) as u32).to_le_bytes());
    dib.extend_from_slice(&[0u8; 16]); // ppm x/y, colors used/important
    for row in (0..h).rev() {
        let line = &buf[row * info.line_size..][..w * channels];
        for px in line.chunks_exact(channels) {
            let (r, g, b) = if channels >= 3 { (px[0], px[1], px[2]) } else { (px[0], px[0], px[0]) };
            dib.extend_from_slice(&[b, g, r]);
        }
        dib.resize(dib.len() + stride - w * 3, 0);
    }
    Ok(dib)
}

#[cfg(windows)]
pub fn copy_png_to_clipboard(path: &Path) -> Result<(), String> {
    use windows_sys::Win32::System::DataExchange::*;
    use windows_sys::Win32::System::Memory::*;
    use windows_sys::Win32::Foundation::GlobalFree;
    const CF_DIB: u32 = 8;
    let dib = png_to_dib(&std::fs::read(path).map_err(|e| e.to_string())?)?;
    unsafe {
        if OpenClipboard(std::ptr::null_mut()) == 0 {
            return Err("clipboard busy".into());
        }
        let result = (|| {
            EmptyClipboard();
            let h = GlobalAlloc(GMEM_MOVEABLE, dib.len());
            if h.is_null() {
                return Err("GlobalAlloc failed".to_string());
            }
            let p = GlobalLock(h) as *mut u8;
            if p.is_null() {
                GlobalFree(h);
                return Err("GlobalLock failed".to_string());
            }
            std::ptr::copy_nonoverlapping(dib.as_ptr(), p, dib.len());
            GlobalUnlock(h);
            // On success the clipboard owns the memory.
            if SetClipboardData(CF_DIB, h).is_null() {
                GlobalFree(h);
                return Err("SetClipboardData failed".to_string());
            }
            Ok(())
        })();
        CloseClipboard();
        result
    }
}

#[cfg(not(windows))]
pub fn copy_png_to_clipboard(_path: &Path) -> Result<(), String> {
    Err("clipboard only on Windows".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dib_layout() {
        // 2x2 RGB: red, green / blue, white
        let mut png_bytes = Vec::new();
        {
            let mut enc = png::Encoder::new(&mut png_bytes, 2, 2);
            enc.set_color(png::ColorType::Rgb);
            let mut w = enc.write_header().unwrap();
            w.write_image_data(&[255, 0, 0, 0, 255, 0, 0, 0, 255, 255, 255, 255]).unwrap();
        }
        let dib = png_to_dib(&png_bytes).unwrap();
        assert_eq!(dib.len(), 40 + 8 * 2);
        assert_eq!(&dib[4..12], &[2, 0, 0, 0, 2, 0, 0, 0]);
        // first stored row is the bottom one: blue, white (BGR) + 2 pad bytes
        assert_eq!(&dib[40..48], &[255, 0, 0, 255, 255, 255, 0, 0]);
        assert_eq!(&dib[48..56], &[0, 0, 255, 0, 255, 0, 0, 0]);
    }
}
