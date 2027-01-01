//! Reads tags and audio properties from one file.

use std::path::Path;

use lofty::{
    config::{ParseOptions, ParsingMode},
    file::{AudioFile, TaggedFile, TaggedFileExt},
    picture::PictureType,
    probe::Probe,
    tag::{Accessor, ItemKey, Tag},
};

/// File types Sonora looks for.
pub const EXTENSIONS: [&str; 10] = [
    "mp3", "flac", "wav", "aac", "m4a", "m4b", "ogg", "opus", "aif", "aiff",
];

pub fn is_music(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| EXTENSIONS.iter().any(|known| e.eq_ignore_ascii_case(known)))
}

#[derive(Debug, Default, Clone)]
pub struct Metadata {
    pub title: String,
    pub artist: String,
    pub album: String,
    pub album_artist: String,
    pub compilation: bool,
    pub genres: Vec<String>,
    pub track_no: Option<u32>,
    pub disc_no: Option<u32>,
    pub year: Option<u32>,
    pub duration_ms: u64,
    pub format: String,
    pub sample_rate: Option<u32>,
    pub bit_depth: Option<u8>,
    pub bitrate_kbps: Option<u32>,
    pub channels: Option<u8>,
    pub picture: Option<Vec<u8>>,
    /// Why tags could not be read, when they could not.
    pub problem: Option<String>,
}

/// Never fails: a file with unreadable tags still appears, named after the file.
pub fn read(path: &Path) -> Metadata {
    let mut meta = match read_tags(path) {
        Ok(meta) => meta,
        Err(problem) => Metadata {
            problem: Some(problem),
            ..Default::default()
        },
    };
    if meta.title.is_empty() {
        meta.title = path
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();
    }
    if meta.format.is_empty() {
        meta.format = path
            .extension()
            .map(|e| e.to_string_lossy().to_uppercase())
            .unwrap_or_default();
    }
    meta
}

fn read_tags(path: &Path) -> Result<Metadata, String> {
    let mut options = ParseOptions::new();
    options.parsing_mode(ParsingMode::Relaxed);
    let file = Probe::open(path)
        .map_err(|e| e.to_string())?
        .options(options)
        .guess_file_type()
        .map_err(|e| e.to_string())?
        .read()
        .map_err(|e| e.to_string())?;

    let properties = file.properties();
    let mut meta = Metadata {
        duration_ms: properties.duration().as_millis() as u64,
        sample_rate: properties.sample_rate(),
        bit_depth: properties.bit_depth(),
        bitrate_kbps: properties.audio_bitrate().or(properties.overall_bitrate()),
        channels: properties.channels(),
        picture: picture(&file),
        ..Default::default()
    };
    // The format's own tag wins; others fill its gaps.
    for tag in file.primary_tag().into_iter().chain(file.tags()) {
        fill(&mut meta, tag);
    }
    Ok(meta)
}

fn fill(meta: &mut Metadata, tag: &Tag) {
    let text = |value: Option<&str>| value.map(clean).unwrap_or_default();
    let set = |slot: &mut String, value: String| {
        if slot.is_empty() {
            *slot = value;
        }
    };
    set(&mut meta.title, text(tag.title().as_deref()));
    let artists: Vec<String> = tag
        .get_strings(ItemKey::TrackArtist)
        .map(clean)
        .filter(|a| !a.is_empty())
        .collect();
    set(&mut meta.artist, artists.join(", "));
    set(&mut meta.album, text(tag.album().as_deref()));
    set(
        &mut meta.album_artist,
        text(tag.get_string(ItemKey::AlbumArtist)),
    );
    meta.compilation |= tag
        .get_string(ItemKey::FlagCompilation)
        .is_some_and(|f| f.trim() == "1");
    if meta.genres.is_empty() {
        meta.genres = tag
            .get_strings(ItemKey::Genre)
            .flat_map(|g| g.split([';', '\0']))
            .map(clean)
            .filter(|g| !g.is_empty())
            .collect();
    }
    meta.track_no = meta.track_no.or(tag.track()).filter(|&n| n > 0);
    meta.disc_no = meta.disc_no.or(tag.disk()).filter(|&n| n > 0);
    meta.year = meta.year.or_else(|| {
        [ItemKey::RecordingDate, ItemKey::Year, ItemKey::ReleaseDate]
            .into_iter()
            .filter_map(|key| tag.get_string(key))
            .find_map(year)
    });
}

fn clean(value: &str) -> String {
    value.replace('\0', " ").trim().to_owned()
}

fn year(date: &str) -> Option<u32> {
    let digits = date.trim().get(..4)?;
    digits.parse().ok().filter(|y| (1000..3000).contains(y))
}

fn picture(file: &TaggedFile) -> Option<Vec<u8>> {
    let all = || file.tags().iter().flat_map(|t| t.pictures());
    all()
        .find(|p| p.pic_type() == PictureType::CoverFront)
        .or_else(|| all().next())
        .map(|p| p.data().to_vec())
}
