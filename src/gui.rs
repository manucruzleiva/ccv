//! The window: a dark video area with ffplay's window embedded in it and a
//! settings sidebar. Mirrors the Python/Tk layout (action card, basics,
//! advanced settings, diagnostics).

use crate::audio::SessionVolume;
use crate::capture::{self, Shot};
use crate::config::Config;
use crate::diagnostics::{self, Diagnostic, Severity};
use crate::ffmpeg::{self, Gpu};
use crate::i18n::{help, t, tf};
use crate::paths::{self, APP_NAME, APP_REPO_URL, APP_VERSION};
use crate::pipeline::{Saved, Session};
use crate::update::{self, Release};
use crate::win::{self, Hwnd};
use eframe::egui::{
    self, Align, Align2, Color32, ComboBox, CornerRadius, CursorIcon, FontFamily, FontId, Frame,
    Id, Layout, Margin, Pos2, Rect, ResizeDirection, RichText, Sense, Stroke, TextureHandle, Ui,
    Vec2, ViewportCommand,
};
use std::collections::BTreeMap;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::time::{Duration, Instant};

const SIDEBAR_W: f32 = 400.0;
const EDGE: f32 = 5.0;
const PRESETS: [&str; 6] = ["ultrafast", "superfast", "veryfast", "faster", "fast", "medium"];
const ACCENT_KEYS: [&str; 6] = ["violet", "blue", "cyan", "green", "orange", "pink"];

// --------------------------------------------------------------------------
// Palette
// --------------------------------------------------------------------------

#[derive(Clone, Copy)]
struct Pal {
    bg: Color32,
    card: Color32,
    border: Color32,
    border_hard: Color32,
    text: Color32,
    sub: Color32,
    muted: Color32,
    accent: Color32,
    accent_fg: Color32,
    accent2: Color32,
    ok: (Color32, Color32),
    warn: (Color32, Color32),
    err: (Color32, Color32),
    rec: Color32,
    hover: Color32,
    video_bg: Color32,
    video_fg: Color32,
    video_sub: Color32,
    dark: bool,
}

fn hex(s: &str) -> Color32 {
    let v = u32::from_str_radix(s.trim_start_matches('#'), 16).unwrap_or(0);
    Color32::from_rgb((v >> 16) as u8, (v >> 8) as u8, v as u8)
}

/// (dark: accent, hover, bg, fg), (light: ...), second gradient tone.
fn accent_preset(key: &str) -> ([&'static str; 4], [&'static str; 4], &'static str) {
    match key {
        "blue" => (["#4c8dff", "#6ea3ff", "#132443", "#ffffff"], ["#2563eb", "#1d4ed8", "#eaf1fe", "#ffffff"], "#22c3e6"),
        "cyan" => (["#22c3e6", "#4dd4f0", "#0f2f38", "#0b0c0f"], ["#0891b2", "#0e7490", "#e6f7fb", "#ffffff"], "#7c6cff"),
        "green" => (["#3ecf8e", "#5fe0a6", "#102c20", "#0b0c0f"], ["#16a34a", "#15803d", "#e9f9ef", "#ffffff"], "#22c3e6"),
        "orange" => (["#ff8a3d", "#ffa162", "#33200f", "#0b0c0f"], ["#ea6a12", "#c2570c", "#fff1e6", "#ffffff"], "#f05ba8"),
        "pink" => (["#f05ba8", "#f57dbb", "#361527", "#ffffff"], ["#db2777", "#be185d", "#fdeef5", "#ffffff"], "#ff8a3d"),
        _ => (["#7c6cff", "#9486ff", "#24204a", "#ffffff"], ["#5b4cf0", "#4a3bd9", "#eeecfe", "#ffffff"], "#f05ba8"),
    }
}

fn palette(theme: &str, accent: &str) -> Pal {
    let dark = theme != "light";
    let (d, l, a2) = accent_preset(accent);
    let a = if dark { d } else { l };
    let p = |dk: &str, lt: &str| hex(if dark { dk } else { lt });
    Pal {
        bg: p("#111318", "#f6f7f9"),
        card: p("#1a1d24", "#ffffff"),
        border: p("#262a33", "#e2e5eb"),
        border_hard: p("#363b47", "#cdd2db"),
        text: p("#e8eaef", "#14161b"),
        sub: p("#9aa1ae", "#5b6270"),
        muted: p("#646b78", "#9aa1ad"),
        accent: hex(a[0]),
        accent_fg: hex(a[3]),
        accent2: hex(a2),
        ok: (p("#10291d", "#e9f9ef"), p("#4ade80", "#15803d")),
        warn: (p("#2e2410", "#fff7e6"), p("#fbbf24", "#b45309")),
        err: (p("#301518", "#fdeeee"), p("#f87171", "#dc2626")),
        rec: hex("#e5484d"),
        hover: p("#22262e", "#eef0f4"),
        video_bg: hex("#0b0c0f"),
        video_fg: hex("#e8eaef"),
        video_sub: hex("#7d8492"),
        dark,
    }
}

fn apply_style(ctx: &egui::Context, p: &Pal) {
    let mut v = if p.dark { egui::Visuals::dark() } else { egui::Visuals::light() };
    v.panel_fill = p.bg;
    v.window_fill = p.card;
    v.extreme_bg_color = p.card;
    v.faint_bg_color = p.card;
    v.override_text_color = Some(p.text);
    v.hyperlink_color = p.accent;
    v.selection.bg_fill = p.accent;
    v.selection.stroke = Stroke::new(1.0, p.accent_fg);
    let r = CornerRadius::same(4);
    for (w, fill) in [
        (&mut v.widgets.noninteractive, p.bg),
        (&mut v.widgets.inactive, p.card),
        (&mut v.widgets.hovered, p.hover),
        (&mut v.widgets.active, p.hover),
        (&mut v.widgets.open, p.card),
    ] {
        w.bg_fill = fill;
        w.weak_bg_fill = fill;
        w.corner_radius = r;
        w.bg_stroke = Stroke::new(1.0, p.border);
        w.fg_stroke = Stroke::new(1.0, p.text);
    }
    v.widgets.noninteractive.bg_stroke = Stroke::new(1.0, p.border);
    v.widgets.hovered.bg_stroke = Stroke::new(1.0, p.border_hard);
    v.widgets.active.bg_stroke = Stroke::new(1.0, p.accent);
    ctx.set_visuals(v);
}

// --------------------------------------------------------------------------
// Fonts and icons
// --------------------------------------------------------------------------

/// Segoe UI + the Windows icon font when present; egui's bundled fonts and
/// plain Unicode symbols otherwise.
fn setup_fonts(ctx: &egui::Context) -> bool {
    let mut fonts = egui::FontDefinitions::default();
    let dir = std::path::PathBuf::from(std::env::var_os("WINDIR").unwrap_or_else(|| "C:\\Windows".into())).join("Fonts");
    let mut load = |name: &str, file: &str| -> bool {
        match std::fs::read(dir.join(file)) {
            Ok(bytes) => {
                fonts.font_data.insert(name.into(), egui::FontData::from_owned(bytes).into());
                true
            }
            Err(_) => false,
        }
    };
    let ui = load("segoe", "segoeui.ttf");
    let bold = load("segoe-bold", "segoeuib.ttf");
    let sym = load("segoe-sym", "seguisym.ttf");
    let emoji = load("segoe-emoji", "seguiemj.ttf");
    let icons = load("icons", "SegoeIcons.ttf") || load("icons", "segmdl2.ttf");
    let prop = fonts.families.entry(FontFamily::Proportional).or_default();
    if sym {
        prop.push("segoe-sym".into());
    }
    if emoji {
        prop.push("segoe-emoji".into());
    }
    if ui {
        prop.insert(0, "segoe".into());
    }
    let mut bold_family = fonts.families[&FontFamily::Proportional].clone();
    if bold {
        bold_family.insert(0, "segoe-bold".into());
    }
    fonts.families.insert(FontFamily::Name("bold".into()), bold_family);
    let mut icon_family = fonts.families[&FontFamily::Proportional].clone();
    if icons {
        icon_family.insert(0, "icons".into());
    }
    fonts.families.insert(FontFamily::Name("icons".into()), icon_family);
    ctx.set_fonts(fonts);
    icons
}

#[derive(Clone, Copy)]
enum Icon {
    Min,
    Max,
    Restore,
    Close,
    Full,
    Unfull,
    Vol,
    Mute,
    Focus,
    Side,
    Lang,
    Moon,
    Sun,
}

fn glyph(icon: Icon, fluent: bool) -> &'static str {
    use Icon::*;
    if fluent {
        match icon {
            Min => "\u{E921}",
            Max => "\u{E922}",
            Restore => "\u{E923}",
            Close => "\u{E8BB}",
            Full => "\u{E740}",
            Unfull => "\u{E73F}",
            Vol => "\u{E767}",
            Mute => "\u{E74F}",
            Focus => "\u{E89F}",
            Side => "\u{E8AB}",
            Lang => "\u{E774}",
            Moon => "\u{E708}",
            Sun => "\u{E706}",
        }
    } else {
        match icon {
            Min => "\u{2013}",
            Max => "\u{25A1}",
            Restore => "\u{2750}",
            Close => "\u{2715}",
            Full | Unfull => "\u{26F6}",
            Vol => "\u{1F50A}",
            Mute => "\u{1F507}",
            Focus => "\u{2922}",
            Side => "\u{21C6}",
            Lang => "\u{1F310}",
            Moon => "\u{263E}",
            Sun => "\u{2600}",
        }
    }
}

fn bold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("bold".into()))
}

fn load_png(bytes: &[u8]) -> Option<(usize, usize, Vec<u8>)> {
    let mut dec = png::Decoder::new(bytes);
    dec.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut r = dec.read_info().ok()?;
    let mut buf = vec![0; r.output_buffer_size()];
    let info = r.next_frame(&mut buf).ok()?;
    buf.truncate(info.buffer_size());
    let rgba = match info.color_type {
        png::ColorType::Rgba => buf,
        png::ColorType::Rgb => buf.as_chunks::<3>().0.iter().flat_map(|c| [c[0], c[1], c[2], 255]).collect(),
        _ => return None,
    };
    Some((info.width as usize, info.height as usize, rgba))
}

fn texture(ctx: &egui::Context, name: &str, bytes: &[u8]) -> Option<TextureHandle> {
    let (w, h, rgba) = load_png(bytes)?;
    let img = egui::ColorImage::from_rgba_unmultiplied([w, h], &rgba);
    Some(ctx.load_texture(name, img, egui::TextureOptions::LINEAR))
}

pub fn window_icon() -> Option<egui::IconData> {
    let (w, h, rgba) = load_png(include_bytes!("../assets/logo-96.png"))?;
    Some(egui::IconData { rgba, width: w as u32, height: h as u32 })
}

// --------------------------------------------------------------------------
// App state
// --------------------------------------------------------------------------

enum Msg {
    Devices(Vec<String>, Vec<String>),
    Formats(String, BTreeMap<String, f64>),
    Gpu(Gpu),
    Shot(Result<Shot, String>),
    RecSaved(Result<Saved, String>),
    UpdateChecked(Result<Release, String>, bool),
    UpdateProgress(u64, u64),
    UpdateDownloaded(Result<std::path::PathBuf, String>),
}

enum Upd {
    Idle,
    Checking,
    UpToDate,
    Available(Release),
    Downloading(Release, u64, u64),
    Failed,
}

#[derive(Clone, Copy, PartialEq)]
enum ToastKind {
    Info,
    Success,
    Warning,
    Error,
    Rec,
}

struct Toast {
    text: String,
    kind: ToastKind,
    until: Instant,
}

pub struct App {
    cfg: Config,
    tx: Sender<Msg>,
    rx: Receiver<Msg>,
    ctx: egui::Context,
    fluent_icons: bool,
    logo_small: Option<TextureHandle>,
    logo_big: Option<TextureHandle>,
    style_key: (String, String),

    devices: Option<(Vec<String>, Vec<String>)>,
    formats: BTreeMap<String, f64>,
    formats_loading: bool,
    gpu: Gpu,
    tools_missing: bool,
    diags: Vec<Diagnostic>,

    session: Option<Session>,
    session_started: Instant,
    own_hwnd: Option<Hwnd>,
    embedded: Option<Hwnd>,
    embed_attempts: u32,
    next_embed: Instant,
    last_rect: Option<(i32, i32, i32, i32)>,
    video_rect: Rect,
    volume: Option<SessionVolume>,
    volume_dirty: bool,
    rec_stopping: bool,

    status: String,
    toast: Option<Toast>,
    volume_flash: Option<Instant>,
    focus_mode: bool,
    fullscreen: bool,
    save_at: Option<Instant>,
    upd: Upd,
    update_due: Option<Instant>,
}

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>, cfg: Config) -> App {
        let ctx = cc.egui_ctx.clone();
        let fluent_icons = setup_fonts(&ctx);
        let (tx, rx) = channel();
        let mut app = App {
            tx,
            rx,
            fluent_icons,
            logo_small: texture(&ctx, "logo28", include_bytes!("../assets/logo-28.png")),
            logo_big: texture(&ctx, "logo96", include_bytes!("../assets/logo-96.png")),
            style_key: Default::default(),
            devices: None,
            formats: BTreeMap::new(),
            formats_loading: false,
            gpu: Gpu::Unknown,
            tools_missing: false,
            diags: vec![],
            session: None,
            session_started: Instant::now(),
            own_hwnd: None,
            embedded: None,
            embed_attempts: 0,
            next_embed: Instant::now(),
            last_rect: None,
            video_rect: Rect::NOTHING,
            volume: None,
            volume_dirty: false,
            rec_stopping: false,
            status: String::new(),
            toast: None,
            volume_flash: None,
            focus_mode: false,
            fullscreen: false,
            save_at: None,
            upd: Upd::Idle,
            update_due: None,
            ctx,
            cfg,
        };
        app.status = app.tr("st.ready").into();
        app.tools_missing = !ffmpeg::missing_tools().is_empty();
        if app.tools_missing {
            let dir = paths::bin_dir().map_or_else(|| paths::app_dir().join("bin"), |p| p.to_path_buf());
            app.status = format!("Falta ffmpeg en {}", dir.display());
        }
        app.spawn(|| {
            let (v, a) = ffmpeg::list_dshow_devices();
            Msg::Devices(v, a)
        });
        app.spawn(|| Msg::Gpu(ffmpeg::detect_gpu()));
        app.load_formats();
        if app.cfg.always_on_top {
            app.ctx.send_viewport_cmd(ViewportCommand::WindowLevel(egui::WindowLevel::AlwaysOnTop));
        }
        app.refresh_diagnostics();
        // Deferred so it doesn't compete with the first paint and device scan.
        let since = now_epoch() - app.cfg.update_last_check;
        if app.cfg.update_check && since >= update::CHECK_INTERVAL_S {
            app.update_due = Some(Instant::now() + Duration::from_secs(4));
        }
        app
    }

    fn check_updates(&mut self, manual: bool) {
        self.upd = Upd::Checking;
        if !manual {
            self.cfg.update_last_check = now_epoch();
            self.changed();
        }
        self.spawn(move || Msg::UpdateChecked(update::check_latest(), manual));
    }

    fn on_update_click(&mut self) {
        let rel = match &self.upd {
            Upd::Checking | Upd::Downloading(..) => return,
            Upd::Available(r) => r.clone(),
            _ => return self.check_updates(true),
        };
        if update::asset_for(paths::install_mode()).is_none() {
            Self::open_url(&rel.url);
            return;
        }
        if self.is_recording() || self.rec_stopping {
            self.toast(self.tr("upd.busy_rec"), ToastKind::Warning, 3000);
            return;
        }
        let ok = rfd::MessageDialog::new()
            .set_title(self.tr("upd.confirm_title"))
            .set_description(self.trf("upd.confirm", &[("ver", &rel.version)]))
            .set_buttons(rfd::MessageButtons::YesNo)
            .show();
        if ok != rfd::MessageDialogResult::Yes {
            return;
        }
        self.upd = Upd::Downloading(rel.clone(), 0, 0);
        let (tx, ctx) = (self.tx.clone(), self.ctx.clone());
        std::thread::spawn(move || {
            let res = update::download(&rel, |done, total| {
                let _ = tx.send(Msg::UpdateProgress(done, total));
                ctx.request_repaint();
            });
            let _ = tx.send(Msg::UpdateDownloaded(res));
            ctx.request_repaint();
        });
    }

    fn update_label(&self) -> String {
        match &self.upd {
            Upd::Idle => self.tr("upd.check").into(),
            Upd::Checking => self.tr("upd.checking").into(),
            Upd::UpToDate => self.trf("upd.uptodate", &[("ver", APP_VERSION)]),
            Upd::Failed => self.tr("upd.failed").into(),
            Upd::Available(r) if update::asset_for(paths::install_mode()).is_none() => {
                self.trf("upd.source", &[("ver", &r.version)])
            }
            Upd::Available(r) => self.trf("upd.available", &[("ver", &r.version)]),
            Upd::Downloading(r, done, total) => {
                let pct = if *total > 0 { format!("{}%", done * 100 / total) } else { format!("{} MB", done >> 20) };
                self.trf("upd.downloading", &[("ver", &r.version), ("pct", &pct)])
            }
        }
    }

    fn tr<'a>(&self, key: &'a str) -> &'a str {
        t(&self.cfg.language, key)
    }

    fn trf(&self, key: &str, args: &[(&str, &str)]) -> String {
        tf(&self.cfg.language, key, args)
    }

    fn spawn(&self, job: impl FnOnce() -> Msg + Send + 'static) {
        let (tx, ctx) = (self.tx.clone(), self.ctx.clone());
        std::thread::spawn(move || {
            let _ = tx.send(job());
            ctx.request_repaint();
        });
    }

    fn changed(&mut self) {
        self.save_at = Some(Instant::now() + Duration::from_millis(200));
        self.refresh_diagnostics();
    }

    fn refresh_diagnostics(&mut self) {
        self.diags = diagnostics::compute(&self.cfg, &self.formats, self.gpu, self.tools_missing);
    }

    fn load_formats(&mut self) {
        self.formats.clear();
        let Some(dev) = self.cfg.video_device.clone().filter(|d| !d.is_empty()) else {
            self.formats_loading = false;
            return;
        };
        self.formats_loading = true;
        self.spawn(move || {
            let f = ffmpeg::query_supported_formats(&dev);
            Msg::Formats(dev, f)
        });
    }

    fn toast(&mut self, text: impl Into<String>, kind: ToastKind, ms: u64) {
        self.toast = Some(Toast { text: text.into(), kind, until: Instant::now() + Duration::from_millis(ms) });
    }

    fn is_running(&self) -> bool {
        self.session.is_some()
    }

    fn is_recording(&self) -> bool {
        self.session.as_ref().is_some_and(|s| s.recording.is_some())
    }

    // ---------------------------------------------------------------- actions

    fn toggle_preview(&mut self) {
        if self.session.is_some() {
            self.stop_preview();
            self.status = self.tr("st.ready").into();
            return;
        }
        if self.tools_missing || self.cfg.video_device.as_deref().unwrap_or_default().is_empty() {
            self.focus_mode = false;
            self.status = self.diags.first().map(|d| d.message.clone()).unwrap_or_default();
            self.toast(self.status.clone(), ToastKind::Warning, 3000);
            return;
        }
        let title = format!("SwitchCapture-{:08x}", std::process::id() ^ Instant::now().elapsed().subsec_nanos());
        match Session::start(&self.cfg, &title, true) {
            Ok(s) => {
                self.session = Some(s);
                self.session_started = Instant::now();
                self.embedded = None;
                self.embed_attempts = 0;
                self.next_embed = Instant::now() + Duration::from_millis(400);
                self.last_rect = None;
                self.volume = None;
                self.volume_dirty = true;
                self.status = self.tr("st.preview_starting").into();
            }
            Err(e) => {
                self.status = format!("Error: {e}");
                self.toast(self.status.clone(), ToastKind::Error, 4000);
            }
        }
    }

    /// Stops the pipeline. A recording in progress is finalized on a thread.
    fn stop_preview(&mut self) {
        let Some(mut s) = self.session.take() else { return };
        if let Some(rec) = s.take_recording() {
            self.rec_stopping = true;
            self.spawn(move || Msg::RecSaved(rec.finish()));
        }
        std::thread::spawn(move || {
            let _ = s.stop();
        });
        self.embedded = None;
        self.volume = None;
        self.focus_mode = false;
        let _ = std::fs::remove_file(paths::latest_frame_path());
    }

    fn screenshot(&mut self) {
        if !self.is_running() {
            self.status = self.tr("st.start_preview_first").into();
            return;
        }
        self.status = self.tr("st.capturing").into();
        let cfg = self.cfg.clone();
        self.spawn(move || {
            Msg::Shot(capture::take_screenshot(&cfg, cfg.screenshot_to_clipboard, cfg.screenshot_to_file, true))
        });
    }

    fn toggle_record(&mut self) {
        if self.rec_stopping {
            return;
        }
        let Some(s) = self.session.as_mut() else { return };
        if let Some(rec) = s.take_recording() {
            self.rec_stopping = true;
            self.status = self.tr("st.recording_saving").into();
            self.toast(self.tr("toast.rec_finalizing"), ToastKind::Info, 4000);
            self.spawn(move || Msg::RecSaved(rec.finish()));
            return;
        }
        match s.start_recording(&self.cfg) {
            Ok(out) => {
                let name = out.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                self.status = self.trf("st.recording_to", &[("name", &name)]);
                self.toast(self.trf("toast.rec_started", &[("name", &name)]), ToastKind::Rec, 2000);
            }
            Err(e) => {
                self.status = format!("Error: {e}");
                self.toast(self.status.clone(), ToastKind::Error, 4000);
            }
        }
    }

    fn set_volume(&mut self, vol: i64) {
        let vol = vol.clamp(0, 100);
        if vol != self.cfg.volume || self.cfg.muted {
            self.cfg.volume = vol;
            self.cfg.muted = false;
            self.volume_dirty = true;
            self.changed();
        }
        self.volume_flash = Some(Instant::now());
    }

    fn toggle_mute(&mut self) {
        self.cfg.muted = !self.cfg.muted;
        self.volume_dirty = true;
        self.volume_flash = Some(Instant::now());
        self.changed();
    }

    fn toggle_focus(&mut self) {
        if self.is_running() {
            self.focus_mode = !self.focus_mode;
        }
    }

    fn open_in_explorer(target: &str) {
        let _ = std::fs::create_dir_all(target);
        let program = if cfg!(windows) { "explorer" } else { "xdg-open" };
        let _ = std::process::Command::new(program).arg(target).spawn();
    }

    fn open_url(url: &str) {
        let program = if cfg!(windows) { "explorer" } else { "xdg-open" };
        let _ = std::process::Command::new(program).arg(url).spawn();
    }

    // ---------------------------------------------------------------- polling

    fn drain_messages(&mut self) {
        while let Ok(m) = self.rx.try_recv() {
            match m {
                Msg::Devices(v, a) => {
                    if self.cfg.video_device.is_none() && v.len() == 1 {
                        self.cfg.video_device = Some(v[0].clone());
                        self.load_formats();
                        self.changed();
                    }
                    self.devices = Some((v, a));
                }
                Msg::Formats(dev, f) => {
                    if self.cfg.video_device.as_deref() == Some(dev.as_str()) {
                        self.formats = f;
                        self.formats_loading = false;
                        self.refresh_diagnostics();
                    }
                }
                Msg::Gpu(g) => {
                    self.gpu = g;
                    self.refresh_diagnostics();
                }
                Msg::Shot(Ok(shot)) => match &shot.file {
                    Some(f) => {
                        let name = f.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                        self.status = format!("Guardado: {name}");
                        self.toast(self.trf("toast.shot_file", &[("name", &name)]), ToastKind::Success, 2200);
                    }
                    None => {
                        self.status = if shot.clipboard { "portapapeles OK".into() } else { String::new() };
                        self.toast(self.tr("toast.shot_clip"), ToastKind::Info, 2200);
                    }
                },
                Msg::Shot(Err(e)) => {
                    self.status = e.clone();
                    self.toast(e, ToastKind::Error, 3000);
                }
                Msg::UpdateChecked(Ok(rel), manual) => {
                    if update::is_newer(&rel.version, APP_VERSION) {
                        self.toast(self.trf("upd.toast", &[("ver", &rel.version)]), ToastKind::Info, 6000);
                        self.upd = Upd::Available(rel);
                    } else {
                        self.upd = Upd::UpToDate;
                        if manual {
                            self.toast(self.trf("upd.uptodate", &[("ver", APP_VERSION)]), ToastKind::Success, 2500);
                        }
                    }
                }
                Msg::UpdateChecked(Err(e), manual) => {
                    self.upd = Upd::Failed;
                    if manual {
                        self.status = self.trf("upd.err", &[("msg", &e)]);
                    }
                }
                Msg::UpdateProgress(done, total) => {
                    if let Upd::Downloading(r, ..) = &self.upd {
                        self.upd = Upd::Downloading(r.clone(), done, total);
                    }
                }
                Msg::UpdateDownloaded(res) => {
                    let Upd::Downloading(rel, ..) = std::mem::replace(&mut self.upd, Upd::Idle) else { continue };
                    match res.and_then(|p| update::apply(&p)) {
                        Ok(()) => {
                            self.toast(self.trf("upd.restarting", &[("ver", &rel.version)]), ToastKind::Info, 5000);
                            self.ctx.send_viewport_cmd(ViewportCommand::Close);
                        }
                        Err(e) => {
                            let msg = self.trf("upd.err", &[("msg", &e)]);
                            self.status = msg.clone();
                            self.toast(msg, ToastKind::Error, 6000);
                            self.upd = Upd::Available(rel);
                        }
                    }
                }
                Msg::RecSaved(r) => {
                    self.rec_stopping = false;
                    match r {
                        Ok(saved) => {
                            let name = saved.path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                            let msg = format!("{name} ({:.1} MB)", saved.size_mb);
                            self.status = self.trf("st.recording_saved", &[("msg", &msg)]);
                            self.toast(self.trf("toast.rec_saved", &[("msg", &msg)]), ToastKind::Success, 2500);
                        }
                        Err(e) => {
                            self.status = if e.is_empty() { self.tr("toast.rec_no_file").into() } else { e };
                            self.toast(self.tr("toast.rec_no_file"), ToastKind::Warning, 3000);
                        }
                    }
                }
            }
        }
    }

    fn poll_session(&mut self) {
        let Some(s) = self.session.as_mut() else { return };
        if !s.is_alive() {
            // The capture stopped: usually a format the card rejects.
            let err = s.error_text();
            let early = self.session_started.elapsed() < Duration::from_secs(5);
            self.stop_preview();
            if early {
                let msg = if err.is_empty() { "ffmpeg cerro inmediatamente.".to_string() } else { err };
                self.status = "Error · revisa Diagnostico".into();
                self.toast(msg, ToastKind::Error, 8000);
                self.cfg.show_advanced = true;
            } else {
                self.status = "Cerrado".into();
            }
            return;
        }
        if s.ffplay_exited() {
            self.stop_preview();
            self.status = "Cerrado".into();
            return;
        }
        if !self.rec_stopping && s.recorder_died() {
            if let Some(rec) = s.take_recording() {
                self.rec_stopping = true;
                self.spawn(move || Msg::RecSaved(rec.finish()));
            }
        }
        self.try_embed();
        if self.volume_dirty {
            self.apply_volume();
        }
    }

    fn try_embed(&mut self) {
        if self.embedded.is_some() || Instant::now() < self.next_embed || self.embed_attempts >= 40 {
            return;
        }
        let (Some(parent), Some(pid)) = (self.own_hwnd, self.session.as_ref().and_then(Session::ffplay_pid)) else {
            return;
        };
        self.embed_attempts += 1;
        self.next_embed = Instant::now() + Duration::from_millis(500);
        let Some(child) = win::find_main_window(pid) else {
            if self.embed_attempts >= 40 {
                self.status = "No pude encontrar la ventana de ffplay (timeout).".into();
            }
            return;
        };
        let (x, y, w, h) = self.physical_video_rect();
        if w < 50 || h < 50 {
            return;
        }
        if win::embed(child, parent, x, y, w, h) {
            self.embedded = Some(child);
            self.last_rect = Some((x, y, w, h));
            self.status = self.tr("st.preview_active").into();
        }
    }

    fn apply_volume(&mut self) {
        let Some(pid) = self.session.as_ref().and_then(Session::ffplay_pid) else { return };
        if self.volume.is_none() {
            self.volume = SessionVolume::find(pid);
        }
        if let Some(v) = &self.volume {
            if v.set(self.cfg.volume, self.cfg.muted) {
                self.volume_dirty = false;
            } else {
                self.volume = None;
            }
        }
    }

    fn physical_video_rect(&self) -> (i32, i32, i32, i32) {
        let ppp = self.ctx.pixels_per_point();
        let r = self.video_rect;
        let x = (r.min.x * ppp).round() as i32;
        let y = (r.min.y * ppp).round() as i32;
        (x, y, (r.max.x * ppp).round() as i32 - x, (r.max.y * ppp).round() as i32 - y)
    }

    fn sync_embed(&mut self) {
        let Some(h) = self.embedded else { return };
        if !win::is_window(h) {
            return;
        }
        let rect = self.physical_video_rect();
        if self.last_rect != Some(rect) {
            win::place(h, rect.0, rect.1, rect.2, rect.3);
            self.last_rect = Some(rect);
        }
    }

    // ---------------------------------------------------------------- input

    fn shortcuts(&mut self, ctx: &egui::Context) {
        let (mut shot, mut full, mut min, mut esc) = (false, false, false, false);
        ctx.input(|i| {
            for e in &i.events {
                if let egui::Event::Key { key, pressed, .. } = e {
                    match (key, pressed) {
                        // Windows only reports PrintScreen on release.
                        (egui::Key::PrintScreen, false) => shot = true,
                        (egui::Key::F11, true) => full = true,
                        (egui::Key::F12, true) => min = true,
                        (egui::Key::Escape, true) => esc = true,
                        _ => {}
                    }
                }
            }
        });
        if shot {
            self.screenshot();
        }
        if full {
            self.set_fullscreen(!self.fullscreen);
        }
        if min {
            ctx.send_viewport_cmd(ViewportCommand::Minimized(true));
        }
        if esc {
            if self.focus_mode {
                self.focus_mode = false;
            } else if self.fullscreen {
                self.set_fullscreen(false);
            }
        }
    }

    fn set_fullscreen(&mut self, on: bool) {
        self.fullscreen = on;
        self.ctx.send_viewport_cmd(ViewportCommand::Fullscreen(on));
    }

    /// Resize handles for the borderless window.
    fn edge_resize(&self, ctx: &egui::Context) {
        if self.fullscreen || ctx.input(|i| i.viewport().maximized.unwrap_or(false)) {
            return;
        }
        let screen = ctx.content_rect();
        let Some(pos) = ctx.input(|i| i.pointer.hover_pos()) else { return };
        let (l, r) = (pos.x - screen.min.x < EDGE, screen.max.x - pos.x < EDGE);
        let (t, b) = (pos.y - screen.min.y < EDGE, screen.max.y - pos.y < EDGE);
        let dir = match (l, r, t, b) {
            (true, _, true, _) => Some((ResizeDirection::NorthWest, CursorIcon::ResizeNorthWest)),
            (_, true, true, _) => Some((ResizeDirection::NorthEast, CursorIcon::ResizeNorthEast)),
            (true, _, _, true) => Some((ResizeDirection::SouthWest, CursorIcon::ResizeSouthWest)),
            (_, true, _, true) => Some((ResizeDirection::SouthEast, CursorIcon::ResizeSouthEast)),
            (true, ..) => Some((ResizeDirection::West, CursorIcon::ResizeWest)),
            (_, true, ..) => Some((ResizeDirection::East, CursorIcon::ResizeEast)),
            (_, _, true, _) => Some((ResizeDirection::North, CursorIcon::ResizeNorth)),
            (_, _, _, true) => Some((ResizeDirection::South, CursorIcon::ResizeSouth)),
            _ => None,
        };
        if let Some((d, cursor)) = dir {
            ctx.set_cursor_icon(cursor);
            if ctx.input(|i| i.pointer.primary_pressed()) {
                ctx.send_viewport_cmd(ViewportCommand::BeginResize(d));
            }
        }
    }

    // ---------------------------------------------------------------- drawing

    fn icon_button(&self, ui: &mut Ui, icon: Icon, tip: &str) -> egui::Response {
        let font = if self.fluent_icons { FontId::new(13.0, FontFamily::Name("icons".into())) } else { FontId::proportional(14.0) };
        ui.add(egui::Button::new(RichText::new(glyph(icon, self.fluent_icons)).font(font)).frame(false).min_size(Vec2::new(30.0, 26.0)))
            .on_hover_text(tip)
    }

    fn sidebar(&mut self, ui: &mut Ui, p: &Pal) {
        // Accent strip.
        let strip = Rect::from_min_size(ui.max_rect().min, Vec2::new(ui.max_rect().width(), 3.0));
        let mesh = {
            let mut m = egui::Mesh::default();
            m.colored_vertex(strip.left_top(), p.accent);
            m.colored_vertex(strip.right_top(), p.accent2);
            m.colored_vertex(strip.right_bottom(), p.accent2);
            m.colored_vertex(strip.left_bottom(), p.accent);
            m.add_triangle(0, 1, 2);
            m.add_triangle(0, 2, 3);
            m
        };
        ui.painter().add(mesh);
        ui.add_space(8.0);
        self.title_row(ui, p);
        ui.add_space(6.0);
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            ui.set_width(ui.available_width() - 8.0);
            self.action_card(ui, p);
            ui.add_space(4.0);
            self.toolbar(ui, p);
            ui.add_space(4.0);
            self.basics(ui, p);
            self.advanced_toggle(ui, p);
            if self.cfg.show_advanced {
                self.advanced(ui, p);
            } else {
                ui.add_space(6.0);
                ui.label(RichText::new(self.tr("lbl.tips")).color(p.sub).size(12.0));
            }
            ui.add_space(12.0);
        });
    }

    fn title_row(&mut self, ui: &mut Ui, p: &Pal) {
        let row = ui.horizontal(|ui| {
            ui.add_space(4.0);
            if let Some(logo) = &self.logo_small {
                ui.add(egui::Image::new(logo).fit_to_exact_size(Vec2::splat(26.0)));
            }
            ui.label(RichText::new("CCV").font(bold(18.0)).color(p.text));
            ui.label(RichText::new(APP_NAME).color(p.sub).size(12.0));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let max = ui.ctx().input(|i| i.viewport().maximized.unwrap_or(false));
                if self.icon_button(ui, Icon::Close, self.tr("tt.close")).clicked() {
                    ui.ctx().send_viewport_cmd(ViewportCommand::Close);
                }
                if self.icon_button(ui, if max { Icon::Restore } else { Icon::Max }, self.tr("tt.maximize")).clicked() {
                    ui.ctx().send_viewport_cmd(ViewportCommand::Maximized(!max));
                }
                let full_icon = if self.fullscreen { Icon::Unfull } else { Icon::Full };
                if self.icon_button(ui, full_icon, self.tr("tt.fullscreen")).clicked() {
                    self.set_fullscreen(!self.fullscreen);
                }
                if self.icon_button(ui, Icon::Min, self.tr("tt.minimize")).clicked() {
                    ui.ctx().send_viewport_cmd(ViewportCommand::Minimized(true));
                }
            });
        });
        // Empty parts of the title row move the window.
        let drag = ui.interact(row.response.rect, Id::unique("ccv.titlebar"), Sense::click_and_drag());
        if drag.drag_started() {
            ui.ctx().send_viewport_cmd(ViewportCommand::StartDrag);
        }
        if drag.double_clicked() {
            let max = ui.ctx().input(|i| i.viewport().maximized.unwrap_or(false));
            ui.ctx().send_viewport_cmd(ViewportCommand::Maximized(!max));
        }
    }

    fn pill(&self, ui: &mut Ui, p: &Pal) {
        let (text, color, bg) = match &self.session {
            Some(s) if s.recording.is_some() => {
                let secs = s.recording_elapsed().unwrap_or_default().as_secs();
                let time = format!("{:02}:{:02}", secs / 60, secs % 60);
                (self.trf("pill.rec", &[("time", &time)]), p.rec, p.err.0)
            }
            Some(_) if self.embedded.is_some() => (self.tr("pill.live").to_string(), p.ok.1, p.ok.0),
            Some(_) => (self.tr("pill.starting").to_string(), p.warn.1, p.warn.0),
            None => (self.tr("pill.idle").to_string(), p.sub, p.hover),
        };
        // The REC dot blinks.
        let blink = self.is_recording() && (ui.input(|i| i.time) % 1.0) > 0.5;
        Frame::new().fill(bg).corner_radius(4).inner_margin(Margin::symmetric(8, 4)).show(ui, |ui| {
            ui.horizontal(|ui| {
                let (r, _) = ui.allocate_exact_size(Vec2::splat(8.0), Sense::hover());
                ui.painter().circle_filled(r.center(), 4.0, if blink { bg } else { color });
                ui.label(RichText::new(text).font(bold(12.5)).color(color));
            });
        });
    }

    fn big_button(ui: &mut Ui, text: &str, fill: Color32, fg: Color32, size: Vec2, font: FontId) -> egui::Response {
        ui.add(egui::Button::new(RichText::new(text).font(font).color(fg)).fill(fill).corner_radius(4).min_size(size))
    }

    fn action_card(&mut self, ui: &mut Ui, p: &Pal) {
        Frame::new().fill(p.card).stroke(Stroke::new(1.0, p.border)).corner_radius(6).inner_margin(12).show(ui, |ui| {
            ui.horizontal(|ui| {
                self.pill(ui, p);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let dev = self.cfg.video_device.clone().unwrap_or_else(|| self.tr("lbl.no_device").into());
                    ui.add(egui::Label::new(RichText::new(dev).color(p.sub).size(12.5)).truncate());
                });
            });
            ui.add_space(8.0);
            let w = ui.available_width();
            let running = self.is_running();
            let (label, fill, fg) = if running {
                (format!("■  {}", self.tr("btn.preview_stop")), p.hover, p.text)
            } else {
                (format!("▶  {}", self.tr("btn.preview_start")), p.accent, p.accent_fg)
            };
            if Self::big_button(ui, &label, fill, fg, Vec2::new(w, 40.0), bold(15.0))
                .on_hover_text(self.tr("tt.preview"))
                .clicked()
            {
                self.toggle_preview();
            }
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                let half = (w - ui.spacing().item_spacing.x) / 2.0;
                let ctrl = ui.input(|i| i.modifiers.ctrl);
                ui.add_enabled_ui(running || ctrl, |ui| {
                    let r = Self::big_button(ui, &format!("📷  {}", self.tr("btn.screenshot")), p.card, p.text, Vec2::new(half, 36.0), bold(13.5))
                        .on_hover_text(self.tr("tt.screenshot"));
                    if r.clicked() {
                        if ctrl {
                            Self::open_in_explorer(&self.cfg.screenshot_dir);
                        } else {
                            self.screenshot();
                        }
                    }
                });
                ui.add_enabled_ui((running && !self.rec_stopping) || ctrl, |ui| {
                    let rec = self.is_recording();
                    let (label, fill, fg) = if rec {
                        (format!("■  {}", self.tr("btn.record_stop")), p.rec, Color32::WHITE)
                    } else {
                        (format!("●  {}", self.tr("btn.record")), p.card, p.text)
                    };
                    let r = Self::big_button(ui, &label, fill, fg, Vec2::new(half, 36.0), bold(13.5))
                        .on_hover_text(self.tr("tt.record"));
                    if r.clicked() {
                        if ctrl {
                            Self::open_in_explorer(&self.cfg.video_dir);
                        } else {
                            self.toggle_record();
                        }
                    }
                });
            });
        });
    }

    fn toolbar(&mut self, ui: &mut Ui, p: &Pal) {
        ui.horizontal(|ui| {
            let mute_icon = if self.cfg.muted { Icon::Mute } else { Icon::Vol };
            if self.icon_button(ui, mute_icon, self.tr("tt.mute")).clicked() {
                self.toggle_mute();
            }
            if self.icon_button(ui, Icon::Focus, self.tr("tt.popup")).clicked() {
                self.toggle_focus();
            }
            ui.add(egui::Label::new(RichText::new(&self.status).color(p.sub).size(12.0)).truncate());
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let theme_icon = if p.dark { Icon::Sun } else { Icon::Moon };
                if self.icon_button(ui, theme_icon, self.tr("tt.theme")).clicked() {
                    self.cfg.theme = if p.dark { "light" } else { "dark" }.into();
                    self.changed();
                }
                if self.icon_button(ui, Icon::Lang, self.tr("tt.lang")).clicked() {
                    self.cfg.language = if self.cfg.language == "es" { "en" } else { "es" }.into();
                    self.changed();
                }
                if self.icon_button(ui, Icon::Side, self.tr("tt.side_toggle")).clicked() {
                    self.cfg.sidebar_side = if self.cfg.sidebar_side == "left" { "right" } else { "left" }.into();
                    self.changed();
                }
            });
        });
    }

    fn help_icon(&self, ui: &mut Ui, key: &str, p: &Pal) {
        if let Some((title, body)) = help(&self.cfg.language, key) {
            ui.label(RichText::new("ⓘ").color(p.muted)).on_hover_text(format!("{title}\n\n{body}"));
        }
    }

    /// Label + combo of string choices bound to `get`/`set`.
    #[allow(clippy::too_many_arguments)]
    fn combo_row(&mut self, ui: &mut Ui, label: &str, id: &str, current: String, options: &[String], help_key: Option<&str>, p: &Pal) -> Option<String> {
        let mut picked = None;
        ui.label(label);
        ui.horizontal(|ui| {
            let w = ui.available_width() - if help_key.is_some() { 22.0 } else { 0.0 };
            ComboBox::from_id_salt(id).width(w - 8.0).selected_text(current.clone()).show_ui(ui, |ui| {
                for o in options {
                    if ui.selectable_label(*o == current, o).clicked() && *o != current {
                        picked = Some(o.clone());
                    }
                }
            });
            if let Some(k) = help_key {
                self.help_icon(ui, k, p);
            }
        });
        ui.end_row();
        picked
    }

    fn quality_options(&self) -> (Vec<String>, String) {
        let cur = format!("{} @ {}fps", self.cfg.resolution, self.cfg.framerate_arg());
        let mut res: Vec<&String> = self.formats.keys().collect();
        res.sort_by_key(|r| std::cmp::Reverse(ffmpeg::parse_res(r).map_or(0, |(w, h)| w as u64 * h as u64)));
        let mut opts: Vec<String> = res
            .into_iter()
            .flat_map(|r| {
                let max = self.formats[r];
                [120, 60, 30].into_iter().filter(move |f| max + 0.5 >= *f as f64).map(move |f| format!("{r} @ {f}fps"))
            })
            .collect();
        if opts.is_empty() {
            let msg = if self.formats_loading { self.tr("lbl.fmt_loading") } else { self.tr("lbl.fmt_no_device") };
            opts.push(msg.to_string());
        }
        let shown = if opts.contains(&cur) || self.formats.is_empty() {
            cur
        } else {
            format!("{cur}  {}", self.tr("lbl.fmt_unsupported"))
        };
        (opts, shown)
    }

    fn basics(&mut self, ui: &mut Ui, p: &Pal) {
        let no_audio = if self.cfg.language == "en" { "(no audio)" } else { "(sin audio)" }.to_string();
        let (videos, audios) = match &self.devices {
            Some((v, a)) => (v.clone(), a.clone()),
            None => (self.cfg.video_device.iter().cloned().collect(), self.cfg.audio_device.iter().cloned().collect()),
        };
        egui::Grid::new("basics").num_columns(2).spacing([10.0, 8.0]).min_col_width(70.0).show(ui, |ui| {
            let cur_v = self.cfg.video_device.clone().unwrap_or_default();
            if let Some(v) = self.combo_row(ui, self.tr("lbl.video"), "video", cur_v, &videos, None, p) {
                self.cfg.video_device = Some(v);
                self.load_formats();
                self.changed();
            }
            let mut a_opts = vec![no_audio.clone()];
            a_opts.extend(audios);
            let cur_a = self.cfg.audio_device.clone().unwrap_or_else(|| no_audio.clone());
            if let Some(a) = self.combo_row(ui, self.tr("lbl.audio"), "audio", cur_a, &a_opts, None, p) {
                self.cfg.audio_device = (a != no_audio).then_some(a);
                self.changed();
            }
            let (opts, shown) = self.quality_options();
            if let Some(q) = self.combo_row(ui, self.tr("lbl.quality"), "quality", shown, &opts, None, p) {
                if let Some((res, fps)) = q.split_once(" @ ") {
                    if let Ok(f) = fps.trim_end_matches("fps").parse::<f64>() {
                        self.cfg.resolution = res.to_string();
                        self.cfg.framerate = f;
                        self.changed();
                    }
                }
            }
            ui.label(self.tr("lbl.volume"));
            ui.horizontal(|ui| {
                let mut vol = self.cfg.volume;
                ui.spacing_mut().slider_width = ui.available_width() - 80.0;
                if ui.add(egui::Slider::new(&mut vol, 0..=100).show_value(false)).changed() {
                    self.set_volume(vol);
                }
                let txt = if self.cfg.muted { "🔇".to_string() } else { format!("{vol}%") };
                ui.label(RichText::new(txt).color(p.text));
                self.help_icon(ui, "volume", p);
            });
            ui.end_row();
        });
    }

    fn issue_count(&self) -> usize {
        self.diags.iter().filter(|d| d.severity != Severity::Ok).count()
    }

    fn advanced_toggle(&mut self, ui: &mut Ui, p: &Pal) {
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            let arrow = if self.cfg.show_advanced { "▾" } else { "▸" };
            let r = ui.add(egui::Button::new(RichText::new(format!("⚙  {}  {arrow}", self.tr("btn.advanced"))).font(bold(13.0)).color(p.sub)).frame(false));
            if r.clicked() {
                self.cfg.show_advanced = !self.cfg.show_advanced;
                self.changed();
            }
            let n = self.issue_count();
            if n > 0 && !self.cfg.show_advanced {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let label = self.trf("chip.issues", &[("n", &n.to_string())]);
                    let r = ui.add(egui::Button::new(RichText::new(label).font(bold(12.0)).color(p.err.1)).fill(p.err.0).corner_radius(4))
                        .on_hover_text(self.tr("tt.chip"));
                    if r.clicked() {
                        self.cfg.show_advanced = true;
                        self.set_collapsed("sec.system", false);
                        self.changed();
                    }
                });
            }
        });
    }

    fn collapsed(&self, key: &str) -> bool {
        self.cfg.extra.get("panel_collapsed").and_then(|m| m.get(key)).and_then(|v| v.as_bool()).unwrap_or(false)
    }

    fn set_collapsed(&mut self, key: &str, v: bool) {
        let m = self.cfg.extra.entry("panel_collapsed").or_insert_with(|| serde_json::json!({}));
        if !m.is_object() {
            *m = serde_json::json!({});
        }
        m[key] = serde_json::Value::Bool(v);
    }

    fn section(&mut self, ui: &mut Ui, key: &str, p: &Pal, body: impl FnOnce(&mut Self, &mut Ui)) {
        ui.add_space(4.0);
        ui.separator();
        let open = !self.collapsed(key);
        let arrow = if open { "▾" } else { "▸" };
        let r = ui.add(egui::Button::new(RichText::new(format!("{arrow}  {}", self.tr(key))).font(bold(13.5)).color(p.text)).frame(false));
        if r.clicked() {
            self.set_collapsed(key, open);
            self.changed();
        }
        if open {
            ui.add_space(4.0);
            body(self, ui);
        }
    }

    fn strings(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    fn advanced(&mut self, ui: &mut Ui, p: &Pal) {
        self.section(ui, "sec.preview_audio", p, |app, ui| {
            egui::Grid::new("g.pa").num_columns(2).spacing([10.0, 8.0]).show(ui, |ui| {
                ui.label(app.tr("lbl.always_on_top"));
                ui.horizontal(|ui| {
                    if ui.checkbox(&mut app.cfg.always_on_top, "").changed() {
                        let level = if app.cfg.always_on_top { egui::WindowLevel::AlwaysOnTop } else { egui::WindowLevel::Normal };
                        ui.ctx().send_viewport_cmd(ViewportCommand::WindowLevel(level));
                        app.changed();
                    }
                    app.help_icon(ui, "always_on_top", p);
                });
                ui.end_row();
                let cur = app.cfg.audio_buffer_size_ms.to_string();
                let opts = Self::strings(&["0", "40", "60", "80", "120", "200"]);
                if let Some(v) = app.combo_row(ui, app.tr("lbl.audio_buffer"), "abuf", cur, &opts, Some("audio_buffer_size_ms"), p) {
                    app.cfg.audio_buffer_size_ms = v.parse().unwrap_or(80);
                    app.changed();
                }
            });
        });
        self.section(ui, "sec.capture", p, |app, ui| {
            ui.horizontal(|ui| {
                let label = app.tr("lbl.clipboard").to_string();
                if ui.checkbox(&mut app.cfg.screenshot_to_clipboard, label).changed() {
                    app.changed();
                }
                app.help_icon(ui, "screenshot_to_clipboard", p);
            });
            ui.horizontal(|ui| {
                let label = app.tr("lbl.png").to_string();
                if ui.checkbox(&mut app.cfg.screenshot_to_file, label).changed() {
                    app.changed();
                }
                app.help_icon(ui, "screenshot_to_file", p);
            });
        });
        self.section(ui, "sec.recording", p, |app, ui| {
            let codec = app.cfg.video_codec.clone();
            let mut adv = format!("GPU: {}", app.gpu.name());
            let mut color = p.sub;
            if codec.contains("nvenc") && app.gpu != Gpu::Nvidia {
                adv += &format!("  ·  '{codec}' requiere NVIDIA");
                color = p.err.1;
            } else if codec.contains("nvenc") {
                adv += "  ·  OK: GPU";
                color = p.ok.1;
            }
            ui.label(RichText::new(adv).color(color).size(12.0));
            egui::Grid::new("g.rec").num_columns(2).spacing([10.0, 8.0]).show(ui, |ui| {
                let rows: [(&str, &str, &str, Vec<String>); 5] = [
                    ("lbl.codec_video", "video_codec", "vcodec", Self::strings(&["libx264", "libx265", "h264_nvenc", "hevc_nvenc"])),
                    ("lbl.preset", "video_preset", "preset", Self::strings(&PRESETS)),
                    ("lbl.codec_audio", "audio_codec", "acodec", Self::strings(&["aac", "libopus", "libmp3lame"])),
                    ("lbl.bitrate", "audio_bitrate", "abitrate", Self::strings(&["96k", "128k", "192k", "256k", "320k"])),
                    ("lbl.container", "container", "container", Self::strings(&["mkv", "mp4"])),
                ];
                for (label, key, id, opts) in rows {
                    let cur = match key {
                        "video_codec" => app.cfg.video_codec.clone(),
                        "video_preset" => app.cfg.video_preset.clone(),
                        "audio_codec" => app.cfg.audio_codec.clone(),
                        "audio_bitrate" => app.cfg.audio_bitrate.clone(),
                        _ => app.cfg.container.clone(),
                    };
                    if let Some(v) = app.combo_row(ui, app.tr(label), id, cur, &opts, Some(key), p) {
                        match key {
                            "video_codec" => app.cfg.video_codec = v,
                            "video_preset" => app.cfg.video_preset = v,
                            "audio_codec" => app.cfg.audio_codec = v,
                            "audio_bitrate" => app.cfg.audio_bitrate = v,
                            _ => app.cfg.container = v,
                        }
                        app.changed();
                    }
                    if key == "video_preset" {
                        ui.label(app.tr("lbl.crf"));
                        ui.horizontal(|ui| {
                            if ui.add(egui::DragValue::new(&mut app.cfg.video_crf).range(0..=51)).changed() {
                                app.changed();
                            }
                            app.help_icon(ui, "video_crf", p);
                        });
                        ui.end_row();
                    }
                }
            });
        });
        self.section(ui, "sec.folders", p, |app, ui| {
            egui::Grid::new("g.dirs").num_columns(2).spacing([10.0, 8.0]).show(ui, |ui| {
                for (label, key) in [("lbl.shots_dir", "screenshot_dir"), ("lbl.videos_dir", "video_dir")] {
                    ui.label(app.tr(label));
                    ui.horizontal(|ui| {
                        let mut v = if key == "video_dir" { app.cfg.video_dir.clone() } else { app.cfg.screenshot_dir.clone() };
                        let edit = ui.add(egui::TextEdit::singleline(&mut v).desired_width(ui.available_width() - 64.0));
                        let mut changed = edit.changed();
                        if ui.button("…").clicked() {
                            if let Some(d) = rfd::FileDialog::new().set_directory(&v).pick_folder() {
                                v = d.to_string_lossy().into_owned();
                                changed = true;
                            }
                        }
                        app.help_icon(ui, key, p);
                        if changed {
                            if key == "video_dir" { app.cfg.video_dir = v } else { app.cfg.screenshot_dir = v }
                            app.changed();
                        }
                    });
                    ui.end_row();
                }
            });
        });
        self.section(ui, "sec.appearance", p, |app, ui| {
            ui.horizontal(|ui| {
                ui.label(app.tr("lbl.accent"));
                ui.add_space(8.0);
                for key in ACCENT_KEYS {
                    let (d, l, _) = accent_preset(key);
                    let c = hex(if p.dark { d[0] } else { l[0] });
                    let (r, resp) = ui.allocate_exact_size(Vec2::splat(18.0), Sense::click());
                    ui.painter().rect_filled(r, 3, c);
                    if app.cfg.accent == key {
                        ui.painter().rect_stroke(r.expand(2.0), 3, Stroke::new(1.5, p.text), egui::StrokeKind::Outside);
                    }
                    if resp.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                        app.cfg.accent = key.into();
                        app.changed();
                    }
                }
            });
        });
        self.section(ui, "sec.system", p, |app, ui| {
            ui.label(RichText::new(app.tr("sys.state")).color(p.sub).size(12.0));
            ui.label(&app.status);
            ui.add_space(6.0);
            ui.label(RichText::new(app.tr("sys.diagnostics")).color(p.sub).size(12.0));
            let mut fix = None;
            for d in &app.diags {
                let (bg, fg) = match d.severity {
                    Severity::Error => p.err,
                    Severity::Warn => p.warn,
                    Severity::Ok => p.ok,
                };
                let card = Frame::new().fill(bg).inner_margin(Margin { left: 12, right: 10, top: 8, bottom: 8 }).corner_radius(3).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.label(RichText::new(&d.message).color(fg).size(12.5));
                    if !d.fixes.is_empty() {
                        ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
                            for f in d.fixes.iter().rev() {
                                let b = egui::Button::new(RichText::new(&f.label).color(fg).font(bold(12.0)))
                                    .fill(bg)
                                    .stroke(Stroke::new(1.0, fg));
                                if ui.add(b).clicked() {
                                    fix = Some(f.clone());
                                }
                            }
                        });
                    }
                });
                let r = card.response.rect;
                ui.painter().rect_filled(Rect::from_min_size(r.min, Vec2::new(3.0, r.height())), 0, fg);
                ui.add_space(4.0);
            }
            if let Some(f) = fix {
                let dev = app.cfg.video_device.clone();
                app.cfg = diagnostics::apply(&app.cfg, &f);
                if app.cfg.video_device != dev {
                    app.load_formats();
                }
                app.changed();
            }
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.label(RichText::new(app.tr("sys.version")).color(p.sub).size(12.0));
                let link = format!("v{APP_VERSION}  ▸  {}", app.tr("sys.history"));
                if ui.link(link).clicked() {
                    Self::open_url(&format!("{APP_REPO_URL}/blob/main/CHANGELOG.md"));
                }
            });
            ui.horizontal(|ui| {
                ui.label(RichText::new(app.tr("sys.updates")).color(p.sub).size(12.0));
                if ui.link(app.update_label()).clicked() {
                    app.on_update_click();
                }
            });
            let label = app.tr("upd.auto").to_string();
            if ui.checkbox(&mut app.cfg.update_check, label).on_hover_text(help(&app.cfg.language, "update_check").map_or(String::new(), |(t, b)| format!("{t}\n\n{b}"))).changed() {
                app.changed();
            }
            let label = if app.cfg.language == "en" { "Create desktop shortcut" } else { "Crear acceso directo" };
            if ui.link(label).clicked() {
                app.status = match crate::shortcut::make_shortcut() {
                    Ok(p) => format!("Acceso directo: {p}"),
                    Err(e) => e,
                };
            }
        });
    }

    fn toast_ui(&mut self, ui: &mut Ui, p: &Pal) {
        let Some(t) = &self.toast else { return };
        if Instant::now() >= t.until {
            self.toast = None;
            return;
        }
        let strip = match t.kind {
            ToastKind::Success => p.ok.1,
            ToastKind::Warning => p.warn.1,
            ToastKind::Error | ToastKind::Rec => p.rec,
            ToastKind::Info => p.accent,
        };
        let area_rect = ui.max_rect();
        egui::Area::new(Id::unique("ccv.toast"))
            .order(egui::Order::Foreground)
            .anchor(Align2::CENTER_BOTTOM, Vec2::new(0.0, -14.0))
            .constrain_to(area_rect)
            .show(ui.ctx(), |ui| {
                let r = Frame::new().fill(hex("#1a1d24")).corner_radius(4).inner_margin(Margin { left: 14, right: 14, top: 9, bottom: 9 }).show(ui, |ui| {
                    ui.set_max_width(SIDEBAR_W - 40.0);
                    ui.label(RichText::new(&t.text).color(hex("#e8eaef")).size(13.0));
                });
                let r = r.response.rect;
                ui.painter().rect_filled(Rect::from_min_size(r.min, Vec2::new(3.0, r.height())), 0, strip);
            });
    }

    fn video_area(&mut self, ui: &mut Ui, p: &Pal) {
        let rect = ui.max_rect();
        ui.painter().rect_filled(rect, 0, p.video_bg);
        self.video_rect = rect;
        let resp = ui.interact(rect, Id::unique("ccv.video"), Sense::click());
        if resp.double_clicked() {
            self.toggle_focus();
        }
        if resp.middle_clicked() {
            self.toggle_mute();
        }
        if resp.hovered() {
            let steps: f32 = ui.input(|i| {
                i.events
                    .iter()
                    .map(|e| match e {
                        egui::Event::MouseWheel { unit: egui::MouseWheelUnit::Line, delta, .. } => delta.y,
                        egui::Event::MouseWheel { delta, .. } => delta.y / 50.0,
                        _ => 0.0,
                    })
                    .sum()
            });
            if steps.abs() >= 0.5 {
                self.set_volume(self.cfg.volume + (steps.round() as i64) * 5);
            }
        }
        if self.embedded.is_some() {
            return;
        }
        // Empty state.
        let center = rect.center();
        let mut y = center.y - 110.0;
        let painter = ui.painter();
        if let Some(logo) = &self.logo_big {
            let r = Rect::from_center_size(Pos2::new(center.x, y + 48.0), Vec2::splat(96.0));
            painter.image(logo.id(), r, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), Color32::WHITE);
        }
        y += 112.0;
        let starting = self.is_running();
        let title = if starting { self.tr("pill.starting") } else { self.tr("lbl.video_placeholder") };
        painter.text(Pos2::new(center.x, y), Align2::CENTER_TOP, title, bold(21.0), p.video_fg);
        y += 36.0;
        let hint = painter.layout(self.tr("lbl.video_hint").into(), FontId::proportional(14.0), p.video_sub, 360.0);
        let hint_h = hint.size().y;
        painter.galley(Pos2::new(center.x - hint.size().x / 2.0, y), hint, p.video_sub);
        y += hint_h + 18.0;
        if !starting {
            let label = format!("▶  {}", self.tr("btn.preview_start"));
            let btn_rect = Rect::from_center_size(Pos2::new(center.x, y + 17.0), Vec2::new(190.0, 34.0));
            let b = egui::Button::new(RichText::new(label).font(bold(14.0)).color(p.accent_fg)).fill(p.accent).corner_radius(3);
            if ui.put(btn_rect, b).clicked() {
                self.toggle_preview();
            }
        }
        // Volume flash while hovering the empty area.
        if let Some(t0) = self.volume_flash {
            if t0.elapsed() < Duration::from_millis(1200) {
                let txt = if self.cfg.muted { "🔇".to_string() } else { format!("🔊 {}%", self.cfg.volume) };
                ui.painter().text(rect.right_top() + Vec2::new(-16.0, 16.0), Align2::RIGHT_TOP, txt, bold(16.0), p.video_fg);
            }
        }
    }

    fn window_geometry(ctx: &egui::Context) -> Option<String> {
        let r = ctx.input(|i| i.viewport().outer_rect)?;
        if ctx.input(|i| i.viewport().maximized.unwrap_or(false) || i.viewport().fullscreen.unwrap_or(false)) {
            return None;
        }
        Some(format!("{}x{}+{}+{}", r.width() as i32, r.height() as i32, r.min.x as i32, r.min.y as i32))
    }

    fn save_now(&mut self) {
        self.save_at = None;
        if let Err(e) = self.cfg.save() {
            self.status = format!("No pude guardar la configuracion: {e}");
        }
    }
}

fn now_epoch() -> f64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0.0, |d| d.as_secs_f64())
}

/// Parses the "WxH+X+Y" geometry the Python build also used.
pub fn parse_geometry(s: &str) -> Option<(Vec2, Pos2)> {
    let (size, pos) = s.split_once('+')?;
    let (w, h) = size.split_once('x')?;
    let (x, y) = pos.split_once('+')?;
    let v = |s: &str| s.parse::<f32>().ok();
    let (w, h) = (v(w)?, v(h)?);
    (w >= 400.0 && h >= 300.0).then_some((Vec2::new(w, h), Pos2::new(v(x)?, v(y)?)))
}

impl eframe::App for App {
    fn logic(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        if self.own_hwnd.is_none() {
            use raw_window_handle::{HasWindowHandle, RawWindowHandle};
            if let Ok(h) = frame.window_handle() {
                if let RawWindowHandle::Win32(w) = h.as_raw() {
                    self.own_hwnd = Some(w.hwnd.get());
                }
            }
        }
        self.drain_messages();
        self.poll_session();
        if self.update_due.is_some_and(|t| Instant::now() >= t) {
            self.update_due = None;
            self.check_updates(false);
        }
        if self.save_at.is_some_and(|t| Instant::now() >= t) {
            self.save_now();
        }
        if let Some(geo) = Self::window_geometry(ctx) {
            self.cfg.extra.insert("window_geometry".into(), geo.into());
        }
        if let Some(t) = self.update_due {
            ctx.request_repaint_after(t.saturating_duration_since(Instant::now()));
        }
        if self.session.is_some() || self.toast.is_some() || self.rec_stopping {
            ctx.request_repaint_after(Duration::from_millis(250));
        }
    }

    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        let key = (self.cfg.theme.clone(), self.cfg.accent.clone());
        let p = palette(&key.0, &key.1);
        if self.style_key != key {
            apply_style(&ctx, &p);
            self.style_key = key;
        }
        self.shortcuts(&ctx);
        self.edge_resize(&ctx);
        if !self.focus_mode {
            let panel = if self.cfg.sidebar_side == "left" { egui::Panel::left("side") } else { egui::Panel::right("side") };
            panel
                .exact_size(SIDEBAR_W)
                .resizable(false)
                .show_separator_line(false)
                .frame(Frame::new().fill(p.bg).inner_margin(Margin { left: 12, right: 6, top: 0, bottom: 0 }))
                .show(ui, |ui| {
                    self.sidebar(ui, &p);
                    self.toast_ui(ui, &p);
                });
        }
        egui::CentralPanel::no_frame().show(ui, |ui| self.video_area(ui, &p));
        self.sync_embed();
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        if let Some(s) = self.session.take() {
            let _ = s.stop();
        }
        self.save_now();
    }
}

pub fn run(cfg: Config) -> eframe::Result {
    let mut viewport = egui::ViewportBuilder::default()
        .with_title(APP_NAME)
        .with_decorations(false)
        .with_min_inner_size([640.0, 400.0])
        .with_inner_size([1200.0, 720.0])
        .with_app_id(paths::APP_ID);
    if let Some((size, pos)) = cfg.extra.get("window_geometry").and_then(|v| v.as_str()).and_then(parse_geometry) {
        viewport = viewport.with_inner_size(size).with_position(pos);
    }
    if let Some(icon) = window_icon() {
        viewport = viewport.with_icon(icon);
    }
    let options = eframe::NativeOptions { viewport, ..Default::default() };
    eframe::run_native(APP_NAME, options, Box::new(|cc| Ok(Box::new(App::new(cc, cfg)))))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn geometry() {
        assert_eq!(parse_geometry("1200x720+10+20"), Some((Vec2::new(1200.0, 720.0), Pos2::new(10.0, 20.0))));
        assert_eq!(parse_geometry("10x10+0+0"), None);
        assert_eq!(parse_geometry(""), None);
    }

    #[test]
    fn every_accent_has_colors() {
        for k in ACCENT_KEYS {
            let p = palette("dark", k);
            assert_ne!(p.accent, p.bg);
        }
    }
}
