//! The real-time side. [`Renderer::render`] runs on the device's audio thread, so it must not
//! allocate, lock, log, or touch files or the database. It uses the ring buffer and atomics only.

use std::sync::{
    Arc,
    atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::*},
};

use cpal::{
    ErrorKind, FromSample, SampleFormat, SizedSample, StreamConfig,
    traits::{DeviceTrait, HostTrait, StreamTrait},
};
use rtrb::{Consumer, Producer, RingBuffer};
use serde::Serialize;
use ts_rs::TS;

use super::sound::{Equaliser, Sound, Target};

/// Level changes glide over this long, which hides clicks on pause, seek and volume.
const GLIDE_MS: f32 = 8.0;

/// Shared between the engine and the callback. Frame counts are absolute for one output.
#[derive(Default)]
pub struct Shared {
    /// Frames taken from the ring, whether heard or discarded.
    pub taken: AtomicU64,
    /// Frames really sent to the device.
    pub heard: AtomicU64,
    /// Frames before this point are stale after a seek or track change.
    pub discard_before: AtomicU64,
    /// Times the ring ran dry while more audio was expected.
    pub underruns: AtomicU64,
    pub paused: AtomicBool,
    /// More audio is coming, so an empty ring is a fault rather than the end.
    pub feeding: AtomicBool,
    gain: AtomicU32,
    equaliser: Target,
}

impl Shared {
    pub fn set_gain(&self, gain: f32) {
        self.gain.store(gain.to_bits(), Relaxed);
    }

    pub fn set_sound(&self, sound: &Sound) {
        self.equaliser.set(sound);
    }
}

pub struct Renderer {
    ring: Consumer<f32>,
    shared: Arc<Shared>,
    equaliser: Equaliser,
    level: f32,
    glide: f32,
    taken: u64,
    starved: bool,
}

impl Renderer {
    /// A ring holding `seconds` of stereo audio, and the two ends of it.
    pub fn new(rate: u32, seconds: f32, shared: Arc<Shared>) -> (Producer<f32>, Self) {
        let frames = (rate as f32 * seconds) as usize;
        let (producer, ring) = RingBuffer::new(frames * 2);
        let glide = 1.0 / (rate as f32 * GLIDE_MS / 1000.0);
        (
            producer,
            Self {
                ring,
                shared,
                equaliser: Equaliser::new(rate),
                level: 0.0,
                glide,
                taken: 0,
                starved: false,
            },
        )
    }

    fn take(&mut self) -> Option<[f32; 2]> {
        if self.ring.slots() < 2 {
            return None;
        }
        let frame = [self.ring.pop().ok()?, self.ring.pop().ok()?];
        self.taken += 1;
        Some(frame)
    }

    /// Fills one device buffer. Mono devices get a mix; extra channels stay silent.
    pub fn render<T: SizedSample + FromSample<f32>>(&mut self, out: &mut [T], channels: usize) {
        let gain = f32::from_bits(self.shared.gain.load(Relaxed));
        let discard_before = self.shared.discard_before.load(Acquire);
        let paused = self.shared.paused.load(Relaxed);
        let mut heard = 0;

        for frame in out.chunks_exact_mut(channels) {
            let stale = self.taken < discard_before;
            let target = if paused || stale { 0.0 } else { gain };
            self.level += (target - self.level).clamp(-self.glide, self.glide);

            if stale && self.level <= 0.0 {
                let left = (discard_before - self.taken) as usize * 2;
                if let Ok(chunk) = self.ring.read_chunk(left.min(self.ring.slots() & !1)) {
                    self.taken += chunk.len() as u64 / 2;
                    chunk.commit_all();
                }
            }

            let silent = self.level <= 0.0 && (paused || self.taken < discard_before);
            let sample = if silent { None } else { self.take() };
            match sample {
                Some(frame_in) => {
                    let [l, r] = self.equaliser.run(frame_in, &self.shared.equaliser);
                    heard += 1;
                    self.starved = false;
                    let (l, r) = (l * self.level, r * self.level);
                    if channels == 1 {
                        frame[0] = T::from_sample((l + r) * 0.5);
                    } else {
                        frame[0] = T::from_sample(l);
                        frame[1] = T::from_sample(r);
                        frame[2..].fill(T::EQUILIBRIUM);
                    }
                }
                None => {
                    frame.fill(T::EQUILIBRIUM);
                    if !silent {
                        self.level = 0.0;
                        if !self.starved && self.shared.feeding.load(Relaxed) {
                            self.starved = true;
                            self.shared.underruns.fetch_add(1, Relaxed);
                        }
                    }
                }
            }
        }
        self.shared.heard.fetch_add(heard, Relaxed);
        self.shared.taken.store(self.taken, Release);
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OutputFault {
    /// The device went away or its format changed; open an output again.
    Lost,
    /// Something happened that playback survives.
    Minor,
}

/// A running output. Dropping it stops the device.
pub trait OutputStream: Send {
    fn set_running(&self, running: bool);
}

pub struct OpenedOutput {
    pub stream: Box<dyn OutputStream>,
    pub producer: Producer<f32>,
    pub shared: Arc<Shared>,
    pub rate: u32,
}

/// Opens outputs. Tests supply their own so they need no sound card.
pub trait OutputFactory: Send {
    fn open(
        &self,
        device: Option<&str>,
        on_fault: Box<dyn Fn(OutputFault) + Send>,
    ) -> Result<OpenedOutput, String>;
}

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct OutputDevice {
    pub id: String,
    pub name: String,
}

/// Lists devices that can play audio. Can take a moment; do not call it from the engine.
pub fn output_devices() -> Vec<OutputDevice> {
    let Ok(devices) = cpal::default_host().output_devices() else {
        return Vec::new();
    };
    devices
        .filter_map(|d| {
            Some(OutputDevice {
                id: d.id().ok()?.to_string(),
                name: d.description().ok()?.name().to_owned(),
            })
        })
        .collect()
}

/// How much decoded audio is kept ready.
const RING_SECONDS: f32 = 2.0;

pub struct DeviceOutput;

struct DeviceStream(cpal::Stream);

impl OutputStream for DeviceStream {
    fn set_running(&self, running: bool) {
        let result = if running {
            self.0.play()
        } else {
            self.0.pause()
        };
        if let Err(error) = result {
            tracing::warn!(%error, running, "could not switch the output");
        }
    }
}

impl OutputFactory for DeviceOutput {
    fn open(
        &self,
        device: Option<&str>,
        on_fault: Box<dyn Fn(OutputFault) + Send>,
    ) -> Result<OpenedOutput, String> {
        let host = cpal::default_host();
        let device = match device {
            Some(id) => id.parse().ok().and_then(|id| host.device_by_id(&id)),
            None => host.default_output_device(),
        }
        .ok_or("No audio output was found")?;
        let supported = device.default_output_config().map_err(|e| e.to_string())?;
        let (format, config) = (supported.sample_format(), StreamConfig::from(supported));
        let shared = Arc::new(Shared::default());
        let (producer, renderer) = Renderer::new(config.sample_rate, RING_SECONDS, shared.clone());
        let rate = config.sample_rate;

        let stream = match format {
            SampleFormat::F32 => start::<f32>(&device, config, renderer, on_fault),
            SampleFormat::I32 => start::<i32>(&device, config, renderer, on_fault),
            SampleFormat::I24 => start::<cpal::I24>(&device, config, renderer, on_fault),
            SampleFormat::I16 => start::<i16>(&device, config, renderer, on_fault),
            SampleFormat::U8 => start::<u8>(&device, config, renderer, on_fault),
            other => return Err(format!("The output uses an unsupported format ({other})")),
        }
        .map_err(|e| e.to_string())?;
        Ok(OpenedOutput {
            stream: Box::new(DeviceStream(stream)),
            producer,
            shared,
            rate,
        })
    }
}

fn start<T: SizedSample + FromSample<f32>>(
    device: &cpal::Device,
    config: StreamConfig,
    mut renderer: Renderer,
    on_fault: Box<dyn Fn(OutputFault) + Send>,
) -> Result<cpal::Stream, cpal::Error> {
    let channels = config.channels as usize;
    device.build_output_stream(
        config,
        move |out: &mut [T], _| renderer.render(out, channels),
        move |error| {
            on_fault(match error.kind() {
                ErrorKind::DeviceChanged | ErrorKind::Xrun | ErrorKind::RealtimeDenied => {
                    OutputFault::Minor
                }
                _ => OutputFault::Lost,
            });
        },
        None,
    )
}
