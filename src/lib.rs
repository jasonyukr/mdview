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
