//! Turns a music file into stereo `f32` frames at the output's sample rate.
//! Files are only ever opened for reading.

use std::{
    fs::File,
    path::{Path, PathBuf},
    sync::LazyLock,
};

use rubato::{Fft, FixedSync, Indexing, Resampler, audioadapter_buffers::direct::InterleavedSlice};
use symphonia::core::{
    codecs::{
        audio::{AudioDecoder, AudioDecoderOptions},
        registry::CodecRegistry,
    },
    errors::Error as SymphoniaError,
    formats::{FormatOptions, FormatReader, SeekMode, SeekTo, TrackType, probe::Hint},
    io::MediaSourceStream,
    meta::MetadataOptions,
    units::{Duration, Time, TimeBase, Timestamp},
};

use super::padding::{self, Music};

static CODECS: LazyLock<CodecRegistry> = LazyLock::new(|| {
    let mut registry = CodecRegistry::new();
    symphonia::default::register_enabled_codecs(&mut registry);
    registry.register_audio_decoder::<symphonia_adapter_libopus::OpusDecoder>();
    registry
});

/// A file with this many bad packets in a row is treated as broken.
const MAX_BAD_PACKETS: u32 = 64;

#[derive(Debug, thiserror::Error)]
pub enum DecodeError {
    #[error("The file could not be opened: {0}")]
    Open(#[from] std::io::Error),
    #[error("This audio format is not supported ({0})")]
    Unsupported(String),
    #[error("The file is damaged or is not audio ({0})")]
    Damaged(String),
}

impl DecodeError {
    /// What to tell the listener. The technical detail goes to the log.
    pub fn explain(&self) -> String {
        tracing::warn!(detail = %self, "could not decode");
        match self {
            Self::Open(e) if e.kind() == std::io::ErrorKind::NotFound => {
                "The file is no longer there."
            }
            Self::Open(_) => "Windows could not open the file.",
            Self::Unsupported(_) => {
                "The file is damaged, or is a kind of audio Sonora doesn't support."
            }
            Self::Damaged(_) => "The file is damaged.",
        }
        .into()
    }
}

impl From<SymphoniaError> for DecodeError {
    fn from(error: SymphoniaError) -> Self {
        match error {
            SymphoniaError::Unsupported(what) => Self::Unsupported(what.into()),
            other => Self::Damaged(other.to_string()),
        }
    }
}

pub struct TrackDecoder {
    path: PathBuf,
    format: Box<dyn FormatReader>,
    decoder: Box<dyn AudioDecoder>,
    track_id: u32,
    time_base: TimeBase,
    start_ts: Timestamp,
    /// Where the music ends, if the file says it ends before the audio does.
    end_ts: Option<Timestamp>,
    duration_ms: u64,
    out_rate: u32,
    resampler: Option<Resample>,
    interleaved: Vec<f32>,
    stereo: Vec<f32>,
    /// After a seek, drop everything before this timestamp.
    skip_to: Option<Timestamp>,
    bad_packets: u32,
    produced: bool,
    finished: bool,
}

impl TrackDecoder {
    pub fn open(path: &Path, out_rate: u32) -> Result<Self, DecodeError> {
        let stream = MediaSourceStream::new(Box::new(File::open(path)?), Default::default());
        let mut hint = Hint::new();
        if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
            hint.with_extension(ext);
        }
        let format = symphonia::default::get_probe().probe(
            &hint,
            stream,
            FormatOptions::default(),
            MetadataOptions::default(),
        )?;
        let track = format
            .default_track(TrackType::Audio)
            .ok_or_else(|| DecodeError::Damaged("no audio inside".into()))?;
        let params = track
            .codec_params
            .as_ref()
            .and_then(|p| p.audio())
            .ok_or_else(|| DecodeError::Unsupported("unknown codec".into()))?;
        let decoder = CODECS.make_audio_decoder(params, &AudioDecoderOptions::default())?;
        let time_base = track
            .time_base
            .or_else(|| params.sample_rate.and_then(TimeBase::try_from_recip))
            .ok_or_else(|| DecodeError::Damaged("no timing information".into()))?;
        let music = is_mp4(path).then(|| padding::of_mp4(path)).flatten();
        let (start_ts, end_ts) = match music {
            Some(Music { skip, length }) => {
                let start = track.start_ts.get().saturating_add_unsigned(skip);
                let end = start.saturating_add_unsigned(length);
                (Timestamp::new(start), Some(Timestamp::new(end)))
            }
            None => (track.start_ts, None),
        };
        let padded = start_ts > track.start_ts;
        let length = music.map(|m| Duration::from(m.length));
        let duration_ms = length
            .or(track.duration)
            .and_then(|d| time_base.calc_duration(d))
            .map_or(0, |t| t.as_millis().max(0) as u64);
        Ok(Self {
            path: path.to_owned(),
            track_id: track.id,
            start_ts,
            end_ts,
            time_base,
            duration_ms,
            decoder,
            format,
            out_rate,
            resampler: None,
            interleaved: Vec::new(),
            stereo: Vec::new(),
            skip_to: padded.then_some(start_ts),
            bad_packets: 0,
            produced: false,
            finished: false,
        })
    }

    /// Zero when the file does not say.
    pub fn duration_ms(&self) -> u64 {
        self.duration_ms
    }

    /// Moves to `ms` and returns the position decoding will really resume from.
    pub fn seek(&mut self, ms: u64) -> Result<u64, DecodeError> {
        if self.finished {
            // Symphonia's MP4 reader yields nothing after a seek once it has hit the end.
            *self = Self::open(&self.path, self.out_rate)?;
        }
        let target = match self.duration_ms {
            0 => ms,
            len => ms.min(len.saturating_sub(50)),
        };
        // Files with padding count from before the music starts.
        let lead = match self.end_ts {
            Some(_) => self
                .time_base
                .calc_time(self.start_ts)
                .map_or(0.0, |t| t.as_secs_f64()),
            None => 0.0,
        };
        let time = Time::try_from_secs_f64(lead + target as f64 / 1000.0)
            .ok_or_else(|| DecodeError::Damaged("position out of range".into()))?;
        let to = SeekTo::Time {
            time,
            track_id: Some(self.track_id),
        };
        let seeked = self.format.seek(SeekMode::Accurate, to)?;
        self.decoder.reset();
        if let Some(r) = &mut self.resampler {
            r.reset();
        }
        self.finished = false;
        self.bad_packets = 0;
        // Report where we land, not where we asked to go: some containers can only overshoot.
        let landing = seeked.required_ts.max(seeked.actual_ts);
        self.skip_to = (seeked.actual_ts < seeked.required_ts).then_some(seeked.required_ts);
        let from_start = Timestamp::new(landing.get().saturating_sub(self.start_ts.get()).max(0));
        Ok(self
            .time_base
            .calc_time(from_start)
            .map_or(target, |t| t.as_millis().max(0) as u64))
    }

    /// Appends the next stretch of stereo frames to `out`. Returns `false` at the end.
    pub fn read(&mut self, out: &mut Vec<f32>) -> Result<bool, DecodeError> {
        while !self.finished {
            let packet = match self.format.next_packet() {
                Ok(Some(packet)) if packet.track_id == self.track_id => packet,
                Ok(Some(_)) => continue,
                // A chained stream or a truncated file ends here; play what there was.
                Ok(None) | Err(SymphoniaError::ResetRequired) => return self.finish(out),
                Err(SymphoniaError::IoError(e))
                    if e.kind() == std::io::ErrorKind::UnexpectedEof =>
                {
                    return self.finish(out);
                }
                Err(SymphoniaError::DecodeError(what)) => {
                    self.note_bad_packet(what)?;
                    continue;
                }
                Err(e) => return Err(e.into()),
            };
            let (rate, channels) = match self.decoder.decode(&packet) {
                Ok(buffer) => {
                    buffer.copy_to_vec_interleaved(&mut self.interleaved);
                    (buffer.spec().rate(), buffer.spec().channels().count())
                }
                Err(SymphoniaError::DecodeError(what)) => {
                    self.note_bad_packet(what)?;
                    continue;
                }
                Err(e) => return Err(e.into()),
            };
            self.bad_packets = 0;
            if channels == 0 || self.interleaved.is_empty() {
                continue;
            }
            self.stereo.clear();
            to_stereo(&self.interleaved, channels, &mut self.stereo);
            if !self.drop_after_end(packet.pts, rate) {
                return self.finish(out);
            }
            self.drop_before_seek_target(packet.pts, rate);
            if self.stereo.is_empty() {
                continue;
            }
            self.produced = true;
            self.emit(rate, out)?;
            return Ok(true);
        }
        Ok(false)
    }

    fn note_bad_packet(&mut self, what: &str) -> Result<(), DecodeError> {
        self.bad_packets += 1;
        if self.bad_packets > MAX_BAD_PACKETS {
            return Err(DecodeError::Damaged(what.into()));
        }
        Ok(())
    }

    /// Cuts padding after the music. Returns `false` once the music is over.
    fn drop_after_end(&mut self, pts: Timestamp, rate: u32) -> bool {
        let Some(end) = self.end_ts else { return true };
        if pts >= end {
            return false;
        }
        let left = Timestamp::new(end.get() - pts.get());
        if let Some(time) = self.time_base.calc_time(left) {
            let frames = (time.as_secs_f64() * f64::from(rate)).round() as usize;
            self.stereo.truncate(frames * 2);
        }
        true
    }

    fn drop_before_seek_target(&mut self, pts: Timestamp, rate: u32) {
        let Some(target) = self.skip_to else { return };
        let behind = Timestamp::new((target.get() - pts.get()).max(0));
        let frames = self
            .time_base
            .calc_time(behind)
            .map_or(0, |t| (t.as_secs_f64() * f64::from(rate)).round() as usize);
        if frames * 2 >= self.stereo.len() && frames > 0 {
            self.stereo.clear();
        } else {
            self.stereo.drain(..frames * 2);
            self.skip_to = None;
        }
    }

    fn emit(&mut self, rate: u32, out: &mut Vec<f32>) -> Result<(), DecodeError> {
        if rate == self.out_rate {
            out.extend_from_slice(&self.stereo);
            return Ok(());
        }
        if self.resampler.as_ref().is_none_or(|r| r.in_rate != rate) {
            self.resampler = Some(Resample::new(rate, self.out_rate)?);
        }
        let resampler = self.resampler.as_mut().expect("just set");
        resampler.push(&self.stereo, out)
    }

    fn finish(&mut self, out: &mut Vec<f32>) -> Result<bool, DecodeError> {
        self.finished = true;
        if !self.produced {
            return Err(DecodeError::Damaged("no playable audio".into()));
        }
        let before = out.len();
        if let Some(r) = &mut self.resampler {
            r.finish(out)?;
        }
        Ok(out.len() > before)
    }
}

fn is_mp4(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("m4a") || e.eq_ignore_ascii_case("m4b"))
}

/// Folds any channel layout to stereo. Assumes the usual order: L R C LFE, then surrounds.
fn to_stereo(input: &[f32], channels: usize, out: &mut Vec<f32>) {
    const SIDE: f32 = std::f32::consts::FRAC_1_SQRT_2;
    match channels {
        1 => out.extend(input.iter().flat_map(|&s| [s, s])),
        2 => out.extend_from_slice(input),
        _ => {
            let surrounds = if channels >= 6 { 4 } else { 3 };
            let extra = (channels - surrounds.min(channels)).div_ceil(2);
            let scale = 1.0 / (1.0 + SIDE * (1 + extra) as f32);
            for frame in input.chunks_exact(channels) {
                let centre = frame[2] * SIDE;
                let (mut l, mut r) = (frame[0] + centre, frame[1] + centre);
                for pair in frame[surrounds.min(channels)..].chunks(2) {
                    l += pair[0] * SIDE;
                    r += pair[pair.len() - 1] * SIDE;
                }
                out.extend([l * scale, r * scale]);
            }
        }
    }
}

struct Resample {
    inner: Fft<f32>,
    in_rate: u32,
    ratio: f64,
    pending: Vec<f32>,
    scratch: Vec<f32>,
    /// Start-up delay still to be cut, in output frames.
    delay: usize,
    frames_in: u64,
    frames_out: u64,
}

impl Resample {
    fn new(in_rate: u32, out_rate: u32) -> Result<Self, DecodeError> {
        let inner = Fft::new(
            in_rate as usize,
            out_rate as usize,
            1024,
            2,
            FixedSync::Input,
        )
        .map_err(|e| DecodeError::Unsupported(format!("{in_rate} Hz: {e}")))?;
        Ok(Self {
            in_rate,
            ratio: f64::from(out_rate) / f64::from(in_rate),
            pending: Vec::new(),
            scratch: vec![0.0; inner.output_frames_max() * 2],
            delay: inner.output_delay(),
            inner,
            frames_in: 0,
            frames_out: 0,
        })
    }

    fn reset(&mut self) {
        self.inner.reset();
        self.pending.clear();
        self.delay = self.inner.output_delay();
        self.frames_in = 0;
        self.frames_out = 0;
    }

    fn push(&mut self, stereo: &[f32], out: &mut Vec<f32>) -> Result<(), DecodeError> {
        self.frames_in += stereo.len() as u64 / 2;
        self.pending.extend_from_slice(stereo);
        let mut used = 0;
        loop {
            let need = self.inner.input_frames_next() * 2;
            if self.pending.len() - used < need {
                break;
            }
            self.run(used, None, out)?;
            used += need;
        }
        self.pending.drain(..used);
        Ok(())
    }

    fn run(
        &mut self,
        from: usize,
        partial: Option<usize>,
        out: &mut Vec<f32>,
    ) -> Result<(), DecodeError> {
        let fail = |e: &dyn std::fmt::Display| DecodeError::Damaged(format!("resampling: {e}"));
        let chunk = &self.pending[from..];
        let frames = self.scratch.len() / 2;
        let input = InterleavedSlice::new(chunk, 2, chunk.len() / 2).map_err(|e| fail(&e))?;
        let mut output =
            InterleavedSlice::new_mut(&mut self.scratch, 2, frames).map_err(|e| fail(&e))?;
        let indexing = partial.map(|n| Indexing {
            input_offset: 0,
            output_offset: 0,
            partial_len: Some(n),
            active_channels_mask: None,
        });
        let (_, made) = self
            .inner
            .process_into_buffer(&input, &mut output, indexing.as_ref())
            .map_err(|e| fail(&e))?;
        let cut = self.delay.min(made);
        self.delay -= cut;
        out.extend_from_slice(&self.scratch[cut * 2..made * 2]);
        self.frames_out += (made - cut) as u64;
        Ok(())
    }

    /// Flushes the tail so the output has exactly the length the input implies.
    fn finish(&mut self, out: &mut Vec<f32>) -> Result<(), DecodeError> {
        let target = (self.frames_in as f64 * self.ratio).round() as u64;
        let mut left = self.pending.len() / 2;
        while self.frames_out < target {
            self.run(0, Some(left), out)?;
            self.pending.clear();
            left = 0;
        }
        let extra = (self.frames_out - target) as usize * 2;
        out.truncate(out.len().saturating_sub(extra));
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stereo_folding_never_clips_and_keeps_sides_apart() {
        let mut out = Vec::new();
        to_stereo(&[1.0; 6], 6, &mut out);
        assert!(out.iter().all(|s| (0.99..=1.0).contains(s)), "{out:?}");
        out.clear();
        to_stereo(&[1.0, 0.0, 0.0, 0.0, 1.0, 0.0], 6, &mut out);
        assert!(out[0] > 0.0 && out[1] == 0.0);
        out.clear();
        to_stereo(&[0.5, -0.5], 1, &mut out);
        assert_eq!(out, [0.5, 0.5, -0.5, -0.5]);
    }

    #[test]
    fn resampling_keeps_length_and_level() {
        for (from, to) in [(44_100, 48_000), (96_000, 44_100), (22_050, 48_000)] {
            let frames = from as usize;
            let tone: Vec<f32> = (0..frames)
                .flat_map(|n| {
                    let s = (n as f32 * 440.0 * std::f32::consts::TAU / from as f32).sin() * 0.5;
                    [s, s]
                })
                .collect();
            let mut r = Resample::new(from, to).unwrap();
            let mut out = Vec::new();
            for part in tone.chunks(1152 * 2) {
                r.push(part, &mut out).unwrap();
            }
            r.finish(&mut out).unwrap();
            assert_eq!(out.len() / 2, to as usize);
            let middle = &out[out.len() / 4..out.len() / 2];
            let rms = (middle.iter().map(|s| s * s).sum::<f32>() / middle.len() as f32).sqrt();
            assert!((rms - 0.3535).abs() < 0.005, "{from}->{to}: {rms}");
        }
    }
}
