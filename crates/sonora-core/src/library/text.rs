//! Keys for sorting and matching names.

use unicode_normalization::{UnicodeNormalization, char::is_combining_mark};

/// Sorts names with nothing in them after everything else.
const LAST: &str = "\u{ffff}";

/// For telling whether two names are the same: ignores case and spacing, keeps accents.
pub fn match_key(name: &str) -> String {
    let folded: String = name.nfc().collect::<String>().to_lowercase();
    folded.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// For ordering: also ignores accents and a leading article.
pub fn sort_key(name: &str) -> String {
    let plain: String = name
        .nfd()
        .filter(|c| !is_combining_mark(*c))
        .collect::<String>();
    let key = match_key(&plain);
    let key = key.trim_start_matches(|c: char| !c.is_alphanumeric());
    let key = ["the ", "a ", "an "]
        .iter()
        .find_map(|a| key.strip_prefix(a))
        .unwrap_or(key);
    if key.is_empty() {
        let raw = match_key(name);
        return if raw.is_empty() { LAST.into() } else { raw };
    }
    key.into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys() {
        assert_eq!(match_key("  The   BEATLES "), "the beatles");
        assert_ne!(match_key("Bjork"), match_key("Björk"));
        assert_eq!(sort_key("The Beatles"), "beatles");
        assert_eq!(sort_key("Björk"), "bjork");
        assert_eq!(sort_key("\"Heroes\""), "heroes\"");
        assert!(!sort_key("夜に駆ける").is_empty());
        assert_eq!(sort_key("???"), "???");
        assert!(sort_key("") > sort_key("zzz"));
    }
}
