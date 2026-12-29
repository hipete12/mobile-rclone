//! Plays small generated videos with the real ffmpeg.

use mobile_rclone_desktop::media_cache::RustMediaCompressor;
use mobile_rclone_desktop::video_player::VideoPlayer;
use std::path::Path;
use std::process::Command;
use std::time::{Duration, Instant};

const VIEW: [f32; 2] = [320.0, 240.0];

/// A test picture with a grey level that grows by 40 every second, with sound.
fn make_clip(path: &Path, seconds: u32) {
    let status = Command::new("ffmpeg")
        .args(["-nostdin", "-loglevel", "error", "-y", "-f", "lavfi", "-i"])
        .arg(format!("color=c=black:s=320x240:r=25:d={seconds},format=gray,geq=lum='16+40*floor(T)'"))
        .args(["-f", "lavfi", "-i", &format!("sine=frequency=440:duration={seconds}")])
        .args(["-pix_fmt", "yuv420p", "-c:v", "mpeg4", "-q:v", "2", "-g", "50", "-shortest"])
        .arg(path)
        .status()
        .unwrap();
    assert!(status.success());
}

/// Runs the player until `until` is true and returns the last picture's grey level.
fn run(player: &mut VideoPlayer, what: &str, until: impl Fn(&VideoPlayer) -> bool) -> Option<u8> {
    let deadline = Instant::now() + Duration::from_secs(20);
    let mut level = None;
    loop {
        if let Some(image) = player.tick() {
            level = Some(image.pixels[image.pixels.len() / 2].r());
        }
        if until(player) {
            return level;
        }
        assert!(Instant::now() < deadline, "never happened: {what} ({:?})", player.error());
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// The second of the video a grey level belongs to.
fn second(level: Option<u8>) -> i32 {
    // 16 is black in video levels, and one step of 40 is 46.6 on screen.
    (f64::from(level.expect("a picture")) / 46.6).round() as i32
}

#[test]
fn plays_pauses_seeks_and_ends() {
    if !RustMediaCompressor::has_ffmpeg() {
        eprintln!("ffmpeg is not installed, nothing to test");
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let clip = dir.path().join("clip.mp4");
    make_clip(&clip, 5);
    let mut player = VideoPlayer::open(&clip.to_string_lossy(), 0.0, VIEW);
    assert!(player.is_loading());

    let level = run(&mut player, "first picture", |p| !p.is_loading());
    assert_eq!(second(level), 0);
    let info = player.info().unwrap().clone();
    assert_eq!((info.width, info.height, info.has_audio), (320.0, 240.0, true));
    assert!((info.duration - 5.0).abs() < 0.2);

    // Plays at normal speed, with the picture of the right time.
    // Some sound systems take a moment before they start.
    run(&mut player, "playing has begun", |p| p.position() >= 0.3);
    let began = Instant::now();
    let from = player.position();
    let level = run(&mut player, "1.5 seconds", |p| p.position() >= 1.5);
    let speed = (player.position() - from) / began.elapsed().as_secs_f64();
    assert!((0.7..1.3).contains(&speed), "speed {speed}");
    assert_eq!(second(level), 1);

    player.toggle();
    let paused = player.position();
    let wait = Instant::now();
    run(&mut player, "a pause", |_| wait.elapsed() > Duration::from_millis(300));
    assert_eq!(player.position(), paused);

    // Several quick skips end at the right place, and show it although the video is paused.
    for _ in 0..4 {
        player.skip(0.5);
    }
    let target = player.position();
    assert!((target - paused - 2.0).abs() < 0.001);
    let level = run(&mut player, "picture after the skips", |p| !p.is_loading());
    assert_eq!(second(level), target as i32);
    assert!(!player.is_playing());
    player.skip(-100.0);
    assert_eq!(player.position(), 0.0);
    let level = run(&mut player, "picture at the start", |p| !p.is_loading());
    assert_eq!(second(level), 0);

    player.seek(4.2);
    player.toggle();
    let level = run(&mut player, "the end", VideoPlayer::has_ended);
    assert_eq!(second(level), 4);
    assert_eq!(player.position(), player.duration());
    player.toggle();
    assert!(player.is_playing() && player.position() == 0.0, "starts over");
}

#[test]
fn tells_what_is_wrong_with_a_file() {
    if !RustMediaCompressor::has_ffmpeg() {
        eprintln!("ffmpeg is not installed, nothing to test");
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let broken = dir.path().join("broken.mp4");
    std::fs::write(&broken, b"not a video").unwrap();
    let mut player = VideoPlayer::open(&broken.to_string_lossy(), 0.0, VIEW);
    run(&mut player, "an error", |p| p.error().is_some());
    assert!(player.error().unwrap().contains("damaged"));
    assert!(!player.is_loading() && player.next_tick().is_none());

    make_clip(&broken, 1);
    player.retry();
    run(&mut player, "plays after a retry", |p| p.position() > 0.3);
}
