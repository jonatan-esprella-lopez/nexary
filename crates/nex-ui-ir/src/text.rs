#![forbid(unsafe_code)]

//! Unicode international text utilities for NEXARY Canvas (`WCAG 2.2`, `UAX #9 BiDi`, `UAX #29 Graphemes`).
//! Pure safe Rust with zero external dependencies:
//! - UAX #9 base paragraph direction detection (Rules P2/P3: Hebrew, Arabic, Syriac, Thaana, NKo, RLM vs LTR)
//! - UAX #29 extended grapheme cluster segmentation (CRLF, combining marks, variation selectors,
//!   emoji skin-tone modifiers, ZWJ sequences, and regional indicator flag pairs)
//! - Visual display width estimation (CJK / fullwidth / emoji = 2 cols, combining marks = 0 cols)

use crate::TextDirection;

/// Detects base paragraph direction per Unicode UAX #9 Rules P2/P3 by locating the first strong
/// directional character (RTL scripts vs LTR scripts), defaulting to `TextDirection::Ltr`.
pub fn detect_base_direction(text: &str) -> TextDirection {
    for ch in text.chars() {
        if is_strong_rtl(ch) {
            return TextDirection::Rtl;
        }
        if is_strong_ltr(ch) {
            return TextDirection::Ltr;
        }
    }
    TextDirection::Ltr
}

fn is_strong_rtl(ch: char) -> bool {
    let cp = ch as u32;
    matches!(
        cp,
        0x0590..=0x08FF // Hebrew, Arabic, Syriac, Arabic Supplement, Thaana, NKo, Samaritan, Mandaic, Arabic Ext
            | 0x200F // Right-to-Left Mark (RLM)
            | 0xFB1D..=0xFDFF // Hebrew & Arabic Presentation Forms-A
            | 0xFE70..=0xFEFF // Arabic Presentation Forms-B
            | 0x10800..=0x10FFF // Historical RTL scripts
            | 0x1EE00..=0x1EEFF // Arabic Mathematical Alphabetic Symbols
    )
}

fn is_strong_ltr(ch: char) -> bool {
    let cp = ch as u32;
    if cp == 0x200E {
        return true; // Left-to-Right Mark (LRM)
    }
    ch.is_alphabetic() && !is_strong_rtl(ch)
}

fn is_combining_or_extend(ch: char) -> bool {
    let cp = ch as u32;
    matches!(
        cp,
        0x0300..=0x036F // Combining Diacritical Marks
            | 0x0483..=0x0489 // Cyrillic combining marks
            | 0x0591..=0x05BD // Hebrew points
            | 0x0610..=0x061A | 0x064B..=0x065F | 0x0670 // Arabic harakat / combining
            | 0x1AB0..=0x1AFF // Combining Diacritical Marks Extended
            | 0x1DC0..=0x1DFF // Combining Diacritical Marks Supplement
            | 0x20D0..=0x20FF // Combining Diacritical Marks for Symbols
            | 0xFE00..=0xFE0F // Variation Selectors (VS1..VS16)
            | 0xFE20..=0xFE2F // Combining Half Marks
            | 0x1F3FB..=0x1F3FF // Emoji Fitzpatrick skin tone modifiers
            | 0xE0100..=0xE01EF // Variation Selectors Supplement
    )
}

fn is_regional_indicator(ch: char) -> bool {
    matches!(ch as u32, 0x1F1E6..=0x1F1FF)
}

/// Returns byte offsets of extended grapheme cluster starts (plus final `text.len()` if non-empty),
/// following Unicode UAX #29 rules for CRLF, combining marks, variation selectors, ZWJ sequences,
/// emoji modifiers, and regional indicator flag pairs.
pub fn grapheme_boundaries(text: &str) -> Vec<usize> {
    if text.is_empty() {
        return Vec::new();
    }
    let mut bounds = Vec::new();
    let mut prev: Option<char> = None;
    let mut ri_run = 0usize;

    for (idx, ch) in text.char_indices() {
        let should_join = match prev {
            None => false,
            Some(p) => {
                if p == '\r' && ch == '\n' {
                    true
                } else if p == '\u{200D}' {
                    // Joiner binds following emoji/character into the same ZWJ sequence
                    true
                } else if ch == '\u{200D}' || is_combining_or_extend(ch) {
                    true
                } else if is_regional_indicator(p) && is_regional_indicator(ch) && ri_run % 2 == 1 {
                    // Pair regional indicators (e.g. country flags)
                    true
                } else {
                    false
                }
            }
        };

        if !should_join {
            bounds.push(idx);
        }

        if is_regional_indicator(ch) {
            ri_run += 1;
        } else {
            ri_run = 0;
        }
        prev = Some(ch);
    }
    bounds.push(text.len());
    bounds
}

/// Counts user-perceived extended grapheme clusters in `text` (UAX #29).
pub fn grapheme_count(text: &str) -> usize {
    let b = grapheme_boundaries(text);
    b.len().saturating_sub(1)
}

/// Removes the last complete extended grapheme cluster from `text` (safe IME Backspace).
/// Returns `true` if a grapheme was removed.
pub fn pop_last_grapheme(text: &mut String) -> bool {
    let bounds = grapheme_boundaries(text);
    if bounds.len() < 2 {
        return false;
    }
    let cut = bounds[bounds.len() - 2];
    text.truncate(cut);
    true
}

/// Estimates visual monospaced column width (CJK / fullwidth / emoji = 2, combining/ZWJ = 0, ASCII/Latin = 1).
pub fn visual_columns(text: &str) -> usize {
    let bounds = grapheme_boundaries(text);
    if bounds.len() < 2 {
        return 0;
    }
    let mut cols = 0usize;
    for win in bounds.windows(2) {
        let cluster = &text[win[0]..win[1]];
        let Some(first) = cluster.chars().next() else {
            continue;
        };
        let cp = first as u32;
        if cp == 0x200D || is_combining_or_extend(first) {
            continue;
        }
        let is_wide = matches!(
            cp,
            0x1100..=0x115F // Hangul Jamo
                | 0x2E80..=0xA4CF // CJK Radicals, Kana, Bopomofo, Ideographs
                | 0xAC00..=0xD7A3 // Hangul Syllables
                | 0xF900..=0xFAFF // CJK Compatibility Ideographs
                | 0xFE10..=0xFE6F // Vertical / Small Form Variants
                | 0xFF00..=0xFF60 // Fullwidth Forms
                | 0x1F300..=0x1FAFF // Emoji & Pictographs
        );
        cols += if is_wide { 2 } else { 1 };
    }
    cols
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uax9_detects_rtl_and_ltr_base_direction() {
        assert_eq!(detect_base_direction("Hello NEXARY"), TextDirection::Ltr);
        assert_eq!(detect_base_direction("123 !@#"), TextDirection::Ltr);
        assert_eq!(
            detect_base_direction("مرحبا بكم في NEXARY"),
            TextDirection::Rtl
        );
        assert_eq!(detect_base_direction("123 שלום עולם"), TextDirection::Rtl);
        assert_eq!(detect_base_direction("NEXARY مرحبا"), TextDirection::Ltr);
    }

    #[test]
    fn uax29_grapheme_clusters_and_safe_backspace() {
        // Combining accent: `e` + U+0301 = 1 visual grapheme
        let mut s = String::from("Cafe\u{0301}");
        assert_eq!(grapheme_count(&s), 4);
        assert!(pop_last_grapheme(&mut s));
        assert_eq!(s, "Caf");

        // ZWJ emoji sequence: woman technologist = 1 visual grapheme
        let mut zwj = String::from("Hi \u{1F469}\u{200D}\u{1F4BB}");
        assert_eq!(grapheme_count(&zwj), 4);
        assert!(pop_last_grapheme(&mut zwj));
        assert_eq!(zwj, "Hi ");

        // Regional indicator flag pair: 2 code points = 1 visual grapheme
        let mut flag = String::from("PA:\u{1F1F5}\u{1F1E6}");
        assert_eq!(grapheme_count(&flag), 4);
        assert!(pop_last_grapheme(&mut flag));
        assert_eq!(flag, "PA:");

        // CRLF stays 1 grapheme
        assert_eq!(grapheme_count("a\r\nb"), 3);

        // CJK wide column count
        assert_eq!(visual_columns("日本語"), 6);
        assert_eq!(visual_columns("NEX"), 3);
    }
}
