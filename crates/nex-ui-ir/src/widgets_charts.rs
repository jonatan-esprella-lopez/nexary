//! Chart and interactive leaf widget rendering extracted from `widgets.rs`.
//! Dispatches across flat `#[inline(never)]` helpers so recursive container
//! nesting keeps an O(1) stack frame.

use super::*;

#[inline(never)]
pub(super) fn render_chart_widget(
    node: &UiNode,
    avail: Rect,
    theme: &Theme,
    dl: &mut DisplayList,
    scale: f32,
) -> f32 {
    match &node.kind {
        UiNodeKind::Gauge {
            label,
            value,
            max,
            unit,
        } => {
            let h = (54.0 * scale).max(48.0);
            let rect = Rect {
                x: avail.x,
                y: avail.y,
                w: avail.w,
                h,
            };
            let denom = (*max).max(1);
            let cur = (*value).clamp(0, denom);
            let pct = ((cur * 100) / denom).clamp(0, 100);
            dl.commands.push(DrawCmd::FillRect {
                rect,
                color: theme.surface,
            });
            dl.commands.push(DrawCmd::StrokeRect {
                rect,
                color: theme.border,
                thickness: 1.0,
            });
            let readout = format!("{cur}/{denom} {unit} ({pct}%)");
            dl.commands.push(DrawCmd::DrawText {
                x: rect.x + 10.0,
                y: rect.y + 8.0,
                text: format!("{label}: {readout}"),
                color: theme.text,
                scale: 0.9 * scale,
            });
            let track_y = rect.y + h - 18.0;
            let track_w = (rect.w - 20.0).max(20.0);
            let track_rect = Rect {
                x: rect.x + 10.0,
                y: track_y,
                w: track_w,
                h: 10.0,
            };
            dl.commands.push(DrawCmd::FillRect {
                rect: track_rect,
                color: theme.bg,
            });
            let fill_w = (track_w * (pct as f32) / 100.0).clamp(0.0, track_w);
            let bar_color = if theme.high_contrast {
                theme.text
            } else if pct >= 90 {
                Color::rgb(220, 38, 38)
            } else if pct >= 70 {
                Color::rgb(217, 119, 6)
            } else {
                Color::rgb(22, 163, 74)
            };
            if fill_w > 0.0 {
                let fill_x = if theme.direction == TextDirection::Rtl {
                    track_rect.x + track_rect.w - fill_w
                } else {
                    track_rect.x
                };
                dl.commands.push(DrawCmd::FillRect {
                    rect: Rect {
                        x: fill_x,
                        y: track_rect.y,
                        w: fill_w,
                        h: track_rect.h,
                    },
                    color: bar_color,
                });
            }
            dl.commands.push(DrawCmd::StrokeRect {
                rect: track_rect,
                color: theme.border,
                thickness: 1.0,
            });
            dl.semantics.nodes.push(SemanticNode {
                key: node.key.clone(),
                role: SemanticRole::ProgressBar,
                name: label.clone(),
                value: Some(readout),
                focusable: false,
                focused: false,
                enabled: true,
                bounds: rect,
                action_id: None,
            });
            h
        }
        UiNodeKind::Sparkline {
            label,
            samples,
            unit,
        } => {
            let h = (68.0 * scale).max(60.0);
            let rect = Rect {
                x: avail.x,
                y: avail.y,
                w: avail.w,
                h,
            };
            dl.commands.push(DrawCmd::FillRect {
                rect,
                color: theme.surface,
            });
            dl.commands.push(DrawCmd::StrokeRect {
                rect,
                color: theme.border,
                thickness: 1.0,
            });
            let slice = &samples[samples.len().saturating_sub(64)..];
            let summary = if slice.is_empty() {
                "sin datos".to_string()
            } else {
                let min_v = slice.iter().copied().min().unwrap_or(0);
                let max_v = slice.iter().copied().max().unwrap_or(0);
                let last_v = slice.last().copied().unwrap_or(0);
                format!(
                    "min={min_v} max={max_v} last={last_v} {unit} (n={})",
                    samples.len()
                )
            };
            dl.commands.push(DrawCmd::DrawText {
                x: rect.x + 10.0,
                y: rect.y + 6.0,
                text: format!("{label}: {summary}"),
                color: theme.text,
                scale: 0.85 * scale,
            });
            let chart_x = rect.x + 10.0;
            let chart_y = rect.y + 26.0 * scale;
            let chart_w = (rect.w - 20.0).max(20.0);
            let chart_h = (h - 26.0 * scale - 8.0).max(16.0);
            let chart_rect = Rect {
                x: chart_x,
                y: chart_y,
                w: chart_w,
                h: chart_h,
            };
            dl.commands.push(DrawCmd::FillRect {
                rect: chart_rect,
                color: theme.bg,
            });
            if !slice.is_empty() {
                let min_v = slice.iter().copied().min().unwrap_or(0);
                let max_v = slice.iter().copied().max().unwrap_or(0);
                let span = (max_v.saturating_sub(min_v)).max(1) as f32;
                let n = slice.len();
                let gap = 2.0f32;
                let bar_w =
                    ((chart_w - gap * ((n.saturating_sub(1)) as f32)) / (n as f32)).max(2.0);
                for (i, &val) in slice.iter().enumerate() {
                    let norm = if max_v == min_v {
                        0.65f32
                    } else {
                        ((val.saturating_sub(min_v)) as f32 / span).clamp(0.12, 1.0)
                    };
                    let bh = (chart_h * norm).max(3.0);
                    let visual_idx = if theme.direction == TextDirection::Rtl {
                        n - 1 - i
                    } else {
                        i
                    };
                    let bx = chart_x + (visual_idx as f32) * (bar_w + gap);
                    let by = chart_y + chart_h - bh;
                    let col = if i + 1 == n {
                        theme.primary
                    } else if theme.high_contrast {
                        theme.text
                    } else {
                        Color::rgb(59, 130, 246)
                    };
                    dl.commands.push(DrawCmd::FillRect {
                        rect: Rect {
                            x: bx,
                            y: by,
                            w: bar_w,
                            h: bh,
                        },
                        color: col,
                    });
                }
            }
            dl.commands.push(DrawCmd::StrokeRect {
                rect: chart_rect,
                color: theme.border,
                thickness: 1.0,
            });
            dl.semantics.nodes.push(SemanticNode {
                key: node.key.clone(),
                role: SemanticRole::Status,
                name: label.clone(),
                value: Some(summary),
                focusable: false,
                focused: false,
                enabled: true,
                bounds: rect,
                action_id: None,
            });
            h
        }
        UiNodeKind::ProgressRing { label, percent } => {
            let pct = (*percent).clamp(0, 100);
            let h = (64.0 * scale).max(58.0);
            let rect = Rect {
                x: avail.x,
                y: avail.y,
                w: avail.w,
                h,
            };
            dl.commands.push(DrawCmd::FillRect {
                rect,
                color: theme.surface,
            });
            dl.commands.push(DrawCmd::StrokeRect {
                rect,
                color: theme.border,
                thickness: 1.0,
            });
            let ring_r = (h * 0.32).clamp(14.0, 26.0);
            let seg_sz = (6.0 * scale).clamp(4.0, 10.0);
            let (ring_cx, text_x) = if theme.direction == TextDirection::Rtl {
                (rect.x + rect.w - 16.0 - ring_r, rect.x + 12.0)
            } else {
                (rect.x + 16.0 + ring_r, rect.x + 28.0 + 2.0 * ring_r)
            };
            let ring_cy = rect.y + h * 0.5;
            let active_segs = ((pct * 12 + 50) / 100).clamp(0, 12) as usize;
            let active_col = if theme.high_contrast {
                theme.text
            } else if pct >= 90 {
                Color::rgb(22, 163, 74)
            } else if pct >= 50 {
                theme.primary
            } else {
                Color::rgb(217, 119, 6)
            };
            for seg in 0..12usize {
                let angle =
                    -std::f32::consts::FRAC_PI_2 + (seg as f32) * (std::f32::consts::TAU / 12.0);
                let sx = ring_cx + ring_r * angle.cos() - seg_sz * 0.5;
                let sy = ring_cy + ring_r * angle.sin() - seg_sz * 0.5;
                dl.commands.push(DrawCmd::FillRect {
                    rect: Rect {
                        x: sx,
                        y: sy,
                        w: seg_sz,
                        h: seg_sz,
                    },
                    color: if seg < active_segs {
                        active_col
                    } else {
                        theme.bg
                    },
                });
            }
            dl.commands.push(DrawCmd::DrawText {
                x: text_x,
                y: rect.y + 12.0,
                text: label.clone(),
                color: theme.text,
                scale: 0.95 * scale,
            });
            dl.commands.push(DrawCmd::DrawText {
                x: text_x,
                y: rect.y + 34.0,
                text: format!("{pct}% completado"),
                color: theme.muted_text,
                scale: 0.85 * scale,
            });
            dl.semantics.nodes.push(SemanticNode {
                key: node.key.clone(),
                role: SemanticRole::ProgressBar,
                name: label.clone(),
                value: Some(format!("{pct}%")),
                focusable: false,
                focused: false,
                enabled: true,
                bounds: rect,
                action_id: None,
            });
            h
        }
        UiNodeKind::BarChart {
            title,
            entries,
            unit,
        } => {
            let header_h = (28.0 * scale).max(26.0);
            let row_h = (26.0 * scale).max(24.0);
            let shown = entries.len().clamp(1, 16);
            let total_h = header_h + (shown as f32) * row_h + 8.0;
            let rect = Rect {
                x: avail.x,
                y: avail.y,
                w: avail.w,
                h: total_h,
            };
            dl.commands.push(DrawCmd::FillRect {
                rect,
                color: theme.surface,
            });
            dl.commands.push(DrawCmd::StrokeRect {
                rect,
                color: theme.border,
                thickness: 1.0,
            });
            dl.commands.push(DrawCmd::DrawText {
                x: rect.x + 10.0,
                y: rect.y + (header_h - 8.0 * scale) * 0.5,
                text: title.clone(),
                color: theme.primary,
                scale: 0.9 * scale,
            });
            dl.semantics.nodes.push(SemanticNode {
                key: node.key.clone(),
                role: SemanticRole::List,
                name: title.clone(),
                value: Some(format!("{} bars", entries.len())),
                focusable: false,
                focused: false,
                enabled: true,
                bounds: rect,
                action_id: None,
            });
            let parsed: Vec<(&str, i64)> = entries
                .iter()
                .take(16)
                .map(|raw| match raw.split_once('|') {
                    Some((lbl, v)) => (lbl.trim(), v.trim().parse::<i64>().unwrap_or(0)),
                    None => (raw.trim(), 0),
                })
                .collect();
            let max_val = parsed
                .iter()
                .map(|(_, v)| (*v).max(0))
                .max()
                .unwrap_or(1)
                .max(1);
            let inner_w = (rect.w - 20.0).max(80.0);
            let label_w = (inner_w * 0.34).clamp(60.0, 220.0);
            let gap = 8.0;
            let track_w = (inner_w - label_w - gap).max(40.0);
            let (label_x, track_x) = if theme.direction == TextDirection::Rtl {
                (rect.x + 10.0 + track_w + gap, rect.x + 10.0)
            } else {
                (rect.x + 10.0, rect.x + 10.0 + label_w + gap)
            };
            for (idx, (lbl, val)) in parsed.iter().enumerate() {
                let row_y = rect.y + header_h + (idx as f32) * row_h + 2.0;
                let row_rect = Rect {
                    x: rect.x + 4.0,
                    y: row_y,
                    w: (rect.w - 8.0).max(20.0),
                    h: (row_h - 2.0).max(20.0),
                };
                let bar_h = (row_rect.h - 6.0).max(12.0);
                let bar_y = row_rect.y + (row_rect.h - bar_h) * 0.5;
                dl.commands.push(DrawCmd::FillRect {
                    rect: Rect {
                        x: track_x,
                        y: bar_y,
                        w: track_w,
                        h: bar_h,
                    },
                    color: theme.bg,
                });
                let ratio = ((*val).max(0) as f32 / (max_val as f32)).clamp(0.05, 1.0);
                let fill_w = (track_w * ratio).max(4.0);
                let bar_x = if theme.direction == TextDirection::Rtl {
                    track_x + (track_w - fill_w)
                } else {
                    track_x
                };
                let fill_col = if theme.high_contrast {
                    theme.text
                } else if *val == max_val {
                    theme.primary
                } else {
                    Color::rgb(59, 130, 246)
                };
                dl.commands.push(DrawCmd::FillRect {
                    rect: Rect {
                        x: bar_x,
                        y: bar_y,
                        w: fill_w,
                        h: bar_h,
                    },
                    color: fill_col,
                });
                let val_txt = if unit.is_empty() {
                    format!("{val}")
                } else {
                    format!("{val} {unit}")
                };
                let text_y = row_rect.y + (row_rect.h - 8.0 * scale) * 0.5;
                dl.commands.push(DrawCmd::DrawText {
                    x: label_x,
                    y: text_y,
                    text: (*lbl).to_string(),
                    color: theme.text,
                    scale: 0.85 * scale,
                });
                dl.commands.push(DrawCmd::DrawText {
                    x: track_x + 6.0,
                    y: text_y,
                    text: val_txt.clone(),
                    color: if theme.high_contrast {
                        Color::rgb(0, 0, 0)
                    } else {
                        theme.text
                    },
                    scale: 0.8 * scale,
                });
                dl.semantics.nodes.push(SemanticNode {
                    key: format!("{}_bar_{idx}", node.key),
                    role: SemanticRole::ListItem,
                    name: (*lbl).to_string(),
                    value: Some(val_txt),
                    focusable: false,
                    focused: false,
                    enabled: true,
                    bounds: row_rect,
                    action_id: None,
                });
            }
            total_h
        }
        UiNodeKind::MetricGrid { title, items } => {
            let header_h = (28.0 * scale).max(26.0);
            let tile_h = (52.0 * scale).max(46.0);
            let gap = 6.0f32;
            let shown = items.len().clamp(1, 12);
            let rows = shown.div_ceil(2);
            let total_h =
                header_h + (rows as f32) * tile_h + (rows.saturating_sub(1) as f32) * gap + 12.0;
            let rect = Rect {
                x: avail.x,
                y: avail.y,
                w: avail.w,
                h: total_h,
            };
            dl.commands.push(DrawCmd::FillRect {
                rect,
                color: theme.surface,
            });
            dl.commands.push(DrawCmd::StrokeRect {
                rect,
                color: theme.border,
                thickness: 1.0,
            });
            dl.commands.push(DrawCmd::DrawText {
                x: rect.x + 10.0,
                y: rect.y + (header_h - 8.0 * scale) * 0.5,
                text: title.clone(),
                color: theme.primary,
                scale: 0.9 * scale,
            });
            dl.semantics.nodes.push(SemanticNode {
                key: node.key.clone(),
                role: SemanticRole::List,
                name: title.clone(),
                value: Some(format!("{} metrics", items.len())),
                focusable: false,
                focused: false,
                enabled: true,
                bounds: rect,
                action_id: None,
            });
            let tile_w = ((rect.w - 20.0 - gap) * 0.5).max(40.0);
            for (idx, raw) in items.iter().take(12).enumerate() {
                let mut parts = raw.splitn(3, '|');
                let lbl = parts.next().unwrap_or("").trim();
                let val = parts.next().unwrap_or("").trim();
                let delta = parts.next().unwrap_or("").trim();
                let row_idx = idx / 2;
                let col_idx = idx % 2;
                let visual_col = if theme.direction == TextDirection::Rtl {
                    1 - col_idx
                } else {
                    col_idx
                };
                let tx = rect.x + 10.0 + (visual_col as f32) * (tile_w + gap);
                let ty = rect.y + header_h + 4.0 + (row_idx as f32) * (tile_h + gap);
                let tile_rect = Rect {
                    x: tx,
                    y: ty,
                    w: tile_w,
                    h: tile_h,
                };
                dl.commands.push(DrawCmd::FillRect {
                    rect: tile_rect,
                    color: theme.bg,
                });
                dl.commands.push(DrawCmd::StrokeRect {
                    rect: tile_rect,
                    color: theme.border,
                    thickness: 1.0,
                });
                dl.commands.push(DrawCmd::DrawText {
                    x: tile_rect.x + 8.0,
                    y: tile_rect.y + 6.0,
                    text: lbl.to_string(),
                    color: theme.muted_text,
                    scale: 0.78 * scale,
                });
                dl.commands.push(DrawCmd::DrawText {
                    x: tile_rect.x + 8.0,
                    y: tile_rect.y + 22.0 * scale,
                    text: val.to_string(),
                    color: theme.text,
                    scale: 1.05 * scale,
                });
                if !delta.is_empty() {
                    let delta_col = if theme.high_contrast {
                        theme.text
                    } else if delta.starts_with('+') {
                        Color::rgb(22, 163, 74)
                    } else if delta.starts_with('-') {
                        Color::rgb(220, 38, 38)
                    } else {
                        theme.muted_text
                    };
                    dl.commands.push(DrawCmd::DrawText {
                        x: tile_rect.x + tile_rect.w * 0.56,
                        y: tile_rect.y + 24.0 * scale,
                        text: delta.to_string(),
                        color: delta_col,
                        scale: 0.8 * scale,
                    });
                }
                let sem_val = if delta.is_empty() {
                    val.to_string()
                } else {
                    format!("{val} ({delta})")
                };
                dl.semantics.nodes.push(SemanticNode {
                    key: format!("{}_mg_{idx}", node.key),
                    role: SemanticRole::ListItem,
                    name: lbl.to_string(),
                    value: Some(sem_val),
                    focusable: false,
                    focused: false,
                    enabled: true,
                    bounds: tile_rect,
                    action_id: None,
                });
            }
            total_h
        }
        UiNodeKind::Heatmap { title, rows } => {
            let header_h = (28.0 * scale).max(26.0);
            let row_h = (26.0 * scale).max(24.0);
            let shown = rows.len().clamp(1, 12);
            let total_h = header_h + (shown as f32) * row_h + 8.0;
            let rect = Rect {
                x: avail.x,
                y: avail.y,
                w: avail.w,
                h: total_h,
            };
            dl.commands.push(DrawCmd::FillRect {
                rect,
                color: theme.surface,
            });
            dl.commands.push(DrawCmd::StrokeRect {
                rect,
                color: theme.border,
                thickness: 1.0,
            });
            dl.commands.push(DrawCmd::DrawText {
                x: rect.x + 10.0,
                y: rect.y + (header_h - 8.0 * scale) * 0.5,
                text: title.clone(),
                color: theme.primary,
                scale: 0.9 * scale,
            });
            dl.semantics.nodes.push(SemanticNode {
                key: node.key.clone(),
                role: SemanticRole::List,
                name: title.clone(),
                value: Some(format!("{} rows", rows.len())),
                focusable: false,
                focused: false,
                enabled: true,
                bounds: rect,
                action_id: None,
            });
            let inner_w = (rect.w - 20.0).max(80.0);
            let label_w = (inner_w * 0.28).clamp(60.0, 180.0);
            let gap = 8.0f32;
            let grid_w = (inner_w - label_w - gap).max(40.0);
            let (label_x, grid_x) = if theme.direction == TextDirection::Rtl {
                (rect.x + 10.0 + grid_w + gap, rect.x + 10.0)
            } else {
                (rect.x + 10.0, rect.x + 10.0 + label_w + gap)
            };
            for (idx, raw) in rows.iter().take(12).enumerate() {
                let (lbl, vals_raw) = match raw.split_once('|') {
                    Some((l, v)) => (l.trim(), v.trim()),
                    None => (raw.trim(), ""),
                };
                let row_y = rect.y + header_h + (idx as f32) * row_h + 2.0;
                let row_rect = Rect {
                    x: rect.x + 4.0,
                    y: row_y,
                    w: (rect.w - 8.0).max(20.0),
                    h: (row_h - 2.0).max(20.0),
                };
                dl.commands.push(DrawCmd::DrawText {
                    x: label_x,
                    y: row_rect.y + (row_rect.h - 8.0 * scale) * 0.5,
                    text: lbl.to_string(),
                    color: theme.text,
                    scale: 0.82 * scale,
                });
                let cells: Vec<i64> = vals_raw
                    .split(',')
                    .filter(|s| !s.trim().is_empty())
                    .take(12)
                    .map(|s| s.trim().parse::<i64>().unwrap_or(0).clamp(0, 100))
                    .collect();
                let n = cells.len().max(1);
                let cell_gap = 3.0f32;
                let cell_w = ((grid_w - cell_gap * ((n - 1) as f32)) / (n as f32)).max(8.0);
                let cell_h = (row_rect.h - 4.0).max(12.0);
                let cell_y = row_rect.y + (row_rect.h - cell_h) * 0.5;
                for (cidx, &v) in cells.iter().enumerate() {
                    let vcol = if theme.direction == TextDirection::Rtl {
                        n - 1 - cidx
                    } else {
                        cidx
                    };
                    let cx = grid_x + (vcol as f32) * (cell_w + cell_gap);
                    let col = if theme.high_contrast {
                        if v >= 50 {
                            theme.text
                        } else {
                            theme.bg
                        }
                    } else if v >= 80 {
                        Color::rgb(220, 38, 38)
                    } else if v >= 50 {
                        Color::rgb(217, 119, 6)
                    } else if v >= 25 {
                        Color::rgb(37, 99, 235)
                    } else {
                        Color::rgb(22, 163, 74)
                    };
                    dl.commands.push(DrawCmd::FillRect {
                        rect: Rect {
                            x: cx,
                            y: cell_y,
                            w: cell_w,
                            h: cell_h,
                        },
                        color: col,
                    });
                }
                dl.semantics.nodes.push(SemanticNode {
                    key: format!("{}_hm_{idx}", node.key),
                    role: SemanticRole::ListItem,
                    name: lbl.to_string(),
                    value: Some(vals_raw.to_string()),
                    focusable: false,
                    focused: false,
                    enabled: true,
                    bounds: row_rect,
                    action_id: None,
                });
            }
            total_h
        }
        UiNodeKind::Flamegraph { title, frames } => {
            let header_h = (28.0 * scale).max(26.0);
            let row_h = (24.0 * scale).max(22.0);
            let shown = frames.len().clamp(1, 24);
            let total_h = header_h + (shown as f32) * row_h + 8.0;
            let rect = Rect {
                x: avail.x,
                y: avail.y,
                w: avail.w,
                h: total_h,
            };
            dl.commands.push(DrawCmd::FillRect {
                rect,
                color: theme.surface,
            });
            dl.commands.push(DrawCmd::StrokeRect {
                rect,
                color: theme.border,
                thickness: 1.0,
            });
            dl.commands.push(DrawCmd::DrawText {
                x: rect.x + 10.0,
                y: rect.y + (header_h - 8.0 * scale) * 0.5,
                text: title.clone(),
                color: theme.primary,
                scale: 0.9 * scale,
            });
            dl.semantics.nodes.push(SemanticNode {
                key: node.key.clone(),
                role: SemanticRole::List,
                name: title.clone(),
                value: Some(format!("{} frames", frames.len())),
                focusable: false,
                focused: false,
                enabled: true,
                bounds: rect,
                action_id: None,
            });
            for (idx, raw) in frames.iter().take(24).enumerate() {
                let mut parts = raw.splitn(3, '|');
                let depth = parts
                    .next()
                    .and_then(|s| s.trim().parse::<usize>().ok())
                    .unwrap_or(0)
                    .min(6);
                let label = parts.next().map(str::trim).unwrap_or(raw.as_str());
                let pct = parts
                    .next()
                    .and_then(|s| s.trim().parse::<i64>().ok())
                    .unwrap_or(50)
                    .clamp(0, 100);
                let row_y = rect.y + header_h + (idx as f32) * row_h + 2.0;
                let row_rect = Rect {
                    x: rect.x + 6.0,
                    y: row_y,
                    w: (rect.w - 12.0).max(20.0),
                    h: (row_h - 2.0).max(18.0),
                };
                let indent = (depth as f32) * 14.0 * scale;
                let max_bar_w = (row_rect.w - indent - 4.0).max(16.0);
                let bar_w = (((pct as f32) / 100.0) * max_bar_w).max(14.0);
                let bar_x = if theme.direction == TextDirection::Rtl {
                    (row_rect.x + row_rect.w - indent - bar_w).max(row_rect.x)
                } else {
                    row_rect.x + indent
                };
                let bar_color = if theme.high_contrast {
                    theme.primary
                } else if pct >= 60 {
                    Color::rgb(220, 68, 38)
                } else if pct >= 30 {
                    Color::rgb(234, 128, 28)
                } else {
                    Color::rgb(202, 168, 32)
                };
                let bar_rect = Rect {
                    x: bar_x,
                    y: row_rect.y + 1.0,
                    w: bar_w,
                    h: (row_rect.h - 2.0).max(14.0),
                };
                dl.commands.push(DrawCmd::FillRect {
                    rect: bar_rect,
                    color: bar_color,
                });
                dl.commands.push(DrawCmd::DrawText {
                    x: bar_rect.x + 6.0,
                    y: bar_rect.y + (bar_rect.h - 8.0 * scale) * 0.5,
                    text: format!("{label} ({pct}%)"),
                    color: if theme.high_contrast {
                        Color::rgb(0, 0, 0)
                    } else {
                        Color::rgb(255, 255, 255)
                    },
                    scale: 0.80 * scale,
                });
                dl.semantics.nodes.push(SemanticNode {
                    key: format!("{}_fg_{idx}", node.key),
                    role: SemanticRole::ListItem,
                    name: label.to_string(),
                    value: Some(format!("depth={depth} {pct}%")),
                    focusable: false,
                    focused: false,
                    enabled: true,
                    bounds: bar_rect,
                    action_id: None,
                });
            }
            total_h
        }
        UiNodeKind::KanbanBoard { title, columns } => {
            let header_h = (28.0 * scale).max(26.0);
            let col_hdr_h = (24.0 * scale).max(22.0);
            let card_h = (24.0 * scale).max(22.0);
            let col_count = columns.len().clamp(1, 6);
            let max_cards = columns
                .iter()
                .take(6)
                .map(|c| {
                    c.split_once('|')
                        .map(|(_, cards)| cards.split(';').filter(|s| !s.trim().is_empty()).count())
                        .unwrap_or(0)
                })
                .max()
                .unwrap_or(1)
                .clamp(1, 8);
            let total_h = header_h + col_hdr_h + (max_cards as f32) * (card_h + 4.0) + 12.0;
            let rect = Rect {
                x: avail.x,
                y: avail.y,
                w: avail.w,
                h: total_h,
            };
            dl.commands.push(DrawCmd::FillRect {
                rect,
                color: theme.surface,
            });
            dl.commands.push(DrawCmd::StrokeRect {
                rect,
                color: theme.border,
                thickness: 1.0,
            });
            dl.commands.push(DrawCmd::DrawText {
                x: rect.x + 10.0,
                y: rect.y + (header_h - 8.0 * scale) * 0.5,
                text: title.clone(),
                color: theme.primary,
                scale: 0.9 * scale,
            });
            dl.semantics.nodes.push(SemanticNode {
                key: node.key.clone(),
                role: SemanticRole::List,
                name: title.clone(),
                value: Some(format!("{} columns", columns.len())),
                focusable: false,
                focused: false,
                enabled: true,
                bounds: rect,
                action_id: None,
            });
            let gap = 6.0f32;
            let inner_w = (rect.w - 12.0 - gap * ((col_count.saturating_sub(1)) as f32)).max(40.0);
            let col_w = inner_w / (col_count as f32);
            for (idx, raw) in columns.iter().take(6).enumerate() {
                let (col_hdr, cards_raw) = match raw.split_once('|') {
                    Some((h, cs)) => (h.trim(), cs.trim()),
                    None => (raw.trim(), ""),
                };
                let vis_idx = if theme.direction == TextDirection::Rtl {
                    col_count - 1 - idx
                } else {
                    idx
                };
                let col_x = rect.x + 6.0 + (vis_idx as f32) * (col_w + gap);
                let col_y = rect.y + header_h + 2.0;
                let col_rect = Rect {
                    x: col_x,
                    y: col_y,
                    w: col_w,
                    h: (total_h - header_h - 8.0).max(40.0),
                };
                dl.commands.push(DrawCmd::FillRect {
                    rect: col_rect,
                    color: theme.bg,
                });
                dl.commands.push(DrawCmd::StrokeRect {
                    rect: col_rect,
                    color: theme.border,
                    thickness: 1.0,
                });
                let hdr_color = if theme.high_contrast {
                    theme.primary
                } else if idx == 0 {
                    Color::rgb(37, 99, 235)
                } else if idx == 1 {
                    Color::rgb(217, 119, 6)
                } else {
                    Color::rgb(22, 163, 74)
                };
                let hdr_rect = Rect {
                    x: col_rect.x,
                    y: col_rect.y,
                    w: col_rect.w,
                    h: col_hdr_h,
                };
                dl.commands.push(DrawCmd::FillRect {
                    rect: hdr_rect,
                    color: hdr_color,
                });
                dl.commands.push(DrawCmd::DrawText {
                    x: hdr_rect.x + 6.0,
                    y: hdr_rect.y + (col_hdr_h - 8.0 * scale) * 0.5,
                    text: col_hdr.to_string(),
                    color: if theme.high_contrast {
                        Color::rgb(0, 0, 0)
                    } else {
                        Color::rgb(255, 255, 255)
                    },
                    scale: 0.82 * scale,
                });
                for (cidx, card) in cards_raw
                    .split(';')
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .take(8)
                    .enumerate()
                {
                    let cy = col_rect.y + col_hdr_h + 4.0 + (cidx as f32) * (card_h + 4.0);
                    let card_rect = Rect {
                        x: col_rect.x + 4.0,
                        y: cy,
                        w: (col_rect.w - 8.0).max(16.0),
                        h: card_h,
                    };
                    dl.commands.push(DrawCmd::FillRect {
                        rect: card_rect,
                        color: theme.surface,
                    });
                    dl.commands.push(DrawCmd::StrokeRect {
                        rect: card_rect,
                        color: theme.border,
                        thickness: 1.0,
                    });
                    dl.commands.push(DrawCmd::DrawText {
                        x: card_rect.x + 6.0,
                        y: card_rect.y + (card_h - 8.0 * scale) * 0.5,
                        text: card.to_string(),
                        color: theme.text,
                        scale: 0.78 * scale,
                    });
                }
                dl.semantics.nodes.push(SemanticNode {
                    key: format!("{}_kb_{idx}", node.key),
                    role: SemanticRole::ListItem,
                    name: col_hdr.to_string(),
                    value: Some(cards_raw.to_string()),
                    focusable: false,
                    focused: false,
                    enabled: true,
                    bounds: col_rect,
                    action_id: None,
                });
            }
            total_h
        }
        _ => render_chart_widget_ext(node, avail, theme, dl, scale),
    }
}

#[inline(never)]
fn render_chart_widget_ext(
    node: &UiNode,
    avail: Rect,
    theme: &Theme,
    dl: &mut DisplayList,
    scale: f32,
) -> f32 {
    match &node.kind {
        UiNodeKind::GanttChart { title, tasks } => {
            let header_h = (28.0 * scale).max(26.0);
            let row_h = (26.0 * scale).max(24.0);
            let visible = tasks.len().min(24);
            let total_h = header_h + (visible.max(1) as f32) * row_h + 10.0;
            let rect = Rect {
                x: avail.x,
                y: avail.y,
                w: avail.w,
                h: total_h,
            };
            dl.commands.push(DrawCmd::FillRect {
                rect,
                color: theme.surface,
            });
            dl.commands.push(DrawCmd::StrokeRect {
                rect,
                color: theme.border,
                thickness: 1.0,
            });
            dl.commands.push(DrawCmd::DrawText {
                x: rect.x + 10.0,
                y: rect.y + (header_h - 8.0 * scale) * 0.5,
                text: title.clone(),
                color: theme.primary,
                scale: 0.9 * scale,
            });
            dl.semantics.nodes.push(SemanticNode {
                key: node.key.clone(),
                role: SemanticRole::List,
                name: title.clone(),
                value: Some(format!("{} tasks", tasks.len())),
                focusable: false,
                focused: false,
                enabled: true,
                bounds: rect,
                action_id: None,
            });
            let inner_x = rect.x + 8.0;
            let inner_w = (rect.w - 16.0).max(80.0);
            let label_w = (inner_w * 0.30).clamp(80.0, 200.0);
            let gap = 8.0;
            let track_w = (inner_w - label_w - gap).max(40.0);
            for (idx, raw) in tasks.iter().take(24).enumerate() {
                let mut parts = raw.split('|');
                let label = parts.next().unwrap_or(raw).trim();
                let start_pct: u32 = parts
                    .next()
                    .and_then(|s| s.trim().parse::<u32>().ok())
                    .unwrap_or(0)
                    .min(99);
                let dur_pct: u32 = parts
                    .next()
                    .and_then(|s| s.trim().parse::<u32>().ok())
                    .unwrap_or(20)
                    .clamp(1, 100 - start_pct);
                let status = parts.next().unwrap_or("TODO").trim();
                let row_y = rect.y + header_h + (idx as f32) * row_h + 2.0;
                let (label_x, track_x) = if theme.direction == TextDirection::Rtl {
                    (inner_x + track_w + gap, inner_x)
                } else {
                    (inner_x, inner_x + label_w + gap)
                };
                let track_rect = Rect {
                    x: track_x,
                    y: row_y + 3.0,
                    w: track_w,
                    h: (row_h - 8.0).max(12.0),
                };
                dl.commands.push(DrawCmd::FillRect {
                    rect: track_rect,
                    color: theme.bg,
                });
                dl.commands.push(DrawCmd::StrokeRect {
                    rect: track_rect,
                    color: theme.border,
                    thickness: 1.0,
                });
                let bar_w = (track_w * (dur_pct as f32 / 100.0)).max(6.0);
                let bar_offset = track_w * (start_pct as f32 / 100.0);
                let bar_x = if theme.direction == TextDirection::Rtl {
                    (track_x + track_w - bar_offset - bar_w).max(track_x)
                } else {
                    (track_x + bar_offset).min(track_x + track_w - bar_w)
                };
                let bar_rect = Rect {
                    x: bar_x,
                    y: track_rect.y + 1.0,
                    w: bar_w,
                    h: (track_rect.h - 2.0).max(8.0),
                };
                let bar_color = match status {
                    "DONE" | "OK" => Color::rgb(22, 163, 74),
                    "ACTIVE" | "WIP" => Color::rgb(37, 99, 235),
                    "RISK" | "BLOCKED" => Color::rgb(220, 38, 38),
                    _ => Color::rgb(100, 116, 139),
                };
                dl.commands.push(DrawCmd::FillRect {
                    rect: bar_rect,
                    color: if theme.high_contrast {
                        theme.primary
                    } else {
                        bar_color
                    },
                });
                dl.commands.push(DrawCmd::DrawText {
                    x: label_x,
                    y: row_y + (row_h - 8.0 * scale) * 0.5,
                    text: label.to_string(),
                    color: theme.text,
                    scale: 0.82 * scale,
                });
                dl.semantics.nodes.push(SemanticNode {
                    key: format!("{}_task_{idx}", node.key),
                    role: SemanticRole::ListItem,
                    name: label.to_string(),
                    value: Some(format!("{start_pct}%+{dur_pct}%:{status}")),
                    focusable: false,
                    focused: false,
                    enabled: true,
                    bounds: bar_rect,
                    action_id: None,
                });
            }
            total_h
        }
        UiNodeKind::SparkBar { title, bars } => {
            let header_h = (28.0 * scale).max(26.0);
            let chart_h = (64.0 * scale).max(52.0);
            let label_h = (20.0 * scale).max(18.0);
            let total_h = header_h + chart_h + label_h + 12.0;
            let rect = Rect {
                x: avail.x,
                y: avail.y,
                w: avail.w,
                h: total_h,
            };
            dl.commands.push(DrawCmd::FillRect {
                rect,
                color: theme.surface,
            });
            dl.commands.push(DrawCmd::StrokeRect {
                rect,
                color: theme.border,
                thickness: 1.0,
            });
            dl.commands.push(DrawCmd::DrawText {
                x: rect.x + 10.0,
                y: rect.y + (header_h - 8.0 * scale) * 0.5,
                text: title.clone(),
                color: theme.primary,
                scale: 0.9 * scale,
            });
            dl.semantics.nodes.push(SemanticNode {
                key: node.key.clone(),
                role: SemanticRole::List,
                name: title.clone(),
                value: Some(format!("{} bars", bars.len())),
                focusable: false,
                focused: false,
                enabled: true,
                bounds: rect,
                action_id: None,
            });
            let n = bars.len().clamp(1, 12);
            let inner_x = rect.x + 10.0;
            let inner_w = (rect.w - 20.0).max(40.0);
            let gap = 6.0;
            let col_w = ((inner_w - gap * (n.saturating_sub(1) as f32)) / (n as f32)).max(10.0);
            let chart_top = rect.y + header_h + 4.0;
            for (idx, raw) in bars.iter().take(12).enumerate() {
                let mut parts = raw.split('|');
                let label = parts.next().unwrap_or(raw).trim();
                let pct: u32 = parts
                    .next()
                    .and_then(|s| s.trim().parse::<u32>().ok())
                    .unwrap_or(0)
                    .min(100);
                let tone = parts.next().unwrap_or("info").trim();
                let vis_idx = if theme.direction == TextDirection::Rtl {
                    n - 1 - idx
                } else {
                    idx
                };
                let col_x = inner_x + (vis_idx as f32) * (col_w + gap);
                let track_rect = Rect {
                    x: col_x,
                    y: chart_top,
                    w: col_w,
                    h: chart_h,
                };
                dl.commands.push(DrawCmd::FillRect {
                    rect: track_rect,
                    color: theme.bg,
                });
                dl.commands.push(DrawCmd::StrokeRect {
                    rect: track_rect,
                    color: theme.border,
                    thickness: 1.0,
                });
                let fill_h = (chart_h * (pct as f32 / 100.0)).max(2.0);
                let fill_rect = Rect {
                    x: col_x + 1.0,
                    y: chart_top + chart_h - fill_h,
                    w: (col_w - 2.0).max(4.0),
                    h: fill_h,
                };
                let bar_color = match tone {
                    "ok" | "OK" | "done" | "DONE" => Color::rgb(22, 163, 74),
                    "warn" | "WARN" => Color::rgb(217, 119, 6),
                    "crit" | "CRIT" | "err" | "ERR" => Color::rgb(220, 38, 38),
                    _ => Color::rgb(37, 99, 235),
                };
                dl.commands.push(DrawCmd::FillRect {
                    rect: fill_rect,
                    color: if theme.high_contrast {
                        theme.primary
                    } else {
                        bar_color
                    },
                });
                dl.commands.push(DrawCmd::DrawText {
                    x: col_x + 2.0,
                    y: chart_top + chart_h + 4.0,
                    text: label.to_string(),
                    color: theme.text,
                    scale: 0.78 * scale,
                });
                dl.semantics.nodes.push(SemanticNode {
                    key: format!("{}_bar_{idx}", node.key),
                    role: SemanticRole::ListItem,
                    name: label.to_string(),
                    value: Some(format!("{pct}%:{tone}")),
                    focusable: false,
                    focused: false,
                    enabled: true,
                    bounds: track_rect,
                    action_id: None,
                });
            }
            total_h
        }
        UiNodeKind::MatrixGrid { title, cells } => {
            let header_h = (28.0 * scale).max(26.0);
            let cell_h = (48.0 * scale).max(42.0);
            let gap = 6.0f32;
            let cols = 4usize;
            let shown = cells.len().clamp(1, 16);
            let rows = shown.div_ceil(cols);
            let total_h =
                header_h + (rows as f32) * cell_h + (rows.saturating_sub(1) as f32) * gap + 12.0;
            let rect = Rect {
                x: avail.x,
                y: avail.y,
                w: avail.w,
                h: total_h,
            };
            dl.commands.push(DrawCmd::FillRect {
                rect,
                color: theme.surface,
            });
            dl.commands.push(DrawCmd::StrokeRect {
                rect,
                color: theme.border,
                thickness: 1.0,
            });
            dl.commands.push(DrawCmd::DrawText {
                x: rect.x + 10.0,
                y: rect.y + (header_h - 8.0 * scale) * 0.5,
                text: format!("{title} ({} cells)", cells.len()),
                color: theme.primary,
                scale: 0.9 * scale,
            });
            dl.semantics.nodes.push(SemanticNode {
                key: node.key.clone(),
                role: SemanticRole::List,
                name: title.clone(),
                value: Some(format!("{} cells", cells.len())),
                focusable: false,
                focused: false,
                enabled: true,
                bounds: rect,
                action_id: None,
            });
            let cell_w = ((rect.w - 20.0 - gap * ((cols - 1) as f32)) / (cols as f32)).max(36.0);
            for (idx, raw) in cells.iter().take(16).enumerate() {
                let mut parts = raw.splitn(3, '|');
                let lbl = parts.next().unwrap_or("").trim();
                let val = parts.next().unwrap_or("").trim();
                let tone = parts.next().unwrap_or("info").trim().to_ascii_lowercase();
                let row_idx = idx / cols;
                let col_idx = idx % cols;
                let vis_col = if theme.direction == TextDirection::Rtl {
                    cols - 1 - col_idx
                } else {
                    col_idx
                };
                let cx = rect.x + 10.0 + (vis_col as f32) * (cell_w + gap);
                let cy = rect.y + header_h + 4.0 + (row_idx as f32) * (cell_h + gap);
                let cell_rect = Rect {
                    x: cx,
                    y: cy,
                    w: cell_w,
                    h: cell_h,
                };
                let tone_color = if theme.high_contrast {
                    theme.primary
                } else {
                    match tone.as_str() {
                        "ok" => Color::rgb(22, 163, 74),
                        "warn" => Color::rgb(217, 119, 6),
                        "crit" => Color::rgb(220, 38, 38),
                        _ => Color::rgb(14, 165, 233),
                    }
                };
                dl.commands.push(DrawCmd::FillRect {
                    rect: cell_rect,
                    color: theme.bg,
                });
                dl.commands.push(DrawCmd::StrokeRect {
                    rect: cell_rect,
                    color: theme.border,
                    thickness: 1.0,
                });
                dl.commands.push(DrawCmd::FillRect {
                    rect: Rect {
                        x: cell_rect.x,
                        y: cell_rect.y,
                        w: cell_rect.w,
                        h: 4.0,
                    },
                    color: tone_color,
                });
                dl.commands.push(DrawCmd::DrawText {
                    x: cell_rect.x + 8.0,
                    y: cell_rect.y + 10.0,
                    text: lbl.to_string(),
                    color: theme.muted_text,
                    scale: 0.76 * scale,
                });
                dl.commands.push(DrawCmd::DrawText {
                    x: cell_rect.x + 8.0,
                    y: cell_rect.y + 25.0 * scale,
                    text: val.to_string(),
                    color: theme.text,
                    scale: 0.92 * scale,
                });
                dl.semantics.nodes.push(SemanticNode {
                    key: format!("{}_mx_{idx}", node.key),
                    role: SemanticRole::ListItem,
                    name: lbl.to_string(),
                    value: Some(format!("{val}:{tone}")),
                    focusable: false,
                    focused: false,
                    enabled: true,
                    bounds: cell_rect,
                    action_id: None,
                });
            }
            total_h
        }
        UiNodeKind::RangeBar { title, ranges } => {
            let header_h = (28.0 * scale).max(26.0);
            let row_h = (26.0 * scale).max(24.0);
            let visible = ranges.len().min(24);
            let total_h = header_h + (visible.max(1) as f32) * row_h + 10.0;
            let rect = Rect {
                x: avail.x,
                y: avail.y,
                w: avail.w,
                h: total_h,
            };
            dl.commands.push(DrawCmd::FillRect {
                rect,
                color: theme.surface,
            });
            dl.commands.push(DrawCmd::StrokeRect {
                rect,
                color: theme.border,
                thickness: 1.0,
            });
            dl.commands.push(DrawCmd::DrawText {
                x: rect.x + 10.0,
                y: rect.y + (header_h - 8.0 * scale) * 0.5,
                text: format!("{title} ({} ranges)", ranges.len()),
                color: theme.primary,
                scale: 0.9 * scale,
            });
            dl.semantics.nodes.push(SemanticNode {
                key: node.key.clone(),
                role: SemanticRole::List,
                name: title.clone(),
                value: Some(format!("{} ranges", ranges.len())),
                focusable: false,
                focused: false,
                enabled: true,
                bounds: rect,
                action_id: None,
            });
            let inner_x = rect.x + 8.0;
            let inner_w = (rect.w - 16.0).max(100.0);
            let label_w = (inner_w * 0.28).clamp(72.0, 180.0);
            let value_w = (58.0 * scale).clamp(48.0, 96.0);
            let gap = 8.0f32;
            let track_w = (inner_w - label_w - value_w - 2.0 * gap).max(40.0);
            for (idx, raw) in ranges.iter().take(24).enumerate() {
                let mut parts = raw.splitn(3, ':');
                let label = parts.next().unwrap_or(raw).trim();
                let lo_raw = parts
                    .next()
                    .and_then(|s| s.trim().parse::<i64>().ok())
                    .unwrap_or(0);
                let hi_raw = parts
                    .next()
                    .and_then(|s| s.trim().parse::<i64>().ok())
                    .unwrap_or(100);
                let lo = lo_raw.min(hi_raw).clamp(0, 100);
                let hi = lo_raw.max(hi_raw).clamp(0, 100);
                let span_pct = (hi - lo) as f32;
                let row_y = rect.y + header_h + (idx as f32) * row_h + 2.0;
                let (label_x, track_x, value_x) = if theme.direction == TextDirection::Rtl {
                    (
                        inner_x + value_w + gap + track_w + gap,
                        inner_x + value_w + gap,
                        inner_x,
                    )
                } else {
                    (
                        inner_x,
                        inner_x + label_w + gap,
                        inner_x + label_w + gap + track_w + gap,
                    )
                };
                let track_rect = Rect {
                    x: track_x,
                    y: row_y + 4.0,
                    w: track_w,
                    h: (row_h - 10.0).max(10.0),
                };
                dl.commands.push(DrawCmd::FillRect {
                    rect: track_rect,
                    color: theme.bg,
                });
                dl.commands.push(DrawCmd::StrokeRect {
                    rect: track_rect,
                    color: theme.border,
                    thickness: 1.0,
                });
                let bar_w = ((span_pct / 100.0) * track_w).clamp(6.0, track_w);
                let bar_x = if theme.direction == TextDirection::Rtl {
                    let right_edge = track_x + track_w - (lo as f32 / 100.0) * track_w;
                    (right_edge - bar_w).max(track_x)
                } else {
                    let left_edge = track_x + (lo as f32 / 100.0) * track_w;
                    left_edge.min(track_x + track_w - bar_w)
                };
                let bar_rect = Rect {
                    x: bar_x,
                    y: track_rect.y + 1.0,
                    w: bar_w,
                    h: (track_rect.h - 2.0).max(6.0),
                };
                let bar_color = if !theme.high_contrast && hi >= 85 {
                    Color::rgb(217, 119, 6)
                } else {
                    theme.primary
                };
                dl.commands.push(DrawCmd::FillRect {
                    rect: bar_rect,
                    color: bar_color,
                });
                dl.commands.push(DrawCmd::DrawText {
                    x: label_x,
                    y: row_y + (row_h - 8.0 * scale) * 0.5,
                    text: label.to_string(),
                    color: theme.text,
                    scale: 0.82 * scale,
                });
                dl.commands.push(DrawCmd::DrawText {
                    x: value_x,
                    y: row_y + (row_h - 8.0 * scale) * 0.5,
                    text: format!("{lo}..{hi}"),
                    color: theme.muted_text,
                    scale: 0.78 * scale,
                });
                dl.semantics.nodes.push(SemanticNode {
                    key: format!("{}_rb_{idx}", node.key),
                    role: SemanticRole::ListItem,
                    name: label.to_string(),
                    value: Some(format!("{lo}..{hi}")),
                    focusable: false,
                    focused: false,
                    enabled: true,
                    bounds: bar_rect,
                    action_id: None,
                });
            }
            total_h
        }
        UiNodeKind::Candlestick { title, candles } => {
            let header_h = (28.0 * scale).max(26.0);
            let chart_h = (110.0 * scale).max(90.0);
            let label_h = (20.0 * scale).max(18.0);
            let total_h = header_h + chart_h + label_h + 12.0;
            let rect = Rect {
                x: avail.x,
                y: avail.y,
                w: avail.w,
                h: total_h,
            };
            dl.commands.push(DrawCmd::FillRect {
                rect,
                color: theme.surface,
            });
            dl.commands.push(DrawCmd::StrokeRect {
                rect,
                color: theme.border,
                thickness: 1.0,
            });
            dl.commands.push(DrawCmd::DrawText {
                x: rect.x + 10.0,
                y: rect.y + (header_h - 8.0 * scale) * 0.5,
                text: format!("{title} ({} candles)", candles.len()),
                color: theme.primary,
                scale: 0.9 * scale,
            });
            dl.semantics.nodes.push(SemanticNode {
                key: node.key.clone(),
                role: SemanticRole::List,
                name: title.clone(),
                value: Some(format!("{} candles", candles.len())),
                focusable: false,
                focused: false,
                enabled: true,
                bounds: rect,
                action_id: None,
            });
            let plot_x = rect.x + 10.0;
            let plot_y = rect.y + header_h + 2.0;
            let plot_w = (rect.w - 20.0).max(40.0);
            let plot_h = (chart_h - 4.0).max(40.0);
            let plot_rect = Rect {
                x: plot_x,
                y: plot_y,
                w: plot_w,
                h: plot_h,
            };
            dl.commands.push(DrawCmd::FillRect {
                rect: plot_rect,
                color: theme.bg,
            });
            dl.commands.push(DrawCmd::StrokeRect {
                rect: plot_rect,
                color: theme.border,
                thickness: 1.0,
            });
            let parsed: Vec<(&str, f64, f64, f64, f64)> = candles
                .iter()
                .take(16)
                .map(|raw| {
                    let mut parts = raw.splitn(5, '|');
                    let label = parts.next().unwrap_or(raw).trim();
                    let open = parts
                        .next()
                        .and_then(|s| s.trim().parse::<f64>().ok())
                        .unwrap_or(0.0);
                    let high_raw = parts
                        .next()
                        .and_then(|s| s.trim().parse::<f64>().ok())
                        .unwrap_or(open);
                    let low_raw = parts
                        .next()
                        .and_then(|s| s.trim().parse::<f64>().ok())
                        .unwrap_or(open);
                    let close = parts
                        .next()
                        .and_then(|s| s.trim().parse::<f64>().ok())
                        .unwrap_or(open);
                    let high = high_raw.max(low_raw).max(open).max(close);
                    let low = low_raw.min(high_raw).min(open).min(close);
                    (label, open, high, low, close)
                })
                .collect();
            let n = parsed.len();
            if n > 0 {
                let min_p = parsed.iter().map(|c| c.3).fold(f64::INFINITY, f64::min);
                let max_p = parsed.iter().map(|c| c.2).fold(f64::NEG_INFINITY, f64::max);
                let span = (max_p - min_p).max(1.0);
                let slot_gap = 6.0f32;
                let slot_w = ((plot_w - 8.0 - slot_gap * (n.saturating_sub(1) as f32))
                    / (n as f32))
                    .max(8.0);
                let pad_v = 6.0f32;
                let inner_h = (plot_h - 2.0 * pad_v).max(10.0);
                let price_to_y = |p: f64| -> f32 {
                    let norm = ((p - min_p) / span).clamp(0.0, 1.0) as f32;
                    plot_y + pad_v + inner_h * (1.0 - norm)
                };
                for (idx, &(label, open, high, low, close)) in parsed.iter().enumerate() {
                    let vis_idx = if theme.direction == TextDirection::Rtl {
                        n - 1 - idx
                    } else {
                        idx
                    };
                    let slot_x = plot_x + 4.0 + (vis_idx as f32) * (slot_w + slot_gap);
                    let center_x = slot_x + slot_w * 0.5;
                    let bullish = close >= open;
                    let col = if theme.high_contrast {
                        if bullish {
                            theme.text
                        } else {
                            theme.muted_text
                        }
                    } else if bullish {
                        Color::rgb(22, 163, 74)
                    } else {
                        Color::rgb(220, 38, 38)
                    };
                    let wick_top = price_to_y(high);
                    let wick_bot = price_to_y(low);
                    let wick_h = (wick_bot - wick_top).max(2.0);
                    let wick_rect = Rect {
                        x: center_x - 1.0,
                        y: wick_top,
                        w: 2.0,
                        h: wick_h,
                    };
                    dl.commands.push(DrawCmd::FillRect {
                        rect: wick_rect,
                        color: col,
                    });
                    let body_top = price_to_y(open.max(close));
                    let body_bot = price_to_y(open.min(close));
                    let body_h = (body_bot - body_top).max(4.0);
                    let body_w = (slot_w * 0.65).clamp(6.0, 36.0);
                    let body_rect = Rect {
                        x: center_x - body_w * 0.5,
                        y: body_top,
                        w: body_w,
                        h: body_h,
                    };
                    dl.commands.push(DrawCmd::FillRect {
                        rect: body_rect,
                        color: col,
                    });
                    dl.commands.push(DrawCmd::DrawText {
                        x: slot_x + 2.0,
                        y: plot_y + plot_h + 6.0,
                        text: label.to_string(),
                        color: theme.muted_text,
                        scale: 0.74 * scale,
                    });
                    let slot_rect = Rect {
                        x: slot_x,
                        y: plot_y,
                        w: slot_w,
                        h: plot_h,
                    };
                    let trend = if bullish { "bull" } else { "bear" };
                    dl.semantics.nodes.push(SemanticNode {
                        key: format!("{}_cdl_{idx}", node.key),
                        role: SemanticRole::ListItem,
                        name: label.to_string(),
                        value: Some(format!("O={open} H={high} L={low} C={close}:{trend}")),
                        focusable: false,
                        focused: false,
                        enabled: true,
                        bounds: slot_rect,
                        action_id: None,
                    });
                }
            }
            total_h
        }
        UiNodeKind::MeterBar { title, meters } => {
            let header_h = (28.0 * scale).max(26.0);
            let row_h = (26.0 * scale).max(24.0);
            let visible = meters.len().min(24);
            let total_h = header_h + (visible.max(1) as f32) * row_h + 10.0;
            let rect = Rect {
                x: avail.x,
                y: avail.y,
                w: avail.w,
                h: total_h,
            };
            dl.commands.push(DrawCmd::FillRect {
                rect,
                color: theme.surface,
            });
            dl.commands.push(DrawCmd::StrokeRect {
                rect,
                color: theme.border,
                thickness: 1.0,
            });
            dl.commands.push(DrawCmd::DrawText {
                x: rect.x + 10.0,
                y: rect.y + (header_h - 8.0 * scale) * 0.5,
                text: format!("{title} ({} meters)", meters.len()),
                color: theme.primary,
                scale: 0.9 * scale,
            });
            dl.semantics.nodes.push(SemanticNode {
                key: node.key.clone(),
                role: SemanticRole::List,
                name: title.clone(),
                value: Some(format!("{} meters", meters.len())),
                focusable: false,
                focused: false,
                enabled: true,
                bounds: rect,
                action_id: None,
            });
            let inner_x = rect.x + 8.0;
            let inner_w = (rect.w - 16.0).max(100.0);
            let label_w = (inner_w * 0.28).clamp(72.0, 180.0);
            let value_w = (68.0 * scale).clamp(52.0, 110.0);
            let gap = 8.0f32;
            let track_w = (inner_w - label_w - value_w - 2.0 * gap).max(40.0);
            for (idx, raw) in meters.iter().take(24).enumerate() {
                let mut parts = raw.splitn(4, '|');
                let label = parts.next().unwrap_or(raw).trim();
                let val_raw = parts.next().map(str::trim).unwrap_or("0");
                let max_raw = parts.next().map(str::trim).unwrap_or("100");
                let tone_raw = parts.next().map(str::trim).unwrap_or("info");
                let val = val_raw.parse::<f64>().unwrap_or(0.0).max(0.0);
                let max_v = max_raw.parse::<f64>().unwrap_or(100.0).max(1.0);
                let ratio = (val / max_v).clamp(0.0, 1.0) as f32;
                let pct = (ratio * 100.0).round() as i64;
                let tone = tone_raw.to_ascii_lowercase();
                let row_y = rect.y + header_h + (idx as f32) * row_h + 2.0;
                let (label_x, track_x, value_x) = if theme.direction == TextDirection::Rtl {
                    (
                        inner_x + value_w + gap + track_w + gap,
                        inner_x + value_w + gap,
                        inner_x,
                    )
                } else {
                    (
                        inner_x,
                        inner_x + label_w + gap,
                        inner_x + label_w + gap + track_w + gap,
                    )
                };
                let track_rect = Rect {
                    x: track_x,
                    y: row_y + 4.0,
                    w: track_w,
                    h: (row_h - 10.0).max(10.0),
                };
                dl.commands.push(DrawCmd::FillRect {
                    rect: track_rect,
                    color: theme.bg,
                });
                dl.commands.push(DrawCmd::StrokeRect {
                    rect: track_rect,
                    color: theme.border,
                    thickness: 1.0,
                });
                let fill_w = (ratio * track_w).clamp(0.0, track_w);
                if fill_w > 0.5 {
                    let fill_x = if theme.direction == TextDirection::Rtl {
                        track_x + track_w - fill_w
                    } else {
                        track_x
                    };
                    let fill_color = if theme.high_contrast {
                        theme.primary
                    } else {
                        match tone.as_str() {
                            "ok" | "good" | "pass" => Color::rgb(22, 163, 74),
                            "warn" | "warning" => Color::rgb(217, 119, 6),
                            "crit" | "err" | "error" => Color::rgb(220, 38, 38),
                            _ => theme.primary,
                        }
                    };
                    dl.commands.push(DrawCmd::FillRect {
                        rect: Rect {
                            x: fill_x,
                            y: track_rect.y + 1.0,
                            w: fill_w,
                            h: (track_rect.h - 2.0).max(6.0),
                        },
                        color: fill_color,
                    });
                }
                dl.commands.push(DrawCmd::DrawText {
                    x: label_x,
                    y: row_y + (row_h - 8.0 * scale) * 0.5,
                    text: label.to_string(),
                    color: theme.text,
                    scale: 0.82 * scale,
                });
                dl.commands.push(DrawCmd::DrawText {
                    x: value_x,
                    y: row_y + (row_h - 8.0 * scale) * 0.5,
                    text: format!("{val_raw}/{max_raw}"),
                    color: theme.muted_text,
                    scale: 0.78 * scale,
                });
                let item_bounds = Rect {
                    x: label_x,
                    y: row_y,
                    w: label_w,
                    h: row_h,
                };
                dl.semantics.nodes.push(SemanticNode {
                    key: format!("{}_mtr_{idx}", node.key),
                    role: SemanticRole::ListItem,
                    name: label.to_string(),
                    value: Some(format!("{val_raw}/{max_raw} ({pct}%):{tone}")),
                    focusable: false,
                    focused: false,
                    enabled: true,
                    bounds: item_bounds,
                    action_id: None,
                });
            }
            total_h
        }
        UiNodeKind::DonutChart { title, slices } => {
            let header_h = (28.0 * scale).max(26.0);
            let ring_h = (28.0 * scale).max(24.0);
            let row_h = (24.0 * scale).max(22.0);
            let visible = slices.len().min(16);
            let total_h = header_h + ring_h + (visible.max(1) as f32) * row_h + 16.0;
            let rect = Rect {
                x: avail.x,
                y: avail.y,
                w: avail.w,
                h: total_h,
            };
            dl.commands.push(DrawCmd::FillRect {
                rect,
                color: theme.surface,
            });
            dl.commands.push(DrawCmd::StrokeRect {
                rect,
                color: theme.border,
                thickness: 1.0,
            });
            dl.commands.push(DrawCmd::DrawText {
                x: rect.x + 10.0,
                y: rect.y + (header_h - 8.0 * scale) * 0.5,
                text: format!("{title} ({} slices)", slices.len()),
                color: theme.primary,
                scale: 0.9 * scale,
            });
            dl.semantics.nodes.push(SemanticNode {
                key: node.key.clone(),
                role: SemanticRole::List,
                name: title.clone(),
                value: Some(format!("{} slices", slices.len())),
                focusable: false,
                focused: false,
                enabled: true,
                bounds: rect,
                action_id: None,
            });
            let inner_x = rect.x + 10.0;
            let inner_w = (rect.w - 20.0).max(80.0);
            let ring_y = rect.y + header_h + 2.0;
            let track_rect = Rect {
                x: inner_x,
                y: ring_y,
                w: inner_w,
                h: ring_h,
            };
            dl.commands.push(DrawCmd::FillRect {
                rect: track_rect,
                color: theme.bg,
            });
            dl.commands.push(DrawCmd::StrokeRect {
                rect: track_rect,
                color: theme.border,
                thickness: 1.0,
            });
            let parsed: Vec<(&str, &str, f64, String)> = slices
                .iter()
                .take(16)
                .map(|raw| {
                    let mut parts = raw.splitn(3, '|');
                    let label = parts.next().unwrap_or(raw).trim();
                    let val_raw = parts.next().map(str::trim).unwrap_or("0");
                    let tone_raw = parts.next().map(str::trim).unwrap_or("info");
                    let val = val_raw.parse::<f64>().unwrap_or(0.0).max(0.0);
                    let tone = tone_raw.to_ascii_lowercase();
                    (label, val_raw, val, tone)
                })
                .collect();
            let raw_sum: f64 = parsed.iter().map(|(_, _, v, _)| *v).sum();
            let has_pos = raw_sum > 0.0;
            let denom = if has_pos { raw_sum } else { 1.0 };
            let slice_color = |tone: &str| -> Color {
                if theme.high_contrast {
                    theme.primary
                } else {
                    match tone {
                        "ok" | "good" | "pass" => Color::rgb(22, 163, 74),
                        "warn" | "warning" => Color::rgb(217, 119, 6),
                        "crit" | "err" | "error" => Color::rgb(220, 38, 38),
                        _ => theme.primary,
                    }
                }
            };
            let mut consumed = 0.0f32;
            let slice_count = parsed.len();
            let legend_y = ring_y + ring_h + 8.0;
            let swatch_sz = 12.0f32;
            let val_w = (96.0 * scale).clamp(72.0, 140.0);
            let gap = 8.0f32;
            let label_w = (inner_w - swatch_sz - val_w - 2.0 * gap).max(40.0);
            for (idx, (label, val_raw, val, tone)) in parsed.iter().enumerate() {
                let col = slice_color(tone.as_str());
                let ratio = if has_pos {
                    (*val / denom).clamp(0.0, 1.0)
                } else {
                    0.0
                };
                let pct = (ratio * 100.0).round() as i64;
                if has_pos && *val > 0.0 {
                    let rem = (inner_w - consumed).max(0.0);
                    let seg_w = if idx + 1 == slice_count {
                        rem
                    } else {
                        ((ratio as f32) * inner_w).clamp(0.0, rem)
                    };
                    if seg_w > 0.5 {
                        let seg_x = if theme.direction == TextDirection::Rtl {
                            inner_x + inner_w - consumed - seg_w
                        } else {
                            inner_x + consumed
                        };
                        dl.commands.push(DrawCmd::FillRect {
                            rect: Rect {
                                x: seg_x,
                                y: ring_y + 2.0,
                                w: seg_w,
                                h: (ring_h - 4.0).max(8.0),
                            },
                            color: col,
                        });
                        consumed += seg_w;
                    }
                }
                let row_y = legend_y + (idx as f32) * row_h;
                let (swatch_x, label_x, val_x) = if theme.direction == TextDirection::Rtl {
                    (
                        inner_x + inner_w - swatch_sz,
                        inner_x + val_w + gap,
                        inner_x,
                    )
                } else {
                    (
                        inner_x,
                        inner_x + swatch_sz + gap,
                        inner_x + swatch_sz + gap + label_w + gap,
                    )
                };
                dl.commands.push(DrawCmd::FillRect {
                    rect: Rect {
                        x: swatch_x,
                        y: row_y + (row_h - swatch_sz) * 0.5,
                        w: swatch_sz,
                        h: swatch_sz,
                    },
                    color: col,
                });
                dl.commands.push(DrawCmd::DrawText {
                    x: label_x,
                    y: row_y + (row_h - 8.0 * scale) * 0.5,
                    text: (*label).to_string(),
                    color: theme.text,
                    scale: 0.82 * scale,
                });
                dl.commands.push(DrawCmd::DrawText {
                    x: val_x,
                    y: row_y + (row_h - 8.0 * scale) * 0.5,
                    text: format!("{val_raw} ({pct}%)"),
                    color: theme.muted_text,
                    scale: 0.78 * scale,
                });
                let item_bounds = Rect {
                    x: label_x,
                    y: row_y,
                    w: label_w,
                    h: row_h,
                };
                dl.semantics.nodes.push(SemanticNode {
                    key: format!("{}_dnt_{idx}", node.key),
                    role: SemanticRole::ListItem,
                    name: (*label).to_string(),
                    value: Some(format!("{val_raw} ({pct}%):{tone}")),
                    focusable: false,
                    focused: false,
                    enabled: true,
                    bounds: item_bounds,
                    action_id: None,
                });
            }
            total_h
        }
        _ => 0.0,
    }
}

#[inline(never)]
pub(super) fn render_interactive_widget(
    node: &UiNode,
    avail: Rect,
    theme: &Theme,
    focused_key: Option<&str>,
    dl: &mut DisplayList,
    scale: f32,
) -> f32 {
    match &node.kind {
        UiNodeKind::TagGroup {
            label,
            tags,
            active_idx,
            action_prefix,
        } => {
            let h = (56.0 * scale).max(50.0);
            let rect = Rect {
                x: avail.x,
                y: avail.y,
                w: avail.w,
                h,
            };
            dl.commands.push(DrawCmd::FillRect {
                rect,
                color: theme.surface,
            });
            dl.commands.push(DrawCmd::StrokeRect {
                rect,
                color: theme.border,
                thickness: 1.0,
            });
            dl.commands.push(DrawCmd::DrawText {
                x: rect.x + 10.0,
                y: rect.y + 6.0,
                text: label.clone(),
                color: theme.muted_text,
                scale: 0.8 * scale,
            });
            let active_name = tags.get(*active_idx).cloned().unwrap_or_default();
            dl.semantics.nodes.push(SemanticNode {
                key: node.key.clone(),
                role: SemanticRole::List,
                name: label.clone(),
                value: Some(active_name),
                focusable: false,
                focused: false,
                enabled: true,
                bounds: rect,
                action_id: None,
            });
            let n = tags.len().min(16);
            if n > 0 {
                let pad_x = 10.0;
                let gap = 6.0;
                let pill_y = rect.y + 22.0 * scale;
                let pill_h = (h - 22.0 * scale - 6.0).max(22.0);
                let inner_w = (rect.w - 2.0 * pad_x - gap * ((n - 1) as f32)).max(24.0);
                let pill_w = (inner_w / (n as f32)).max(20.0);
                for (i, tag) in tags.iter().take(n).enumerate() {
                    let visual_idx = if theme.direction == TextDirection::Rtl {
                        n - 1 - i
                    } else {
                        i
                    };
                    let px = rect.x + pad_x + (visual_idx as f32) * (pill_w + gap);
                    let pill_rect = Rect {
                        x: px,
                        y: pill_y,
                        w: pill_w,
                        h: pill_h,
                    };
                    let tag_key = format!("{}_tag_{i}", node.key);
                    let is_active = i == *active_idx;
                    let is_focused = focused_key == Some(tag_key.as_str());
                    let act = format!("{action_prefix}{i}");
                    let fill = if is_active { theme.primary } else { theme.bg };
                    let text_col = if is_active && theme.high_contrast {
                        Color::rgb(0, 0, 0)
                    } else {
                        theme.text
                    };
                    dl.commands.push(DrawCmd::FillRect {
                        rect: pill_rect,
                        color: fill,
                    });
                    dl.commands.push(DrawCmd::StrokeRect {
                        rect: pill_rect,
                        color: if is_focused {
                            theme.focus_ring
                        } else {
                            theme.border
                        },
                        thickness: if is_focused { 2.0 } else { 1.0 },
                    });
                    dl.commands.push(DrawCmd::DrawText {
                        x: pill_rect.x + 8.0,
                        y: pill_rect.y + 5.0,
                        text: tag.clone(),
                        color: text_col,
                        scale: 0.85 * scale,
                    });
                    dl.hit_regions.push(HitRegion {
                        key: tag_key.clone(),
                        rect: pill_rect,
                        action_id: Some(act.clone()),
                        input_id: None,
                        focusable: true,
                    });
                    dl.semantics.nodes.push(SemanticNode {
                        key: tag_key,
                        role: SemanticRole::ToggleButton,
                        name: tag.clone(),
                        value: Some(if is_active { "true" } else { "false" }.to_string()),
                        focusable: true,
                        focused: is_focused,
                        enabled: true,
                        bounds: pill_rect,
                        action_id: Some(act),
                    });
                }
            }
            h
        }
        UiNodeKind::CommandPalette {
            title,
            items,
            selected,
            action_prefix,
        } => {
            let header_h = (30.0 * scale).max(26.0);
            let row_h = (28.0 * scale).max(24.0);
            let shown = items.len().clamp(1, 24);
            let total_h = header_h + (shown as f32) * row_h + 8.0;
            let rect = Rect {
                x: avail.x,
                y: avail.y,
                w: avail.w,
                h: total_h,
            };
            dl.commands.push(DrawCmd::FillRect {
                rect,
                color: theme.surface,
            });
            dl.commands.push(DrawCmd::StrokeRect {
                rect,
                color: theme.primary,
                thickness: 1.5,
            });
            dl.commands.push(DrawCmd::DrawText {
                x: rect.x + 10.0,
                y: rect.y + (header_h - 8.0 * scale) * 0.5,
                text: format!("> {title}"),
                color: theme.primary,
                scale: 0.92 * scale,
            });
            let sel = if items.is_empty() {
                0
            } else {
                (*selected).min(items.len() - 1)
            };
            dl.semantics.nodes.push(SemanticNode {
                key: node.key.clone(),
                role: SemanticRole::List,
                name: title.clone(),
                value: Some(sel.to_string()),
                focusable: false,
                focused: false,
                enabled: true,
                bounds: rect,
                action_id: None,
            });
            let bar_w = 4.0f32;
            for (idx, raw) in items.iter().take(24).enumerate() {
                let (label, shortcut) = match raw.split_once('|') {
                    Some((l, s)) => (l.trim(), Some(s.trim())),
                    None => (raw.trim(), None),
                };
                let item_key = format!("{}_cmd_{idx}", node.key);
                let act = format!("{action_prefix}{idx}");
                let is_sel = idx == sel;
                let is_focused = focused_key == Some(item_key.as_str());
                let row_y = rect.y + header_h + (idx as f32) * row_h + 2.0;
                let row_rect = Rect {
                    x: rect.x + 6.0,
                    y: row_y,
                    w: (rect.w - 12.0).max(20.0),
                    h: (row_h - 2.0).max(18.0),
                };
                dl.commands.push(DrawCmd::FillRect {
                    rect: row_rect,
                    color: if is_sel { theme.primary } else { theme.bg },
                });
                if is_focused || is_sel {
                    dl.commands.push(DrawCmd::StrokeRect {
                        rect: row_rect,
                        color: if is_focused {
                            theme.focus_ring
                        } else {
                            theme.primary
                        },
                        thickness: if is_focused { 2.5 } else { 1.0 },
                    });
                }
                let (bar_x, label_x, shortcut_x) = if theme.direction == TextDirection::Rtl {
                    (
                        row_rect.x + row_rect.w - bar_w - 2.0,
                        (row_rect.x + row_rect.w - 120.0).max(row_rect.x + 60.0),
                        row_rect.x + 8.0,
                    )
                } else {
                    (
                        row_rect.x + 2.0,
                        row_rect.x + 12.0,
                        (row_rect.x + row_rect.w - 72.0).max(row_rect.x + 100.0),
                    )
                };
                dl.commands.push(DrawCmd::FillRect {
                    rect: Rect {
                        x: bar_x,
                        y: row_rect.y + 1.0,
                        w: bar_w,
                        h: (row_rect.h - 2.0).max(10.0),
                    },
                    color: if is_sel {
                        Color::rgb(56, 189, 248)
                    } else {
                        theme.border
                    },
                });
                let fg = if is_sel && theme.high_contrast {
                    Color::rgb(0, 0, 0)
                } else {
                    theme.text
                };
                dl.commands.push(DrawCmd::DrawText {
                    x: label_x,
                    y: row_rect.y + (row_rect.h - 8.0 * scale) * 0.5,
                    text: label.to_string(),
                    color: fg,
                    scale: 0.86 * scale,
                });
                if let Some(sc) = shortcut {
                    dl.commands.push(DrawCmd::DrawText {
                        x: shortcut_x,
                        y: row_rect.y + (row_rect.h - 8.0 * scale) * 0.5,
                        text: format!("[{sc}]"),
                        color: if is_sel { fg } else { theme.muted_text },
                        scale: 0.78 * scale,
                    });
                }
                dl.hit_regions.push(HitRegion {
                    key: item_key.clone(),
                    rect: row_rect,
                    action_id: Some(act.clone()),
                    input_id: None,
                    focusable: true,
                });
                dl.semantics.nodes.push(SemanticNode {
                    key: item_key,
                    role: SemanticRole::ListItem,
                    name: label.to_string(),
                    value: Some(if is_sel { "selected" } else { "unselected" }.to_string()),
                    focusable: true,
                    focused: is_focused,
                    enabled: true,
                    bounds: row_rect,
                    action_id: Some(act),
                });
            }
            total_h
        }
        UiNodeKind::AlertFeed {
            title,
            alerts,
            selected,
            action_prefix,
        } => {
            let header_h = (28.0 * scale).max(26.0);
            let row_h = (26.0 * scale).max(24.0);
            let shown = alerts.len().clamp(1, 24);
            let total_h = header_h + (shown as f32) * row_h + 8.0;
            let rect = Rect {
                x: avail.x,
                y: avail.y,
                w: avail.w,
                h: total_h,
            };
            dl.commands.push(DrawCmd::FillRect {
                rect,
                color: theme.surface,
            });
            dl.commands.push(DrawCmd::StrokeRect {
                rect,
                color: theme.border,
                thickness: 1.0,
            });
            dl.commands.push(DrawCmd::DrawText {
                x: rect.x + 10.0,
                y: rect.y + (header_h - 8.0 * scale) * 0.5,
                text: title.clone(),
                color: theme.primary,
                scale: 0.9 * scale,
            });
            let sel = if alerts.is_empty() {
                0
            } else {
                (*selected).min(alerts.len() - 1)
            };
            dl.semantics.nodes.push(SemanticNode {
                key: node.key.clone(),
                role: SemanticRole::List,
                name: title.clone(),
                value: Some(sel.to_string()),
                focusable: false,
                focused: false,
                enabled: true,
                bounds: rect,
                action_id: None,
            });
            let bar_w = 4.0f32;
            for (idx, raw) in alerts.iter().take(24).enumerate() {
                let (sev, msg) = match raw.split_once('|') {
                    Some((s, m)) => (s.trim(), m.trim()),
                    None => ("INFO", raw.trim()),
                };
                let item_key = format!("{}_alrt_{idx}", node.key);
                let act = format!("{action_prefix}{idx}");
                let is_sel = idx == sel;
                let is_focused = focused_key == Some(item_key.as_str());
                let row_y = rect.y + header_h + (idx as f32) * row_h + 2.0;
                let row_rect = Rect {
                    x: rect.x + 6.0,
                    y: row_y,
                    w: (rect.w - 12.0).max(20.0),
                    h: (row_h - 2.0).max(18.0),
                };
                let accent = match sev {
                    "CRIT" | "ERROR" => Color::rgb(220, 38, 38),
                    "WARN" => Color::rgb(217, 119, 6),
                    "OK" => Color::rgb(22, 163, 74),
                    _ => Color::rgb(37, 99, 235),
                };
                dl.commands.push(DrawCmd::FillRect {
                    rect: row_rect,
                    color: if is_sel { theme.primary } else { theme.bg },
                });
                if is_focused || is_sel {
                    dl.commands.push(DrawCmd::StrokeRect {
                        rect: row_rect,
                        color: if is_focused { theme.focus_ring } else { accent },
                        thickness: if is_focused { 2.5 } else { 1.2 },
                    });
                }
                let (bar_x, text_x) = if theme.direction == TextDirection::Rtl {
                    (row_rect.x + row_rect.w - bar_w - 2.0, row_rect.x + 8.0)
                } else {
                    (row_rect.x + 2.0, row_rect.x + 12.0)
                };
                dl.commands.push(DrawCmd::FillRect {
                    rect: Rect {
                        x: bar_x,
                        y: row_rect.y + 1.0,
                        w: bar_w,
                        h: (row_rect.h - 2.0).max(10.0),
                    },
                    color: if theme.high_contrast {
                        theme.text
                    } else {
                        accent
                    },
                });
                let fg = if is_sel && theme.high_contrast {
                    Color::rgb(0, 0, 0)
                } else {
                    theme.text
                };
                dl.commands.push(DrawCmd::DrawText {
                    x: text_x,
                    y: row_rect.y + (row_rect.h - 8.0 * scale) * 0.5,
                    text: format!("[{sev}] {msg}"),
                    color: fg,
                    scale: 0.84 * scale,
                });
                dl.hit_regions.push(HitRegion {
                    key: item_key.clone(),
                    rect: row_rect,
                    action_id: Some(act.clone()),
                    input_id: None,
                    focusable: true,
                });
                dl.semantics.nodes.push(SemanticNode {
                    key: item_key,
                    role: SemanticRole::ListItem,
                    name: msg.to_string(),
                    value: Some(format!(
                        "{sev}:{}",
                        if is_sel { "selected" } else { "unselected" }
                    )),
                    focusable: true,
                    focused: is_focused,
                    enabled: true,
                    bounds: row_rect,
                    action_id: Some(act),
                });
            }
            total_h
        }
        UiNodeKind::Checklist {
            title,
            items,
            selected,
            action_prefix,
        } => {
            let header_h = (28.0 * scale).max(26.0);
            let row_h = (26.0 * scale).max(24.0);
            let visible = items.len().min(24);
            let total_h = header_h + (visible.max(1) as f32) * row_h + 8.0;
            let rect = Rect {
                x: avail.x,
                y: avail.y,
                w: avail.w,
                h: total_h,
            };
            let sel = if items.is_empty() {
                0
            } else {
                (*selected).min(items.len() - 1)
            };
            fn parse_chk(raw: &str) -> (bool, &str) {
                let t = raw.trim();
                if let Some((tag, rest)) = t.split_once('|') {
                    let is_done = matches!(tag.trim(), "DONE" | "OK" | "1" | "X" | "x");
                    (is_done, rest.trim())
                } else if let Some(rest) = t.strip_prefix("[x] ").or_else(|| t.strip_prefix("[X] "))
                {
                    (true, rest.trim())
                } else if let Some(rest) = t.strip_prefix("[ ] ") {
                    (false, rest.trim())
                } else {
                    (false, t)
                }
            }
            let done_count = items.iter().filter(|s| parse_chk(s).0).count();
            dl.commands.push(DrawCmd::FillRect {
                rect,
                color: theme.surface,
            });
            dl.commands.push(DrawCmd::StrokeRect {
                rect,
                color: theme.border,
                thickness: 1.0,
            });
            dl.commands.push(DrawCmd::DrawText {
                x: rect.x + 10.0,
                y: rect.y + (header_h - 8.0 * scale) * 0.5,
                text: format!("{title} ({done_count}/{})", items.len()),
                color: theme.primary,
                scale: 0.9 * scale,
            });
            dl.semantics.nodes.push(SemanticNode {
                key: node.key.clone(),
                role: SemanticRole::List,
                name: title.clone(),
                value: Some(format!("{done_count}/{} sel={sel}", items.len())),
                focusable: false,
                focused: false,
                enabled: true,
                bounds: rect,
                action_id: None,
            });
            for (idx, raw) in items.iter().take(24).enumerate() {
                let (checked, label) = parse_chk(raw);
                let item_key = format!("{}_chk_{idx}", node.key);
                let act = format!("{action_prefix}{idx}");
                let is_sel = idx == sel;
                let is_focused = focused_key == Some(item_key.as_str());
                let row_y = rect.y + header_h + (idx as f32) * row_h + 2.0;
                let row_rect = Rect {
                    x: rect.x + 6.0,
                    y: row_y,
                    w: (rect.w - 12.0).max(20.0),
                    h: (row_h - 2.0).max(18.0),
                };
                dl.commands.push(DrawCmd::FillRect {
                    rect: row_rect,
                    color: if is_sel { theme.primary } else { theme.bg },
                });
                if is_focused || is_sel {
                    dl.commands.push(DrawCmd::StrokeRect {
                        rect: row_rect,
                        color: if is_focused {
                            theme.focus_ring
                        } else {
                            Color::rgb(22, 163, 74)
                        },
                        thickness: if is_focused { 2.5 } else { 1.2 },
                    });
                }
                let box_sz = 12.0;
                let (box_x, text_x) = if theme.direction == TextDirection::Rtl {
                    (row_rect.x + row_rect.w - box_sz - 6.0, row_rect.x + 8.0)
                } else {
                    (row_rect.x + 6.0, row_rect.x + box_sz + 14.0)
                };
                let box_rect = Rect {
                    x: box_x,
                    y: row_rect.y + (row_rect.h - box_sz) * 0.5,
                    w: box_sz,
                    h: box_sz,
                };
                if checked {
                    dl.commands.push(DrawCmd::FillRect {
                        rect: box_rect,
                        color: if theme.high_contrast {
                            theme.text
                        } else {
                            Color::rgb(22, 163, 74)
                        },
                    });
                } else {
                    dl.commands.push(DrawCmd::StrokeRect {
                        rect: box_rect,
                        color: theme.border,
                        thickness: 1.5,
                    });
                }
                let fg = if is_sel && theme.high_contrast {
                    Color::rgb(0, 0, 0)
                } else {
                    theme.text
                };
                let mark = if checked { "[x]" } else { "[ ]" };
                dl.commands.push(DrawCmd::DrawText {
                    x: text_x,
                    y: row_rect.y + (row_rect.h - 8.0 * scale) * 0.5,
                    text: format!("{mark} {label}"),
                    color: fg,
                    scale: 0.84 * scale,
                });
                dl.hit_regions.push(HitRegion {
                    key: item_key.clone(),
                    rect: row_rect,
                    action_id: Some(act.clone()),
                    input_id: None,
                    focusable: true,
                });
                dl.semantics.nodes.push(SemanticNode {
                    key: item_key,
                    role: SemanticRole::ListItem,
                    name: label.to_string(),
                    value: Some(format!(
                        "{}:{}",
                        if checked { "checked" } else { "unchecked" },
                        if is_sel { "selected" } else { "unselected" }
                    )),
                    focusable: true,
                    focused: is_focused,
                    enabled: true,
                    bounds: row_rect,
                    action_id: Some(act),
                });
            }
            total_h
        }
        UiNodeKind::StepLog {
            title,
            steps,
            selected,
            action_prefix,
        } => {
            let header_h = (28.0 * scale).max(26.0);
            let row_h = (26.0 * scale).max(24.0);
            let visible = steps.len().min(24);
            let total_h = header_h + (visible.max(1) as f32) * row_h + 8.0;
            let rect = Rect {
                x: avail.x,
                y: avail.y,
                w: avail.w,
                h: total_h,
            };
            let sel = if steps.is_empty() {
                0
            } else {
                (*selected).min(steps.len() - 1)
            };
            fn parse_step(raw: &str) -> (&str, &str, &str) {
                let mut parts = raw.split('|');
                let st = parts.next().unwrap_or("RUN").trim();
                let lbl = parts.next().unwrap_or(raw).trim();
                let dur = parts.next().unwrap_or("0ms").trim();
                (st, lbl, dur)
            }
            let pass_count = steps
                .iter()
                .filter(|s| matches!(parse_step(s).0, "PASS" | "OK"))
                .count();
            dl.commands.push(DrawCmd::FillRect {
                rect,
                color: theme.surface,
            });
            dl.commands.push(DrawCmd::StrokeRect {
                rect,
                color: theme.border,
                thickness: 1.0,
            });
            dl.commands.push(DrawCmd::DrawText {
                x: rect.x + 10.0,
                y: rect.y + (header_h - 8.0 * scale) * 0.5,
                text: format!("{title} ({pass_count}/{})", steps.len()),
                color: theme.primary,
                scale: 0.9 * scale,
            });
            dl.semantics.nodes.push(SemanticNode {
                key: node.key.clone(),
                role: SemanticRole::List,
                name: title.clone(),
                value: Some(format!("{pass_count}/{} sel={sel}", steps.len())),
                focusable: false,
                focused: false,
                enabled: true,
                bounds: rect,
                action_id: None,
            });
            let bar_w = 4.0;
            for (idx, raw) in steps.iter().take(24).enumerate() {
                let (status, label, dur) = parse_step(raw);
                let item_key = format!("{}_slog_{idx}", node.key);
                let act = format!("{action_prefix}{idx}");
                let is_sel = idx == sel;
                let is_focused = focused_key == Some(item_key.as_str());
                let row_y = rect.y + header_h + (idx as f32) * row_h + 2.0;
                let row_rect = Rect {
                    x: rect.x + 6.0,
                    y: row_y,
                    w: (rect.w - 12.0).max(20.0),
                    h: (row_h - 2.0).max(18.0),
                };
                let accent = match status {
                    "PASS" | "OK" => Color::rgb(22, 163, 74),
                    "FAIL" | "ERR" => Color::rgb(220, 38, 38),
                    "RUN" | "WARN" => Color::rgb(37, 99, 235),
                    _ => Color::rgb(100, 116, 139),
                };
                dl.commands.push(DrawCmd::FillRect {
                    rect: row_rect,
                    color: if is_sel { theme.primary } else { theme.bg },
                });
                if is_focused || is_sel {
                    dl.commands.push(DrawCmd::StrokeRect {
                        rect: row_rect,
                        color: if is_focused { theme.focus_ring } else { accent },
                        thickness: if is_focused { 2.5 } else { 1.2 },
                    });
                }
                let (bar_x, text_x) = if theme.direction == TextDirection::Rtl {
                    (row_rect.x + row_rect.w - bar_w - 2.0, row_rect.x + 8.0)
                } else {
                    (row_rect.x + 2.0, row_rect.x + 12.0)
                };
                dl.commands.push(DrawCmd::FillRect {
                    rect: Rect {
                        x: bar_x,
                        y: row_rect.y + 1.0,
                        w: bar_w,
                        h: (row_rect.h - 2.0).max(10.0),
                    },
                    color: if theme.high_contrast {
                        theme.text
                    } else {
                        accent
                    },
                });
                let fg = if is_sel && theme.high_contrast {
                    Color::rgb(0, 0, 0)
                } else {
                    theme.text
                };
                dl.commands.push(DrawCmd::DrawText {
                    x: text_x,
                    y: row_rect.y + (row_rect.h - 8.0 * scale) * 0.5,
                    text: format!("[{status}] {label} ({dur})"),
                    color: fg,
                    scale: 0.84 * scale,
                });
                dl.hit_regions.push(HitRegion {
                    key: item_key.clone(),
                    rect: row_rect,
                    action_id: Some(act.clone()),
                    input_id: None,
                    focusable: true,
                });
                dl.semantics.nodes.push(SemanticNode {
                    key: item_key,
                    role: SemanticRole::ListItem,
                    name: label.to_string(),
                    value: Some(format!(
                        "{status}:{dur}:{}",
                        if is_sel { "selected" } else { "unselected" }
                    )),
                    focusable: true,
                    focused: is_focused,
                    enabled: true,
                    bounds: row_rect,
                    action_id: Some(act),
                });
            }
            total_h
        }
        UiNodeKind::FilterBar {
            title,
            filters,
            active_idx,
            action_prefix,
        } => {
            let header_h = (26.0 * scale).max(24.0);
            let bar_h = (34.0 * scale).max(30.0);
            let total_h = header_h + bar_h + 10.0;
            let rect = Rect {
                x: avail.x,
                y: avail.y,
                w: avail.w,
                h: total_h,
            };
            let act_sel = if filters.is_empty() {
                0
            } else {
                (*active_idx).min(filters.len() - 1)
            };
            dl.commands.push(DrawCmd::FillRect {
                rect,
                color: theme.surface,
            });
            dl.commands.push(DrawCmd::StrokeRect {
                rect,
                color: theme.border,
                thickness: 1.0,
            });
            dl.commands.push(DrawCmd::DrawText {
                x: rect.x + 10.0,
                y: rect.y + (header_h - 8.0 * scale) * 0.5,
                text: title.clone(),
                color: theme.primary,
                scale: 0.9 * scale,
            });
            dl.semantics.nodes.push(SemanticNode {
                key: node.key.clone(),
                role: SemanticRole::List,
                name: title.clone(),
                value: Some(format!("{} filters active={act_sel}", filters.len())),
                focusable: false,
                focused: false,
                enabled: true,
                bounds: rect,
                action_id: None,
            });
            let n = filters.len().clamp(1, 8);
            let inner_x = rect.x + 8.0;
            let inner_w = (rect.w - 16.0).max(40.0);
            let gap = 6.0;
            let pill_w = ((inner_w - gap * (n.saturating_sub(1) as f32)) / (n as f32)).max(24.0);
            let pill_y = rect.y + header_h + 3.0;
            let pill_h = (bar_h - 6.0).max(20.0);
            for (idx, raw) in filters.iter().take(8).enumerate() {
                let mut parts = raw.split('|');
                let label = parts.next().unwrap_or(raw).trim();
                let count = parts.next().map(str::trim).unwrap_or("");
                let item_key = format!("{}_flt_{idx}", node.key);
                let act = format!("{action_prefix}{idx}");
                let is_active = idx == act_sel;
                let is_focused = focused_key == Some(item_key.as_str());
                let vis_idx = if theme.direction == TextDirection::Rtl {
                    n - 1 - idx
                } else {
                    idx
                };
                let pill_rect = Rect {
                    x: inner_x + (vis_idx as f32) * (pill_w + gap),
                    y: pill_y,
                    w: pill_w,
                    h: pill_h,
                };
                dl.commands.push(DrawCmd::FillRect {
                    rect: pill_rect,
                    color: if is_active { theme.primary } else { theme.bg },
                });
                dl.commands.push(DrawCmd::StrokeRect {
                    rect: pill_rect,
                    color: if is_focused {
                        theme.focus_ring
                    } else if is_active {
                        theme.primary
                    } else {
                        theme.border
                    },
                    thickness: if is_focused { 2.5 } else { 1.0 },
                });
                let pill_text = if count.is_empty() {
                    label.to_string()
                } else {
                    format!("{label} ({count})")
                };
                dl.commands.push(DrawCmd::DrawText {
                    x: pill_rect.x + 8.0,
                    y: pill_rect.y + (pill_rect.h - 8.0 * scale) * 0.5,
                    text: pill_text,
                    color: if is_active && theme.high_contrast {
                        Color::rgb(0, 0, 0)
                    } else if is_active {
                        Color::rgb(255, 255, 255)
                    } else {
                        theme.text
                    },
                    scale: 0.82 * scale,
                });
                dl.hit_regions.push(HitRegion {
                    key: item_key.clone(),
                    rect: pill_rect,
                    action_id: Some(act.clone()),
                    input_id: None,
                    focusable: true,
                });
                dl.semantics.nodes.push(SemanticNode {
                    key: item_key,
                    role: SemanticRole::ToggleButton,
                    name: label.to_string(),
                    value: Some(format!(
                        "{}:{}",
                        if count.is_empty() { "0" } else { count },
                        if is_active { "active" } else { "inactive" }
                    )),
                    focusable: true,
                    focused: is_focused,
                    enabled: true,
                    bounds: pill_rect,
                    action_id: Some(act),
                });
            }
            total_h
        }
        UiNodeKind::ActionBar {
            title,
            actions,
            active_idx,
            action_prefix,
        } => {
            let header_h = (26.0 * scale).max(24.0);
            let bar_h = (36.0 * scale).max(32.0);
            let total_h = header_h + bar_h + 10.0;
            let rect = Rect {
                x: avail.x,
                y: avail.y,
                w: avail.w,
                h: total_h,
            };
            let act_sel = if actions.is_empty() {
                0
            } else {
                (*active_idx).min(actions.len() - 1)
            };
            dl.commands.push(DrawCmd::FillRect {
                rect,
                color: theme.surface,
            });
            dl.commands.push(DrawCmd::StrokeRect {
                rect,
                color: theme.border,
                thickness: 1.0,
            });
            dl.commands.push(DrawCmd::DrawText {
                x: rect.x + 10.0,
                y: rect.y + (header_h - 8.0 * scale) * 0.5,
                text: title.clone(),
                color: theme.primary,
                scale: 0.9 * scale,
            });
            dl.semantics.nodes.push(SemanticNode {
                key: node.key.clone(),
                role: SemanticRole::List,
                name: title.clone(),
                value: Some(format!("{} actions active={act_sel}", actions.len())),
                focusable: false,
                focused: false,
                enabled: true,
                bounds: rect,
                action_id: None,
            });
            let n = actions.len().clamp(1, 8);
            let inner_x = rect.x + 8.0;
            let inner_w = (rect.w - 16.0).max(40.0);
            let gap = 6.0;
            let pill_w = ((inner_w - gap * (n.saturating_sub(1) as f32)) / (n as f32)).max(24.0);
            let pill_y = rect.y + header_h + 3.0;
            let pill_h = (bar_h - 6.0).max(20.0);
            for (idx, raw) in actions.iter().take(8).enumerate() {
                let mut parts = raw.split('|');
                let label = parts.next().unwrap_or(raw).trim();
                let shortcut = parts.next().map(str::trim).unwrap_or("");
                let item_key = format!("{}_act_{idx}", node.key);
                let act = format!("{action_prefix}{idx}");
                let is_active = idx == act_sel;
                let is_focused = focused_key == Some(item_key.as_str());
                let vis_idx = if theme.direction == TextDirection::Rtl {
                    n - 1 - idx
                } else {
                    idx
                };
                let pill_rect = Rect {
                    x: inner_x + (vis_idx as f32) * (pill_w + gap),
                    y: pill_y,
                    w: pill_w,
                    h: pill_h,
                };
                dl.commands.push(DrawCmd::FillRect {
                    rect: pill_rect,
                    color: if is_active { theme.primary } else { theme.bg },
                });
                dl.commands.push(DrawCmd::StrokeRect {
                    rect: pill_rect,
                    color: if is_focused {
                        theme.focus_ring
                    } else if is_active {
                        theme.primary
                    } else {
                        theme.border
                    },
                    thickness: if is_focused { 2.5 } else { 1.0 },
                });
                let pill_text = if shortcut.is_empty() {
                    label.to_string()
                } else {
                    format!("{label} [{shortcut}]")
                };
                dl.commands.push(DrawCmd::DrawText {
                    x: pill_rect.x + 8.0,
                    y: pill_rect.y + (pill_rect.h - 8.0 * scale) * 0.5,
                    text: pill_text,
                    color: if is_active && theme.high_contrast {
                        Color::rgb(0, 0, 0)
                    } else if is_active {
                        Color::rgb(255, 255, 255)
                    } else {
                        theme.text
                    },
                    scale: 0.82 * scale,
                });
                dl.hit_regions.push(HitRegion {
                    key: item_key.clone(),
                    rect: pill_rect,
                    action_id: Some(act.clone()),
                    input_id: None,
                    focusable: true,
                });
                dl.semantics.nodes.push(SemanticNode {
                    key: item_key,
                    role: SemanticRole::ToggleButton,
                    name: label.to_string(),
                    value: Some(format!(
                        "{}:{}",
                        if shortcut.is_empty() { "-" } else { shortcut },
                        if is_active { "active" } else { "inactive" }
                    )),
                    focusable: true,
                    focused: is_focused,
                    enabled: true,
                    bounds: pill_rect,
                    action_id: Some(act),
                });
            }
            total_h
        }
        UiNodeKind::SegmentControl {
            title,
            segments,
            active_idx,
            action_prefix,
        } => {
            let header_h = (26.0 * scale).max(24.0);
            let bar_h = (36.0 * scale).max(32.0);
            let total_h = header_h + bar_h + 10.0;
            let rect = Rect {
                x: avail.x,
                y: avail.y,
                w: avail.w,
                h: total_h,
            };
            let act_sel = if segments.is_empty() {
                0
            } else {
                (*active_idx).min(segments.len() - 1)
            };
            dl.commands.push(DrawCmd::FillRect {
                rect,
                color: theme.surface,
            });
            dl.commands.push(DrawCmd::StrokeRect {
                rect,
                color: theme.border,
                thickness: 1.0,
            });
            dl.commands.push(DrawCmd::DrawText {
                x: rect.x + 10.0,
                y: rect.y + (header_h - 8.0 * scale) * 0.5,
                text: title.clone(),
                color: theme.primary,
                scale: 0.9 * scale,
            });
            dl.semantics.nodes.push(SemanticNode {
                key: node.key.clone(),
                role: SemanticRole::List,
                name: title.clone(),
                value: Some(format!("{} segments active={act_sel}", segments.len())),
                focusable: false,
                focused: false,
                enabled: true,
                bounds: rect,
                action_id: None,
            });
            let n = segments.len().clamp(1, 8);
            let inner_x = rect.x + 8.0;
            let inner_w = (rect.w - 16.0).max(40.0);
            let gap = 2.0f32;
            let seg_y = rect.y + header_h + 3.0;
            let seg_h = (bar_h - 6.0).max(20.0);
            let track_rect = Rect {
                x: inner_x,
                y: seg_y,
                w: inner_w,
                h: seg_h,
            };
            dl.commands.push(DrawCmd::FillRect {
                rect: track_rect,
                color: theme.bg,
            });
            dl.commands.push(DrawCmd::StrokeRect {
                rect: track_rect,
                color: theme.border,
                thickness: 1.0,
            });
            let seg_w = ((inner_w - gap * (n.saturating_sub(1) as f32)) / (n as f32)).max(24.0);
            for (idx, raw) in segments.iter().take(8).enumerate() {
                let label = raw.trim();
                let item_key = format!("{}_seg_{idx}", node.key);
                let act = format!("{action_prefix}{idx}");
                let is_active = idx == act_sel;
                let is_focused = focused_key == Some(item_key.as_str());
                let vis_idx = if theme.direction == TextDirection::Rtl {
                    n - 1 - idx
                } else {
                    idx
                };
                let seg_rect = Rect {
                    x: inner_x + (vis_idx as f32) * (seg_w + gap),
                    y: seg_y,
                    w: seg_w,
                    h: seg_h,
                };
                dl.commands.push(DrawCmd::FillRect {
                    rect: seg_rect,
                    color: if is_active { theme.primary } else { theme.bg },
                });
                dl.commands.push(DrawCmd::StrokeRect {
                    rect: seg_rect,
                    color: if is_focused {
                        theme.focus_ring
                    } else if is_active {
                        theme.primary
                    } else {
                        theme.border
                    },
                    thickness: if is_focused { 2.5 } else { 1.0 },
                });
                dl.commands.push(DrawCmd::DrawText {
                    x: seg_rect.x + 8.0,
                    y: seg_rect.y + (seg_rect.h - 8.0 * scale) * 0.5,
                    text: label.to_string(),
                    color: if is_active && theme.high_contrast {
                        Color::rgb(0, 0, 0)
                    } else if is_active {
                        Color::rgb(255, 255, 255)
                    } else {
                        theme.text
                    },
                    scale: 0.82 * scale,
                });
                dl.hit_regions.push(HitRegion {
                    key: item_key.clone(),
                    rect: seg_rect,
                    action_id: Some(act.clone()),
                    input_id: None,
                    focusable: true,
                });
                dl.semantics.nodes.push(SemanticNode {
                    key: item_key,
                    role: SemanticRole::ToggleButton,
                    name: label.to_string(),
                    value: Some(if is_active { "active" } else { "inactive" }.to_string()),
                    focusable: true,
                    focused: is_focused,
                    enabled: true,
                    bounds: seg_rect,
                    action_id: Some(act),
                });
            }
            total_h
        }
        UiNodeKind::RadioGroup {
            title,
            options,
            active_idx,
            action_prefix,
        } => {
            let header_h = (28.0 * scale).max(26.0);
            let row_h = (28.0 * scale).max(26.0);
            let visible = options.len().clamp(1, 24);
            let total_h = header_h + (visible as f32) * row_h + 10.0;
            let rect = Rect {
                x: avail.x,
                y: avail.y,
                w: avail.w,
                h: total_h,
            };
            let act_sel = if options.is_empty() {
                0
            } else {
                (*active_idx).min(options.len() - 1)
            };
            dl.commands.push(DrawCmd::FillRect {
                rect,
                color: theme.surface,
            });
            dl.commands.push(DrawCmd::StrokeRect {
                rect,
                color: theme.border,
                thickness: 1.0,
            });
            dl.commands.push(DrawCmd::DrawText {
                x: rect.x + 10.0,
                y: rect.y + (header_h - 8.0 * scale) * 0.5,
                text: title.clone(),
                color: theme.primary,
                scale: 0.9 * scale,
            });
            dl.semantics.nodes.push(SemanticNode {
                key: node.key.clone(),
                role: SemanticRole::List,
                name: title.clone(),
                value: Some(format!("{} options active={act_sel}", options.len())),
                focusable: false,
                focused: false,
                enabled: true,
                bounds: rect,
                action_id: None,
            });
            let ind_sz = 14.0f32;
            let dot_sz = 6.0f32;
            for (idx, raw) in options.iter().take(24).enumerate() {
                let (label, detail) = match raw.split_once('|') {
                    Some((l, d)) => (l.trim(), d.trim()),
                    None => (raw.trim(), ""),
                };
                let item_key = format!("{}_rad_{idx}", node.key);
                let act = format!("{action_prefix}{idx}");
                let is_active = idx == act_sel;
                let is_focused = focused_key == Some(item_key.as_str());
                let row_y = rect.y + header_h + (idx as f32) * row_h + 2.0;
                let row_rect = Rect {
                    x: rect.x + 6.0,
                    y: row_y,
                    w: (rect.w - 12.0).max(20.0),
                    h: (row_h - 2.0).max(20.0),
                };
                dl.commands.push(DrawCmd::FillRect {
                    rect: row_rect,
                    color: if is_active { theme.surface } else { theme.bg },
                });
                if is_focused || is_active {
                    dl.commands.push(DrawCmd::StrokeRect {
                        rect: row_rect,
                        color: if is_focused {
                            theme.focus_ring
                        } else {
                            theme.primary
                        },
                        thickness: if is_focused { 2.5 } else { 1.0 },
                    });
                }
                let (ind_x, text_x, detail_x) = if theme.direction == TextDirection::Rtl {
                    (
                        row_rect.x + row_rect.w - ind_sz - 8.0,
                        (row_rect.x + row_rect.w - 150.0).max(row_rect.x + 80.0),
                        row_rect.x + 8.0,
                    )
                } else {
                    (
                        row_rect.x + 8.0,
                        row_rect.x + ind_sz + 16.0,
                        (row_rect.x + row_rect.w - 120.0).max(row_rect.x + 140.0),
                    )
                };
                let ind_rect = Rect {
                    x: ind_x,
                    y: row_rect.y + (row_rect.h - ind_sz) * 0.5,
                    w: ind_sz,
                    h: ind_sz,
                };
                dl.commands.push(DrawCmd::StrokeRect {
                    rect: ind_rect,
                    color: if is_active {
                        theme.primary
                    } else {
                        theme.border
                    },
                    thickness: 1.5,
                });
                if is_active {
                    let dot_rect = Rect {
                        x: ind_rect.x + (ind_sz - dot_sz) * 0.5,
                        y: ind_rect.y + (ind_sz - dot_sz) * 0.5,
                        w: dot_sz,
                        h: dot_sz,
                    };
                    dl.commands.push(DrawCmd::FillRect {
                        rect: dot_rect,
                        color: if theme.high_contrast {
                            theme.text
                        } else {
                            theme.primary
                        },
                    });
                }
                let fg = if is_active {
                    theme.text
                } else {
                    theme.muted_text
                };
                dl.commands.push(DrawCmd::DrawText {
                    x: text_x,
                    y: row_rect.y + (row_rect.h - 8.0 * scale) * 0.5,
                    text: label.to_string(),
                    color: fg,
                    scale: 0.85 * scale,
                });
                if !detail.is_empty() {
                    dl.commands.push(DrawCmd::DrawText {
                        x: detail_x,
                        y: row_rect.y + (row_rect.h - 8.0 * scale) * 0.5,
                        text: detail.to_string(),
                        color: theme.muted_text,
                        scale: 0.78 * scale,
                    });
                }
                let sem_val = if detail.is_empty() {
                    if is_active { "selected" } else { "unselected" }.to_string()
                } else {
                    format!(
                        "{detail}:{}",
                        if is_active { "selected" } else { "unselected" }
                    )
                };
                dl.hit_regions.push(HitRegion {
                    key: item_key.clone(),
                    rect: row_rect,
                    action_id: Some(act.clone()),
                    input_id: None,
                    focusable: true,
                });
                dl.semantics.nodes.push(SemanticNode {
                    key: item_key,
                    role: SemanticRole::RadioButton,
                    name: label.to_string(),
                    value: Some(sem_val),
                    focusable: true,
                    focused: is_focused,
                    enabled: true,
                    bounds: row_rect,
                    action_id: Some(act),
                });
            }
            total_h
        }
        UiNodeKind::TabStrip {
            title,
            tabs,
            active_idx,
            action_prefix,
        } => {
            let header_h = (26.0 * scale).max(24.0);
            let bar_h = (36.0 * scale).max(32.0);
            let total_h = header_h + bar_h + 10.0;
            let rect = Rect {
                x: avail.x,
                y: avail.y,
                w: avail.w,
                h: total_h,
            };
            let act_sel = if tabs.is_empty() {
                0
            } else {
                (*active_idx).min(tabs.len() - 1)
            };
            dl.commands.push(DrawCmd::FillRect {
                rect,
                color: theme.surface,
            });
            dl.commands.push(DrawCmd::StrokeRect {
                rect,
                color: theme.border,
                thickness: 1.0,
            });
            dl.commands.push(DrawCmd::DrawText {
                x: rect.x + 10.0,
                y: rect.y + (header_h - 8.0 * scale) * 0.5,
                text: title.clone(),
                color: theme.primary,
                scale: 0.9 * scale,
            });
            dl.semantics.nodes.push(SemanticNode {
                key: node.key.clone(),
                role: SemanticRole::TabList,
                name: title.clone(),
                value: Some(format!("{} tabs active={act_sel}", tabs.len())),
                focusable: false,
                focused: false,
                enabled: true,
                bounds: rect,
                action_id: None,
            });
            let n = tabs.len().clamp(1, 8);
            let inner_x = rect.x + 8.0;
            let inner_w = (rect.w - 16.0).max(40.0);
            let gap = 4.0f32;
            let tab_y = rect.y + header_h + 3.0;
            let tab_h = (bar_h - 6.0).max(20.0);
            let tab_w = ((inner_w - gap * (n.saturating_sub(1) as f32)) / (n as f32)).max(28.0);
            for (idx, raw) in tabs.iter().take(8).enumerate() {
                let (label, badge) = match raw.split_once('|') {
                    Some((l, b)) => (l.trim(), b.trim()),
                    None => (raw.trim(), ""),
                };
                let item_key = format!("{}_tstrip_{idx}", node.key);
                let act = format!("{action_prefix}{idx}");
                let is_active = idx == act_sel;
                let is_focused = focused_key == Some(item_key.as_str());
                let vis_idx = if theme.direction == TextDirection::Rtl {
                    n - 1 - idx
                } else {
                    idx
                };
                let tab_rect = Rect {
                    x: inner_x + (vis_idx as f32) * (tab_w + gap),
                    y: tab_y,
                    w: tab_w,
                    h: tab_h,
                };
                dl.commands.push(DrawCmd::FillRect {
                    rect: tab_rect,
                    color: if is_active { theme.primary } else { theme.bg },
                });
                dl.commands.push(DrawCmd::StrokeRect {
                    rect: tab_rect,
                    color: if is_focused {
                        theme.focus_ring
                    } else if is_active {
                        theme.primary
                    } else {
                        theme.border
                    },
                    thickness: if is_focused { 2.5 } else { 1.0 },
                });
                if is_active {
                    dl.commands.push(DrawCmd::FillRect {
                        rect: Rect {
                            x: tab_rect.x,
                            y: tab_rect.y + tab_rect.h - 3.0,
                            w: tab_rect.w,
                            h: 3.0,
                        },
                        color: if theme.high_contrast {
                            theme.text
                        } else {
                            theme.focus_ring
                        },
                    });
                }
                let shown = if badge.is_empty() {
                    label.to_string()
                } else {
                    format!("{label} [{badge}]")
                };
                dl.commands.push(DrawCmd::DrawText {
                    x: tab_rect.x + 8.0,
                    y: tab_rect.y + (tab_rect.h - 8.0 * scale) * 0.5,
                    text: shown,
                    color: if is_active && theme.high_contrast {
                        Color::rgb(0, 0, 0)
                    } else if is_active {
                        Color::rgb(255, 255, 255)
                    } else {
                        theme.text
                    },
                    scale: 0.82 * scale,
                });
                let sem_name = if badge.is_empty() {
                    label.to_string()
                } else {
                    format!("{label} ({badge})")
                };
                dl.hit_regions.push(HitRegion {
                    key: item_key.clone(),
                    rect: tab_rect,
                    action_id: Some(act.clone()),
                    input_id: None,
                    focusable: true,
                });
                dl.semantics.nodes.push(SemanticNode {
                    key: item_key,
                    role: SemanticRole::Tab,
                    name: sem_name,
                    value: Some(if is_active { "selected" } else { "unselected" }.to_string()),
                    focusable: true,
                    focused: is_focused,
                    enabled: true,
                    bounds: tab_rect,
                    action_id: Some(act),
                });
            }
            total_h
        }
        UiNodeKind::ChipBar {
            title,
            chips,
            active_idx,
            action_prefix,
        } => {
            let header_h = (26.0 * scale).max(24.0);
            let bar_h = (36.0 * scale).max(32.0);
            let total_h = header_h + bar_h + 10.0;
            let rect = Rect {
                x: avail.x,
                y: avail.y,
                w: avail.w,
                h: total_h,
            };
            let act_sel = if chips.is_empty() {
                0
            } else {
                (*active_idx).min(chips.len() - 1)
            };
            dl.commands.push(DrawCmd::FillRect {
                rect,
                color: theme.surface,
            });
            dl.commands.push(DrawCmd::StrokeRect {
                rect,
                color: theme.border,
                thickness: 1.0,
            });
            dl.commands.push(DrawCmd::DrawText {
                x: rect.x + 10.0,
                y: rect.y + (header_h - 8.0 * scale) * 0.5,
                text: title.clone(),
                color: theme.primary,
                scale: 0.9 * scale,
            });
            dl.semantics.nodes.push(SemanticNode {
                key: node.key.clone(),
                role: SemanticRole::List,
                name: title.clone(),
                value: Some(format!("{} chips active={act_sel}", chips.len())),
                focusable: false,
                focused: false,
                enabled: true,
                bounds: rect,
                action_id: None,
            });
            let n = chips.len().clamp(1, 8);
            let inner_x = rect.x + 8.0;
            let inner_w = (rect.w - 16.0).max(40.0);
            let gap = 6.0f32;
            let chip_y = rect.y + header_h + 3.0;
            let chip_h = (bar_h - 6.0).max(20.0);
            let chip_w = ((inner_w - gap * (n.saturating_sub(1) as f32)) / (n as f32)).max(24.0);
            for (idx, raw) in chips.iter().take(8).enumerate() {
                let (label, count) = match raw.split_once('|') {
                    Some((l, c)) => (l.trim(), c.trim()),
                    None => (raw.trim(), ""),
                };
                let item_key = format!("{}_cbar_{idx}", node.key);
                let act = format!("{action_prefix}{idx}");
                let is_active = idx == act_sel;
                let is_focused = focused_key == Some(item_key.as_str());
                let vis_idx = if theme.direction == TextDirection::Rtl {
                    n - 1 - idx
                } else {
                    idx
                };
                let chip_rect = Rect {
                    x: inner_x + (vis_idx as f32) * (chip_w + gap),
                    y: chip_y,
                    w: chip_w,
                    h: chip_h,
                };
                dl.commands.push(DrawCmd::FillRect {
                    rect: chip_rect,
                    color: if is_active { theme.primary } else { theme.bg },
                });
                dl.commands.push(DrawCmd::StrokeRect {
                    rect: chip_rect,
                    color: if is_focused {
                        theme.focus_ring
                    } else if is_active {
                        theme.primary
                    } else {
                        theme.border
                    },
                    thickness: if is_focused { 2.5 } else { 1.0 },
                });
                let shown = if count.is_empty() {
                    label.to_string()
                } else {
                    format!("{label} ({count})")
                };
                dl.commands.push(DrawCmd::DrawText {
                    x: chip_rect.x + 8.0,
                    y: chip_rect.y + (chip_rect.h - 8.0 * scale) * 0.5,
                    text: shown,
                    color: if is_active && theme.high_contrast {
                        Color::rgb(0, 0, 0)
                    } else if is_active {
                        Color::rgb(255, 255, 255)
                    } else {
                        theme.text
                    },
                    scale: 0.82 * scale,
                });
                let sem_val = if count.is_empty() {
                    if is_active { "active" } else { "inactive" }.to_string()
                } else {
                    format!("{count}:{}", if is_active { "active" } else { "inactive" })
                };
                dl.hit_regions.push(HitRegion {
                    key: item_key.clone(),
                    rect: chip_rect,
                    action_id: Some(act.clone()),
                    input_id: None,
                    focusable: true,
                });
                dl.semantics.nodes.push(SemanticNode {
                    key: item_key,
                    role: SemanticRole::ToggleButton,
                    name: label.to_string(),
                    value: Some(sem_val),
                    focusable: true,
                    focused: is_focused,
                    enabled: true,
                    bounds: chip_rect,
                    action_id: Some(act),
                });
            }
            total_h
        }
        _ => 0.0,
    }
}
