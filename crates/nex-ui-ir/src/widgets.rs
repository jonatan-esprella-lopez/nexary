//! Non-recursive leaf widget rendering extracted from `layout_node`.
//! Dispatches to flat `#[inline(never)]` helpers so recursive container
//! nesting keeps an O(1) stack frame.

use super::*;

pub(super) fn render_leaf_widget(
    node: &UiNode,
    avail: Rect,
    theme: &Theme,
    focused_key: Option<&str>,
    dl: &mut DisplayList,
) -> f32 {
    let scale = theme.font_scale.clamp(0.75, 2.5);
    let is_focused = focused_key == Some(node.key.as_str());

    match &node.kind {
        UiNodeKind::Heading { .. }
        | UiNodeKind::Text { .. }
        | UiNodeKind::Button { .. }
        | UiNodeKind::TextInput { .. }
        | UiNodeKind::Badge { .. }
        | UiNodeKind::Divider
        | UiNodeKind::ProgressBar { .. }
        | UiNodeKind::CheckBox { .. }
        | UiNodeKind::Slider { .. }
        | UiNodeKind::Toggle { .. }
        | UiNodeKind::Chip { .. }
        | UiNodeKind::Stat { .. }
        | UiNodeKind::Banner { .. }
        | UiNodeKind::Toast { .. }
        | UiNodeKind::StatusDot { .. }
        | UiNodeKind::Callout { .. } => {
            render_basic_widget(node, avail, theme, focused_key, dl, scale, is_focused)
        }
        UiNodeKind::Tabs { .. }
        | UiNodeKind::VirtualList { .. }
        | UiNodeKind::Select { .. }
        | UiNodeKind::Table { .. }
        | UiNodeKind::CodeBlock { .. }
        | UiNodeKind::Breadcrumb { .. }
        | UiNodeKind::Pagination { .. }
        | UiNodeKind::Stepper { .. }
        | UiNodeKind::TreeView { .. }
        | UiNodeKind::KeyValueList { .. }
        | UiNodeKind::Timeline { .. }
        | UiNodeKind::LogStream { .. }
        | UiNodeKind::DiffView { .. }
        | UiNodeKind::HexDump { .. } => {
            render_nav_and_data_widget(node, avail, theme, focused_key, dl, scale)
        }
        UiNodeKind::Gauge { .. }
        | UiNodeKind::Sparkline { .. }
        | UiNodeKind::ProgressRing { .. }
        | UiNodeKind::BarChart { .. }
        | UiNodeKind::MetricGrid { .. }
        | UiNodeKind::Heatmap { .. }
        | UiNodeKind::Flamegraph { .. }
        | UiNodeKind::KanbanBoard { .. }
        | UiNodeKind::GanttChart { .. }
        | UiNodeKind::SparkBar { .. }
        | UiNodeKind::MatrixGrid { .. }
        | UiNodeKind::RangeBar { .. }
        | UiNodeKind::Candlestick { .. }
        | UiNodeKind::MeterBar { .. } => render_chart_widget(node, avail, theme, dl, scale),
        UiNodeKind::TagGroup { .. }
        | UiNodeKind::CommandPalette { .. }
        | UiNodeKind::AlertFeed { .. }
        | UiNodeKind::Checklist { .. }
        | UiNodeKind::StepLog { .. }
        | UiNodeKind::FilterBar { .. }
        | UiNodeKind::ActionBar { .. }
        | UiNodeKind::SegmentControl { .. }
        | UiNodeKind::RadioGroup { .. }
        | UiNodeKind::TabStrip { .. } => {
            render_interactive_widget(node, avail, theme, focused_key, dl, scale)
        }
        UiNodeKind::Column { .. }
        | UiNodeKind::Row { .. }
        | UiNodeKind::Card { .. }
        | UiNodeKind::Modal { .. }
        | UiNodeKind::Accordion { .. }
        | UiNodeKind::SplitPane { .. } => 0.0,
    }
}

#[inline(never)]
fn render_basic_widget(
    node: &UiNode,
    avail: Rect,
    theme: &Theme,
    focused_key: Option<&str>,
    dl: &mut DisplayList,
    scale: f32,
    is_focused: bool,
) -> f32 {
    match &node.kind {
        UiNodeKind::Heading { text } => {
            let h = 28.0 * scale;
            let rect = Rect {
                x: avail.x,
                y: avail.y,
                w: avail.w,
                h,
            };
            dl.commands.push(DrawCmd::DrawText {
                x: rect.x,
                y: rect.y + 4.0,
                text: text.clone(),
                color: theme.text,
                scale: 2.0 * scale,
            });
            dl.semantics.nodes.push(SemanticNode {
                key: node.key.clone(),
                role: SemanticRole::Heading,
                name: text.clone(),
                value: None,
                focusable: false,
                focused: false,
                enabled: true,
                bounds: rect,
                action_id: None,
            });
            h
        }
        UiNodeKind::Text { text, muted } => {
            let h = 20.0 * scale;
            let rect = Rect {
                x: avail.x,
                y: avail.y,
                w: avail.w,
                h,
            };
            dl.commands.push(DrawCmd::DrawText {
                x: rect.x,
                y: rect.y + 4.0,
                text: text.clone(),
                color: if *muted { theme.muted_text } else { theme.text },
                scale: 1.0 * scale,
            });
            dl.semantics.nodes.push(SemanticNode {
                key: node.key.clone(),
                role: SemanticRole::Text,
                name: text.clone(),
                value: None,
                focusable: false,
                focused: false,
                enabled: true,
                bounds: rect,
                action_id: None,
            });
            h
        }
        UiNodeKind::Button {
            label,
            action_id,
            enabled,
        } => {
            // WCAG minimum touch target height >= 36px logical
            let h = (38.0 * scale).max(36.0);
            let rect = Rect {
                x: avail.x,
                y: avail.y,
                w: avail.w,
                h,
            };
            let bg = if *enabled {
                theme.primary
            } else {
                theme.surface
            };
            let text_col = if theme.high_contrast && *enabled {
                Color::rgb(0, 0, 0)
            } else {
                theme.text
            };
            dl.commands.push(DrawCmd::FillRect { rect, color: bg });
            if is_focused {
                dl.commands.push(DrawCmd::StrokeRect {
                    rect,
                    color: theme.focus_ring,
                    thickness: 3.0,
                });
            } else {
                dl.commands.push(DrawCmd::StrokeRect {
                    rect,
                    color: theme.border,
                    thickness: 1.0,
                });
            }
            dl.commands.push(DrawCmd::DrawText {
                x: rect.x + 12.0,
                y: rect.y + (h - 8.0 * scale) * 0.5,
                text: label.clone(),
                color: text_col,
                scale: 1.0 * scale,
            });
            if *enabled {
                dl.hit_regions.push(HitRegion {
                    key: node.key.clone(),
                    rect,
                    action_id: Some(action_id.clone()),
                    input_id: None,
                    focusable: true,
                });
            }
            dl.semantics.nodes.push(SemanticNode {
                key: node.key.clone(),
                role: SemanticRole::Button,
                name: label.clone(),
                value: None,
                focusable: *enabled,
                focused: is_focused,
                enabled: *enabled,
                bounds: rect,
                action_id: Some(action_id.clone()),
            });
            h
        }
        UiNodeKind::TextInput {
            label,
            value,
            placeholder,
            input_id,
        } => {
            let h = (40.0 * scale).max(36.0);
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
                color: if is_focused {
                    theme.focus_ring
                } else {
                    theme.border
                },
                thickness: if is_focused { 2.5 } else { 1.0 },
            });
            let shown = if value.is_empty() {
                placeholder.clone()
            } else {
                format!("{value}_")
            };
            dl.commands.push(DrawCmd::DrawText {
                x: rect.x + 10.0,
                y: rect.y + (h - 8.0 * scale) * 0.5,
                text: shown,
                color: if value.is_empty() {
                    theme.muted_text
                } else {
                    theme.text
                },
                scale: 1.0 * scale,
            });
            dl.hit_regions.push(HitRegion {
                key: node.key.clone(),
                rect,
                action_id: None,
                input_id: Some(input_id.clone()),
                focusable: true,
            });
            dl.semantics.nodes.push(SemanticNode {
                key: node.key.clone(),
                role: SemanticRole::TextInput,
                name: label.clone(),
                value: Some(value.clone()),
                focusable: true,
                focused: is_focused,
                enabled: true,
                bounds: rect,
                action_id: None,
            });
            h
        }
        UiNodeKind::Badge { label } => {
            let h = (26.0 * scale).max(24.0);
            let badge_w =
                ((text::visual_columns(label) as f32) * 9.0 * scale + 24.0).clamp(64.0, avail.w);
            let rect = Rect {
                x: avail.x,
                y: avail.y,
                w: badge_w,
                h,
            };
            dl.commands.push(DrawCmd::FillRect {
                rect,
                color: theme.primary,
            });
            dl.commands.push(DrawCmd::StrokeRect {
                rect,
                color: theme.border,
                thickness: 1.0,
            });
            let fg = if theme.high_contrast {
                Color::rgb(0, 0, 0)
            } else {
                theme.text
            };
            dl.commands.push(DrawCmd::DrawText {
                x: rect.x + 10.0,
                y: rect.y + (h - 8.0 * scale) * 0.5,
                text: label.clone(),
                color: fg,
                scale: 0.9 * scale,
            });
            dl.semantics.nodes.push(SemanticNode {
                key: node.key.clone(),
                role: SemanticRole::Text,
                name: label.clone(),
                value: Some("badge".to_string()),
                focusable: false,
                focused: false,
                enabled: true,
                bounds: rect,
                action_id: None,
            });
            h
        }
        UiNodeKind::Divider => {
            let h = 10.0 * scale;
            let bar = Rect {
                x: avail.x,
                y: avail.y + (h * 0.5) - 1.0,
                w: avail.w,
                h: 2.0,
            };
            dl.commands.push(DrawCmd::FillRect {
                rect: bar,
                color: theme.border,
            });
            h
        }
        UiNodeKind::ProgressBar { label, percent } => {
            let pct = (*percent).clamp(0, 100);
            let h = 38.0 * scale;
            let rect = Rect {
                x: avail.x,
                y: avail.y,
                w: avail.w,
                h,
            };
            let title_text = format!("{label} ({pct}%)");
            dl.commands.push(DrawCmd::DrawText {
                x: rect.x,
                y: rect.y + 2.0,
                text: title_text,
                color: theme.text,
                scale: 0.95 * scale,
            });
            let track = Rect {
                x: rect.x,
                y: rect.y + 20.0 * scale,
                w: rect.w,
                h: (12.0 * scale).max(10.0),
            };
            dl.commands.push(DrawCmd::FillRect {
                rect: track,
                color: theme.surface,
            });
            dl.commands.push(DrawCmd::StrokeRect {
                rect: track,
                color: theme.border,
                thickness: 1.0,
            });
            let fill_w = track.w * (pct as f32 / 100.0);
            if fill_w > 0.5 {
                dl.commands.push(DrawCmd::FillRect {
                    rect: Rect {
                        x: track.x,
                        y: track.y,
                        w: fill_w,
                        h: track.h,
                    },
                    color: theme.primary,
                });
            }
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
        UiNodeKind::CheckBox {
            label,
            checked,
            action_id,
        } => {
            let h = (36.0 * scale).max(36.0);
            let rect = Rect {
                x: avail.x,
                y: avail.y,
                w: avail.w,
                h,
            };
            let box_size = (20.0 * scale).min(h - 8.0);
            let box_rect = Rect {
                x: rect.x + 4.0,
                y: rect.y + (h - box_size) * 0.5,
                w: box_size,
                h: box_size,
            };
            dl.commands.push(DrawCmd::FillRect {
                rect: box_rect,
                color: if *checked {
                    theme.primary
                } else {
                    theme.surface
                },
            });
            dl.commands.push(DrawCmd::StrokeRect {
                rect: box_rect,
                color: if is_focused {
                    theme.focus_ring
                } else {
                    theme.border
                },
                thickness: if is_focused { 2.5 } else { 1.5 },
            });
            if *checked {
                let mark_color = if theme.high_contrast {
                    Color::rgb(0, 0, 0)
                } else {
                    theme.text
                };
                dl.commands.push(DrawCmd::DrawText {
                    x: box_rect.x + box_size * 0.28,
                    y: box_rect.y + box_size * 0.2,
                    text: "X".to_string(),
                    color: mark_color,
                    scale: 0.9 * scale,
                });
            }
            dl.commands.push(DrawCmd::DrawText {
                x: box_rect.x + box_size + 10.0,
                y: rect.y + (h - 8.0 * scale) * 0.5,
                text: label.clone(),
                color: theme.text,
                scale: 1.0 * scale,
            });
            dl.hit_regions.push(HitRegion {
                key: node.key.clone(),
                rect,
                action_id: Some(action_id.clone()),
                input_id: None,
                focusable: true,
            });
            dl.semantics.nodes.push(SemanticNode {
                key: node.key.clone(),
                role: SemanticRole::CheckBox,
                name: label.clone(),
                value: Some(if *checked { "true" } else { "false" }.to_string()),
                focusable: true,
                focused: is_focused,
                enabled: true,
                bounds: rect,
                action_id: Some(action_id.clone()),
            });
            h
        }
        UiNodeKind::Slider {
            label,
            value,
            min,
            max,
            action_id,
        } => {
            let lo = (*min).min(*max);
            let hi = (*max).max(*min);
            let clamped = (*value).clamp(lo, hi);
            let span = (hi - lo).max(1) as f32;
            let ratio = ((clamped - lo) as f32 / span).clamp(0.0, 1.0);
            let h = 44.0 * scale;
            let rect = Rect {
                x: avail.x,
                y: avail.y,
                w: avail.w,
                h,
            };
            dl.commands.push(DrawCmd::DrawText {
                x: rect.x,
                y: rect.y + 2.0,
                text: format!("{label}: {clamped} [{lo}..{hi}]"),
                color: theme.text,
                scale: 0.95 * scale,
            });
            let track = Rect {
                x: rect.x,
                y: rect.y + 24.0 * scale,
                w: rect.w,
                h: (10.0 * scale).max(8.0),
            };
            dl.commands.push(DrawCmd::FillRect {
                rect: track,
                color: theme.surface,
            });
            dl.commands.push(DrawCmd::StrokeRect {
                rect: track,
                color: if is_focused {
                    theme.focus_ring
                } else {
                    theme.border
                },
                thickness: if is_focused { 2.0 } else { 1.0 },
            });
            let fill_w = track.w * ratio;
            if fill_w > 0.5 {
                dl.commands.push(DrawCmd::FillRect {
                    rect: Rect {
                        x: track.x,
                        y: track.y,
                        w: fill_w,
                        h: track.h,
                    },
                    color: theme.primary,
                });
            }
            let thumb_w = 14.0 * scale;
            let thumb_x = (track.x + fill_w - thumb_w * 0.5)
                .clamp(track.x, (track.x + track.w - thumb_w).max(track.x));
            let thumb = Rect {
                x: thumb_x,
                y: track.y - 4.0,
                w: thumb_w,
                h: track.h + 8.0,
            };
            dl.commands.push(DrawCmd::FillRect {
                rect: thumb,
                color: if is_focused {
                    theme.focus_ring
                } else {
                    theme.text
                },
            });
            dl.hit_regions.push(HitRegion {
                key: node.key.clone(),
                rect,
                action_id: Some(action_id.clone()),
                input_id: None,
                focusable: true,
            });
            dl.semantics.nodes.push(SemanticNode {
                key: node.key.clone(),
                role: SemanticRole::Slider,
                name: label.clone(),
                value: Some(clamped.to_string()),
                focusable: true,
                focused: is_focused,
                enabled: true,
                bounds: rect,
                action_id: Some(action_id.clone()),
            });
            h
        }
        UiNodeKind::Banner { kind, text } => {
            let h = (42.0 * scale).max(38.0);
            let rect = Rect {
                x: avail.x,
                y: avail.y,
                w: avail.w,
                h,
            };
            let normalized = kind.to_ascii_lowercase();
            let (tag, accent, bg, role) = match normalized.as_str() {
                "error" => (
                    "[ERROR]",
                    if theme.high_contrast {
                        Color::rgb(255, 80, 80)
                    } else {
                        Color::rgb(220, 60, 60)
                    },
                    if theme.high_contrast {
                        Color::rgb(40, 0, 0)
                    } else {
                        Color::rgb(52, 22, 26)
                    },
                    SemanticRole::Alert,
                ),
                "warning" => (
                    "[WARN]",
                    if theme.high_contrast {
                        Color::rgb(255, 220, 0)
                    } else {
                        Color::rgb(230, 165, 30)
                    },
                    if theme.high_contrast {
                        Color::rgb(40, 32, 0)
                    } else {
                        Color::rgb(54, 42, 18)
                    },
                    SemanticRole::Alert,
                ),
                "success" => (
                    "[OK]",
                    if theme.high_contrast {
                        Color::rgb(0, 255, 128)
                    } else {
                        Color::rgb(45, 190, 110)
                    },
                    if theme.high_contrast {
                        Color::rgb(0, 38, 18)
                    } else {
                        Color::rgb(20, 48, 34)
                    },
                    SemanticRole::Status,
                ),
                _ => ("[INFO]", theme.primary, theme.surface, SemanticRole::Status),
            };
            dl.commands.push(DrawCmd::FillRect { rect, color: bg });
            let bar_w = 5.0;
            let bar_x = if theme.direction == TextDirection::Rtl {
                rect.x + rect.w - bar_w
            } else {
                rect.x
            };
            dl.commands.push(DrawCmd::FillRect {
                rect: Rect {
                    x: bar_x,
                    y: rect.y,
                    w: bar_w,
                    h,
                },
                color: accent,
            });
            dl.commands.push(DrawCmd::StrokeRect {
                rect,
                color: accent,
                thickness: if theme.high_contrast { 2.0 } else { 1.0 },
            });
            let full_label = format!("{tag} {text}");
            dl.commands.push(DrawCmd::DrawText {
                x: rect.x + 14.0,
                y: rect.y + (h - 8.0 * scale) * 0.5,
                text: full_label.clone(),
                color: theme.text,
                scale: 0.95 * scale,
            });
            dl.semantics.nodes.push(SemanticNode {
                key: node.key.clone(),
                role,
                name: full_label,
                value: Some(normalized),
                focusable: false,
                focused: false,
                enabled: true,
                bounds: rect,
                action_id: None,
            });
            h
        }
        UiNodeKind::Stat {
            label,
            value,
            delta,
        } => {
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
                thickness: if theme.high_contrast { 2.0 } else { 1.0 },
            });
            let delta_color = if delta.starts_with('+') {
                if theme.high_contrast {
                    Color::rgb(0, 255, 128)
                } else {
                    Color::rgb(65, 210, 130)
                }
            } else if delta.starts_with('-') {
                if theme.high_contrast {
                    Color::rgb(255, 90, 90)
                } else {
                    Color::rgb(235, 95, 95)
                }
            } else {
                theme.muted_text
            };
            let pad_x = rect.x + 12.0;
            dl.commands.push(DrawCmd::DrawText {
                x: pad_x,
                y: rect.y + 8.0,
                text: label.clone(),
                color: theme.muted_text,
                scale: 0.85 * scale,
            });
            dl.commands.push(DrawCmd::DrawText {
                x: pad_x,
                y: rect.y + 28.0 * scale,
                text: value.clone(),
                color: theme.text,
                scale: 1.3 * scale,
            });
            if !delta.is_empty() {
                let delta_x = if theme.direction == TextDirection::Rtl {
                    pad_x
                } else {
                    (rect.x + rect.w - 86.0 * scale).max(pad_x + 96.0)
                };
                dl.commands.push(DrawCmd::DrawText {
                    x: delta_x,
                    y: rect.y + 32.0 * scale,
                    text: delta.clone(),
                    color: delta_color,
                    scale: 0.9 * scale,
                });
            }
            let summary = if delta.is_empty() {
                format!("{label}: {value}")
            } else {
                format!("{label}: {value} ({delta})")
            };
            dl.semantics.nodes.push(SemanticNode {
                key: node.key.clone(),
                role: SemanticRole::Group,
                name: summary,
                value: Some(value.clone()),
                focusable: false,
                focused: false,
                enabled: true,
                bounds: rect,
                action_id: None,
            });
            h
        }
        UiNodeKind::Toggle {
            label,
            on,
            action_id,
        } => {
            let h = (36.0 * scale).max(36.0);
            let rect = Rect {
                x: avail.x,
                y: avail.y,
                w: avail.w,
                h,
            };
            let is_focused = focused_key == Some(node.key.as_str());
            let track_w = 42.0 * scale;
            let track_h = 22.0 * scale;
            let track_x = if theme.direction == TextDirection::Rtl {
                rect.x + rect.w - track_w - 8.0
            } else {
                rect.x + 8.0
            };
            let track_y = rect.y + (h - track_h) * 0.5;
            let track_rect = Rect {
                x: track_x,
                y: track_y,
                w: track_w,
                h: track_h,
            };
            dl.commands.push(DrawCmd::FillRect {
                rect: track_rect,
                color: if *on { theme.primary } else { theme.surface },
            });
            dl.commands.push(DrawCmd::StrokeRect {
                rect: track_rect,
                color: if is_focused {
                    theme.focus_ring
                } else {
                    theme.border
                },
                thickness: if is_focused { 2.5 } else { 1.2 },
            });
            let knob_sz = (track_h - 4.0).max(12.0);
            let knob_on_right = (*on) ^ (theme.direction == TextDirection::Rtl);
            let knob_x = if knob_on_right {
                track_x + track_w - knob_sz - 2.0
            } else {
                track_x + 2.0
            };
            dl.commands.push(DrawCmd::FillRect {
                rect: Rect {
                    x: knob_x,
                    y: track_y + 2.0,
                    w: knob_sz,
                    h: knob_sz,
                },
                color: if *on && theme.high_contrast {
                    Color::rgb(0, 0, 0)
                } else {
                    theme.text
                },
            });
            let text_x = if theme.direction == TextDirection::Rtl {
                rect.x + 12.0
            } else {
                track_x + track_w + 12.0
            };
            dl.commands.push(DrawCmd::DrawText {
                x: text_x,
                y: rect.y + (h - 8.0 * scale) * 0.5,
                text: format!("{label}: {}", if *on { "ON" } else { "OFF" }),
                color: theme.text,
                scale: 0.95 * scale,
            });
            dl.hit_regions.push(HitRegion {
                key: node.key.clone(),
                rect,
                action_id: Some(action_id.clone()),
                input_id: None,
                focusable: true,
            });
            dl.semantics.nodes.push(SemanticNode {
                key: node.key.clone(),
                role: SemanticRole::Switch,
                name: label.clone(),
                value: Some(if *on { "true" } else { "false" }.to_string()),
                focusable: true,
                focused: is_focused,
                enabled: true,
                bounds: rect,
                action_id: Some(action_id.clone()),
            });
            h
        }
        UiNodeKind::Chip {
            label,
            selected,
            action_id,
        } => {
            let h = (32.0 * scale).max(30.0);
            let rect = Rect {
                x: avail.x,
                y: avail.y,
                w: avail.w,
                h,
            };
            let is_focused = focused_key == Some(node.key.as_str());
            let fill = if *selected {
                theme.primary
            } else {
                theme.surface
            };
            let text_col = if *selected && theme.high_contrast {
                Color::rgb(0, 0, 0)
            } else {
                theme.text
            };
            dl.commands.push(DrawCmd::FillRect { rect, color: fill });
            dl.commands.push(DrawCmd::StrokeRect {
                rect,
                color: if is_focused {
                    theme.focus_ring
                } else if *selected {
                    theme.primary
                } else {
                    theme.border
                },
                thickness: if is_focused { 2.5 } else { 1.5 },
            });
            let prefix = if *selected { "[*] " } else { "[ ] " };
            dl.commands.push(DrawCmd::DrawText {
                x: rect.x + 10.0,
                y: rect.y + (h - 8.0 * scale) * 0.5,
                text: format!("{prefix}{label}"),
                color: text_col,
                scale: 0.9 * scale,
            });
            dl.hit_regions.push(HitRegion {
                key: node.key.clone(),
                rect,
                action_id: Some(action_id.clone()),
                input_id: None,
                focusable: true,
            });
            dl.semantics.nodes.push(SemanticNode {
                key: node.key.clone(),
                role: SemanticRole::ToggleButton,
                name: label.clone(),
                value: Some(if *selected { "true" } else { "false" }.to_string()),
                focusable: true,
                focused: is_focused,
                enabled: true,
                bounds: rect,
                action_id: Some(action_id.clone()),
            });
            h
        }
        UiNodeKind::Toast {
            kind,
            text,
            visible,
            dismiss_action_id,
        } => {
            if !*visible {
                return 0.0;
            }
            let h = (40.0 * scale).max(36.0);
            let rect = Rect {
                x: avail.x,
                y: avail.y,
                w: avail.w,
                h,
            };
            let accent = match kind.as_str() {
                "error" => Color::rgb(220, 38, 38),
                "warning" => Color::rgb(217, 119, 6),
                "success" => Color::rgb(22, 163, 74),
                _ => theme.primary,
            };
            let fill = if theme.high_contrast {
                Color::rgb(0, 0, 0)
            } else {
                theme.surface
            };
            dl.commands.push(DrawCmd::FillRect { rect, color: fill });
            let bar = Rect {
                x: rect.x,
                y: rect.y,
                w: 5.0,
                h: rect.h,
            };
            dl.commands.push(DrawCmd::FillRect {
                rect: bar,
                color: accent,
            });
            dl.commands.push(DrawCmd::StrokeRect {
                rect,
                color: accent,
                thickness: 1.5,
            });
            let tag = kind.to_uppercase();
            dl.commands.push(DrawCmd::DrawText {
                x: rect.x + 12.0,
                y: rect.y + (h - 9.0 * scale) * 0.5,
                text: format!("[{tag}] {text}"),
                color: theme.text,
                scale: 0.9 * scale,
            });
            let dismiss_w = (32.0 * scale).max(28.0);
            let dismiss_x = if theme.direction == TextDirection::Rtl {
                rect.x + 8.0
            } else {
                (rect.x + rect.w - dismiss_w - 6.0).max(rect.x + 8.0)
            };
            let dismiss_rect = Rect {
                x: dismiss_x,
                y: rect.y + 4.0,
                w: dismiss_w,
                h: (h - 8.0).max(20.0),
            };
            let dismiss_key = format!("{}_dismiss", node.key);
            let dismiss_focused = focused_key == Some(dismiss_key.as_str());
            dl.commands.push(DrawCmd::FillRect {
                rect: dismiss_rect,
                color: theme.bg,
            });
            dl.commands.push(DrawCmd::StrokeRect {
                rect: dismiss_rect,
                color: if dismiss_focused {
                    theme.focus_ring
                } else {
                    theme.border
                },
                thickness: if dismiss_focused { 2.5 } else { 1.0 },
            });
            dl.commands.push(DrawCmd::DrawText {
                x: dismiss_rect.x + 8.0,
                y: dismiss_rect.y + (dismiss_rect.h - 8.0 * scale) * 0.5,
                text: "x".to_string(),
                color: theme.text,
                scale: 0.85 * scale,
            });
            dl.hit_regions.push(HitRegion {
                key: dismiss_key.clone(),
                rect: dismiss_rect,
                action_id: Some(dismiss_action_id.clone()),
                input_id: None,
                focusable: true,
            });
            let role = if matches!(kind.as_str(), "error" | "warning") {
                SemanticRole::Alert
            } else {
                SemanticRole::Status
            };
            dl.semantics.nodes.push(SemanticNode {
                key: node.key.clone(),
                role,
                name: text.clone(),
                value: Some(kind.clone()),
                focusable: false,
                focused: false,
                enabled: true,
                bounds: rect,
                action_id: Some(dismiss_action_id.clone()),
            });
            dl.semantics.nodes.push(SemanticNode {
                key: dismiss_key,
                role: SemanticRole::Button,
                name: format!("Dismiss {text}"),
                value: None,
                focusable: true,
                focused: dismiss_focused,
                enabled: true,
                bounds: dismiss_rect,
                action_id: Some(dismiss_action_id.clone()),
            });
            h
        }
        UiNodeKind::StatusDot { label, level } => {
            let h = (32.0 * scale).max(28.0);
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
            let norm_level = level.to_ascii_lowercase();
            let dot_color = if theme.high_contrast {
                theme.text
            } else {
                match norm_level.as_str() {
                    "ok" | "healthy" | "online" => Color::rgb(22, 163, 74),
                    "warn" | "warning" | "degraded" => Color::rgb(217, 119, 6),
                    "error" | "down" | "critical" => Color::rgb(220, 38, 38),
                    _ => theme.primary,
                }
            };
            let dot_size = (10.0 * scale).clamp(8.0, 18.0);
            let dot_y = rect.y + (h - dot_size) * 0.5;
            let (dot_x, text_x) = if theme.direction == TextDirection::Rtl {
                (rect.x + rect.w - 12.0 - dot_size, rect.x + 12.0)
            } else {
                (rect.x + 12.0, rect.x + 12.0 + dot_size + 8.0)
            };
            dl.commands.push(DrawCmd::FillRect {
                rect: Rect {
                    x: dot_x,
                    y: dot_y,
                    w: dot_size,
                    h: dot_size,
                },
                color: dot_color,
            });
            dl.commands.push(DrawCmd::DrawText {
                x: text_x,
                y: rect.y + (h - 8.0 * scale) * 0.5,
                text: format!("{label} [{level}]"),
                color: theme.text,
                scale: 0.9 * scale,
            });
            dl.semantics.nodes.push(SemanticNode {
                key: node.key.clone(),
                role: SemanticRole::Status,
                name: label.clone(),
                value: Some(level.clone()),
                focusable: false,
                focused: false,
                enabled: true,
                bounds: rect,
                action_id: None,
            });
            h
        }
        UiNodeKind::Callout { kind, title, body } => {
            let h = (58.0 * scale).max(52.0);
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
            let norm_kind = kind.to_ascii_lowercase();
            let (accent_col, role) = match norm_kind.as_str() {
                "error" | "danger" | "critical" => (Color::rgb(220, 38, 38), SemanticRole::Alert),
                "warn" | "warning" => (Color::rgb(217, 119, 6), SemanticRole::Alert),
                "success" | "ok" => (Color::rgb(22, 163, 74), SemanticRole::Status),
                _ => (theme.primary, SemanticRole::Status),
            };
            let strip_col = if theme.high_contrast {
                theme.text
            } else {
                accent_col
            };
            let strip_w = 5.0f32;
            let (strip_x, text_x) = if theme.direction == TextDirection::Rtl {
                (rect.x + rect.w - 1.0 - strip_w, rect.x + 12.0)
            } else {
                (rect.x + 1.0, rect.x + 14.0)
            };
            dl.commands.push(DrawCmd::FillRect {
                rect: Rect {
                    x: strip_x,
                    y: rect.y + 1.0,
                    w: strip_w,
                    h: (h - 2.0).max(4.0),
                },
                color: strip_col,
            });
            dl.commands.push(DrawCmd::DrawText {
                x: text_x,
                y: rect.y + 10.0,
                text: format!("[{kind}] {title}"),
                color: if theme.high_contrast {
                    theme.text
                } else {
                    accent_col
                },
                scale: 0.92 * scale,
            });
            dl.commands.push(DrawCmd::DrawText {
                x: text_x,
                y: rect.y + 32.0 * scale,
                text: body.clone(),
                color: theme.text,
                scale: 0.85 * scale,
            });
            dl.semantics.nodes.push(SemanticNode {
                key: node.key.clone(),
                role,
                name: title.clone(),
                value: Some(format!("[{kind}] {body}")),
                focusable: false,
                focused: false,
                enabled: true,
                bounds: rect,
                action_id: None,
            });
            h
        }
        _ => 0.0,
    }
}

#[inline(never)]
fn render_nav_and_data_widget(
    node: &UiNode,
    avail: Rect,
    theme: &Theme,
    focused_key: Option<&str>,
    dl: &mut DisplayList,
    scale: f32,
) -> f32 {
    match &node.kind {
        UiNodeKind::Tabs {
            labels,
            active,
            action_prefix,
        } => {
            let h = (36.0 * scale).max(36.0);
            let rect = Rect {
                x: avail.x,
                y: avail.y,
                w: avail.w,
                h,
            };
            dl.semantics.nodes.push(SemanticNode {
                key: node.key.clone(),
                role: SemanticRole::TabList,
                name: "Tabs".to_string(),
                value: Some(active.to_string()),
                focusable: false,
                focused: false,
                enabled: true,
                bounds: rect,
                action_id: None,
            });
            let count = labels.len().max(1);
            let gap = 6.0;
            let tab_w = ((avail.w - gap * ((count - 1) as f32)) / (count as f32)).max(48.0);
            for (idx, lbl) in labels.iter().enumerate() {
                let tab_key = format!("{}_tab_{idx}", node.key);
                let tab_action = format!("{action_prefix}{idx}");
                let is_sel = idx == *active;
                let tab_focused = focused_key == Some(tab_key.as_str());
                let x = if theme.direction == TextDirection::Rtl {
                    avail.x + avail.w - ((idx + 1) as f32) * tab_w - (idx as f32) * gap
                } else {
                    avail.x + (idx as f32) * (tab_w + gap)
                };
                let tab_rect = Rect {
                    x,
                    y: avail.y,
                    w: tab_w,
                    h,
                };
                dl.commands.push(DrawCmd::FillRect {
                    rect: tab_rect,
                    color: if is_sel { theme.primary } else { theme.surface },
                });
                dl.commands.push(DrawCmd::StrokeRect {
                    rect: tab_rect,
                    color: if tab_focused {
                        theme.focus_ring
                    } else if is_sel {
                        theme.primary
                    } else {
                        theme.border
                    },
                    thickness: if tab_focused { 2.5 } else { 1.0 },
                });
                let text_color = if is_sel && theme.high_contrast {
                    Color::rgb(0, 0, 0)
                } else {
                    theme.text
                };
                dl.commands.push(DrawCmd::DrawText {
                    x: tab_rect.x + 10.0,
                    y: tab_rect.y + (h - 8.0 * scale) * 0.5,
                    text: lbl.clone(),
                    color: text_color,
                    scale: 0.95 * scale,
                });
                dl.hit_regions.push(HitRegion {
                    key: tab_key.clone(),
                    rect: tab_rect,
                    action_id: Some(tab_action.clone()),
                    input_id: None,
                    focusable: true,
                });
                dl.semantics.nodes.push(SemanticNode {
                    key: tab_key,
                    role: SemanticRole::Tab,
                    name: lbl.clone(),
                    value: Some(if is_sel { "selected" } else { "unselected" }.to_string()),
                    focusable: true,
                    focused: tab_focused,
                    enabled: true,
                    bounds: tab_rect,
                    action_id: Some(tab_action),
                });
            }
            h
        }
        UiNodeKind::VirtualList {
            label,
            total_items,
            row_height,
            scroll_offset,
            viewport_height,
            visible_start,
            visible_rows,
        } => {
            let vp_h = viewport_height.min(avail.h.max(*row_height));
            let rect = Rect {
                x: avail.x,
                y: avail.y,
                w: avail.w,
                h: vp_h,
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
            dl.semantics.nodes.push(SemanticNode {
                key: node.key.clone(),
                role: SemanticRole::List,
                name: format!("{label} ({total_items} items)"),
                value: Some(format!("offset={scroll_offset:.0}")),
                focusable: false,
                focused: false,
                enabled: true,
                bounds: rect,
                action_id: None,
            });

            dl.commands.push(DrawCmd::PushClip { rect });
            for (idx, row) in visible_rows.iter().enumerate() {
                dl.materialized_nodes += 1;
                let absolute_idx = *visible_start + idx;
                let ry = rect.y + (absolute_idx as f32) * *row_height - *scroll_offset;
                if ry + *row_height < rect.y || ry > rect.y + rect.h {
                    continue;
                }
                let row_rect = Rect {
                    x: rect.x + 2.0,
                    y: ry,
                    w: (rect.w - 4.0).max(0.0),
                    h: (*row_height - 2.0).max(16.0),
                };
                let row_bg = if absolute_idx % 2 == 0 {
                    theme.surface
                } else {
                    theme.bg
                };
                let row_focused = focused_key == Some(row.key.as_str());
                dl.commands.push(DrawCmd::FillRect {
                    rect: row_rect,
                    color: row_bg,
                });
                if row_focused {
                    dl.commands.push(DrawCmd::StrokeRect {
                        rect: row_rect,
                        color: theme.focus_ring,
                        thickness: 2.0,
                    });
                }
                dl.commands.push(DrawCmd::DrawText {
                    x: row_rect.x + 8.0,
                    y: row_rect.y + 6.0,
                    text: row.primary_text.clone(),
                    color: theme.text,
                    scale: 1.0 * scale,
                });
                if !row.secondary_text.is_empty() {
                    dl.commands.push(DrawCmd::DrawText {
                        x: row_rect.x + row_rect.w * 0.55,
                        y: row_rect.y + 6.0,
                        text: row.secondary_text.clone(),
                        color: theme.muted_text,
                        scale: 1.0 * scale,
                    });
                }
                if let Some(act) = &row.action_id {
                    dl.hit_regions.push(HitRegion {
                        key: row.key.clone(),
                        rect: row_rect,
                        action_id: Some(act.clone()),
                        input_id: None,
                        focusable: true,
                    });
                }
                dl.semantics.nodes.push(SemanticNode {
                    key: row.key.clone(),
                    role: SemanticRole::ListItem,
                    name: row.primary_text.clone(),
                    value: Some(row.secondary_text.clone()),
                    focusable: row.action_id.is_some(),
                    focused: row_focused,
                    enabled: true,
                    bounds: row_rect,
                    action_id: row.action_id.clone(),
                });
            }
            dl.commands.push(DrawCmd::PopClip);
            vp_h
        }
        UiNodeKind::Select {
            label,
            options,
            selected,
            action_prefix,
        } => {
            let h = (40.0 * scale).max(36.0);
            let rect = Rect {
                x: avail.x,
                y: avail.y,
                w: avail.w,
                h,
            };
            let is_focused = focused_key == Some(node.key.as_str());
            let current_text = options
                .get(*selected)
                .map(String::as_str)
                .unwrap_or("(vacio)");
            let (next_action, prev_action) = if options.is_empty() {
                (None, None)
            } else {
                let next_idx = (*selected + 1) % options.len();
                let prev_idx = if *selected == 0 {
                    options.len() - 1
                } else {
                    *selected - 1
                };
                (
                    Some(format!("{action_prefix}{next_idx}")),
                    Some(format!("{action_prefix}{prev_idx}")),
                )
            };
            dl.commands.push(DrawCmd::FillRect {
                rect,
                color: theme.surface,
            });
            dl.commands.push(DrawCmd::StrokeRect {
                rect,
                color: if is_focused {
                    theme.focus_ring
                } else {
                    theme.border
                },
                thickness: if is_focused { 2.5 } else { 1.2 },
            });
            let display_text = if theme.direction == TextDirection::Rtl {
                format!("v {current_text} :{label}")
            } else {
                format!("{label}: {current_text} [v]")
            };
            dl.commands.push(DrawCmd::DrawText {
                x: rect.x + 12.0,
                y: rect.y + (h - 8.0 * scale) * 0.5,
                text: display_text,
                color: theme.text,
                scale: 0.95 * scale,
            });
            if let Some(prev) = prev_action {
                dl.semantics.reverse_actions.insert(node.key.clone(), prev);
            }
            dl.hit_regions.push(HitRegion {
                key: node.key.clone(),
                rect,
                action_id: next_action.clone(),
                input_id: None,
                focusable: true,
            });
            dl.semantics.nodes.push(SemanticNode {
                key: node.key.clone(),
                role: SemanticRole::ComboBox,
                name: label.clone(),
                value: Some(current_text.to_string()),
                focusable: true,
                focused: is_focused,
                enabled: !options.is_empty(),
                bounds: rect,
                action_id: next_action,
            });
            h
        }
        UiNodeKind::Table { headers, rows } => {
            let cols = headers.len().max(1);
            let header_h = (30.0 * scale).max(28.0);
            let row_h = (26.0 * scale).max(24.0);
            let visible_rows = rows.len().min(64);
            let total_h = header_h + (visible_rows.max(1) as f32) * row_h + 4.0;
            let rect = Rect {
                x: avail.x,
                y: avail.y,
                w: avail.w,
                h: total_h,
            };
            dl.commands.push(DrawCmd::FillRect {
                rect,
                color: theme.bg,
            });
            dl.commands.push(DrawCmd::PushClip { rect });
            let header_rect = Rect {
                x: rect.x,
                y: rect.y,
                w: rect.w,
                h: header_h,
            };
            dl.commands.push(DrawCmd::FillRect {
                rect: header_rect,
                color: theme.surface,
            });
            let col_w = (rect.w / cols as f32).max(40.0);
            for (c_idx, h_text) in headers.iter().enumerate() {
                let visual_col = if theme.direction == TextDirection::Rtl {
                    cols - 1 - c_idx
                } else {
                    c_idx
                };
                let cx = rect.x + (visual_col as f32) * col_w + 8.0;
                dl.commands.push(DrawCmd::DrawText {
                    x: cx,
                    y: rect.y + (header_h - 8.0 * scale) * 0.5,
                    text: h_text.clone(),
                    color: theme.primary,
                    scale: 0.9 * scale,
                });
            }
            dl.semantics.nodes.push(SemanticNode {
                key: node.key.clone(),
                role: SemanticRole::Table,
                name: format!("Table ({cols}x{})", rows.len()),
                value: Some(headers.join(" | ")),
                focusable: false,
                focused: false,
                enabled: true,
                bounds: rect,
                action_id: None,
            });
            for (r_idx, row_str) in rows.iter().take(visible_rows).enumerate() {
                let ry = rect.y + header_h + (r_idx as f32) * row_h;
                let row_rect = Rect {
                    x: rect.x,
                    y: ry,
                    w: rect.w,
                    h: row_h,
                };
                if r_idx % 2 == 1 {
                    dl.commands.push(DrawCmd::FillRect {
                        rect: row_rect,
                        color: theme.surface,
                    });
                }
                dl.semantics.nodes.push(SemanticNode {
                    key: format!("{}_r{r_idx}", node.key),
                    role: SemanticRole::Row,
                    name: format!("Row {}", r_idx + 1),
                    value: Some(row_str.clone()),
                    focusable: false,
                    focused: false,
                    enabled: true,
                    bounds: row_rect,
                    action_id: None,
                });
                let cells: Vec<&str> = row_str.split('|').map(str::trim).collect();
                for c_idx in 0..cols {
                    let cell_val = cells.get(c_idx).copied().unwrap_or("");
                    let visual_col = if theme.direction == TextDirection::Rtl {
                        cols - 1 - c_idx
                    } else {
                        c_idx
                    };
                    let cell_rect = Rect {
                        x: rect.x + (visual_col as f32) * col_w,
                        y: ry,
                        w: col_w,
                        h: row_h,
                    };
                    dl.commands.push(DrawCmd::DrawText {
                        x: cell_rect.x + 8.0,
                        y: ry + (row_h - 8.0 * scale) * 0.5,
                        text: cell_val.to_string(),
                        color: theme.text,
                        scale: 0.85 * scale,
                    });
                    let hdr = headers.get(c_idx).map(String::as_str).unwrap_or("Col");
                    dl.semantics.nodes.push(SemanticNode {
                        key: format!("{}_r{r_idx}_c{c_idx}", node.key),
                        role: SemanticRole::Cell,
                        name: format!("{hdr}: {cell_val}"),
                        value: Some(cell_val.to_string()),
                        focusable: false,
                        focused: false,
                        enabled: true,
                        bounds: cell_rect,
                        action_id: None,
                    });
                }
            }
            dl.commands.push(DrawCmd::PopClip);
            dl.commands.push(DrawCmd::StrokeRect {
                rect,
                color: theme.border,
                thickness: if theme.high_contrast { 2.0 } else { 1.0 },
            });
            total_h
        }
        UiNodeKind::CodeBlock { text } => {
            let lines: Vec<&str> = if text.is_empty() {
                vec![""]
            } else {
                text.lines().take(32).collect()
            };
            let line_h = (18.0 * scale).max(16.0);
            let pad = 10.0 * scale;
            let total_h = (lines.len().max(1) as f32) * line_h + 2.0 * pad;
            let rect = Rect {
                x: avail.x,
                y: avail.y,
                w: avail.w,
                h: total_h,
            };
            let code_bg = if theme.high_contrast {
                Color::rgb(0, 0, 0)
            } else {
                Color::rgb(16, 20, 28)
            };
            dl.commands.push(DrawCmd::FillRect {
                rect,
                color: code_bg,
            });
            dl.commands.push(DrawCmd::PushClip { rect });
            let gutter_w = 34.0 * scale;
            for (idx, line) in lines.iter().enumerate() {
                let ly = rect.y + pad + (idx as f32) * line_h;
                dl.commands.push(DrawCmd::DrawText {
                    x: rect.x + 8.0,
                    y: ly,
                    text: format!("{:>2}", idx + 1),
                    color: theme.muted_text,
                    scale: 0.8 * scale,
                });
                dl.commands.push(DrawCmd::DrawText {
                    x: rect.x + gutter_w + 8.0,
                    y: ly,
                    text: (*line).to_string(),
                    color: theme.text,
                    scale: 0.85 * scale,
                });
            }
            dl.commands.push(DrawCmd::PopClip);
            dl.commands.push(DrawCmd::StrokeRect {
                rect,
                color: theme.border,
                thickness: if theme.high_contrast { 2.0 } else { 1.0 },
            });
            dl.semantics.nodes.push(SemanticNode {
                key: node.key.clone(),
                role: SemanticRole::Code,
                name: format!("Code ({} lines)", lines.len()),
                value: Some(text.clone()),
                focusable: false,
                focused: false,
                enabled: true,
                bounds: rect,
                action_id: None,
            });
            total_h
        }
        UiNodeKind::Breadcrumb {
            items,
            action_prefix,
        } => {
            let h = (34.0 * scale).max(32.0);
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
            dl.semantics.nodes.push(SemanticNode {
                key: node.key.clone(),
                role: SemanticRole::Navigation,
                name: "Breadcrumb".to_string(),
                value: items.last().cloned(),
                focusable: false,
                focused: false,
                enabled: true,
                bounds: rect,
                action_id: None,
            });
            if !items.is_empty() {
                let count = items.len();
                let pad = 8.0;
                let gap = 4.0;
                let sep_w = (14.0 * scale).max(12.0);
                let total_sep = if count > 1 {
                    ((count - 1) as f32) * (sep_w + 2.0 * gap)
                } else {
                    0.0
                };
                let slot_w = (((avail.w - 2.0 * pad - total_sep) / (count as f32)).max(44.0))
                    .min(180.0 * scale);
                let step = slot_w + sep_w + 2.0 * gap;
                let item_h = (h - 6.0).max(20.0);
                for (idx, lbl) in items.iter().enumerate() {
                    let is_last = idx + 1 == count;
                    let item_key = format!("{}_crumb_{idx}", node.key);
                    let item_focused = focused_key == Some(item_key.as_str());
                    let x = if theme.direction == TextDirection::Rtl {
                        avail.x + avail.w - pad - slot_w - (idx as f32) * step
                    } else {
                        avail.x + pad + (idx as f32) * step
                    };
                    let item_rect = Rect {
                        x,
                        y: avail.y + 3.0,
                        w: slot_w,
                        h: item_h,
                    };
                    if !is_last {
                        let act = format!("{action_prefix}{idx}");
                        dl.commands.push(DrawCmd::FillRect {
                            rect: item_rect,
                            color: theme.bg,
                        });
                        dl.commands.push(DrawCmd::StrokeRect {
                            rect: item_rect,
                            color: if item_focused {
                                theme.focus_ring
                            } else {
                                theme.border
                            },
                            thickness: if item_focused { 2.5 } else { 1.0 },
                        });
                        dl.commands.push(DrawCmd::DrawText {
                            x: item_rect.x + 6.0,
                            y: item_rect.y + (item_h - 8.0 * scale) * 0.5,
                            text: lbl.clone(),
                            color: if theme.high_contrast {
                                theme.text
                            } else {
                                theme.primary
                            },
                            scale: 0.9 * scale,
                        });
                        dl.hit_regions.push(HitRegion {
                            key: item_key.clone(),
                            rect: item_rect,
                            action_id: Some(act.clone()),
                            input_id: None,
                            focusable: true,
                        });
                        dl.semantics.nodes.push(SemanticNode {
                            key: item_key,
                            role: SemanticRole::Button,
                            name: lbl.clone(),
                            value: None,
                            focusable: true,
                            focused: item_focused,
                            enabled: true,
                            bounds: item_rect,
                            action_id: Some(act),
                        });
                        let sep_x = if theme.direction == TextDirection::Rtl {
                            x - gap - sep_w
                        } else {
                            x + slot_w + gap
                        };
                        dl.commands.push(DrawCmd::DrawText {
                            x: sep_x + 2.0,
                            y: avail.y + (h - 8.0 * scale) * 0.5,
                            text: if theme.direction == TextDirection::Rtl {
                                "<".to_string()
                            } else {
                                ">".to_string()
                            },
                            color: theme.muted_text,
                            scale: 0.9 * scale,
                        });
                    } else {
                        dl.commands.push(DrawCmd::DrawText {
                            x: item_rect.x + 6.0,
                            y: item_rect.y + (item_h - 8.0 * scale) * 0.5,
                            text: lbl.clone(),
                            color: theme.text,
                            scale: 0.92 * scale,
                        });
                        dl.semantics.nodes.push(SemanticNode {
                            key: item_key,
                            role: SemanticRole::Text,
                            name: lbl.clone(),
                            value: Some("current".to_string()),
                            focusable: false,
                            focused: false,
                            enabled: true,
                            bounds: item_rect,
                            action_id: None,
                        });
                    }
                }
            }
            h
        }
        UiNodeKind::Pagination {
            page,
            total_pages,
            action_prefix,
        } => {
            let h = (38.0 * scale).max(34.0);
            let rect = Rect {
                x: avail.x,
                y: avail.y,
                w: avail.w,
                h,
            };
            let total = (*total_pages).max(1);
            let cur = (*page).clamp(1, total);
            let can_prev = cur > 1;
            let can_next = cur < total;
            dl.commands.push(DrawCmd::FillRect {
                rect,
                color: theme.surface,
            });
            dl.commands.push(DrawCmd::StrokeRect {
                rect,
                color: theme.border,
                thickness: 1.0,
            });
            dl.semantics.nodes.push(SemanticNode {
                key: node.key.clone(),
                role: SemanticRole::Navigation,
                name: "Pagination".to_string(),
                value: Some(format!("{cur}/{total}")),
                focusable: false,
                focused: false,
                enabled: true,
                bounds: rect,
                action_id: None,
            });
            let pad = 8.0;
            let btn_w = (88.0 * scale).min((avail.w * 0.28).max(56.0));
            let btn_h = (h - 8.0).max(22.0);
            let (prev_x, next_x) = if theme.direction == TextDirection::Rtl {
                let nx = rect.x + pad;
                let px = (rect.x + rect.w - pad - btn_w).max(nx + btn_w + 8.0);
                (px, nx)
            } else {
                let px = rect.x + pad;
                let nx = (rect.x + rect.w - pad - btn_w).max(px + btn_w + 8.0);
                (px, nx)
            };
            let prev_rect = Rect {
                x: prev_x,
                y: rect.y + 4.0,
                w: btn_w,
                h: btn_h,
            };
            let next_rect = Rect {
                x: next_x,
                y: rect.y + 4.0,
                w: btn_w,
                h: btn_h,
            };
            let prev_key = format!("{}_prev", node.key);
            let next_key = format!("{}_next", node.key);
            let prev_act = format!("{action_prefix}prev");
            let next_act = format!("{action_prefix}next");
            let prev_focused = can_prev && focused_key == Some(prev_key.as_str());
            let next_focused = can_next && focused_key == Some(next_key.as_str());

            for (key, label, act, enabled, is_focused, brect) in [
                (
                    prev_key,
                    "Prev",
                    prev_act,
                    can_prev,
                    prev_focused,
                    prev_rect,
                ),
                (
                    next_key,
                    "Next",
                    next_act,
                    can_next,
                    next_focused,
                    next_rect,
                ),
            ] {
                dl.commands.push(DrawCmd::FillRect {
                    rect: brect,
                    color: if enabled { theme.primary } else { theme.bg },
                });
                dl.commands.push(DrawCmd::StrokeRect {
                    rect: brect,
                    color: if is_focused {
                        theme.focus_ring
                    } else {
                        theme.border
                    },
                    thickness: if is_focused { 2.5 } else { 1.0 },
                });
                let fg = if !enabled {
                    theme.muted_text
                } else if theme.high_contrast {
                    Color::rgb(0, 0, 0)
                } else {
                    theme.text
                };
                dl.commands.push(DrawCmd::DrawText {
                    x: brect.x + 12.0,
                    y: brect.y + (btn_h - 8.0 * scale) * 0.5,
                    text: label.to_string(),
                    color: fg,
                    scale: 0.9 * scale,
                });
                if enabled {
                    dl.hit_regions.push(HitRegion {
                        key: key.clone(),
                        rect: brect,
                        action_id: Some(act.clone()),
                        input_id: None,
                        focusable: true,
                    });
                }
                dl.semantics.nodes.push(SemanticNode {
                    key,
                    role: SemanticRole::Button,
                    name: label.to_string(),
                    value: None,
                    focusable: enabled,
                    focused: is_focused,
                    enabled,
                    bounds: brect,
                    action_id: Some(act),
                });
            }

            let status_text = format!("Page {cur} / {total}");
            let mid_x = rect.x + pad + btn_w + 8.0;
            let mid_w = (rect.w - 2.0 * (pad + btn_w + 8.0)).max(40.0);
            let status_rect = Rect {
                x: mid_x,
                y: rect.y + 4.0,
                w: mid_w,
                h: btn_h,
            };
            dl.commands.push(DrawCmd::DrawText {
                x: status_rect.x + (mid_w * 0.25).max(4.0),
                y: rect.y + (h - 8.0 * scale) * 0.5,
                text: status_text.clone(),
                color: theme.text,
                scale: 0.9 * scale,
            });
            dl.semantics.nodes.push(SemanticNode {
                key: format!("{}_status", node.key),
                role: SemanticRole::Text,
                name: status_text,
                value: None,
                focusable: false,
                focused: false,
                enabled: true,
                bounds: status_rect,
                action_id: None,
            });
            h
        }
        UiNodeKind::Stepper {
            steps,
            active_step,
            action_prefix,
        } => {
            let h = (44.0 * scale).max(40.0);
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
            let count = steps.len().max(1);
            let cur = (*active_step).min(count - 1);
            dl.semantics.nodes.push(SemanticNode {
                key: node.key.clone(),
                role: SemanticRole::List,
                name: "Stepper".to_string(),
                value: Some(format!("{}/{count}", cur + 1)),
                focusable: false,
                focused: false,
                enabled: true,
                bounds: rect,
                action_id: None,
            });
            if !steps.is_empty() {
                let pad = 6.0;
                let gap = 6.0;
                let slot_w =
                    ((avail.w - 2.0 * pad - gap * ((count - 1) as f32)) / (count as f32)).max(48.0);
                let item_h = (h - 8.0).max(24.0);
                for (idx, lbl) in steps.iter().enumerate() {
                    let step_key = format!("{}_step_{idx}", node.key);
                    let act = format!("{action_prefix}{idx}");
                    let status = if idx < cur {
                        "completed"
                    } else if idx == cur {
                        "current"
                    } else {
                        "upcoming"
                    };
                    let glyph = if idx < cur {
                        "[v]"
                    } else if idx == cur {
                        "[*]"
                    } else {
                        "[ ]"
                    };
                    let is_focused = focused_key == Some(step_key.as_str());
                    let x = if theme.direction == TextDirection::Rtl {
                        avail.x + avail.w - pad - ((idx + 1) as f32) * slot_w - (idx as f32) * gap
                    } else {
                        avail.x + pad + (idx as f32) * (slot_w + gap)
                    };
                    let step_rect = Rect {
                        x,
                        y: avail.y + 4.0,
                        w: slot_w,
                        h: item_h,
                    };
                    let fill = if idx == cur { theme.primary } else { theme.bg };
                    dl.commands.push(DrawCmd::FillRect {
                        rect: step_rect,
                        color: fill,
                    });
                    dl.commands.push(DrawCmd::StrokeRect {
                        rect: step_rect,
                        color: if is_focused {
                            theme.focus_ring
                        } else if idx <= cur {
                            theme.primary
                        } else {
                            theme.border
                        },
                        thickness: if is_focused { 2.5 } else { 1.0 },
                    });
                    let fg = if idx == cur && theme.high_contrast {
                        Color::rgb(0, 0, 0)
                    } else if idx > cur {
                        theme.muted_text
                    } else {
                        theme.text
                    };
                    dl.commands.push(DrawCmd::DrawText {
                        x: step_rect.x + 8.0,
                        y: step_rect.y + (item_h - 8.0 * scale) * 0.5,
                        text: format!("{glyph} {}. {lbl}", idx + 1),
                        color: fg,
                        scale: 0.88 * scale,
                    });
                    dl.hit_regions.push(HitRegion {
                        key: step_key.clone(),
                        rect: step_rect,
                        action_id: Some(act.clone()),
                        input_id: None,
                        focusable: true,
                    });
                    dl.semantics.nodes.push(SemanticNode {
                        key: step_key,
                        role: SemanticRole::Button,
                        name: lbl.clone(),
                        value: Some(status.to_string()),
                        focusable: true,
                        focused: is_focused,
                        enabled: true,
                        bounds: step_rect,
                        action_id: Some(act),
                    });
                }
            }
            h
        }
        UiNodeKind::TreeView {
            label,
            nodes,
            selected,
            action_prefix,
        } => {
            let header_h = (28.0 * scale).max(26.0);
            let row_h = (26.0 * scale).max(24.0);
            let visible_count = nodes.len().clamp(1, 64);
            let total_h = header_h + (visible_count as f32) * row_h + 6.0;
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
                text: label.clone(),
                color: theme.muted_text,
                scale: 0.88 * scale,
            });
            let sel = if nodes.is_empty() {
                0
            } else {
                (*selected).min(nodes.len() - 1)
            };
            dl.semantics.nodes.push(SemanticNode {
                key: node.key.clone(),
                role: SemanticRole::Tree,
                name: label.clone(),
                value: Some(sel.to_string()),
                focusable: false,
                focused: false,
                enabled: true,
                bounds: rect,
                action_id: None,
            });
            for (idx, raw) in nodes.iter().take(64).enumerate() {
                let (depth, display_name) = match raw.split_once('|') {
                    Some((d_str, rest)) => (
                        d_str.trim().parse::<usize>().unwrap_or(0).min(6),
                        rest.trim(),
                    ),
                    None => (0, raw.as_str()),
                };
                let indent_px = (depth as f32) * 16.0 * scale;
                let item_key = format!("{}_item_{idx}", node.key);
                let act = format!("{action_prefix}{idx}");
                let is_sel = idx == sel;
                let is_focused = focused_key == Some(item_key.as_str());
                let row_y = rect.y + header_h + (idx as f32) * row_h + 2.0;
                let row_rect = Rect {
                    x: rect.x + 4.0,
                    y: row_y,
                    w: (rect.w - 8.0).max(20.0),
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
                let text_x = if theme.direction == TextDirection::Rtl {
                    (row_rect.x + row_rect.w - 10.0 - indent_px).max(row_rect.x + 6.0)
                } else {
                    row_rect.x + 10.0 + indent_px
                };
                let prefix_glyph = if depth == 0 { "[-] " } else { "|- " };
                let fg = if is_sel && theme.high_contrast {
                    Color::rgb(0, 0, 0)
                } else {
                    theme.text
                };
                dl.commands.push(DrawCmd::DrawText {
                    x: text_x,
                    y: row_rect.y + (row_rect.h - 8.0 * scale) * 0.5,
                    text: format!("{prefix_glyph}{display_name}"),
                    color: fg,
                    scale: 0.88 * scale,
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
                    role: SemanticRole::TreeItem,
                    name: display_name.to_string(),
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
        UiNodeKind::KeyValueList { title, pairs } => {
            let header_h = (28.0 * scale).max(26.0);
            let row_h = (24.0 * scale).max(22.0);
            let shown_rows = pairs.len().clamp(1, 32);
            let total_h = header_h + (shown_rows as f32) * row_h + 6.0;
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
                value: Some(format!("{} items", pairs.len())),
                focusable: false,
                focused: false,
                enabled: true,
                bounds: rect,
                action_id: None,
            });
            let half_w = ((rect.w - 20.0) * 0.5).max(40.0);
            let (key_x, val_x) = if theme.direction == TextDirection::Rtl {
                (rect.x + 10.0 + half_w, rect.x + 10.0)
            } else {
                (rect.x + 10.0, rect.x + 10.0 + half_w)
            };
            for (idx, raw) in pairs.iter().take(32).enumerate() {
                let (k_str, v_str) = match raw.split_once('|') {
                    Some((k, v)) => (k.trim(), v.trim()),
                    None => (raw.as_str(), ""),
                };
                let row_y = rect.y + header_h + (idx as f32) * row_h + 2.0;
                let row_rect = Rect {
                    x: rect.x + 4.0,
                    y: row_y,
                    w: (rect.w - 8.0).max(20.0),
                    h: (row_h - 2.0).max(18.0),
                };
                if idx % 2 == 1 {
                    dl.commands.push(DrawCmd::FillRect {
                        rect: row_rect,
                        color: theme.bg,
                    });
                }
                let text_y = row_rect.y + (row_rect.h - 8.0 * scale) * 0.5;
                dl.commands.push(DrawCmd::DrawText {
                    x: key_x,
                    y: text_y,
                    text: k_str.to_string(),
                    color: theme.muted_text,
                    scale: 0.85 * scale,
                });
                dl.commands.push(DrawCmd::DrawText {
                    x: val_x,
                    y: text_y,
                    text: v_str.to_string(),
                    color: theme.text,
                    scale: 0.85 * scale,
                });
                dl.semantics.nodes.push(SemanticNode {
                    key: format!("{}_kv_{idx}", node.key),
                    role: SemanticRole::ListItem,
                    name: k_str.to_string(),
                    value: Some(v_str.to_string()),
                    focusable: false,
                    focused: false,
                    enabled: true,
                    bounds: row_rect,
                    action_id: None,
                });
            }
            total_h
        }
        UiNodeKind::Timeline { title, events } => {
            let header_h = (28.0 * scale).max(26.0);
            let row_h = (30.0 * scale).max(26.0);
            let shown = events.len().clamp(1, 32);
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
                value: Some(format!("{} events", events.len())),
                focusable: false,
                focused: false,
                enabled: true,
                bounds: rect,
                action_id: None,
            });
            let dot_sz = (10.0 * scale).clamp(8.0, 14.0);
            let (rail_x, text_x) = if theme.direction == TextDirection::Rtl {
                (rect.x + rect.w - 18.0, rect.x + 12.0)
            } else {
                (rect.x + 18.0, rect.x + 34.0)
            };
            if !events.is_empty() {
                dl.commands.push(DrawCmd::FillRect {
                    rect: Rect {
                        x: rail_x - 1.0,
                        y: rect.y + header_h + 6.0,
                        w: 2.0,
                        h: ((shown as f32) * row_h - 8.0).max(4.0),
                    },
                    color: theme.border,
                });
            }
            for (idx, raw) in events.iter().take(32).enumerate() {
                let mut parts = raw.splitn(3, '|');
                let status = parts.next().unwrap_or("pending").trim();
                let ev_title = parts.next().unwrap_or(status).trim();
                let detail = parts.next().unwrap_or("").trim();
                let row_y = rect.y + header_h + (idx as f32) * row_h + 2.0;
                let row_rect = Rect {
                    x: rect.x + 4.0,
                    y: row_y,
                    w: (rect.w - 8.0).max(20.0),
                    h: (row_h - 2.0).max(20.0),
                };
                let dot_col = if theme.high_contrast {
                    theme.text
                } else {
                    match status.to_ascii_lowercase().as_str() {
                        "done" | "ok" | "completed" => Color::rgb(22, 163, 74),
                        "active" | "running" => theme.primary,
                        "error" | "failed" => Color::rgb(220, 38, 38),
                        _ => theme.muted_text,
                    }
                };
                dl.commands.push(DrawCmd::FillRect {
                    rect: Rect {
                        x: rail_x - dot_sz * 0.5,
                        y: row_rect.y + (row_rect.h - dot_sz) * 0.5,
                        w: dot_sz,
                        h: dot_sz,
                    },
                    color: dot_col,
                });
                let line_txt = if detail.is_empty() {
                    format!("[{status}] {ev_title}")
                } else {
                    format!("[{status}] {ev_title} - {detail}")
                };
                dl.commands.push(DrawCmd::DrawText {
                    x: text_x,
                    y: row_rect.y + (row_rect.h - 8.0 * scale) * 0.5,
                    text: line_txt,
                    color: theme.text,
                    scale: 0.85 * scale,
                });
                dl.semantics.nodes.push(SemanticNode {
                    key: format!("{}_ev_{idx}", node.key),
                    role: SemanticRole::ListItem,
                    name: ev_title.to_string(),
                    value: Some(if detail.is_empty() {
                        format!("[{status}]")
                    } else {
                        format!("[{status}] {detail}")
                    }),
                    focusable: false,
                    focused: false,
                    enabled: true,
                    bounds: row_rect,
                    action_id: None,
                });
            }
            total_h
        }
        UiNodeKind::LogStream { title, lines } => {
            let header_h = (28.0 * scale).max(26.0);
            let row_h = (24.0 * scale).max(22.0);
            let shown = lines.len().clamp(1, 24);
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
                value: Some(format!("{} lines", lines.len())),
                focusable: false,
                focused: false,
                enabled: true,
                bounds: rect,
                action_id: None,
            });
            let bar_w = 4.0f32;
            for (idx, raw) in lines.iter().take(24).enumerate() {
                let (lvl, msg) = match raw.split_once('|') {
                    Some((l, m)) => (l.trim(), m.trim()),
                    None => ("INFO", raw.trim()),
                };
                let row_y = rect.y + header_h + (idx as f32) * row_h + 2.0;
                let row_rect = Rect {
                    x: rect.x + 6.0,
                    y: row_y,
                    w: (rect.w - 12.0).max(20.0),
                    h: (row_h - 2.0).max(18.0),
                };
                if idx % 2 == 1 {
                    dl.commands.push(DrawCmd::FillRect {
                        rect: row_rect,
                        color: theme.bg,
                    });
                }
                let sev_col = if theme.high_contrast {
                    theme.text
                } else {
                    match lvl.to_ascii_lowercase().as_str() {
                        "error" | "err" | "fatal" => Color::rgb(220, 38, 38),
                        "warn" | "warning" => Color::rgb(217, 119, 6),
                        "ok" | "success" => Color::rgb(22, 163, 74),
                        _ => theme.primary,
                    }
                };
                let (bar_x, text_x) = if theme.direction == TextDirection::Rtl {
                    (row_rect.x + row_rect.w - bar_w - 2.0, row_rect.x + 8.0)
                } else {
                    (row_rect.x + 2.0, row_rect.x + 12.0)
                };
                dl.commands.push(DrawCmd::FillRect {
                    rect: Rect {
                        x: bar_x,
                        y: row_rect.y + 2.0,
                        w: bar_w,
                        h: (row_rect.h - 4.0).max(10.0),
                    },
                    color: sev_col,
                });
                dl.commands.push(DrawCmd::DrawText {
                    x: text_x,
                    y: row_rect.y + (row_rect.h - 8.0 * scale) * 0.5,
                    text: format!("[{lvl}] {msg}"),
                    color: theme.text,
                    scale: 0.82 * scale,
                });
                dl.semantics.nodes.push(SemanticNode {
                    key: format!("{}_log_{idx}", node.key),
                    role: SemanticRole::ListItem,
                    name: format!("[{lvl}]"),
                    value: Some(msg.to_string()),
                    focusable: false,
                    focused: false,
                    enabled: true,
                    bounds: row_rect,
                    action_id: None,
                });
            }
            total_h
        }
        UiNodeKind::DiffView { title, lines } => {
            let header_h = (28.0 * scale).max(26.0);
            let row_h = (24.0 * scale).max(22.0);
            let shown = lines.len().clamp(1, 24);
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
                value: Some(format!("{} lines", lines.len())),
                focusable: false,
                focused: false,
                enabled: true,
                bounds: rect,
                action_id: None,
            });
            let bar_w = 4.0f32;
            for (idx, line) in lines.iter().take(24).enumerate() {
                let row_y = rect.y + header_h + (idx as f32) * row_h + 2.0;
                let row_rect = Rect {
                    x: rect.x + 6.0,
                    y: row_y,
                    w: (rect.w - 12.0).max(20.0),
                    h: (row_h - 2.0).max(18.0),
                };
                let (tag, accent, tint) = if line.starts_with('+') {
                    ("ADD", Color::rgb(22, 163, 74), Color::rgb(16, 48, 30))
                } else if line.starts_with('-') {
                    ("DEL", Color::rgb(220, 38, 38), Color::rgb(56, 20, 24))
                } else {
                    ("CTX", theme.border, theme.bg)
                };
                dl.commands.push(DrawCmd::FillRect {
                    rect: row_rect,
                    color: if theme.high_contrast { theme.bg } else { tint },
                });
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
                dl.commands.push(DrawCmd::DrawText {
                    x: text_x,
                    y: row_rect.y + (row_rect.h - 8.0 * scale) * 0.5,
                    text: line.clone(),
                    color: theme.text,
                    scale: 0.82 * scale,
                });
                dl.semantics.nodes.push(SemanticNode {
                    key: format!("{}_dv_{idx}", node.key),
                    role: SemanticRole::ListItem,
                    name: tag.to_string(),
                    value: Some(line.clone()),
                    focusable: false,
                    focused: false,
                    enabled: true,
                    bounds: row_rect,
                    action_id: None,
                });
            }
            total_h
        }
        UiNodeKind::HexDump { title, rows } => {
            let header_h = (28.0 * scale).max(26.0);
            let row_h = (22.0 * scale).max(20.0);
            let visible = rows.len().clamp(1, 16);
            let total_h = header_h + (visible as f32) * row_h + 10.0;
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
                text: format!("{title} ({} rows)", rows.len()),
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
            let inner_x = rect.x + 6.0;
            let inner_w = (rect.w - 12.0).max(60.0);
            let off_w = (58.0 * scale).min(inner_w * 0.28);
            let rem_w = (inner_w - off_w - 8.0).max(24.0);
            let hex_w = rem_w * 0.62;
            let asc_w = (rem_w - hex_w - 4.0).max(16.0);
            for (idx, raw) in rows.iter().take(16).enumerate() {
                let mut parts = raw.split('|');
                let offset = parts.next().unwrap_or("0000").trim();
                let hex_bytes = parts.next().unwrap_or("").trim();
                let ascii = parts.next().unwrap_or("").trim();
                let row_y = rect.y + header_h + (idx as f32) * row_h + 2.0;
                let row_rect = Rect {
                    x: inner_x,
                    y: row_y,
                    w: inner_w,
                    h: (row_h - 2.0).max(16.0),
                };
                dl.commands.push(DrawCmd::FillRect {
                    rect: row_rect,
                    color: if idx % 2 == 0 {
                        theme.bg
                    } else {
                        theme.surface
                    },
                });
                let (off_x, hex_x, asc_x) = if theme.direction == TextDirection::Rtl {
                    (
                        inner_x + asc_w + hex_w + 8.0,
                        inner_x + asc_w + 4.0,
                        inner_x,
                    )
                } else {
                    (
                        inner_x,
                        inner_x + off_w + 4.0,
                        inner_x + off_w + hex_w + 8.0,
                    )
                };
                let off_rect = Rect {
                    x: off_x,
                    y: row_rect.y + 1.0,
                    w: off_w,
                    h: (row_rect.h - 2.0).max(12.0),
                };
                dl.commands.push(DrawCmd::FillRect {
                    rect: off_rect,
                    color: if theme.high_contrast {
                        theme.primary
                    } else {
                        Color::rgb(79, 70, 229)
                    },
                });
                dl.commands.push(DrawCmd::DrawText {
                    x: off_x + 4.0,
                    y: row_rect.y + (row_rect.h - 7.5 * scale) * 0.5,
                    text: offset.to_string(),
                    color: Color::rgb(255, 255, 255),
                    scale: 0.78 * scale,
                });
                dl.commands.push(DrawCmd::DrawText {
                    x: hex_x + 4.0,
                    y: row_rect.y + (row_rect.h - 7.5 * scale) * 0.5,
                    text: hex_bytes.to_string(),
                    color: theme.text,
                    scale: 0.8 * scale,
                });
                dl.commands.push(DrawCmd::DrawText {
                    x: asc_x + 4.0,
                    y: row_rect.y + (row_rect.h - 7.5 * scale) * 0.5,
                    text: ascii.to_string(),
                    color: theme.muted_text,
                    scale: 0.78 * scale,
                });
                dl.semantics.nodes.push(SemanticNode {
                    key: format!("{}_hex_{idx}", node.key),
                    role: SemanticRole::ListItem,
                    name: offset.to_string(),
                    value: Some(format!("{hex_bytes}|{ascii}")),
                    focusable: false,
                    focused: false,
                    enabled: true,
                    bounds: row_rect,
                    action_id: None,
                });
            }
            total_h
        }
        _ => 0.0,
    }
}

#[inline(never)]
fn render_chart_widget(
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
        _ => 0.0,
    }
}

#[inline(never)]
fn render_interactive_widget(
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
        _ => 0.0,
    }
}
