mod common;
use common::{fixture, hash};
use sonora_core::audio::decoder::{DecodeError, TrackDecoder};

const FORMATS: [&str; 11] = [
    "tone.mp3",
    "tone.flac",
    "tone24.flac",
    "tone.wav",
    "tone.aiff",
    "tone.aac",
    "tone.m4a",
    "alac.m4a",
    "tone.ogg",
    "tone.opus",
    "夜に駆ける – Björk.flac",
];

fn rest(decoder: &mut TrackDecoder) -> Vec<f32> {
    let mut out = Vec::new();
    while decoder.read(&mut out).unwrap() {}
    out
}

fn check_tone(name: &str, stereo: &[f32], rate: u32) {
    let left: Vec<f32> = stereo.chunks_exact(2).map(|f| f[0]).collect();
    let middle = &left[left.len() / 4..left.len() * 3 / 4];
    let crossings = middle
        .windows(2)
        .filter(|w| w[0] < 0.0 && w[1] >= 0.0)
        .count();
    let pitch = crossings as f32 * rate as f32 / middle.len() as f32;
    let rms = (middle.iter().map(|s| s * s).sum::<f32>() / middle.len() as f32).sqrt();
    assert!((pitch - 440.0).abs() < 3.0, "{name}: pitch {pitch}");
    assert!((rms - 0.3535).abs() < 0.03, "{name}: level {rms}");
}

#[test]
fn every_format_decodes_and_seeks_at_both_common_rates() {
    for name in FORMATS {
        let path = fixture(name);
        let before = hash(&path);
        for rate in [44_100, 48_000] {
            let mut decoder =
                TrackDecoder::open(&path, rate).unwrap_or_else(|e| panic!("{name}: {e}"));
            let all = rest(&mut decoder);
            let seconds = all.len() as f32 / 2.0 / rate as f32;
            assert!(
                (seconds - 4.0).abs() < 0.08,
                "{name} at {rate}: {seconds} s"
            );
            check_tone(name, &all, rate);
            // Backwards from the middle, then again after the end: different paths in the readers.
            let mut middle = TrackDecoder::open(&path, rate).unwrap();
            middle.seek(3_000).unwrap();
            middle.read(&mut Vec::new()).unwrap();
            middle.seek(1_000).unwrap();
            let seconds = rest(&mut middle).len() as f32 / 2.0 / rate as f32;
            assert!(
                (seconds - 3.0).abs() < 0.15,
                "{name} at {rate}: {seconds} s from 1 s"
            );

            let landed = decoder
                .seek(2_500)
                .unwrap_or_else(|e| panic!("{name} seek: {e}"));
            assert!(landed.abs_diff(2_500) < 120, "{name}: landed at {landed}");
            let tail = rest(&mut decoder);
            let seconds = tail.len() as f32 / 2.0 / rate as f32;
            assert!(
                (seconds - 1.5).abs() < 0.15,
                "{name} at {rate}: {seconds} s after seeking"
            );
            check_tone(name, &tail, rate);
        }
        assert_eq!(before, hash(&path), "{name} was modified");
    }
}

#[test]
fn durations_are_known() {
    for name in FORMATS {
        let ms = TrackDecoder::open(&fixture(name), 48_000)
            .unwrap()
            .duration_ms();
        // Raw ADTS has no length field, so an estimate or zero is acceptable there.
        assert!(
            ms.abs_diff(4_000) < 120 || name == "tone.aac",
            "{name}: {ms} ms"
        );
    }
}

#[test]
fn bad_files_are_reported_not_fatal() {
    match TrackDecoder::open(&fixture("corrupt.mp3"), 48_000) {
        Err(DecodeError::Damaged(_) | DecodeError::Unsupported(_)) => {}
        Err(other) => panic!("{other}"),
        Ok(mut decoder) => {
            let mut out = Vec::new();
            while let Ok(true) = decoder.read(&mut out) {}
        }
    }
    let mut out = Vec::new();
    let mut decoder = TrackDecoder::open(&fixture("truncated.flac"), 48_000).unwrap();
    while let Ok(true) = decoder.read(&mut out) {}
    assert!(!out.is_empty(), "the readable part should still play");
    assert!(matches!(
        TrackDecoder::open(std::path::Path::new("nope.mp3"), 48_000),
        Err(DecodeError::Open(_))
    ));
}

/// Anything left over would be heard as a gap between tracks that run together.
#[test]
fn padding_added_by_encoders_is_not_played() {
    for name in FORMATS {
        let mut decoder = TrackDecoder::open(&fixture(name), 44_100).unwrap();
        let extra = rest(&mut decoder).len() as i64 / 2 - 4 * 44_100;
        match name {
            // Raw AAC has nowhere to say how much there is.
            "tone.aac" => assert!((0..3_000).contains(&extra), "{name}: {extra}"),
            _ => assert_eq!(extra, 0, "{name}"),
        }
    }
}
