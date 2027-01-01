//! Even volume and the equaliser: what the listener chooses, and the maths behind it.

use std::{
    f64::consts::TAU,
    path::Path,
    sync::atomic::{AtomicU32, Ordering::Relaxed},
};

use lofty::{
    config::ParseOptions, file::TaggedFileExt, ogg::OpusFile, prelude::AudioFile, probe::Probe,
    tag::ItemKey,
};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

pub const BANDS: usize = 10;
/// Centre of each band, in hertz.
pub const CENTRES: [f64; BANDS] = [
    31.0, 62.0, 125.0, 250.0, 500.0, 1_000.0, 2_000.0, 4_000.0, 8_000.0, 16_000.0,
];
const MAX_DB: f32 = 12.0;
/// One octave wide, to match the spacing of the bands.
const Q: f64 = std::f64::consts::SQRT_2;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum EvenVolume {
    #[default]
    Off,
    /// Every track equally loud.
    Track,
    /// Every album equally loud, keeping quiet tracks quiet within it.
    Album,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct Sound {
    pub even_volume: EvenVolume,
    pub equaliser: bool,
    /// Boost or cut for each band, in decibels.
    pub bands: [f32; BANDS],
}

impl Sound {
    /// Settings come from the interface and from disk, so nothing in them is taken on trust.
    pub fn checked(mut self) -> Self {
        for db in &mut self.bands {
            *db = if db.is_finite() {
                db.clamp(-MAX_DB, MAX_DB)
            } else {
                0.0
            };
        }
        self
    }
}

/// Loudness notes left in a file by a ReplayGain scanner.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub(super) struct Loudness {
    track: Option<(f32, f32)>,
    album: Option<(f32, f32)>,
}

impl Loudness {
    /// A file without notes plays as it is.
    pub fn read(path: &Path) -> Self {
        Self::try_read(path).unwrap_or_default()
    }

    fn try_read(path: &Path) -> Option<Self> {
        let mut options = ParseOptions::new();
        options.read_properties(false).read_cover_art(false);
        let file = Probe::open(path)
            .ok()?
            .options(options)
            .guess_file_type()
            .ok()?
            .read()
            .ok()?;
        let text = |key| file.tags().iter().find_map(|tag| tag.get_string(key));
        let pair = |gain, peak| {
            let db = text(gain).and_then(decibels)?;
            let peak = text(peak).and_then(|p| p.trim().parse().ok());
            Some((db, peak.filter(|p| *p > 0.0).unwrap_or(1.0)))
        };
        let mut found = Self {
            track: pair(ItemKey::ReplayGainTrackGain, ItemKey::ReplayGainTrackPeak),
            album: pair(ItemKey::ReplayGainAlbumGain, ItemKey::ReplayGainAlbumPeak),
        };
        if found == Self::default() && file.file_type() == lofty::file::FileType::Opus {
            found = Self::read_opus(path, options)?;
        }
        Some(found)
    }

    /// Opus has its own notes: 1/256 dB steps against a target 5 dB quieter than ReplayGain's.
    fn read_opus(path: &Path, options: ParseOptions) -> Option<Self> {
        let mut file = std::fs::File::open(path).ok()?;
        let opus = OpusFile::read_from(&mut file, options).ok()?;
        let gain = |key| {
            let steps: f32 = opus.vorbis_comments().get(key)?.trim().parse().ok()?;
            Some((steps / 256.0 + 5.0, 1.0))
        };
        Some(Self {
            track: gain("R128_TRACK_GAIN"),
            album: gain("R128_ALBUM_GAIN"),
        })
    }

    /// How much to multiply samples by. Never enough to push the loudest one past full scale.
    pub fn factor(&self, mode: EvenVolume) -> f32 {
        let notes = match mode {
            EvenVolume::Off => None,
            EvenVolume::Track => self.track.or(self.album),
            EvenVolume::Album => self.album.or(self.track),
        };
        notes.map_or(1.0, |(db, peak)| {
            let factor = 10_f32.powf(db / 20.0);
            if factor > 1.0 {
                factor.min((1.0 / peak).max(1.0))
            } else {
                factor
            }
        })
    }
}

/// Reads "-7.35 dB". Values no scanner would write are ignored.
fn decibels(text: &str) -> Option<f32> {
    let number = text.trim().trim_end_matches(['d', 'D', 'b', 'B', ' ']);
    let db: f32 = number.trim_start_matches('+').parse().ok()?;
    (-60.0..=60.0).contains(&db).then_some(db)
}

/// What the callback should be doing, in decibels. Written by the engine.
#[derive(Default)]
pub(super) struct Target {
    bands: [AtomicU32; BANDS],
    /// Lowers everything so that boosted bands do not distort.
    headroom: AtomicU32,
}

impl Target {
    pub fn set(&self, sound: &Sound) {
        let bands = if sound.equaliser {
            sound.bands
        } else {
            [0.0; BANDS]
        };
        for (slot, db) in self.bands.iter().zip(bands) {
            slot.store(db.to_bits(), Relaxed);
        }
        self.headroom.store((-highest(&bands)).to_bits(), Relaxed);
    }
}

/// The tallest point of the combined curve, which neighbouring bands can push past any one of them.
fn highest(bands: &[f32; BANDS]) -> f32 {
    const RATE: f64 = 48_000.0;
    let filters: Vec<Band> = (0..BANDS)
        .map(|n| {
            let mut band = Band::new(CENTRES[n], RATE);
            band.tune(bands[n]);
            band
        })
        .collect();
    (0..=200)
        .map(|n| 20.0 * 1_000_f64.powf(f64::from(n) / 200.0))
        .map(|hz| filters.iter().map(|f| f.response_db(hz, RATE)).sum::<f64>())
        .fold(0.0, f64::max) as f32
}

/// One peaking filter, from the Audio EQ Cookbook.
#[derive(Clone, Copy)]
struct Band {
    db: f32,
    cos: f64,
    alpha: f64,
    b: [f64; 3],
    a: [f64; 2],
    memory: [[f64; 2]; 2],
    usable: bool,
}

impl Band {
    fn new(centre: f64, rate: f64) -> Self {
        let w = TAU * centre / rate;
        Self {
            db: 0.0,
            cos: w.cos(),
            alpha: w.sin() / (2.0 * Q),
            b: [1.0, 0.0, 0.0],
            a: [0.0; 2],
            memory: [[0.0; 2]; 2],
            // A band near or past what the output can carry would misbehave.
            usable: centre < rate * 0.45,
        }
    }

    fn tune(&mut self, db: f32) {
        self.db = db;
        if !self.usable {
            return;
        }
        let amp = 10_f64.powf(f64::from(db) / 40.0);
        let a0 = 1.0 + self.alpha / amp;
        self.b = [
            (1.0 + self.alpha * amp) / a0,
            -2.0 * self.cos / a0,
            (1.0 - self.alpha * amp) / a0,
        ];
        self.a = [-2.0 * self.cos / a0, (1.0 - self.alpha / amp) / a0];
    }

    fn run(&mut self, x: f64, side: usize) -> f64 {
        let m = &mut self.memory[side];
        let y = self.b[0] * x + m[0];
        m[0] = self.b[1] * x - self.a[0] * y + m[1];
        m[1] = self.b[2] * x - self.a[1] * y;
        y
    }

    fn response_db(&self, hz: f64, rate: f64) -> f64 {
        let w = TAU * hz / rate;
        let size = |c: [f64; 3]| {
            let re = c[0] + c[1] * w.cos() + c[2] * (2.0 * w).cos();
            let im = c[1] * w.sin() + c[2] * (2.0 * w).sin();
            re * re + im * im
        };
        10.0 * (size(self.b) / size([1.0, self.a[0], self.a[1]])).log10()
    }
}

/// The equaliser itself. Runs in the audio callback: no locks, no allocation.
pub(super) struct Equaliser {
    bands: [Band; BANDS],
    headroom_db: f32,
    headroom: f64,
    until_step: u32,
    active: bool,
}

impl Equaliser {
    /// Changes glide in small steps, which hides clicks.
    const STEP_FRAMES: u32 = 32;
    const STEP_DB: f32 = 0.5;

    pub fn new(rate: u32) -> Self {
        Self {
            bands: CENTRES.map(|centre| Band::new(centre, f64::from(rate))),
            headroom_db: 0.0,
            headroom: 1.0,
            until_step: 0,
            active: false,
        }
    }

    pub fn run(&mut self, frame: [f32; 2], target: &Target) -> [f32; 2] {
        if self.until_step == 0 {
            self.until_step = Self::STEP_FRAMES;
            self.step(target);
        }
        self.until_step -= 1;
        if !self.active {
            return frame;
        }
        let mut out = frame;
        for (side, sample) in out.iter_mut().enumerate() {
            let mut x = f64::from(*sample) * self.headroom;
            for band in &mut self.bands {
                x = band.run(x, side);
            }
            *sample = x as f32;
        }
        out
    }

    fn step(&mut self, target: &Target) {
        let toward = |now: f32, slot: &AtomicU32| {
            let wanted = f32::from_bits(slot.load(Relaxed));
            now + (wanted - now).clamp(-Self::STEP_DB, Self::STEP_DB)
        };
        let mut flat = true;
        for (band, slot) in self.bands.iter_mut().zip(&target.bands) {
            let db = toward(band.db, slot);
            if db != band.db {
                band.tune(db);
            }
            flat &= db == 0.0;
        }
        let headroom = toward(self.headroom_db, &target.headroom);
        if headroom != self.headroom_db {
            self.headroom_db = headroom;
            self.headroom = 10_f64.powf(f64::from(headroom) / 20.0);
        }
        let active = !flat || headroom != 0.0;
        if self.active && !active {
            for band in &mut self.bands {
                band.memory = Default::default();
            }
        }
        self.active = active;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Level of a tone after the equaliser, in decibels relative to the input.
    fn gain_at(hz: f64, sound: &Sound) -> f64 {
        const RATE: u32 = 48_000;
        let target = Target::default();
        target.set(sound);
        let mut eq = Equaliser::new(RATE);
        let (mut before, mut after) = (0.0, 0.0);
        for n in 0..RATE * 2 {
            let x = (TAU * hz * f64::from(n) / f64::from(RATE)).sin() * 0.25;
            let x = f64::from(x as f32);
            let [l, r] = eq.run([x as f32; 2], &target);
            assert_eq!(l, r);
            if n >= RATE {
                before += x * x;
                after += f64::from(l) * f64::from(l);
            }
        }
        10.0 * (after / before).log10()
    }

    fn eq(bands: [f32; BANDS]) -> Sound {
        Sound {
            equaliser: true,
            bands,
            ..Default::default()
        }
    }

    #[test]
    fn bands_cut_where_they_should() {
        let mut bands = [0.0; BANDS];
        bands[5] = -6.0;
        assert!((gain_at(1_000.0, &eq(bands)) + 6.0).abs() < 0.1);
        assert!(gain_at(60.0, &eq(bands)).abs() < 0.2);
        let off = Sound {
            equaliser: false,
            ..eq(bands)
        };
        assert_eq!(gain_at(1_000.0, &off), 0.0, "off leaves samples untouched");
    }

    #[test]
    fn boosts_never_go_past_full_scale() {
        for bands in [[12.0; BANDS], {
            let mut b = [0.0; BANDS];
            (b[2], b[3]) = (12.0, 9.0);
            b
        }] {
            for hz in [40.0, 125.0, 170.0, 250.0, 1_000.0, 9_000.0] {
                let gain = gain_at(hz, &eq(bands));
                assert!(gain < 0.1, "{hz} Hz: {gain} dB");
            }
        }
    }

    #[test]
    fn loudness_notes_are_understood() {
        assert_eq!(decibels("-7.35 dB"), Some(-7.35));
        assert_eq!(decibels("+2.1dB"), Some(2.1));
        assert_eq!(decibels("3"), Some(3.0));
        assert_eq!(decibels("loud"), None);
        assert_eq!(decibels("NaN dB"), None);
        assert_eq!(decibels("900 dB"), None);

        let notes = Loudness {
            track: Some((-6.0206, 0.9)),
            album: Some((6.0206, 0.8)),
        };
        assert_eq!(notes.factor(EvenVolume::Off), 1.0);
        assert!((notes.factor(EvenVolume::Track) - 0.5).abs() < 1e-4);
        assert_eq!(
            notes.factor(EvenVolume::Album),
            1.25,
            "held back by the peak"
        );
        assert_eq!(Loudness::default().factor(EvenVolume::Album), 1.0);
    }

    #[test]
    fn bad_settings_are_made_safe() {
        let mut bands = [0.0; BANDS];
        (bands[0], bands[1], bands[2]) = (f32::NAN, 99.0, -99.0);
        let bands = eq(bands).checked().bands;
        assert_eq!(bands[..3], [0.0, 12.0, -12.0]);
    }
}
