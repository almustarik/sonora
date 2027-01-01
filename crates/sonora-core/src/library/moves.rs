//! Recognises music files that were moved or renamed, so they keep their place in the library.
//!
//! Moving a file leaves its size and modified time alone, so those two identify it. A match that
//! could be one of several files is refused: a wrong guess would attach a song's history to another.

use std::collections::HashMap;

/// Some drives, such as exFAT and FAT ones, store times less precisely than others.
const TIME_SLACK_MS: i64 = 2_000;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct FileMark {
    /// Full path in lower case.
    pub key: String,
    pub size: i64,
    pub modified: i64,
}

impl FileMark {
    fn name(&self) -> &str {
        self.key.rsplit(['\\', '/']).next().unwrap_or(&self.key)
    }

    fn extension(&self) -> Option<&str> {
        self.name().rsplit_once('.').map(|(_, ext)| ext)
    }

    fn near(&self, other: &Self) -> bool {
        self.size == other.size && (self.modified - other.modified).abs() <= TIME_SLACK_MS
    }
}

/// For each newly seen file, the index of the vanished one it used to be.
pub(super) fn pair(found: &[FileMark], gone: &[FileMark]) -> Vec<Option<usize>> {
    let mut matches = vec![None; found.len()];
    if gone.is_empty() {
        return matches;
    }
    let mut by_size: HashMap<i64, Vec<usize>> = HashMap::new();
    for (i, mark) in gone.iter().enumerate() {
        by_size.entry(mark.size).or_default().push(i);
    }
    let mut rivals: HashMap<(i64, i64), usize> = HashMap::new();
    let mut taken = vec![false; gone.len()];

    // First, files that kept their name.
    for (n, file) in found.iter().enumerate() {
        let options = by_size.get(&file.size).into_iter().flatten().copied();
        let named = |exact: bool| {
            let mut fits = options.clone().filter(|&g| {
                !taken[g]
                    && gone[g].name() == file.name()
                    && if exact {
                        gone[g].modified == file.modified
                    } else {
                        gone[g].near(file)
                    }
            });
            let first = fits.next();
            first.filter(|_| fits.next().is_none())
        };
        if let Some(g) = named(true).or_else(|| named(false)) {
            taken[g] = true;
            matches[n] = Some(g);
        } else {
            *rivals.entry((file.size, file.modified)).or_default() += 1;
        }
    }
    // Then renamed ones, when only one file can be meant on either side.
    for (n, file) in found.iter().enumerate() {
        if matches[n].is_some() || rivals.get(&(file.size, file.modified)) != Some(&1) {
            continue;
        }
        let mut fits = by_size
            .get(&file.size)
            .into_iter()
            .flatten()
            .copied()
            .filter(|&g| {
                !taken[g]
                    && gone[g].modified == file.modified
                    && gone[g].extension() == file.extension()
            });
        if let (Some(g), None) = (fits.next(), fits.next()) {
            taken[g] = true;
            matches[n] = Some(g);
        }
    }
    matches
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mark(key: &str, size: i64, modified: i64) -> FileMark {
        FileMark {
            key: key.into(),
            size,
            modified,
        }
    }

    #[test]
    fn follows_moves_and_renames() {
        let gone = [mark("c:\\m\\a.mp3", 10, 500), mark("c:\\m\\b.mp3", 20, 900)];
        let found = [
            mark("c:\\m\\new\\b.mp3", 20, 900),
            mark("c:\\m\\01 a.mp3", 10, 500),
            mark("c:\\m\\c.mp3", 30, 900),
        ];
        assert_eq!(pair(&found, &gone), [Some(1), Some(0), None]);
    }

    #[test]
    fn coarse_times_count_only_with_the_same_name() {
        let gone = [mark("c:\\a.mp3", 10, 1_999)];
        assert_eq!(pair(&[mark("e:\\a.mp3", 10, 0)], &gone), [Some(0)]);
        assert_eq!(pair(&[mark("e:\\z.mp3", 10, 0)], &gone), [None]);
        assert_eq!(pair(&[mark("e:\\a.mp3", 10, 9_000)], &gone), [None]);
    }

    #[test]
    fn refuses_to_guess() {
        let twins = [mark("c:\\a.mp3", 10, 5), mark("c:\\b.mp3", 10, 5)];
        assert_eq!(pair(&[mark("c:\\x.mp3", 10, 5)], &twins), [None]);
        let copies = [mark("c:\\x.mp3", 10, 5), mark("c:\\y.mp3", 10, 5)];
        assert_eq!(pair(&copies, &twins[..1]), [None, None]);
        assert_eq!(pair(&[mark("c:\\x.flac", 10, 5)], &twins[..1]), [None]);
        // Names settle it.
        let swapped = [mark("d:\\b.mp3", 10, 5), mark("d:\\a.mp3", 10, 5)];
        assert_eq!(pair(&swapped, &twins), [Some(1), Some(0)]);
    }
}
