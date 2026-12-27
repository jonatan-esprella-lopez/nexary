#![forbid(unsafe_code)]

//! Safe CPU software rasterizer for `nex_ui_ir::DisplayList` with:
//! - TrueType anti-aliased vector glyph rendering via `ab_glyph` (system Segoe UI / DejaVu / Helvetica)
//! - Automatic zero-crash fallback to built-in 5x7 bitmap font when no OS font is present
//! - Alpha blending and crisp rounded rectangle borders

use crate::font::glyph_5x7;
use ab_glyph::{Font, FontVec, PxScale, ScaleFont};
use nex_ui_ir::{DisplayList, DrawCmd, Rect};
use std::sync::OnceLock;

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

pub fn rasterize(dl: &DisplayList, width: usize, height: usize, fb: &mut [u32]) {
    if width == 0 || height == 0 || fb.len() < width * height {
        return;
    }
    let mut clip_stack = vec![Rect {
        x: 0.0,
        y: 0.0,
        w: width as f32,
        h: height as f32,
    }];

    for cmd in &dl.commands {
        let clip = clip_stack.last().copied().unwrap_or(Rect {
            x: 0.0,
            y: 0.0,
            w: width as f32,
            h: height as f32,
        });
        match cmd {
            DrawCmd::FillRect { rect, color } => {
                // Full-screen background stays sharp; UI surfaces/buttons get subtle rounded corners
                let radius = if rect.w >= (width as f32 - 1.0) && rect.h >= (height as f32 - 1.0) {
                    0.0
                } else {
                    6.0
                };
                fill_rounded_rect(fb, width, height, *rect, clip, color.to_u32_rgb(), radius);
            }
            DrawCmd::StrokeRect {
                rect,
                color,
                thickness,
            } => {
                let t = thickness.max(1.0);
                let col = color.to_u32_rgb();
                fill_rect(
                    fb,
                    width,
                    height,
                    Rect {
                        x: rect.x,
                        y: rect.y,
                        w: rect.w,
                        h: t,
                    },
                    clip,
                    col,
                );
                fill_rect(
                    fb,
                    width,
                    height,
                    Rect {
                        x: rect.x,
                        y: rect.y + rect.h - t,
                        w: rect.w,
                        h: t,
                    },
                    clip,
                    col,
                );
                fill_rect(
                    fb,
                    width,
                    height,
                    Rect {
                        x: rect.x,
                        y: rect.y,
                        w: t,
                        h: rect.h,
                    },
                    clip,
                    col,
                );
                fill_rect(
                    fb,
                    width,
                    height,
                    Rect {
                        x: rect.x + rect.w - t,
                        y: rect.y,
                        w: t,
                        h: rect.h,
                    },
                    clip,
                    col,
                );
            }
            DrawCmd::DrawText {
                x,
                y,
                text,
                color,
                scale,
            } => {
                if let Some(ttf) = system_ttf_font() {
                    draw_text_ttf(
                        fb,
                        width,
                        height,
                        ttf,
                        *x,
                        *y,
                        text,
                        *scale,
                        clip,
                        color.to_u32_rgb(),
                    );
                } else {
                    draw_text_bitmap(
                        fb,
                        width,
                        height,
                        *x,
                        *y,
                        text,
                        *scale,
                        clip,
                        color.to_u32_rgb(),
                    );
                }
            }
            DrawCmd::PushClip { rect } => {
                let x0 = clip.x.max(rect.x);
                let y0 = clip.y.max(rect.y);
                let x1 = (clip.x + clip.w).min(rect.x + rect.w);
                let y1 = (clip.y + clip.h).min(rect.y + rect.h);
                clip_stack.push(Rect {
                    x: x0,
                    y: y0,
                    w: (x1 - x0).max(0.0),
                    h: (y1 - y0).max(0.0),
                });
            }
            DrawCmd::PopClip => {
                if clip_stack.len() > 1 {
                    clip_stack.pop();
                }
            }
        }
    }
}

#[inline]
fn blend_rgb(bg: u32, fg: u32, alpha: f32) -> u32 {
    let a = alpha.clamp(0.0, 1.0);
    if a <= 0.001 {
        return bg;
    }
    if a >= 0.999 {
        return fg;
    }
    let inv = 1.0 - a;
    let br = ((bg >> 16) & 0xFF) as f32;
    let bg_g = ((bg >> 8) & 0xFF) as f32;
    let bb = (bg & 0xFF) as f32;
    let fr = ((fg >> 16) & 0xFF) as f32;
    let fg_g = ((fg >> 8) & 0xFF) as f32;
    let fb_b = (fg & 0xFF) as f32;
    let r = (fr * a + br * inv).round() as u32;
    let g = (fg_g * a + bg_g * inv).round() as u32;
    let b = (fb_b * a + bb * inv).round() as u32;
    (r << 16) | (g << 8) | b
}

fn fill_rect(fb: &mut [u32], width: usize, height: usize, rect: Rect, clip: Rect, color: u32) {
    let x0 = rect.x.max(clip.x).max(0.0) as usize;
    let y0 = rect.y.max(clip.y).max(0.0) as usize;
    let x1 = (rect.x + rect.w)
        .min(clip.x + clip.w)
        .min(width as f32)
        .max(0.0) as usize;
    let y1 = (rect.y + rect.h)
        .min(clip.y + clip.h)
        .min(height as f32)
        .max(0.0) as usize;
    for y in y0..y1 {
        let row = y * width;
        for x in x0..x1 {
            fb[row + x] = color;
        }
    }
}

fn fill_rounded_rect(
    fb: &mut [u32],
    width: usize,
    height: usize,
    rect: Rect,
    clip: Rect,
    color: u32,
    radius: f32,
) {
    let r = radius.min(rect.w * 0.5).min(rect.h * 0.5);
    if r <= 0.5 {
        fill_rect(fb, width, height, rect, clip, color);
        return;
    }
    let x0 = rect.x.max(clip.x).max(0.0) as usize;
    let y0 = rect.y.max(clip.y).max(0.0) as usize;
    let x1 = (rect.x + rect.w)
        .min(clip.x + clip.w)
        .min(width as f32)
        .max(0.0) as usize;
    let y1 = (rect.y + rect.h)
        .min(clip.y + clip.h)
        .min(height as f32)
        .max(0.0) as usize;

    let left_c = rect.x + r;
    let right_c = rect.x + rect.w - r;
    let top_c = rect.y + r;
    let bot_c = rect.y + rect.h - r;
    let r_sq = r * r;

    for y in y0..y1 {
        let fy = y as f32 + 0.5;
        let dy = if fy < top_c {
            top_c - fy
        } else if fy > bot_c {
            fy - bot_c
        } else {
            0.0
        };
        let row = y * width;
        for x in x0..x1 {
            let fx = x as f32 + 0.5;
            let dx = if fx < left_c {
                left_c - fx
            } else if fx > right_c {
                fx - right_c
            } else {
                0.0
            };
            if dx * dx + dy * dy <= r_sq {
                fb[row + x] = color;
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_text_ttf(
    fb: &mut [u32],
    width: usize,
    height: usize,
    font: &FontVec,
    x: f32,
    y: f32,
    text: &str,
    scale: f32,
    clip: Rect,
    color: u32,
) {
    let px_size = (15.0 * scale).clamp(11.0, 48.0);
    let px_scale = PxScale::from(px_size);
    let scaled = font.as_scaled(px_scale);
    let baseline_y = y + scaled.ascent();

    let min_x = clip.x.max(0.0) as isize;
    let min_y = clip.y.max(0.0) as isize;
    let max_x = (clip.x + clip.w).min(width as f32) as isize;
    let max_y = (clip.y + clip.h).min(height as f32) as isize;

    let mut caret_x = x;
    let mut prev_glyph = None;

    for ch in text.chars() {
        let gid = scaled.glyph_id(ch);
        if let Some(prev) = prev_glyph {
            caret_x += scaled.kern(prev, gid);
        }
        prev_glyph = Some(gid);

        let glyph = gid.with_scale_and_position(px_scale, ab_glyph::point(caret_x, baseline_y));
        if let Some(outlined) = font.outline_glyph(glyph) {
            let bounds = outlined.px_bounds();
            let gx0 = bounds.min.x as isize;
            let gy0 = bounds.min.y as isize;
            outlined.draw(|rx, ry, cov| {
                let px = gx0 + rx as isize;
                let py = gy0 + ry as isize;
                if px >= min_x && px < max_x && py >= min_y && py < max_y {
                    let idx = (py as usize) * width + (px as usize);
                    fb[idx] = blend_rgb(fb[idx], color, cov);
                }
            });
        }
        caret_x += scaled.h_advance(gid);
        if (caret_x as isize) >= max_x {
            break;
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_text_bitmap(
    fb: &mut [u32],
    width: usize,
    height: usize,
    x: f32,
    y: f32,
    text: &str,
    scale: f32,
    clip: Rect,
    color: u32,
) {
    let s = (scale.round() as usize).max(1);
    let mut cx = x as isize;
    let cy = y as isize;
    let min_x = clip.x.max(0.0) as isize;
    let min_y = clip.y.max(0.0) as isize;
    let max_x = (clip.x + clip.w).min(width as f32) as isize;
    let max_y = (clip.y + clip.h).min(height as f32) as isize;

    for ch in text.chars() {
        let rows = glyph_5x7(ch);
        for (ry, bits) in rows.iter().enumerate() {
            for rx in 0..5usize {
                if (bits & (1 << (4 - rx))) != 0 {
                    for dy in 0..s {
                        for dx in 0..s {
                            let px = cx + (rx * s + dx) as isize;
                            let py = cy + (ry * s + dy) as isize;
                            if px >= min_x && px < max_x && py >= min_y && py < max_y {
                                fb[(py as usize) * width + (px as usize)] = color;
                            }
                        }
                    }
                }
            }
        }
        cx += (6 * s) as isize;
        if cx >= max_x {
            break;
        }
    }
}
