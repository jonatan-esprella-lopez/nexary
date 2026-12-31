#![forbid(unsafe_code)]

//! Taffy Flexbox layout bridge for `nex-ui-ir` (`investigacion/repositorios.csv` P0).
//! Computes exact Flexbox Row/Column bounding boxes using `taffy::TaffyTree`
//! with padding, gap, intrinsic sizing, and RTL reversal.

use crate::{Rect, TextDirection, UiNode, UiNodeKind};
use taffy::prelude::*;

/// Computes a Taffy-solved Flexbox layout rect for a container's direct children.
pub fn solve_flex_children(
    is_row: bool,
    avail: Rect,
    gap: f32,
    padding: f32,
    direction: TextDirection,
    child_heights: &[f32],
) -> Vec<Rect> {
    if child_heights.is_empty() {
        return Vec::new();
    }
    let mut taffy: TaffyTree<()> = TaffyTree::new();
    let mut child_ids = Vec::with_capacity(child_heights.len());

    for &h in child_heights {
        let style = if is_row {
            Style {
                flex_grow: 1.0,
                flex_basis: Dimension::Length(0.0),
                size: Size {
                    width: Dimension::Auto,
                    height: Dimension::Length(h.max(1.0)),
                },
                ..Default::default()
            }
        } else {
            Style {
                size: Size {
                    width: Dimension::Percent(1.0),
                    height: Dimension::Length(h.max(1.0)),
                },
                ..Default::default()
            }
        };
        if let Ok(id) = taffy.new_leaf(style) {
            child_ids.push(id);
        }
    }

    let flex_dir = if is_row {
        match direction {
            TextDirection::Ltr => FlexDirection::Row,
            TextDirection::Rtl => FlexDirection::RowReverse,
        }
    } else {
        FlexDirection::Column
    };

    let root_style = Style {
        display: Display::Flex,
        flex_direction: flex_dir,
        gap: Size {
            width: LengthPercentage::Length(gap),
            height: LengthPercentage::Length(gap),
        },
        padding: taffy::Rect {
            left: LengthPercentage::Length(padding),
            right: LengthPercentage::Length(padding),
            top: LengthPercentage::Length(padding),
            bottom: LengthPercentage::Length(padding),
        },
        size: Size {
            width: Dimension::Length(avail.w.max(1.0)),
            height: Dimension::Auto,
        },
        ..Default::default()
    };

    let Ok(root_id) = taffy.new_with_children(root_style, &child_ids) else {
        return Vec::new();
    };
    let available = Size {
        width: AvailableSpace::Definite(avail.w.max(1.0)),
        height: AvailableSpace::MaxContent,
    };
    if taffy.compute_layout(root_id, available).is_err() {
        return Vec::new();
    }

    child_ids
        .into_iter()
        .map(|cid| {
            let l = taffy.layout(cid).copied().unwrap_or_default();
            Rect {
                x: avail.x + l.location.x,
                y: avail.y + l.location.y,
                w: l.size.width,
                h: l.size.height,
            }
        })
        .collect()
}

/// Estimates intrinsic height of a `UiNode` for Taffy leaf sizing.
pub fn estimate_node_height(node: &UiNode, avail_h: f32, font_scale: f32) -> f32 {
    let scale = font_scale.clamp(0.75, 2.5);
    match &node.kind {
        UiNodeKind::Heading { .. } => 30.0 * scale,
        UiNodeKind::Text { .. } => 22.0 * scale,
        UiNodeKind::Button { .. } => (38.0 * scale).max(36.0),
        UiNodeKind::TextInput { .. } => (40.0 * scale).max(36.0),
        UiNodeKind::Badge { .. } => (26.0 * scale).max(24.0),
        UiNodeKind::Divider => 10.0 * scale,
        UiNodeKind::ProgressBar { .. } => 38.0 * scale,
        UiNodeKind::CheckBox { .. } => (36.0 * scale).max(36.0),
        UiNodeKind::Slider { .. } => 44.0 * scale,
        UiNodeKind::Tabs { .. } => (36.0 * scale).max(36.0),
        UiNodeKind::Select { .. } => (40.0 * scale).max(36.0),
        UiNodeKind::Banner { .. } => (42.0 * scale).max(38.0),
        UiNodeKind::Stat { .. } => (64.0 * scale).max(58.0),
        UiNodeKind::Toggle { .. } => (36.0 * scale).max(36.0),
        UiNodeKind::Table { rows, .. } => {
            let header_h = (30.0 * scale).max(28.0);
            let row_h = (26.0 * scale).max(24.0);
            header_h + (rows.len().clamp(1, 64) as f32) * row_h + 4.0
        }
        UiNodeKind::CodeBlock { text } => {
            let lines = text.lines().count().clamp(1, 32);
            let line_h = (18.0 * scale).max(16.0);
            let pad = 10.0 * scale;
            (lines as f32) * line_h + 2.0 * pad
        }
        UiNodeKind::Chip { .. } => (32.0 * scale).max(30.0),
        UiNodeKind::Modal {
            visible, children, ..
        } => {
            if !*visible {
                return 0.0;
            }
            let pad = 14.0 * scale;
            let header_h = (32.0 * scale).max(30.0);
            let sum: f32 = children
                .iter()
                .map(|c| estimate_node_height(c, avail_h, font_scale))
                .sum();
            let gaps = if children.len() > 1 {
                8.0 * ((children.len() - 1) as f32)
            } else {
                0.0
            };
            sum + gaps + 1.75 * pad + header_h
        }
        UiNodeKind::Accordion {
            expanded, children, ..
        } => {
            let header_h = (34.0 * scale).max(32.0);
            if !*expanded {
                return header_h;
            }
            let pad = 10.0 * scale;
            let sum: f32 = children
                .iter()
                .map(|c| estimate_node_height(c, avail_h, font_scale))
                .sum();
            let gaps = if children.len() > 1 {
                6.0 * ((children.len() - 1) as f32)
            } else {
                0.0
            };
            header_h + sum + gaps + 2.0 * pad
        }
        UiNodeKind::Toast { visible, .. } => {
            if *visible {
                (40.0 * scale).max(36.0)
            } else {
                0.0
            }
        }
        UiNodeKind::Breadcrumb { .. } => (34.0 * scale).max(32.0),
        UiNodeKind::Pagination { .. } => (38.0 * scale).max(34.0),
        UiNodeKind::Stepper { .. } => (44.0 * scale).max(40.0),
        UiNodeKind::TreeView { nodes, .. } => {
            let header_h = (28.0 * scale).max(26.0);
            let row_h = (26.0 * scale).max(24.0);
            header_h + (nodes.len().clamp(1, 64) as f32) * row_h + 6.0
        }
        UiNodeKind::Gauge { .. } => (54.0 * scale).max(48.0),
        UiNodeKind::Sparkline { .. } => (68.0 * scale).max(60.0),
        UiNodeKind::TagGroup { .. } => (56.0 * scale).max(50.0),
        UiNodeKind::StatusDot { .. } => (32.0 * scale).max(28.0),
        UiNodeKind::KeyValueList { pairs, .. } => {
            let header_h = (28.0 * scale).max(26.0);
            let row_h = (24.0 * scale).max(22.0);
            header_h + (pairs.len().clamp(1, 32) as f32) * row_h + 6.0
        }
        UiNodeKind::ProgressRing { .. } => (64.0 * scale).max(58.0),
        UiNodeKind::Timeline { events, .. } => {
            let header_h = (28.0 * scale).max(26.0);
            let row_h = (30.0 * scale).max(26.0);
            header_h + (events.len().clamp(1, 32) as f32) * row_h + 8.0
        }
        UiNodeKind::BarChart { entries, .. } => {
            let header_h = (28.0 * scale).max(26.0);
            let row_h = (26.0 * scale).max(24.0);
            header_h + (entries.len().clamp(1, 16) as f32) * row_h + 8.0
        }
        UiNodeKind::Callout { .. } => (58.0 * scale).max(52.0),
        UiNodeKind::MetricGrid { items, .. } => {
            let header_h = (28.0 * scale).max(26.0);
            let tile_h = (52.0 * scale).max(46.0);
            let rows = items.len().clamp(1, 12).div_ceil(2);
            let gaps = rows.saturating_sub(1) as f32 * 6.0;
            header_h + (rows as f32) * tile_h + gaps + 12.0
        }
        UiNodeKind::LogStream { lines, .. } => {
            let header_h = (28.0 * scale).max(26.0);
            let row_h = (24.0 * scale).max(22.0);
            header_h + (lines.len().clamp(1, 24) as f32) * row_h + 8.0
        }
        UiNodeKind::Heatmap { rows, .. } => {
            let header_h = (28.0 * scale).max(26.0);
            let row_h = (26.0 * scale).max(24.0);
            header_h + (rows.len().clamp(1, 12) as f32) * row_h + 8.0
        }
        UiNodeKind::DiffView { lines, .. } => {
            let header_h = (28.0 * scale).max(26.0);
            let row_h = (24.0 * scale).max(22.0);
            header_h + (lines.len().clamp(1, 24) as f32) * row_h + 8.0
        }
        UiNodeKind::Flamegraph { frames, .. } => {
            let header_h = (28.0 * scale).max(26.0);
            let row_h = (24.0 * scale).max(22.0);
            header_h + (frames.len().clamp(1, 24) as f32) * row_h + 8.0
        }
        UiNodeKind::CommandPalette { items, .. } => {
            let header_h = (30.0 * scale).max(26.0);
            let row_h = (28.0 * scale).max(24.0);
            header_h + (items.len().clamp(1, 24) as f32) * row_h + 8.0
        }
        UiNodeKind::KanbanBoard { columns, .. } => {
            let header_h = (28.0 * scale).max(26.0);
            let col_hdr_h = (24.0 * scale).max(22.0);
            let card_h = (24.0 * scale).max(22.0);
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
            header_h + col_hdr_h + (max_cards as f32) * (card_h + 4.0) + 12.0
        }
        UiNodeKind::AlertFeed { alerts, .. } => {
            let header_h = (28.0 * scale).max(26.0);
            let row_h = (26.0 * scale).max(24.0);
            header_h + (alerts.len().clamp(1, 24) as f32) * row_h + 8.0
        }
        UiNodeKind::GanttChart { tasks, .. } => {
            let header_h = (28.0 * scale).max(26.0);
            let row_h = (26.0 * scale).max(24.0);
            header_h + (tasks.len().clamp(1, 24) as f32) * row_h + 10.0
        }
        UiNodeKind::Checklist { items, .. } => {
            let header_h = (28.0 * scale).max(26.0);
            let row_h = (26.0 * scale).max(24.0);
            header_h + (items.len().clamp(1, 24) as f32) * row_h + 8.0
        }
        UiNodeKind::SparkBar { .. } => {
            let header_h = (28.0 * scale).max(26.0);
            let chart_h = (64.0 * scale).max(52.0);
            let label_h = (20.0 * scale).max(18.0);
            header_h + chart_h + label_h + 12.0
        }
        UiNodeKind::StepLog { steps, .. } => {
            let header_h = (28.0 * scale).max(26.0);
            let row_h = (26.0 * scale).max(24.0);
            header_h + (steps.len().clamp(1, 24) as f32) * row_h + 8.0
        }
        UiNodeKind::HexDump { rows, .. } => {
            let header_h = (28.0 * scale).max(26.0);
            let row_h = (22.0 * scale).max(20.0);
            header_h + (rows.len().clamp(1, 16) as f32) * row_h + 10.0
        }
        UiNodeKind::FilterBar { .. } => {
            let header_h = (26.0 * scale).max(24.0);
            let bar_h = (34.0 * scale).max(30.0);
            header_h + bar_h + 10.0
        }
        UiNodeKind::MatrixGrid { cells, .. } => {
            let header_h = (28.0 * scale).max(26.0);
            let cell_h = (48.0 * scale).max(42.0);
            let gap = 6.0f32;
            let rows = cells.len().clamp(1, 16).div_ceil(4);
            header_h + (rows as f32) * cell_h + (rows.saturating_sub(1) as f32) * gap + 12.0
        }
        UiNodeKind::ActionBar { .. } => {
            let header_h = (26.0 * scale).max(24.0);
            let bar_h = (36.0 * scale).max(32.0);
            header_h + bar_h + 10.0
        }
        UiNodeKind::RangeBar { ranges, .. } => {
            let header_h = (28.0 * scale).max(26.0);
            let row_h = (26.0 * scale).max(24.0);
            header_h + (ranges.len().clamp(1, 24) as f32) * row_h + 10.0
        }
        UiNodeKind::SegmentControl { .. } => {
            let header_h = (26.0 * scale).max(24.0);
            let bar_h = (36.0 * scale).max(32.0);
            header_h + bar_h + 10.0
        }
        UiNodeKind::Candlestick { .. } => {
            let header_h = (28.0 * scale).max(26.0);
            let chart_h = (110.0 * scale).max(90.0);
            let label_h = (20.0 * scale).max(18.0);
            header_h + chart_h + label_h + 12.0
        }
        UiNodeKind::RadioGroup { options, .. } => {
            let header_h = (28.0 * scale).max(26.0);
            let row_h = (28.0 * scale).max(26.0);
            header_h + (options.len().clamp(1, 24) as f32) * row_h + 10.0
        }
        UiNodeKind::MeterBar { meters, .. } => {
            let header_h = (28.0 * scale).max(26.0);
            let row_h = (26.0 * scale).max(24.0);
            header_h + (meters.len().clamp(1, 24) as f32) * row_h + 10.0
        }
        UiNodeKind::TabStrip { .. } => {
            let header_h = (26.0 * scale).max(24.0);
            let bar_h = (36.0 * scale).max(32.0);
            header_h + bar_h + 10.0
        }
        UiNodeKind::DonutChart { slices, .. } => {
            let header_h = (28.0 * scale).max(26.0);
            let ring_h = (28.0 * scale).max(24.0);
            let row_h = (24.0 * scale).max(22.0);
            header_h + ring_h + (slices.len().clamp(1, 16) as f32) * row_h + 16.0
        }
        UiNodeKind::ChipBar { .. } => {
            let header_h = (26.0 * scale).max(24.0);
            let bar_h = (36.0 * scale).max(32.0);
            header_h + bar_h + 10.0
        }
        UiNodeKind::SplitPane { left, right, .. } => {
            let pad = 8.0 * scale;
            let pane_h = |xs: &[UiNode]| -> f32 {
                let sum: f32 = xs
                    .iter()
                    .map(|c| estimate_node_height(c, avail_h, font_scale))
                    .sum();
                let gaps = if xs.len() > 1 {
                    6.0 * ((xs.len() - 1) as f32)
                } else {
                    0.0
                };
                sum + gaps
            };
            pane_h(left).max(pane_h(right)) + 2.0 * pad
        }
        UiNodeKind::Card { title, children } => {
            let pad = 12.0 * scale;
            let header_h = if title.is_empty() { 0.0 } else { 24.0 * scale };
            let sum: f32 = children
                .iter()
                .map(|c| estimate_node_height(c, avail_h, font_scale))
                .sum();
            let gaps = if children.len() > 1 {
                8.0 * ((children.len() - 1) as f32)
            } else {
                0.0
            };
            sum + gaps + 2.0 * pad + header_h
        }
        UiNodeKind::VirtualList {
            viewport_height,
            row_height,
            ..
        } => viewport_height.min(avail_h.max(*row_height)),
        UiNodeKind::Row { children, .. } => children
            .iter()
            .map(|c| estimate_node_height(c, avail_h, font_scale))
            .fold(0.0f32, f32::max),
        UiNodeKind::Column {
            gap,
            padding,
            children,
        } => {
            let sum: f32 = children
                .iter()
                .map(|c| estimate_node_height(c, avail_h, font_scale))
                .sum();
            let gaps = if children.len() > 1 {
                *gap * ((children.len() - 1) as f32)
            } else {
                0.0
            };
            sum + gaps + 2.0 * *padding
        }
    }
}
