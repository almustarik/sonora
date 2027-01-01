//! The engine thread: owns the queue, the decoder and the output, and reports what happens.

use std::{
    collections::VecDeque,
    path::PathBuf,
    sync::{
        Arc, Mutex,
        atomic::Ordering::*,
        mpsc::{Receiver, RecvTimeoutError, Sender, channel},
    },
    time::{Duration, Instant},
};

use serde::Serialize;
use ts_rs::TS;

use super::{
    decoder::TrackDecoder,
    output::{OpenedOutput, OutputFactory, OutputFault, Shared},
    queue::{Queue, QueueItem, Repeat},
    sound::{EvenVolume, Loudness, Sound},
};

/// Give up after this many unplayable tracks in a row.
const MAX_SKIPS: usize = 10;
const POSITION_EVERY: Duration = Duration::from_millis(250);
/// Keep the device running briefly after a pause so the fade-out is heard.
const STOP_DEVICE_AFTER: Duration = Duration::from_millis(500);
/// Previous restarts the track when this far in.
const RESTART_AFTER_MS: u64 = 3_000;
const PLAYED_AFTER_MS: u64 = 30_000;

/// Finds the file behind a track. Called on the engine thread.
pub trait TrackSource: Send {
    fn locate(&self, track_id: i64) -> Result<PathBuf, String>;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum Status {
    #[default]
    Stopped,
    Playing,
    Paused,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct PlayerState {
    pub status: Status,
    pub current: Option<QueueItem>,
    pub queue_index: Option<usize>,
    pub queue_length: usize,
    /// Changes whenever the queue's contents or order change.
    pub queue_revision: u32,
    pub position_ms: u64,
    pub duration_ms: u64,
    pub volume: f32,
    pub shuffle: bool,
    pub repeat: Repeat,
}

#[derive(Debug, Clone, Serialize, TS)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
#[ts(export)]
pub enum PlayerEvent {
    State {
        state: PlayerState,
    },
    Position {
        position_ms: u64,
    },
    /// The listener heard enough of this track for it to count as a play.
    Played {
        track_id: i64,
    },
    TrackFailed {
        track_id: i64,
        message: String,
    },
    /// Something to tell the listener that is not about one track.
    Notice {
        message: String,
    },
}

#[derive(Debug, Clone)]
pub struct EngineOptions {
    pub volume: f32,
    pub shuffle: bool,
    pub repeat: Repeat,
    pub device: Option<String>,
    pub sound: Sound,
}

impl Default for EngineOptions {
    fn default() -> Self {
        Self {
            volume: 0.8,
            shuffle: false,
            repeat: Repeat::Off,
            device: None,
            sound: Sound::default(),
        }
    }
}

enum Command {
    WarmUp,
    PlayTracks {
        ids: Vec<i64>,
        start: Option<usize>,
    },
    Restore {
        ids: Vec<i64>,
        index: usize,
        position_ms: u64,
    },
    Resume,
    Pause,
    Toggle,
    Next,
    Previous,
    Seek(u64),
    Volume(f32),
    Shuffle(bool),
    Repeat(Repeat),
    PlayNext(Vec<i64>),
    Append(Vec<i64>),
    Remove(u64),
    Reorder {
        uid: u64,
        to: usize,
    },
    JumpTo(u64),
    ClearOthers,
    Device(Option<String>),
    Sound(Sound),
    OutputFault {
        epoch: u32,
        fault: OutputFault,
    },
    Shutdown,
}

#[derive(Default)]
struct Published {
    state: PlayerState,
    queue: Arc<Vec<QueueItem>>,
    shared: Option<Arc<Shared>>,
    sound: Sound,
}

/// Handle to the engine. Methods return at once; results arrive as [`PlayerEvent`]s.
pub struct Engine {
    commands: Sender<Command>,
    published: Arc<Mutex<Published>>,
    thread: Option<std::thread::JoinHandle<()>>,
}

macro_rules! commands {
    ($($(#[$doc:meta])* $name:ident($($arg:ident: $ty:ty),*) => $command:expr;)*) => {
        $($(#[$doc])* pub fn $name(&self, $($arg: $ty),*) {
            let _ = self.commands.send($command);
        })*
    };
}

impl Engine {
    pub fn spawn(
        options: EngineOptions,
        factory: Box<dyn OutputFactory>,
        source: Box<dyn TrackSource>,
        events: Box<dyn Fn(PlayerEvent) + Send>,
    ) -> Self {
        let (commands, inbox) = channel();
        let published = Arc::new(Mutex::new(Published::default()));
        let mut queue = Queue::default();
        queue.set_shuffle(options.shuffle);
        queue.set_repeat(options.repeat);
        let worker = Worker {
            inbox,
            commands: commands.clone(),
            factory,
            source,
            events,
            published: published.clone(),
            queue,
            queue_revision: 0,
            status: Status::Stopped,
            volume: options.volume.clamp(0.0, 1.0),
            device: options.device,
            sound: options.sound.checked(),
            factor: 1.0,
            output: None,
            epoch: 0,
            decoding: None,
            carry: Vec::new(),
            segments: VecDeque::new(),
            written: 0,
            prefetch_tried: false,
            resume_at_ms: 0,
            idle_since: Some(Instant::now()),
            last_position: Instant::now(),
        };
        worker.publish();
        let thread = std::thread::Builder::new()
            .name("sonora-audio".into())
            .spawn(move || worker.run())
            .expect("the system can start a thread");
        Self {
            commands,
            published,
            thread: Some(thread),
        }
    }

    pub fn state(&self) -> PlayerState {
        self.published.lock().unwrap().state.clone()
    }

    pub fn queue(&self) -> Arc<Vec<QueueItem>> {
        self.published.lock().unwrap().queue.clone()
    }

    pub fn sound(&self) -> Sound {
        self.published.lock().unwrap().sound
    }

    /// Dropouts since the current output opened.
    pub fn underruns(&self) -> u64 {
        let published = self.published.lock().unwrap();
        published
            .shared
            .as_ref()
            .map_or(0, |s| s.underruns.load(Relaxed))
    }

    /// Frames sent to the current output so far, for measuring start-up latency.
    pub fn frames_heard(&self) -> u64 {
        let published = self.published.lock().unwrap();
        published
            .shared
            .as_ref()
            .map_or(0, |s| s.heard.load(Relaxed))
    }

    commands! {
        /// Opens the output ahead of time. Windows can take most of a second to do it, which
        /// would otherwise delay the first track.
        warm_up() => Command::WarmUp;
        /// Replaces the queue and plays. `start: None` lets shuffle choose.
        play_tracks(ids: Vec<i64>, start: Option<usize>) => Command::PlayTracks { ids, start };
        /// Loads a saved queue without playing it.
        restore(ids: Vec<i64>, index: usize, position_ms: u64) =>
            Command::Restore { ids, index, position_ms };
        resume() => Command::Resume;
        pause() => Command::Pause;
        toggle() => Command::Toggle;
        next() => Command::Next;
        previous() => Command::Previous;
        seek(position_ms: u64) => Command::Seek(position_ms);
        set_volume(volume: f32) => Command::Volume(volume);
        set_shuffle(on: bool) => Command::Shuffle(on);
        set_repeat(repeat: Repeat) => Command::Repeat(repeat);
        play_next(ids: Vec<i64>) => Command::PlayNext(ids);
        append(ids: Vec<i64>) => Command::Append(ids);
        remove(uid: u64) => Command::Remove(uid);
        reorder(uid: u64, to: usize) => Command::Reorder { uid, to };
        jump_to(uid: u64) => Command::JumpTo(uid);
        clear_others() => Command::ClearOthers;
        set_device(id: Option<String>) => Command::Device(id);
        set_sound(sound: Sound) => Command::Sound(sound);
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        let _ = self.commands.send(Command::Shutdown);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// A stretch of one track inside the output's frame count.
struct Segment {
    item: QueueItem,
    start: u64,
    base_ms: u64,
    duration_ms: u64,
    /// Output's `heard` count when this began, for deciding what counts as a play.
    heard_from: Option<u64>,
    counted: bool,
}

struct Worker {
    inbox: Receiver<Command>,
    commands: Sender<Command>,
    factory: Box<dyn OutputFactory>,
    source: Box<dyn TrackSource>,
    events: Box<dyn Fn(PlayerEvent) + Send>,
    published: Arc<Mutex<Published>>,

    queue: Queue,
    queue_revision: u32,
    status: Status,
    volume: f32,
    device: Option<String>,
    sound: Sound,
    /// Evens out the volume of the track being decoded.
    factor: f32,

    output: Option<OpenedOutput>,
    epoch: u32,
    decoding: Option<(TrackDecoder, QueueItem)>,
    /// Decoded audio that did not fit in the ring yet.
    carry: Vec<f32>,
    /// Front is what is being heard; a second one means the next track is already decoded.
    segments: VecDeque<Segment>,
    written: u64,
    prefetch_tried: bool,
    /// Where to start when nothing is loaded yet.
    resume_at_ms: u64,
    idle_since: Option<Instant>,
    last_position: Instant,
}

impl Worker {
    fn run(mut self) {
        loop {
            let first = match self.wait_time() {
                Some(wait) => match self.inbox.recv_timeout(wait) {
                    Ok(command) => Some(command),
                    Err(RecvTimeoutError::Timeout) => None,
                    Err(RecvTimeoutError::Disconnected) => return,
                },
                None => match self.inbox.recv() {
                    Ok(command) => Some(command),
                    Err(_) => return,
                },
            };
            if let Some(command) = first {
                if matches!(command, Command::Shutdown) {
                    return;
                }
                self.handle(command);
                self.publish();
            }
            self.feed();
            self.observe();
        }
    }

    /// `None` means sleep until a command arrives, so an idle player uses no CPU.
    fn wait_time(&self) -> Option<Duration> {
        if self.status == Status::Playing {
            if self.clearing_stale() {
                // The ring is about to empty; be there to refill it.
                return Some(Duration::from_millis(1));
            }
            let hungry = self.decoding.is_some()
                && self
                    .output
                    .as_ref()
                    .is_some_and(|o| o.producer.slots() > o.producer.buffer().capacity() / 4);
            return Some(Duration::from_millis(if hungry { 0 } else { 40 }));
        }
        self.idle_since.map(|_| STOP_DEVICE_AFTER)
    }

    /// The callback has not yet thrown away audio from before the last seek or track change.
    fn clearing_stale(&self) -> bool {
        self.output
            .as_ref()
            .is_some_and(|o| o.shared.taken.load(Acquire) < o.shared.discard_before.load(Relaxed))
    }

    fn handle(&mut self, command: Command) {
        match command {
            Command::WarmUp => {
                self.ensure_output();
            }
            Command::PlayTracks { ids, start } => {
                self.queue.replace(&ids, start);
                self.queue_changed();
                match self.queue.current_index() {
                    Some(index) => self.start(index, 0, true),
                    None => self.stop(),
                }
            }
            Command::Restore {
                ids,
                index,
                position_ms,
            } => {
                // Saved in play order, so keep that order even when shuffle is on.
                let shuffle = self.queue.shuffle();
                self.queue.set_shuffle(false);
                self.queue.replace(&ids, Some(index));
                self.queue.adopt_shuffle(shuffle);
                self.queue_changed();
                self.unload();
                self.resume_at_ms = position_ms;
                self.status = if self.queue.current().is_some() {
                    Status::Paused
                } else {
                    Status::Stopped
                };
            }
            Command::Resume => self.resume(),
            Command::Pause => self.pause(),
            Command::Toggle if self.status == Status::Playing => self.pause(),
            Command::Toggle => self.resume(),
            Command::Next => match self.queue.following() {
                Some(index) => self.start(index, 0, true),
                None => self.stop(),
            },
            Command::Previous => {
                let index = match self.queue.preceding() {
                    Some(index) if self.position_ms() < RESTART_AFTER_MS => Some(index),
                    _ => self.queue.current_index(),
                };
                if let Some(index) = index {
                    self.start(index, 0, self.status != Status::Paused);
                }
            }
            Command::Seek(ms) => self.seek(ms),
            Command::Volume(volume) => {
                self.volume = if volume.is_finite() {
                    volume.clamp(0.0, 1.0)
                } else {
                    0.0
                };
                self.apply_gain();
            }
            Command::Shuffle(on) => {
                self.queue.set_shuffle(on);
                self.queue_changed();
            }
            Command::Repeat(repeat) => {
                self.queue.set_repeat(repeat);
                self.recheck_prefetch();
            }
            Command::PlayNext(ids) => {
                self.queue.play_next(&ids);
                self.queue_changed();
            }
            Command::Append(ids) => {
                self.queue.append(&ids);
                self.queue_changed();
            }
            Command::Remove(uid) => {
                let was_current = self.queue.remove(uid);
                if was_current {
                    self.queue_revision += 1;
                    match self.queue.current_index() {
                        Some(index) => self.start(index, 0, self.status == Status::Playing),
                        None => self.stop(),
                    }
                } else {
                    self.queue_changed();
                }
            }
            Command::Reorder { uid, to } => {
                self.queue.reorder(uid, to);
                self.queue_changed();
            }
            Command::JumpTo(uid) => {
                if let Some(index) = self.queue.items().iter().position(|i| i.uid == uid) {
                    self.start(index, 0, true);
                }
            }
            Command::ClearOthers => {
                self.queue.clear_others();
                self.queue_changed();
            }
            Command::Device(device) => {
                self.device = device;
                self.reopen_output(self.status == Status::Playing);
            }
            Command::Sound(sound) => self.change_sound(sound.checked()),
            Command::OutputFault { epoch, fault } if epoch == self.epoch => match fault {
                OutputFault::Minor => tracing::debug!("the output reported a minor fault"),
                OutputFault::Lost => {
                    tracing::warn!("the output was lost");
                    let was_playing = self.status == Status::Playing;
                    // Fall back to the system default, and do not blast speakers unasked.
                    self.device = None;
                    self.reopen_output(false);
                    if was_playing {
                        self.notice("The audio output was disconnected, so playback is paused.");
                    }
                }
            },
            Command::OutputFault { .. } | Command::Shutdown => {}
        }
    }

    fn queue_changed(&mut self) {
        self.queue_revision += 1;
        self.recheck_prefetch();
    }

    /// The next track may already be in the ring. If the queue no longer agrees, redo it.
    fn recheck_prefetch(&mut self) {
        self.prefetch_tried = false;
        let Some(prefetched) = self.segments.get(1) else {
            return;
        };
        let wanted = self.queue.upcoming().map(|i| self.queue.items()[i].uid);
        if wanted != Some(prefetched.item.uid) {
            // Seeking in place also keeps the play count honest.
            self.seek(self.position_ms());
        }
    }

    fn resume(&mut self) {
        if self.segments.is_empty() {
            if let Some(index) = self.queue.current_index() {
                self.start(index, self.resume_at_ms, true);
            }
        } else {
            self.set_status(Status::Playing);
        }
    }

    fn pause(&mut self) {
        if self.status == Status::Playing {
            self.set_status(Status::Paused);
        }
    }

    fn set_status(&mut self, status: Status) {
        self.status = status;
        let playing = status == Status::Playing;
        if let Some(output) = &self.output {
            output.shared.paused.store(!playing, Relaxed);
            if playing {
                output.stream.set_running(true);
            }
        }
        self.idle_since = (!playing).then(Instant::now);
    }

    /// Forgets loaded audio; whatever the ring still holds becomes stale.
    fn unload(&mut self) {
        self.decoding = None;
        self.carry.clear();
        self.segments.clear();
        self.prefetch_tried = false;
        if let Some(output) = &self.output {
            output.shared.feeding.store(false, Relaxed);
            output.shared.discard_before.store(self.written, Release);
        }
    }

    fn stop(&mut self) {
        self.unload();
        self.resume_at_ms = 0;
        self.set_status(Status::Stopped);
    }

    fn ensure_output(&mut self) -> bool {
        if self.output.is_some() {
            return true;
        }
        self.epoch += 1;
        let (epoch, commands) = (self.epoch, self.commands.clone());
        let on_fault = move |fault| {
            let _ = commands.send(Command::OutputFault { epoch, fault });
        };
        let mut opened = self
            .factory
            .open(self.device.as_deref(), Box::new(on_fault.clone()));
        if opened.is_err() && self.device.take().is_some() {
            self.notice("The chosen audio output is not available, so the default one is used.");
            opened = self.factory.open(None, Box::new(on_fault));
        }
        match opened {
            Ok(output) => {
                tracing::info!(rate = output.rate, "output opened");
                output.shared.paused.store(true, Relaxed);
                self.written = 0;
                self.published.lock().unwrap().shared = Some(output.shared.clone());
                self.output = Some(output);
                self.apply_gain();
                true
            }
            Err(message) => {
                self.notice(&format!("Sound could not be started. {message}"));
                false
            }
        }
    }

    fn reopen_output(&mut self, keep_playing: bool) {
        let position = self.position_ms();
        let loaded = !self.segments.is_empty();
        self.unload();
        self.output = None;
        self.resume_at_ms = position;
        if loaded {
            if keep_playing && let Some(index) = self.queue.current_index() {
                self.start(index, position, true);
            } else {
                self.set_status(Status::Paused);
            }
        }
    }

    fn change_sound(&mut self, sound: Sound) {
        let evened = sound.even_volume != self.sound.even_volume;
        self.sound = sound;
        self.apply_gain();
        if evened && !self.segments.is_empty() {
            // Audio already decoded has the old volume, so load the track again from here.
            self.decoding = None;
            self.seek(self.position_ms());
        }
    }

    fn apply_gain(&self) {
        if let Some(output) = &self.output {
            output.shared.set_sound(&self.sound);
            // Squared, so the slider feels even to the ear.
            output.shared.set_gain(self.volume * self.volume);
        }
    }

    /// Loads the track at `index`, moving past unplayable ones.
    fn start(&mut self, mut index: usize, position_ms: u64, play: bool) {
        self.unload();
        self.resume_at_ms = position_ms;
        if self.queue.go_to(index).is_none() {
            return self.stop();
        }
        if !self.ensure_output() {
            return self.set_status(Status::Paused);
        }
        for attempt in 0..MAX_SKIPS {
            let Some(item) = self.queue.go_to(index) else {
                break;
            };
            let from = if attempt == 0 { position_ms } else { 0 };
            if self.load(item, from) {
                self.resume_at_ms = 0;
                return self.set_status(if play {
                    Status::Playing
                } else {
                    Status::Paused
                });
            }
            match self.queue.following_after(index) {
                // Coming back round means nothing in the queue plays.
                Some(next) if next > index => index = next,
                _ => break,
            }
        }
        self.stop();
    }

    /// Opens a track and queues it after everything already written.
    fn load(&mut self, item: QueueItem, position_ms: u64) -> bool {
        let Some(rate) = self.output.as_ref().map(|o| o.rate) else {
            return false;
        };
        let opened = self.source.locate(item.track_id).and_then(|path| {
            let mut decoder = TrackDecoder::open(&path, rate).map_err(|e| e.explain())?;
            let base_ms = if position_ms == 0 {
                0
            } else {
                match decoder.seek(position_ms) {
                    Ok(ms) => ms,
                    Err(error) => {
                        tracing::warn!(%error, "could not seek, starting from the beginning");
                        decoder = TrackDecoder::open(&path, rate).map_err(|e| e.explain())?;
                        0
                    }
                }
            };
            let loudness = match self.sound.even_volume {
                EvenVolume::Off => Loudness::default(),
                _ => Loudness::read(&path),
            };
            Ok((decoder, base_ms, loudness.factor(self.sound.even_volume)))
        });
        match opened {
            Ok((decoder, base_ms, factor)) => {
                self.factor = factor;
                self.segments.push_back(Segment {
                    item,
                    start: self.written + self.carry.len() as u64 / 2,
                    base_ms,
                    duration_ms: decoder.duration_ms(),
                    heard_from: None,
                    counted: false,
                });
                self.decoding = Some((decoder, item));
                true
            }
            Err(message) => {
                self.report_failure(item.track_id, message);
                false
            }
        }
    }

    fn report_failure(&self, track_id: i64, message: String) {
        tracing::warn!(track_id, %message, "track cannot be played");
        (self.events)(PlayerEvent::TrackFailed { track_id, message });
    }

    fn notice(&self, message: &str) {
        (self.events)(PlayerEvent::Notice {
            message: message.into(),
        });
    }

    fn seek(&mut self, ms: u64) {
        let Some(front) = self.segments.front() else {
            self.resume_at_ms = ms;
            return;
        };
        let (front, duration) = (front.item, front.duration_ms);
        let ms = if duration > 0 { ms.min(duration) } else { ms };
        // Reuse the open decoder unless it has already moved on to the next track.
        let same = self.segments.len() == 1;
        if let (true, Some((mut decoder, item))) = (same, self.decoding.take())
            && let Ok(base_ms) = decoder.seek(ms)
        {
            let old = self.segments.pop_front();
            self.unload();
            self.segments.push_back(Segment {
                item: front,
                start: self.written,
                base_ms,
                duration_ms: duration,
                // Seeking inside a track neither earns nor loses a play.
                heard_from: old.as_ref().and_then(|s| s.heard_from),
                counted: old.is_some_and(|s| s.counted),
            });
            self.decoding = Some((decoder, item));
            return;
        }
        if let Some(index) = self.queue.current_index() {
            let (heard_from, counted) = self
                .segments
                .front()
                .map_or((None, false), |s| (s.heard_from, s.counted));
            self.start(index, ms, self.status == Status::Playing);
            if let Some(segment) = self.segments.front_mut() {
                (segment.heard_from, segment.counted) = (heard_from, counted);
            }
        }
    }

    /// Decodes until the ring is full, in short turns so commands stay responsive.
    fn feed(&mut self) {
        let Some(rate) = self.output.as_ref().map(|o| o.rate) else {
            return;
        };
        let turn_ends = self.written + u64::from(rate) / 5;
        while self.written < turn_ends {
            if !self.carry.is_empty() {
                let output = self.output.as_mut().expect("checked above");
                let fits = (output.producer.slots() & !1).min(self.carry.len());
                if fits == 0 {
                    if !self.clearing_stale() {
                        self.expect_audio();
                    }
                    return;
                }
                let (pushed, _) = output.producer.push_partial_slice(&self.carry[..fits]);
                let pushed = pushed.len();
                self.carry.drain(..pushed);
                self.written += pushed as u64 / 2;
                continue;
            }
            let Some((decoder, item)) = &mut self.decoding else {
                if !self.prefetch() {
                    return;
                }
                continue;
            };
            match decoder.read(&mut self.carry) {
                // The carry was empty, so all of it is this track's.
                Ok(true) if self.factor != 1.0 => {
                    self.carry.iter_mut().for_each(|s| *s *= self.factor);
                }
                Ok(true) => {}
                Ok(false) => self.decoding = None,
                Err(error) => {
                    let id = item.track_id;
                    self.decoding = None;
                    self.report_failure(id, error.explain());
                }
            }
        }
        if !self.clearing_stale() {
            self.expect_audio();
        }
    }

    /// From here on an empty ring counts as a dropout.
    fn expect_audio(&self) {
        if let Some(output) = &self.output {
            output.shared.feeding.store(true, Relaxed);
        }
    }

    /// Opens the next track while the current one is still sounding.
    fn prefetch(&mut self) -> bool {
        if self.segments.len() != 1 || self.prefetch_tried {
            return false;
        }
        self.prefetch_tried = true;
        if let Some(mut index) = self.queue.current_index() {
            for _ in 0..MAX_SKIPS {
                let Some(next) = self.queue.upcoming_after(index) else {
                    break;
                };
                if self.load(self.queue.items()[next], 0) {
                    return true;
                }
                if next <= index {
                    break;
                }
                index = next;
            }
        }
        if let Some(output) = &self.output {
            output.shared.feeding.store(false, Relaxed);
        }
        false
    }

    /// Follows what the callback has played.
    fn observe(&mut self) {
        let Some(output) = &self.output else {
            self.idle_since = None;
            return;
        };
        let taken = output.shared.taken.load(Acquire);
        let heard = output.shared.heard.load(Relaxed);
        let rate = u64::from(output.rate);

        if let Some(since) = self.idle_since
            && since.elapsed() >= STOP_DEVICE_AFTER
        {
            output.stream.set_running(false);
            self.idle_since = None;
        }
        if self.status != Status::Playing {
            return;
        }

        let mut moved = false;
        while self.segments.get(1).is_some_and(|next| taken >= next.start) {
            self.segments.pop_front();
            self.prefetch_tried = false;
            let uid = self.segments[0].item.uid;
            self.queue.go_to_uid(uid);
            moved = true;
        }
        if let Some(segment) = self.segments.front_mut()
            && taken >= segment.start
        {
            let from = *segment.heard_from.get_or_insert(heard);
            let enough = match segment.duration_ms {
                0 => PLAYED_AFTER_MS,
                ms => PLAYED_AFTER_MS.min(ms / 2),
            };
            if !segment.counted && (heard - from) * 1000 / rate >= enough {
                segment.counted = true;
                let track_id = segment.item.track_id;
                (self.events)(PlayerEvent::Played { track_id });
            }
        }

        let drained = self.decoding.is_none() && self.carry.is_empty() && taken >= self.written;
        if drained && self.segments.len() <= 1 && self.prefetch_tried {
            self.stop();
            moved = true;
        }
        if moved {
            self.publish();
        } else if self.last_position.elapsed() >= POSITION_EVERY {
            self.last_position = Instant::now();
            let position_ms = self.position_ms();
            self.published.lock().unwrap().state.position_ms = position_ms;
            (self.events)(PlayerEvent::Position { position_ms });
        }
    }

    fn position_ms(&self) -> u64 {
        let (Some(segment), Some(output)) = (self.segments.front(), &self.output) else {
            return self.resume_at_ms;
        };
        let frames = output
            .shared
            .taken
            .load(Acquire)
            .saturating_sub(segment.start);
        let ms = segment.base_ms + frames * 1000 / u64::from(output.rate);
        if segment.duration_ms > 0 {
            ms.min(segment.duration_ms)
        } else {
            ms
        }
    }

    fn publish(&self) {
        let state = PlayerState {
            status: self.status,
            current: self.queue.current(),
            queue_index: self.queue.current_index(),
            queue_length: self.queue.items().len(),
            queue_revision: self.queue_revision,
            position_ms: self.position_ms(),
            duration_ms: self.segments.front().map_or(0, |s| s.duration_ms),
            volume: self.volume,
            shuffle: self.queue.shuffle(),
            repeat: self.queue.repeat(),
        };
        {
            let mut published = self.published.lock().unwrap();
            if published.state.queue_revision != self.queue_revision {
                published.queue = Arc::new(self.queue.items().to_vec());
            }
            published.state = state.clone();
            published.sound = self.sound;
        }
        (self.events)(PlayerEvent::State { state });
    }
}
