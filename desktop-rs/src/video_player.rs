//! Plays a video from a stream address or file. ffmpeg decodes, one process for the picture and
//! one for the sound, and this module keeps them in time. It knows nothing about the interface.

use crate::audio_out::{self, AudioQueue, CHANNELS};
use crate::media_cache::ffmpeg_command;
use egui::ColorImage;
use std::collections::VecDeque;
use std::io::Read;
use std::process::{Child, Stdio};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// Largest picture that is decoded; larger videos are scaled down.
const MAX_PIXELS: f64 = 1920.0 * 1080.0;
const MAX_FPS: f64 = 60.0;
/// Memory for decoded pictures.
const FRAME_BYTES: usize = 48 * 1024 * 1024;
/// Seconds of sound to collect before playing goes on.
const SOUND_READY: f64 = 0.25;
/// Seeks that follow each other quicker than this are taken together.
const SEEK_PAUSE: Duration = Duration::from_millis(250);

#[derive(Debug, Clone, PartialEq, Default)]
pub struct MediaInfo {
    /// Seconds, 0 when unknown.
    pub duration: f64,
    /// Size as shown, with rotation and pixel shape applied.
    pub width: f64,
    pub height: f64,
    pub fps: f64,
    pub has_audio: bool,
}

/// Reads what `ffmpeg -i` prints about a file. `None` when it has no picture.
pub fn parse_media_info(text: &str) -> Option<MediaInfo> {
    let mut info = MediaInfo::default();
    let mut in_video = false;
    for line in text.lines().map(str::trim) {
        if let Some(rest) = line.strip_prefix("Duration: ") {
            info.duration = rest.split(',').next().and_then(parse_clock).unwrap_or(0.0);
        } else if line.starts_with("Stream #") {
            in_video = false;
            info.has_audio |= line.contains(": Audio: ");
            if line.contains(": Video: ") && !line.contains("(attached pic)") && info.width == 0.0 {
                in_video = true;
                parse_video_line(line, &mut info);
            }
        } else if in_video {
            let degrees = line
                .split_once("rotation of ")
                .and_then(|(_, r)| r.split(' ').next()?.parse::<f64>().ok());
            if degrees.is_some_and(|d| (d.abs() / 90.0).round() as i64 % 2 == 1) {
                std::mem::swap(&mut info.width, &mut info.height);
                in_video = false;
            }
        }
    }
    (info.width > 0.0 && info.height > 0.0).then_some(info)
}

fn parse_clock(text: &str) -> Option<f64> {
    text.trim()
        .split(':')
        .try_fold(0.0, |sum, part| Some(sum * 60.0 + part.parse::<f64>().ok()?))
}

fn parse_video_line(line: &str, info: &mut MediaInfo) {
    info.fps = 25.0;
    for part in line.split(", ") {
        let mut words = part.split(' ');
        let first = words.next().unwrap_or_default();
        if let Some((w, h)) = first.split_once('x') {
            if let (Ok(w), Ok(h)) = (w.parse::<f64>(), h.parse::<f64>()) {
                (info.width, info.height) = (w, h);
                let shape = part.split_once("SAR ").and_then(|(_, r)| {
                    let (a, b) = r.split(' ').next()?.split_once(':')?;
                    Some(a.parse::<f64>().ok()? / b.parse::<f64>().ok()?)
                });
                if let Some(shape) = shape.filter(|s| s.is_finite() && *s > 0.0) {
                    info.width = (info.width * shape).round();
                }
            }
        } else if words.next() == Some("fps") {
            if let Ok(fps) = first.parse::<f64>() {
                info.fps = fps.clamp(1.0, MAX_FPS);
            }
        }
    }
}

/// The size to decode: not larger than the video, the place it is shown at, or [`MAX_PIXELS`].
fn decode_size(info: &MediaInfo, view: [f32; 2]) -> [usize; 2] {
    // A small window keeps enough detail to be enlarged a little.
    let (vw, vh) = (f64::from(view[0]).max(960.0), f64::from(view[1]).max(540.0));
    let scale = (vw / info.width)
        .min(vh / info.height)
        .min((MAX_PIXELS / (info.width * info.height)).sqrt())
        .min(1.0);
    let even = |v: f64| ((v * scale / 2.0).round() as usize * 2).max(2);
    [even(info.width), even(info.height)]
}

/// Decoded pictures with their time in the video, waiting to be shown.
struct FrameQueue {
    inner: Mutex<Frames>,
    changed: Condvar,
}

#[derive(Default)]
struct Frames {
    ready: VecDeque<(f64, ColorImage)>,
    ended: bool,
    closed: bool,
}

impl FrameQueue {
    fn lock(&self) -> MutexGuard<'_, Frames> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// The decoders from one position on. Dropping it ends them.
struct Session {
    start: f64,
    fps: f64,
    picture: Child,
    sound: Option<Child>,
    frames: Arc<FrameQueue>,
    capacity: usize,
    /// What the decoder complained about.
    errors: Arc<Mutex<String>>,
}

impl Drop for Session {
    fn drop(&mut self) {
        self.frames.lock().closed = true;
        self.frames.changed.notify_all();
        for child in std::iter::once(&mut self.picture).chain(self.sound.as_mut()) {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

impl Session {
    fn start(
        url: &str,
        info: &MediaInfo,
        start: f64,
        view: [f32; 2],
        audio: Option<&Arc<AudioQueue>>,
    ) -> Result<Self, String> {
        let [w, h] = decode_size(info, view);
        let input = |from: f64| {
            let mut command = ffmpeg_command();
            command
                .args(["-nostdin", "-hide_banner", "-loglevel", "error", "-ss"])
                .arg(format!("{from:.3}"))
                .args(["-i", url])
                .stdin(Stdio::null())
                .stdout(Stdio::piped());
            command
        };
        let failed = |e: std::io::Error| format!("Could not start ffmpeg: {e}");
        let mut picture = input(start)
            .args(["-map", "0:V:0", "-an", "-sn", "-dn", "-vf"])
            .arg(format!(
                "fps={}:start_time=0,scale={w}:{h}:flags=bilinear,setsar=1,format=rgba",
                info.fps
            ))
            .args(["-f", "rawvideo", "pipe:1"])
            .stderr(Stdio::piped())
            .spawn()
            .map_err(failed)?;

        let frames = Arc::new(FrameQueue { inner: Mutex::default(), changed: Condvar::new() });
        let capacity = (FRAME_BYTES / (w * h * 4)).clamp(4, 30);
        if let Some(mut out) = picture.stdout.take() {
            let (frames, fps) = (Arc::clone(&frames), info.fps);
            std::thread::spawn(move || {
                let mut bytes = vec![0u8; w * h * 4];
                for number in 0u64.. {
                    if out.read_exact(&mut bytes).is_err() {
                        break;
                    }
                    let image = ColorImage::from_rgba_premultiplied([w, h], &bytes);
                    let mut queue = frames.lock();
                    while queue.ready.len() >= capacity && !queue.closed {
                        queue = frames.changed.wait(queue).unwrap_or_else(|e| e.into_inner());
                    }
                    if queue.closed {
                        return;
                    }
                    queue.ready.push_back((start + number as f64 / fps, image));
                }
                frames.lock().ended = true;
            });
        }
        let errors = Arc::new(Mutex::new(String::new()));
        if let Some(mut err) = picture.stderr.take() {
            let errors = Arc::clone(&errors);
            std::thread::spawn(move || {
                let mut part = [0u8; 1024];
                while let Ok(n @ 1..) = err.read(&mut part) {
                    let mut all = errors.lock().unwrap_or_else(|e| e.into_inner());
                    if all.len() < 4096 {
                        all.push_str(&String::from_utf8_lossy(&part[..n]));
                    }
                }
            });
        }

        let mut session = Self { start, fps: info.fps, picture, sound: None, frames, capacity, errors };
        if let Some(queue) = audio.filter(|_| info.has_audio) {
            let generation = queue.restart();
            let mut sound = input(start)
                .args(["-map", "0:a:0", "-vn", "-sn", "-dn", "-af", "aresample=async=1:first_pts=0"])
                .args(["-ac", &CHANNELS.to_string(), "-ar", &queue.rate().to_string()])
                .args(["-f", "f32le", "pipe:1"])
                .stderr(Stdio::null())
                .spawn()
                .map_err(failed)?;
            if let Some(mut out) = sound.stdout.take() {
                let queue = Arc::clone(queue);
                std::thread::spawn(move || {
                    let mut bytes = [0u8; 8192];
                    let mut samples = Vec::with_capacity(bytes.len() / 4);
                    let mut filled = 0;
                    while let Ok(n @ 1..) = out.read(&mut bytes[filled..]) {
                        filled += n;
                        // Whole frames only, or left and right would change places.
                        let whole = filled - filled % (4 * CHANNELS);
                        samples.clear();
                        samples.extend(
                            bytes[..whole]
                                .chunks_exact(4)
                                .map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]])),
                        );
                        bytes.copy_within(whole..filled, 0);
                        filled -= whole;
                        if !queue.push(generation, &samples) {
                            return;
                        }
                    }
                    queue.finish(generation);
                });
            }
            session.sound = Some(sound);
        }
        Ok(session)
    }
}

type Opened = Result<(MediaInfo, Option<Arc<AudioQueue>>), String>;

pub struct VideoPlayer {
    url: String,
    opening: Option<Arc<Mutex<Option<Opened>>>>,
    info: Option<MediaInfo>,
    audio: Option<Arc<AudioQueue>>,
    session: Option<Session>,
    /// When to start decoding at `position`.
    start_at: Option<Instant>,
    last_start: Option<Instant>,
    view: [f32; 2],
    playing: bool,
    /// Playing waits until enough is decoded.
    buffering: bool,
    ended: bool,
    position: f64,
    last_tick: Instant,
    /// Time of the picture that is shown.
    shown: Option<f64>,
    /// Time of the picture after it.
    next: Option<f64>,
    error: Option<String>,
}

impl Drop for VideoPlayer {
    fn drop(&mut self) {
        self.session = None;
        let opened = self.opening.take().and_then(|slot| slot.lock().ok()?.take());
        let unused = opened.and_then(|result| result.ok()?.1);
        for audio in self.audio.iter().chain(unused.iter()) {
            audio.close();
        }
    }
}

impl VideoPlayer {
    /// Opens the video and plays it from `position` on.
    pub fn open(url: &str, position: f64, view: [f32; 2]) -> Self {
        let mut player = Self {
            url: url.to_string(),
            opening: None,
            info: None,
            audio: None,
            session: None,
            start_at: None,
            last_start: None,
            view,
            playing: true,
            buffering: true,
            ended: false,
            position: position.max(0.0),
            last_tick: Instant::now(),
            shown: None,
            next: None,
            error: None,
        };
        player.probe();
        player
    }

    fn probe(&mut self) {
        let result = Arc::new(Mutex::new(None));
        self.opening = Some(Arc::clone(&result));
        let (url, known) = (self.url.clone(), self.audio.clone());
        std::thread::spawn(move || {
            let opened = probe(&url).map(|info| {
                let audio = known.or_else(|| info.has_audio.then(audio_out::open).flatten());
                (info, audio)
            });
            match result.lock() {
                Ok(mut slot) if Arc::strong_count(&result) > 1 => *slot = Some(opened),
                // The player was closed in the meantime.
                _ => {
                    if let Ok((_, Some(audio))) = opened {
                        audio.close();
                    }
                }
            }
        });
    }

    /// Tries again after an error.
    pub fn retry(&mut self) {
        self.error = None;
        self.buffering = true;
        self.playing = true;
        if self.info.is_some() {
            self.start_at = Some(Instant::now());
        } else {
            self.probe();
        }
    }

    pub fn info(&self) -> Option<&MediaInfo> {
        self.info.as_ref()
    }

    pub fn duration(&self) -> f64 {
        self.info.as_ref().map_or(0.0, |i| i.duration)
    }

    pub fn position(&self) -> f64 {
        self.position
    }

    pub fn is_playing(&self) -> bool {
        self.playing
    }

    pub fn has_ended(&self) -> bool {
        self.ended
    }

    /// The picture stands still because something is still being loaded.
    pub fn is_loading(&self) -> bool {
        self.error.is_none() && self.buffering && (self.playing || self.shown.is_none())
    }

    pub fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }

    pub fn set_playing(&mut self, playing: bool) {
        if playing && self.ended {
            self.seek(0.0);
        }
        self.playing = playing;
        self.last_tick = Instant::now();
        self.update_sound();
    }

    pub fn toggle(&mut self) {
        self.set_playing(!self.playing);
    }

    pub fn skip(&mut self, seconds: f64) {
        self.seek(self.position + seconds);
    }

    pub fn seek(&mut self, position: f64) {
        let last = match self.duration() {
            d if d > 0.0 => (d - 0.1).max(0.0),
            _ => f64::MAX,
        };
        self.position = position.clamp(0.0, last);
        if self.error.is_none() && self.info.is_some() {
            self.restart();
        }
    }

    /// Size of the place the video is shown at, in pixels. Used from the next seek on, or right
    /// away with `now`.
    pub fn set_view(&mut self, view: [f32; 2], now: bool) {
        self.view = view;
        if now && self.session.is_some() && !self.ended {
            self.restart();
        }
    }

    fn restart(&mut self) {
        let now = Instant::now();
        self.session = None;
        self.shown = None;
        self.ended = false;
        self.buffering = true;
        self.update_sound();
        self.start_at = Some(match self.last_start {
            Some(last) if now.duration_since(last) < SEEK_PAUSE => now + SEEK_PAUSE,
            _ => now,
        });
        self.last_start = Some(now);
    }

    fn update_sound(&self) {
        if let Some(audio) = &self.audio {
            audio.set_paused(!self.playing || self.buffering);
        }
    }

    fn fail(&mut self, message: String) {
        self.session = None;
        self.error = Some(message);
        self.playing = false;
        self.update_sound();
    }

    /// Moves on to the present. Returns a new picture when there is one to show.
    pub fn tick(&mut self) -> Option<ColorImage> {
        let now = Instant::now();
        let passed = now.duration_since(self.last_tick).as_secs_f64();
        self.last_tick = now;

        let opened = self.opening.as_ref().and_then(|slot| slot.lock().ok()?.take());
        if let Some(opened) = opened {
            self.opening = None;
            match opened {
                Ok((info, audio)) => {
                    self.info = Some(info);
                    self.audio = audio;
                    self.seek(self.position);
                }
                Err(message) => self.fail(message),
            }
        }
        if self.start_at.is_some_and(|at| at <= now) {
            self.start_at = None;
            if let Some(info) = &self.info {
                match Session::start(&self.url, info, self.position, self.view, self.audio.as_ref()) {
                    Ok(session) => self.session = Some(session),
                    Err(message) => self.fail(message),
                }
            }
        }
        let session = self.session.as_ref()?;
        let sound = self.audio.as_ref().filter(|_| session.sound.is_some());
        let sound_over = sound.is_none_or(|s| s.has_ended() && s.ready() == 0.0);

        if self.playing && !self.buffering {
            self.position = match sound.filter(|_| !sound_over) {
                Some(sound) => self.position.max(session.start + sound.heard()),
                None => self.position + passed,
            };
        }

        let mut picture = None;
        let mut frames = session.frames.lock();
        let due = self.position + 0.25 / session.fps;
        while frames
            .ready
            .front()
            .is_some_and(|(at, _)| self.shown.is_none() && picture.is_none() || *at <= due)
        {
            picture = frames.ready.pop_front();
        }
        if picture.is_some() {
            session.frames.changed.notify_all();
        }
        let (waiting, picture_over) = (frames.ready.len(), frames.ended);
        self.next = frames.ready.front().map(|(at, _)| *at);
        drop(frames);
        if let Some((at, _)) = &picture {
            self.shown = Some(*at);
        }

        let late = self.shown.is_none_or(|at| self.position > at + 2.5 / session.fps);
        let sound_empty = sound.is_some_and(|s| !s.has_ended() && s.ready() == 0.0);
        if self.buffering {
            let pictures = picture_over || waiting >= session.capacity.min(4);
            let sounds = sound.is_none_or(|s| s.has_ended() || s.ready() >= SOUND_READY);
            self.buffering = !(pictures && sounds);
        } else if self.playing && (sound_empty || late && waiting == 0 && !picture_over) {
            self.buffering = true;
        }

        if picture_over && waiting == 0 && sound_over && !self.buffering && self.playing {
            let complaint = session.errors.lock().map(|e| e.trim().to_string()).unwrap_or_default();
            let duration = self.duration();
            if self.shown.is_none() || duration - self.position > 3.0 && !complaint.is_empty() {
                self.fail(describe_error(&complaint));
            } else {
                self.ended = true;
                self.playing = false;
                if duration > 0.0 {
                    self.position = duration;
                }
            }
        }
        self.update_sound();
        picture.map(|(_, image)| image)
    }

    /// When the interface should call [`Self::tick`] again. `None` while nothing moves.
    pub fn next_tick(&self) -> Option<Duration> {
        if self.error.is_some() || self.ended {
            return None;
        }
        let busy = self.opening.is_some() || self.start_at.is_some() || self.buffering;
        if self.playing && !busy {
            let fps = self.info.as_ref().map_or(30.0, |i| i.fps);
            let wait = self.next.map_or(0.5 / fps, |at| at - 0.25 / fps - self.position);
            return Some(Duration::from_secs_f64(wait.clamp(0.002, 0.1)));
        }
        busy.then_some(Duration::from_millis(30))
    }
}

fn probe(url: &str) -> Result<MediaInfo, String> {
    let output = ffmpeg_command()
        .args(["-nostdin", "-hide_banner", "-i", url])
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("Could not start ffmpeg: {e}"))?;
    let text = String::from_utf8_lossy(&output.stderr);
    parse_media_info(&text).ok_or_else(|| describe_error(&text))
}

/// A sentence for the user. The output of ffmpeg contains the address of the stream, so it is
/// not shown as it is.
fn describe_error(output: &str) -> String {
    let text = output.to_ascii_lowercase();
    let lost = ["i/o error", "input/output error", "5xx", "connection", "prematurely", "timed out", "404", "403"];
    if lost.iter().any(|sign| text.contains(sign)) {
        "The connection to the storage was lost or the file can't be read.".to_string()
    } else {
        "The file may be damaged, or in a format that ffmpeg can't play.".to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PHONE: &str = "Input #0, mov,mp4,m4a,3gp,3g2,mj2, from 'http://127.0.0.1/x':
  Metadata:
    title           : Stream #9:9: Audio, 99x99, 5 fps
  Duration: 01:02:03.50, start: 0.000000, bitrate: 17030 kb/s
  Stream #0:0[0x1](eng): Video: hevc (Main) (hvc1 / 0x31637668), yuv420p(tv, bt709), 1920x1080, 16898 kb/s, 29.97 fps, 30 tbr, 600 tbn (default)
    Side data:
      displaymatrix: rotation of -90.00 degrees
  Stream #0:1[0x2](eng): Audio: aac (LC) (mp4a / 0x6134706D), 48000 Hz, stereo, fltp, 128 kb/s (default)
At least one output file must be specified";

    #[test]
    fn reads_what_ffmpeg_prints() {
        let info = parse_media_info(PHONE).unwrap();
        assert_eq!(info.duration, 3723.5);
        assert_eq!((info.width, info.height), (1080.0, 1920.0));
        assert_eq!((info.fps, info.has_audio), (29.97, true));

        let dvd = "  Duration: N/A, start: 0.1\n  Stream #0:0: Audio: mp3, 44100 Hz\n  Stream #0:1: Video: mjpeg, yuvj420p, 600x600, 90k tbr (attached pic)\n  Stream #0:2: Video: mpeg2video, yuv420p, 720x576 [SAR 64:45 DAR 16:9], 25 fps, 25 tbr";
        let info = parse_media_info(dvd).unwrap();
        assert_eq!((info.duration, info.width, info.height), (0.0, 1024.0, 576.0));

        assert_eq!(parse_media_info("x: Invalid data found when processing input"), None);
    }

    #[test]
    fn decodes_no_more_than_the_window_shows() {
        let info = |width, height| MediaInfo { width, height, ..Default::default() };
        assert_eq!(decode_size(&info(3840.0, 2160.0), [3840.0, 2160.0]), [1920, 1080]);
        assert_eq!(decode_size(&info(3840.0, 2160.0), [1280.0, 720.0]), [1280, 720]);
        assert_eq!(decode_size(&info(640.0, 360.0), [1920.0, 1080.0]), [640, 360]);
        assert_eq!(decode_size(&info(1080.0, 1920.0), [1200.0, 800.0]), [450, 800]);
    }
}
