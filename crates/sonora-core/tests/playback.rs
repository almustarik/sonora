//! Drives the whole engine against a fake device that runs faster than real time.

mod common;
use std::{
    path::PathBuf,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering::*},
        mpsc::{Receiver, channel},
    },
    time::{Duration, Instant},
};

use assert_no_alloc::{AllocDisabler, assert_no_alloc};
use common::fixture;
use sonora_core::audio::{
    Engine, EngineOptions, EvenVolume, PlayerEvent, PlayerState, Repeat, Sound, Status,
    TrackSource,
    output::{OpenedOutput, OutputFactory, OutputFault, OutputStream, Renderer, Shared},
};

// Any allocation inside `assert_no_alloc` aborts the test run.
#[global_allocator]
static ALLOCATOR: AllocDisabler = AllocDisabler;

const RATE: u32 = 48_000;
const SPEED: f64 = 8.0;

type FaultHook = Arc<Mutex<Option<Box<dyn Fn(OutputFault) + Send>>>>;

#[derive(Clone, Default)]
struct FakeDevice {
    recorded: Arc<Mutex<Vec<f32>>>,
    fault: FaultHook,
    opened: Arc<Mutex<Vec<Option<String>>>>,
    running: Arc<AtomicBool>,
    real_time: Arc<AtomicBool>,
}

struct FakeStream {
    running: Arc<AtomicBool>,
    alive: Arc<AtomicBool>,
}

impl OutputStream for FakeStream {
    fn set_running(&self, running: bool) {
        self.running.store(running, SeqCst);
    }
}

impl Drop for FakeStream {
    fn drop(&mut self) {
        self.alive.store(false, SeqCst);
    }
}

impl OutputFactory for FakeDevice {
    fn open(
        &self,
        device: Option<&str>,
        on_fault: Box<dyn Fn(OutputFault) + Send>,
    ) -> Result<OpenedOutput, String> {
        self.opened.lock().unwrap().push(device.map(Into::into));
        if device == Some("unplugged") {
            return Err("gone".into());
        }
        *self.fault.lock().unwrap() = Some(on_fault);
        let shared = Arc::new(Shared::default());
        let (producer, mut renderer) = Renderer::new(RATE, 2.0, shared.clone());
        let alive = Arc::new(AtomicBool::new(true));
        let (running, going, recorded) =
            (self.running.clone(), alive.clone(), self.recorded.clone());
        let real_time = self.real_time.clone();
        std::thread::spawn(move || {
            let mut buffer = [0.0_f32; 480 * 2];
            let (mut last, mut owed) = (Instant::now(), 0.0);
            while going.load(SeqCst) {
                std::thread::sleep(Duration::from_millis(1));
                let now = Instant::now();
                let passed = (now - last).as_secs_f64();
                last = now;
                if !running.load(SeqCst) {
                    continue;
                }
                let speed = if real_time.load(SeqCst) { 1.0 } else { SPEED };
                owed += passed.min(0.05) * speed * f64::from(RATE);
                while owed >= 480.0 {
                    owed -= 480.0;
                    assert_no_alloc(|| renderer.render(&mut buffer, 2));
                    recorded.lock().unwrap().extend_from_slice(&buffer);
                }
            }
        });
        let stream = Box::new(FakeStream {
            running: self.running.clone(),
            alive,
        });
        Ok(OpenedOutput {
            stream,
            producer,
            shared,
            rate: RATE,
        })
    }
}

/// A tone whose tags ask for 6.02 dB less on its own, and no change as part of its album.
fn quiet_tagged() -> PathBuf {
    use lofty::{config::WriteOptions, prelude::*, tag::ItemKey};
    static MADE: std::sync::LazyLock<PathBuf> = std::sync::LazyLock::new(|| {
        let path = std::env::temp_dir().join(format!("sonora-gain-{}.flac", std::process::id()));
        std::fs::copy(fixture("tone.flac"), &path).unwrap();
        let mut file = lofty::read_from_path(&path).unwrap();
        let tag = file.primary_tag_mut().unwrap();
        tag.insert_text(ItemKey::ReplayGainTrackGain, "-6.02 dB".into());
        tag.insert_text(ItemKey::ReplayGainTrackPeak, "0.5".into());
        tag.insert_text(ItemKey::ReplayGainAlbumGain, "0.00 dB".into());
        tag.insert_text(ItemKey::ReplayGainAlbumPeak, "0.5".into());
        file.save_to_path(&path, WriteOptions::default()).unwrap();
        path
    });
    MADE.clone()
}

struct Files;
impl TrackSource for Files {
    fn locate(&self, id: i64) -> Result<PathBuf, String> {
        Ok(fixture(match id {
            1 => "tone.flac",
            2 => "tone.opus",
            3 => "tone24.flac",
            4 => "corrupt.mp3",
            5 => return Ok(quiet_tagged()),
            _ => return Err("missing".into()),
        }))
    }
}

struct Rig {
    engine: Engine,
    device: FakeDevice,
    events: Receiver<PlayerEvent>,
    log: Vec<PlayerEvent>,
}

impl Rig {
    fn new(options: EngineOptions) -> Self {
        let device = FakeDevice::default();
        let (tx, events) = channel();
        let engine = Engine::spawn(
            options,
            Box::new(device.clone()),
            Box::new(Files),
            Box::new(move |e| drop(tx.send(e))),
        );
        Self {
            engine,
            device,
            events,
            log: Vec::new(),
        }
    }

    /// For tests that must act before a track ends, which a busy computer could miss otherwise.
    fn in_real_time(self) -> Self {
        self.device.real_time.store(true, SeqCst);
        self
    }

    fn wait(&mut self, what: &str, test: impl Fn(&PlayerState) -> bool) -> PlayerState {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            while let Ok(event) = self.events.try_recv() {
                self.log.push(event);
            }
            let state = self.engine.state();
            if test(&state) {
                return state;
            }
            assert!(
                Instant::now() < deadline,
                "timed out waiting for {what}: {state:?}"
            );
            std::thread::sleep(Duration::from_millis(3));
        }
    }

    fn played(&self) -> Vec<i64> {
        self.log
            .iter()
            .filter_map(|e| match e {
                PlayerEvent::Played { track_id } => Some(*track_id),
                _ => None,
            })
            .collect()
    }

    fn failed(&self) -> Vec<i64> {
        self.log
            .iter()
            .filter_map(|e| match e {
                PlayerEvent::TrackFailed { track_id, .. } => Some(*track_id),
                _ => None,
            })
            .collect()
    }
}

fn on(track: i64) -> impl Fn(&PlayerState) -> bool {
    move |s| s.status == Status::Playing && s.current.is_some_and(|c| c.track_id == track)
}

fn stopped(s: &PlayerState) -> bool {
    s.status == Status::Stopped
}

#[test]
fn plays_through_the_queue_without_gaps_or_dropouts() {
    let mut rig = Rig::new(EngineOptions {
        volume: 1.0,
        ..Default::default()
    });
    rig.engine.play_tracks(vec![1, 2, 3], Some(0));
    for track in [1, 2, 3] {
        rig.wait("track", on(track));
    }
    rig.wait("the end", stopped);
    assert_eq!(rig.played(), [1, 2, 3]);
    assert_eq!(rig.engine.underruns(), 0);

    let recorded = rig.device.recorded.lock().unwrap();
    let loud = |f: &[f32]| f[0].abs() > 0.02;
    let first = recorded.chunks_exact(2).position(loud).unwrap();
    let last = recorded.len() / 2 - recorded.chunks_exact(2).rev().position(loud).unwrap();
    let seconds = (last - first) as f32 / RATE as f32;
    assert!((seconds - 12.0).abs() < 0.1, "heard {seconds} s of 12");
    let quiet = recorded[first * 2..last * 2]
        .chunks(960)
        .filter(|c| c.iter().all(|s| s.abs() < 0.02))
        .count();
    assert_eq!(quiet, 0, "silence between tracks");
}

#[test]
fn seek_pause_and_previous() {
    let mut rig = Rig::new(EngineOptions::default()).in_real_time();
    rig.engine.play_tracks(vec![1, 3], Some(1));
    rig.wait("start", on(3));
    rig.engine.seek(3_000);
    rig.wait("seek", |s| (3_000..3_900).contains(&s.position_ms));
    rig.engine.pause();
    let paused = rig.wait("pause", |s| s.status == Status::Paused);
    std::thread::sleep(Duration::from_millis(700));
    assert_eq!(rig.engine.state().position_ms, paused.position_ms);
    assert!(
        !rig.device.running.load(SeqCst),
        "the device should rest while paused"
    );

    rig.engine.seek(1_000);
    rig.wait("seek while paused", |s| {
        s.position_ms == 1_000 && s.status == Status::Paused
    });
    rig.engine.previous();
    let state = rig.wait("previous", |s| s.current.is_some_and(|c| c.track_id == 1));
    assert_eq!(state.status, Status::Paused);
    rig.engine.toggle();
    rig.wait("resume", on(1));
}

#[test]
fn unplayable_tracks_are_reported_and_skipped() {
    let mut rig = Rig::new(EngineOptions::default());
    rig.engine.play_tracks(vec![99, 4, 1, 99, 2], Some(0));
    rig.wait("first playable", on(1));
    rig.wait("second playable", on(2));
    rig.wait("the end", stopped);
    assert_eq!(rig.failed(), [99, 4, 99]);

    rig.engine.set_repeat(Repeat::All);
    rig.engine.play_tracks(vec![99; 50], Some(0));
    rig.wait("giving up", |s| stopped(s) && s.queue_length == 50);
}

#[test]
fn changing_the_queue_late_changes_what_plays_next() {
    let mut rig = Rig::new(EngineOptions::default()).in_real_time();
    rig.engine.play_tracks(vec![1, 2], Some(0));
    rig.wait("start", on(1));
    // Inside the last two seconds, when track 2 is already decoded.
    rig.engine.seek(2_900);
    rig.wait("late", |s| s.position_ms > 3_000);
    rig.engine.play_next(vec![3]);
    rig.wait("inserted track", on(3));
    rig.engine.set_repeat(Repeat::One);
    rig.engine.seek(3_000);
    rig.wait("near the end", |s| s.position_ms > 3_500);
    rig.wait("repeat", |s| s.position_ms < 1_000);
    assert_eq!(rig.engine.state().current.unwrap().track_id, 3);
}

/// The loudest sample in the last tenth of a second heard.
fn level(device: &FakeDevice) -> f32 {
    let heard = device.recorded.lock().unwrap();
    let recent = &heard[heard.len().saturating_sub(RATE as usize / 5)..];
    recent.iter().fold(0.0, |top, s| top.max(s.abs()))
}

#[test]
fn even_volume_and_equaliser_change_what_is_heard() {
    let rig = Rig::new(EngineOptions {
        volume: 1.0,
        repeat: Repeat::One,
        ..Default::default()
    });
    let expect = |sound: Sound, wanted: f32, what: &str| {
        rig.engine.set_sound(sound);
        let end = Instant::now() + Duration::from_secs(3);
        while (level(&rig.device) - wanted).abs() > 0.02 {
            assert!(
                Instant::now() < end,
                "{what}: {} not {wanted}",
                level(&rig.device)
            );
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(rig.engine.sound(), sound);
    };
    rig.engine.play_tracks(vec![5], Some(0));
    let even = |even_volume| Sound {
        even_volume,
        ..Default::default()
    };
    expect(even(EvenVolume::Off), 0.5, "as recorded");
    expect(even(EvenVolume::Track), 0.25, "evened by track");
    expect(even(EvenVolume::Album), 0.5, "evened by album");
    let mut cut = Sound {
        equaliser: true,
        ..Default::default()
    };
    // The tone is 440 Hz, between the 250 and 500 Hz bands.
    (cut.bands[3], cut.bands[4]) = (-12.0, -12.0);
    expect(cut, 0.11, "cut by the equaliser");
    cut.equaliser = false;
    expect(cut, 0.5, "equaliser off");
    let _ = std::fs::remove_file(quiet_tagged());
}

#[test]
fn losing_the_device_pauses_and_recovers() {
    let mut rig = Rig::new(EngineOptions {
        device: Some("unplugged".into()),
        ..Default::default()
    });
    rig.engine.play_tracks(vec![1], Some(0));
    rig.wait("fallback to the default device", |s| s.position_ms > 500);
    rig.device.fault.lock().unwrap().as_ref().unwrap()(OutputFault::Lost);
    let state = rig.wait("pause", |s| s.status == Status::Paused);
    assert!(state.position_ms >= 500);
    rig.engine.resume();
    rig.wait("resume", |s| {
        s.status == Status::Playing && s.position_ms + 50 >= state.position_ms
    });
    assert_eq!(
        *rig.device.opened.lock().unwrap(),
        [Some("unplugged".into()), None, None]
    );
    rig.wait("the end", stopped);
    let notices = rig
        .log
        .iter()
        .filter(|e| matches!(e, PlayerEvent::Notice { .. }))
        .count();
    assert_eq!(notices, 2);
}

#[test]
fn restoring_waits_for_play() {
    let mut rig = Rig::new(EngineOptions {
        shuffle: true,
        ..Default::default()
    });
    rig.engine.restore(vec![3, 1, 2], 1, 2_000);
    let state = rig.wait("restore", |s| s.status == Status::Paused);
    assert_eq!((state.position_ms, state.queue_index), (2_000, Some(1)));
    assert!(
        rig.device.opened.lock().unwrap().is_empty(),
        "nothing should open before play"
    );
    rig.engine.toggle();
    rig.wait("play", |s| on(1)(s) && s.position_ms >= 2_000);
}

/// Needs a sound card, so it only runs when asked: `cargo test -- --ignored real_device`.
/// Plays at zero volume.
#[test]
#[ignore]
fn real_device_starts_quickly_and_has_no_dropouts() {
    for warm in [false, true] {
        let engine = Engine::spawn(
            EngineOptions {
                volume: 0.0,
                ..Default::default()
            },
            Box::new(sonora_core::audio::output::DeviceOutput),
            Box::new(Files),
            Box::new(|_| {}),
        );
        if warm {
            engine.warm_up();
            std::thread::sleep(Duration::from_millis(2_000));
        }
        let mut waits = Vec::new();
        for track in [1, 3, 2] {
            let before = engine.frames_heard();
            let asked = Instant::now();
            engine.play_tracks(vec![track, 2], Some(0));
            while engine.state().current.is_none_or(|c| c.track_id != track)
                || engine.frames_heard() == before
            {
                assert!(asked.elapsed() < Duration::from_secs(5));
                std::thread::sleep(Duration::from_millis(1));
            }
            waits.push(asked.elapsed().as_millis());
            // Let the output rest, so the next start includes waking it.
            engine.pause();
            std::thread::sleep(Duration::from_millis(900));
        }
        println!("warm: {warm}, sound after {waits:?} ms");
        if warm {
            assert!(waits.iter().all(|&ms| ms < 150), "{waits:?}");
            let (start, from) = (Instant::now(), engine.frames_heard());
            engine.play_tracks(vec![1, 2], Some(0));
            std::thread::sleep(Duration::from_millis(6_000));
            assert_eq!(engine.state().current.unwrap().track_id, 2);
            println!(
                "{} frames in {:?}",
                engine.frames_heard() - from,
                start.elapsed()
            );
        }
        assert_eq!(engine.underruns(), 0);
    }
}
