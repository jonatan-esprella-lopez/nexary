#![forbid(unsafe_code)]

use crate::ast::*;

/// Deterministic canonical source formatter (`nexary fmt`).
pub fn format_program(prog: &Program) -> String {
    let mut out = String::new();
    for imp in &prog.imports {
        out.push_str(&format!("import \"{}\";\n", imp.path));
    }
    if !prog.imports.is_empty() {
        out.push('\n');
    }
    for cap in &prog.capabilities {
        out.push_str(&format!("capability {};\n", cap.name));
    }
    if !prog.capabilities.is_empty()
        && (!prog.type_aliases.is_empty()
            || !prog.consts.is_empty()
            || !prog.structs.is_empty()
            || !prog.functions.is_empty()
            || !prog.views.is_empty()
            || !prog.apps.is_empty()
            || !prog.statements.is_empty())
    {
        out.push('\n');
    }
    for ta in &prog.type_aliases {
        out.push_str(&format!("type {} = ", ta.name));
        format_type_ref(&ta.target, &mut out);
        out.push_str(";\n");
    }
    if !prog.type_aliases.is_empty()
        && (!prog.consts.is_empty()
            || !prog.structs.is_empty()
            || !prog.enums.is_empty()
            || !prog.traits.is_empty()
            || !prog.impls.is_empty()
            || !prog.functions.is_empty()
            || !prog.views.is_empty()
            || !prog.apps.is_empty()
            || !prog.tests.is_empty()
            || !prog.statements.is_empty())
    {
        out.push('\n');
    }
    for c in &prog.consts {
        out.push_str(&format!("const {}: ", c.name));
        format_type_ref(&c.ty, &mut out);
        out.push_str(" = ");
        format_expr(&c.value, &mut out);
        out.push_str(";\n");
    }
    if !prog.consts.is_empty()
        && (!prog.structs.is_empty()
            || !prog.enums.is_empty()
            || !prog.traits.is_empty()
            || !prog.impls.is_empty()
            || !prog.functions.is_empty()
            || !prog.views.is_empty()
            || !prog.apps.is_empty()
            || !prog.tests.is_empty()
            || !prog.statements.is_empty())
    {
        out.push('\n');
    }
    for st in &prog.structs {
        if !st.derives.is_empty() {
            out.push_str(&format!("@derive({})\n", st.derives.join(", ")));
        }
        out.push_str(&format!("struct {}", st.name));
        format_type_params(&st.type_params, &mut out);
        out.push_str(" {\n");
        for f in &st.fields {
            out.push_str(&format!("    {}: ", f.name));
            format_type_ref(&f.ty, &mut out);
            out.push_str(",\n");
        }
        out.push_str("}\n\n");
    }
    for en in &prog.enums {
        out.push_str(&format!("enum {}", en.name));
        format_type_params(&en.type_params, &mut out);
        out.push_str(" {\n");
        for v in &en.variants {
            out.push_str(&format!("    {}", v.name));
            if let Some(ref pty) = v.payload {
                out.push('(');
                format_type_ref(pty, &mut out);
                out.push(')');
            }
            out.push_str(",\n");
        }
        out.push_str("}\n\n");
    }
    for tr in &prog.traits {
        out.push_str(&format!("trait {} {{\n", tr.name));
        for m in &tr.methods {
            out.push_str("    fn ");
            out.push_str(&m.name);
            out.push('(');
            for (i, p) in m.params.iter().enumerate() {
                if i > 0 {
                    out.push_str(", ");
                }
                if i == 0 && p.name == "self" && p.ty.name == "Self" {
                    if p.is_inout {
                        out.push_str("inout ");
                    }
                    if p.is_ref {
                        out.push_str("ref ");
                    }
                    out.push_str("self");
                } else {
                    if p.is_inout {
                        out.push_str("inout ");
                    }
                    if p.is_ref {
                        out.push_str("ref ");
                    }
                    if let Some(pat) = &p.destructure {
                        format_param_struct_pattern(pat, &mut out);
                    } else if let Some(tpat) = &p.tuple_destructure {
                        format_param_tuple_pattern(tpat, &mut out);
                    } else {
                        out.push_str(&p.name);
                    }
                    out.push_str(": ");
                    format_type_ref(&p.ty, &mut out);
                }
            }
            out.push(')');
            if let Some(ret) = &m.return_type {
                out.push_str(" -> ");
                format_type_ref(ret, &mut out);
            }
            if !m.effects.is_empty() {
                out.push_str(&format!(" effects({})", m.effects.join(", ")));
            }
            out.push_str(";\n");
        }
        out.push_str("}\n\n");
    }
    for imp in &prog.impls {
        out.push_str("impl");
        format_type_params(&imp.type_params, &mut out);
        out.push(' ');
        if let Some(ref tr) = imp.trait_name {
            out.push_str(&format!("{tr} for {}", imp.target_type));
        } else {
            out.push_str(&imp.target_type);
        }
        if !imp.target_type_args.is_empty() {
            out.push('<');
            for (i, a) in imp.target_type_args.iter().enumerate() {
                if i > 0 {
                    out.push_str(", ");
                }
                format_type_ref(a, &mut out);
            }
            out.push('>');
        }
        out.push_str(" {\n");
        for m in &imp.methods {
            out.push_str(if m.is_async {
                "    async fn "
            } else {
                "    fn "
            });
            out.push_str(&m.name);
            out.push('(');
            for (i, p) in m.params.iter().enumerate() {
                if i > 0 {
                    out.push_str(", ");
                }
                if i == 0 && p.name == "self" && p.ty.name == imp.target_type {
                    if p.is_inout {
                        out.push_str("inout ");
                    }
                    if p.is_ref {
                        out.push_str("ref ");
                    }
                    out.push_str("self");
                } else {
                    if p.is_inout {
                        out.push_str("inout ");
                    }
                    if p.is_ref {
                        out.push_str("ref ");
                    }
                    if let Some(pat) = &p.destructure {
                        format_param_struct_pattern(pat, &mut out);
                    } else if let Some(tpat) = &p.tuple_destructure {
                        format_param_tuple_pattern(tpat, &mut out);
                    } else {
                        out.push_str(&p.name);
                    }
                    out.push_str(": ");
                    format_type_ref(&p.ty, &mut out);
                }
            }
            out.push(')');
            if let Some(ret) = &m.return_type {
                out.push_str(" -> ");
                format_type_ref(ret, &mut out);
            }
            if !m.effects.is_empty() {
                out.push_str(&format!(" effects({})", m.effects.join(", ")));
            }
            for req in &m.requires {
                out.push_str(" requires(");
                format_expr(req, &mut out);
                out.push(')');
            }
            for ens in &m.ensures {
                out.push_str(" ensures(");
                format_expr(ens, &mut out);
                out.push(')');
            }
            out.push_str(" {\n");
            for stmt in &m.body.statements {
                format_stmt(stmt, 2, &mut out);
            }
            out.push_str("    }\n");
        }
        out.push_str("}\n\n");
    }
    for (i, func) in prog.functions.iter().enumerate() {
        if i > 0 {
            out.push('\n');
        }
        format_fn(func, &mut out);
    }
    if !prog.functions.is_empty() && (!prog.views.is_empty() || !prog.statements.is_empty()) {
        out.push('\n');
    }
    for (i, view) in prog.views.iter().enumerate() {
        if i > 0 {
            out.push('\n');
        }
        format_view(view, &mut out);
    }
    if !prog.views.is_empty() && (!prog.apps.is_empty() || !prog.statements.is_empty()) {
        out.push('\n');
    }
    for app in &prog.apps {
        out.push_str(&format!("app {} {{\n", app.name));
        if let Some(hc) = &app.high_contrast {
            out.push_str("    theme high_contrast(");
            format_expr(hc, &mut out);
            out.push_str(");\n");
        }
        if let Some(rtl) = &app.rtl {
            out.push_str("    theme rtl(");
            format_expr(rtl, &mut out);
            out.push_str(");\n");
        }
        for s in &app.states {
            out.push_str(&format!("    state {}: ", s.name));
            format_type_ref(&s.ty, &mut out);
            out.push_str(" = ");
            format_expr(&s.init, &mut out);
            out.push_str(";\n");
        }
        for h in &app.handlers {
            out.push_str(&format!("    on \"{}\" {{\n", h.action_id));
            for st in &h.body.statements {
                format_stmt(st, 2, &mut out);
            }
            out.push_str("    }\n");
        }
        if !app.view_items.is_empty() {
            out.push_str("    view {\n");
            for item in &app.view_items {
                format_view_item(item, 2, &mut out);
            }
            out.push_str("    }\n");
        }
        out.push_str("}\n\n");
    }
    for t in &prog.tests {
        out.push_str(&format!("test \"{}\"", t.name));
        if !t.mocks.is_empty() {
            out.push_str(" with ");
            for (i, m) in t.mocks.iter().enumerate() {
                if i > 0 {
                    out.push_str(", ");
                }
                match m {
                    TestMockSpec::MockNet { url, status, .. } => {
                        out.push_str(&format!("mock_net(\"{url}\" => {status})"));
                    }
                    TestMockSpec::MockFs { path, content, .. } => {
                        out.push_str(&format!(
                            "mock_fs(\"{}\" => \"{}\")",
                            path.escape_default(),
                            content.escape_default()
                        ));
                    }
                    TestMockSpec::MockClock { timestamp, .. } => {
                        out.push_str(&format!("mock_clock({timestamp})"));
                    }
                }
            }
        }
        out.push_str(" {\n");
        for s in &t.body.statements {
            format_stmt(s, 1, &mut out);
        }
        out.push_str("}\n\n");
    }
    for p in &prog.properties {
        out.push_str(&format!("property \"{}\" (", p.name));
        for (i, param) in p.params.iter().enumerate() {
            if i > 0 {
                out.push_str(", ");
            }
            out.push_str(&param.name);
            out.push_str(": ");
            format_type_ref(&param.ty, &mut out);
            if let Some((lo, hi, inclusive)) = param.range {
                let op = if inclusive { "..=" } else { ".." };
                out.push_str(&format!(" in {lo}{op}{hi}"));
            }
        }
        out.push_str(") {\n");
        for s in &p.body.statements {
            format_stmt(s, 1, &mut out);
        }
        out.push_str("}\n\n");
    }
    for stmt in &prog.statements {
        format_stmt(stmt, 0, &mut out);
    }
    out
}

fn format_view_item(item: &ViewItem, indent: usize, out: &mut String) {
    let pad = "    ".repeat(indent);
    match &item.kind {
        ViewItemKind::Heading(e) => {
            out.push_str(&pad);
            out.push_str("heading(");
            format_expr(e, out);
            out.push_str(");\n");
        }
        ViewItemKind::Text(e) => {
            out.push_str(&pad);
            out.push_str("text(");
            format_expr(e, out);
            out.push_str(");\n");
        }
        ViewItemKind::Button { label, action_id } => {
            out.push_str(&pad);
            out.push_str("button(");
            format_expr(label, out);
            out.push_str(", ");
            format_expr(action_id, out);
            out.push_str(");\n");
        }
        ViewItemKind::Input {
            label,
            placeholder,
            input_id,
        } => {
            out.push_str(&pad);
            out.push_str("input(");
            format_expr(label, out);
            out.push_str(", ");
            format_expr(placeholder, out);
            out.push_str(", ");
            format_expr(input_id, out);
            out.push_str(");\n");
        }
        ViewItemKind::If {
            cond,
            then_items,
            else_items,
        } => {
            out.push_str(&pad);
            out.push_str("if ");
            format_expr(cond, out);
            out.push_str(" {\n");
            for sub in then_items {
                format_view_item(sub, indent + 1, out);
            }
            out.push_str(&pad);
            out.push('}');
            if !else_items.is_empty() {
                out.push_str(" else {\n");
                for sub in else_items {
                    format_view_item(sub, indent + 1, out);
                }
                out.push_str(&pad);
                out.push('}');
            }
            out.push('\n');
        }
        ViewItemKind::For { var, iter, items } => {
            out.push_str(&pad);
            out.push_str("for ");
            out.push_str(var);
            out.push_str(" in ");
            format_expr(iter, out);
            out.push_str(" {\n");
            for sub in items {
                format_view_item(sub, indent + 1, out);
            }
            out.push_str(&pad);
            out.push_str("}\n");
        }
        ViewItemKind::Row(items) => {
            out.push_str(&pad);
            out.push_str("row {\n");
            for sub in items {
                format_view_item(sub, indent + 1, out);
            }
            out.push_str(&pad);
            out.push_str("}\n");
        }
        ViewItemKind::Card { title, items } => {
            out.push_str(&pad);
            out.push_str("card(");
            format_expr(title, out);
            out.push_str(") {\n");
            for sub in items {
                format_view_item(sub, indent + 1, out);
            }
            out.push_str(&pad);
            out.push_str("}\n");
        }
        ViewItemKind::Badge(e) => {
            out.push_str(&pad);
            out.push_str("badge(");
            format_expr(e, out);
            out.push_str(");\n");
        }
        ViewItemKind::Divider => {
            out.push_str(&pad);
            out.push_str("divider();\n");
        }
        ViewItemKind::Progress { label, percent } => {
            out.push_str(&pad);
            out.push_str("progress(");
            format_expr(label, out);
            out.push_str(", ");
            format_expr(percent, out);
            out.push_str(");\n");
        }
        ViewItemKind::CheckBox {
            label,
            checked,
            action_id,
        } => {
            out.push_str(&pad);
            out.push_str("checkbox(");
            format_expr(label, out);
            out.push_str(", ");
            format_expr(checked, out);
            out.push_str(", ");
            format_expr(action_id, out);
            out.push_str(");\n");
        }
        ViewItemKind::Slider {
            label,
            value,
            min,
            max,
            action_id,
        } => {
            out.push_str(&pad);
            out.push_str("slider(");
            format_expr(label, out);
            out.push_str(", ");
            format_expr(value, out);
            out.push_str(", ");
            format_expr(min, out);
            out.push_str(", ");
            format_expr(max, out);
            out.push_str(", ");
            format_expr(action_id, out);
            out.push_str(");\n");
        }
        ViewItemKind::Tabs {
            labels,
            active,
            action_prefix,
        } => {
            out.push_str(&pad);
            out.push_str("tabs(");
            format_expr(labels, out);
            out.push_str(", ");
            format_expr(active, out);
            out.push_str(", ");
            format_expr(action_prefix, out);
            out.push_str(");\n");
        }
        ViewItemKind::VirtualList {
            label,
            items,
            viewport_height,
        } => {
            out.push_str(&pad);
            out.push_str("virtual_list(");
            format_expr(label, out);
            out.push_str(", ");
            format_expr(items, out);
            out.push_str(", ");
            format_expr(viewport_height, out);
            out.push_str(");\n");
        }
        ViewItemKind::Select {
            label,
            options,
            selected,
            action_prefix,
        } => {
            out.push_str(&pad);
            out.push_str("select(");
            format_expr(label, out);
            out.push_str(", ");
            format_expr(options, out);
            out.push_str(", ");
            format_expr(selected, out);
            out.push_str(", ");
            format_expr(action_prefix, out);
            out.push_str(");\n");
        }
        ViewItemKind::Banner { kind, text } => {
            out.push_str(&pad);
            out.push_str("banner(");
            format_expr(kind, out);
            out.push_str(", ");
            format_expr(text, out);
            out.push_str(");\n");
        }
        ViewItemKind::Stat {
            label,
            value,
            delta,
        } => {
            out.push_str(&pad);
            out.push_str("stat(");
            format_expr(label, out);
            out.push_str(", ");
            format_expr(value, out);
            out.push_str(", ");
            format_expr(delta, out);
            out.push_str(");\n");
        }
        ViewItemKind::Toggle {
            label,
            on,
            action_id,
        } => {
            out.push_str(&pad);
            out.push_str("toggle(");
            format_expr(label, out);
            out.push_str(", ");
            format_expr(on, out);
            out.push_str(", ");
            format_expr(action_id, out);
            out.push_str(");\n");
        }
        ViewItemKind::Table { headers, rows } => {
            out.push_str(&pad);
            out.push_str("table(");
            format_expr(headers, out);
            out.push_str(", ");
            format_expr(rows, out);
            out.push_str(");\n");
        }
        ViewItemKind::CodeBlock(e) => {
            out.push_str(&pad);
            out.push_str("code_block(");
            format_expr(e, out);
            out.push_str(");\n");
        }
        ViewItemKind::Chip {
            label,
            selected,
            action_id,
        } => {
            out.push_str(&pad);
            out.push_str("chip(");
            format_expr(label, out);
            out.push_str(", ");
            format_expr(selected, out);
            out.push_str(", ");
            format_expr(action_id, out);
            out.push_str(");\n");
        }
        ViewItemKind::Modal {
            title,
            visible,
            close_action_id,
            items,
        } => {
            out.push_str(&pad);
            out.push_str("modal(");
            format_expr(title, out);
            out.push_str(", ");
            format_expr(visible, out);
            out.push_str(", ");
            format_expr(close_action_id, out);
            out.push_str(") {\n");
            for sub in items {
                format_view_item(sub, indent + 1, out);
            }
            out.push_str(&pad);
            out.push_str("}\n");
        }
        ViewItemKind::Accordion {
            title,
            expanded,
            toggle_action_id,
            items,
        } => {
            out.push_str(&pad);
            out.push_str("accordion(");
            format_expr(title, out);
            out.push_str(", ");
            format_expr(expanded, out);
            out.push_str(", ");
            format_expr(toggle_action_id, out);
            out.push_str(") {\n");
            for sub in items {
                format_view_item(sub, indent + 1, out);
            }
            out.push_str(&pad);
            out.push_str("}\n");
        }
        ViewItemKind::Toast {
            kind,
            text,
            visible,
            dismiss_action_id,
        } => {
            out.push_str(&pad);
            out.push_str("toast(");
            format_expr(kind, out);
            out.push_str(", ");
            format_expr(text, out);
            out.push_str(", ");
            format_expr(visible, out);
            out.push_str(", ");
            format_expr(dismiss_action_id, out);
            out.push_str(");\n");
        }
        ViewItemKind::Breadcrumb {
            items,
            action_prefix,
        } => {
            out.push_str(&pad);
            out.push_str("breadcrumb(");
            format_expr(items, out);
            out.push_str(", ");
            format_expr(action_prefix, out);
            out.push_str(");\n");
        }
        ViewItemKind::Pagination {
            page,
            total_pages,
            action_prefix,
        } => {
            out.push_str(&pad);
            out.push_str("pagination(");
            format_expr(page, out);
            out.push_str(", ");
            format_expr(total_pages, out);
            out.push_str(", ");
            format_expr(action_prefix, out);
            out.push_str(");\n");
        }
        ViewItemKind::Stepper {
            steps,
            active_step,
            action_prefix,
        } => {
            out.push_str(&pad);
            out.push_str("stepper(");
            format_expr(steps, out);
            out.push_str(", ");
            format_expr(active_step, out);
            out.push_str(", ");
            format_expr(action_prefix, out);
            out.push_str(");\n");
        }
        ViewItemKind::TreeView {
            label,
            nodes,
            selected,
            action_prefix,
        } => {
            out.push_str(&pad);
            out.push_str("tree_view(");
            format_expr(label, out);
            out.push_str(", ");
            format_expr(nodes, out);
            out.push_str(", ");
            format_expr(selected, out);
            out.push_str(", ");
            format_expr(action_prefix, out);
            out.push_str(");\n");
        }
        ViewItemKind::Gauge {
            label,
            value,
            max,
            unit,
        } => {
            out.push_str(&pad);
            out.push_str("gauge(");
            format_expr(label, out);
            out.push_str(", ");
            format_expr(value, out);
            out.push_str(", ");
            format_expr(max, out);
            out.push_str(", ");
            format_expr(unit, out);
            out.push_str(");\n");
        }
        ViewItemKind::Sparkline {
            label,
            samples,
            unit,
        } => {
            out.push_str(&pad);
            out.push_str("sparkline(");
            format_expr(label, out);
            out.push_str(", ");
            format_expr(samples, out);
            out.push_str(", ");
            format_expr(unit, out);
            out.push_str(");\n");
        }
        ViewItemKind::TagGroup {
            label,
            tags,
            active_idx,
            action_prefix,
        } => {
            out.push_str(&pad);
            out.push_str("tag_group(");
            format_expr(label, out);
            out.push_str(", ");
            format_expr(tags, out);
            out.push_str(", ");
            format_expr(active_idx, out);
            out.push_str(", ");
            format_expr(action_prefix, out);
            out.push_str(");\n");
        }
        ViewItemKind::StatusDot { label, level } => {
            out.push_str(&pad);
            out.push_str("status_dot(");
            format_expr(label, out);
            out.push_str(", ");
            format_expr(level, out);
            out.push_str(");\n");
        }
        ViewItemKind::KeyValueList { title, pairs } => {
            out.push_str(&pad);
            out.push_str("key_value_list(");
            format_expr(title, out);
            out.push_str(", ");
            format_expr(pairs, out);
            out.push_str(");\n");
        }
        ViewItemKind::ProgressRing { label, percent } => {
            out.push_str(&pad);
            out.push_str("progress_ring(");
            format_expr(label, out);
            out.push_str(", ");
            format_expr(percent, out);
            out.push_str(");\n");
        }
        ViewItemKind::Timeline { title, events } => {
            out.push_str(&pad);
            out.push_str("timeline(");
            format_expr(title, out);
            out.push_str(", ");
            format_expr(events, out);
            out.push_str(");\n");
        }
        ViewItemKind::BarChart {
            title,
            entries,
            unit,
        } => {
            out.push_str(&pad);
            out.push_str("bar_chart(");
            format_expr(title, out);
            out.push_str(", ");
            format_expr(entries, out);
            out.push_str(", ");
            format_expr(unit, out);
            out.push_str(");\n");
        }
        ViewItemKind::Callout { kind, title, body } => {
            out.push_str(&pad);
            out.push_str("callout(");
            format_expr(kind, out);
            out.push_str(", ");
            format_expr(title, out);
            out.push_str(", ");
            format_expr(body, out);
            out.push_str(");\n");
        }
        ViewItemKind::MetricGrid { title, items } => {
            out.push_str(&pad);
            out.push_str("metric_grid(");
            format_expr(title, out);
            out.push_str(", ");
            format_expr(items, out);
            out.push_str(");\n");
        }
        ViewItemKind::LogStream { title, lines } => {
            out.push_str(&pad);
            out.push_str("log_stream(");
            format_expr(title, out);
            out.push_str(", ");
            format_expr(lines, out);
            out.push_str(");\n");
        }
        ViewItemKind::Heatmap { title, rows } => {
            out.push_str(&pad);
            out.push_str("heatmap(");
            format_expr(title, out);
            out.push_str(", ");
            format_expr(rows, out);
            out.push_str(");\n");
        }
        ViewItemKind::DiffView { title, lines } => {
            out.push_str(&pad);
            out.push_str("diff_view(");
            format_expr(title, out);
            out.push_str(", ");
            format_expr(lines, out);
            out.push_str(");\n");
        }
        ViewItemKind::Flamegraph { title, frames } => {
            out.push_str(&pad);
            out.push_str("flamegraph(");
            format_expr(title, out);
            out.push_str(", ");
            format_expr(frames, out);
            out.push_str(");\n");
        }
        ViewItemKind::CommandPalette {
            title,
            items,
            selected,
            action_prefix,
        } => {
            out.push_str(&pad);
            out.push_str("command_palette(");
            format_expr(title, out);
            out.push_str(", ");
            format_expr(items, out);
            out.push_str(", ");
            format_expr(selected, out);
            out.push_str(", ");
            format_expr(action_prefix, out);
            out.push_str(");\n");
        }
        ViewItemKind::KanbanBoard { title, columns } => {
            out.push_str(&pad);
            out.push_str("kanban_board(");
            format_expr(title, out);
            out.push_str(", ");
            format_expr(columns, out);
            out.push_str(");\n");
        }
        ViewItemKind::AlertFeed {
            title,
            alerts,
            selected,
            action_prefix,
        } => {
            out.push_str(&pad);
            out.push_str("alert_feed(");
            format_expr(title, out);
            out.push_str(", ");
            format_expr(alerts, out);
            out.push_str(", ");
            format_expr(selected, out);
            out.push_str(", ");
            format_expr(action_prefix, out);
            out.push_str(");\n");
        }
        ViewItemKind::GanttChart { title, tasks } => {
            out.push_str(&pad);
            out.push_str("gantt_chart(");
            format_expr(title, out);
            out.push_str(", ");
            format_expr(tasks, out);
            out.push_str(");\n");
        }
        ViewItemKind::Checklist {
            title,
            items,
            selected,
            action_prefix,
        } => {
            out.push_str(&pad);
            out.push_str("checklist(");
            format_expr(title, out);
            out.push_str(", ");
            format_expr(items, out);
            out.push_str(", ");
            format_expr(selected, out);
            out.push_str(", ");
            format_expr(action_prefix, out);
            out.push_str(");\n");
        }
        ViewItemKind::SparkBar { title, bars } => {
            out.push_str(&pad);
            out.push_str("spark_bar(");
            format_expr(title, out);
            out.push_str(", ");
            format_expr(bars, out);
            out.push_str(");\n");
        }
        ViewItemKind::StepLog {
            title,
            steps,
            selected,
            action_prefix,
        } => {
            out.push_str(&pad);
            out.push_str("step_log(");
            format_expr(title, out);
            out.push_str(", ");
            format_expr(steps, out);
            out.push_str(", ");
            format_expr(selected, out);
            out.push_str(", ");
            format_expr(action_prefix, out);
            out.push_str(");\n");
        }
        ViewItemKind::HexDump { title, rows } => {
            out.push_str(&pad);
            out.push_str("hex_dump(");
            format_expr(title, out);
            out.push_str(", ");
            format_expr(rows, out);
            out.push_str(");\n");
        }
        ViewItemKind::FilterBar {
            title,
            filters,
            active_idx,
            action_prefix,
        } => {
            out.push_str(&pad);
            out.push_str("filter_bar(");
            format_expr(title, out);
            out.push_str(", ");
            format_expr(filters, out);
            out.push_str(", ");
            format_expr(active_idx, out);
            out.push_str(", ");
            format_expr(action_prefix, out);
            out.push_str(");\n");
        }
        ViewItemKind::MatrixGrid { title, cells } => {
            out.push_str(&pad);
            out.push_str("matrix_grid(");
            format_expr(title, out);
            out.push_str(", ");
            format_expr(cells, out);
            out.push_str(");\n");
        }
        ViewItemKind::ActionBar {
            title,
            actions,
            active_idx,
            action_prefix,
        } => {
            out.push_str(&pad);
            out.push_str("action_bar(");
            format_expr(title, out);
            out.push_str(", ");
            format_expr(actions, out);
            out.push_str(", ");
            format_expr(active_idx, out);
            out.push_str(", ");
            format_expr(action_prefix, out);
            out.push_str(");\n");
        }
        ViewItemKind::RangeBar { title, ranges } => {
            out.push_str(&pad);
            out.push_str("range_bar(");
            format_expr(title, out);
            out.push_str(", ");
            format_expr(ranges, out);
            out.push_str(");\n");
        }
        ViewItemKind::SegmentControl {
            title,
            segments,
            active_idx,
            action_prefix,
        } => {
            out.push_str(&pad);
            out.push_str("segment_control(");
            format_expr(title, out);
            out.push_str(", ");
            format_expr(segments, out);
            out.push_str(", ");
            format_expr(active_idx, out);
            out.push_str(", ");
            format_expr(action_prefix, out);
            out.push_str(");\n");
        }
        ViewItemKind::Candlestick { title, candles } => {
            out.push_str(&pad);
            out.push_str("candlestick(");
            format_expr(title, out);
            out.push_str(", ");
            format_expr(candles, out);
            out.push_str(");\n");
        }
        ViewItemKind::RadioGroup {
            title,
            options,
            active_idx,
            action_prefix,
        } => {
            out.push_str(&pad);
            out.push_str("radio_group(");
            format_expr(title, out);
            out.push_str(", ");
            format_expr(options, out);
            out.push_str(", ");
            format_expr(active_idx, out);
            out.push_str(", ");
            format_expr(action_prefix, out);
            out.push_str(");\n");
        }
        ViewItemKind::MeterBar { title, meters } => {
            out.push_str(&pad);
            out.push_str("meter_bar(");
            format_expr(title, out);
            out.push_str(", ");
            format_expr(meters, out);
            out.push_str(");\n");
        }
        ViewItemKind::TabStrip {
            title,
            tabs,
            active_idx,
            action_prefix,
        } => {
            out.push_str(&pad);
            out.push_str("tab_strip(");
            format_expr(title, out);
            out.push_str(", ");
            format_expr(tabs, out);
            out.push_str(", ");
            format_expr(active_idx, out);
            out.push_str(", ");
            format_expr(action_prefix, out);
            out.push_str(");\n");
        }
        ViewItemKind::DonutChart { title, slices } => {
            out.push_str(&pad);
            out.push_str("donut_chart(");
            format_expr(title, out);
            out.push_str(", ");
            format_expr(slices, out);
            out.push_str(");\n");
        }
        ViewItemKind::ChipBar {
            title,
            chips,
            active_idx,
            action_prefix,
        } => {
            out.push_str(&pad);
            out.push_str("chip_bar(");
            format_expr(title, out);
            out.push_str(", ");
            format_expr(chips, out);
            out.push_str(", ");
            format_expr(active_idx, out);
            out.push_str(", ");
            format_expr(action_prefix, out);
            out.push_str(");\n");
        }
        ViewItemKind::SplitPane {
            ratio_pct,
            left,
            right,
        } => {
            out.push_str(&pad);
            out.push_str("split_pane(");
            format_expr(ratio_pct, out);
            out.push_str(") {\n");
            for sub in left {
                format_view_item(sub, indent + 1, out);
            }
            out.push_str(&pad);
            out.push_str("} {\n");
            for sub in right {
                format_view_item(sub, indent + 1, out);
            }
            out.push_str(&pad);
            out.push_str("}\n");
        }
    }
}

fn format_view(view: &ViewDecl, out: &mut String) {
    out.push_str("view ");
    out.push_str(&view.name);
    out.push_str(" {\n");
    for item in &view.items {
        format_view_item(item, 1, out);
    }
    out.push_str("}\n");
}

fn format_param_tuple_pattern(bindings: &[(bool, String)], out: &mut String) {
    out.push('(');
    for (i, (is_mut, name)) in bindings.iter().enumerate() {
        if i > 0 {
            out.push_str(", ");
        }
        if *is_mut {
            out.push_str("mut ");
        }
        out.push_str(name);
    }
    out.push(')');
}

fn format_param_struct_pattern(pat: &ParamStructPattern, out: &mut String) {
    out.push_str(&pat.struct_name);
    out.push_str(" { ");
    for (i, (fname, is_mut, bname)) in pat.fields.iter().enumerate() {
        if i > 0 {
            out.push_str(", ");
        }
        if fname == bname {
            if *is_mut {
                out.push_str("mut ");
            }
            out.push_str(fname);
        } else {
            out.push_str(fname);
            out.push_str(": ");
            if *is_mut {
                out.push_str("mut ");
            }
            out.push_str(bname);
        }
    }
    if pat.has_rest {
        if !pat.fields.is_empty() {
            out.push_str(", ");
        }
        out.push_str("..");
    }
    out.push_str(" }");
}

fn format_fn(func: &FnDecl, out: &mut String) {
    out.push_str(if func.is_async { "async fn " } else { "fn " });
    out.push_str(&func.name);
    format_type_params(&func.type_params, out);
    out.push('(');
    for (i, p) in func.params.iter().enumerate() {
        if i > 0 {
            out.push_str(", ");
        }
        if p.is_inout {
            out.push_str("inout ");
        }
        if p.is_ref {
            out.push_str("ref ");
        }
        if let Some(pat) = &p.destructure {
            format_param_struct_pattern(pat, out);
        } else if let Some(tpat) = &p.tuple_destructure {
            format_param_tuple_pattern(tpat, out);
        } else {
            out.push_str(&p.name);
        }
        out.push_str(": ");
        format_type_ref(&p.ty, out);
    }
    out.push(')');
    if let Some(ret) = &func.return_type {
        out.push_str(" -> ");
        format_type_ref(ret, out);
    }
    if !func.effects.is_empty() {
        out.push_str(&format!(" effects({})", func.effects.join(", ")));
    }
    for req in &func.requires {
        out.push_str(" requires(");
        format_expr(req, out);
        out.push(')');
    }
    for ens in &func.ensures {
        out.push_str(" ensures(");
        format_expr(ens, out);
        out.push(')');
    }
    out.push_str(" {\n");
    for stmt in &func.body.statements {
        format_stmt(stmt, 1, out);
    }
    out.push_str("}\n");
}

fn format_stmt(stmt: &Stmt, indent: usize, out: &mut String) {
    let pad = "    ".repeat(indent);
    match &stmt.kind {
        StmtKind::Let {
            mutable,
            name,
            ty,
            expr,
        } => {
            out.push_str(&pad);
            out.push_str("let ");
            if *mutable {
                out.push_str("mut ");
            }
            out.push_str(name);
            if let Some(t) = ty {
                out.push_str(": ");
                format_type_ref(t, out);
            }
            out.push_str(" = ");
            format_expr(expr, out);
            out.push_str(";\n");
        }
        StmtKind::LetTuple { bindings, ty, expr } => {
            out.push_str(&pad);
            out.push_str("let (");
            for (i, (is_mut, name)) in bindings.iter().enumerate() {
                if i > 0 {
                    out.push_str(", ");
                }
                if *is_mut {
                    out.push_str("mut ");
                }
                out.push_str(name);
            }
            out.push(')');
            if let Some(t) = ty {
                out.push_str(": ");
                format_type_ref(t, out);
            }
            out.push_str(" = ");
            format_expr(expr, out);
            out.push_str(";\n");
        }
        StmtKind::LetElse {
            pattern,
            expr,
            else_block,
        } => {
            out.push_str(&pad);
            out.push_str("let ");
            format_pattern(pattern, out);
            out.push_str(" = ");
            format_expr(expr, out);
            out.push_str(" else {\n");
            for s in &else_block.statements {
                format_stmt(s, indent + 1, out);
            }
            out.push_str(&pad);
            out.push_str("};\n");
        }
        StmtKind::LetStruct {
            struct_name,
            fields,
            has_rest,
            ty,
            expr,
        } => {
            out.push_str(&pad);
            out.push_str("let ");
            out.push_str(struct_name);
            out.push_str(" { ");
            for (i, (fname, is_mut, bname)) in fields.iter().enumerate() {
                if i > 0 {
                    out.push_str(", ");
                }
                if fname == bname {
                    if *is_mut {
                        out.push_str("mut ");
                    }
                    out.push_str(fname);
                } else {
                    out.push_str(fname);
                    out.push_str(": ");
                    if *is_mut {
                        out.push_str("mut ");
                    }
                    out.push_str(bname);
                }
            }
            if *has_rest {
                if !fields.is_empty() {
                    out.push_str(", ");
                }
                out.push_str("..");
            }
            out.push_str(" }");
            if let Some(t) = ty {
                out.push_str(": ");
                format_type_ref(t, out);
            }
            out.push_str(" = ");
            format_expr(expr, out);
            out.push_str(";\n");
        }
        StmtKind::Assign { name, expr } => {
            out.push_str(&pad);
            out.push_str(name);
            out.push_str(" = ");
            format_expr(expr, out);
            out.push_str(";\n");
        }
        StmtKind::IndexAssign { name, index, expr } => {
            out.push_str(&pad);
            out.push_str(name);
            out.push('[');
            format_expr(index, out);
            out.push_str("] = ");
            format_expr(expr, out);
            out.push_str(";\n");
        }
        StmtKind::FieldAssign { name, field, expr } => {
            out.push_str(&pad);
            out.push_str(name);
            out.push('.');
            out.push_str(field);
            out.push_str(" = ");
            format_expr(expr, out);
            out.push_str(";\n");
        }
        StmtKind::Print(expr) => {
            out.push_str(&pad);
            out.push_str("print(");
            format_expr(expr, out);
            out.push_str(");\n");
        }
        StmtKind::Assert(expr) => {
            out.push_str(&pad);
            out.push_str("assert(");
            format_expr(expr, out);
            out.push_str(");\n");
        }
        StmtKind::AssertEq { left, right } => {
            out.push_str(&pad);
            out.push_str("assert_eq(");
            format_expr(left, out);
            out.push_str(", ");
            format_expr(right, out);
            out.push_str(");\n");
        }
        StmtKind::AssertNe { left, right } => {
            out.push_str(&pad);
            out.push_str("assert_ne(");
            format_expr(left, out);
            out.push_str(", ");
            format_expr(right, out);
            out.push_str(");\n");
        }
        StmtKind::If {
            cond,
            then_block,
            else_block,
        } => {
            out.push_str(&pad);
            out.push_str("if ");
            format_expr(cond, out);
            out.push_str(" {\n");
            for s in &then_block.statements {
                format_stmt(s, indent + 1, out);
            }
            out.push_str(&pad);
            out.push('}');
            if let Some(eb) = else_block {
                out.push_str(" else {\n");
                for s in &eb.statements {
                    format_stmt(s, indent + 1, out);
                }
                out.push_str(&pad);
                out.push('}');
            }
            out.push('\n');
        }
        StmtKind::IfLet {
            pattern,
            expr,
            then_block,
            else_block,
        } => {
            out.push_str(&pad);
            out.push_str("if let ");
            format_pattern(pattern, out);
            out.push_str(" = ");
            format_expr(expr, out);
            out.push_str(" {\n");
            for s in &then_block.statements {
                format_stmt(s, indent + 1, out);
            }
            out.push_str(&pad);
            out.push('}');
            if let Some(eb) = else_block {
                out.push_str(" else {\n");
                for s in &eb.statements {
                    format_stmt(s, indent + 1, out);
                }
                out.push_str(&pad);
                out.push('}');
            }
            out.push('\n');
        }
        StmtKind::While {
            cond,
            invariants,
            decreases,
            body,
        } => {
            out.push_str(&pad);
            out.push_str("while ");
            format_expr(cond, out);
            for inv in invariants {
                out.push_str(" invariant(");
                format_expr(inv, out);
                out.push(')');
            }
            if let Some(dec) = decreases {
                out.push_str(" decreases(");
                format_expr(dec, out);
                out.push(')');
            }
            out.push_str(" {\n");
            for s in &body.statements {
                format_stmt(s, indent + 1, out);
            }
            out.push_str(&pad);
            out.push_str("}\n");
        }
        StmtKind::WhileLet {
            pattern,
            expr,
            body,
        } => {
            out.push_str(&pad);
            out.push_str("while let ");
            format_pattern(pattern, out);
            out.push_str(" = ");
            format_expr(expr, out);
            out.push_str(" {\n");
            for s in &body.statements {
                format_stmt(s, indent + 1, out);
            }
            out.push_str(&pad);
            out.push_str("}\n");
        }
        StmtKind::For { var, iter, body } => {
            out.push_str(&pad);
            out.push_str("for ");
            out.push_str(var);
            out.push_str(" in ");
            format_expr(iter, out);
            out.push_str(" {\n");
            for s in &body.statements {
                format_stmt(s, indent + 1, out);
            }
            out.push_str(&pad);
            out.push_str("}\n");
        }
        StmtKind::ForTuple { vars, iter, body } => {
            out.push_str(&pad);
            out.push_str("for (");
            out.push_str(&vars.join(", "));
            out.push_str(") in ");
            format_expr(iter, out);
            out.push_str(" {\n");
            for s in &body.statements {
                format_stmt(s, indent + 1, out);
            }
            out.push_str(&pad);
            out.push_str("}\n");
        }
        StmtKind::ForStruct {
            struct_name,
            fields,
            has_rest,
            iter,
            body,
        } => {
            out.push_str(&pad);
            out.push_str("for ");
            out.push_str(struct_name);
            out.push_str(" { ");
            for (i, (fname, is_mut, bname)) in fields.iter().enumerate() {
                if i > 0 {
                    out.push_str(", ");
                }
                if fname == bname {
                    if *is_mut {
                        out.push_str("mut ");
                    }
                    out.push_str(fname);
                } else {
                    out.push_str(fname);
                    out.push_str(": ");
                    if *is_mut {
                        out.push_str("mut ");
                    }
                    out.push_str(bname);
                }
            }
            if *has_rest {
                if !fields.is_empty() {
                    out.push_str(", ");
                }
                out.push_str("..");
            }
            out.push_str(" } in ");
            format_expr(iter, out);
            out.push_str(" {\n");
            for s in &body.statements {
                format_stmt(s, indent + 1, out);
            }
            out.push_str(&pad);
            out.push_str("}\n");
        }
        StmtKind::ForRange {
            var,
            start,
            end,
            inclusive,
            body,
        } => {
            out.push_str(&pad);
            out.push_str("for ");
            out.push_str(var);
            out.push_str(" in ");
            format_expr(start, out);
            out.push_str(if *inclusive { "..=" } else { ".." });
            format_expr(end, out);
            out.push_str(" {\n");
            for s in &body.statements {
                format_stmt(s, indent + 1, out);
            }
            out.push_str(&pad);
            out.push_str("}\n");
        }
        StmtKind::Break => {
            out.push_str(&pad);
            out.push_str("break;\n");
        }
        StmtKind::Continue => {
            out.push_str(&pad);
            out.push_str("continue;\n");
        }
        StmtKind::Match { scrutinee, arms } => {
            out.push_str(&pad);
            out.push_str("match ");
            format_expr(scrutinee, out);
            out.push_str(" {\n");
            let arm_pad = "    ".repeat(indent + 1);
            for arm in arms {
                out.push_str(&arm_pad);
                format_pattern(&arm.pattern, out);
                if let Some(g) = &arm.guard {
                    out.push_str(" if ");
                    format_expr(g, out);
                }
                out.push_str(" => {\n");
                for s in &arm.body.statements {
                    format_stmt(s, indent + 2, out);
                }
                out.push_str(&arm_pad);
                out.push_str("}\n");
            }
            out.push_str(&pad);
            out.push_str("}\n");
        }
        StmtKind::Scope(body) => {
            out.push_str(&pad);
            out.push_str("scope {\n");
            for s in &body.statements {
                format_stmt(s, indent + 1, out);
            }
            out.push_str(&pad);
            out.push_str("}\n");
        }
        StmtKind::Spawn(body) => {
            out.push_str(&pad);
            out.push_str("spawn {\n");
            for s in &body.statements {
                format_stmt(s, indent + 1, out);
            }
            out.push_str(&pad);
            out.push_str("}\n");
        }
        StmtKind::Return(expr) => {
            out.push_str(&pad);
            out.push_str("return");
            if let Some(e) = expr {
                out.push(' ');
                format_expr(e, out);
            }
            out.push_str(";\n");
        }
        StmtKind::Expr(expr) => {
            out.push_str(&pad);
            format_expr(expr, out);
            out.push_str(";\n");
        }
    }
}

fn format_expr(expr: &Expr, out: &mut String) {
    match &expr.kind {
        ExprKind::IntLit(raw) => out.push_str(raw),
        ExprKind::FloatLit(raw) => out.push_str(raw),
        ExprKind::BoolLit(b) => out.push_str(if *b { "true" } else { "false" }),
        ExprKind::StringLit(s) => {
            out.push('"');
            for c in s.chars() {
                match c {
                    '"' => out.push_str("\\\""),
                    '\\' => out.push_str("\\\\"),
                    '\n' => out.push_str("\\n"),
                    '\r' => out.push_str("\\r"),
                    '\t' => out.push_str("\\t"),
                    c if (c as u32) < 0x20 => {
                        out.push_str(&format!("\\u{:04x}", c as u32));
                    }
                    c => out.push(c),
                }
            }
            out.push('"');
        }
        ExprKind::Ident(name) => out.push_str(name),
        ExprKind::Unary { op, operand } => {
            out.push(match op {
                UnaryOp::Neg => '-',
                UnaryOp::Not => '!',
            });
            if matches!(operand.kind, ExprKind::Binary { .. }) {
                out.push('(');
                format_expr(operand, out);
                out.push(')');
            } else {
                format_expr(operand, out);
            }
        }
        ExprKind::Binary { op, left, right } => {
            let need_l = matches!(left.kind, ExprKind::Binary { .. });
            let need_r = matches!(right.kind, ExprKind::Binary { .. });
            if need_l {
                out.push('(');
            }
            format_expr(left, out);
            if need_l {
                out.push(')');
            }
            out.push(' ');
            out.push_str(match op {
                BinaryOp::Add => "+",
                BinaryOp::Sub => "-",
                BinaryOp::Mul => "*",
                BinaryOp::Div => "/",
                BinaryOp::Rem => "%",
                BinaryOp::Eq => "==",
                BinaryOp::Ne => "!=",
                BinaryOp::Lt => "<",
                BinaryOp::Le => "<=",
                BinaryOp::Gt => ">",
                BinaryOp::Ge => ">=",
                BinaryOp::And => "&&",
                BinaryOp::Or => "||",
            });
            out.push(' ');
            if need_r {
                out.push('(');
            }
            format_expr(right, out);
            if need_r {
                out.push(')');
            }
        }
        ExprKind::Call { callee, args } => {
            out.push_str(callee);
            out.push('(');
            for (i, a) in args.iter().enumerate() {
                if i > 0 {
                    out.push_str(", ");
                }
                format_expr(a, out);
            }
            out.push(')');
        }
        ExprKind::Some(inner) => {
            out.push_str("Some(");
            format_expr(inner, out);
            out.push(')');
        }
        ExprKind::NoneLit => out.push_str("None"),
        ExprKind::Ok(inner) => {
            out.push_str("Ok(");
            format_expr(inner, out);
            out.push(')');
        }
        ExprKind::Err(inner) => {
            out.push_str("Err(");
            format_expr(inner, out);
            out.push(')');
        }
        ExprKind::ListLit(elems) => {
            out.push('[');
            for (i, e) in elems.iter().enumerate() {
                if i > 0 {
                    out.push_str(", ");
                }
                format_expr(e, out);
            }
            out.push(']');
        }
        ExprKind::MapLit(entries) => {
            out.push_str("map { ");
            for (i, (k, v)) in entries.iter().enumerate() {
                if i > 0 {
                    out.push_str(", ");
                }
                format_expr(k, out);
                out.push_str(": ");
                format_expr(v, out);
            }
            out.push_str(" }");
        }
        ExprKind::Index { target, index } => {
            format_expr(target, out);
            out.push('[');
            format_expr(index, out);
            out.push(']');
        }
        ExprKind::Len(inner) => {
            out.push_str("len(");
            format_expr(inner, out);
            out.push(')');
        }
        ExprKind::ToString(inner) => {
            out.push_str("to_string(");
            format_expr(inner, out);
            out.push(')');
        }
        ExprKind::DbPut { key, value } => {
            out.push_str("db_put(");
            format_expr(key, out);
            out.push_str(", ");
            format_expr(value, out);
            out.push(')');
        }
        ExprKind::DbGet(key) => {
            out.push_str("db_get(");
            format_expr(key, out);
            out.push(')');
        }
        ExprKind::HttpStatus(url) => {
            out.push_str("http_status(");
            format_expr(url, out);
            out.push(')');
        }
        ExprKind::TupleLit(elems) => {
            out.push('(');
            for (i, el) in elems.iter().enumerate() {
                if i > 0 {
                    out.push_str(", ");
                }
                format_expr(el, out);
            }
            out.push(')');
        }
        ExprKind::StructInit { name, fields } => {
            out.push_str(name);
            out.push_str(" { ");
            for (i, (fname, fexpr)) in fields.iter().enumerate() {
                if i > 0 {
                    out.push_str(", ");
                }
                out.push_str(fname);
                out.push_str(": ");
                format_expr(fexpr, out);
            }
            out.push_str(" }");
        }
        ExprKind::FieldAccess { target, field } => {
            format_expr(target, out);
            out.push('.');
            if let Some(idx) = field.strip_prefix('_') {
                if !idx.is_empty() && idx.chars().all(|c| c.is_ascii_digit()) {
                    out.push_str(idx);
                } else {
                    out.push_str(field);
                }
            } else {
                out.push_str(field);
            }
        }
        ExprKind::MethodCall {
            receiver,
            method,
            args,
        } => {
            format_expr(receiver, out);
            out.push('.');
            out.push_str(method);
            out.push('(');
            for (i, a) in args.iter().enumerate() {
                if i > 0 {
                    out.push_str(", ");
                }
                format_expr(a, out);
            }
            out.push(')');
        }
        ExprKind::Try(inner) => {
            format_expr(inner, out);
            out.push('?');
        }
        ExprKind::Await(inner) => {
            out.push_str("await ");
            if matches!(inner.kind, ExprKind::Binary { .. }) {
                out.push('(');
                format_expr(inner, out);
                out.push(')');
            } else {
                format_expr(inner, out);
            }
        }
        ExprKind::InoutArg(name) => {
            out.push_str("inout ");
            out.push_str(name);
        }
        ExprKind::Closure { params, body } => {
            out.push('|');
            out.push_str(&params.join(", "));
            out.push_str("| ");
            format_expr(body, out);
        }
        ExprKind::EnumVariant {
            enum_name,
            type_args,
            variant,
            payload,
        } => {
            out.push_str(enum_name);
            if !type_args.is_empty() {
                out.push_str("::<");
                for (i, a) in type_args.iter().enumerate() {
                    if i > 0 {
                        out.push_str(", ");
                    }
                    format_type_ref(a, out);
                }
                out.push('>');
            }
            out.push_str("::");
            out.push_str(variant);
            if let Some(p) = payload {
                out.push('(');
                format_expr(p, out);
                out.push(')');
            }
        }
        ExprKind::IfExpr {
            cond,
            then_expr,
            else_expr,
        } => {
            out.push_str("if ");
            format_expr(cond, out);
            out.push_str(" { ");
            format_expr(then_expr, out);
            out.push_str(" } else ");
            if matches!(
                else_expr.kind,
                ExprKind::IfExpr { .. } | ExprKind::IfLetExpr { .. }
            ) {
                format_expr(else_expr, out);
            } else {
                out.push_str("{ ");
                format_expr(else_expr, out);
                out.push_str(" }");
            }
        }
        ExprKind::IfLetExpr {
            pattern,
            expr,
            then_expr,
            else_expr,
        } => {
            out.push_str("if let ");
            format_pattern(pattern, out);
            out.push_str(" = ");
            format_expr(expr, out);
            out.push_str(" { ");
            format_expr(then_expr, out);
            out.push_str(" } else ");
            if matches!(
                else_expr.kind,
                ExprKind::IfExpr { .. } | ExprKind::IfLetExpr { .. }
            ) {
                format_expr(else_expr, out);
            } else {
                out.push_str("{ ");
                format_expr(else_expr, out);
                out.push_str(" }");
            }
        }
        ExprKind::MatchExpr { scrutinee, arms } => {
            out.push_str("match ");
            format_expr(scrutinee, out);
            out.push_str(" { ");
            for (i, arm) in arms.iter().enumerate() {
                if i > 0 {
                    out.push_str(", ");
                }
                format_pattern(&arm.pattern, out);
                if let Some(g) = &arm.guard {
                    out.push_str(" if ");
                    format_expr(g, out);
                }
                out.push_str(" => ");
                format_expr(&arm.body, out);
            }
            out.push_str(" }");
        }
        ExprKind::Matches {
            expr,
            pattern,
            guard,
        } => {
            out.push_str("matches(");
            format_expr(expr, out);
            out.push_str(", ");
            format_pattern(pattern, out);
            if let Some(g) = guard {
                out.push_str(" if ");
                format_expr(g, out);
            }
            out.push(')');
        }
    }
}

fn format_pattern(pat: &Pattern, out: &mut String) {
    match pat {
        Pattern::Some(p) => {
            out.push_str("Some(");
            format_pattern(p, out);
            out.push(')');
        }
        Pattern::None => out.push_str("None"),
        Pattern::Ok(p) => {
            out.push_str("Ok(");
            format_pattern(p, out);
            out.push(')');
        }
        Pattern::Err(p) => {
            out.push_str("Err(");
            format_pattern(p, out);
            out.push(')');
        }
        Pattern::Bool(v) => out.push_str(if *v { "true" } else { "false" }),
        Pattern::Int(raw) => out.push_str(raw),
        Pattern::IntRange(lo, hi) => out.push_str(&format!("{lo}..={hi}")),
        Pattern::Or(pats) => {
            for (idx, p) in pats.iter().enumerate() {
                if idx > 0 {
                    out.push_str(" | ");
                }
                format_pattern(p, out);
            }
        }
        Pattern::EnumVariant {
            enum_name,
            variant,
            bind,
        } => {
            out.push_str(&format!("{enum_name}::{variant}"));
            if let Some(inner) = bind {
                out.push('(');
                format_pattern(inner, out);
                out.push(')');
            }
        }
        Pattern::Bind(name) => out.push_str(name),
        Pattern::Tuple(elems) => {
            out.push('(');
            for (idx, p) in elems.iter().enumerate() {
                if idx > 0 {
                    out.push_str(", ");
                }
                format_pattern(p, out);
            }
            out.push(')');
        }
        Pattern::Struct {
            struct_name,
            fields,
            has_rest,
        } => {
            out.push_str(struct_name);
            out.push_str(" { ");
            for (idx, (fname, fpat)) in fields.iter().enumerate() {
                if idx > 0 {
                    out.push_str(", ");
                }
                if matches!(fpat, Pattern::Bind(b) if b == fname) {
                    out.push_str(fname);
                } else {
                    out.push_str(fname);
                    out.push_str(": ");
                    format_pattern(fpat, out);
                }
            }
            if *has_rest {
                if !fields.is_empty() {
                    out.push_str(", ");
                }
                out.push_str("..");
            }
            out.push_str(" }");
        }
        Pattern::Wildcard => out.push('_'),
    }
}

fn format_type_params(params: &[TypeParam], out: &mut String) {
    if params.is_empty() {
        return;
    }
    out.push('<');
    for (i, p) in params.iter().enumerate() {
        if i > 0 {
            out.push_str(", ");
        }
        out.push_str(&p.name);
        if let Some(ref b) = p.bound {
            out.push_str(": ");
            out.push_str(b);
        }
    }
    out.push('>');
}

/// Source form of a type.
pub fn type_ref_to_string(t: &TypeRef) -> String {
    let mut out = String::new();
    format_type_ref(t, &mut out);
    out
}

fn format_type_ref(t: &TypeRef, out: &mut String) {
    if let ("fn", Some((ret, params))) = (t.name.as_str(), t.args.split_last()) {
        out.push_str("fn(");
        for (i, p) in params.iter().enumerate() {
            if i > 0 {
                out.push_str(", ");
            }
            match p.args.as_slice() {
                [inner] if p.name == "__Ref" => {
                    out.push_str("ref ");
                    format_type_ref(inner, out);
                }
                _ => format_type_ref(p, out),
            }
        }
        out.push(')');
        if ret.name != "Unit" {
            out.push_str(" -> ");
            format_type_ref(ret, out);
        }
        return;
    }
    if t.name == "__Tuple" {
        out.push('(');
        for (i, a) in t.args.iter().enumerate() {
            if i > 0 {
                out.push_str(", ");
            }
            format_type_ref(a, out);
        }
        out.push(')');
        return;
    }
    out.push_str(&t.name);
    if !t.args.is_empty() {
        out.push('<');
        for (i, a) in t.args.iter().enumerate() {
            if i > 0 {
                out.push_str(", ");
            }
            format_type_ref(a, out);
        }
        out.push('>');
    }
}
