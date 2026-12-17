//! `~/.ccv.json` (or `ccv.json` in portable mode). Same keys and defaults as
//! the Python app, so switching between builds keeps the user's settings.

use serde::{Deserialize, Serialize, Serializer};
use serde_json::{Map, Value};
use std::path::Path;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Config {
    pub video_device: Option<String>,
    pub audio_device: Option<String>,
    pub resolution: String,
    #[serde(serialize_with = "ser_num")]
    pub framerate: f64,
    pub window_mode: String,
    pub always_on_top: bool,
    pub volume: i64,
    pub audio_buffer_size_ms: i64,
    pub screenshot_dir: String,
    pub video_dir: String,
    pub screenshot_to_clipboard: bool,
    pub screenshot_to_file: bool,
    pub video_codec: String,
    pub video_preset: String,
    pub video_crf: i64,
    pub audio_codec: String,
    pub audio_bitrate: String,
    pub container: String,
    pub show_preview_while_recording: bool,
    pub audio_passthrough_during_record: bool,
    pub shortcut_offered: bool,
    pub theme: String,
    pub accent: String,
    pub show_advanced: bool,
    pub muted: bool,
    pub language: String,
    pub sidebar_side: String,
    pub update_check: bool,
    pub update_last_check: f64,
    /// Keys this build doesn't use (window layout, future settings): kept
    /// as-is so saving never drops them.
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

/// Write whole numbers as `60`, not `60.0`, like the Python app did.
fn ser_num<S: Serializer>(v: &f64, s: S) -> Result<S::Ok, S::Error> {
    if v.fract() == 0.0 && v.abs() < 1e15 {
        s.serialize_i64(*v as i64)
    } else {
        s.serialize_f64(*v)
    }
}

impl Default for Config {
    fn default() -> Self {
        let home = crate::paths::home_dir();
        Config {
            video_device: None,
            audio_device: None,
            resolution: "1920x1080".into(),
            framerate: 60.0,
            window_mode: "windowed".into(),
            always_on_top: false,
            volume: 80,
            audio_buffer_size_ms: 80,
            screenshot_dir: home.join("Pictures").join("SwitchCaps").to_string_lossy().into(),
            video_dir: home.join("Videos").join("SwitchCaps").to_string_lossy().into(),
            screenshot_to_clipboard: true,
            screenshot_to_file: true,
            video_codec: "libx264".into(),
            video_preset: "veryfast".into(),
            video_crf: 20,
            audio_codec: "aac".into(),
            audio_bitrate: "192k".into(),
            container: "mkv".into(),
            show_preview_while_recording: true,
            audio_passthrough_during_record: true,
            shortcut_offered: false,
            theme: "dark".into(),
            accent: "violet".into(),
            show_advanced: false,
            muted: false,
            language: "es".into(),
            sidebar_side: "right".into(),
            update_check: true,
            update_last_check: 0.0,
            extra: Map::new(),
        }
    }
}

impl Config {
    /// Defaults overlaid with whatever parses from `text`. A key with the
    /// wrong type is skipped instead of throwing away the whole file.
    pub fn from_json(text: &str) -> Config {
        let defaults = match serde_json::to_value(Config::default()) {
            Ok(Value::Object(m)) => m,
            _ => return Config::default(),
        };
        let user = match serde_json::from_str::<Value>(text) {
            Ok(Value::Object(m)) => m,
            _ => return Config::default(),
        };
        let mut merged = defaults.clone();
        merged.extend(user.clone());
        if let Ok(c) = serde_json::from_value(Value::Object(merged)) {
            return c;
        }
        let mut good = defaults;
        for (k, v) in user {
            let mut trial = good.clone();
            trial.insert(k, v);
            if serde_json::from_value::<Config>(Value::Object(trial.clone())).is_ok() {
                good = trial;
            }
        }
        serde_json::from_value(Value::Object(good)).unwrap_or_default()
    }

    pub fn load_from(path: &Path) -> Config {
        match std::fs::read_to_string(path) {
            Ok(t) => Config::from_json(&t),
            Err(_) => Config::default(),
        }
    }

    pub fn load() -> Config {
        Config::load_from(&crate::paths::config_path())
    }

    pub fn save_to(&self, path: &Path) -> std::io::Result<()> {
        let text = serde_json::to_string_pretty(self).map_err(std::io::Error::other)?;
        // Write-then-rename so a crash mid-save can't leave a truncated file.
        let tmp = path.with_extension("json.tmp");
        std::fs::write(&tmp, text)?;
        std::fs::rename(&tmp, path)
    }

    pub fn save(&self) -> std::io::Result<()> {
        self.save_to(&crate::paths::config_path())
    }

    pub fn has_audio(&self) -> bool {
        self.audio_device.as_deref().is_some_and(|s| !s.is_empty())
    }

    /// `60` rather than `60.0` on the ffmpeg command line.
    pub fn framerate_arg(&self) -> String {
        if self.framerate.fract() == 0.0 {
            format!("{}", self.framerate as i64)
        } else {
            format!("{}", self.framerate)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_python_config_and_keeps_unknown_keys() {
        let c = Config::from_json(
            r#"{"video_device": "USB Video", "framerate": 30, "panel_order": ["sec.system"],
                "window_geometry": "800x600+0+0", "volume": "loud"}"#,
        );
        assert_eq!(c.video_device.as_deref(), Some("USB Video"));
        assert_eq!(c.framerate, 30.0);
        assert_eq!(c.volume, 80, "bad type falls back to the default");
        assert_eq!(c.extra["window_geometry"], "800x600+0+0");
        let out: Value = serde_json::to_value(&c).unwrap();
        assert_eq!(out["framerate"], 30);
        assert_eq!(out["panel_order"][0], "sec.system");
    }

    #[test]
    fn garbage_gives_defaults() {
        assert_eq!(Config::from_json("not json"), Config::default());
        assert_eq!(Config::from_json("[1,2]"), Config::default());
    }

    #[test]
    fn save_roundtrip() {
        let p = std::env::temp_dir().join(format!("ccv-cfg-{}.json", std::process::id()));
        let mut c = Config::default();
        c.audio_device = Some("Mic".into());
        c.save_to(&p).unwrap();
        assert_eq!(Config::load_from(&p), c);
        std::fs::remove_file(p).unwrap();
    }
}
