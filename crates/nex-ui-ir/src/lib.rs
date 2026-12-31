#![forbid(unsafe_code)]

//! `nex-ui-ir`: UI declarativa independiente del renderer (`arquitectura/04_canvas.md`).
//! - Árbol declarativo con claves estables (`NodeKey`) y reconciliación.
//! - Virtualización de listas (`VirtualList`) sin materializar 100k widgets.
//! - Layout Flex/RTL en unidades lógicas con escalado de fuente y DPI.
//! - `DisplayList` tipada + hit-testing.
//! - `SemanticsTree` accesible (roles, nombres, foco teclado, acciones).

pub mod layout;
pub mod shaping;
pub mod text;
mod widgets;
mod widgets_charts;

use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum TextDirection {
    Ltr,
    Rtl,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Color {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}

impl Color {
    pub const fn rgb(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b, a: 255 }
    }

    pub const fn to_u32_rgb(self) -> u32 {
        ((self.r as u32) << 16) | ((self.g as u32) << 8) | (self.b as u32)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    pub fn contains(&self, px: f32, py: f32) -> bool {
        px >= self.x && px <= self.x + self.w && py >= self.y && py <= self.y + self.h
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Theme {
    pub bg: Color,
    pub surface: Color,
    pub primary: Color,
    pub text: Color,
    pub muted_text: Color,
    pub focus_ring: Color,
    pub border: Color,
    pub high_contrast: bool,
    pub font_scale: f32,
    pub direction: TextDirection,
}

impl Default for Theme {
    fn default() -> Self {
        Self {
            bg: Color::rgb(18, 22, 30),
            surface: Color::rgb(30, 36, 48),
            primary: Color::rgb(64, 156, 255),
            text: Color::rgb(240, 244, 250),
            muted_text: Color::rgb(160, 174, 192),
            focus_ring: Color::rgb(255, 214, 70),
            border: Color::rgb(68, 78, 96),
            high_contrast: false,
            font_scale: 1.0,
            direction: TextDirection::Ltr,
        }
    }
}

impl Theme {
    pub fn high_contrast() -> Self {
        Self {
            bg: Color::rgb(0, 0, 0),
            surface: Color::rgb(16, 16, 16),
            primary: Color::rgb(255, 255, 0),
            text: Color::rgb(255, 255, 255),
            muted_text: Color::rgb(220, 220, 220),
            focus_ring: Color::rgb(0, 255, 255),
            border: Color::rgb(255, 255, 255),
            high_contrast: true,
            font_scale: 1.15,
            direction: TextDirection::Ltr,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VirtualRow {
    pub key: String,
    pub primary_text: String,
    pub secondary_text: String,
    pub action_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct UiNode {
    pub key: String,
    pub kind: UiNodeKind,
}

impl UiNode {
    pub fn column(key: impl Into<String>, children: Vec<UiNode>) -> Self {
        Self {
            key: key.into(),
            kind: UiNodeKind::Column {
                gap: 10.0,
                padding: 16.0,
                children,
            },
        }
    }

    pub fn row(key: impl Into<String>, children: Vec<UiNode>) -> Self {
        Self {
            key: key.into(),
            kind: UiNodeKind::Row { gap: 8.0, children },
        }
    }

    pub fn heading(key: impl Into<String>, text: impl Into<String>) -> Self {
        Self {
            key: key.into(),
            kind: UiNodeKind::Heading { text: text.into() },
        }
    }

    pub fn text(key: impl Into<String>, text: impl Into<String>) -> Self {
        Self {
            key: key.into(),
            kind: UiNodeKind::Text {
                text: text.into(),
                muted: false,
            },
        }
    }

    pub fn button(
        key: impl Into<String>,
        label: impl Into<String>,
        action_id: impl Into<String>,
    ) -> Self {
        Self {
            key: key.into(),
            kind: UiNodeKind::Button {
                label: label.into(),
                action_id: action_id.into(),
                enabled: true,
            },
        }
    }

    pub fn text_input(
        key: impl Into<String>,
        label: impl Into<String>,
        value: impl Into<String>,
        placeholder: impl Into<String>,
    ) -> Self {
        let k = key.into();
        Self {
            key: k.clone(),
            kind: UiNodeKind::TextInput {
                label: label.into(),
                value: value.into(),
                placeholder: placeholder.into(),
                input_id: k,
            },
        }
    }

    pub fn card(key: impl Into<String>, title: impl Into<String>, children: Vec<UiNode>) -> Self {
        Self {
            key: key.into(),
            kind: UiNodeKind::Card {
                title: title.into(),
                children,
            },
        }
    }

    pub fn badge(key: impl Into<String>, label: impl Into<String>) -> Self {
        Self {
            key: key.into(),
            kind: UiNodeKind::Badge {
                label: label.into(),
            },
        }
    }

    pub fn divider(key: impl Into<String>) -> Self {
        Self {
            key: key.into(),
            kind: UiNodeKind::Divider,
        }
    }

    pub fn progress(key: impl Into<String>, label: impl Into<String>, percent: i64) -> Self {
        Self {
            key: key.into(),
            kind: UiNodeKind::ProgressBar {
                label: label.into(),
                percent: percent.clamp(0, 100),
            },
        }
    }

    pub fn checkbox(
        key: impl Into<String>,
        label: impl Into<String>,
        checked: bool,
        action_id: impl Into<String>,
    ) -> Self {
        Self {
            key: key.into(),
            kind: UiNodeKind::CheckBox {
                label: label.into(),
                checked,
                action_id: action_id.into(),
            },
        }
    }

    pub fn slider(
        key: impl Into<String>,
        label: impl Into<String>,
        value: i64,
        min: i64,
        max: i64,
        action_id: impl Into<String>,
    ) -> Self {
        let lo = min.min(max);
        let hi = max.max(min);
        Self {
            key: key.into(),
            kind: UiNodeKind::Slider {
                label: label.into(),
                value: value.clamp(lo, hi),
                min: lo,
                max: hi,
                action_id: action_id.into(),
            },
        }
    }

    pub fn tabs(
        key: impl Into<String>,
        labels: Vec<String>,
        active: usize,
        action_prefix: impl Into<String>,
    ) -> Self {
        let clamped = if labels.is_empty() {
            0
        } else {
            active.min(labels.len() - 1)
        };
        Self {
            key: key.into(),
            kind: UiNodeKind::Tabs {
                labels,
                active: clamped,
                action_prefix: action_prefix.into(),
            },
        }
    }

    /// Builds a virtualized scrollable list node, materializing ONLY rows inside the visible window.
    pub fn virtual_list(
        key: impl Into<String>,
        label: impl Into<String>,
        items: &[String],
        scroll_offset: f32,
        viewport_height: f32,
    ) -> Self {
        let k = key.into();
        let row_height = 32.0f32;
        let vh = viewport_height.clamp(64.0, 2000.0);
        let max_scroll = ((items.len() as f32) * row_height - vh).max(0.0);
        let clamped_scroll = scroll_offset.clamp(0.0, max_scroll);
        let (start, end) = virtual_window(items.len(), row_height, clamped_scroll, vh, 2);
        let visible_rows = items[start..end]
            .iter()
            .enumerate()
            .map(|(offset, text)| {
                let idx = start + offset;
                VirtualRow {
                    key: format!("{k}_row_{idx}"),
                    primary_text: text.clone(),
                    secondary_text: format!("#{}", idx + 1),
                    action_id: None,
                }
            })
            .collect();
        Self {
            key: k,
            kind: UiNodeKind::VirtualList {
                label: label.into(),
                total_items: items.len(),
                row_height,
                scroll_offset: clamped_scroll,
                viewport_height: vh,
                visible_start: start,
                visible_rows,
            },
        }
    }

    /// Builds an accessible dropdown selector (`Role::ComboBox`) cycling through `options`.
    pub fn select(
        key: impl Into<String>,
        label: impl Into<String>,
        options: Vec<String>,
        selected: usize,
        action_prefix: impl Into<String>,
    ) -> Self {
        let clamped = if options.is_empty() {
            0
        } else {
            selected.min(options.len() - 1)
        };
        Self {
            key: key.into(),
            kind: UiNodeKind::Select {
                label: label.into(),
                options,
                selected: clamped,
                action_prefix: action_prefix.into(),
            },
        }
    }

    /// Builds an accessible status/alert banner (`Role::Alert` for error/warning, `Role::Status` for info/success).
    pub fn banner(
        key: impl Into<String>,
        kind: impl Into<String>,
        text: impl Into<String>,
    ) -> Self {
        Self {
            key: key.into(),
            kind: UiNodeKind::Banner {
                kind: kind.into(),
                text: text.into(),
            },
        }
    }

    /// Builds a compact KPI metric card (`label`, `value`, `delta`).
    pub fn stat(
        key: impl Into<String>,
        label: impl Into<String>,
        value: impl Into<String>,
        delta: impl Into<String>,
    ) -> Self {
        Self {
            key: key.into(),
            kind: UiNodeKind::Stat {
                label: label.into(),
                value: value.into(),
                delta: delta.into(),
            },
        }
    }

    /// Builds an accessible boolean switch (`Role::Switch`) toggled via click, Space, or Enter.
    pub fn toggle(
        key: impl Into<String>,
        label: impl Into<String>,
        on: bool,
        action_id: impl Into<String>,
    ) -> Self {
        Self {
            key: key.into(),
            kind: UiNodeKind::Toggle {
                label: label.into(),
                on,
                action_id: action_id.into(),
            },
        }
    }

    /// Builds an accessible data table (`Role::Table`, `Role::Row`, `Role::Cell`).
    /// Each entry in `rows` separates cell values with `'|'`.
    pub fn table(key: impl Into<String>, headers: Vec<String>, rows: Vec<String>) -> Self {
        Self {
            key: key.into(),
            kind: UiNodeKind::Table { headers, rows },
        }
    }

    /// Builds a read-only numbered code viewer block (`Role::Code`).
    pub fn code_block(key: impl Into<String>, text: impl Into<String>) -> Self {
        Self {
            key: key.into(),
            kind: UiNodeKind::CodeBlock { text: text.into() },
        }
    }

    /// Builds an accessible filter/selection pill (`Role::Button` with `Toggled`).
    pub fn chip(
        key: impl Into<String>,
        label: impl Into<String>,
        selected: bool,
        action_id: impl Into<String>,
    ) -> Self {
        Self {
            key: key.into(),
            kind: UiNodeKind::Chip {
                label: label.into(),
                selected,
                action_id: action_id.into(),
            },
        }
    }

    /// Builds an accessible modal dialog (`Role::Dialog`) dismissible via `[X]` button or `Escape`.
    pub fn modal(
        key: impl Into<String>,
        title: impl Into<String>,
        visible: bool,
        close_action_id: impl Into<String>,
        children: Vec<UiNode>,
    ) -> Self {
        Self {
            key: key.into(),
            kind: UiNodeKind::Modal {
                title: title.into(),
                visible,
                close_action_id: close_action_id.into(),
                children,
            },
        }
    }

    /// Builds an accessible collapsible accordion disclosure (`Role::Button` + `expanded`).
    pub fn accordion(
        key: impl Into<String>,
        title: impl Into<String>,
        expanded: bool,
        toggle_action_id: impl Into<String>,
        children: Vec<UiNode>,
    ) -> Self {
        Self {
            key: key.into(),
            kind: UiNodeKind::Accordion {
                title: title.into(),
                expanded,
                toggle_action_id: toggle_action_id.into(),
                children,
            },
        }
    }

    /// Builds a dismissible live toast notification (`Role::Alert` / `Role::Status` + `[x]` / `Escape`).
    pub fn toast(
        key: impl Into<String>,
        kind: impl Into<String>,
        text: impl Into<String>,
        visible: bool,
        dismiss_action_id: impl Into<String>,
    ) -> Self {
        Self {
            key: key.into(),
            kind: UiNodeKind::Toast {
                kind: kind.into(),
                text: text.into(),
                visible,
                dismiss_action_id: dismiss_action_id.into(),
            },
        }
    }

    /// Builds an accessible navigation breadcrumb trail (`Role::Navigation` + ancestor buttons).
    pub fn breadcrumb(
        key: impl Into<String>,
        items: Vec<String>,
        action_prefix: impl Into<String>,
    ) -> Self {
        Self {
            key: key.into(),
            kind: UiNodeKind::Breadcrumb {
                items,
                action_prefix: action_prefix.into(),
            },
        }
    }

    /// Builds an accessible pagination control (`Role::Navigation` + Prev/Next buttons with disabled states).
    pub fn pagination(
        key: impl Into<String>,
        page: i64,
        total_pages: i64,
        action_prefix: impl Into<String>,
    ) -> Self {
        Self {
            key: key.into(),
            kind: UiNodeKind::Pagination {
                page,
                total_pages,
                action_prefix: action_prefix.into(),
            },
        }
    }

    /// Builds an accessible multi-step workflow stepper (`Role::List` + clickable step buttons).
    pub fn stepper(
        key: impl Into<String>,
        steps: Vec<String>,
        active_step: usize,
        action_prefix: impl Into<String>,
    ) -> Self {
        Self {
            key: key.into(),
            kind: UiNodeKind::Stepper {
                steps,
                active_step,
                action_prefix: action_prefix.into(),
            },
        }
    }

    /// Builds an accessible hierarchical tree view (`Role::Tree` + `Role::TreeItem` with ArrowUp/Down nav).
    pub fn tree_view(
        key: impl Into<String>,
        label: impl Into<String>,
        nodes: Vec<String>,
        selected: usize,
        action_prefix: impl Into<String>,
    ) -> Self {
        Self {
            key: key.into(),
            kind: UiNodeKind::TreeView {
                label: label.into(),
                nodes,
                selected,
                action_prefix: action_prefix.into(),
            },
        }
    }

    /// Builds an accessible metric gauge (`Role::ProgressIndicator` with unit & threshold color).
    pub fn gauge(
        key: impl Into<String>,
        label: impl Into<String>,
        value: i64,
        max: i64,
        unit: impl Into<String>,
    ) -> Self {
        Self {
            key: key.into(),
            kind: UiNodeKind::Gauge {
                label: label.into(),
                value,
                max,
                unit: unit.into(),
            },
        }
    }

    /// Builds an accessible RTL-aware horizontal two-pane split container (`Role::Group`).
    pub fn split_pane(
        key: impl Into<String>,
        ratio_pct: i64,
        left: Vec<UiNode>,
        right: Vec<UiNode>,
    ) -> Self {
        Self {
            key: key.into(),
            kind: UiNodeKind::SplitPane {
                ratio_pct,
                left,
                right,
            },
        }
    }

    /// Builds an accessible trend sparkline chart (`Role::Status`) rendered in batched quads.
    pub fn sparkline(
        key: impl Into<String>,
        label: impl Into<String>,
        samples: Vec<i64>,
        unit: impl Into<String>,
    ) -> Self {
        Self {
            key: key.into(),
            kind: UiNodeKind::Sparkline {
                label: label.into(),
                samples,
                unit: unit.into(),
            },
        }
    }

    /// Builds an accessible selectable tag group (`Role::List` + `Role::ToggleButton` items)
    /// supporting RTL flow and WAI-ARIA `ArrowLeft`/`ArrowRight` keyboard selection.
    pub fn tag_group(
        key: impl Into<String>,
        label: impl Into<String>,
        tags: Vec<String>,
        active_idx: i64,
        action_prefix: impl Into<String>,
    ) -> Self {
        let clamped = if tags.is_empty() {
            0
        } else {
            active_idx.clamp(0, (tags.len() - 1) as i64) as usize
        };
        Self {
            key: key.into(),
            kind: UiNodeKind::TagGroup {
                label: label.into(),
                tags,
                active_idx: clamped,
                action_prefix: action_prefix.into(),
            },
        }
    }

    /// Builds a compact accessible status dot indicator (`Role::Status`) with RTL-aware layout.
    pub fn status_dot(
        key: impl Into<String>,
        label: impl Into<String>,
        level: impl Into<String>,
    ) -> Self {
        Self {
            key: key.into(),
            kind: UiNodeKind::StatusDot {
                label: label.into(),
                level: level.into(),
            },
        }
    }

    /// Builds an accessible structured key/value list (`Role::List` + `Role::ListItem` rows).
    /// Each entry in `pairs` uses `"key|value"` format (RTL-aware column placement).
    pub fn key_value_list(
        key: impl Into<String>,
        title: impl Into<String>,
        pairs: Vec<String>,
    ) -> Self {
        Self {
            key: key.into(),
            kind: UiNodeKind::KeyValueList {
                title: title.into(),
                pairs,
            },
        }
    }

    /// Builds an accessible radial progress ring (`Role::ProgressBar`) rendered in batched quads (RTL-aware).
    pub fn progress_ring(key: impl Into<String>, label: impl Into<String>, percent: i64) -> Self {
        Self {
            key: key.into(),
            kind: UiNodeKind::ProgressRing {
                label: label.into(),
                percent: percent.clamp(0, 100),
            },
        }
    }

    /// Builds an accessible chronological timeline (`Role::List` + `Role::ListItem` entries, RTL-aware).
    /// Each entry in `events` uses `"status|title|detail"` (`done`/`active`/`pending`/`error`).
    pub fn timeline(key: impl Into<String>, title: impl Into<String>, events: Vec<String>) -> Self {
        Self {
            key: key.into(),
            kind: UiNodeKind::Timeline {
                title: title.into(),
                events,
            },
        }
    }

    /// Builds an accessible horizontal bar chart (`Role::List` + `Role::ListItem` bars, RTL-aware).
    /// Each entry in `entries` uses `"label|value"` format rendered in batched quads.
    pub fn bar_chart(
        key: impl Into<String>,
        title: impl Into<String>,
        entries: Vec<String>,
        unit: impl Into<String>,
    ) -> Self {
        Self {
            key: key.into(),
            kind: UiNodeKind::BarChart {
                title: title.into(),
                entries,
                unit: unit.into(),
            },
        }
    }

    /// Builds an accessible accented callout panel (`Role::Alert` for error/warning, `Role::Status` otherwise, RTL-aware).
    pub fn callout(
        key: impl Into<String>,
        kind: impl Into<String>,
        title: impl Into<String>,
        body: impl Into<String>,
    ) -> Self {
        Self {
            key: key.into(),
            kind: UiNodeKind::Callout {
                kind: kind.into(),
                title: title.into(),
                body: body.into(),
            },
        }
    }

    /// Builds an accessible 2-column KPI metric grid (`Role::List` + `Role::ListItem`, RTL-aware).
    /// Each entry in `items` uses `"label|value|delta"` format rendered in batched quads.
    pub fn metric_grid(
        key: impl Into<String>,
        title: impl Into<String>,
        items: Vec<String>,
    ) -> Self {
        Self {
            key: key.into(),
            kind: UiNodeKind::MetricGrid {
                title: title.into(),
                items,
            },
        }
    }

    /// Builds an accessible structured severity-colored log stream (`Role::List` + `Role::ListItem`, RTL-aware).
    /// Each entry in `lines` uses `"level|message"` format (`INFO`/`WARN`/`ERROR`/`OK`).
    pub fn log_stream(
        key: impl Into<String>,
        title: impl Into<String>,
        lines: Vec<String>,
    ) -> Self {
        Self {
            key: key.into(),
            kind: UiNodeKind::LogStream {
                title: title.into(),
                lines,
            },
        }
    }

    /// Builds an accessible color-intensity heatmap matrix (`Role::List` + `Role::ListItem`, RTL-aware).
    /// Each entry in `rows` uses `"row_label|v1,v2,v3"` integer intensities (`0..=100`) in batched quads.
    pub fn heatmap(key: impl Into<String>, title: impl Into<String>, rows: Vec<String>) -> Self {
        Self {
            key: key.into(),
            kind: UiNodeKind::Heatmap {
                title: title.into(),
                rows,
            },
        }
    }

    /// Builds an accessible unified diff viewer (`Role::List` + `Role::ListItem`, RTL-aware).
    /// Lines prefixed with `'+'` render as additions, `'-'` as deletions, and others as context.
    pub fn diff_view(key: impl Into<String>, title: impl Into<String>, lines: Vec<String>) -> Self {
        Self {
            key: key.into(),
            kind: UiNodeKind::DiffView {
                title: title.into(),
                lines,
            },
        }
    }

    /// Builds an accessible stacked flamegraph (`Role::List` + `Role::ListItem`, RTL-aware).
    /// Each entry in `frames` uses `"depth|label|pct"` (depth `0..=6`, percentage `0..=100`).
    pub fn flamegraph(
        key: impl Into<String>,
        title: impl Into<String>,
        frames: Vec<String>,
    ) -> Self {
        Self {
            key: key.into(),
            kind: UiNodeKind::Flamegraph {
                title: title.into(),
                frames,
            },
        }
    }

    /// Builds an accessible interactive command palette (`Role::List` + focusable `Role::ListItem`,
    /// `ArrowUp`/`ArrowDown` navigation, RTL-aware). Each item uses `"label|shortcut"` or `"label"`.
    pub fn command_palette(
        key: impl Into<String>,
        title: impl Into<String>,
        items: Vec<String>,
        selected: usize,
        action_prefix: impl Into<String>,
    ) -> Self {
        Self {
            key: key.into(),
            kind: UiNodeKind::CommandPalette {
                title: title.into(),
                items,
                selected,
                action_prefix: action_prefix.into(),
            },
        }
    }

    /// Builds an accessible multi-column Kanban board (`Role::List` + `Role::ListItem`, RTL-aware).
    /// Each entry in `columns` uses `"ColumnTitle|card1;card2;card3"`.
    pub fn kanban_board(
        key: impl Into<String>,
        title: impl Into<String>,
        columns: Vec<String>,
    ) -> Self {
        Self {
            key: key.into(),
            kind: UiNodeKind::KanbanBoard {
                title: title.into(),
                columns,
            },
        }
    }

    /// Builds an accessible interactive severity-coded alert feed (`Role::List` + focusable `Role::ListItem`,
    /// `ArrowUp`/`ArrowDown` navigation, RTL-aware). Each alert uses `"CRIT|msg"`, `"WARN|msg"`, `"INFO|msg"`, or `"OK|msg"`.
    pub fn alert_feed(
        key: impl Into<String>,
        title: impl Into<String>,
        alerts: Vec<String>,
        selected: usize,
        action_prefix: impl Into<String>,
    ) -> Self {
        Self {
            key: key.into(),
            kind: UiNodeKind::AlertFeed {
                title: title.into(),
                alerts,
                selected,
                action_prefix: action_prefix.into(),
            },
        }
    }

    /// Builds an accessible horizontal Gantt schedule chart (`Role::List` + `Role::ListItem`, RTL-aware).
    /// Each task uses `"Label|start_pct|dur_pct|status"`.
    pub fn gantt_chart(
        key: impl Into<String>,
        title: impl Into<String>,
        tasks: Vec<String>,
    ) -> Self {
        Self {
            key: key.into(),
            kind: UiNodeKind::GanttChart {
                title: title.into(),
                tasks,
            },
        }
    }

    /// Builds an accessible interactive checklist (`Role::List` + focusable `Role::ListItem`,
    /// `ArrowUp`/`ArrowDown` navigation, RTL-aware). Each item uses `"DONE|label"` / `"[x] label"` or `"TODO|label"` / `"[ ] label"`.
    pub fn checklist(
        key: impl Into<String>,
        title: impl Into<String>,
        items: Vec<String>,
        selected: usize,
        action_prefix: impl Into<String>,
    ) -> Self {
        Self {
            key: key.into(),
            kind: UiNodeKind::Checklist {
                title: title.into(),
                items,
                selected,
                action_prefix: action_prefix.into(),
            },
        }
    }

    /// Builds an accessible compact vertical distribution bar chart (`Role::List` + `Role::ListItem`, RTL-aware).
    /// Each bar uses `"Label|pct|tone"` (`tone` in `ok`/`warn`/`crit`/`info`).
    pub fn spark_bar(key: impl Into<String>, title: impl Into<String>, bars: Vec<String>) -> Self {
        Self {
            key: key.into(),
            kind: UiNodeKind::SparkBar {
                title: title.into(),
                bars,
            },
        }
    }

    /// Builds an accessible interactive execution step log (`Role::List` + focusable `Role::ListItem`,
    /// `ArrowUp`/`ArrowDown` navigation, RTL-aware). Each step uses `"PASS|label|12ms"` / `"FAIL|..."` / `"RUN|..."` / `"SKIP|..."`.
    pub fn step_log(
        key: impl Into<String>,
        title: impl Into<String>,
        steps: Vec<String>,
        selected: usize,
        action_prefix: impl Into<String>,
    ) -> Self {
        Self {
            key: key.into(),
            kind: UiNodeKind::StepLog {
                title: title.into(),
                steps,
                selected,
                action_prefix: action_prefix.into(),
            },
        }
    }

    /// Builds an accessible hex + ASCII frame dump viewer (`Role::List` + `Role::ListItem`, RTL-aware, 1 GPU draw call).
    /// Each row uses `"OFFSET|HEX_BYTES|ASCII"`.
    pub fn hex_dump(key: impl Into<String>, title: impl Into<String>, rows: Vec<String>) -> Self {
        Self {
            key: key.into(),
            kind: UiNodeKind::HexDump {
                title: title.into(),
                rows,
            },
        }
    }

    /// Builds an accessible interactive horizontal filter pill bar (`Role::List` + focusable `Role::ToggleButton`,
    /// `ArrowLeft`/`ArrowRight` navigation via `resolve_arrow_key`, RTL-aware). Each item uses `"Label|count"`.
    pub fn filter_bar(
        key: impl Into<String>,
        title: impl Into<String>,
        filters: Vec<String>,
        active_idx: usize,
        action_prefix: impl Into<String>,
    ) -> Self {
        Self {
            key: key.into(),
            kind: UiNodeKind::FilterBar {
                title: title.into(),
                filters,
                active_idx,
                action_prefix: action_prefix.into(),
            },
        }
    }

    /// Builds an accessible compact status matrix grid (up to 4 columns per row, `Role::List` + `Role::ListItem`,
    /// RTL-aware, single-pass DrawCmds for 1 GPU draw call). Each cell uses `"Label|value|tone"` (`ok`/`warn`/`crit`/`info`).
    pub fn matrix_grid(
        key: impl Into<String>,
        title: impl Into<String>,
        cells: Vec<String>,
    ) -> Self {
        Self {
            key: key.into(),
            kind: UiNodeKind::MatrixGrid {
                title: title.into(),
                cells,
            },
        }
    }

    /// Builds an accessible interactive horizontal action pill bar (`Role::List` + focusable `Role::ToggleButton`,
    /// `ArrowLeft`/`ArrowRight` navigation via `resolve_arrow_key`, RTL-aware). Each item uses `"Label|shortcut"`.
    pub fn action_bar(
        key: impl Into<String>,
        title: impl Into<String>,
        actions: Vec<String>,
        active_idx: usize,
        action_prefix: impl Into<String>,
    ) -> Self {
        Self {
            key: key.into(),
            kind: UiNodeKind::ActionBar {
                title: title.into(),
                actions,
                active_idx,
                action_prefix: action_prefix.into(),
            },
        }
    }

    /// Builds an accessible horizontal interval range bar chart (`Role::List` + `Role::ListItem`,
    /// RTL-aware, single-pass DrawCmds). Each range uses `"label:lo:hi"` (`0..=100`).
    pub fn range_bar(
        key: impl Into<String>,
        title: impl Into<String>,
        ranges: Vec<String>,
    ) -> Self {
        Self {
            key: key.into(),
            kind: UiNodeKind::RangeBar {
                title: title.into(),
                ranges,
            },
        }
    }

    /// Builds an accessible interactive segmented control (`Role::List` + focusable `Role::ToggleButton`,
    /// `ArrowLeft`/`ArrowRight` navigation via `resolve_arrow_key` using `_seg_` keys, RTL-aware).
    pub fn segment_control(
        key: impl Into<String>,
        title: impl Into<String>,
        segments: Vec<String>,
        active_idx: usize,
        action_prefix: impl Into<String>,
    ) -> Self {
        Self {
            key: key.into(),
            kind: UiNodeKind::SegmentControl {
                title: title.into(),
                segments,
                active_idx,
                action_prefix: action_prefix.into(),
            },
        }
    }

    /// Builds an accessible OHLC candlestick chart (`Role::List` + `Role::ListItem`,
    /// RTL-aware, single-pass DrawCmds). Each candle uses `"label|open|high|low|close"`.
    pub fn candlestick(
        key: impl Into<String>,
        title: impl Into<String>,
        candles: Vec<String>,
    ) -> Self {
        Self {
            key: key.into(),
            kind: UiNodeKind::Candlestick {
                title: title.into(),
                candles,
            },
        }
    }

    /// Builds an accessible interactive radio button group (`Role::List` + focusable `Role::RadioButton`,
    /// `ArrowLeft`/`ArrowRight`/`ArrowUp`/`ArrowDown` navigation via `_rad_` keys, RTL-aware).
    /// Each option uses `"label|detail"` or `"label"`.
    pub fn radio_group(
        key: impl Into<String>,
        title: impl Into<String>,
        options: Vec<String>,
        active_idx: usize,
        action_prefix: impl Into<String>,
    ) -> Self {
        Self {
            key: key.into(),
            kind: UiNodeKind::RadioGroup {
                title: title.into(),
                options,
                active_idx,
                action_prefix: action_prefix.into(),
            },
        }
    }

    /// Builds an accessible horizontal multi-meter bar group (`Role::List` + `Role::ListItem`,
    /// RTL-aware, single-pass DrawCmds). Each meter uses `"label|val|max|tone"` (`ok`/`warn`/`crit`/`info`).
    pub fn meter_bar(
        key: impl Into<String>,
        title: impl Into<String>,
        meters: Vec<String>,
    ) -> Self {
        Self {
            key: key.into(),
            kind: UiNodeKind::MeterBar {
                title: title.into(),
                meters,
            },
        }
    }

    /// Builds an accessible interactive tab strip (`Role::TabList` + focusable `Role::Tab`,
    /// `ArrowLeft`/`ArrowRight` navigation via `_tstrip_` keys, RTL-aware).
    /// Each tab uses `"label|badge"` or `"label"`.
    pub fn tab_strip(
        key: impl Into<String>,
        title: impl Into<String>,
        tabs: Vec<String>,
        active_idx: usize,
        action_prefix: impl Into<String>,
    ) -> Self {
        Self {
            key: key.into(),
            kind: UiNodeKind::TabStrip {
                title: title.into(),
                tabs,
                active_idx,
                action_prefix: action_prefix.into(),
            },
        }
    }

    /// Builds an accessible proportional donut chart with segmented blocks and legend rows
    /// (`Role::List` + `Role::ListItem`, RTL-aware, single-pass DrawCmds).
    /// Each slice uses `"label|val|tone"` (`ok`/`warn`/`crit`/`info`).
    pub fn donut_chart(
        key: impl Into<String>,
        title: impl Into<String>,
        slices: Vec<String>,
    ) -> Self {
        Self {
            key: key.into(),
            kind: UiNodeKind::DonutChart {
                title: title.into(),
                slices,
            },
        }
    }

    /// Builds an accessible interactive horizontal chip bar (`Role::List` + focusable `Role::ToggleButton`,
    /// `ArrowLeft`/`ArrowRight` navigation via `_cbar_` keys, RTL-aware).
    /// Each chip uses `"label|count"` or `"label"`.
    pub fn chip_bar(
        key: impl Into<String>,
        title: impl Into<String>,
        chips: Vec<String>,
        active_idx: usize,
        action_prefix: impl Into<String>,
    ) -> Self {
        Self {
            key: key.into(),
            kind: UiNodeKind::ChipBar {
                title: title.into(),
                chips,
                active_idx,
                action_prefix: action_prefix.into(),
            },
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum UiNodeKind {
    Column {
        gap: f32,
        padding: f32,
        children: Vec<UiNode>,
    },
    Row {
        gap: f32,
        children: Vec<UiNode>,
    },
    Heading {
        text: String,
    },
    Text {
        text: String,
        muted: bool,
    },
    Button {
        label: String,
        action_id: String,
        enabled: bool,
    },
    TextInput {
        label: String,
        value: String,
        placeholder: String,
        input_id: String,
    },
    Card {
        title: String,
        children: Vec<UiNode>,
    },
    Badge {
        label: String,
    },
    Divider,
    ProgressBar {
        label: String,
        percent: i64,
    },
    CheckBox {
        label: String,
        checked: bool,
        action_id: String,
    },
    Slider {
        label: String,
        value: i64,
        min: i64,
        max: i64,
        action_id: String,
    },
    Tabs {
        labels: Vec<String>,
        active: usize,
        action_prefix: String,
    },
    /// Virtualized list: only rows inside `[visible_start..visible_end)` are materialized!
    VirtualList {
        label: String,
        total_items: usize,
        row_height: f32,
        scroll_offset: f32,
        viewport_height: f32,
        visible_start: usize,
        visible_rows: Vec<VirtualRow>,
    },
    /// Accessible selector cycling through `options` via click, Enter/Space, or Arrow keys.
    Select {
        label: String,
        options: Vec<String>,
        selected: usize,
        action_prefix: String,
    },
    /// Accessible status/alert banner (`info`, `success`, `warning`, `error`).
    Banner {
        kind: String,
        text: String,
    },
    /// Compact KPI stat metric tile (`label`, `value`, `delta`).
    Stat {
        label: String,
        value: String,
        delta: String,
    },
    /// Accessible switch toggle (`Role::Switch`).
    Toggle {
        label: String,
        on: bool,
        action_id: String,
    },
    /// Accessible data table (`Role::Table` + `Role::Row` + `Role::Cell`).
    Table {
        headers: Vec<String>,
        rows: Vec<String>,
    },
    /// Read-only code block surface with line numbers (`Role::Code`).
    CodeBlock {
        text: String,
    },
    /// Interactive filter/selection chip pill (`Role::Button` + `Toggled`).
    Chip {
        label: String,
        selected: bool,
        action_id: String,
    },
    /// Accessible modal dialog (`Role::Dialog`) dismissible via `[X]` or `Escape`.
    Modal {
        title: String,
        visible: bool,
        close_action_id: String,
        children: Vec<UiNode>,
    },
    /// Collapsible disclosure accordion (`Role::Button` + `expanded`).
    Accordion {
        title: String,
        expanded: bool,
        toggle_action_id: String,
        children: Vec<UiNode>,
    },
    /// Dismissible live toast bar (`Role::Alert` / `Role::Status` + `[x]` / `Escape`).
    Toast {
        kind: String,
        text: String,
        visible: bool,
        dismiss_action_id: String,
    },
    /// Accessible breadcrumb navigation trail (`Role::Navigation` + clickable ancestors).
    Breadcrumb {
        items: Vec<String>,
        action_prefix: String,
    },
    /// Accessible pagination bar (`Role::Navigation` + Prev/Next buttons).
    Pagination {
        page: i64,
        total_pages: i64,
        action_prefix: String,
    },
    /// Accessible workflow stepper (`Role::List` + step buttons).
    Stepper {
        steps: Vec<String>,
        active_step: usize,
        action_prefix: String,
    },
    /// Accessible hierarchical tree view (`Role::Tree` + `Role::TreeItem`).
    TreeView {
        label: String,
        nodes: Vec<String>,
        selected: usize,
        action_prefix: String,
    },
    /// Accessible threshold-colored metric gauge (`Role::ProgressIndicator`).
    Gauge {
        label: String,
        value: i64,
        max: i64,
        unit: String,
    },
    /// Accessible RTL-aware two-pane split container (`Role::Group`).
    SplitPane {
        ratio_pct: i64,
        left: Vec<UiNode>,
        right: Vec<UiNode>,
    },
    /// Accessible trend sparkline bar chart (`Role::Status`).
    Sparkline {
        label: String,
        samples: Vec<i64>,
        unit: String,
    },
    /// Accessible selectable horizontal tag group (`Role::List` + `Role::ToggleButton` items).
    TagGroup {
        label: String,
        tags: Vec<String>,
        active_idx: usize,
        action_prefix: String,
    },
    /// Accessible semantic status indicator dot (`Role::Status`).
    StatusDot {
        label: String,
        level: String,
    },
    /// Accessible structured key/value list (`Role::List` + `Role::ListItem`).
    KeyValueList {
        title: String,
        pairs: Vec<String>,
    },
    /// Accessible radial progress ring (`Role::ProgressBar`).
    ProgressRing {
        label: String,
        percent: i64,
    },
    /// Accessible chronological timeline (`Role::List` + `Role::ListItem`).
    Timeline {
        title: String,
        events: Vec<String>,
    },
    /// Accessible horizontal bar chart (`Role::List` + `Role::ListItem`, RTL-aware).
    BarChart {
        title: String,
        entries: Vec<String>,
        unit: String,
    },
    /// Accessible accented callout panel (`Role::Alert` / `Role::Status`, RTL-aware).
    Callout {
        kind: String,
        title: String,
        body: String,
    },
    /// Accessible 2-column KPI metric grid (`Role::List` + `Role::ListItem`, RTL-aware).
    MetricGrid {
        title: String,
        items: Vec<String>,
    },
    /// Accessible severity-colored log stream (`Role::List` + `Role::ListItem`, RTL-aware).
    LogStream {
        title: String,
        lines: Vec<String>,
    },
    /// Accessible color-intensity heatmap matrix (`Role::List` + `Role::ListItem`, RTL-aware).
    Heatmap {
        title: String,
        rows: Vec<String>,
    },
    /// Accessible unified diff viewer (`Role::List` + `Role::ListItem`, RTL-aware).
    DiffView {
        title: String,
        lines: Vec<String>,
    },
    /// Accessible stacked flamegraph (`Role::List` + `Role::ListItem`, RTL-aware).
    Flamegraph {
        title: String,
        frames: Vec<String>,
    },
    /// Accessible interactive command palette (`Role::List` + focusable `Role::ListItem`, RTL-aware).
    CommandPalette {
        title: String,
        items: Vec<String>,
        selected: usize,
        action_prefix: String,
    },
    /// Accessible multi-column Kanban board (`Role::List` + `Role::ListItem`, RTL-aware).
    KanbanBoard {
        title: String,
        columns: Vec<String>,
    },
    /// Accessible interactive severity-coded alert feed (`Role::List` + focusable `Role::ListItem`, RTL-aware).
    AlertFeed {
        title: String,
        alerts: Vec<String>,
        selected: usize,
        action_prefix: String,
    },
    /// Accessible horizontal Gantt schedule chart (`Role::List` + `Role::ListItem`, RTL-aware).
    GanttChart {
        title: String,
        tasks: Vec<String>,
    },
    /// Accessible interactive checklist (`Role::List` + focusable `Role::ListItem`, RTL-aware).
    Checklist {
        title: String,
        items: Vec<String>,
        selected: usize,
        action_prefix: String,
    },
    /// Accessible compact vertical distribution bar chart (`Role::List` + `Role::ListItem`, RTL-aware).
    SparkBar {
        title: String,
        bars: Vec<String>,
    },
    /// Accessible interactive execution step log (`Role::List` + focusable `Role::ListItem`, RTL-aware).
    StepLog {
        title: String,
        steps: Vec<String>,
        selected: usize,
        action_prefix: String,
    },
    /// Accessible hex + ASCII binary frame dump (`Role::List` + `Role::ListItem`, RTL-aware).
    HexDump {
        title: String,
        rows: Vec<String>,
    },
    /// Accessible interactive horizontal filter bar (`Role::List` + focusable `Role::ToggleButton`, RTL-aware).
    FilterBar {
        title: String,
        filters: Vec<String>,
        active_idx: usize,
        action_prefix: String,
    },
    /// Accessible compact 4-column status matrix grid (`Role::List` + `Role::ListItem`, RTL-aware).
    MatrixGrid {
        title: String,
        cells: Vec<String>,
    },
    /// Accessible interactive horizontal action pill bar (`Role::List` + focusable `Role::ToggleButton`, RTL-aware).
    ActionBar {
        title: String,
        actions: Vec<String>,
        active_idx: usize,
        action_prefix: String,
    },
    /// Accessible horizontal interval range bar chart (`Role::List` + `Role::ListItem`, RTL-aware).
    RangeBar {
        title: String,
        ranges: Vec<String>,
    },
    /// Accessible interactive segmented control (`Role::List` + focusable `Role::ToggleButton`, RTL-aware).
    SegmentControl {
        title: String,
        segments: Vec<String>,
        active_idx: usize,
        action_prefix: String,
    },
    /// Accessible OHLC candlestick chart (`Role::List` + `Role::ListItem`, RTL-aware).
    Candlestick {
        title: String,
        candles: Vec<String>,
    },
    /// Accessible interactive radio button group (`Role::List` + focusable `Role::RadioButton`, RTL-aware).
    RadioGroup {
        title: String,
        options: Vec<String>,
        active_idx: usize,
        action_prefix: String,
    },
    /// Accessible horizontal multi-meter bar group (`Role::List` + `Role::ListItem`, RTL-aware).
    MeterBar {
        title: String,
        meters: Vec<String>,
    },
    /// Accessible interactive tab strip (`Role::TabList` + focusable `Role::Tab`, RTL-aware).
    TabStrip {
        title: String,
        tabs: Vec<String>,
        active_idx: usize,
        action_prefix: String,
    },
    /// Accessible proportional donut chart (`Role::List` + `Role::ListItem`, RTL-aware).
    DonutChart {
        title: String,
        slices: Vec<String>,
    },
    /// Accessible interactive horizontal chip bar (`Role::List` + focusable `Role::ToggleButton`, RTL-aware).
    ChipBar {
        title: String,
        chips: Vec<String>,
        active_idx: usize,
        action_prefix: String,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum DrawCmd {
    FillRect {
        rect: Rect,
        color: Color,
    },
    StrokeRect {
        rect: Rect,
        color: Color,
        thickness: f32,
    },
    DrawText {
        x: f32,
        y: f32,
        text: String,
        color: Color,
        scale: f32,
    },
    PushClip {
        rect: Rect,
    },
    PopClip,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HitRegion {
    pub key: String,
    pub rect: Rect,
    pub action_id: Option<String>,
    pub input_id: Option<String>,
    pub focusable: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SemanticRole {
    Window,
    Heading,
    Text,
    Button,
    TextInput,
    CheckBox,
    Switch,
    Slider,
    TabList,
    Tab,
    ComboBox,
    Alert,
    Status,
    ProgressBar,
    Group,
    List,
    ListItem,
    Table,
    Row,
    Cell,
    Code,
    ToggleButton,
    Dialog,
    Disclosure,
    Navigation,
    Tree,
    TreeItem,
    RadioButton,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SemanticNode {
    pub key: String,
    pub role: SemanticRole,
    pub name: String,
    pub value: Option<String>,
    pub focusable: bool,
    pub focused: bool,
    pub enabled: bool,
    pub bounds: Rect,
    pub action_id: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct SemanticsTree {
    pub nodes: Vec<SemanticNode>,
    /// Optional backward/previous action mapped by widget key (used by `ComboBox` for `ArrowUp`/`ArrowLeft`).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub reverse_actions: BTreeMap<String, String>,
}

/// Result of resolving a horizontal arrow key (`ArrowLeft` / `ArrowRight`) against the focused widget.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum KeyNavOutcome {
    None,
    Action(String),
    FocusAndAction {
        focus_key: String,
        action_id: String,
    },
}

/// Resolves WAI-ARIA `Escape` dismissal for the topmost open `Dialog` modal,
/// falling back to the topmost dismissible `Toast` (`Alert`/`Status` with `action_id`).
pub fn resolve_escape_key(semantics: &SemanticsTree) -> Option<String> {
    if let Some(act) = semantics
        .nodes
        .iter()
        .rev()
        .find(|n| n.role == SemanticRole::Dialog && n.enabled)
        .and_then(|n| n.action_id.clone())
    {
        return Some(act);
    }
    semantics
        .nodes
        .iter()
        .rev()
        .find(|n| {
            matches!(n.role, SemanticRole::Alert | SemanticRole::Status)
                && n.enabled
                && n.action_id.is_some()
        })
        .and_then(|n| n.action_id.clone())
}

/// Resolves WAI-ARIA horizontal arrow key navigation for `Tab` (moves focus & activates sibling tab)
/// and `Slider` (`ArrowRight` dispatches `action_id`, `ArrowLeft` dispatches `<action_id>_dec`).
pub fn resolve_arrow_key(
    semantics: &SemanticsTree,
    focused_key: Option<&str>,
    is_right: bool,
) -> KeyNavOutcome {
    let Some(cur_key) = focused_key else {
        return KeyNavOutcome::None;
    };
    let Some(cur_node) = semantics
        .nodes
        .iter()
        .find(|n| n.key == cur_key && n.enabled)
    else {
        return KeyNavOutcome::None;
    };
    match cur_node.role {
        SemanticRole::Slider => {
            let Some(ref aid) = cur_node.action_id else {
                return KeyNavOutcome::None;
            };
            if is_right {
                KeyNavOutcome::Action(aid.clone())
            } else {
                KeyNavOutcome::Action(format!("{aid}_dec"))
            }
        }
        SemanticRole::Tab => {
            let marker = if cur_key.contains("_tstrip_") {
                "_tstrip_"
            } else {
                "_tab_"
            };
            let prefix = cur_key
                .rsplit_once(marker)
                .map(|(p, _)| format!("{p}{marker}"));
            let siblings: Vec<&SemanticNode> = semantics
                .nodes
                .iter()
                .filter(|n| {
                    n.role == SemanticRole::Tab
                        && n.enabled
                        && match &prefix {
                            Some(p) => n.key.starts_with(p),
                            None => true,
                        }
                })
                .collect();
            if siblings.is_empty() {
                return KeyNavOutcome::None;
            }
            let cur_idx = siblings.iter().position(|n| n.key == cur_key).unwrap_or(0);
            let next_idx = if is_right {
                (cur_idx + 1) % siblings.len()
            } else if cur_idx == 0 {
                siblings.len() - 1
            } else {
                cur_idx - 1
            };
            let target = siblings[next_idx];
            if let Some(ref aid) = target.action_id {
                KeyNavOutcome::FocusAndAction {
                    focus_key: target.key.clone(),
                    action_id: aid.clone(),
                }
            } else {
                KeyNavOutcome::None
            }
        }
        SemanticRole::ToggleButton
            if cur_key.contains("_tag_")
                || cur_key.contains("_flt_")
                || cur_key.contains("_act_")
                || cur_key.contains("_seg_")
                || cur_key.contains("_cbar_") =>
        {
            let marker = if cur_key.contains("_act_") {
                "_act_"
            } else if cur_key.contains("_flt_") {
                "_flt_"
            } else if cur_key.contains("_seg_") {
                "_seg_"
            } else if cur_key.contains("_cbar_") {
                "_cbar_"
            } else {
                "_tag_"
            };
            let prefix = cur_key
                .rsplit_once(marker)
                .map(|(p, _)| format!("{p}{marker}"));
            let siblings: Vec<&SemanticNode> = semantics
                .nodes
                .iter()
                .filter(|n| {
                    n.role == SemanticRole::ToggleButton
                        && n.enabled
                        && match &prefix {
                            Some(p) => n.key.starts_with(p),
                            None => true,
                        }
                })
                .collect();
            if siblings.is_empty() {
                return KeyNavOutcome::None;
            }
            let cur_idx = siblings.iter().position(|n| n.key == cur_key).unwrap_or(0);
            let next_idx = if is_right {
                (cur_idx + 1) % siblings.len()
            } else if cur_idx == 0 {
                siblings.len() - 1
            } else {
                cur_idx - 1
            };
            let target = siblings[next_idx];
            if let Some(ref aid) = target.action_id {
                KeyNavOutcome::FocusAndAction {
                    focus_key: target.key.clone(),
                    action_id: aid.clone(),
                }
            } else {
                KeyNavOutcome::None
            }
        }
        SemanticRole::RadioButton if cur_key.contains("_rad_") => {
            let marker = "_rad_";
            let prefix = cur_key
                .rsplit_once(marker)
                .map(|(p, _)| format!("{p}{marker}"));
            let siblings: Vec<&SemanticNode> = semantics
                .nodes
                .iter()
                .filter(|n| {
                    n.role == SemanticRole::RadioButton
                        && n.enabled
                        && match &prefix {
                            Some(p) => n.key.starts_with(p),
                            None => true,
                        }
                })
                .collect();
            if siblings.is_empty() {
                return KeyNavOutcome::None;
            }
            let cur_idx = siblings.iter().position(|n| n.key == cur_key).unwrap_or(0);
            let next_idx = if is_right {
                (cur_idx + 1) % siblings.len()
            } else if cur_idx == 0 {
                siblings.len() - 1
            } else {
                cur_idx - 1
            };
            let target = siblings[next_idx];
            if let Some(ref aid) = target.action_id {
                KeyNavOutcome::FocusAndAction {
                    focus_key: target.key.clone(),
                    action_id: aid.clone(),
                }
            } else {
                KeyNavOutcome::None
            }
        }
        SemanticRole::ComboBox => {
            if is_right {
                cur_node
                    .action_id
                    .as_ref()
                    .map(|aid| KeyNavOutcome::Action(aid.clone()))
                    .unwrap_or(KeyNavOutcome::None)
            } else {
                semantics
                    .reverse_actions
                    .get(cur_key)
                    .map(|aid| KeyNavOutcome::Action(aid.clone()))
                    .unwrap_or(KeyNavOutcome::None)
            }
        }
        _ => KeyNavOutcome::None,
    }
}

/// Resolves vertical arrow key navigation (`ArrowDown` / `ArrowUp`) against focused `ComboBox` controls.
pub fn resolve_vertical_arrow_key(
    semantics: &SemanticsTree,
    focused_key: Option<&str>,
    is_down: bool,
) -> KeyNavOutcome {
    let Some(cur_key) = focused_key else {
        return KeyNavOutcome::None;
    };
    let Some(cur_node) = semantics
        .nodes
        .iter()
        .find(|n| n.key == cur_key && n.enabled)
    else {
        return KeyNavOutcome::None;
    };
    if cur_node.role == SemanticRole::ComboBox || cur_node.role == SemanticRole::RadioButton {
        resolve_arrow_key(semantics, focused_key, is_down)
    } else if cur_node.role == SemanticRole::TreeItem
        || (cur_node.role == SemanticRole::ListItem
            && (cur_key.contains("_cmd_")
                || cur_key.contains("_alrt_")
                || cur_key.contains("_chk_")
                || cur_key.contains("_slog_")))
    {
        let marker = if cur_node.role == SemanticRole::TreeItem {
            "_item_"
        } else if cur_key.contains("_alrt_") {
            "_alrt_"
        } else if cur_key.contains("_chk_") {
            "_chk_"
        } else if cur_key.contains("_slog_") {
            "_slog_"
        } else {
            "_cmd_"
        };
        let prefix = cur_key
            .rsplit_once(marker)
            .map(|(p, _)| format!("{p}{marker}"));
        let siblings: Vec<&SemanticNode> = semantics
            .nodes
            .iter()
            .filter(|n| {
                n.role == cur_node.role
                    && n.enabled
                    && match &prefix {
                        Some(p) => n.key.starts_with(p),
                        None => true,
                    }
            })
            .collect();
        if siblings.is_empty() {
            return KeyNavOutcome::None;
        }
        let cur_idx = siblings.iter().position(|n| n.key == cur_key).unwrap_or(0);
        let next_idx = if is_down {
            (cur_idx + 1) % siblings.len()
        } else if cur_idx == 0 {
            siblings.len() - 1
        } else {
            cur_idx - 1
        };
        let target = siblings[next_idx];
        if let Some(ref aid) = target.action_id {
            KeyNavOutcome::FocusAndAction {
                focus_key: target.key.clone(),
                action_id: aid.clone(),
            }
        } else {
            KeyNavOutcome::None
        }
    } else {
        KeyNavOutcome::None
    }
}

impl SemanticsTree {
    pub fn focusable_keys(&self) -> Vec<String> {
        self.nodes
            .iter()
            .filter(|n| n.focusable && n.enabled)
            .map(|n| n.key.clone())
            .collect()
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct DisplayList {
    pub width: f32,
    pub height: f32,
    pub commands: Vec<DrawCmd>,
    pub hit_regions: Vec<HitRegion>,
    pub semantics: SemanticsTree,
    pub materialized_nodes: usize,
}

impl DisplayList {
    pub fn hit_test(&self, x: f32, y: f32) -> Option<&HitRegion> {
        self.hit_regions
            .iter()
            .rev()
            .find(|r| r.rect.contains(x, y))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ReconcileStats {
    pub reused: usize,
    pub mounted: usize,
    pub unmounted: usize,
}

/// Computes stable-key reconciliation stats between previous and current UI key sets.
pub fn reconcile_keys(prev: &HashSet<String>, next: &HashSet<String>) -> ReconcileStats {
    let reused = next.intersection(prev).count();
    let mounted = next.difference(prev).count();
    let unmounted = prev.difference(next).count();
    ReconcileStats {
        reused,
        mounted,
        unmounted,
    }
}

/// Helper to compute the visible slice range `[start, end)` for a virtualized list.
pub fn virtual_window(
    total_items: usize,
    row_height: f32,
    scroll_offset: f32,
    viewport_height: f32,
    overscan: usize,
) -> (usize, usize) {
    if total_items == 0 || row_height <= 0.0 || viewport_height <= 0.0 {
        return (0, 0);
    }
    let first = (scroll_offset.max(0.0) / row_height).floor() as usize;
    let visible_count = (viewport_height / row_height).ceil() as usize + 1;
    let start = first.saturating_sub(overscan).min(total_items);
    let end = (first + visible_count + overscan).min(total_items);
    (start, end)
}

/// Compiles a declarative `UiNode` tree into a `DisplayList` + `SemanticsTree`.
pub fn build_scene(
    root: &UiNode,
    width: f32,
    height: f32,
    theme: &Theme,
    focused_key: Option<&str>,
) -> DisplayList {
    let mut dl = DisplayList {
        width,
        height,
        commands: Vec::with_capacity(64),
        hit_regions: Vec::with_capacity(32),
        semantics: SemanticsTree::default(),
        materialized_nodes: 0,
    };

    dl.commands.push(DrawCmd::FillRect {
        rect: Rect {
            x: 0.0,
            y: 0.0,
            w: width,
            h: height,
        },
        color: theme.bg,
    });

    dl.semantics.nodes.push(SemanticNode {
        key: "window".to_string(),
        role: SemanticRole::Window,
        name: "NEXARY Application".to_string(),
        value: None,
        focusable: false,
        focused: false,
        enabled: true,
        bounds: Rect {
            x: 0.0,
            y: 0.0,
            w: width,
            h: height,
        },
        action_id: None,
    });

    let avail = Rect {
        x: 0.0,
        y: 0.0,
        w: width,
        h: height,
    };
    layout_node(root, avail, theme, focused_key, &mut dl);
    dl
}

fn layout_node(
    node: &UiNode,
    avail: Rect,
    theme: &Theme,
    focused_key: Option<&str>,
    dl: &mut DisplayList,
) -> f32 {
    dl.materialized_nodes += 1;
    let scale = theme.font_scale.clamp(0.75, 2.5);

    match &node.kind {
        UiNodeKind::Column {
            gap,
            padding,
            children,
        } => {
            let heights: Vec<f32> = children
                .iter()
                .map(|c| layout::estimate_node_height(c, avail.h, theme.font_scale))
                .collect();
            let rects = layout::solve_flex_children(
                false,
                avail,
                *gap,
                *padding,
                theme.direction,
                &heights,
            );
            let mut max_bottom = avail.y + *padding;
            for (child, child_rect) in children.iter().zip(rects) {
                let h = layout_node(child, child_rect, theme, focused_key, dl);
                max_bottom = max_bottom.max(child_rect.y + h);
            }
            (max_bottom + *padding) - avail.y
        }
        UiNodeKind::Row { gap, children } => {
            if children.is_empty() {
                return 0.0;
            }
            let heights: Vec<f32> = children
                .iter()
                .map(|c| layout::estimate_node_height(c, avail.h, theme.font_scale))
                .collect();
            let rects =
                layout::solve_flex_children(true, avail, *gap, 0.0, theme.direction, &heights);
            let mut max_h = 0.0f32;
            for (child, child_rect) in children.iter().zip(rects) {
                let ch = layout_node(child, child_rect, theme, focused_key, dl);
                if ch > max_h {
                    max_h = ch;
                }
            }
            max_h
        }
        UiNodeKind::Card { title, children } => {
            let pad = 12.0 * scale;
            let header_h = if title.is_empty() { 0.0 } else { 24.0 * scale };
            let child_heights: Vec<f32> = children
                .iter()
                .map(|c| layout::estimate_node_height(c, avail.h, theme.font_scale))
                .collect();
            let est_h = layout::estimate_node_height(node, avail.h, theme.font_scale);
            let card_rect = Rect {
                x: avail.x,
                y: avail.y,
                w: avail.w,
                h: est_h,
            };
            dl.commands.push(DrawCmd::FillRect {
                rect: card_rect,
                color: theme.surface,
            });
            dl.commands.push(DrawCmd::StrokeRect {
                rect: card_rect,
                color: theme.border,
                thickness: 1.5,
            });
            dl.semantics.nodes.push(SemanticNode {
                key: node.key.clone(),
                role: SemanticRole::Group,
                name: title.clone(),
                value: None,
                focusable: false,
                focused: false,
                enabled: true,
                bounds: card_rect,
                action_id: None,
            });
            if !title.is_empty() {
                dl.commands.push(DrawCmd::DrawText {
                    x: card_rect.x + pad,
                    y: card_rect.y + pad * 0.75,
                    text: title.clone(),
                    color: theme.primary,
                    scale: 1.2 * scale,
                });
            }
            let inner_avail = Rect {
                x: card_rect.x + pad,
                y: card_rect.y + pad + header_h,
                w: (card_rect.w - 2.0 * pad).max(1.0),
                h: (est_h - 2.0 * pad - header_h).max(1.0),
            };
            let rects = layout::solve_flex_children(
                false,
                inner_avail,
                8.0,
                0.0,
                theme.direction,
                &child_heights,
            );
            let mut max_bottom = inner_avail.y;
            for (child, child_rect) in children.iter().zip(rects) {
                let ch = layout_node(child, child_rect, theme, focused_key, dl);
                max_bottom = max_bottom.max(child_rect.y + ch);
            }
            (max_bottom + pad - avail.y).max(est_h)
        }
        UiNodeKind::Modal {
            title,
            visible,
            close_action_id,
            children,
        } => {
            if !*visible {
                return 0.0;
            }
            let pad = 14.0 * scale;
            let header_h = (32.0 * scale).max(30.0);
            let child_heights: Vec<f32> = children
                .iter()
                .map(|c| layout::estimate_node_height(c, avail.h, theme.font_scale))
                .collect();
            let est_h = layout::estimate_node_height(node, avail.h, theme.font_scale);
            let modal_rect = Rect {
                x: avail.x,
                y: avail.y,
                w: avail.w,
                h: est_h,
            };
            let bg_col = if theme.high_contrast {
                Color::rgb(0, 0, 0)
            } else {
                Color::rgb(26, 32, 44)
            };
            dl.commands.push(DrawCmd::FillRect {
                rect: modal_rect,
                color: bg_col,
            });
            let header_rect = Rect {
                x: modal_rect.x,
                y: modal_rect.y,
                w: modal_rect.w,
                h: header_h,
            };
            dl.commands.push(DrawCmd::FillRect {
                rect: header_rect,
                color: theme.surface,
            });
            dl.commands.push(DrawCmd::StrokeRect {
                rect: modal_rect,
                color: theme.primary,
                thickness: 2.0,
            });
            dl.commands.push(DrawCmd::DrawText {
                x: modal_rect.x + pad,
                y: modal_rect.y + (header_h - 10.0 * scale) * 0.5,
                text: title.clone(),
                color: theme.text,
                scale: 1.05 * scale,
            });
            let close_w = (34.0 * scale).max(30.0);
            let close_x = if theme.direction == TextDirection::Rtl {
                modal_rect.x + 6.0
            } else {
                (modal_rect.x + modal_rect.w - close_w - 6.0).max(modal_rect.x + 6.0)
            };
            let close_rect = Rect {
                x: close_x,
                y: modal_rect.y + 3.0,
                w: close_w,
                h: (header_h - 6.0).max(20.0),
            };
            let close_key = format!("{}_close", node.key);
            let close_focused = focused_key == Some(close_key.as_str());
            dl.commands.push(DrawCmd::FillRect {
                rect: close_rect,
                color: theme.bg,
            });
            dl.commands.push(DrawCmd::StrokeRect {
                rect: close_rect,
                color: if close_focused {
                    theme.focus_ring
                } else {
                    theme.border
                },
                thickness: if close_focused { 2.5 } else { 1.0 },
            });
            dl.commands.push(DrawCmd::DrawText {
                x: close_rect.x + 8.0,
                y: close_rect.y + (close_rect.h - 8.0 * scale) * 0.5,
                text: "X".to_string(),
                color: theme.text,
                scale: 0.9 * scale,
            });
            dl.hit_regions.push(HitRegion {
                key: close_key.clone(),
                rect: close_rect,
                action_id: Some(close_action_id.clone()),
                input_id: None,
                focusable: true,
            });
            dl.semantics.nodes.push(SemanticNode {
                key: node.key.clone(),
                role: SemanticRole::Dialog,
                name: title.clone(),
                value: Some("open".to_string()),
                focusable: false,
                focused: false,
                enabled: true,
                bounds: modal_rect,
                action_id: Some(close_action_id.clone()),
            });
            dl.semantics.nodes.push(SemanticNode {
                key: close_key,
                role: SemanticRole::Button,
                name: format!("Close {title}"),
                value: None,
                focusable: true,
                focused: close_focused,
                enabled: true,
                bounds: close_rect,
                action_id: Some(close_action_id.clone()),
            });
            let inner_avail = Rect {
                x: modal_rect.x + pad,
                y: modal_rect.y + header_h + pad * 0.75,
                w: (modal_rect.w - 2.0 * pad).max(1.0),
                h: (est_h - header_h - 1.5 * pad).max(1.0),
            };
            let rects = layout::solve_flex_children(
                false,
                inner_avail,
                8.0,
                0.0,
                theme.direction,
                &child_heights,
            );
            let mut max_bottom = inner_avail.y;
            for (child, child_rect) in children.iter().zip(rects) {
                let ch = layout_node(child, child_rect, theme, focused_key, dl);
                max_bottom = max_bottom.max(child_rect.y + ch);
            }
            ((max_bottom - modal_rect.y) + pad).max(est_h)
        }
        UiNodeKind::Accordion {
            title,
            expanded,
            toggle_action_id,
            children,
        } => {
            let header_h = (34.0 * scale).max(32.0);
            let pad = 10.0 * scale;
            let header_rect = Rect {
                x: avail.x,
                y: avail.y,
                w: avail.w,
                h: header_h,
            };
            let is_focused = focused_key == Some(node.key.as_str());
            dl.commands.push(DrawCmd::FillRect {
                rect: header_rect,
                color: theme.surface,
            });
            dl.commands.push(DrawCmd::StrokeRect {
                rect: header_rect,
                color: if is_focused {
                    theme.focus_ring
                } else {
                    theme.border
                },
                thickness: if is_focused { 2.5 } else { 1.0 },
            });
            let glyph = if *expanded { "[v] " } else { "[>] " };
            dl.commands.push(DrawCmd::DrawText {
                x: header_rect.x + pad,
                y: header_rect.y + (header_h - 9.0 * scale) * 0.5,
                text: format!("{glyph}{title}"),
                color: theme.text,
                scale: 0.95 * scale,
            });
            dl.hit_regions.push(HitRegion {
                key: node.key.clone(),
                rect: header_rect,
                action_id: Some(toggle_action_id.clone()),
                input_id: None,
                focusable: true,
            });
            dl.semantics.nodes.push(SemanticNode {
                key: node.key.clone(),
                role: SemanticRole::Disclosure,
                name: title.clone(),
                value: Some(if *expanded { "true" } else { "false" }.to_string()),
                focusable: true,
                focused: is_focused,
                enabled: true,
                bounds: header_rect,
                action_id: Some(toggle_action_id.clone()),
            });
            if !*expanded {
                return header_h;
            }
            let est_h = layout::estimate_node_height(node, avail.h, theme.font_scale);
            let body_rect = Rect {
                x: avail.x,
                y: avail.y + header_h,
                w: avail.w,
                h: (est_h - header_h).max(pad * 2.0),
            };
            dl.commands.push(DrawCmd::FillRect {
                rect: body_rect,
                color: theme.bg,
            });
            dl.commands.push(DrawCmd::StrokeRect {
                rect: body_rect,
                color: theme.border,
                thickness: 1.0,
            });
            let child_heights: Vec<f32> = children
                .iter()
                .map(|c| layout::estimate_node_height(c, avail.h, theme.font_scale))
                .collect();
            let inner_avail = Rect {
                x: body_rect.x + pad,
                y: body_rect.y + pad,
                w: (body_rect.w - 2.0 * pad).max(1.0),
                h: (body_rect.h - 2.0 * pad).max(1.0),
            };
            let rects = layout::solve_flex_children(
                false,
                inner_avail,
                6.0,
                0.0,
                theme.direction,
                &child_heights,
            );
            let mut max_bottom = inner_avail.y;
            for (child, child_rect) in children.iter().zip(rects) {
                let ch = layout_node(child, child_rect, theme, focused_key, dl);
                max_bottom = max_bottom.max(child_rect.y + ch);
            }
            ((max_bottom - avail.y) + pad).max(est_h)
        }
        UiNodeKind::SplitPane {
            ratio_pct,
            left,
            right,
        } => {
            let ratio = (*ratio_pct).clamp(20, 80);
            let est_h = layout::estimate_node_height(node, avail.h, theme.font_scale);
            let pad = 8.0 * scale;
            let div_w = 4.0;
            let gap = 6.0;
            let inner_w = (avail.w - 2.0 * pad - div_w - 2.0 * gap).max(20.0);
            let left_w = (inner_w * (ratio as f32) / 100.0).max(10.0);
            let right_w = (inner_w - left_w).max(10.0);
            let (left_x, div_x, right_x) = if theme.direction == TextDirection::Rtl {
                let rx = avail.x + pad;
                let dx = rx + right_w + gap;
                let lx = dx + div_w + gap;
                (lx, dx, rx)
            } else {
                let lx = avail.x + pad;
                let dx = lx + left_w + gap;
                let rx = dx + div_w + gap;
                (lx, dx, rx)
            };
            let outer_rect = Rect {
                x: avail.x,
                y: avail.y,
                w: avail.w,
                h: est_h,
            };
            dl.commands.push(DrawCmd::FillRect {
                rect: outer_rect,
                color: theme.surface,
            });
            dl.commands.push(DrawCmd::StrokeRect {
                rect: outer_rect,
                color: theme.border,
                thickness: 1.0,
            });
            dl.commands.push(DrawCmd::FillRect {
                rect: Rect {
                    x: div_x,
                    y: avail.y + pad,
                    w: div_w,
                    h: (est_h - 2.0 * pad).max(4.0),
                },
                color: theme.border,
            });
            dl.semantics.nodes.push(SemanticNode {
                key: node.key.clone(),
                role: SemanticRole::Group,
                name: "SplitPane".to_string(),
                value: Some(format!("{ratio}%")),
                focusable: false,
                focused: false,
                enabled: true,
                bounds: outer_rect,
                action_id: None,
            });

            let mut max_bottom = avail.y + pad;
            for (pane_children, px, pw) in [(left, left_x, left_w), (right, right_x, right_w)] {
                let heights: Vec<f32> = pane_children
                    .iter()
                    .map(|c| layout::estimate_node_height(c, avail.h, theme.font_scale))
                    .collect();
                let pane_avail = Rect {
                    x: px,
                    y: avail.y + pad,
                    w: pw,
                    h: (est_h - 2.0 * pad).max(1.0),
                };
                let rects = layout::solve_flex_children(
                    false,
                    pane_avail,
                    6.0,
                    0.0,
                    theme.direction,
                    &heights,
                );
                for (child, child_rect) in pane_children.iter().zip(rects) {
                    let ch = layout_node(child, child_rect, theme, focused_key, dl);
                    max_bottom = max_bottom.max(child_rect.y + ch);
                }
            }
            ((max_bottom - avail.y) + pad).max(est_h)
        }
        _ => widgets::render_leaf_widget(node, avail, theme, focused_key, dl),
    }
}

#[cfg(test)]
mod tests;
