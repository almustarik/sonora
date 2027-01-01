//! Finds the silence AAC encoders add around the music in MP4 files, so it can be left out.
//! Albums that run from one track into the next would otherwise have a gap.

use std::{
    fs::File,
    io::{Read, Seek, SeekFrom},
    path::Path,
};

/// The part of a track that is music, in the audio's own time units.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Music {
    pub skip: u64,
    pub length: u64,
}

/// Larger than any real index; guards against a damaged size field.
const MAX_INDEX: u64 = 64 << 20;

pub(super) fn of_mp4(path: &Path) -> Option<Music> {
    let index = read_index(path)?;
    from_itunes(&index).or_else(|| from_edit_list(&index))
}

/// Reads the `moov` box, which describes the file.
fn read_index(path: &Path) -> Option<Vec<u8>> {
    let mut file = File::open(path).ok()?;
    let end = file.metadata().ok()?.len();
    let mut at = 0;
    while at + 8 <= end {
        file.seek(SeekFrom::Start(at)).ok()?;
        let mut head = [0; 16];
        file.read_exact(&mut head[..8]).ok()?;
        let (size, header) = match be32(&head, 0)? {
            0 => (end - at, 8),
            1 => {
                file.read_exact(&mut head[8..]).ok()?;
                (be64(&head, 8)?, 16)
            }
            size => (size, 8),
        };
        if size < header {
            return None;
        }
        if &head[4..8] == b"moov" {
            let mut body = Vec::new();
            let length = (size - header).min(MAX_INDEX);
            file.take(length).read_to_end(&mut body).ok()?;
            return Some(body);
        }
        at = at.checked_add(size)?;
    }
    None
}

/// The boxes directly inside `data`.
fn boxes(data: &[u8]) -> impl Iterator<Item = (&[u8], &[u8])> {
    let mut rest = data;
    std::iter::from_fn(move || {
        let size = usize::try_from(be32(rest, 0)?).ok()?;
        let (one, after) = rest.split_at_checked(size)?;
        rest = after;
        Some((one.get(4..8)?, one.get(8..)?))
    })
}

fn find<'a>(data: &'a [u8], path: &[&[u8; 4]]) -> Option<&'a [u8]> {
    path.iter().try_fold(data, |inside, name| {
        boxes(inside)
            .find(|(n, _)| n == *name)
            .map(|(_, body)| body)
    })
}

fn from_edit_list(index: &[u8]) -> Option<Music> {
    let sound = boxes(index)
        .filter(|(name, _)| name == b"trak")
        .map(|(_, body)| body)
        .find(|t| {
            find(t, &[b"mdia", b"hdlr"]).is_some_and(|h| h.get(8..12) == Some(b"soun".as_slice()))
        })?;
    let movie_units = timescale(find(index, &[b"mvhd"])?)?;
    let track_units = timescale(find(sound, &[b"mdia", b"mdhd"])?)?;
    let edits = find(sound, &[b"edts", b"elst"])?;
    let wide = *edits.first()? == 1;
    let size = if wide { 20 } else { 12 };
    let mut music = None;
    for edit in edits.get(8..)?.chunks_exact(size) {
        let (length, from) = if wide {
            (be64(edit, 0)?, be64(edit, 8)? as i64)
        } else {
            (be32(edit, 0)?, i64::from(be32(edit, 4)? as i32))
        };
        // A negative start is a pause before the music, which is not part of the audio.
        let Ok(skip) = u64::try_from(from) else {
            continue;
        };
        // Several stretches would be an edited film, not encoder padding.
        if music.is_some() {
            return None;
        }
        // Lengths are in the coarser movie units, so this may keep up to one unit too much.
        let length = u128::from(length) * u128::from(track_units) / u128::from(movie_units);
        music = Some(Music {
            skip,
            length: u64::try_from(length).ok()?,
        });
    }
    music.filter(|m| m.length > 0)
}

/// iTunes notes the exact padding in a comment: ` 00000000 00000840 000001CA 00000000003F31F6 …`.
fn from_itunes(index: &[u8]) -> Option<Music> {
    let list = find(index, &[b"udta", b"meta"])?;
    // `meta` starts with four bytes of version and flags.
    let list = find(list.get(4..)?, &[b"ilst"])?;
    let note = boxes(list)
        .filter(|(name, _)| name == b"----")
        .map(|(_, body)| body)
        .find(|b| find(b, &[b"name"]).is_some_and(|n| n.ends_with(b"iTunSMPB")))?;
    let text = std::str::from_utf8(find(note, &[b"data"])?.get(8..)?).ok()?;
    let mut parts = text
        .split_whitespace()
        .skip(1)
        .map(|part| u64::from_str_radix(part, 16).ok());
    let (skip, _after, length) = (parts.next()??, parts.next()??, parts.next()??);
    (length > 0).then_some(Music { skip, length })
}

/// From an `mvhd` or `mdhd` box. Never zero.
fn timescale(header: &[u8]) -> Option<u64> {
    let at = if *header.first()? == 1 { 20 } else { 12 };
    be32(header, at).filter(|&units| units > 0)
}

fn be32(data: &[u8], at: usize) -> Option<u64> {
    let bytes = data.get(at..)?.first_chunk::<4>()?;
    Some(u64::from(u32::from_be_bytes(*bytes)))
}

fn be64(data: &[u8], at: usize) -> Option<u64> {
    Some(u64::from_be_bytes(*data.get(at..)?.first_chunk::<8>()?))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn boxed(name: &[u8; 4], body: &[u8]) -> Vec<u8> {
        let mut out = (body.len() as u32 + 8).to_be_bytes().to_vec();
        out.extend(name);
        out.extend(body);
        out
    }

    #[test]
    fn reads_the_note_itunes_leaves() {
        let text = b"\0\0\0\x01\0\0\0\0 00000000 00000840 000001CA 00000000003F31F6 00000000";
        let note = [
            boxed(b"mean", b"\0\0\0\0com.apple.iTunes"),
            boxed(b"name", b"\0\0\0\0iTunSMPB"),
            boxed(b"data", text),
        ]
        .concat();
        let meta = [b"\0\0\0\0".to_vec(), boxed(b"ilst", &boxed(b"----", &note))].concat();
        let index = boxed(b"udta", &boxed(b"meta", &meta));
        let music = Music {
            skip: 0x840,
            length: 0x3F_31F6,
        };
        assert_eq!(of_index(&index), Some(music));
        // Cut short anywhere, it is ignored rather than trusted.
        for end in 0..index.len() {
            assert_eq!(of_index(&index[..end]), None);
        }
    }

    fn of_index(index: &[u8]) -> Option<Music> {
        from_itunes(index).or_else(|| from_edit_list(index))
    }
}
