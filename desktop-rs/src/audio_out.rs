//! Sound of the video player: a queue the decoder fills and the sound device empties. How much the
//! device has played is the clock of the player, so that picture and sound stay together.

use std::collections::VecDeque;
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// Stereo samples, left and right in turn.
pub const CHANNELS: usize = 2;
/// Seconds of sound kept ready.
const QUEUE_SECS: usize = 1;

struct Queue {
    samples: VecDeque<f32>,
    /// Counts seeks. A decoder that was started before the last one is ignored.
    generation: u64,
    paused: bool,
    /// The decoder has delivered everything.
    ended: bool,
    closed: bool,
    /// Frames handed to the device since the last seek.
    taken: u64,
    taken_at: Instant,
    /// Seconds until the last frame handed over is heard.
    latency: f64,
    /// Seconds of sound in the last request of the device.
    period: f64,
}

pub struct AudioQueue {
    inner: Mutex<Queue>,
    changed: Condvar,
    rate: u32,
}

impl AudioQueue {
    pub fn new(rate: u32) -> Self {
        Self {
            inner: Mutex::new(Queue {
                samples: VecDeque::new(),
                generation: 0,
                paused: true,
                ended: false,
                closed: false,
                taken: 0,
                taken_at: Instant::now(),
                latency: 0.0,
                period: 0.0,
            }),
            changed: Condvar::new(),
            rate,
        }
    }

    fn lock(&self) -> MutexGuard<'_, Queue> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn rate(&self) -> u32 {
        self.rate
    }

    /// Empties the queue for a new position and returns the generation its decoder has to use.
    pub fn restart(&self) -> u64 {
        let mut q = self.lock();
        q.samples.clear();
        q.generation += 1;
        q.ended = false;
        q.taken = 0;
        q.latency = 0.0;
        q.taken_at = Instant::now();
        self.changed.notify_all();
        q.generation
    }

    pub fn set_paused(&self, paused: bool) {
        self.lock().paused = paused;
    }

    pub fn close(&self) {
        self.lock().closed = true;
        self.changed.notify_all();
    }

    fn is_closed(&self) -> bool {
        self.lock().closed
    }

    /// Adds sound, waiting while the queue is full. False when nobody wants it any more.
    pub fn push(&self, generation: u64, samples: &[f32]) -> bool {
        let limit = self.rate as usize * CHANNELS * QUEUE_SECS;
        let mut q = self.lock();
        loop {
            if q.closed || q.generation != generation {
                return false;
            }
            if q.samples.len() < limit {
                q.samples.extend(samples);
                return true;
            }
            q = self.changed.wait(q).unwrap_or_else(|e| e.into_inner());
        }
    }

    pub fn finish(&self, generation: u64) {
        let mut q = self.lock();
        if q.generation == generation {
            q.ended = true;
        }
    }

    /// Fills the buffer of the device; silence while paused or when nothing is ready.
    /// `latency` is the time until the first frame of `out` is heard.
    pub fn pull(&self, out: &mut [f32], latency: Duration) {
        let mut q = self.lock();
        let count = if q.paused { 0 } else { out.len().min(q.samples.len()) };
        for (slot, sample) in out.iter_mut().zip(q.samples.drain(..count)) {
            *slot = sample;
        }
        out[count..].fill(0.0);
        if count > 0 {
            let frames = count / CHANNELS;
            q.taken += frames as u64;
            q.taken_at = Instant::now();
            q.period = frames as f64 / self.rate as f64;
            q.latency = latency.as_secs_f64() + q.period;
            self.changed.notify_all();
        }
    }

    /// Seconds heard since the last seek.
    pub fn heard(&self) -> f64 {
        let q = self.lock();
        if q.taken == 0 {
            return 0.0;
        }
        let since = q.taken_at.elapsed().as_secs_f64().min(q.latency.max(q.period));
        (q.taken as f64 / self.rate as f64 - q.latency + since).max(0.0)
    }

    /// Seconds of sound that are ready.
    pub fn ready(&self) -> f64 {
        self.lock().samples.len() as f64 / (self.rate as usize * CHANNELS) as f64
    }

    pub fn has_ended(&self) -> bool {
        self.lock().ended
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_clock_follows_what_the_device_has_played() {
        let queue = AudioQueue::new(1000);
        let first = queue.restart();
        assert!(queue.push(first, &[0.5; 1000]));
        let mut out = [1.0; 200];
        queue.pull(&mut out, Duration::ZERO);
        assert_eq!((out[0], queue.heard()), (0.0, 0.0), "silent while paused");

        queue.set_paused(false);
        queue.pull(&mut out, Duration::from_millis(50));
        assert_eq!(out, [0.5; 200]);
        assert!(queue.heard() < 0.05, "still on its way to the speaker");
        std::thread::sleep(Duration::from_millis(200));
        assert!((queue.heard() - 0.1).abs() < 0.001, "no more than was handed over");
        assert!((queue.ready() - 0.4).abs() < 0.001);

        let second = queue.restart();
        assert!(!queue.push(first, &[0.0; 2]), "a decoder from before the seek ends");
        assert_eq!((queue.heard(), queue.ready()), (0.0, 0.0));
        queue.finish(first);
        assert!(!queue.has_ended());
        queue.finish(second);
        assert!(queue.has_ended());
        queue.close();
        assert!(!queue.push(second, &[0.0; 2]));
    }
}

/// Opens the sound device of the system. `None` when there is none.
pub fn open() -> Option<Arc<AudioQueue>> {
    let (tx, rx) = std::sync::mpsc::channel();
    // The device belongs to a thread of its own, some systems don't allow moving it.
    std::thread::Builder::new()
        .name("video-sound".into())
        .spawn(move || device::run(|rate| {
            let queue = Arc::new(AudioQueue::new(rate));
            tx.send(Arc::clone(&queue)).ok().map(|_| queue)
        }))
        .ok()?;
    rx.recv_timeout(Duration::from_secs(4)).ok()
}

/// ALSA, which PipeWire and PulseAudio also provide. Loaded while running, so that the app starts
/// on systems without it.
#[cfg(target_os = "linux")]
mod device {
    use super::{AudioQueue, CHANNELS};
    use libloading::{Library, Symbol};
    use std::ffi::{c_char, c_int, c_long, c_uint, c_ulong, c_void};
    use std::ptr::null_mut;
    use std::sync::Arc;
    use std::time::Duration;

    const RATE: u32 = 48_000;
    const PERIOD: usize = 960;
    const LATENCY_US: c_uint = 80_000;
    const FORMAT_FLOAT_LE: c_int = 14;
    const ACCESS_RW_INTERLEAVED: c_int = 3;

    type Pcm = *mut c_void;
    type Open = unsafe extern "C" fn(*mut Pcm, *const c_char, c_int, c_int) -> c_int;
    type SetParams =
        unsafe extern "C" fn(Pcm, c_int, c_int, c_uint, c_uint, c_int, c_uint) -> c_int;
    type Write = unsafe extern "C" fn(Pcm, *const c_void, c_ulong) -> c_long;
    type Recover = unsafe extern "C" fn(Pcm, c_int, c_int) -> c_int;
    type Delay = unsafe extern "C" fn(Pcm, *mut c_long) -> c_int;
    type Close = unsafe extern "C" fn(Pcm) -> c_int;

    pub fn run(ready: impl FnOnce(u32) -> Option<Arc<AudioQueue>>) {
        // SAFETY: the signatures are those of alsa/pcm.h, and `pcm` is used by this thread only,
        // between a successful open and the close at the end.
        unsafe {
            let Ok(lib) = Library::new("libasound.so.2") else { return };
            let symbols: Result<
                (Symbol<Open>, Symbol<SetParams>, Symbol<Write>, Symbol<Recover>, Symbol<Delay>, Symbol<Close>),
                libloading::Error,
            > = (|| {
                Ok((
                    lib.get(b"snd_pcm_open\0")?,
                    lib.get(b"snd_pcm_set_params\0")?,
                    lib.get(b"snd_pcm_writei\0")?,
                    lib.get(b"snd_pcm_recover\0")?,
                    lib.get(b"snd_pcm_delay\0")?,
                    lib.get(b"snd_pcm_close\0")?,
                ))
            })();
            let Ok((open, set_params, write, recover, delay, close)) = symbols else { return };

            let mut pcm: Pcm = null_mut();
            if open(&mut pcm, c"default".as_ptr(), 0, 0) < 0 {
                return;
            }
            let configured = set_params(
                pcm,
                FORMAT_FLOAT_LE,
                ACCESS_RW_INTERLEAVED,
                CHANNELS as c_uint,
                RATE,
                1,
                LATENCY_US,
            ) >= 0;
            if let Some(queue) = configured.then(|| ready(RATE)).flatten() {
                let mut buffer = vec![0f32; PERIOD * CHANNELS];
                while !queue.is_closed() {
                    let mut waiting: c_long = 0;
                    if delay(pcm, &mut waiting) < 0 {
                        waiting = 0;
                    }
                    let latency = waiting.max(0) as f64 / RATE as f64;
                    queue.pull(&mut buffer, Duration::from_secs_f64(latency));
                    let mut done = 0;
                    while done < PERIOD {
                        let rest = buffer[done * CHANNELS..].as_ptr() as *const c_void;
                        let n = write(pcm, rest, (PERIOD - done) as c_ulong);
                        if n >= 0 {
                            done += n as usize;
                        } else if recover(pcm, n as c_int, 1) < 0 {
                            // The device is gone. Keep the clock running without sound.
                            std::thread::sleep(Duration::from_secs_f64(PERIOD as f64 / RATE as f64));
                            break;
                        }
                    }
                }
            }
            close(pcm);
        }
    }
}

#[cfg(not(target_os = "linux"))]
mod device {
    use super::{AudioQueue, CHANNELS};
    use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
    use cpal::{FromSample, SampleFormat, SizedSample};
    use std::sync::Arc;
    use std::time::Duration;

    pub fn run(ready: impl FnOnce(u32) -> Option<Arc<AudioQueue>>) {
        let Some(device) = cpal::default_host().default_output_device() else { return };
        let Ok(supported) = device.default_output_config() else { return };
        let format = supported.sample_format();
        let config: cpal::StreamConfig = supported.into();
        if !matches!(format, SampleFormat::F32 | SampleFormat::I16 | SampleFormat::I32) {
            return;
        }
        let queue = Arc::new(std::sync::OnceLock::new());
        let stream = match format {
            SampleFormat::I16 => build::<i16>(&device, &config, Arc::clone(&queue)),
            SampleFormat::I32 => build::<i32>(&device, &config, Arc::clone(&queue)),
            _ => build::<f32>(&device, &config, Arc::clone(&queue)),
        };
        let Some(stream) = stream.filter(|s| s.play().is_ok()) else { return };
        let Some(shared) = ready(config.sample_rate.0) else { return };
        let _ = queue.set(Arc::clone(&shared));
        while !shared.is_closed() {
            std::thread::sleep(Duration::from_millis(100));
        }
        drop(stream);
    }

    fn build<T: SizedSample + FromSample<f32>>(
        device: &cpal::Device,
        config: &cpal::StreamConfig,
        queue: Arc<std::sync::OnceLock<Arc<AudioQueue>>>,
    ) -> Option<cpal::Stream> {
        let channels = config.channels as usize;
        let mut stereo: Vec<f32> = Vec::new();
        device
            .build_output_stream(
                config,
                move |out: &mut [T], info: &cpal::OutputCallbackInfo| {
                    stereo.resize(out.len() / channels * CHANNELS, 0.0);
                    match queue.get() {
                        Some(queue) => {
                            let at = info.timestamp();
                            let latency = at.playback.duration_since(&at.callback).unwrap_or_default();
                            queue.pull(&mut stereo, latency);
                        }
                        None => stereo.fill(0.0),
                    }
                    for (frame, sound) in out.chunks_mut(channels).zip(stereo.chunks(CHANNELS)) {
                        for (n, slot) in frame.iter_mut().enumerate() {
                            *slot = T::from_sample(match n {
                                0 if channels == 1 => (sound[0] + sound[1]) * 0.5,
                                0 | 1 => sound[n],
                                _ => 0.0,
                            });
                        }
                    }
                },
                |_| {},
                None,
            )
            .ok()
    }
}
