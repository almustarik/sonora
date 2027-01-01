//! Album art: one small and one large JPEG per distinct picture, named by content hash.

use std::{
    collections::HashMap,
    io::Cursor,
    path::{Path, PathBuf},
    sync::Mutex,
};

use image::{DynamicImage, ImageReader, Limits, codecs::jpeg::JpegEncoder, imageops::FilterType};

pub const SMALL: u32 = 128;
pub const LARGE: u32 = 640;
/// Cover files used when a track has no picture inside.
const COVER_NAMES: [&str; 4] = ["cover", "folder", "front", "album"];
const COVER_TYPES: [&str; 4] = ["jpg", "jpeg", "png", "webp"];
const MAX_COVER_BYTES: u64 = 40 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Artwork {
    pub hash: String,
    pub width: u32,
    pub height: u32,
}

pub struct ArtworkStore {
    dir: PathBuf,
    /// Pictures handled during this scan; `None` marks one that cannot be read.
    seen: Mutex<HashMap<String, Option<Artwork>>>,
    folders: Mutex<HashMap<PathBuf, Option<Artwork>>>,
}

impl ArtworkStore {
    pub fn new(dir: PathBuf) -> Self {
        Self {
            dir,
            seen: Mutex::default(),
            folders: Mutex::default(),
        }
    }

    pub fn file(dir: &Path, hash: &str, large: bool) -> Option<PathBuf> {
        // The hash arrives from the web view, so make sure it can only name a file in here.
        let valid = hash.len() == 32 && hash.bytes().all(|b| b.is_ascii_hexdigit());
        valid.then(|| {
            dir.join(&hash[..2])
                .join(format!("{hash}-{}.jpg", if large { "l" } else { "s" }))
        })
    }

    /// Stores a picture and returns its identity, or `None` if it is not a usable image.
    pub fn store(&self, data: &[u8]) -> Option<Artwork> {
        let hash = blake3::hash(data).to_hex()[..32].to_owned();
        if let Some(known) = self.seen.lock().unwrap().get(&hash) {
            return known.clone();
        }
        let stored = self.write(&hash, data).map_err(|error| {
            tracing::debug!(%error, "picture skipped");
        });
        let stored = stored.ok();
        self.seen.lock().unwrap().insert(hash, stored.clone());
        stored
    }

    fn write(&self, hash: &str, data: &[u8]) -> Result<Artwork, Box<dyn std::error::Error>> {
        let mut reader = ImageReader::new(Cursor::new(data)).with_guessed_format()?;
        let mut limits = Limits::default();
        limits.max_image_width = Some(12_000);
        limits.max_image_height = Some(12_000);
        limits.max_alloc = Some(256 * 1024 * 1024);
        reader.limits(limits);

        let small = Self::file(&self.dir, hash, false).ok_or("bad hash")?;
        let large = Self::file(&self.dir, hash, true).ok_or("bad hash")?;
        if small.exists() && large.exists() {
            let (width, height) = reader.into_dimensions()?;
            return Ok(Artwork {
                hash: hash.into(),
                width,
                height,
            });
        }
        let image = reader.decode()?;
        std::fs::create_dir_all(small.parent().ok_or("no folder")?)?;
        let big = shrink(&image, LARGE);
        save(&big, &large)?;
        save(&shrink(&big, SMALL), &small)?;
        Ok(Artwork {
            hash: hash.into(),
            width: image.width(),
            height: image.height(),
        })
    }

    /// Looks for `cover.jpg` and the like beside the music.
    pub fn beside(&self, music: &Path) -> Option<Artwork> {
        let folder = music.parent()?;
        if let Some(known) = self.folders.lock().unwrap().get(folder) {
            return known.clone();
        }
        let found = COVER_NAMES
            .iter()
            .flat_map(|name| {
                COVER_TYPES
                    .iter()
                    .map(move |ext| folder.join(format!("{name}.{ext}")))
            })
            .find(|path| {
                path.metadata()
                    .is_ok_and(|m| m.is_file() && m.len() < MAX_COVER_BYTES)
            })
            .and_then(|path| std::fs::read(path).ok())
            .and_then(|data| self.store(&data));
        self.folders
            .lock()
            .unwrap()
            .insert(folder.into(), found.clone());
        found
    }
}

fn shrink(image: &DynamicImage, edge: u32) -> DynamicImage {
    if image.width().max(image.height()) <= edge {
        return image.clone();
    }
    image.resize(edge, edge, FilterType::CatmullRom)
}

fn save(image: &DynamicImage, path: &Path) -> Result<(), Box<dyn std::error::Error>> {
    let mut bytes = Vec::new();
    JpegEncoder::new_with_quality(&mut bytes, 86).encode_image(&image.to_rgb8())?;
    // Write then rename, so a crash never leaves half a picture behind.
    let partial = path.with_extension(format!("{:?}.part", std::thread::current().id()));
    std::fs::write(&partial, bytes)?;
    std::fs::rename(&partial, path)?;
    Ok(())
}
