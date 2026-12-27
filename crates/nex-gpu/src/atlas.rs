#![forbid(unsafe_code)]

//! Bounded `R8Unorm` TrueType glyph texture atlas (`NX-024`, `arquitectura/04_canvas.md`).
//! - Uses `ab_glyph` with system TrueType fonts (fallback to built-in 5x7 bitmap font).
//! - Keeps a strict 512 KiB CPU/GPU texture budget (`1024x512` R8Unorm, shelf-packed with full reset on overflow).
//! - Reserves a solid white 2x2 texel at `(0..2, 0..2)` so solid rects and textured glyphs
//!   batch together into a single GPU draw call!

use ab_glyph::{Font, FontVec, PxScale, ScaleFont};
use nex_ui::font::glyph_5x7;
use std::collections::HashMap;
use std::sync::OnceLock;

pub const ATLAS_WIDTH: u32 = 1024;
pub const ATLAS_HEIGHT: u32 = 512;
pub const ATLAS_BUDGET_BYTES: usize = (ATLAS_WIDTH as usize) * (ATLAS_HEIGHT as usize);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct GlyphKey {
    ch: char,
    px_tenths: u16,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GlyphPlacement {
    pub u0: f32,
    pub v0: f32,
    pub u1: f32,
    pub v1: f32,
    pub x_offset: f32,
    pub y_offset: f32,
    pub width: f32,
    pub height: f32,
    pub advance: f32,
}

fn system_ttf_font() -> Option<&'static FontVec> {
    static FONT: OnceLock<Option<FontVec>> = OnceLock::new();
    FONT.get_or_init(|| {
        let candidates = [
            "C:\\Windows\\Fonts\\segoeui.ttf",
            "C:\\Windows\\Fonts\\arial.ttf",
            "C:\\Windows\\Fonts\\consola.ttf",
            "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
            "/usr/share/fonts/TTF/DejaVuSans.ttf",
            "/System/Library/Fonts/Supplemental/Arial.ttf",
        ];
        for path in candidates {
            if let Ok(bytes) = std::fs::read(path) {
                if let Ok(font) = FontVec::try_from_vec(bytes) {
                    return Some(font);
                }
            }
        }
        None
    })
    .as_ref()
}

/// Bounded R8Unorm texture atlas for GPU-accelerated Canvas text rendering.
#[derive(Debug)]
pub struct GlyphAtlas {
    pixels: Vec<u8>,
    cache: HashMap<GlyphKey, GlyphPlacement>,
    cursor_x: u32,
    cursor_y: u32,
    row_height: u32,
    dirty: bool,
    using_truetype: bool,
}

impl Default for GlyphAtlas {
    fn default() -> Self {
        Self::new()
    }
}

impl GlyphAtlas {
    pub fn new() -> Self {
        let mut atlas = Self {
            pixels: vec![0u8; ATLAS_BUDGET_BYTES],
            cache: HashMap::new(),
            cursor_x: 4,
            cursor_y: 0,
            row_height: 4,
            dirty: true,
            using_truetype: system_ttf_font().is_some(),
        };
        atlas.write_solid_white_patch();
        atlas
    }

    fn write_solid_white_patch(&mut self) {
        // 2x2 solid white texel block at (0..2, 0..2) so bilinear filtering at (0.5, 0.5) samples 1.0
        for y in 0..2usize {
            for x in 0..2usize {
                self.pixels[y * (ATLAS_WIDTH as usize) + x] = 255;
            }
        }
    }

    fn reset_shelf(&mut self) {
        self.pixels.fill(0);
        self.cache.clear();
        self.cursor_x = 4;
        self.cursor_y = 0;
        self.row_height = 4;
        self.write_solid_white_patch();
        self.dirty = true;
    }

    /// UV coordinate sampling the solid white 2x2 texel (coverage = 1.0) for non-text rectangles.
    pub fn solid_uv() -> [f32; 2] {
        [0.5 / ATLAS_WIDTH as f32, 0.5 / ATLAS_HEIGHT as f32]
    }

    pub fn pixels(&self) -> &[u8] {
        &self.pixels
    }

    pub fn glyph_count(&self) -> usize {
        self.cache.len()
    }

    pub fn budget_bytes(&self) -> usize {
        self.pixels.len()
    }

    pub fn using_truetype(&self) -> bool {
        self.using_truetype
    }

    pub fn take_dirty(&mut self) -> bool {
        let was = self.dirty;
        self.dirty = false;
        was
    }

    fn allocate_slot(&mut self, w: u32, h: u32) -> Option<(u32, u32)> {
        if w == 0 || h == 0 || w + 2 > ATLAS_WIDTH || h + 2 > ATLAS_HEIGHT {
            return None;
        }
        let pad_w = w + 1;
        let pad_h = h + 1;
        if self.cursor_x + pad_w > ATLAS_WIDTH {
            self.cursor_x = 4;
            self.cursor_y += self.row_height;
            self.row_height = 0;
        }
        if self.cursor_y + pad_h > ATLAS_HEIGHT {
            self.reset_shelf();
        }
        let x = self.cursor_x;
        let y = self.cursor_y;
        self.cursor_x += pad_w;
        self.row_height = self.row_height.max(pad_h);
        Some((x, y))
    }

    /// Returns cached placement for `(ch, scale)` or rasterizes it into the bounded R8Unorm atlas.
    pub fn get_or_rasterize(&mut self, ch: char, scale: f32) -> GlyphPlacement {
        let px_size = (scale.max(1.0) * 9.5).clamp(10.0, 64.0);
        let key = GlyphKey {
            ch,
            px_tenths: (px_size * 10.0).round() as u16,
        };
        if let Some(&cached) = self.cache.get(&key) {
            return cached;
        }

        let placement = if let Some(font) = system_ttf_font() {
            self.rasterize_ttf(font, ch, px_size)
        } else {
            self.rasterize_bitmap(ch, scale.max(1.0))
        };
        self.cache.insert(key, placement);
        placement
    }

    fn rasterize_ttf(&mut self, font: &FontVec, ch: char, px_size: f32) -> GlyphPlacement {
        let scaled = font.as_scaled(PxScale::from(px_size));
        let glyph_id = scaled.glyph_id(ch);
        let advance = scaled.h_advance(glyph_id);
        let ascent = scaled.ascent();

        let glyph =
            glyph_id.with_scale_and_position(PxScale::from(px_size), ab_glyph::point(0.0, ascent));
        let Some(outlined) = scaled.outline_glyph(glyph) else {
            return GlyphPlacement {
                u0: 0.0,
                v0: 0.0,
                u1: 0.0,
                v1: 0.0,
                x_offset: 0.0,
                y_offset: 0.0,
                width: 0.0,
                height: 0.0,
                advance,
            };
        };

        let bounds = outlined.px_bounds();
        let gw = (bounds.width().ceil().max(0.0)) as u32;
        let gh = (bounds.height().ceil().max(0.0)) as u32;
        let Some((ax, ay)) = self.allocate_slot(gw, gh) else {
            return GlyphPlacement {
                u0: 0.0,
                v0: 0.0,
                u1: 0.0,
                v1: 0.0,
                x_offset: 0.0,
                y_offset: 0.0,
                width: 0.0,
                height: 0.0,
                advance,
            };
        };

        outlined.draw(|gx, gy, cov| {
            let px = ax + gx;
            let py = ay + gy;
            if px < ATLAS_WIDTH && py < ATLAS_HEIGHT {
                let idx = (py as usize) * (ATLAS_WIDTH as usize) + (px as usize);
                self.pixels[idx] = (cov.clamp(0.0, 1.0) * 255.0).round() as u8;
            }
        });
        self.dirty = true;

        let inv_w = 1.0 / ATLAS_WIDTH as f32;
        let inv_h = 1.0 / ATLAS_HEIGHT as f32;
        GlyphPlacement {
            u0: ax as f32 * inv_w,
            v0: ay as f32 * inv_h,
            u1: (ax + gw) as f32 * inv_w,
            v1: (ay + gh) as f32 * inv_h,
            x_offset: bounds.min.x,
            y_offset: bounds.min.y,
            width: gw as f32,
            height: gh as f32,
            advance,
        }
    }

    fn rasterize_bitmap(&mut self, ch: char, scale: f32) -> GlyphPlacement {
        let advance = 6.0 * scale;
        if ch.is_whitespace() {
            return GlyphPlacement {
                u0: 0.0,
                v0: 0.0,
                u1: 0.0,
                v1: 0.0,
                x_offset: 0.0,
                y_offset: 0.0,
                width: 0.0,
                height: 0.0,
                advance,
            };
        }
        let rows = glyph_5x7(ch);
        let gw = 5u32;
        let gh = 7u32;
        let Some((ax, ay)) = self.allocate_slot(gw, gh) else {
            return GlyphPlacement {
                u0: 0.0,
                v0: 0.0,
                u1: 0.0,
                v1: 0.0,
                x_offset: 0.0,
                y_offset: 0.0,
                width: 0.0,
                height: 0.0,
                advance,
            };
        };
        for (ry, &bits) in rows.iter().enumerate() {
            for rx in 0..5u32 {
                if (bits & (1 << (4 - rx))) != 0 {
                    let idx =
                        ((ay + ry as u32) as usize) * (ATLAS_WIDTH as usize) + ((ax + rx) as usize);
                    self.pixels[idx] = 255;
                }
            }
        }
        self.dirty = true;
        let inv_w = 1.0 / ATLAS_WIDTH as f32;
        let inv_h = 1.0 / ATLAS_HEIGHT as f32;
        GlyphPlacement {
            u0: ax as f32 * inv_w,
            v0: ay as f32 * inv_h,
            u1: (ax + gw) as f32 * inv_w,
            v1: (ay + gh) as f32 * inv_h,
            x_offset: 0.0,
            y_offset: 0.0,
            width: 5.0 * scale,
            height: 7.0 * scale,
            advance,
        }
    }
}
