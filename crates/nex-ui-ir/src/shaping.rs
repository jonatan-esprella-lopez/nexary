//! International text shaping, Arabic contextual joining + Lam-Alef ligatures,
//! UAX #9 BiDi run segmentation & visual reordering, Devanagari combining/virama handling,
//! and UAX #14 grapheme-safe line breaking for NEXARY Canvas.
//!
//! Pure safe Rust with zero external dependencies beyond `serde`.

use crate::text::{detect_base_direction, grapheme_boundaries};
use crate::TextDirection;
use serde::{Deserialize, Serialize};

/// Unicode script classification used for shaping and glyph advance calculation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ScriptTag {
    Latin,
    Arabic,
    Hebrew,
    Devanagari,
    Cjk,
    Cyrillic,
    Emoji,
    Common,
}

/// Classifies a Unicode scalar value into its primary [`ScriptTag`].
pub fn detect_script(ch: char) -> ScriptTag {
    let cp = ch as u32;
    if matches!(
        cp,
        0x0600..=0x06FF // Arabic (incl. harakat)
            | 0x0750..=0x077F // Arabic Supplement
            | 0x08A0..=0x08FF // Arabic Extended-A
            | 0xFB50..=0xFDFF // Arabic Presentation Forms-A
            | 0xFE70..=0xFEFC // Arabic Presentation Forms-B
    ) {
        return ScriptTag::Arabic;
    }
    if matches!(
        cp,
        0x0590..=0x05FF // Hebrew (incl. niqqud points)
            | 0xFB1D..=0xFB4F // Hebrew Presentation Forms
    ) {
        return ScriptTag::Hebrew;
    }
    if matches!(
        cp,
        0x0900..=0x097F // Devanagari (incl. marks & virama)
            | 0xA8E0..=0xA8FF // Devanagari Extended
    ) {
        return ScriptTag::Devanagari;
    }
    if matches!(
        cp,
        0x0400..=0x04FF // Cyrillic
            | 0x0500..=0x052F // Cyrillic Supplement
            | 0x2DE0..=0x2DFF // Cyrillic Extended-A
            | 0xA640..=0xA69F // Cyrillic Extended-B
    ) {
        return ScriptTag::Cyrillic;
    }
    if matches!(
        cp,
        0x1100..=0x11FF // Hangul Jamo
            | 0x2E80..=0x2FDF // CJK Radicals & Kangxi
            | 0x3000..=0x303F // CJK Symbols & Punctuation
            | 0x3040..=0x30FF // Hiragana & Katakana
            | 0x3100..=0x318F // Bopomofo & Hangul Compat Jamo
            | 0x31C0..=0x33FF // CJK Strokes, Enclosed, Compat
            | 0x3400..=0x4DBF // CJK Unified Ideographs Extension A
            | 0x4E00..=0x9FFF // CJK Unified Ideographs
            | 0xA000..=0xA4CF // Yi Syllables & Radicals
            | 0xAC00..=0xD7AF // Hangul Syllables
            | 0xF900..=0xFAFF // CJK Compatibility Ideographs
            | 0xFF01..=0xFF60 // Fullwidth Forms
            | 0xFFE0..=0xFFE6 // Fullwidth Symbol Variants
            | 0x20000..=0x2EBEF // CJK Unified Ideographs Extensions B-F
            | 0x30000..=0x3134F // CJK Unified Ideographs Extension G
    ) {
        return ScriptTag::Cjk;
    }
    if matches!(
        cp,
        0x231A..=0x231B
            | 0x23E9..=0x23F3
            | 0x23F8..=0x23FA
            | 0x2600..=0x27BF // Misc Symbols & Dingbats
            | 0x2B1B..=0x2B1C
            | 0x2B50
            | 0x2B55
            | 0x1F000..=0x1FAFF // Emoji, Pictographs, Regional Indicators, Skin Tones
    ) {
        return ScriptTag::Emoji;
    }
    if matches!(
        cp,
        0x0041..=0x005A // ASCII uppercase
            | 0x0061..=0x007A // ASCII lowercase
            | 0x00C0..=0x00D6 // Latin-1 Supplement letters
            | 0x00D8..=0x00F6
            | 0x00F8..=0x024F // Latin Extended-A/B
            | 0x1E00..=0x1EFF // Latin Extended Additional
            | 0x2C60..=0x2C7F // Latin Extended-C
            | 0xA720..=0xA7FF // Latin Extended-D
            | 0xAB30..=0xAB6F // Latin Extended-E
            | 0xFB00..=0xFB06 // Latin ligatures
    ) {
        return ScriptTag::Latin;
    }
    ScriptTag::Common
}

/// A single shaped glyph in visual order within a [`ShapedRun`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ShapedGlyph {
    pub ch: char,
    pub cluster_byte_idx: usize,
    pub advance_px: f32,
    pub is_mark: bool,
}

/// A contiguous directional and script-tagged run of shaped glyphs.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ShapedRun {
    pub script: ScriptTag,
    pub direction: TextDirection,
    pub glyphs: Vec<ShapedGlyph>,
    pub width_px: f32,
}

/// A single visually ordered line produced by BiDi reordering.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ShapedLine {
    pub runs: Vec<ShapedRun>,
    pub width_px: f32,
    pub base_direction: TextDirection,
}

/// A paragraph wrapped into grapheme-safe shaped lines.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ShapedParagraph {
    pub base_direction: TextDirection,
    pub lines: Vec<ShapedLine>,
    pub max_line_width_px: f32,
}

#[derive(Debug, Clone, Copy)]
enum ArabicJoining {
    /// Non-joining letter (e.g. `U+0621` hamza).
    NonJoining(char),
    /// Right-joining only (isolated, final).
    Right { isolated: char, final_form: char },
    /// Dual-joining (isolated, final, initial, medial).
    Dual {
        isolated: char,
        final_form: char,
        initial: char,
        medial: char,
    },
}

impl ArabicJoining {
    fn joins_right(self) -> bool {
        matches!(self, Self::Right { .. } | Self::Dual { .. })
    }

    fn joins_left(self) -> bool {
        matches!(self, Self::Dual { .. })
    }

    fn select(self, connect_prev: bool, connect_next: bool) -> char {
        match self {
            Self::NonJoining(iso) => iso,
            Self::Right {
                isolated,
                final_form,
            } => {
                if connect_prev {
                    final_form
                } else {
                    isolated
                }
            }
            Self::Dual {
                isolated,
                final_form,
                initial,
                medial,
            } => match (connect_prev, connect_next) {
                (true, true) => medial,
                (true, false) => final_form,
                (false, true) => initial,
                (false, false) => isolated,
            },
        }
    }
}

/// Arabic Presentation Forms-B table for base letters `U+0621..=U+064A` (plus tatweel `U+0640`).
fn arabic_joining_entry(ch: char) -> Option<ArabicJoining> {
    let entry = match ch {
        '\u{0621}' => ArabicJoining::NonJoining('\u{FE80}'), // Hamza
        '\u{0622}' => ArabicJoining::Right {
            isolated: '\u{FE81}',
            final_form: '\u{FE82}',
        }, // Alef with madda above
        '\u{0623}' => ArabicJoining::Right {
            isolated: '\u{FE83}',
            final_form: '\u{FE84}',
        }, // Alef with hamza above
        '\u{0624}' => ArabicJoining::Right {
            isolated: '\u{FE85}',
            final_form: '\u{FE86}',
        }, // Waw with hamza above
        '\u{0625}' => ArabicJoining::Right {
            isolated: '\u{FE87}',
            final_form: '\u{FE88}',
        }, // Alef with hamza below
        '\u{0626}' => ArabicJoining::Dual {
            isolated: '\u{FE89}',
            final_form: '\u{FE8A}',
            initial: '\u{FE8B}',
            medial: '\u{FE8C}',
        }, // Yeh with hamza above
        '\u{0627}' => ArabicJoining::Right {
            isolated: '\u{FE8D}',
            final_form: '\u{FE8E}',
        }, // Alef
        '\u{0628}' => ArabicJoining::Dual {
            isolated: '\u{FE8F}',
            final_form: '\u{FE90}',
            initial: '\u{FE91}',
            medial: '\u{FE92}',
        }, // Beh
        '\u{0629}' => ArabicJoining::Right {
            isolated: '\u{FE93}',
            final_form: '\u{FE94}',
        }, // Teh marbuta
        '\u{062A}' => ArabicJoining::Dual {
            isolated: '\u{FE95}',
            final_form: '\u{FE96}',
            initial: '\u{FE97}',
            medial: '\u{FE98}',
        }, // Teh
        '\u{062B}' => ArabicJoining::Dual {
            isolated: '\u{FE99}',
            final_form: '\u{FE9A}',
            initial: '\u{FE9B}',
            medial: '\u{FE9C}',
        }, // Theh
        '\u{062C}' => ArabicJoining::Dual {
            isolated: '\u{FE9D}',
            final_form: '\u{FE9E}',
            initial: '\u{FE9F}',
            medial: '\u{FEA0}',
        }, // Jeem
        '\u{062D}' => ArabicJoining::Dual {
            isolated: '\u{FEA1}',
            final_form: '\u{FEA2}',
            initial: '\u{FEA3}',
            medial: '\u{FEA4}',
        }, // Hah
        '\u{062E}' => ArabicJoining::Dual {
            isolated: '\u{FEA5}',
            final_form: '\u{FEA6}',
            initial: '\u{FEA7}',
            medial: '\u{FEA8}',
        }, // Khah
        '\u{062F}' => ArabicJoining::Right {
            isolated: '\u{FEA9}',
            final_form: '\u{FEAA}',
        }, // Dal
        '\u{0630}' => ArabicJoining::Right {
            isolated: '\u{FEAB}',
            final_form: '\u{FEAC}',
        }, // Thal
        '\u{0631}' => ArabicJoining::Right {
            isolated: '\u{FEAD}',
            final_form: '\u{FEAE}',
        }, // Reh
        '\u{0632}' => ArabicJoining::Right {
            isolated: '\u{FEAF}',
            final_form: '\u{FEB0}',
        }, // Zain
        '\u{0633}' => ArabicJoining::Dual {
            isolated: '\u{FEB1}',
            final_form: '\u{FEB2}',
            initial: '\u{FEB3}',
            medial: '\u{FEB4}',
        }, // Seen
        '\u{0634}' => ArabicJoining::Dual {
            isolated: '\u{FEB5}',
            final_form: '\u{FEB6}',
            initial: '\u{FEB7}',
            medial: '\u{FEB8}',
        }, // Sheen
        '\u{0635}' => ArabicJoining::Dual {
            isolated: '\u{FEB9}',
            final_form: '\u{FEBA}',
            initial: '\u{FEBB}',
            medial: '\u{FEBC}',
        }, // Sad
        '\u{0636}' => ArabicJoining::Dual {
            isolated: '\u{FEBD}',
            final_form: '\u{FEBE}',
            initial: '\u{FEBF}',
            medial: '\u{FEC0}',
        }, // Dad
        '\u{0637}' => ArabicJoining::Dual {
            isolated: '\u{FEC1}',
            final_form: '\u{FEC2}',
            initial: '\u{FEC3}',
            medial: '\u{FEC4}',
        }, // Tah
        '\u{0638}' => ArabicJoining::Dual {
            isolated: '\u{FEC5}',
            final_form: '\u{FEC6}',
            initial: '\u{FEC7}',
            medial: '\u{FEC8}',
        }, // Zah
        '\u{0639}' => ArabicJoining::Dual {
            isolated: '\u{FEC9}',
            final_form: '\u{FECA}',
            initial: '\u{FECB}',
            medial: '\u{FECC}',
        }, // Ain
        '\u{063A}' => ArabicJoining::Dual {
            isolated: '\u{FECD}',
            final_form: '\u{FECE}',
            initial: '\u{FECF}',
            medial: '\u{FED0}',
        }, // Ghain
        '\u{0640}' => ArabicJoining::Dual {
            isolated: '\u{0640}',
            final_form: '\u{0640}',
            initial: '\u{0640}',
            medial: '\u{0640}',
        }, // Tatweel (join-causing)
        '\u{0641}' => ArabicJoining::Dual {
            isolated: '\u{FED1}',
            final_form: '\u{FED2}',
            initial: '\u{FED3}',
            medial: '\u{FED4}',
        }, // Feh
        '\u{0642}' => ArabicJoining::Dual {
            isolated: '\u{FED5}',
            final_form: '\u{FED6}',
            initial: '\u{FED7}',
            medial: '\u{FED8}',
        }, // Qaf
        '\u{0643}' => ArabicJoining::Dual {
            isolated: '\u{FED9}',
            final_form: '\u{FEDA}',
            initial: '\u{FEDB}',
            medial: '\u{FEDC}',
        }, // Kaf
        '\u{0644}' => ArabicJoining::Dual {
            isolated: '\u{FEDD}',
            final_form: '\u{FEDE}',
            initial: '\u{FEDF}',
            medial: '\u{FEE0}',
        }, // Lam
        '\u{0645}' => ArabicJoining::Dual {
            isolated: '\u{FEE1}',
            final_form: '\u{FEE2}',
            initial: '\u{FEE3}',
            medial: '\u{FEE4}',
        }, // Meem
        '\u{0646}' => ArabicJoining::Dual {
            isolated: '\u{FEE5}',
            final_form: '\u{FEE6}',
            initial: '\u{FEE7}',
            medial: '\u{FEE8}',
        }, // Noon
        '\u{0647}' => ArabicJoining::Dual {
            isolated: '\u{FEE9}',
            final_form: '\u{FEEA}',
            initial: '\u{FEEB}',
            medial: '\u{FEEC}',
        }, // Heh
        '\u{0648}' => ArabicJoining::Right {
            isolated: '\u{FEED}',
            final_form: '\u{FEEE}',
        }, // Waw
        '\u{0649}' => ArabicJoining::Right {
            isolated: '\u{FEEF}',
            final_form: '\u{FEF0}',
        }, // Alef maksura
        '\u{064A}' => ArabicJoining::Dual {
            isolated: '\u{FEF1}',
            final_form: '\u{FEF2}',
            initial: '\u{FEF3}',
            medial: '\u{FEF4}',
        }, // Yeh
        _ => return None,
    };
    Some(entry)
}

fn lam_alef_ligature(alef: char) -> Option<(char, char)> {
    match alef {
        '\u{0622}' => Some(('\u{FEF5}', '\u{FEF6}')), // Lam-Alef with madda above
        '\u{0623}' => Some(('\u{FEF7}', '\u{FEF8}')), // Lam-Alef with hamza above
        '\u{0625}' => Some(('\u{FEF9}', '\u{FEFA}')), // Lam-Alef with hamza below
        '\u{0627}' => Some(('\u{FEFB}', '\u{FEFC}')), // Lam-Alef
        _ => None,
    }
}

fn is_transparent_arabic_mark(ch: char) -> bool {
    matches!(ch as u32, 0x064B..=0x065F | 0x0670)
}

fn is_zero_width_mark(ch: char) -> bool {
    let cp = ch as u32;
    matches!(
        cp,
        0x0300..=0x036F // Combining Diacritical Marks
            | 0x0483..=0x0489 // Cyrillic combining marks
            | 0x0591..=0x05BD // Hebrew points
            | 0x05BF
            | 0x05C1..=0x05C2
            | 0x05C4..=0x05C5
            | 0x05C7
            | 0x0610..=0x061A
            | 0x064B..=0x065F // Arabic harakat
            | 0x0670 // Arabic superscript alef
            | 0x06D6..=0x06DC
            | 0x06DF..=0x06E4
            | 0x06E7..=0x06E8
            | 0x06EA..=0x06ED
            | 0x0900..=0x0903 // Devanagari signs
            | 0x093A..=0x094F // Devanagari vowel marks & virama
            | 0x0951..=0x0957 // Devanagari stress signs
            | 0x0962..=0x0963 // Devanagari vocalic signs
            | 0x1AB0..=0x1AFF // Combining Diacritical Marks Extended
            | 0x1DC0..=0x1DFF // Combining Diacritical Marks Supplement
            | 0x200C..=0x200F // ZWNJ, ZWJ, LRM, RLM
            | 0x20D0..=0x20FF // Combining Diacritical Marks for Symbols
            | 0xFE00..=0xFE0F // Variation Selectors (VS1..VS16)
            | 0xFE20..=0xFE2F // Combining Half Marks
            | 0x1F3FB..=0x1F3FF // Emoji Fitzpatrick skin tone modifiers
            | 0xE0100..=0xE01EF // Variation Selectors Supplement
    )
}

fn is_devanagari_combining_or_virama(ch: char) -> bool {
    matches!(
        ch as u32,
        0x0900..=0x0903 | 0x093A..=0x094F | 0x0951..=0x0957 | 0x0962..=0x0963
    )
}

fn is_devanagari_consonant(ch: char) -> bool {
    matches!(ch as u32, 0x0915..=0x0939 | 0x0958..=0x095F)
}

fn prev_joining_char(chars: &[(usize, char)], idx: usize) -> Option<char> {
    let mut k = idx;
    while k > 0 {
        k -= 1;
        let ch = chars[k].1;
        if !is_transparent_arabic_mark(ch) {
            return Some(ch);
        }
    }
    None
}

fn next_joining_char(chars: &[(usize, char)], idx: usize) -> Option<char> {
    let mut k = idx + 1;
    while k < chars.len() {
        let ch = chars[k].1;
        if !is_transparent_arabic_mark(ch) {
            return Some(ch);
        }
        k += 1;
    }
    None
}

fn shape_arabic_items(items: &[(usize, char)]) -> Vec<(usize, char)> {
    let mut out = Vec::with_capacity(items.len());
    let mut i = 0usize;
    while i < items.len() {
        let (byte_idx, ch) = items[i];

        // Check Lam-Alef ligature (allowing transparent harakat between Lam and Alef).
        if ch == '\u{0644}' {
            let mut j = i + 1;
            while j < items.len() && is_transparent_arabic_mark(items[j].1) {
                j += 1;
            }
            if j < items.len() {
                if let Some((iso, fin)) = lam_alef_ligature(items[j].1) {
                    let connect_prev = prev_joining_char(items, i)
                        .and_then(arabic_joining_entry)
                        .is_some_and(ArabicJoining::joins_left);
                    out.push((byte_idx, if connect_prev { fin } else { iso }));
                    for &(mark_idx, mark_ch) in &items[i + 1..j] {
                        out.push((mark_idx, mark_ch));
                    }
                    i = j + 1;
                    continue;
                }
            }
        }

        if let Some(entry) = arabic_joining_entry(ch) {
            let connect_prev = entry.joins_right()
                && prev_joining_char(items, i)
                    .and_then(arabic_joining_entry)
                    .is_some_and(ArabicJoining::joins_left);
            let connect_next = entry.joins_left()
                && next_joining_char(items, i)
                    .and_then(arabic_joining_entry)
                    .is_some_and(ArabicJoining::joins_right);
            out.push((byte_idx, entry.select(connect_prev, connect_next)));
        } else {
            out.push((byte_idx, ch));
        }
        i += 1;
    }
    out
}

/// Applies Arabic contextual joining (Presentation Forms-B) and Lam-Alef ligatures.
/// Transparent Arabic combining marks (`U+064B..=U+065F`, `U+0670`) are preserved and
/// skipped when inspecting joining neighbors.
pub fn shape_arabic_str(input: &str) -> String {
    let items: Vec<(usize, char)> = input.char_indices().collect();
    shape_arabic_items(&items)
        .into_iter()
        .map(|(_, ch)| ch)
        .collect()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum BidiClass {
    L,
    R,
    En,
    Nsm,
    On,
}

fn classify_bidi(ch: char) -> BidiClass {
    if is_zero_width_mark(ch) {
        return match ch {
            '\u{200E}' => BidiClass::L,
            '\u{200F}' => BidiClass::R,
            _ => BidiClass::Nsm,
        };
    }
    let cp = ch as u32;
    if ch.is_ascii_digit() {
        return BidiClass::En;
    }
    if matches!(
        cp,
        0x0590..=0x08FF // Hebrew, Arabic, Syriac, Thaana, NKo, etc.
            | 0xFB1D..=0xFDFF // Hebrew & Arabic Presentation Forms-A
            | 0xFE70..=0xFEFC // Arabic Presentation Forms-B
            | 0x10800..=0x10FFF // Historical RTL scripts
            | 0x1EE00..=0x1EEFF // Arabic Math Symbols
    ) {
        return BidiClass::R;
    }
    if ch.is_alphabetic() {
        return BidiClass::L;
    }
    BidiClass::On
}

fn sanitize_font_size(font_size_px: f32) -> f32 {
    if font_size_px.is_finite() && font_size_px > 0.0 {
        font_size_px
    } else {
        0.0
    }
}

fn glyph_advance(ch: char, font_size_px: f32) -> (f32, bool) {
    if is_zero_width_mark(ch) {
        return (0.0, true);
    }
    let adv = match detect_script(ch) {
        ScriptTag::Cjk | ScriptTag::Emoji => font_size_px,
        ScriptTag::Latin
        | ScriptTag::Arabic
        | ScriptTag::Hebrew
        | ScriptTag::Devanagari
        | ScriptTag::Cyrillic
        | ScriptTag::Common => 0.6 * font_size_px,
    };
    (adv, false)
}

fn reverse_glyphs_by_cluster(glyphs: &mut Vec<ShapedGlyph>) {
    if glyphs.len() <= 1 {
        return;
    }
    let mut clusters: Vec<Vec<ShapedGlyph>> = Vec::new();
    for glyph in glyphs.drain(..) {
        if glyph.is_mark {
            if let Some(last) = clusters.last_mut() {
                last.push(glyph);
                continue;
            }
        }
        clusters.push(vec![glyph]);
    }
    clusters.reverse();
    for cluster in clusters {
        glyphs.extend(cluster);
    }
}

/// Shapes a single logical line into visually ordered [`ShapedRun`]s using simplified UAX #9
/// BiDi run segmentation and L2 visual reordering, Arabic contextual joining, and zero-advance
/// combining mark handling.
pub fn shape_line(text: &str, font_size_px: f32, base_dir: TextDirection) -> ShapedLine {
    let font_size = sanitize_font_size(font_size_px);
    if text.is_empty() {
        return ShapedLine {
            runs: Vec::new(),
            width_px: 0.0,
            base_direction: base_dir,
        };
    }

    let items: Vec<(usize, char)> = text.char_indices().collect();
    let n = items.len();
    let base_class = match base_dir {
        TextDirection::Ltr => BidiClass::L,
        TextDirection::Rtl => BidiClass::R,
    };

    // Pass 1: Initial BiDi class + W1 (NSM inherits previous non-NSM or base direction).
    let mut classes: Vec<BidiClass> = Vec::with_capacity(n);
    for &(_, ch) in &items {
        let cls = classify_bidi(ch);
        if cls == BidiClass::Nsm {
            let inherited = classes.last().copied().unwrap_or(base_class);
            classes.push(inherited);
        } else {
            classes.push(cls);
        }
    }

    // Pass 2: Keep numeric separators (`.` `,` `:`) inside EN runs (e.g. `3.14`, `10:30`).
    for i in 1..n.saturating_sub(1) {
        if classes[i] == BidiClass::On
            && matches!(items[i].1, '.' | ',' | ':')
            && classes[i - 1] == BidiClass::En
            && classes[i + 1] == BidiClass::En
        {
            classes[i] = BidiClass::En;
        }
    }

    // Pass 3: Resolve EN -> L for LTR number runs and resolve neutrals (N1/N2).
    let mut directions: Vec<TextDirection> = vec![base_dir; n];
    let mut strong_or_en: Vec<Option<TextDirection>> = classes
        .iter()
        .map(|&cls| match cls {
            BidiClass::L | BidiClass::En => Some(TextDirection::Ltr),
            BidiClass::R => Some(TextDirection::Rtl),
            BidiClass::Nsm | BidiClass::On => None,
        })
        .collect();

    // Propagate NSM marks immediately following a resolved char.
    for i in 0..n {
        if is_zero_width_mark(items[i].1) && strong_or_en[i].is_none() && i > 0 {
            strong_or_en[i] = strong_or_en[i - 1];
        }
    }

    for i in 0..n {
        if let Some(dir) = strong_or_en[i] {
            directions[i] = dir;
            continue;
        }
        let mut prev_dir = base_dir;
        let mut k = i;
        while k > 0 {
            k -= 1;
            if let Some(d) = strong_or_en[k] {
                prev_dir = d;
                break;
            }
        }
        let mut next_dir = base_dir;
        for &opt in strong_or_en.iter().skip(i + 1) {
            if let Some(d) = opt {
                next_dir = d;
                break;
            }
        }
        directions[i] = if prev_dir == next_dir {
            prev_dir
        } else {
            base_dir
        };
    }

    // Pass 4: Assign per-character script tags, keeping marks attached to their base script
    // and absorbing neutral punctuation/spaces into the adjacent same-direction script.
    let mut scripts: Vec<ScriptTag> = items.iter().map(|&(_, ch)| detect_script(ch)).collect();
    for i in 0..n {
        let ch = items[i].1;
        if is_zero_width_mark(ch) && i > 0 {
            scripts[i] = scripts[i - 1];
            continue;
        }
        if scripts[i] == ScriptTag::Common && !ch.is_ascii_digit() {
            let mut chosen = None;
            if i > 0 && directions[i - 1] == directions[i] && scripts[i - 1] != ScriptTag::Common {
                chosen = Some(scripts[i - 1]);
            } else {
                for j in i + 1..n {
                    if directions[j] != directions[i] {
                        break;
                    }
                    if scripts[j] != ScriptTag::Common {
                        chosen = Some(scripts[j]);
                        break;
                    }
                }
            }
            if let Some(tag) = chosen {
                scripts[i] = tag;
            }
        }
    }

    // Pass 5: Build contiguous (script, direction) runs.
    let mut runs: Vec<ShapedRun> = Vec::new();
    let mut start = 0usize;
    while start < n {
        let run_dir = directions[start];
        let run_script = scripts[start];
        let mut end = start + 1;
        while end < n && directions[end] == run_dir && scripts[end] == run_script {
            end += 1;
        }

        let slice = &items[start..end];
        let shaped_items = if run_script == ScriptTag::Arabic {
            shape_arabic_items(slice)
        } else {
            slice.to_vec()
        };

        let mut glyphs = Vec::with_capacity(shaped_items.len());
        let mut width_px = 0.0_f32;
        for (byte_idx, ch) in shaped_items {
            let (advance_px, is_mark) = glyph_advance(ch, font_size);
            width_px += advance_px;
            glyphs.push(ShapedGlyph {
                ch,
                cluster_byte_idx: byte_idx,
                advance_px,
                is_mark,
            });
        }

        if run_dir == TextDirection::Rtl {
            reverse_glyphs_by_cluster(&mut glyphs);
        }

        runs.push(ShapedRun {
            script: run_script,
            direction: run_dir,
            glyphs,
            width_px,
        });
        start = end;
    }

    // Pass 6: UAX #9 L2 visual reordering for RTL base paragraphs.
    // Reverse the entire run list (level >= 1), then restore the internal order of any
    // contiguous LTR run spans (level >= 2), keeping e.g. "NEXARY 2026" in LTR order.
    if base_dir == TextDirection::Rtl && runs.len() > 1 {
        runs.reverse();
        let mut idx = 0usize;
        while idx < runs.len() {
            if runs[idx].direction == TextDirection::Ltr {
                let span_start = idx;
                while idx < runs.len() && runs[idx].direction == TextDirection::Ltr {
                    idx += 1;
                }
                if idx - span_start > 1 {
                    runs[span_start..idx].reverse();
                }
            } else {
                idx += 1;
            }
        }
    }

    let width_px = runs.iter().map(|r| r.width_px).sum();
    ShapedLine {
        runs,
        width_px,
        base_direction: base_dir,
    }
}

/// Extends `crate::text::grapheme_boundaries` so Devanagari combining marks and
/// consonant + virama + consonant (+ matra) conjuncts remain in a single grapheme cluster.
fn extended_grapheme_boundaries(text: &str) -> Vec<usize> {
    let raw = grapheme_boundaries(text);
    if raw.len() < 3 {
        return raw;
    }
    let mut merged = Vec::with_capacity(raw.len());
    merged.push(raw[0]);
    for idx in 1..raw.len() - 1 {
        let Some(&prev_start) = merged.last() else {
            merged.push(raw[idx]);
            continue;
        };
        let cur_start = raw[idx];
        let next_start = raw[idx + 1];
        let prev_last = text[prev_start..cur_start].chars().next_back();
        let cur_first = text[cur_start..next_start].chars().next();
        let should_merge = match (prev_last, cur_first) {
            (_, Some(c)) if is_devanagari_combining_or_virama(c) => true,
            (Some('\u{094D}'), Some(c)) if is_devanagari_consonant(c) => true,
            _ => false,
        };
        if !should_merge {
            merged.push(cur_start);
        }
    }
    merged.push(raw[raw.len() - 1]);
    merged
}

fn is_cjk_breakable_char(ch: char) -> bool {
    let cp = ch as u32;
    matches!(
        cp,
        0x3040..=0x30FF // Hiragana & Katakana
            | 0x3400..=0x4DBF // CJK Ext A
            | 0x4E00..=0x9FFF // CJK Unified Ideographs
            | 0xAC00..=0xD7AF // Hangul Syllables
            | 0xF900..=0xFAFF // CJK Compat Ideographs
            | 0x20000..=0x2EBEF
            | 0x30000..=0x3134F
    )
}

fn is_no_break_before(ch: char) -> bool {
    matches!(
        ch,
        '.' | ','
            | '!'
            | '?'
            | ':'
            | ';'
            | ')'
            | ']'
            | '}'
            | '\u{3001}' // 、
            | '\u{3002}' // 。
            | '\u{FF01}' // ！
            | '\u{FF0C}' // ，
            | '\u{FF0E}' // ．
            | '\u{FF1A}' // ：
            | '\u{FF1B}' // ；
            | '\u{FF1F}' // ？
            | '\u{FF09}' // ）
            | '\u{300D}' // 」
            | '\u{300F}' // 』
            | '\u{3011}' // 】
    )
}

fn is_no_break_after(ch: char) -> bool {
    matches!(
        ch,
        '(' | '['
            | '{'
            | '\u{FF08}' // （
            | '\u{300C}' // 「
            | '\u{300E}' // 『
            | '\u{3010}' // 【
            | '\u{300A}' // 《
    )
}

fn is_hyphen_break(ch: char) -> bool {
    matches!(ch, '-' | '\u{2010}' | '\u{2013}' | '\u{2014}' | '\u{00AD}')
}

fn cluster_width(cluster: &str, font_size_px: f32) -> f32 {
    cluster
        .chars()
        .map(|ch| glyph_advance(ch, font_size_px).0)
        .sum()
}

fn is_whitespace_cluster(cluster: &str) -> bool {
    !cluster.is_empty() && cluster.chars().all(char::is_whitespace)
}

fn trim_trailing_spaces(s: &str) -> &str {
    s.trim_end_matches([' ', '\t'])
}

/// Wraps a paragraph into grapheme-safe [`ShapedLine`]s respecting explicit `\n` newlines,
/// UAX #29 extended grapheme clusters (combining marks, Devanagari virama conjuncts, ZWJ emoji,
/// regional indicator flag pairs), spaces, hyphens, and CJK break opportunities.
pub fn layout_paragraph(text: &str, max_width_px: f32, font_size_px: f32) -> ShapedParagraph {
    let base_direction = detect_base_direction(text);
    let font_size = sanitize_font_size(font_size_px);
    let limit = if max_width_px.is_finite() && max_width_px > 0.0 {
        max_width_px
    } else {
        f32::INFINITY
    };

    let mut lines = Vec::new();
    for raw_hard_line in text.split('\n') {
        let hard_line = raw_hard_line.strip_suffix('\r').unwrap_or(raw_hard_line);
        if hard_line.is_empty() {
            lines.push(ShapedLine {
                runs: Vec::new(),
                width_px: 0.0,
                base_direction,
            });
            continue;
        }

        let bounds = extended_grapheme_boundaries(hard_line);
        if bounds.len() < 2 {
            lines.push(shape_line(hard_line, font_size, base_direction));
            continue;
        }

        let clusters: Vec<(usize, usize, f32)> = bounds
            .windows(2)
            .map(|w| (w[0], w[1], cluster_width(&hard_line[w[0]..w[1]], font_size)))
            .collect();

        let mut line_start_idx = 0usize;
        let mut cur_width = 0.0_f32;
        let mut last_break: Option<usize> = None; // Cluster index where next line begins.
        let mut i = 0usize;

        while i < clusters.len() {
            let (c_start, c_end, c_width) = clusters[i];
            let cluster = &hard_line[c_start..c_end];
            let is_ws = is_whitespace_cluster(cluster);

            // Always allow starting a line with at least one cluster.
            if i > line_start_idx && cur_width + c_width > limit {
                if is_ws {
                    // Break right before overflowing whitespace and skip consecutive spaces.
                    let slice =
                        trim_trailing_spaces(&hard_line[clusters[line_start_idx].0..c_start]);
                    lines.push(shape_line(slice, font_size, base_direction));
                    let mut next_idx = i + 1;
                    while next_idx < clusters.len() {
                        let (ns, ne, _) = clusters[next_idx];
                        if is_whitespace_cluster(&hard_line[ns..ne]) {
                            next_idx += 1;
                        } else {
                            break;
                        }
                    }
                    line_start_idx = next_idx;
                    i = next_idx;
                    cur_width = 0.0;
                    last_break = None;
                    continue;
                }

                let break_at = last_break.unwrap_or(i);
                let line_end_byte = clusters[break_at].0;
                let line_start_byte = clusters[line_start_idx].0;
                let slice = trim_trailing_spaces(&hard_line[line_start_byte..line_end_byte]);
                lines.push(shape_line(slice, font_size, base_direction));

                let mut next_idx = break_at;
                while next_idx < clusters.len() {
                    let (ns, ne, _) = clusters[next_idx];
                    if is_whitespace_cluster(&hard_line[ns..ne]) {
                        next_idx += 1;
                    } else {
                        break;
                    }
                }
                line_start_idx = next_idx;
                i = next_idx;
                cur_width = 0.0;
                last_break = None;
                continue;
            }

            cur_width += c_width;

            // Record legal UAX #14 break opportunity after cluster `i` (before cluster `i + 1`).
            if i + 1 < clusters.len() {
                let (ns, ne, _) = clusters[i + 1];
                let next_cluster = &hard_line[ns..ne];
                let cur_last = cluster.chars().next_back();
                let next_first = next_cluster.chars().next();
                let can_break = match (cur_last, next_first) {
                    (Some(p), Some(nx)) => {
                        if is_no_break_after(p) || is_no_break_before(nx) {
                            false
                        } else {
                            is_ws
                                || is_hyphen_break(p)
                                || is_cjk_breakable_char(p)
                                || is_cjk_breakable_char(nx)
                        }
                    }
                    _ => false,
                };
                if can_break {
                    last_break = Some(i + 1);
                }
            }

            i += 1;
        }

        if line_start_idx < clusters.len() {
            let slice = &hard_line[clusters[line_start_idx].0..];
            lines.push(shape_line(slice, font_size, base_direction));
        }
    }

    let max_line_width_px = lines.iter().map(|l| l.width_px).fold(0.0_f32, f32::max);
    ShapedParagraph {
        base_direction,
        lines,
        max_line_width_px,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn collect_line_chars(line: &ShapedLine) -> Vec<char> {
        line.runs
            .iter()
            .flat_map(|r| r.glyphs.iter().map(|g| g.ch))
            .collect()
    }

    fn collect_run_string(run: &ShapedRun) -> String {
        run.glyphs.iter().map(|g| g.ch).collect()
    }

    #[test]
    fn arabic_contextual_shaping_and_lam_alef_ligature() {
        // مرحبا -> م(init) ر(fin) ح(init) ب(med) ا(fin)
        assert_eq!(
            shape_arabic_str("مرحبا"),
            "\u{FEE3}\u{FEAE}\u{FEA3}\u{FE92}\u{FE8E}"
        );

        // Standalone Lam-Alef ligatures (isolated forms)
        assert_eq!(shape_arabic_str("لا"), "\u{FEFB}");
        assert_eq!(shape_arabic_str("لأ"), "\u{FEF7}");
        assert_eq!(shape_arabic_str("لإ"), "\u{FEF9}");
        assert_eq!(shape_arabic_str("لآ"), "\u{FEF5}");

        // Connected Lam-Alef ligatures (final forms when preceded by dual-joining letter)
        assert_eq!(shape_arabic_str("سلام"), "\u{FEB3}\u{FEFC}\u{FEE1}");
        assert_eq!(shape_arabic_str("بلا"), "\u{FE91}\u{FEFC}");
        assert_eq!(shape_arabic_str("بلأ"), "\u{FE91}\u{FEF8}");
        assert_eq!(shape_arabic_str("بلإ"), "\u{FE91}\u{FEFA}");
        assert_eq!(shape_arabic_str("بلآ"), "\u{FE91}\u{FEF6}");

        // Transparent harakat must not break joining between letters or Lam-Alef
        assert_eq!(
            shape_arabic_str("ب\u{0650}س\u{0652}م\u{0650}"),
            "\u{FE91}\u{0650}\u{FEB4}\u{0652}\u{FEE2}\u{0650}"
        );
        assert_eq!(shape_arabic_str("ل\u{064E}ا"), "\u{FEFB}\u{064E}");

        // Hamza U+0621 is non-joining
        assert_eq!(shape_arabic_str("بءب"), "\u{FE8F}\u{FE80}\u{FE8F}");
    }

    #[test]
    fn bidi_visual_reordering_preserves_embedded_ltr_numbers_and_brand() {
        let font_size = 20.0_f32;

        // Mixed RTL line with embedded LTR number and brand name
        let line = shape_line("مرحبا 2026 في NEXARY", font_size, TextDirection::Rtl);
        assert_eq!(line.base_direction, TextDirection::Rtl);

        let ltr_strings: Vec<String> = line
            .runs
            .iter()
            .filter(|r| r.direction == TextDirection::Ltr)
            .map(collect_run_string)
            .collect();
        assert_eq!(ltr_strings, vec!["NEXARY", "2026"]);

        // First visual run is leftmost LTR brand; last visual run contains reversed shaped Arabic
        let first_run = line.runs.first();
        assert_eq!(first_run.map(collect_run_string).as_deref(), Some("NEXARY"));
        let last_run = line.runs.last();
        assert_eq!(last_run.map(|r| r.direction), Some(TextDirection::Rtl));
        assert_eq!(last_run.map(|r| r.script), Some(ScriptTag::Arabic));
        let expected_marhaba_visual: String = "\u{FEE3}\u{FEAE}\u{FEA3}\u{FE92}\u{FE8E}"
            .chars()
            .rev()
            .collect();
        assert!(last_run
            .map(collect_run_string)
            .is_some_and(|s| s.ends_with(&expected_marhaba_visual)));

        // Contiguous LTR span ("NEXARY 2026") inside RTL must keep internal LTR order (UAX #9 L2)
        let span_line = shape_line("مرحبا NEXARY 2026", font_size, TextDirection::Rtl);
        let combined: String = span_line.runs.iter().map(collect_run_string).collect();
        let nex_pos = combined.find("NEXARY");
        let num_pos = combined.find("2026");
        assert!(nex_pos.is_some() && num_pos.is_some());
        assert!(nex_pos < num_pos);

        // Combining mark stays paired immediately after its base glyph when RTL run is reversed
        let marked = shape_line("ب\u{0650}س", font_size, TextDirection::Rtl);
        let chars = collect_line_chars(&marked);
        // Visually reversed clusters: [س final, (ب initial, kasra)]
        assert_eq!(chars, vec!['\u{FEB2}', '\u{FE91}', '\u{0650}']);
    }

    #[test]
    fn devanagari_combining_clusters_and_zero_advance_marks() {
        let font_size = 20.0_f32;
        let line = shape_line("नमस्ते", font_size, TextDirection::Ltr);
        assert_eq!(line.runs.len(), 1);

        let run = &line.runs[0];
        assert_eq!(run.script, ScriptTag::Devanagari);
        assert_eq!(run.direction, TextDirection::Ltr);
        assert_eq!(run.glyphs.len(), 6);

        // Base consonants: न (0), म (1), स (2), त (4)
        // Combining marks: virama U+094D (3), vowel sign e U+0947 (5)
        let base_adv = 0.6 * font_size;
        for (idx, glyph) in run.glyphs.iter().enumerate() {
            if idx == 3 || idx == 5 {
                assert!(
                    glyph.is_mark,
                    "glyph {idx} ({:?}) should be a mark",
                    glyph.ch
                );
                assert_eq!(glyph.advance_px, 0.0);
            } else {
                assert!(
                    !glyph.is_mark,
                    "glyph {idx} ({:?}) should be a base",
                    glyph.ch
                );
                assert!((glyph.advance_px - base_adv).abs() < 1e-4);
            }
        }
        assert!((line.width_px - 4.0 * base_adv).abs() < 1e-4);

        // Wrapping must keep conjunct "स्ते" intact on a single line
        let wrapped = layout_paragraph("नमस्ते", 2.0 * base_adv + 0.1, font_size);
        let line_texts: Vec<String> = wrapped
            .lines
            .iter()
            .map(|l| collect_line_chars(l).into_iter().collect())
            .collect();
        assert_eq!(line_texts, vec!["नम", "स्ते"]);
    }

    #[test]
    fn uax14_line_wrapping_handles_cjk_latin_rtl_and_emoji_without_splitting_graphemes() {
        let font_size = 10.0_f32;

        // Explicit newlines
        let hard = layout_paragraph("one\ntwo\nthree", 500.0, font_size);
        assert_eq!(hard.lines.len(), 3);
        assert_eq!(hard.base_direction, TextDirection::Ltr);

        // Latin wrapping at space and hyphen (45 px fits 7 chars at 6 px each)
        let latin = layout_paragraph("alpha beta-gamma delta", 45.0, font_size);
        let latin_texts: Vec<String> = latin
            .lines
            .iter()
            .map(|l| collect_line_chars(l).into_iter().collect())
            .collect();
        assert_eq!(latin_texts, vec!["alpha", "beta-", "gamma", "delta"]);
        assert!(latin.max_line_width_px <= 45.0 + 1e-3);

        // CJK wraps between ideographs with advance == font_size_px
        let cjk = layout_paragraph("日本語テスト", 30.0, font_size);
        assert_eq!(cjk.lines.len(), 2);
        assert_eq!(cjk.lines[0].runs[0].script, ScriptTag::Cjk);
        assert!((cjk.lines[0].width_px - 30.0).abs() < 1e-3);
        assert!((cjk.lines[1].width_px - 30.0).abs() < 1e-3);

        // RTL paragraph detection and wrapping
        let rtl = layout_paragraph("مرحبا بكم في عالم", 55.0, font_size);
        assert_eq!(rtl.base_direction, TextDirection::Rtl);
        assert!(rtl.lines.len() >= 2);

        // Grapheme clusters must never be split across lines:
        // combining accent ("e\u{0301}"), ZWJ emoji ("\u{1F469}\u{200D}\u{1F4BB}"), flag ("\u{1F1F5}\u{1F1E6}")
        let accent = layout_paragraph("a Cafe\u{0301}", 30.0, font_size);
        let accent_lines: Vec<String> = accent
            .lines
            .iter()
            .map(|l| collect_line_chars(l).into_iter().collect())
            .collect();
        assert!(accent_lines.iter().any(|s| s.contains("e\u{0301}")));

        let emoji_para = layout_paragraph(
            "A\u{1F469}\u{200D}\u{1F4BB}\u{1F1F5}\u{1F1E6}",
            16.0,
            font_size,
        );
        let emoji_lines: Vec<String> = emoji_para
            .lines
            .iter()
            .map(|l| collect_line_chars(l).into_iter().collect())
            .collect();
        assert!(
            emoji_lines
                .iter()
                .any(|s| s.contains("\u{1F469}\u{200D}\u{1F4BB}")),
            "ZWJ emoji sequence was split: {emoji_lines:?}"
        );
        assert!(
            emoji_lines.iter().any(|s| s.contains("\u{1F1F5}\u{1F1E6}")),
            "Regional indicator flag pair was split: {emoji_lines:?}"
        );
    }
}
