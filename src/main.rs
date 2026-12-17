//! CCV - Capture Card Viewer.
//!
//! Plays a console through a USB capture card: ffmpeg captures over
//! DirectShow, ffplay shows it, and a second ffmpeg encodes recordings.

// Release builds are GUI apps (no console window); the CLI attaches to the
// terminal it was started from.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod audio;
mod capture;
mod config;
mod diagnostics;
mod ffmpeg;
mod gui;
mod i18n;
mod paths;
mod pipeline;
mod shortcut;
mod update;
mod win;

use config::Config;
use paths::{APP_NAME, APP_VERSION};
use std::io::{BufRead, Write};

const USAGE: &str = "\
Uso: ccv [comando]

Sin comando abre la ventana. Comandos:
  console      Menu de consola
  preview      Vista previa con audio
  screenshot   Captura unica [--no-clipboard] [--no-file]
  record       Grabar video + audio (Enter para detener)
  setup        Re-elegir dispositivos
  settings     Editar configuracion (consola)
  devices      Listar dispositivos DirectShow
  diagnose     Revisar la configuracion contra el hardware
  shortcut     Crear acceso directo en el Escritorio
  --version    Mostrar la version";

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.is_empty() || args[0] == "gui" {
        paths::migrate_legacy_config();
        if let Err(e) = gui::run(Config::load()) {
            eprintln!("{e}");
            std::process::exit(1);
        }
        return;
    }
    win::attach_parent_console();
    std::process::exit(run(args));
}

fn run(args: Vec<String>) -> i32 {
    let cmd = args[0].as_str();
    let flags = &args[args.len().min(1)..];
    match cmd {
        "--version" | "-V" => {
            println!("{APP_VERSION}");
            return 0;
        }
        "--help" | "-h" | "help" => {
            println!("{USAGE}");
            return 0;
        }
        "shortcut" => {
            return match shortcut::make_shortcut() {
                Ok(p) => {
                    println!("Acceso directo creado: {p}");
                    0
                }
                Err(e) => {
                    eprintln!("{e}");
                    1
                }
            };
        }
        _ => {}
    }
    for f in flags {
        if !matches!(f.as_str(), "--no-clipboard" | "--no-file") || cmd != "screenshot" {
            eprintln!("Opcion desconocida: {f}\n\n{USAGE}");
            return 2;
        }
    }

    let missing = ffmpeg::missing_tools();
    if !missing.is_empty() {
        let dir = paths::bin_dir().map_or_else(|| paths::app_dir().join("bin"), |p| p.to_path_buf());
        eprintln!("[!] No se encontraron: {}", missing.join(", "));
        eprintln!("    Coloca ffmpeg.exe y ffplay.exe en: {}", dir.display());
        eprintln!("    (o agrega ffmpeg al PATH del sistema).");
        return 2;
    }

    if cmd == "devices" {
        let (v, a) = ffmpeg::list_dshow_devices();
        println!("Video:");
        v.iter().for_each(|n| println!("  - {n}"));
        println!("Audio:");
        a.iter().for_each(|n| println!("  - {n}"));
        return 0;
    }

    paths::migrate_legacy_config();
    let mut cfg = Config::load();
    if cfg.video_device.is_none() || cmd == "setup" {
        match pick_devices(&mut cfg) {
            Ok(()) => save(&cfg),
            Err(e) => {
                eprintln!("{e}");
                return 1;
            }
        }
    }

    match cmd {
        "setup" => 0,
        "console" => {
            console_menu(&mut cfg);
            0
        }
        "preview" => preview(&cfg),
        "screenshot" => {
            let clip = cfg.screenshot_to_clipboard && !flags.iter().any(|f| f == "--no-clipboard");
            let file = cfg.screenshot_to_file && !flags.iter().any(|f| f == "--no-file");
            screenshot(&cfg, clip, file)
        }
        "record" => record(&cfg),
        "settings" => {
            settings_console(&mut cfg);
            0
        }
        "diagnose" => {
            let formats = ffmpeg::query_supported_formats(cfg.video_device.as_deref().unwrap_or_default());
            for d in diagnostics::compute(&cfg, &formats, ffmpeg::detect_gpu(), false) {
                println!("[{:?}] {}", d.severity, d.message);
                d.fixes.iter().for_each(|f| println!("    -> {}", f.label));
            }
            0
        }
        _ => {
            eprintln!("Comando desconocido: {cmd}\n\n{USAGE}");
            2
        }
    }
}

fn save(cfg: &Config) {
    if let Err(e) = cfg.save() {
        eprintln!("[!] No pude guardar la configuracion: {e}");
    }
}

/// One trimmed line from stdin; "q" once stdin is closed so menus exit.
fn input(prompt: &str) -> String {
    print!("{prompt}");
    let _ = std::io::stdout().flush();
    let mut s = String::new();
    match std::io::stdin().lock().read_line(&mut s) {
        Ok(0) | Err(_) => "q".into(),
        Ok(_) => s.trim().to_string(),
    }
}

fn pick_devices(cfg: &mut Config) -> Result<(), String> {
    let (v, a) = ffmpeg::list_dshow_devices();
    if v.is_empty() {
        return Err("[!] Sin dispositivos de video.".into());
    }
    println!("\nVideo:");
    v.iter().enumerate().for_each(|(i, n)| println!("  [{i}] {n}"));
    let i: usize = input("Elige [0]: ").parse().unwrap_or(0);
    cfg.video_device = Some(v.get(i).unwrap_or(&v[0]).clone());
    println!("\nAudio:\n  [-] (sin audio)");
    a.iter().enumerate().for_each(|(i, n)| println!("  [{i}] {n}"));
    let sel = input("Elige [0 / -]: ");
    cfg.audio_device = if sel == "-" || a.is_empty() {
        None
    } else {
        let i: usize = sel.parse().unwrap_or(0);
        Some(a.get(i).unwrap_or(&a[0]).clone())
    };
    Ok(())
}

fn preview(cfg: &Config) -> i32 {
    let mut s = match pipeline::Session::start(cfg, &format!("{APP_NAME} - Preview"), false) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("[!] No pude iniciar ffmpeg: {e}");
            return 1;
        }
    };
    println!("Preview activo. Cierra la ventana para volver.");
    if let Some(ff) = s.ffplay.as_mut() {
        let _ = ff.wait();
    }
    let err = s.error_text();
    let _ = s.stop();
    if !err.is_empty() {
        eprintln!("{err}");
    }
    0
}

fn screenshot(cfg: &Config, clip: bool, file: bool) -> i32 {
    match capture::take_screenshot(cfg, clip, file, false) {
        Ok(shot) => {
            let mut parts = vec![];
            if let Some(f) = &shot.file {
                parts.push(format!("Guardado: {}", f.display()));
            }
            if shot.clipboard {
                parts.push("portapapeles OK".into());
            }
            println!("{}", parts.join(" · "));
            0
        }
        Err(e) => {
            eprintln!("{e}");
            1
        }
    }
}

fn record(cfg: &Config) -> i32 {
    let mut s = match pipeline::Session::start(cfg, &format!("{APP_NAME} - Preview"), false) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("[!] No pude iniciar ffmpeg: {e}");
            return 1;
        }
    };
    if let Err(e) = s.start_recording(cfg) {
        eprintln!("[!] No pude iniciar la grabacion: {e}");
        let _ = s.stop();
        return 1;
    }
    input("Grabando. ENTER para detener.");
    match s.stop() {
        Ok(Some(saved)) => {
            println!("Detenido: {} ({:.1} MB)", saved.path.display(), saved.size_mb);
            0
        }
        Ok(None) => 0,
        Err(e) => {
            eprintln!("[!] La grabacion no produjo archivo. {e}");
            1
        }
    }
}

fn console_menu(cfg: &mut Config) {
    loop {
        println!("\n=== {APP_NAME} ===");
        println!("  Video: {}", cfg.video_device.as_deref().unwrap_or("(ninguno)"));
        println!("  Audio: {}", cfg.audio_device.as_deref().unwrap_or("(ninguno)"));
        println!("  {} @ {}fps  ({})\n", cfg.resolution, cfg.framerate_arg(), cfg.window_mode);
        println!("  [1] Preview   [2] Captura   [3] Grabar");
        println!("  [s] Config    [q] Salir");
        match input("> ").to_lowercase().as_str() {
            "1" => {
                preview(cfg);
            }
            "2" => {
                screenshot(cfg, cfg.screenshot_to_clipboard, cfg.screenshot_to_file);
            }
            "3" => {
                record(cfg);
            }
            "s" => settings_console(cfg),
            "q" => return,
            _ => {}
        }
    }
}

fn settings_console(cfg: &mut Config) {
    loop {
        println!("\n  [1] resolucion={}", cfg.resolution);
        println!("  [2] fps={}", cfg.framerate_arg());
        println!("  [3] modo={}", cfg.window_mode);
        println!("  [4] caps={}", cfg.screenshot_dir);
        println!("  [5] vids={}", cfg.video_dir);
        println!("  [6] {} preset={} crf={}", cfg.video_codec, cfg.video_preset, cfg.video_crf);
        println!("  [7] {}@{}  [8] container={}", cfg.audio_codec, cfg.audio_bitrate, cfg.container);
        println!("  [9] re-elegir dispositivos    [v] volver");
        let keep = |cur: &str, v: String| if v.is_empty() { cur.to_string() } else { v };
        match input("> ").to_lowercase().as_str() {
            "v" | "q" => return,
            "1" => cfg.resolution = keep(&cfg.resolution, input(&format!("[{}]: ", cfg.resolution))),
            "2" => {
                if let Ok(f) = input(&format!("[{}]: ", cfg.framerate_arg())).parse() {
                    cfg.framerate = f;
                }
            }
            "3" => {
                let x = input("(windowed/fullscreen/borderless): ").to_lowercase();
                if ["windowed", "fullscreen", "borderless"].contains(&x.as_str()) {
                    cfg.window_mode = x;
                }
            }
            "4" => cfg.screenshot_dir = keep(&cfg.screenshot_dir, input(&format!("[{}]: ", cfg.screenshot_dir))),
            "5" => cfg.video_dir = keep(&cfg.video_dir, input(&format!("[{}]: ", cfg.video_dir))),
            "6" => {
                cfg.video_codec = keep(&cfg.video_codec, input(&format!("codec [{}]: ", cfg.video_codec)));
                cfg.video_preset = keep(&cfg.video_preset, input(&format!("preset [{}]: ", cfg.video_preset)));
                if let Ok(c) = input(&format!("crf [{}]: ", cfg.video_crf)).parse() {
                    cfg.video_crf = c;
                }
            }
            "7" => {
                cfg.audio_codec = keep(&cfg.audio_codec, input(&format!("codec [{}]: ", cfg.audio_codec)));
                cfg.audio_bitrate = keep(&cfg.audio_bitrate, input(&format!("bitrate [{}]: ", cfg.audio_bitrate)));
            }
            "8" => {
                let x = input(&format!("(mkv/mp4) [{}]: ", cfg.container)).to_lowercase();
                if x == "mkv" || x == "mp4" {
                    cfg.container = x;
                }
            }
            "9" => {
                if let Err(e) = pick_devices(cfg) {
                    eprintln!("{e}");
                }
            }
            _ => continue,
        }
        save(cfg);
    }
}
