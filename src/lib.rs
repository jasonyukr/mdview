pub mod export;
pub mod render;
pub mod vault;

use unicode_normalization::{IsNormalized, UnicodeNormalization, is_nfc_quick};

/// Lower-cased NFC form. macOS often stores Hangul file names decomposed (NFD)
/// while note text is composed, so every comparison goes through here.
pub fn fold(s: &str) -> String {
    if s.is_ascii() {
        s.to_ascii_lowercase()
    } else if is_nfc_quick(s.chars()) == IsNormalized::Yes {
        s.to_lowercase()
    } else {
        s.nfc().collect::<String>().to_lowercase()
    }
}

pub fn esc(s: &str, out: &mut String) {
    let mut last = 0;
    for (i, b) in s.bytes().enumerate() {
        let r = match b {
            b'&' => "&amp;",
            b'<' => "&lt;",
            b'>' => "&gt;",
            b'"' => "&quot;",
            _ => continue,
        };
        out.push_str(&s[last..i]);
        out.push_str(r);
        last = i + 1;
    }
    out.push_str(&s[last..]);
}

/// Inside of a Lucide icon's `<svg>`, by its Obsidian name (`lucide-flame` or `flame`).
pub fn icon(name: &str) -> Option<&'static str> {
    static ALL: std::sync::LazyLock<std::collections::HashMap<&str, &str>> =
        std::sync::LazyLock::new(|| include_str!("../assets/lucide.txt").lines().filter_map(|l| l.split_once('\t')).collect());
    let body = ALL.get(name.strip_prefix("lucide-").unwrap_or(name))?;
    body.strip_prefix('=').map_or(Some(*body), |alias| ALL.get(alias).copied())
}
