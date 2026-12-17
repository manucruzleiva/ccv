//! The capture pipeline: one master ffmpeg reads the card and writes
//! matroska to stdout; a tee copies that stream to ffplay (preview) and, while
//! recording, to a second ffmpeg that encodes. Recording never restarts the
//! preview, and the master also keeps a 5 fps PNG for instant screenshots.

use crate::config::Config;
use crate::ffmpeg::{command, tool};
use crate::paths;
use std::collections::HashMap;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{sync_channel, SyncSender, TrySendError};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

type Chunk = Arc<Vec<u8>>;

/// Matroska Cluster element ID: everything before the first one is the
/// header a consumer that joins mid-stream needs.
const CLUSTER_ID: [u8; 4] = [0x1f, 0x43, 0xb6, 0x75];
const HEADER_MAX_SCAN: usize = 256 * 1024;
const QUEUE_MAX: usize = 512;

struct Consumer {
    tx: SyncSender<Chunk>,
    abort: Arc<AtomicBool>,
}

#[derive(Default)]
struct TeeState {
    consumers: HashMap<String, Consumer>,
    scan: Vec<u8>,
    init_segment: Option<Chunk>,
}

impl TeeState {
    /// Feed bytes until the header is found (or we give up scanning).
    fn scan_header(&mut self, chunk: &[u8]) {
        if self.init_segment.is_some() {
            return;
        }
        self.scan.extend_from_slice(chunk);
        if let Some(pos) = self.scan.windows(4).position(|w| w == CLUSTER_ID) {
            self.init_segment = Some(Arc::new(self.scan[..pos].to_vec()));
            self.scan = Vec::new();
        } else if self.scan.len() >= HEADER_MAX_SCAN {
            self.init_segment = Some(Arc::new(self.scan[..8192].to_vec()));
            self.scan = Vec::new();
        }
    }
}

/// Copies one pipe to many writers, each on its own thread with a bounded
/// queue. A writer that falls 2 s behind is dropped so it can't stall the
/// others (or the capture).
#[derive(Clone, Default)]
pub struct Tee {
    state: Arc<Mutex<TeeState>>,
}

impl Tee {
    pub fn start(mut source: impl Read + Send + 'static) -> Tee {
        let tee = Tee::default();
        let state = tee.state.clone();
        thread::spawn(move || {
            let mut buf = vec![0u8; 65536];
            loop {
                let n = match source.read(&mut buf) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => n,
                };
                let chunk: Chunk = Arc::new(buf[..n].to_vec());
                let mut st = state.lock().unwrap();
                st.scan_header(&chunk);
                st.consumers.retain(|_, c| send_within(&c.tx, chunk.clone(), Duration::from_secs(2)));
            }
            // Source closed: let every writer finish and close its pipe.
            state.lock().unwrap().consumers.clear();
        });
        tee
    }

    /// Adds a writer; it first gets the stream header if one is known, so
    /// joining mid-stream still yields a valid file.
    pub fn add(&self, name: &str, mut dst: impl Write + Send + 'static) {
        let (tx, rx) = sync_channel::<Chunk>(QUEUE_MAX);
        let abort = Arc::new(AtomicBool::new(false));
        let stop = abort.clone();
        thread::spawn(move || {
            for chunk in rx {
                if stop.load(Ordering::Relaxed) || dst.write_all(&chunk).is_err() {
                    break;
                }
            }
            let _ = dst.flush();
            // dst drops here: the child sees EOF.
        });
        let mut st = self.state.lock().unwrap();
        if let Some(h) = st.init_segment.clone() {
            let _ = tx.try_send(h);
        }
        st.consumers.insert(name.to_string(), Consumer { tx, abort });
    }

    /// Stops feeding `name`. With `drop_queued`, chunks still queued are
    /// discarded so the pipe closes right away (fast stop for the recorder).
    pub fn remove(&self, name: &str, drop_queued: bool) {
        if let Some(c) = self.state.lock().unwrap().consumers.remove(name) {
            c.abort.store(drop_queued, Ordering::Relaxed);
        }
    }

    pub fn stop(&self) {
        self.state.lock().unwrap().consumers.clear();
    }
}

fn send_within(tx: &SyncSender<Chunk>, chunk: Chunk, limit: Duration) -> bool {
    let deadline = Instant::now() + limit;
    let mut chunk = chunk;
    loop {
        match tx.try_send(chunk) {
            Ok(()) => return true,
            Err(TrySendError::Disconnected(_)) => return false,
            Err(TrySendError::Full(c)) => {
                if Instant::now() >= deadline {
                    return false;
                }
                chunk = c;
                thread::sleep(Duration::from_millis(2));
            }
        }
    }
}

fn dshow_input(cfg: &Config) -> String {
    let vd = cfg.video_device.as_deref().unwrap_or_default();
    match cfg.audio_device.as_deref().filter(|a| !a.is_empty()) {
        Some(ad) => format!("video={vd}:audio={ad}"),
        None => format!("video={vd}"),
    }
}

pub fn master_args(cfg: &Config, latest_frame: &Path) -> Vec<String> {
    let audio = cfg.has_audio();
    let mut a: Vec<String> = ["-hide_banner", "-loglevel", "warning", "-f", "dshow",
        "-rtbufsize", "100M", "-thread_queue_size", "512", "-video_size"]
        .map(String::from)
        .to_vec();
    a.push(cfg.resolution.clone());
    a.push("-framerate".into());
    a.push(cfg.framerate_arg());
    if audio && cfg.audio_buffer_size_ms > 0 {
        a.push("-audio_buffer_size".into());
        a.push(cfg.audio_buffer_size_ms.to_string());
    }
    a.push("-i".into());
    a.push(dshow_input(cfg));
    // Output 1: matroska on stdout (stream copy; carries MJPEG as-is).
    a.extend(["-map", "0:v:0"].map(String::from));
    if audio {
        a.extend(["-map", "0:a:0"].map(String::from));
    }
    a.extend(["-c:v", "copy"].map(String::from));
    if audio {
        a.extend(["-c:a", "pcm_s16le"].map(String::from));
    }
    // 100 ms clusters so data reaches the pipe quickly.
    a.extend(["-flush_packets", "1", "-cluster_time_limit", "100",
        "-cluster_size_limit", "200000", "-f", "matroska", "pipe:1"].map(String::from));
    // Output 2: rolling PNG at 5 fps for instant screenshots.
    a.extend(["-map", "0:v:0", "-an", "-vf", "fps=5", "-update", "1", "-y",
        "-pix_fmt", "rgb24", "-compression_level", "1"].map(String::from));
    a.push(latest_frame.to_string_lossy().into_owned());
    a
}

pub fn recorder_args(cfg: &Config, out: &Path) -> Vec<String> {
    let mut a: Vec<String> = ["-hide_banner", "-loglevel", "warning",
        "-fflags", "+genpts+igndts+discardcorrupt", "-err_detect", "ignore_err",
        "-f", "matroska", "-i", "pipe:0", "-c:v"]
        .map(String::from)
        .to_vec();
    a.push(cfg.video_codec.clone());
    a.push("-preset".into());
    a.push(cfg.video_preset.clone());
    a.push("-crf".into());
    a.push(cfg.video_crf.to_string());
    // Explicit BT.709 TV range so players show the same colors as the preview.
    a.extend(["-pix_fmt", "yuv420p", "-color_range", "tv", "-colorspace", "bt709",
        "-color_primaries", "bt709", "-color_trc", "bt709"].map(String::from));
    if cfg.has_audio() {
        a.extend(["-c:a".to_string(), cfg.audio_codec.clone(), "-b:a".into(), cfg.audio_bitrate.clone()]);
    }
    a.push("-y".into());
    a.push(out.to_string_lossy().into_owned());
    a
}

pub fn ffplay_args(cfg: &Config, title: &str, for_embed: bool) -> Vec<String> {
    // Embedded previews get their level from the Windows audio session (live
    // slider, remembered by Windows per app), so ffplay itself stays at 100.
    let vol = if for_embed { "100".to_string() } else { cfg.volume.clamp(0, 100).to_string() };
    let mut a: Vec<String> = ["-hide_banner", "-loglevel", "warning", "-fflags", "nobuffer",
        "-flags", "low_delay", "-sync", "ext", "-volume", &vol, "-window_title", title, "-framedrop"]
        .map(String::from)
        .to_vec();
    if !for_embed {
        match cfg.window_mode.as_str() {
            "fullscreen" => a.push("-fs".into()),
            "borderless" => a.push("-noborder".into()),
            _ => {}
        }
        if cfg.always_on_top {
            a.push("-alwaysontop".into());
        }
    }
    a.push("-".into());
    a
}

pub fn timestamp() -> String {
    chrono::Local::now().format("%Y%m%d_%H%M%S").to_string()
}

fn log_file(name: &str) -> (PathBuf, Stdio) {
    let p = paths::log_path(name);
    let s = std::fs::File::create(&p).map(Stdio::from).unwrap_or_else(|_| Stdio::null());
    (p, s)
}

/// Waits up to `limit`; true if the process exited.
pub fn wait_for(child: &mut Child, limit: Duration) -> bool {
    let deadline = Instant::now() + limit;
    loop {
        match child.try_wait() {
            Ok(Some(_)) | Err(_) => return true,
            Ok(None) if Instant::now() >= deadline => return false,
            Ok(None) => thread::sleep(Duration::from_millis(50)),
        }
    }
}

fn read_log(p: &Path) -> String {
    std::fs::read(p).map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default()
}

pub struct Recording {
    child: Child,
    pub out_file: PathBuf,
    pub started: Instant,
    log: PathBuf,
}

impl Recording {
    /// Lets ffmpeg finalize the file (kill after 3 s).
    pub fn finish(mut self) -> Result<Saved, String> {
        if !wait_for(&mut self.child, Duration::from_secs(3)) {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
        match std::fs::metadata(&self.out_file) {
            Ok(m) if m.len() > 0 => Ok(Saved {
                path: self.out_file,
                size_mb: m.len() as f64 / (1024.0 * 1024.0),
            }),
            _ => Err(crate::ffmpeg::extract_error(&read_log(&self.log))),
        }
    }
}

/// Outcome of stopping a recording.
pub struct Saved {
    pub path: PathBuf,
    pub size_mb: f64,
}

pub struct Session {
    master: Child,
    master_stdin: Option<ChildStdin>,
    master_log: PathBuf,
    pub ffplay: Option<Child>,
    tee: Tee,
    pub recording: Option<Recording>,
}

impl Session {
    /// Starts the master ffmpeg + ffplay. `for_embed` leaves window flags to
    /// the GUI, which re-parents ffplay's window into its own.
    pub fn start(cfg: &Config, title: &str, for_embed: bool) -> std::io::Result<Session> {
        let frame = paths::latest_frame_path();
        let _ = std::fs::remove_file(&frame);
        let (master_log, err) = log_file("master");
        let mut master = command(tool("ffmpeg"))
            .args(master_args(cfg, &frame))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(err)
            .spawn()?;
        let master_stdin = master.stdin.take();
        let tee = Tee::start(master.stdout.take().expect("piped stdout"));
        let ffplay = command(tool("ffplay"))
            .args(ffplay_args(cfg, title, for_embed))
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn();
        let mut ffplay = match ffplay {
            Ok(p) => p,
            Err(e) => {
                let _ = master.kill();
                return Err(e);
            }
        };
        tee.add("ffplay", ffplay.stdin.take().expect("piped stdin"));
        Ok(Session {
            master,
            master_stdin,
            master_log,
            ffplay: Some(ffplay),
            tee,
            recording: None,
        })
    }

    /// True while the master ffmpeg is still capturing.
    pub fn is_alive(&mut self) -> bool {
        matches!(self.master.try_wait(), Ok(None))
    }

    /// Why the master stopped, from its log.
    pub fn error_text(&self) -> String {
        crate::ffmpeg::extract_error(&read_log(&self.master_log))
    }

    pub fn start_recording(&mut self, cfg: &Config) -> std::io::Result<PathBuf> {
        if let Some(r) = &self.recording {
            return Ok(r.out_file.clone());
        }
        std::fs::create_dir_all(&cfg.video_dir)?;
        let out_file = Path::new(&cfg.video_dir).join(format!("switch_{}.{}", timestamp(), cfg.container));
        let (log, err) = log_file("recorder");
        let mut child = command(tool("ffmpeg"))
            .args(recorder_args(cfg, &out_file))
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(err)
            .spawn()?;
        self.tee.add("recorder", child.stdin.take().expect("piped stdin"));
        self.recording = Some(Recording { child, out_file: out_file.clone(), started: Instant::now(), log });
        Ok(out_file)
    }

    /// Detaches the recorder from the stream and closes its input right
    /// away (queued chunks are dropped). Finish it with `Recording::finish`,
    /// which may block for a few seconds, so the GUI runs it on a thread.
    pub fn take_recording(&mut self) -> Option<Recording> {
        let rec = self.recording.take()?;
        self.tee.remove("recorder", true);
        Some(rec)
    }

    /// Stops the recording and waits for the file. Err carries ffmpeg's complaint.
    pub fn stop_recording(&mut self) -> Result<Option<Saved>, String> {
        self.take_recording().map(Recording::finish).transpose()
    }

    /// True once the recorder exited on its own (bad codec, disk full...).
    pub fn recorder_died(&mut self) -> bool {
        self.recording.as_mut().is_some_and(|r| !matches!(r.child.try_wait(), Ok(None)))
    }

    pub fn ffplay_pid(&self) -> Option<u32> {
        self.ffplay.as_ref().map(Child::id)
    }

    /// True once the preview window process is gone.
    pub fn ffplay_exited(&mut self) -> bool {
        self.ffplay.as_mut().is_none_or(|f| !matches!(f.try_wait(), Ok(None)))
    }

    pub fn recording_elapsed(&self) -> Option<Duration> {
        self.recording.as_ref().map(|r| r.started.elapsed())
    }

    /// Stops everything; returns the recording if one was running.
    pub fn stop(mut self) -> Result<Option<Saved>, String> {
        let saved = self.stop_recording();
        self.tee.stop();
        if let Some(mut stdin) = self.master_stdin.take() {
            let _ = stdin.write_all(b"q\n");
        }
        if !wait_for(&mut self.master, Duration::from_secs(10)) {
            let _ = self.master.kill();
            let _ = self.master.wait();
        }
        if let Some(mut ff) = self.ffplay.take() {
            if !wait_for(&mut ff, Duration::from_secs(3)) {
                let _ = ff.kill();
                let _ = ff.wait();
            }
        }
        saved
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::channel;

    struct ChanWriter(std::sync::mpsc::Sender<Vec<u8>>);
    impl Write for ChanWriter {
        fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
            self.0.send(b.to_vec()).map_err(std::io::Error::other)?;
            Ok(b.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn header_detection() {
        let mut st = TeeState::default();
        st.scan_header(b"EBMLhead\x1f\x43");
        assert!(st.init_segment.is_none());
        st.scan_header(b"\xb6\x75cluster");
        assert_eq!(st.init_segment.as_deref().map(Vec::as_slice), Some(&b"EBMLhead"[..]));
    }

    #[test]
    fn late_consumer_gets_header_then_live_data() {
        let (src_tx, src_rx) = channel::<Vec<u8>>();
        struct ChanReader(std::sync::mpsc::Receiver<Vec<u8>>, Vec<u8>);
        impl Read for ChanReader {
            fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
                if self.1.is_empty() {
                    match self.0.recv() {
                        Ok(v) => self.1 = v,
                        Err(_) => return Ok(0),
                    }
                }
                let n = buf.len().min(self.1.len());
                buf[..n].copy_from_slice(&self.1[..n]);
                self.1.drain(..n);
                Ok(n)
            }
        }
        let tee = Tee::start(ChanReader(src_rx, Vec::new()));
        let (a_tx, a_rx) = channel();
        tee.add("a", ChanWriter(a_tx));
        src_tx.send(b"HDR\x1f\x43\xb6\x75one".to_vec()).unwrap();
        assert_eq!(a_rx.recv_timeout(Duration::from_secs(2)).unwrap(), b"HDR\x1f\x43\xb6\x75one");
        let (b_tx, b_rx) = channel();
        tee.add("b", ChanWriter(b_tx));
        src_tx.send(b"two".to_vec()).unwrap();
        assert_eq!(b_rx.recv_timeout(Duration::from_secs(2)).unwrap(), b"HDR");
        assert_eq!(b_rx.recv_timeout(Duration::from_secs(2)).unwrap(), b"two");
        tee.remove("a", true);
        drop(src_tx);
        assert!(b_rx.recv_timeout(Duration::from_secs(2)).is_err(), "closed when source ends");
    }

    #[test]
    fn args_match_python_build() {
        let mut cfg = Config {
            video_device: Some("Cam".into()),
            audio_device: Some("Mic".into()),
            ..Config::default()
        };
        let m = master_args(&cfg, Path::new("f.png")).join(" ");
        assert!(m.contains("-video_size 1920x1080 -framerate 60 -audio_buffer_size 80 -i video=Cam:audio=Mic"));
        assert!(m.contains("-map 0:a:0 -c:v copy -c:a pcm_s16le"));
        assert!(m.ends_with("-compression_level 1 f.png"));
        let r = recorder_args(&cfg, Path::new("o.mkv")).join(" ");
        assert!(r.contains("-c:v libx264 -preset veryfast -crf 20"));
        assert!(r.ends_with("-c:a aac -b:a 192k -y o.mkv"));
        cfg.audio_device = None;
        assert!(!recorder_args(&cfg, Path::new("o.mkv")).contains(&"-c:a".to_string()));
        cfg.always_on_top = true;
        assert!(ffplay_args(&cfg, "t", false).contains(&"-alwaysontop".to_string()));
        assert!(!ffplay_args(&cfg, "t", true).contains(&"-alwaysontop".to_string()));
    }
}
