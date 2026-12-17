//! Config vs hardware checks, each with one-click fixes for the GUI.

use crate::config::Config;
use crate::ffmpeg::{parse_res, Gpu};
use serde_json::{json, Value};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Severity {
    Error,
    Warn,
    Ok,
}

#[derive(Debug, Clone)]
pub struct Fix {
    pub label: String,
    /// Config keys to overwrite, as JSON values.
    pub changes: Vec<(&'static str, Value)>,
}

#[derive(Debug, Clone)]
pub struct Diagnostic {
    pub severity: Severity,
    pub message: String,
    pub fixes: Vec<Fix>,
}

fn fix(label: impl Into<String>, changes: Vec<(&'static str, Value)>) -> Fix {
    Fix { label: label.into(), changes }
}

fn area(res: &str) -> i64 {
    parse_res(res).map_or(0, |(w, h)| w as i64 * h as i64)
}

pub fn compute(cfg: &Config, formats: &BTreeMap<String, f64>, gpu: Gpu, tools_missing: bool)
    -> Vec<Diagnostic>
{
    let mut out = Vec::new();
    let mut add = |severity, message: String, fixes| out.push(Diagnostic { severity, message, fixes });

    if tools_missing {
        add(Severity::Error, "Faltan ffmpeg.exe/ffplay.exe en la carpeta bin.".into(), vec![]);
    }
    if cfg.video_device.as_deref().unwrap_or_default().is_empty() {
        add(Severity::Error, "No has elegido un dispositivo de video.".into(), vec![]);
    }

    let res = cfg.resolution.as_str();
    let fps = cfg.framerate;
    if !formats.is_empty() && !res.is_empty() {
        match formats.get(res) {
            None => {
                let cur = area(res);
                let mut fixes = vec![];
                if let Some(best) = formats.keys().min_by_key(|r| (area(r) - cur).abs()) {
                    let bf = formats[best];
                    let pick = if bf + 0.5 >= 60.0 { 60 } else { bf as i64 };
                    fixes.push(fix(format!("Cambiar a {best} @ {pick}fps"),
                        vec![("resolution", json!(best)), ("framerate", json!(pick))]));
                }
                let sug: Vec<&str> = formats.keys().take(3).map(String::as_str).collect();
                add(Severity::Error,
                    format!("Tu capturadora NO soporta {res}. Disponibles: {}", sug.join(" · ")), fixes);
            }
            Some(&max) if max + 0.5 < fps => {
                let target = max as i64;
                let mut fixes = vec![fix(format!("Bajar a {target} fps"), vec![("framerate", json!(target))])];
                if let Some(alt) = formats.iter().filter(|(_, f)| **f + 0.5 >= fps).max_by_key(|(r, _)| area(r)) {
                    fixes.push(fix(format!("Cambiar a {} @ {}fps", alt.0, fps as i64),
                        vec![("resolution", json!(alt.0)), ("framerate", json!(fps as i64))]));
                }
                add(Severity::Error,
                    format!("{res} solo soporta hasta {target}fps, pero pediste {}fps.", fps as i64), fixes);
            }
            _ => {}
        }
    }

    let codec = cfg.video_codec.as_str();
    if codec.contains("nvenc") && gpu != Gpu::Nvidia {
        let repl = if codec == "hevc_nvenc" { "libx265" } else { "libx264" };
        add(Severity::Error,
            format!("Codec '{codec}' requiere GPU NVIDIA, pero tu sistema reporta '{}'.", gpu.name()),
            vec![fix(format!("Cambiar a {repl}"), vec![("video_codec", json!(repl))])]);
    }

    let preset = cfg.video_preset.as_str();
    if codec == "libx265" && ["medium", "slow", "slower", "veryslow"].contains(&preset) {
        let mut fixes = vec![fix("Bajar preset a veryfast", vec![("video_preset", json!("veryfast"))])];
        if gpu == Gpu::Nvidia {
            fixes.push(fix("Usar hevc_nvenc (GPU)", vec![("video_codec", json!("hevc_nvenc"))]));
        }
        add(Severity::Warn,
            format!("libx265 + preset '{preset}' es muy pesado; puede causar drops al grabar 1080p60."), fixes);
    }

    if codec == "libx264" && fps >= 100.0 && res.contains("1920") && !["ultrafast", "superfast"].contains(&preset) {
        let mut fixes = vec![fix("Bajar preset a ultrafast", vec![("video_preset", json!("ultrafast"))])];
        if gpu == Gpu::Nvidia {
            fixes.push(fix("Usar h264_nvenc (GPU)", vec![("video_codec", json!("h264_nvenc"))]));
        }
        add(Severity::Warn,
            format!("libx264 a 1080p{} con preset '{preset}' satura CPU.", fps as i64), fixes);
    }

    let buf = cfg.audio_buffer_size_ms;
    if buf > 0 && buf < 60 {
        add(Severity::Warn,
            format!("Buffer audio = {buf} ms es bajo; el audio puede oirse choppy."),
            vec![fix("Subir a 80 ms", vec![("audio_buffer_size_ms", json!(80))])]);
    }

    if cfg.container == "mp4" && cfg.audio_codec == "libopus" {
        add(Severity::Warn, "MP4 con libopus puede no reproducirse en algunos players.".into(), vec![
            fix("Cambiar audio a aac", vec![("audio_codec", json!("aac"))]),
            fix("Cambiar contenedor a mkv", vec![("container", json!("mkv"))]),
        ]);
    }

    if out.is_empty() {
        out.push(Diagnostic {
            severity: Severity::Ok,
            message: "Todo OK · listo para iniciar la vista previa.".into(),
            fixes: vec![],
        });
    }
    out
}

/// Applies a fix to the config (through JSON so it reuses the lenient loader).
pub fn apply(cfg: &Config, f: &Fix) -> Config {
    let mut v = serde_json::to_value(cfg).unwrap_or_default();
    for (k, val) in &f.changes {
        v[*k] = val.clone();
    }
    Config::from_json(&v.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cfg() -> Config {
        Config { video_device: Some("Cam".into()), ..Config::default() }
    }

    #[test]
    fn all_good() {
        let d = compute(&cfg(), &BTreeMap::new(), Gpu::Unknown, false);
        assert_eq!(d.len(), 1);
        assert_eq!(d[0].severity, Severity::Ok);
    }

    #[test]
    fn fps_too_high_offers_lower_fps_and_other_res() {
        let formats = BTreeMap::from([("1920x1080".to_string(), 30.0), ("1280x720".to_string(), 60.0)]);
        let d = compute(&cfg(), &formats, Gpu::Unknown, false);
        assert_eq!(d[0].message, "1920x1080 solo soporta hasta 30fps, pero pediste 60fps.");
        assert_eq!(d[0].fixes[1].label, "Cambiar a 1280x720 @ 60fps");
        let fixed = apply(&cfg(), &d[0].fixes[1]);
        assert_eq!((fixed.resolution.as_str(), fixed.framerate), ("1280x720", 60.0));
    }

    #[test]
    fn unsupported_res_picks_closest() {
        let mut c = cfg();
        c.resolution = "3840x2160".into();
        let formats = BTreeMap::from([("1920x1080".to_string(), 60.0), ("1280x720".to_string(), 60.0)]);
        let d = compute(&c, &formats, Gpu::Unknown, false);
        assert_eq!(d[0].fixes[0].label, "Cambiar a 1920x1080 @ 60fps");
    }

    #[test]
    fn nvenc_without_nvidia() {
        let mut c = cfg();
        c.video_codec = "hevc_nvenc".into();
        let d = compute(&c, &BTreeMap::new(), Gpu::Amd, false);
        assert_eq!(apply(&c, &d[0].fixes[0]).video_codec, "libx265");
    }
}
