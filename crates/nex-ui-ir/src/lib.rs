#![forbid(unsafe_code)]

//! `nex-ui-ir`: UI declarativa independiente del renderer (`arquitectura/04_canvas.md`).
//! - Árbol declarativo con claves estables (`NodeKey`) y reconciliación.
//! - Virtualización de listas (`VirtualList`) sin materializar 100k widgets.
//! - Layout Flex/RTL en unidades lógicas con escalado de fuente y DPI.
//! - `DisplayList` tipada + hit-testing.
//! - `SemanticsTree` accesible (roles, nombres, foco teclado, acciones).

pub mod layout;
pub mod text;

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
            let prefix = cur_key
                .rsplit_once("_tab_")
                .map(|(p, _)| format!("{p}_tab_"));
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
                || cur_key.contains("_act_") =>
        {
            let marker = if cur_key.contains("_act_") {
                "_act_"
            } else if cur_key.contains("_flt_") {
                "_flt_"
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
    if cur_node.role == SemanticRole::ComboBox {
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
    let is_focused = focused_key == Some(node.key.as_str());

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
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn virtual_list_100k_only_materializes_visible_window() {
        let total = 100_000usize;
        let (start, end) = virtual_window(total, 28.0, 5600.0, 420.0, 2);
        assert!(end - start <= 25);
        let rows: Vec<VirtualRow> = (start..end)
            .map(|i| VirtualRow {
                key: format!("row-{i}"),
                primary_text: format!("Item #{i}"),
                secondary_text: "OK".to_string(),
                action_id: Some(format!("select:{i}")),
            })
            .collect();
        let tree = UiNode {
            key: "root".to_string(),
            kind: UiNodeKind::VirtualList {
                label: "Items".to_string(),
                total_items: total,
                row_height: 28.0,
                scroll_offset: 5600.0,
                viewport_height: 420.0,
                visible_start: start,
                visible_rows: rows,
            },
        };
        let dl = build_scene(&tree, 800.0, 600.0, &Theme::default(), None);
        assert!(dl.materialized_nodes < 30);
    }

    #[test]
    fn rtl_row_reverses_visual_x_order() {
        let row = UiNode {
            key: "r".to_string(),
            kind: UiNodeKind::Row {
                gap: 10.0,
                children: vec![
                    UiNode {
                        key: "first".to_string(),
                        kind: UiNodeKind::Button {
                            label: "A".to_string(),
                            action_id: "a".to_string(),
                            enabled: true,
                        },
                    },
                    UiNode {
                        key: "second".to_string(),
                        kind: UiNodeKind::Button {
                            label: "B".to_string(),
                            action_id: "b".to_string(),
                            enabled: true,
                        },
                    },
                ],
            },
        };
        let mut theme = Theme::default();
        theme.direction = TextDirection::Rtl;
        let dl = build_scene(&row, 400.0, 100.0, &theme, None);
        let first = dl.hit_regions.iter().find(|r| r.key == "first").expect("a");
        let second = dl
            .hit_regions
            .iter()
            .find(|r| r.key == "second")
            .expect("b");
        assert!(first.rect.x > second.rect.x);
    }

    #[test]
    fn breadcrumb_and_pagination_emit_navigation_semantics_and_rtl() {
        let tree = UiNode::column(
            "root",
            vec![
                UiNode::breadcrumb(
                    "bc",
                    vec![
                        "Registry".to_string(),
                        "Stdlib".to_string(),
                        "nex-http".to_string(),
                    ],
                    "crumb_",
                ),
                UiNode::pagination("pg", 1, 3, "page_"),
            ],
        );
        let mut theme = Theme::default();
        theme.direction = TextDirection::Rtl;
        let dl = build_scene(&tree, 600.0, 200.0, &theme, None);
        assert!(dl
            .semantics
            .nodes
            .iter()
            .any(|n| n.role == SemanticRole::Navigation && n.name == "Breadcrumb"));
        assert!(dl.semantics.nodes.iter().any(|n| {
            n.role == SemanticRole::Navigation
                && n.name == "Pagination"
                && n.value.as_deref() == Some("1/3")
        }));
        let c0 = dl
            .hit_regions
            .iter()
            .find(|r| r.action_id.as_deref() == Some("crumb_0"))
            .expect("crumb 0");
        let c1 = dl
            .hit_regions
            .iter()
            .find(|r| r.action_id.as_deref() == Some("crumb_1"))
            .expect("crumb 1");
        assert!(
            c0.rect.x > c1.rect.x,
            "RTL breadcrumb must flow right-to-left"
        );
        assert!(
            !dl.hit_regions
                .iter()
                .any(|r| r.action_id.as_deref() == Some("page_prev")),
            "Prev must not be clickable on page 1"
        );
        assert!(dl
            .semantics
            .nodes
            .iter()
            .any(|n| n.name == "Prev" && !n.enabled));
        assert!(dl
            .hit_regions
            .iter()
            .any(|r| r.action_id.as_deref() == Some("page_next")));
    }

    #[test]
    fn stepper_and_tree_view_emit_semantics_and_vertical_keyboard_nav() {
        let tree = UiNode::column(
            "root",
            vec![
                UiNode::stepper(
                    "stp",
                    vec![
                        "Lint".to_string(),
                        "Build".to_string(),
                        "Deploy".to_string(),
                    ],
                    1,
                    "step_",
                ),
                UiNode::tree_view(
                    "tv",
                    "Jobs",
                    vec![
                        "0|pipeline".to_string(),
                        "1|build-x64".to_string(),
                        "1|test-wasm".to_string(),
                    ],
                    0,
                    "node_",
                ),
            ],
        );
        let dl = build_scene(&tree, 640.0, 320.0, &Theme::default(), None);
        assert!(dl
            .semantics
            .nodes
            .iter()
            .any(|n| n.name == "Lint" && n.value.as_deref() == Some("completed")));
        assert!(dl
            .semantics
            .nodes
            .iter()
            .any(|n| n.name == "Build" && n.value.as_deref() == Some("current")));
        assert!(dl
            .semantics
            .nodes
            .iter()
            .any(|n| n.name == "Deploy" && n.value.as_deref() == Some("upcoming")));
        assert!(dl
            .semantics
            .nodes
            .iter()
            .any(|n| n.role == SemanticRole::Tree && n.name == "Jobs"));
        let nav = resolve_vertical_arrow_key(&dl.semantics, Some("tv_item_0"), true);
        assert_eq!(
            nav,
            KeyNavOutcome::FocusAndAction {
                focus_key: "tv_item_1".to_string(),
                action_id: "node_1".to_string(),
            }
        );
    }

    #[test]
    fn split_pane_rtl_swaps_panes_and_gauge_emits_progress_semantics() {
        let tree = UiNode::split_pane(
            "sp",
            40,
            vec![UiNode::button("left_btn", "Left", "act_l")],
            vec![UiNode::gauge("g1", "RPS", 7500, 10000, "req/s")],
        );
        let dl_ltr = build_scene(&tree, 800.0, 200.0, &Theme::default(), None);
        let left_ltr = dl_ltr
            .semantics
            .nodes
            .iter()
            .find(|n| n.key == "left_btn")
            .expect("left ltr");
        let gauge_ltr = dl_ltr
            .semantics
            .nodes
            .iter()
            .find(|n| n.key == "g1")
            .expect("gauge ltr");
        assert!(left_ltr.bounds.x < gauge_ltr.bounds.x);
        assert_eq!(gauge_ltr.role, SemanticRole::ProgressBar);
        assert_eq!(gauge_ltr.value.as_deref(), Some("7500/10000 req/s (75%)"));

        let mut rtl = Theme::default();
        rtl.direction = TextDirection::Rtl;
        let dl_rtl = build_scene(&tree, 800.0, 200.0, &rtl, None);
        let left_rtl = dl_rtl
            .semantics
            .nodes
            .iter()
            .find(|n| n.key == "left_btn")
            .expect("left rtl");
        let gauge_rtl = dl_rtl
            .semantics
            .nodes
            .iter()
            .find(|n| n.key == "g1")
            .expect("gauge rtl");
        assert!(left_rtl.bounds.x > gauge_rtl.bounds.x);
    }

    #[test]
    fn sparkline_and_tag_group_emit_semantics_rtl_and_arrow_nav() {
        let tree = UiNode::column(
            "root",
            vec![
                UiNode::tag_group(
                    "tg",
                    "Region",
                    vec![
                        "us-east".to_string(),
                        "eu-west".to_string(),
                        "ap-south".to_string(),
                    ],
                    0,
                    "reg_",
                ),
                UiNode::sparkline("sp", "Latency", vec![12, 18, 15, 24], "ms"),
            ],
        );
        let dl_ltr = build_scene(&tree, 640.0, 240.0, &Theme::default(), None);
        assert!(dl_ltr.semantics.nodes.iter().any(|n| {
            n.role == SemanticRole::Status
                && n.name == "Latency"
                && n.value.as_deref() == Some("min=12 max=24 last=24 ms (n=4)")
        }));
        assert!(dl_ltr.semantics.nodes.iter().any(|n| {
            n.role == SemanticRole::List
                && n.name == "Region"
                && n.value.as_deref() == Some("us-east")
        }));
        let t0_ltr = dl_ltr
            .semantics
            .nodes
            .iter()
            .find(|n| n.key == "tg_tag_0")
            .expect("tag 0 ltr");
        let t1_ltr = dl_ltr
            .semantics
            .nodes
            .iter()
            .find(|n| n.key == "tg_tag_1")
            .expect("tag 1 ltr");
        assert!(t0_ltr.bounds.x < t1_ltr.bounds.x);
        assert_eq!(
            resolve_arrow_key(&dl_ltr.semantics, Some("tg_tag_0"), true),
            KeyNavOutcome::FocusAndAction {
                focus_key: "tg_tag_1".to_string(),
                action_id: "reg_1".to_string(),
            }
        );

        let mut rtl = Theme::default();
        rtl.direction = TextDirection::Rtl;
        let dl_rtl = build_scene(&tree, 640.0, 240.0, &rtl, None);
        let t0_rtl = dl_rtl
            .semantics
            .nodes
            .iter()
            .find(|n| n.key == "tg_tag_0")
            .expect("tag 0 rtl");
        let t1_rtl = dl_rtl
            .semantics
            .nodes
            .iter()
            .find(|n| n.key == "tg_tag_1")
            .expect("tag 1 rtl");
        assert!(t0_rtl.bounds.x > t1_rtl.bounds.x);
    }

    #[test]
    fn status_dot_and_key_value_list_emit_semantics_and_rtl() {
        let tree = UiNode::column(
            "root",
            vec![
                UiNode::status_dot("sd", "Control Plane", "healthy"),
                UiNode::key_value_list(
                    "kvl",
                    "Cluster Summary",
                    vec![
                        "Region|us-east-1".to_string(),
                        "Quorum|3/3 online".to_string(),
                    ],
                ),
            ],
        );
        let dl_ltr = build_scene(&tree, 640.0, 260.0, &Theme::default(), None);
        assert!(dl_ltr.semantics.nodes.iter().any(|n| {
            n.role == SemanticRole::Status
                && n.name == "Control Plane"
                && n.value.as_deref() == Some("healthy")
        }));
        assert!(dl_ltr.semantics.nodes.iter().any(|n| {
            n.role == SemanticRole::List
                && n.name == "Cluster Summary"
                && n.value.as_deref() == Some("2 items")
        }));
        assert!(dl_ltr.semantics.nodes.iter().any(|n| {
            n.role == SemanticRole::ListItem
                && n.name == "Region"
                && n.value.as_deref() == Some("us-east-1")
        }));
        let find_text_x = |dl: &DisplayList, needle: &str| -> f32 {
            dl.commands
                .iter()
                .find_map(|c| match c {
                    DrawCmd::DrawText { x, text, .. } if text == needle => Some(*x),
                    _ => None,
                })
                .expect("draw text")
        };
        assert!(find_text_x(&dl_ltr, "Region") < find_text_x(&dl_ltr, "us-east-1"));

        let mut rtl = Theme::default();
        rtl.direction = TextDirection::Rtl;
        let dl_rtl = build_scene(&tree, 640.0, 260.0, &rtl, None);
        assert!(find_text_x(&dl_rtl, "Region") > find_text_x(&dl_rtl, "us-east-1"));
        let dot_x_ltr = dl_ltr
            .commands
            .iter()
            .find_map(|c| match c {
                DrawCmd::FillRect { rect, color } if *color == Color::rgb(22, 163, 74) => {
                    Some(rect.x)
                }
                _ => None,
            })
            .expect("dot ltr");
        let dot_x_rtl = dl_rtl
            .commands
            .iter()
            .find_map(|c| match c {
                DrawCmd::FillRect { rect, color } if *color == Color::rgb(22, 163, 74) => {
                    Some(rect.x)
                }
                _ => None,
            })
            .expect("dot rtl");
        assert!(dot_x_rtl > dot_x_ltr);
    }

    #[test]
    fn progress_ring_and_timeline_emit_semantics_and_rtl() {
        let tree = UiNode::column(
            "root",
            vec![
                UiNode::progress_ring("pr", "Rollout", 75),
                UiNode::timeline(
                    "tl",
                    "Release Steps",
                    vec![
                        "done|Build|SHA verified".to_string(),
                        "active|Canary|25% traffic".to_string(),
                        "pending|Global|Waiting gate".to_string(),
                    ],
                ),
            ],
        );
        let dl_ltr = build_scene(&tree, 640.0, 300.0, &Theme::default(), None);
        assert!(dl_ltr.semantics.nodes.iter().any(|n| {
            n.role == SemanticRole::ProgressBar
                && n.name == "Rollout"
                && n.value.as_deref() == Some("75%")
        }));
        assert!(dl_ltr.semantics.nodes.iter().any(|n| {
            n.role == SemanticRole::List
                && n.name == "Release Steps"
                && n.value.as_deref() == Some("3 events")
        }));
        assert!(dl_ltr.semantics.nodes.iter().any(|n| {
            n.role == SemanticRole::ListItem
                && n.name == "Canary"
                && n.value.as_deref() == Some("[active] 25% traffic")
        }));

        let mut rtl = Theme::default();
        rtl.direction = TextDirection::Rtl;
        let dl_rtl = build_scene(&tree, 640.0, 300.0, &rtl, None);
        let find_done_dot_x = |dl: &DisplayList| -> f32 {
            dl.commands
                .iter()
                .find_map(|c| match c {
                    DrawCmd::FillRect { rect, color } if *color == Color::rgb(22, 163, 74) => {
                        Some(rect.x)
                    }
                    _ => None,
                })
                .expect("done dot")
        };
        assert!(find_done_dot_x(&dl_rtl) > find_done_dot_x(&dl_ltr));
    }

    #[test]
    fn bar_chart_and_callout_emit_semantics_and_rtl() {
        let tree = UiNode::column(
            "root",
            vec![
                UiNode::callout(
                    "co",
                    "warning",
                    "Budget Alert",
                    "Compute spend exceeded monthly target",
                ),
                UiNode::bar_chart(
                    "bc",
                    "Cloud Spend",
                    vec![
                        "Compute|420".to_string(),
                        "Storage|180".to_string(),
                        "Egress|90".to_string(),
                    ],
                    "USD",
                ),
            ],
        );
        let dl_ltr = build_scene(&tree, 640.0, 320.0, &Theme::default(), None);
        assert!(dl_ltr.semantics.nodes.iter().any(|n| {
            n.role == SemanticRole::Alert
                && n.name == "Budget Alert"
                && n.value.as_deref() == Some("[warning] Compute spend exceeded monthly target")
        }));
        assert!(dl_ltr.semantics.nodes.iter().any(|n| {
            n.role == SemanticRole::List
                && n.name == "Cloud Spend"
                && n.value.as_deref() == Some("3 bars")
        }));
        assert!(dl_ltr.semantics.nodes.iter().any(|n| {
            n.role == SemanticRole::ListItem
                && n.name == "Compute"
                && n.value.as_deref() == Some("420 USD")
        }));

        let mut rtl = Theme::default();
        rtl.direction = TextDirection::Rtl;
        let dl_rtl = build_scene(&tree, 640.0, 320.0, &rtl, None);
        let find_warn_strip_x = |dl: &DisplayList| -> f32 {
            dl.commands
                .iter()
                .find_map(|c| match c {
                    DrawCmd::FillRect { rect, color }
                        if *color == Color::rgb(217, 119, 6) && (rect.w - 5.0).abs() < 0.5 =>
                    {
                        Some(rect.x)
                    }
                    _ => None,
                })
                .expect("warn strip")
        };
        assert!(find_warn_strip_x(&dl_rtl) > find_warn_strip_x(&dl_ltr));

        let find_label_x = |dl: &DisplayList, label: &str| -> f32 {
            dl.commands
                .iter()
                .find_map(|c| match c {
                    DrawCmd::DrawText { x, text, .. } if text == label => Some(*x),
                    _ => None,
                })
                .expect("bar label")
        };
        assert!(find_label_x(&dl_rtl, "Compute") > find_label_x(&dl_ltr, "Compute"));
    }

    #[test]
    fn metric_grid_and_log_stream_emit_semantics_and_rtl() {
        let tree = UiNode::column(
            "root",
            vec![
                UiNode::metric_grid(
                    "mg",
                    "SLO KPIs",
                    vec![
                        "Availability|99.98%|+0.02%".to_string(),
                        "Error Budget|82%|-4%".to_string(),
                    ],
                ),
                UiNode::log_stream(
                    "ls",
                    "Event Stream",
                    vec![
                        "ERROR|p99 spike detected".to_string(),
                        "INFO|canary stabilized".to_string(),
                    ],
                ),
            ],
        );
        let dl_ltr = build_scene(&tree, 640.0, 340.0, &Theme::default(), None);
        assert!(dl_ltr.semantics.nodes.iter().any(|n| {
            n.role == SemanticRole::List
                && n.name == "SLO KPIs"
                && n.value.as_deref() == Some("2 metrics")
        }));
        assert!(dl_ltr.semantics.nodes.iter().any(|n| {
            n.role == SemanticRole::ListItem
                && n.name == "Availability"
                && n.value.as_deref() == Some("99.98% (+0.02%)")
        }));
        assert!(dl_ltr.semantics.nodes.iter().any(|n| {
            n.role == SemanticRole::List
                && n.name == "Event Stream"
                && n.value.as_deref() == Some("2 lines")
        }));
        assert!(dl_ltr.semantics.nodes.iter().any(|n| {
            n.role == SemanticRole::ListItem
                && n.name == "[ERROR]"
                && n.value.as_deref() == Some("p99 spike detected")
        }));

        let mut rtl = Theme::default();
        rtl.direction = TextDirection::Rtl;
        let dl_rtl = build_scene(&tree, 640.0, 340.0, &rtl, None);
        let mg0_ltr = dl_ltr
            .semantics
            .nodes
            .iter()
            .find(|n| n.key == "mg_mg_0")
            .expect("mg0 ltr");
        let mg0_rtl = dl_rtl
            .semantics
            .nodes
            .iter()
            .find(|n| n.key == "mg_mg_0")
            .expect("mg0 rtl");
        assert!(mg0_rtl.bounds.x > mg0_ltr.bounds.x);

        let find_err_bar_x = |dl: &DisplayList| -> f32 {
            dl.commands
                .iter()
                .find_map(|c| match c {
                    DrawCmd::FillRect { rect, color }
                        if *color == Color::rgb(220, 38, 38) && (rect.w - 4.0).abs() < 0.5 =>
                    {
                        Some(rect.x)
                    }
                    _ => None,
                })
                .expect("err severity bar")
        };
        assert!(find_err_bar_x(&dl_rtl) > find_err_bar_x(&dl_ltr));
    }

    #[test]
    fn heatmap_and_diff_view_emit_semantics_and_rtl() {
        let tree = UiNode::column(
            "root",
            vec![
                UiNode::heatmap(
                    "hm",
                    "Cluster Heat",
                    vec![
                        "us-east|15,45,88".to_string(),
                        "eu-west|20,60,30".to_string(),
                    ],
                ),
                UiNode::diff_view(
                    "dv",
                    "Config Patch",
                    vec![
                        " replicas: 4".to_string(),
                        "-stride: 6".to_string(),
                        "+stride: 8".to_string(),
                    ],
                ),
            ],
        );
        let dl_ltr = build_scene(&tree, 640.0, 360.0, &Theme::default(), None);
        assert!(dl_ltr.semantics.nodes.iter().any(|n| {
            n.role == SemanticRole::List
                && n.name == "Cluster Heat"
                && n.value.as_deref() == Some("2 rows")
        }));
        assert!(dl_ltr.semantics.nodes.iter().any(|n| {
            n.role == SemanticRole::ListItem
                && n.name == "us-east"
                && n.value.as_deref() == Some("15,45,88")
        }));
        assert!(dl_ltr.semantics.nodes.iter().any(|n| {
            n.role == SemanticRole::List
                && n.name == "Config Patch"
                && n.value.as_deref() == Some("3 lines")
        }));
        assert!(dl_ltr.semantics.nodes.iter().any(|n| {
            n.role == SemanticRole::ListItem
                && n.name == "ADD"
                && n.value.as_deref() == Some("+stride: 8")
        }));

        let mut rtl = Theme::default();
        rtl.direction = TextDirection::Rtl;
        let dl_rtl = build_scene(&tree, 640.0, 360.0, &rtl, None);
        let find_label_x = |dl: &DisplayList, label: &str| -> f32 {
            dl.commands
                .iter()
                .find_map(|c| match c {
                    DrawCmd::DrawText { x, text, .. } if text == label => Some(*x),
                    _ => None,
                })
                .expect("hm label")
        };
        assert!(find_label_x(&dl_rtl, "us-east") > find_label_x(&dl_ltr, "us-east"));

        let find_add_bar_x = |dl: &DisplayList| -> f32 {
            dl.commands
                .iter()
                .find_map(|c| match c {
                    DrawCmd::FillRect { rect, color }
                        if *color == Color::rgb(22, 163, 74) && (rect.w - 4.0).abs() < 0.5 =>
                    {
                        Some(rect.x)
                    }
                    _ => None,
                })
                .expect("diff add bar")
        };
        assert!(find_add_bar_x(&dl_rtl) > find_add_bar_x(&dl_ltr));
    }

    #[test]
    fn flamegraph_and_command_palette_emit_semantics_rtl_and_arrow_nav() {
        let tree = UiNode::column(
            "root",
            vec![
                UiNode::flamegraph(
                    "fg",
                    "CPU Flamegraph",
                    vec![
                        "0|main|100".to_string(),
                        "1|verify|65".to_string(),
                        "2|prove|32".to_string(),
                    ],
                ),
                UiNode::command_palette(
                    "cp",
                    "Quick Actions",
                    vec![
                        "Run Prover|Ctrl+P".to_string(),
                        "Toggle RTL|Ctrl+R".to_string(),
                        "Export JSON|Ctrl+E".to_string(),
                    ],
                    0,
                    "cmd_",
                ),
            ],
        );
        let dl_ltr = build_scene(&tree, 640.0, 420.0, &Theme::default(), Some("cp_cmd_0"));
        assert!(dl_ltr.semantics.nodes.iter().any(|n| {
            n.role == SemanticRole::List
                && n.name == "CPU Flamegraph"
                && n.value.as_deref() == Some("3 frames")
        }));
        assert!(dl_ltr.semantics.nodes.iter().any(|n| {
            n.role == SemanticRole::ListItem
                && n.name == "verify"
                && n.value.as_deref() == Some("depth=1 65%")
        }));
        assert!(dl_ltr.semantics.nodes.iter().any(|n| {
            n.role == SemanticRole::ListItem
                && n.key == "cp_cmd_0"
                && n.name == "Run Prover"
                && n.focused
                && n.value.as_deref() == Some("selected")
        }));
        assert_eq!(
            resolve_vertical_arrow_key(&dl_ltr.semantics, Some("cp_cmd_0"), true),
            KeyNavOutcome::FocusAndAction {
                focus_key: "cp_cmd_1".to_string(),
                action_id: "cmd_1".to_string(),
            }
        );
        assert_eq!(
            resolve_vertical_arrow_key(&dl_ltr.semantics, Some("cp_cmd_0"), false),
            KeyNavOutcome::FocusAndAction {
                focus_key: "cp_cmd_2".to_string(),
                action_id: "cmd_2".to_string(),
            }
        );

        let mut rtl = Theme::default();
        rtl.direction = TextDirection::Rtl;
        let dl_rtl = build_scene(&tree, 640.0, 420.0, &rtl, Some("cp_cmd_0"));
        let find_cmd_bar_x = |dl: &DisplayList| -> f32 {
            dl.commands
                .iter()
                .find_map(|c| match c {
                    DrawCmd::FillRect { rect, color }
                        if *color == Color::rgb(56, 189, 248) && (rect.w - 4.0).abs() < 0.5 =>
                    {
                        Some(rect.x)
                    }
                    _ => None,
                })
                .expect("palette active accent bar")
        };
        assert!(find_cmd_bar_x(&dl_rtl) > find_cmd_bar_x(&dl_ltr));
    }

    #[test]
    fn kanban_board_and_alert_feed_emit_semantics_rtl_and_arrow_nav() {
        let tree = UiNode::column(
            "root",
            vec![
                UiNode::kanban_board(
                    "kb",
                    "Release Board",
                    vec![
                        "TODO|Audit;Sign".to_string(),
                        "DOING|Prover".to_string(),
                        "DONE|Wasm;GPU".to_string(),
                    ],
                ),
                UiNode::alert_feed(
                    "af",
                    "Alerts",
                    vec![
                        "CRIT|CRC mismatch".to_string(),
                        "WARN|P99 rising".to_string(),
                        "OK|All gates green".to_string(),
                    ],
                    0,
                    "alrt_",
                ),
            ],
        );
        let dl_ltr = build_scene(&tree, 680.0, 460.0, &Theme::default(), Some("af_alrt_0"));
        assert!(dl_ltr.semantics.nodes.iter().any(|n| {
            n.role == SemanticRole::List
                && n.name == "Release Board"
                && n.value.as_deref() == Some("3 columns")
        }));
        assert!(dl_ltr.semantics.nodes.iter().any(|n| {
            n.role == SemanticRole::ListItem
                && n.name == "TODO"
                && n.value.as_deref() == Some("Audit;Sign")
        }));
        assert!(dl_ltr.semantics.nodes.iter().any(|n| {
            n.role == SemanticRole::ListItem
                && n.key == "af_alrt_0"
                && n.name == "CRC mismatch"
                && n.focused
                && n.value.as_deref() == Some("CRIT:selected")
        }));
        assert_eq!(
            resolve_vertical_arrow_key(&dl_ltr.semantics, Some("af_alrt_0"), true),
            KeyNavOutcome::FocusAndAction {
                focus_key: "af_alrt_1".to_string(),
                action_id: "alrt_1".to_string(),
            }
        );

        let mut rtl = Theme::default();
        rtl.direction = TextDirection::Rtl;
        let dl_rtl = build_scene(&tree, 680.0, 460.0, &rtl, Some("af_alrt_0"));
        let find_col_x = |dl: &DisplayList, label: &str| -> f32 {
            dl.semantics
                .nodes
                .iter()
                .find(|n| n.name == label)
                .expect("kanban col")
                .bounds
                .x
        };
        assert!(find_col_x(&dl_rtl, "TODO") > find_col_x(&dl_ltr, "TODO"));

        let find_crit_bar_x = |dl: &DisplayList| -> f32 {
            dl.commands
                .iter()
                .find_map(|c| match c {
                    DrawCmd::FillRect { rect, color }
                        if *color == Color::rgb(220, 38, 38) && (rect.w - 4.0).abs() < 0.5 =>
                    {
                        Some(rect.x)
                    }
                    _ => None,
                })
                .expect("alert crit bar")
        };
        assert!(find_crit_bar_x(&dl_rtl) > find_crit_bar_x(&dl_ltr));
    }

    #[test]
    fn gantt_chart_and_checklist_emit_semantics_rtl_and_arrow_nav() {
        let tree = UiNode::column(
            "root",
            vec![
                UiNode::gantt_chart(
                    "gt",
                    "Sprint Roadmap",
                    vec![
                        "Parser|0|25|DONE".to_string(),
                        "Prover|25|45|ACTIVE".to_string(),
                        "Release|70|30|TODO".to_string(),
                    ],
                ),
                UiNode::checklist(
                    "cl",
                    "Launch Gates",
                    vec![
                        "DONE|4-way parity".to_string(),
                        "TODO|Sign artifacts".to_string(),
                        "DONE|GPU 1 draw call".to_string(),
                    ],
                    0,
                    "chk_",
                ),
            ],
        );
        let dl_ltr = build_scene(&tree, 680.0, 460.0, &Theme::default(), Some("cl_chk_0"));
        assert!(dl_ltr.semantics.nodes.iter().any(|n| {
            n.role == SemanticRole::List
                && n.name == "Sprint Roadmap"
                && n.value.as_deref() == Some("3 tasks")
        }));
        assert!(dl_ltr.semantics.nodes.iter().any(|n| {
            n.role == SemanticRole::ListItem
                && n.name == "Parser"
                && n.value.as_deref() == Some("0%+25%:DONE")
        }));
        assert!(dl_ltr.semantics.nodes.iter().any(|n| {
            n.role == SemanticRole::List
                && n.name == "Launch Gates"
                && n.value.as_deref() == Some("2/3 sel=0")
        }));
        assert!(dl_ltr.semantics.nodes.iter().any(|n| {
            n.role == SemanticRole::ListItem
                && n.key == "cl_chk_0"
                && n.name == "4-way parity"
                && n.focused
                && n.value.as_deref() == Some("checked:selected")
        }));
        assert_eq!(
            resolve_vertical_arrow_key(&dl_ltr.semantics, Some("cl_chk_0"), true),
            KeyNavOutcome::FocusAndAction {
                focus_key: "cl_chk_1".to_string(),
                action_id: "chk_1".to_string(),
            }
        );

        let mut rtl = Theme::default();
        rtl.direction = TextDirection::Rtl;
        let dl_rtl = build_scene(&tree, 680.0, 460.0, &rtl, Some("cl_chk_0"));
        let find_task_x = |dl: &DisplayList, label: &str| -> f32 {
            dl.semantics
                .nodes
                .iter()
                .find(|n| n.name == label)
                .expect("gantt task")
                .bounds
                .x
        };
        assert!(find_task_x(&dl_rtl, "Parser") > find_task_x(&dl_ltr, "Parser"));

        let find_chk_box_x = |dl: &DisplayList| -> f32 {
            dl.commands
                .iter()
                .find_map(|c| match c {
                    DrawCmd::FillRect { rect, color }
                        if *color == Color::rgb(22, 163, 74)
                            && (rect.w - 12.0).abs() < 0.5
                            && (rect.h - 12.0).abs() < 0.5 =>
                    {
                        Some(rect.x)
                    }
                    _ => None,
                })
                .expect("checklist green box")
        };
        assert!(find_chk_box_x(&dl_rtl) > find_chk_box_x(&dl_ltr));
    }

    #[test]
    fn spark_bar_and_step_log_emit_semantics_rtl_and_arrow_nav() {
        let tree = UiNode::column(
            "root",
            vec![
                UiNode::spark_bar(
                    "sb",
                    "Packet Load",
                    vec![
                        "HDR|80|ok".to_string(),
                        "PAY|50|warn".to_string(),
                        "ERR|15|crit".to_string(),
                    ],
                ),
                UiNode::step_log(
                    "sl",
                    "Pipeline Steps",
                    vec![
                        "PASS|Decode|2ms".to_string(),
                        "RUN|Verify|5ms".to_string(),
                        "FAIL|Check|1ms".to_string(),
                    ],
                    0,
                    "stp_",
                ),
            ],
        );
        let dl_ltr = build_scene(&tree, 680.0, 460.0, &Theme::default(), Some("sl_slog_0"));
        assert!(dl_ltr.semantics.nodes.iter().any(|n| {
            n.role == SemanticRole::List
                && n.name == "Packet Load"
                && n.value.as_deref() == Some("3 bars")
        }));
        assert!(dl_ltr.semantics.nodes.iter().any(|n| {
            n.role == SemanticRole::ListItem
                && n.name == "HDR"
                && n.value.as_deref() == Some("80%:ok")
        }));
        assert!(dl_ltr.semantics.nodes.iter().any(|n| {
            n.role == SemanticRole::List
                && n.name == "Pipeline Steps"
                && n.value.as_deref() == Some("1/3 sel=0")
        }));
        assert!(dl_ltr.semantics.nodes.iter().any(|n| {
            n.role == SemanticRole::ListItem
                && n.key == "sl_slog_0"
                && n.name == "Decode"
                && n.focused
                && n.value.as_deref() == Some("PASS:2ms:selected")
        }));
        assert_eq!(
            resolve_vertical_arrow_key(&dl_ltr.semantics, Some("sl_slog_0"), true),
            KeyNavOutcome::FocusAndAction {
                focus_key: "sl_slog_1".to_string(),
                action_id: "stp_1".to_string(),
            }
        );

        let mut rtl = Theme::default();
        rtl.direction = TextDirection::Rtl;
        let dl_rtl = build_scene(&tree, 680.0, 460.0, &rtl, Some("sl_slog_0"));
        let find_bar_x = |dl: &DisplayList, label: &str| -> f32 {
            dl.semantics
                .nodes
                .iter()
                .find(|n| n.name == label)
                .expect("spark bar")
                .bounds
                .x
        };
        assert!(find_bar_x(&dl_rtl, "HDR") > find_bar_x(&dl_ltr, "HDR"));

        let find_fail_bar_x = |dl: &DisplayList| -> f32 {
            dl.commands
                .iter()
                .find_map(|c| match c {
                    DrawCmd::FillRect { rect, color }
                        if *color == Color::rgb(220, 38, 38) && (rect.w - 4.0).abs() < 0.5 =>
                    {
                        Some(rect.x)
                    }
                    _ => None,
                })
                .expect("step_log fail bar")
        };
        assert!(find_fail_bar_x(&dl_rtl) > find_fail_bar_x(&dl_ltr));
    }

    #[test]
    fn hex_dump_and_filter_bar_emit_semantics_rtl_and_arrow_nav() {
        let tree = UiNode::column(
            "root",
            vec![
                UiNode::hex_dump(
                    "hd",
                    "Frame Dump",
                    vec![
                        "0000|66 6F 6F 62 61 72|foobar".to_string(),
                        "0008|4E 45 58 31 00 2A|NEX1.*".to_string(),
                    ],
                ),
                UiNode::filter_bar(
                    "fb",
                    "Codec Filter",
                    vec![
                        "All|4".to_string(),
                        "Base64|2".to_string(),
                        "IEEE|2".to_string(),
                    ],
                    0,
                    "flt_",
                ),
            ],
        );
        let dl_ltr = build_scene(&tree, 680.0, 420.0, &Theme::default(), Some("fb_flt_0"));
        assert!(dl_ltr.semantics.nodes.iter().any(|n| {
            n.role == SemanticRole::List
                && n.name == "Frame Dump"
                && n.value.as_deref() == Some("2 rows")
        }));
        assert!(dl_ltr.semantics.nodes.iter().any(|n| {
            n.role == SemanticRole::ListItem
                && n.name == "0000"
                && n.value.as_deref() == Some("66 6F 6F 62 61 72|foobar")
        }));
        assert!(dl_ltr.semantics.nodes.iter().any(|n| {
            n.role == SemanticRole::List
                && n.name == "Codec Filter"
                && n.value.as_deref() == Some("3 filters active=0")
        }));
        assert!(dl_ltr.semantics.nodes.iter().any(|n| {
            n.role == SemanticRole::ToggleButton
                && n.key == "fb_flt_0"
                && n.name == "All"
                && n.focused
                && n.value.as_deref() == Some("4:active")
        }));
        assert_eq!(
            resolve_arrow_key(&dl_ltr.semantics, Some("fb_flt_0"), true),
            KeyNavOutcome::FocusAndAction {
                focus_key: "fb_flt_1".to_string(),
                action_id: "flt_1".to_string(),
            }
        );
        assert_eq!(
            resolve_arrow_key(&dl_ltr.semantics, Some("fb_flt_0"), false),
            KeyNavOutcome::FocusAndAction {
                focus_key: "fb_flt_2".to_string(),
                action_id: "flt_2".to_string(),
            }
        );

        let mut rtl = Theme::default();
        rtl.direction = TextDirection::Rtl;
        let dl_rtl = build_scene(&tree, 680.0, 420.0, &rtl, Some("fb_flt_0"));
        let find_offset_pill_x = |dl: &DisplayList| -> f32 {
            dl.commands
                .iter()
                .find_map(|c| match c {
                    DrawCmd::FillRect { rect, color } if *color == Color::rgb(79, 70, 229) => {
                        Some(rect.x)
                    }
                    _ => None,
                })
                .expect("hex_dump offset pill")
        };
        assert!(find_offset_pill_x(&dl_rtl) > find_offset_pill_x(&dl_ltr));

        let find_pill_x = |dl: &DisplayList, label: &str| -> f32 {
            dl.semantics
                .nodes
                .iter()
                .find(|n| n.role == SemanticRole::ToggleButton && n.name == label)
                .expect("filter pill")
                .bounds
                .x
        };
        assert!(find_pill_x(&dl_rtl, "All") > find_pill_x(&dl_ltr, "All"));
    }

    #[test]
    fn matrix_grid_and_action_bar_emit_semantics_rtl_and_arrow_nav() {
        let tree = UiNode::column(
            "root",
            vec![
                UiNode::matrix_grid(
                    "mx",
                    "Status Matrix",
                    vec![
                        "LCM|60|ok".to_string(),
                        "Mult|true|info".to_string(),
                        "Log10|3|warn".to_string(),
                        "Err|0|crit".to_string(),
                    ],
                ),
                UiNode::action_bar(
                    "ab",
                    "Studio Actions",
                    vec![
                        "Algebra|A".to_string(),
                        "IEEE|I".to_string(),
                        "Codec|C".to_string(),
                    ],
                    0,
                    "act_",
                ),
            ],
        );
        let dl_ltr = build_scene(&tree, 680.0, 420.0, &Theme::default(), Some("ab_act_0"));
        assert!(dl_ltr.semantics.nodes.iter().any(|n| {
            n.role == SemanticRole::List
                && n.name == "Status Matrix"
                && n.value.as_deref() == Some("4 cells")
        }));
        assert!(dl_ltr.semantics.nodes.iter().any(|n| {
            n.role == SemanticRole::ListItem
                && n.name == "LCM"
                && n.value.as_deref() == Some("60:ok")
        }));
        assert!(dl_ltr.semantics.nodes.iter().any(|n| {
            n.role == SemanticRole::ListItem
                && n.name == "Err"
                && n.value.as_deref() == Some("0:crit")
        }));
        assert!(dl_ltr.semantics.nodes.iter().any(|n| {
            n.role == SemanticRole::List
                && n.name == "Studio Actions"
                && n.value.as_deref() == Some("3 actions active=0")
        }));
        assert!(dl_ltr.semantics.nodes.iter().any(|n| {
            n.role == SemanticRole::ToggleButton
                && n.key == "ab_act_0"
                && n.name == "Algebra"
                && n.focused
                && n.value.as_deref() == Some("A:active")
        }));
        assert_eq!(
            resolve_arrow_key(&dl_ltr.semantics, Some("ab_act_0"), true),
            KeyNavOutcome::FocusAndAction {
                focus_key: "ab_act_1".to_string(),
                action_id: "act_1".to_string(),
            }
        );
        assert_eq!(
            resolve_arrow_key(&dl_ltr.semantics, Some("ab_act_0"), false),
            KeyNavOutcome::FocusAndAction {
                focus_key: "ab_act_2".to_string(),
                action_id: "act_2".to_string(),
            }
        );

        let mut rtl = Theme::default();
        rtl.direction = TextDirection::Rtl;
        let dl_rtl = build_scene(&tree, 680.0, 420.0, &rtl, Some("ab_act_0"));

        let find_cell_x = |dl: &DisplayList, label: &str| -> f32 {
            dl.semantics
                .nodes
                .iter()
                .find(|n| n.role == SemanticRole::ListItem && n.name == label)
                .expect("matrix cell")
                .bounds
                .x
        };
        assert!(find_cell_x(&dl_rtl, "LCM") > find_cell_x(&dl_ltr, "LCM"));
        assert!(find_cell_x(&dl_rtl, "Err") < find_cell_x(&dl_ltr, "Err"));

        let find_pill_x = |dl: &DisplayList, label: &str| -> f32 {
            dl.semantics
                .nodes
                .iter()
                .find(|n| n.role == SemanticRole::ToggleButton && n.name == label)
                .expect("action pill")
                .bounds
                .x
        };
        assert!(find_pill_x(&dl_rtl, "Algebra") > find_pill_x(&dl_ltr, "Algebra"));
        assert!(find_pill_x(&dl_rtl, "Codec") < find_pill_x(&dl_ltr, "Codec"));
    }
}
