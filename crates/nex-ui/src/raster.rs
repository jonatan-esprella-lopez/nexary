#![forbid(unsafe_code)]

//! Safe CPU software rasterizer for `nex_ui_ir::DisplayList`.

use crate::font::glyph_5x7;
use nex_ui_ir::{DisplayList, DrawCmd, Rect};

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
                fill_rect(fb, width, height, *rect, clip, color.to_u32_rgb());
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
                draw_text(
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

#[allow(clippy::too_many_arguments)]
fn draw_text(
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
