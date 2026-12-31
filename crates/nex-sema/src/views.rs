use super::*;

impl<'a> SemaCtx<'a> {
    #[inline(never)]
    pub(super) fn analyze_view_items(
        &mut self,
        items: &[ViewItem],
    ) -> Result<Vec<HirViewItem>, Diagnostic> {
        let mut out = Vec::with_capacity(items.len());
        for item in items {
            let hir_item = match &item.kind {
                ViewItemKind::If {
                    cond,
                    then_items,
                    else_items,
                } => {
                    let hc = self.analyze_pure_view_bool(cond)?;
                    let ht = self.analyze_view_items(then_items)?;
                    let he = self.analyze_view_items(else_items)?;
                    HirViewItem::If {
                        cond: hc,
                        then_items: ht,
                        else_items: he,
                    }
                }
                ViewItemKind::For { var, iter, items } => {
                    let hi = self.analyze_expr(iter)?;
                    if let Some(impure) = self.find_impure_effect(&hi) {
                        return Err(Diagnostic::error(
                            "NX500",
                            iter.span,
                            format!(
                                "efecto impuro '{}' no permitido dentro de 'view' (FR-03: render determinista)",
                                impure.as_str()
                            ),
                        ));
                    }
                    let var_ty = match hi.ty {
                        TypeId::ListI64 => TypeId::I64,
                        TypeId::ListF64 => TypeId::F64,
                        TypeId::ListBool => TypeId::Bool,
                        TypeId::ListString
                        | TypeId::MapStringI64
                        | TypeId::MapStringF64
                        | TypeId::MapStringBool
                        | TypeId::MapStringString => TypeId::String,
                        TypeId::ListStruct(sid) => TypeId::Struct(sid),
                        TypeId::ListEnum(eid) => TypeId::Enum(eid),
                        other => {
                            return Err(Diagnostic::error(
                                "NX300",
                                iter.span,
                                format!(
                                    "'for ... in' en vista requiere List o Map (recibido '{}')",
                                    other.display_name()
                                ),
                            ));
                        }
                    };
                    self.push_scope();
                    let sid = self.define_symbol(var.clone(), var_ty, false, item.span)?;
                    let res = self.analyze_view_items(items);
                    self.pop_scope();
                    HirViewItem::For {
                        var: sid,
                        var_ty,
                        iter: hi,
                        items: res?,
                    }
                }
                ViewItemKind::Row(items) => HirViewItem::Row(self.analyze_view_items(items)?),
                ViewItemKind::Card { title, items } => {
                    let ht = self.analyze_pure_view_printable(title)?;
                    let hi = self.analyze_view_items(items)?;
                    HirViewItem::Card {
                        title: ht,
                        items: hi,
                    }
                }
                ViewItemKind::Modal {
                    title,
                    visible,
                    close_action_id,
                    items,
                } => {
                    let htitle = self.analyze_pure_view_printable(title)?;
                    let hvis = self.analyze_pure_view_bool(visible)?;
                    let hclose = self.analyze_pure_view_printable(close_action_id)?;
                    let hitems = self.analyze_view_items(items)?;
                    HirViewItem::Modal {
                        title: htitle,
                        visible: Box::new(hvis),
                        close_action_id: Box::new(hclose),
                        items: hitems,
                    }
                }
                ViewItemKind::Accordion {
                    title,
                    expanded,
                    toggle_action_id,
                    items,
                } => {
                    let htitle = self.analyze_pure_view_printable(title)?;
                    let hexp = self.analyze_pure_view_bool(expanded)?;
                    let hact = self.analyze_pure_view_printable(toggle_action_id)?;
                    let hitems = self.analyze_view_items(items)?;
                    HirViewItem::Accordion {
                        title: htitle,
                        expanded: Box::new(hexp),
                        toggle_action_id: Box::new(hact),
                        items: hitems,
                    }
                }
                ViewItemKind::SplitPane {
                    ratio_pct,
                    left,
                    right,
                } => {
                    let hratio = self.analyze_expr(ratio_pct)?;
                    if let Some(impure) = self.find_impure_effect(&hratio) {
                        return Err(Diagnostic::error(
                            "NX500",
                            ratio_pct.span,
                            format!(
                                "efecto impuro '{}' no permitido dentro de 'view' (FR-03: render determinista)",
                                impure.as_str()
                            ),
                        ));
                    }
                    if hratio.ty != TypeId::I64 {
                        return Err(Diagnostic::error(
                            "NX300",
                            ratio_pct.span,
                            format!(
                                "split_pane(...) requiere i64 en porcentaje de división (recibido '{}')",
                                hratio.ty.display_name()
                            ),
                        ));
                    }
                    let hleft = self.analyze_view_items(left)?;
                    let hright = self.analyze_view_items(right)?;
                    HirViewItem::SplitPane {
                        ratio_pct: hratio,
                        left: hleft,
                        right: hright,
                    }
                }
                ViewItemKind::Heading(_)
                | ViewItemKind::Text(_)
                | ViewItemKind::Button { .. }
                | ViewItemKind::Input { .. }
                | ViewItemKind::Badge(_)
                | ViewItemKind::Divider
                | ViewItemKind::Progress { .. }
                | ViewItemKind::CheckBox { .. }
                | ViewItemKind::Slider { .. }
                | ViewItemKind::Tabs { .. }
                | ViewItemKind::VirtualList { .. }
                | ViewItemKind::Select { .. }
                | ViewItemKind::Banner { .. }
                | ViewItemKind::Stat { .. }
                | ViewItemKind::Toggle { .. }
                | ViewItemKind::Table { .. }
                | ViewItemKind::CodeBlock(_)
                | ViewItemKind::Chip { .. }
                | ViewItemKind::Toast { .. }
                | ViewItemKind::Breadcrumb { .. }
                | ViewItemKind::Pagination { .. }
                | ViewItemKind::Stepper { .. }
                | ViewItemKind::TreeView { .. }
                | ViewItemKind::Gauge { .. } => {
                    self.analyze_view_item_basic(&item.kind, item.span)?
                }
                ViewItemKind::Sparkline { .. }
                | ViewItemKind::TagGroup { .. }
                | ViewItemKind::StatusDot { .. }
                | ViewItemKind::KeyValueList { .. }
                | ViewItemKind::ProgressRing { .. }
                | ViewItemKind::Timeline { .. }
                | ViewItemKind::BarChart { .. }
                | ViewItemKind::Callout { .. }
                | ViewItemKind::MetricGrid { .. }
                | ViewItemKind::LogStream { .. }
                | ViewItemKind::Heatmap { .. }
                | ViewItemKind::DiffView { .. }
                | ViewItemKind::Flamegraph { .. }
                | ViewItemKind::CommandPalette { .. }
                | ViewItemKind::KanbanBoard { .. }
                | ViewItemKind::AlertFeed { .. } => {
                    self.analyze_view_item_rich(&item.kind, item.span)?
                }
                ViewItemKind::GanttChart { .. }
                | ViewItemKind::Checklist { .. }
                | ViewItemKind::SparkBar { .. }
                | ViewItemKind::StepLog { .. }
                | ViewItemKind::HexDump { .. }
                | ViewItemKind::FilterBar { .. }
                | ViewItemKind::MatrixGrid { .. }
                | ViewItemKind::ActionBar { .. }
                | ViewItemKind::RangeBar { .. }
                | ViewItemKind::SegmentControl { .. }
                | ViewItemKind::Candlestick { .. }
                | ViewItemKind::RadioGroup { .. }
                | ViewItemKind::MeterBar { .. }
                | ViewItemKind::TabStrip { .. }
                | ViewItemKind::DonutChart { .. }
                | ViewItemKind::ChipBar { .. } => {
                    self.analyze_view_item_charts_and_controls(&item.kind, item.span)?
                }
            };
            out.push(hir_item);
        }
        Ok(out)
    }

    #[inline(never)]
    fn analyze_view_item_basic(
        &mut self,
        kind: &ViewItemKind,
        span: Span,
    ) -> Result<HirViewItem, Diagnostic> {
        Ok(match kind {
            ViewItemKind::Heading(e) => {
                let he = self.analyze_pure_view_printable(e)?;
                HirViewItem::Heading(he)
            }
            ViewItemKind::Text(e) => {
                let he = self.analyze_pure_view_printable(e)?;
                HirViewItem::Text(he)
            }
            ViewItemKind::Button { label, action_id } => {
                let hl = self.analyze_pure_view_printable(label)?;
                let ha = self.analyze_pure_view_string(action_id)?;
                HirViewItem::Button {
                    label: hl,
                    action_id: ha,
                }
            }
            ViewItemKind::Input {
                label,
                placeholder,
                input_id,
            } => {
                let hl = self.analyze_pure_view_string(label)?;
                let hp = self.analyze_pure_view_string(placeholder)?;
                let hi = self.analyze_pure_view_string(input_id)?;
                HirViewItem::Input {
                    label: hl,
                    placeholder: hp,
                    input_id: hi,
                }
            }
            ViewItemKind::Badge(e) => {
                let he = self.analyze_pure_view_printable(e)?;
                HirViewItem::Badge(he)
            }
            ViewItemKind::Divider => HirViewItem::Divider,
            ViewItemKind::Progress { label, percent } => {
                let hl = self.analyze_pure_view_printable(label)?;
                let hp = self.analyze_expr(percent)?;
                if let Some(impure) = self.find_impure_effect(&hp) {
                    return Err(Diagnostic::error(
                        "NX500",
                        percent.span,
                        format!(
                            "efecto impuro '{}' no permitido dentro de 'view' (FR-03: render determinista)",
                            impure.as_str()
                        ),
                    ));
                }
                if hp.ty != TypeId::I64 {
                    return Err(Diagnostic::error(
                        "NX300",
                        percent.span,
                        format!(
                            "el porcentaje de progress(...) requiere i64 (recibido '{}')",
                            hp.ty.display_name()
                        ),
                    ));
                }
                HirViewItem::Progress {
                    label: hl,
                    percent: hp,
                }
            }
            ViewItemKind::CheckBox {
                label,
                checked,
                action_id,
            } => {
                let hl = self.analyze_pure_view_printable(label)?;
                let hc = self.analyze_pure_view_bool(checked)?;
                let ha = self.analyze_pure_view_printable(action_id)?;
                HirViewItem::CheckBox {
                    label: hl,
                    checked: hc,
                    action_id: ha,
                }
            }
            ViewItemKind::Slider {
                label,
                value,
                min,
                max,
                action_id,
            } => {
                let hl = self.analyze_pure_view_printable(label)?;
                let hv = self.analyze_expr(value)?;
                let hmin = self.analyze_expr(min)?;
                let hmax = self.analyze_expr(max)?;
                for (sub, span_sub, kind_lbl) in [
                    (&hv, value.span, "valor"),
                    (&hmin, min.span, "mínimo"),
                    (&hmax, max.span, "máximo"),
                ] {
                    if let Some(impure) = self.find_impure_effect(sub) {
                        return Err(Diagnostic::error(
                            "NX500",
                            span_sub,
                            format!(
                                "efecto impuro '{}' no permitido dentro de 'view' (FR-03: render determinista)",
                                impure.as_str()
                            ),
                        ));
                    }
                    if sub.ty != TypeId::I64 {
                        return Err(Diagnostic::error(
                            "NX300",
                            span_sub,
                            format!(
                                "el {kind_lbl} de slider(...) requiere i64 (recibido '{}')",
                                sub.ty.display_name()
                            ),
                        ));
                    }
                }
                let ha = self.analyze_pure_view_printable(action_id)?;
                HirViewItem::Slider {
                    label: hl,
                    value: hv,
                    min: Box::new(hmin),
                    max: Box::new(hmax),
                    action_id: Box::new(ha),
                }
            }
            ViewItemKind::Tabs {
                labels,
                active,
                action_prefix,
            } => {
                let hlabels = self.analyze_expr_with_hint(labels, Some(TypeId::ListString))?;
                if let Some(impure) = self.find_impure_effect(&hlabels) {
                    return Err(Diagnostic::error(
                        "NX500",
                        labels.span,
                        format!(
                            "efecto impuro '{}' no permitido dentro de 'view' (FR-03: render determinista)",
                            impure.as_str()
                        ),
                    ));
                }
                if hlabels.ty != TypeId::ListString {
                    return Err(Diagnostic::error(
                        "NX300",
                        labels.span,
                        format!(
                            "tabs(...) requiere List<String> como etiquetas (recibido '{}')",
                            hlabels.ty.display_name()
                        ),
                    ));
                }
                let hactive = self.analyze_expr(active)?;
                if let Some(impure) = self.find_impure_effect(&hactive) {
                    return Err(Diagnostic::error(
                        "NX500",
                        active.span,
                        format!(
                            "efecto impuro '{}' no permitido dentro de 'view' (FR-03: render determinista)",
                            impure.as_str()
                        ),
                    ));
                }
                if hactive.ty != TypeId::I64 {
                    return Err(Diagnostic::error(
                        "NX300",
                        active.span,
                        format!(
                            "el índice activo de tabs(...) requiere i64 (recibido '{}')",
                            hactive.ty.display_name()
                        ),
                    ));
                }
                let hprefix = self.analyze_pure_view_printable(action_prefix)?;
                HirViewItem::Tabs {
                    labels: hlabels,
                    active: hactive,
                    action_prefix: hprefix,
                }
            }
            ViewItemKind::VirtualList {
                label,
                items,
                viewport_height,
            } => {
                let hlabel = self.analyze_pure_view_printable(label)?;
                let hitems = self.analyze_expr_with_hint(items, Some(TypeId::ListString))?;
                if let Some(impure) = self.find_impure_effect(&hitems) {
                    return Err(Diagnostic::error(
                        "NX500",
                        items.span,
                        format!(
                            "efecto impuro '{}' no permitido dentro de 'view' (FR-03: render determinista)",
                            impure.as_str()
                        ),
                    ));
                }
                if hitems.ty != TypeId::ListString {
                    return Err(Diagnostic::error(
                        "NX300",
                        items.span,
                        format!(
                            "virtual_list(...) requiere List<String> (recibido '{}')",
                            hitems.ty.display_name()
                        ),
                    ));
                }
                let hvh = self.analyze_expr(viewport_height)?;
                if let Some(impure) = self.find_impure_effect(&hvh) {
                    return Err(Diagnostic::error(
                        "NX500",
                        viewport_height.span,
                        format!(
                            "efecto impuro '{}' no permitido dentro de 'view' (FR-03: render determinista)",
                            impure.as_str()
                        ),
                    ));
                }
                if hvh.ty != TypeId::I64 {
                    return Err(Diagnostic::error(
                        "NX300",
                        viewport_height.span,
                        format!(
                            "la altura de virtual_list(...) requiere i64 (recibido '{}')",
                            hvh.ty.display_name()
                        ),
                    ));
                }
                HirViewItem::VirtualList {
                    label: hlabel,
                    items: hitems,
                    viewport_height: hvh,
                }
            }
            ViewItemKind::Select {
                label,
                options,
                selected,
                action_prefix,
            } => {
                let hlabel = self.analyze_pure_view_printable(label)?;
                let hoptions = self.analyze_expr_with_hint(options, Some(TypeId::ListString))?;
                if let Some(impure) = self.find_impure_effect(&hoptions) {
                    return Err(Diagnostic::error(
                        "NX500",
                        options.span,
                        format!(
                            "efecto impuro '{}' no permitido dentro de 'view' (FR-03: render determinista)",
                            impure.as_str()
                        ),
                    ));
                }
                if hoptions.ty != TypeId::ListString {
                    return Err(Diagnostic::error(
                        "NX300",
                        options.span,
                        format!(
                            "select(...) requiere opciones List<String> (recibido '{}')",
                            hoptions.ty.display_name()
                        ),
                    ));
                }
                let hsel = self.analyze_expr(selected)?;
                if let Some(impure) = self.find_impure_effect(&hsel) {
                    return Err(Diagnostic::error(
                        "NX500",
                        selected.span,
                        format!(
                            "efecto impuro '{}' no permitido dentro de 'view' (FR-03: render determinista)",
                            impure.as_str()
                        ),
                    ));
                }
                if hsel.ty != TypeId::I64 {
                    return Err(Diagnostic::error(
                        "NX300",
                        selected.span,
                        format!(
                            "el índice seleccionado de select(...) requiere i64 (recibido '{}')",
                            hsel.ty.display_name()
                        ),
                    ));
                }
                let hprefix = self.analyze_pure_view_printable(action_prefix)?;
                HirViewItem::Select {
                    label: hlabel,
                    options: hoptions,
                    selected: Box::new(hsel),
                    action_prefix: Box::new(hprefix),
                }
            }
            ViewItemKind::Banner { kind, text } => {
                let hkind = self.analyze_expr(kind)?;
                if let Some(impure) = self.find_impure_effect(&hkind) {
                    return Err(Diagnostic::error(
                        "NX500",
                        kind.span,
                        format!(
                            "efecto impuro '{}' no permitido dentro de 'view' (FR-03: render determinista)",
                            impure.as_str()
                        ),
                    ));
                }
                if hkind.ty != TypeId::String {
                    return Err(Diagnostic::error(
                        "NX300",
                        kind.span,
                        format!(
                            "el tipo de banner(...) requiere String (recibido '{}')",
                            hkind.ty.display_name()
                        ),
                    ));
                }
                let htext = self.analyze_pure_view_printable(text)?;
                HirViewItem::Banner {
                    kind: hkind,
                    text: htext,
                }
            }
            ViewItemKind::Stat {
                label,
                value,
                delta,
            } => {
                let hlabel = self.analyze_pure_view_printable(label)?;
                let hvalue = self.analyze_pure_view_printable(value)?;
                let hdelta = self.analyze_pure_view_printable(delta)?;
                HirViewItem::Stat {
                    label: hlabel,
                    value: hvalue,
                    delta: hdelta,
                }
            }
            ViewItemKind::Toggle {
                label,
                on,
                action_id,
            } => {
                let hlabel = self.analyze_pure_view_printable(label)?;
                let hon = self.analyze_pure_view_bool(on)?;
                let hact = self.analyze_pure_view_printable(action_id)?;
                HirViewItem::Toggle {
                    label: hlabel,
                    on: hon,
                    action_id: hact,
                }
            }
            ViewItemKind::Table { headers, rows } => {
                let hh = self.analyze_expr(headers)?;
                if let Some(impure) = self.find_impure_effect(&hh) {
                    return Err(Diagnostic::error(
                        "NX500",
                        headers.span,
                        format!(
                            "efecto impuro '{}' no permitido dentro de 'view' (FR-03: render determinista)",
                            impure.as_str()
                        ),
                    ));
                }
                if hh.ty != TypeId::ListString {
                    return Err(Diagnostic::error(
                        "NX300",
                        headers.span,
                        format!(
                            "table(...) requiere List<String> en cabeceras (recibido '{}')",
                            hh.ty.display_name()
                        ),
                    ));
                }
                let hr = self.analyze_expr(rows)?;
                if let Some(impure) = self.find_impure_effect(&hr) {
                    return Err(Diagnostic::error(
                        "NX500",
                        rows.span,
                        format!(
                            "efecto impuro '{}' no permitido dentro de 'view' (FR-03: render determinista)",
                            impure.as_str()
                        ),
                    ));
                }
                if hr.ty != TypeId::ListString {
                    return Err(Diagnostic::error(
                        "NX300",
                        rows.span,
                        format!(
                            "table(...) requiere List<String> en filas (recibido '{}')",
                            hr.ty.display_name()
                        ),
                    ));
                }
                HirViewItem::Table {
                    headers: hh,
                    rows: hr,
                }
            }
            ViewItemKind::CodeBlock(e) => {
                let he = self.analyze_pure_view_printable(e)?;
                HirViewItem::CodeBlock(he)
            }
            ViewItemKind::Chip {
                label,
                selected,
                action_id,
            } => {
                let hlabel = self.analyze_pure_view_printable(label)?;
                let hsel = self.analyze_pure_view_bool(selected)?;
                let hact = self.analyze_pure_view_printable(action_id)?;
                HirViewItem::Chip {
                    label: hlabel,
                    selected: hsel,
                    action_id: hact,
                }
            }
            ViewItemKind::Toast {
                kind,
                text,
                visible,
                dismiss_action_id,
            } => {
                let hkind = self.analyze_pure_view_printable(kind)?;
                let htext = self.analyze_pure_view_printable(text)?;
                let hvis = self.analyze_pure_view_bool(visible)?;
                let hdismiss = self.analyze_pure_view_printable(dismiss_action_id)?;
                HirViewItem::Toast {
                    kind: hkind,
                    text: htext,
                    visible: Box::new(hvis),
                    dismiss_action_id: Box::new(hdismiss),
                }
            }
            ViewItemKind::Breadcrumb {
                items,
                action_prefix,
            } => {
                let hitems = self.analyze_expr(items)?;
                if let Some(impure) = self.find_impure_effect(&hitems) {
                    return Err(Diagnostic::error(
                        "NX500",
                        items.span,
                        format!(
                            "efecto impuro '{}' no permitido dentro de 'view' (FR-03: render determinista)",
                            impure.as_str()
                        ),
                    ));
                }
                if hitems.ty != TypeId::ListString {
                    return Err(Diagnostic::error(
                        "NX300",
                        items.span,
                        format!(
                            "breadcrumb(...) requiere List<String> en rutas (recibido '{}')",
                            hitems.ty.display_name()
                        ),
                    ));
                }
                let hprefix = self.analyze_pure_view_printable(action_prefix)?;
                HirViewItem::Breadcrumb {
                    items: hitems,
                    action_prefix: hprefix,
                }
            }
            ViewItemKind::Pagination {
                page,
                total_pages,
                action_prefix,
            } => {
                let hpage = self.analyze_expr(page)?;
                if let Some(impure) = self.find_impure_effect(&hpage) {
                    return Err(Diagnostic::error(
                        "NX500",
                        page.span,
                        format!(
                            "efecto impuro '{}' no permitido dentro de 'view' (FR-03: render determinista)",
                            impure.as_str()
                        ),
                    ));
                }
                if hpage.ty != TypeId::I64 {
                    return Err(Diagnostic::error(
                        "NX300",
                        page.span,
                        format!(
                            "pagination(...) requiere i64 en pagina actual (recibido '{}')",
                            hpage.ty.display_name()
                        ),
                    ));
                }
                let htotal = self.analyze_expr(total_pages)?;
                if let Some(impure) = self.find_impure_effect(&htotal) {
                    return Err(Diagnostic::error(
                        "NX500",
                        total_pages.span,
                        format!(
                            "efecto impuro '{}' no permitido dentro de 'view' (FR-03: render determinista)",
                            impure.as_str()
                        ),
                    ));
                }
                if htotal.ty != TypeId::I64 {
                    return Err(Diagnostic::error(
                        "NX300",
                        total_pages.span,
                        format!(
                            "pagination(...) requiere i64 en total de paginas (recibido '{}')",
                            htotal.ty.display_name()
                        ),
                    ));
                }
                let hprefix = self.analyze_pure_view_printable(action_prefix)?;
                HirViewItem::Pagination {
                    page: hpage,
                    total_pages: htotal,
                    action_prefix: hprefix,
                }
            }
            ViewItemKind::Stepper {
                steps,
                active_step,
                action_prefix,
            } => {
                let hsteps = self.analyze_expr(steps)?;
                if let Some(impure) = self.find_impure_effect(&hsteps) {
                    return Err(Diagnostic::error(
                        "NX500",
                        steps.span,
                        format!(
                            "efecto impuro '{}' no permitido dentro de 'view' (FR-03: render determinista)",
                            impure.as_str()
                        ),
                    ));
                }
                if hsteps.ty != TypeId::ListString {
                    return Err(Diagnostic::error(
                        "NX300",
                        steps.span,
                        format!(
                            "stepper(...) requiere List<String> en pasos (recibido '{}')",
                            hsteps.ty.display_name()
                        ),
                    ));
                }
                let hact = self.analyze_expr(active_step)?;
                if let Some(impure) = self.find_impure_effect(&hact) {
                    return Err(Diagnostic::error(
                        "NX500",
                        active_step.span,
                        format!(
                            "efecto impuro '{}' no permitido dentro de 'view' (FR-03: render determinista)",
                            impure.as_str()
                        ),
                    ));
                }
                if hact.ty != TypeId::I64 {
                    return Err(Diagnostic::error(
                        "NX300",
                        active_step.span,
                        format!(
                            "stepper(...) requiere i64 en paso activo (recibido '{}')",
                            hact.ty.display_name()
                        ),
                    ));
                }
                let hprefix = self.analyze_pure_view_printable(action_prefix)?;
                HirViewItem::Stepper {
                    steps: hsteps,
                    active_step: hact,
                    action_prefix: hprefix,
                }
            }
            ViewItemKind::TreeView {
                label,
                nodes,
                selected,
                action_prefix,
            } => {
                let hlabel = self.analyze_pure_view_printable(label)?;
                let hnodes = self.analyze_expr(nodes)?;
                if let Some(impure) = self.find_impure_effect(&hnodes) {
                    return Err(Diagnostic::error(
                        "NX500",
                        nodes.span,
                        format!(
                            "efecto impuro '{}' no permitido dentro de 'view' (FR-03: render determinista)",
                            impure.as_str()
                        ),
                    ));
                }
                if hnodes.ty != TypeId::ListString {
                    return Err(Diagnostic::error(
                        "NX300",
                        nodes.span,
                        format!(
                            "tree_view(...) requiere List<String> en nodos (recibido '{}')",
                            hnodes.ty.display_name()
                        ),
                    ));
                }
                let hsel = self.analyze_expr(selected)?;
                if let Some(impure) = self.find_impure_effect(&hsel) {
                    return Err(Diagnostic::error(
                        "NX500",
                        selected.span,
                        format!(
                            "efecto impuro '{}' no permitido dentro de 'view' (FR-03: render determinista)",
                            impure.as_str()
                        ),
                    ));
                }
                if hsel.ty != TypeId::I64 {
                    return Err(Diagnostic::error(
                        "NX300",
                        selected.span,
                        format!(
                            "tree_view(...) requiere i64 en nodo seleccionado (recibido '{}')",
                            hsel.ty.display_name()
                        ),
                    ));
                }
                let hprefix = self.analyze_pure_view_printable(action_prefix)?;
                HirViewItem::TreeView {
                    label: hlabel,
                    nodes: hnodes,
                    selected: Box::new(hsel),
                    action_prefix: Box::new(hprefix),
                }
            }
            ViewItemKind::Gauge {
                label,
                value,
                max,
                unit,
            } => {
                let hlabel = self.analyze_pure_view_printable(label)?;
                let hval = self.analyze_expr(value)?;
                if let Some(impure) = self.find_impure_effect(&hval) {
                    return Err(Diagnostic::error(
                        "NX500",
                        value.span,
                        format!(
                            "efecto impuro '{}' no permitido dentro de 'view' (FR-03: render determinista)",
                            impure.as_str()
                        ),
                    ));
                }
                if hval.ty != TypeId::I64 {
                    return Err(Diagnostic::error(
                        "NX300",
                        value.span,
                        format!(
                            "gauge(...) requiere i64 en valor (recibido '{}')",
                            hval.ty.display_name()
                        ),
                    ));
                }
                let hmax = self.analyze_expr(max)?;
                if let Some(impure) = self.find_impure_effect(&hmax) {
                    return Err(Diagnostic::error(
                        "NX500",
                        max.span,
                        format!(
                            "efecto impuro '{}' no permitido dentro de 'view' (FR-03: render determinista)",
                            impure.as_str()
                        ),
                    ));
                }
                if hmax.ty != TypeId::I64 {
                    return Err(Diagnostic::error(
                        "NX300",
                        max.span,
                        format!(
                            "gauge(...) requiere i64 en máximo (recibido '{}')",
                            hmax.ty.display_name()
                        ),
                    ));
                }
                let hunit = self.analyze_pure_view_printable(unit)?;
                HirViewItem::Gauge {
                    label: hlabel,
                    value: hval,
                    max: Box::new(hmax),
                    unit: Box::new(hunit),
                }
            }
            _ => {
                return Err(Diagnostic::error(
                    "NX300",
                    span,
                    "elemento de vista no soportado",
                ));
            }
        })
    }

    #[inline(never)]
    fn analyze_view_item_rich(
        &mut self,
        kind: &ViewItemKind,
        span: Span,
    ) -> Result<HirViewItem, Diagnostic> {
        Ok(match kind {
            ViewItemKind::Sparkline {
                label,
                samples,
                unit,
            } => {
                let hlbl = self.analyze_expr(label)?;
                let hsamp = self.analyze_expr(samples)?;
                let hunit = self.analyze_expr(unit)?;
                for e in [&hlbl, &hsamp, &hunit] {
                    if let Some(impure) = self.find_impure_effect(e) {
                        return Err(Diagnostic::error(
                            "NX500",
                            e.span,
                            format!("sparkline(...) en vista pura no permite efecto '{impure:?}' (FR-03)"),
                        ));
                    }
                }
                if hsamp.ty != TypeId::ListI64 {
                    return Err(Diagnostic::error(
                        "NX300",
                        samples.span,
                        format!(
                            "sparkline(...) requiere List<i64> en muestras (recibido '{}')",
                            hsamp.ty.display_name()
                        ),
                    ));
                }
                HirViewItem::Sparkline {
                    label: hlbl,
                    samples: hsamp,
                    unit: Box::new(hunit),
                }
            }
            ViewItemKind::TagGroup {
                label,
                tags,
                active_idx,
                action_prefix,
            } => {
                let hlbl = self.analyze_expr(label)?;
                let htags = self.analyze_expr(tags)?;
                let hidx = self.analyze_expr(active_idx)?;
                let hpref = self.analyze_expr(action_prefix)?;
                for e in [&hlbl, &htags, &hidx, &hpref] {
                    if let Some(impure) = self.find_impure_effect(e) {
                        return Err(Diagnostic::error(
                            "NX500",
                            e.span,
                            format!("tag_group(...) en vista pura no permite efecto '{impure:?}' (FR-03)"),
                        ));
                    }
                }
                if htags.ty != TypeId::ListString {
                    return Err(Diagnostic::error(
                        "NX300",
                        tags.span,
                        format!(
                            "tag_group(...) requiere List<String> en etiquetas (recibido '{}')",
                            htags.ty.display_name()
                        ),
                    ));
                }
                if hidx.ty != TypeId::I64 {
                    return Err(Diagnostic::error(
                        "NX300",
                        active_idx.span,
                        format!(
                            "tag_group(...) requiere i64 en índice activo (recibido '{}')",
                            hidx.ty.display_name()
                        ),
                    ));
                }
                if hpref.ty != TypeId::String {
                    return Err(Diagnostic::error(
                        "NX300",
                        action_prefix.span,
                        "tag_group(...) requiere String en action_prefix",
                    ));
                }
                HirViewItem::TagGroup {
                    label: hlbl,
                    tags: htags,
                    active_idx: Box::new(hidx),
                    action_prefix: Box::new(hpref),
                }
            }
            ViewItemKind::StatusDot { label, level } => {
                let hlbl = self.analyze_expr(label)?;
                let hlvl = self.analyze_expr(level)?;
                for e in [&hlbl, &hlvl] {
                    if let Some(impure) = self.find_impure_effect(e) {
                        return Err(Diagnostic::error(
                            "NX500",
                            e.span,
                            format!("status_dot(...) en vista pura no permite efecto '{impure:?}' (FR-03)"),
                        ));
                    }
                }
                HirViewItem::StatusDot {
                    label: hlbl,
                    level: hlvl,
                }
            }
            ViewItemKind::KeyValueList { title, pairs } => {
                let htitle = self.analyze_expr(title)?;
                let hpairs = self.analyze_expr(pairs)?;
                for e in [&htitle, &hpairs] {
                    if let Some(impure) = self.find_impure_effect(e) {
                        return Err(Diagnostic::error(
                            "NX500",
                            e.span,
                            format!("key_value_list(...) en vista pura no permite efecto '{impure:?}' (FR-03)"),
                        ));
                    }
                }
                if hpairs.ty != TypeId::ListString {
                    return Err(Diagnostic::error(
                        "NX300",
                        pairs.span,
                        format!(
                            "key_value_list(...) requiere List<String> en pares 'clave|valor' (recibido '{}')",
                            hpairs.ty.display_name()
                        ),
                    ));
                }
                HirViewItem::KeyValueList {
                    title: htitle,
                    pairs: hpairs,
                }
            }
            ViewItemKind::ProgressRing { label, percent } => {
                let hlbl = self.analyze_expr(label)?;
                let hpct = self.analyze_expr(percent)?;
                for e in [&hlbl, &hpct] {
                    if let Some(impure) = self.find_impure_effect(e) {
                        return Err(Diagnostic::error(
                            "NX500",
                            e.span,
                            format!("progress_ring(...) en vista pura no permite efecto '{impure:?}' (FR-03)"),
                        ));
                    }
                }
                if hpct.ty != TypeId::I64 {
                    return Err(Diagnostic::error(
                        "NX300",
                        percent.span,
                        format!(
                            "progress_ring(...) requiere porcentaje i64 (recibido '{}')",
                            hpct.ty.display_name()
                        ),
                    ));
                }
                HirViewItem::ProgressRing {
                    label: hlbl,
                    percent: hpct,
                }
            }
            ViewItemKind::Timeline { title, events } => {
                let htitle = self.analyze_expr(title)?;
                let hevents = self.analyze_expr(events)?;
                for e in [&htitle, &hevents] {
                    if let Some(impure) = self.find_impure_effect(e) {
                        return Err(Diagnostic::error(
                            "NX500",
                            e.span,
                            format!("timeline(...) en vista pura no permite efecto '{impure:?}' (FR-03)"),
                        ));
                    }
                }
                if hevents.ty != TypeId::ListString {
                    return Err(Diagnostic::error(
                        "NX300",
                        events.span,
                        format!(
                            "timeline(...) requiere List<String> en eventos 'estado|titulo|detalle' (recibido '{}')",
                            hevents.ty.display_name()
                        ),
                    ));
                }
                HirViewItem::Timeline {
                    title: htitle,
                    events: hevents,
                }
            }
            ViewItemKind::BarChart {
                title,
                entries,
                unit,
            } => {
                let htitle = self.analyze_expr(title)?;
                let hentries = self.analyze_expr(entries)?;
                let hunit = self.analyze_expr(unit)?;
                for e in [&htitle, &hentries, &hunit] {
                    if let Some(impure) = self.find_impure_effect(e) {
                        return Err(Diagnostic::error(
                            "NX500",
                            e.span,
                            format!("bar_chart(...) en vista pura no permite efecto '{impure:?}' (FR-03)"),
                        ));
                    }
                }
                if hentries.ty != TypeId::ListString {
                    return Err(Diagnostic::error(
                        "NX300",
                        entries.span,
                        format!(
                            "bar_chart(...) requiere List<String> en entradas 'etiqueta|valor' (recibido '{}')",
                            hentries.ty.display_name()
                        ),
                    ));
                }
                HirViewItem::BarChart {
                    title: htitle,
                    entries: hentries,
                    unit: Box::new(hunit),
                }
            }
            ViewItemKind::Callout { kind, title, body } => {
                let hkind = self.analyze_expr(kind)?;
                let htitle = self.analyze_expr(title)?;
                let hbody = self.analyze_expr(body)?;
                for e in [&hkind, &htitle, &hbody] {
                    if let Some(impure) = self.find_impure_effect(e) {
                        return Err(Diagnostic::error(
                            "NX500",
                            e.span,
                            format!(
                                "callout(...) en vista pura no permite efecto '{impure:?}' (FR-03)"
                            ),
                        ));
                    }
                }
                HirViewItem::Callout {
                    kind: hkind,
                    title: htitle,
                    body: Box::new(hbody),
                }
            }
            ViewItemKind::MetricGrid { title, items } => {
                let htitle = self.analyze_expr(title)?;
                let hitems = self.analyze_expr(items)?;
                for e in [&htitle, &hitems] {
                    if let Some(impure) = self.find_impure_effect(e) {
                        return Err(Diagnostic::error(
                            "NX500",
                            e.span,
                            format!("metric_grid(...) en vista pura no permite efecto '{impure:?}' (FR-03)"),
                        ));
                    }
                }
                if hitems.ty != TypeId::ListString {
                    return Err(Diagnostic::error(
                        "NX300",
                        items.span,
                        format!(
                            "metric_grid(...) requiere List<String> en formato 'etiqueta|valor|delta' (recibido '{}')",
                            hitems.ty.display_name()
                        ),
                    ));
                }
                HirViewItem::MetricGrid {
                    title: htitle,
                    items: hitems,
                }
            }
            ViewItemKind::LogStream { title, lines } => {
                let htitle = self.analyze_expr(title)?;
                let hlines = self.analyze_expr(lines)?;
                for e in [&htitle, &hlines] {
                    if let Some(impure) = self.find_impure_effect(e) {
                        return Err(Diagnostic::error(
                            "NX500",
                            e.span,
                            format!("log_stream(...) en vista pura no permite efecto '{impure:?}' (FR-03)"),
                        ));
                    }
                }
                if hlines.ty != TypeId::ListString {
                    return Err(Diagnostic::error(
                        "NX300",
                        lines.span,
                        format!(
                            "log_stream(...) requiere List<String> en formato 'nivel|mensaje' (recibido '{}')",
                            hlines.ty.display_name()
                        ),
                    ));
                }
                HirViewItem::LogStream {
                    title: htitle,
                    lines: hlines,
                }
            }
            ViewItemKind::Heatmap { title, rows } => {
                let htitle = self.analyze_expr(title)?;
                let hrows = self.analyze_expr(rows)?;
                for e in [&htitle, &hrows] {
                    if let Some(impure) = self.find_impure_effect(e) {
                        return Err(Diagnostic::error(
                            "NX500",
                            e.span,
                            format!(
                                "heatmap(...) en vista pura no permite efecto '{impure:?}' (FR-03)"
                            ),
                        ));
                    }
                }
                if hrows.ty != TypeId::ListString {
                    return Err(Diagnostic::error(
                        "NX300",
                        rows.span,
                        format!(
                            "heatmap(...) requiere List<String> en formato 'fila|v1,v2,...' (recibido '{}')",
                            hrows.ty.display_name()
                        ),
                    ));
                }
                HirViewItem::Heatmap {
                    title: htitle,
                    rows: hrows,
                }
            }
            ViewItemKind::DiffView { title, lines } => {
                let htitle = self.analyze_expr(title)?;
                let hlines = self.analyze_expr(lines)?;
                for e in [&htitle, &hlines] {
                    if let Some(impure) = self.find_impure_effect(e) {
                        return Err(Diagnostic::error(
                            "NX500",
                            e.span,
                            format!("diff_view(...) en vista pura no permite efecto '{impure:?}' (FR-03)"),
                        ));
                    }
                }
                if hlines.ty != TypeId::ListString {
                    return Err(Diagnostic::error(
                        "NX300",
                        lines.span,
                        format!(
                            "diff_view(...) requiere List<String> con líneas '+', '-' o contexto (recibido '{}')",
                            hlines.ty.display_name()
                        ),
                    ));
                }
                HirViewItem::DiffView {
                    title: htitle,
                    lines: hlines,
                }
            }
            ViewItemKind::Flamegraph { title, frames } => {
                let htitle = self.analyze_expr(title)?;
                let hframes = self.analyze_expr(frames)?;
                for e in [&htitle, &hframes] {
                    if let Some(impure) = self.find_impure_effect(e) {
                        return Err(Diagnostic::error(
                            "NX500",
                            e.span,
                            format!("flamegraph(...) en vista pura no permite efecto '{impure:?}' (FR-03)"),
                        ));
                    }
                }
                if hframes.ty != TypeId::ListString {
                    return Err(Diagnostic::error(
                        "NX300",
                        frames.span,
                        format!(
                            "flamegraph(...) requiere List<String> con formato 'depth|label|pct' (recibido '{}')",
                            hframes.ty.display_name()
                        ),
                    ));
                }
                HirViewItem::Flamegraph {
                    title: htitle,
                    frames: hframes,
                }
            }
            ViewItemKind::CommandPalette {
                title,
                items,
                selected,
                action_prefix,
            } => {
                let htitle = self.analyze_expr(title)?;
                let hitems = self.analyze_expr(items)?;
                let hsel = self.analyze_expr(selected)?;
                let hpref = self.analyze_expr(action_prefix)?;
                for e in [&htitle, &hitems, &hsel, &hpref] {
                    if let Some(impure) = self.find_impure_effect(e) {
                        return Err(Diagnostic::error(
                            "NX500",
                            e.span,
                            format!("command_palette(...) en vista pura no permite efecto '{impure:?}' (FR-03)"),
                        ));
                    }
                }
                if hitems.ty != TypeId::ListString {
                    return Err(Diagnostic::error(
                        "NX300",
                        items.span,
                        format!(
                            "command_palette(...) requiere List<String> en comandos (recibido '{}')",
                            hitems.ty.display_name()
                        ),
                    ));
                }
                if hsel.ty != TypeId::I64 {
                    return Err(Diagnostic::error(
                        "NX300",
                        selected.span,
                        format!(
                            "command_palette(...) requiere i64 en elemento seleccionado (recibido '{}')",
                            hsel.ty.display_name()
                        ),
                    ));
                }
                HirViewItem::CommandPalette {
                    title: htitle,
                    items: hitems,
                    selected: Box::new(hsel),
                    action_prefix: Box::new(hpref),
                }
            }
            ViewItemKind::KanbanBoard { title, columns } => {
                let htitle = self.analyze_expr(title)?;
                let hcols = self.analyze_expr(columns)?;
                for e in [&htitle, &hcols] {
                    if let Some(impure) = self.find_impure_effect(e) {
                        return Err(Diagnostic::error(
                            "NX500",
                            e.span,
                            format!("kanban_board(...) en vista pura no permite efecto '{impure:?}' (FR-03)"),
                        ));
                    }
                }
                if hcols.ty != TypeId::ListString {
                    return Err(Diagnostic::error(
                        "NX300",
                        columns.span,
                        format!(
                            "kanban_board(...) requiere List<String> con formato 'Columna|tarjeta1;tarjeta2' (recibido '{}')",
                            hcols.ty.display_name()
                        ),
                    ));
                }
                HirViewItem::KanbanBoard {
                    title: htitle,
                    columns: hcols,
                }
            }
            ViewItemKind::AlertFeed {
                title,
                alerts,
                selected,
                action_prefix,
            } => {
                let htitle = self.analyze_expr(title)?;
                let halerts = self.analyze_expr(alerts)?;
                let hsel = self.analyze_expr(selected)?;
                let hpref = self.analyze_expr(action_prefix)?;
                for e in [&htitle, &halerts, &hsel, &hpref] {
                    if let Some(impure) = self.find_impure_effect(e) {
                        return Err(Diagnostic::error(
                            "NX500",
                            e.span,
                            format!("alert_feed(...) en vista pura no permite efecto '{impure:?}' (FR-03)"),
                        ));
                    }
                }
                if halerts.ty != TypeId::ListString {
                    return Err(Diagnostic::error(
                        "NX300",
                        alerts.span,
                        format!(
                            "alert_feed(...) requiere List<String> con formato 'SEVERIDAD|mensaje' (recibido '{}')",
                            halerts.ty.display_name()
                        ),
                    ));
                }
                if hsel.ty != TypeId::I64 {
                    return Err(Diagnostic::error(
                        "NX300",
                        selected.span,
                        format!(
                            "alert_feed(...) requiere i64 en alerta seleccionada (recibido '{}')",
                            hsel.ty.display_name()
                        ),
                    ));
                }
                HirViewItem::AlertFeed {
                    title: htitle,
                    alerts: halerts,
                    selected: Box::new(hsel),
                    action_prefix: Box::new(hpref),
                }
            }
            _ => {
                return Err(Diagnostic::error(
                    "NX300",
                    span,
                    "elemento de vista no soportado",
                ));
            }
        })
    }

    #[inline(never)]
    fn analyze_view_item_charts_and_controls(
        &mut self,
        kind: &ViewItemKind,
        span: Span,
    ) -> Result<HirViewItem, Diagnostic> {
        Ok(match kind {
            ViewItemKind::GanttChart { title, tasks } => {
                let htitle = self.analyze_expr(title)?;
                let htasks = self.analyze_expr(tasks)?;
                for e in [&htitle, &htasks] {
                    if let Some(impure) = self.find_impure_effect(e) {
                        return Err(Diagnostic::error(
                            "NX500",
                            e.span,
                            format!("gantt_chart(...) en vista pura no permite efecto '{impure:?}' (FR-03)"),
                        ));
                    }
                }
                if htasks.ty != TypeId::ListString {
                    return Err(Diagnostic::error(
                        "NX300",
                        tasks.span,
                        format!(
                            "gantt_chart(...) requiere List<String> con formato 'Etiqueta|inicio|duracion|estado' (recibido '{}')",
                            htasks.ty.display_name()
                        ),
                    ));
                }
                HirViewItem::GanttChart {
                    title: htitle,
                    tasks: htasks,
                }
            }
            ViewItemKind::Checklist {
                title,
                items,
                selected,
                action_prefix,
            } => {
                let htitle = self.analyze_expr(title)?;
                let hitems = self.analyze_expr(items)?;
                let hsel = self.analyze_expr(selected)?;
                let hpref = self.analyze_expr(action_prefix)?;
                for e in [&htitle, &hitems, &hsel, &hpref] {
                    if let Some(impure) = self.find_impure_effect(e) {
                        return Err(Diagnostic::error(
                            "NX500",
                            e.span,
                            format!("checklist(...) en vista pura no permite efecto '{impure:?}' (FR-03)"),
                        ));
                    }
                }
                if hitems.ty != TypeId::ListString {
                    return Err(Diagnostic::error(
                        "NX300",
                        items.span,
                        format!(
                            "checklist(...) requiere List<String> con formato 'DONE|tarea' o 'TODO|tarea' (recibido '{}')",
                            hitems.ty.display_name()
                        ),
                    ));
                }
                if hsel.ty != TypeId::I64 {
                    return Err(Diagnostic::error(
                        "NX300",
                        selected.span,
                        format!(
                            "checklist(...) requiere i64 en elemento seleccionado (recibido '{}')",
                            hsel.ty.display_name()
                        ),
                    ));
                }
                HirViewItem::Checklist {
                    title: htitle,
                    items: hitems,
                    selected: Box::new(hsel),
                    action_prefix: Box::new(hpref),
                }
            }
            ViewItemKind::SparkBar { title, bars } => {
                let htitle = self.analyze_expr(title)?;
                let hbars = self.analyze_expr(bars)?;
                for e in [&htitle, &hbars] {
                    if let Some(impure) = self.find_impure_effect(e) {
                        return Err(Diagnostic::error(
                            "NX500",
                            e.span,
                            format!("spark_bar(...) en vista pura no permite efecto '{impure:?}' (FR-03)"),
                        ));
                    }
                }
                if hbars.ty != TypeId::ListString {
                    return Err(Diagnostic::error(
                        "NX300",
                        bars.span,
                        format!(
                            "spark_bar(...) requiere List<String> con formato 'Etiqueta|pct|tono' (recibido '{}')",
                            hbars.ty.display_name()
                        ),
                    ));
                }
                HirViewItem::SparkBar {
                    title: htitle,
                    bars: hbars,
                }
            }
            ViewItemKind::StepLog {
                title,
                steps,
                selected,
                action_prefix,
            } => {
                let htitle = self.analyze_expr(title)?;
                let hsteps = self.analyze_expr(steps)?;
                let hsel = self.analyze_expr(selected)?;
                let hpref = self.analyze_expr(action_prefix)?;
                for e in [&htitle, &hsteps, &hsel, &hpref] {
                    if let Some(impure) = self.find_impure_effect(e) {
                        return Err(Diagnostic::error(
                            "NX500",
                            e.span,
                            format!("step_log(...) en vista pura no permite efecto '{impure:?}' (FR-03)"),
                        ));
                    }
                }
                if hsteps.ty != TypeId::ListString {
                    return Err(Diagnostic::error(
                        "NX300",
                        steps.span,
                        format!(
                            "step_log(...) requiere List<String> con formato 'ESTADO|paso|duracion' (recibido '{}')",
                            hsteps.ty.display_name()
                        ),
                    ));
                }
                if hsel.ty != TypeId::I64 {
                    return Err(Diagnostic::error(
                        "NX300",
                        selected.span,
                        format!(
                            "step_log(...) requiere i64 en paso seleccionado (recibido '{}')",
                            hsel.ty.display_name()
                        ),
                    ));
                }
                HirViewItem::StepLog {
                    title: htitle,
                    steps: hsteps,
                    selected: Box::new(hsel),
                    action_prefix: Box::new(hpref),
                }
            }
            ViewItemKind::HexDump { title, rows } => {
                let htitle = self.analyze_expr(title)?;
                let hrows = self.analyze_expr(rows)?;
                for e in [&htitle, &hrows] {
                    if let Some(impure) = self.find_impure_effect(e) {
                        return Err(Diagnostic::error(
                            "NX500",
                            e.span,
                            format!("hex_dump(...) en vista pura no permite efecto '{impure:?}' (FR-03)"),
                        ));
                    }
                }
                if hrows.ty != TypeId::ListString {
                    return Err(Diagnostic::error(
                        "NX300",
                        rows.span,
                        format!(
                            "hex_dump(...) requiere List<String> con formato 'OFFSET|HEX|ASCII' (recibido '{}')",
                            hrows.ty.display_name()
                        ),
                    ));
                }
                HirViewItem::HexDump {
                    title: htitle,
                    rows: hrows,
                }
            }
            ViewItemKind::FilterBar {
                title,
                filters,
                active_idx,
                action_prefix,
            } => {
                let htitle = self.analyze_expr(title)?;
                let hfilters = self.analyze_expr(filters)?;
                let hactive = self.analyze_expr(active_idx)?;
                let hpref = self.analyze_expr(action_prefix)?;
                for e in [&htitle, &hfilters, &hactive, &hpref] {
                    if let Some(impure) = self.find_impure_effect(e) {
                        return Err(Diagnostic::error(
                            "NX500",
                            e.span,
                            format!("filter_bar(...) en vista pura no permite efecto '{impure:?}' (FR-03)"),
                        ));
                    }
                }
                if hfilters.ty != TypeId::ListString {
                    return Err(Diagnostic::error(
                        "NX300",
                        filters.span,
                        format!(
                            "filter_bar(...) requiere List<String> con formato 'Etiqueta|conteo' (recibido '{}')",
                            hfilters.ty.display_name()
                        ),
                    ));
                }
                if hactive.ty != TypeId::I64 {
                    return Err(Diagnostic::error(
                        "NX300",
                        active_idx.span,
                        format!(
                            "filter_bar(...) requiere i64 en filtro activo (recibido '{}')",
                            hactive.ty.display_name()
                        ),
                    ));
                }
                HirViewItem::FilterBar {
                    title: htitle,
                    filters: hfilters,
                    active_idx: Box::new(hactive),
                    action_prefix: Box::new(hpref),
                }
            }
            ViewItemKind::MatrixGrid { title, cells } => {
                let htitle = self.analyze_expr(title)?;
                let hcells = self.analyze_expr(cells)?;
                for e in [&htitle, &hcells] {
                    if let Some(impure) = self.find_impure_effect(e) {
                        return Err(Diagnostic::error(
                            "NX500",
                            e.span,
                            format!("matrix_grid(...) en vista pura no permite efecto '{impure:?}' (FR-03)"),
                        ));
                    }
                }
                if hcells.ty != TypeId::ListString {
                    return Err(Diagnostic::error(
                        "NX300",
                        cells.span,
                        format!(
                            "matrix_grid(...) requiere List<String> (recibido '{}')",
                            hcells.ty.display_name()
                        ),
                    ));
                }
                HirViewItem::MatrixGrid {
                    title: htitle,
                    cells: hcells,
                }
            }
            ViewItemKind::ActionBar {
                title,
                actions,
                active_idx,
                action_prefix,
            } => {
                let htitle = self.analyze_expr(title)?;
                let hactions = self.analyze_expr(actions)?;
                let hactive = self.analyze_expr(active_idx)?;
                let hpref = self.analyze_expr(action_prefix)?;
                for e in [&htitle, &hactions, &hactive, &hpref] {
                    if let Some(impure) = self.find_impure_effect(e) {
                        return Err(Diagnostic::error(
                            "NX500",
                            e.span,
                            format!("action_bar(...) en vista pura no permite efecto '{impure:?}' (FR-03)"),
                        ));
                    }
                }
                if hactions.ty != TypeId::ListString {
                    return Err(Diagnostic::error(
                        "NX300",
                        actions.span,
                        format!(
                            "action_bar(...) requiere List<String> (recibido '{}')",
                            hactions.ty.display_name()
                        ),
                    ));
                }
                if hactive.ty != TypeId::I64 {
                    return Err(Diagnostic::error(
                        "NX300",
                        active_idx.span,
                        format!(
                            "action_bar(...) requiere i64 en acción activa (recibido '{}')",
                            hactive.ty.display_name()
                        ),
                    ));
                }
                HirViewItem::ActionBar {
                    title: htitle,
                    actions: hactions,
                    active_idx: Box::new(hactive),
                    action_prefix: Box::new(hpref),
                }
            }
            ViewItemKind::RangeBar { title, ranges } => {
                let htitle = self.analyze_expr(title)?;
                let hranges = self.analyze_expr(ranges)?;
                for e in [&htitle, &hranges] {
                    if let Some(impure) = self.find_impure_effect(e) {
                        return Err(Diagnostic::error(
                            "NX500",
                            e.span,
                            format!("range_bar(...) en vista pura no permite efecto '{impure:?}' (FR-03)"),
                        ));
                    }
                }
                if hranges.ty != TypeId::ListString {
                    return Err(Diagnostic::error(
                        "NX300",
                        ranges.span,
                        format!(
                            "range_bar(...) requiere List<String> (recibido '{}')",
                            hranges.ty.display_name()
                        ),
                    ));
                }
                HirViewItem::RangeBar {
                    title: htitle,
                    ranges: hranges,
                }
            }
            ViewItemKind::SegmentControl {
                title,
                segments,
                active_idx,
                action_prefix,
            } => {
                let htitle = self.analyze_expr(title)?;
                let hsegments = self.analyze_expr(segments)?;
                let hactive = self.analyze_expr(active_idx)?;
                let hpref = self.analyze_expr(action_prefix)?;
                for e in [&htitle, &hsegments, &hactive, &hpref] {
                    if let Some(impure) = self.find_impure_effect(e) {
                        return Err(Diagnostic::error(
                            "NX500",
                            e.span,
                            format!("segment_control(...) en vista pura no permite efecto '{impure:?}' (FR-03)"),
                        ));
                    }
                }
                if hsegments.ty != TypeId::ListString {
                    return Err(Diagnostic::error(
                        "NX300",
                        segments.span,
                        format!(
                            "segment_control(...) requiere List<String> (recibido '{}')",
                            hsegments.ty.display_name()
                        ),
                    ));
                }
                if hactive.ty != TypeId::I64 {
                    return Err(Diagnostic::error(
                        "NX300",
                        active_idx.span,
                        format!(
                            "segment_control(...) requiere i64 en segmento activo (recibido '{}')",
                            hactive.ty.display_name()
                        ),
                    ));
                }
                HirViewItem::SegmentControl {
                    title: htitle,
                    segments: hsegments,
                    active_idx: Box::new(hactive),
                    action_prefix: Box::new(hpref),
                }
            }
            ViewItemKind::Candlestick { title, candles } => {
                let htitle = self.analyze_expr(title)?;
                let hcandles = self.analyze_expr(candles)?;
                for e in [&htitle, &hcandles] {
                    if let Some(impure) = self.find_impure_effect(e) {
                        return Err(Diagnostic::error(
                            "NX500",
                            e.span,
                            format!(
                                "candlestick(...) en vista pura no permite efecto '{impure:?}' (FR-03)"
                            ),
                        ));
                    }
                }
                if hcandles.ty != TypeId::ListString {
                    return Err(Diagnostic::error(
                        "NX300",
                        candles.span,
                        format!(
                            "candlestick(...) requiere List<String> (recibido '{}')",
                            hcandles.ty.display_name()
                        ),
                    ));
                }
                HirViewItem::Candlestick {
                    title: htitle,
                    candles: hcandles,
                }
            }
            ViewItemKind::RadioGroup {
                title,
                options,
                active_idx,
                action_prefix,
            } => {
                let htitle = self.analyze_expr(title)?;
                let hoptions = self.analyze_expr(options)?;
                let hactive = self.analyze_expr(active_idx)?;
                let hpref = self.analyze_expr(action_prefix)?;
                for e in [&htitle, &hoptions, &hactive, &hpref] {
                    if let Some(impure) = self.find_impure_effect(e) {
                        return Err(Diagnostic::error(
                            "NX500",
                            e.span,
                            format!(
                                "radio_group(...) en vista pura no permite efecto '{impure:?}' (FR-03)"
                            ),
                        ));
                    }
                }
                if hoptions.ty != TypeId::ListString {
                    return Err(Diagnostic::error(
                        "NX300",
                        options.span,
                        format!(
                            "radio_group(...) requiere List<String> (recibido '{}')",
                            hoptions.ty.display_name()
                        ),
                    ));
                }
                if hactive.ty != TypeId::I64 {
                    return Err(Diagnostic::error(
                        "NX300",
                        active_idx.span,
                        format!(
                            "radio_group(...) requiere i64 en opción activa (recibido '{}')",
                            hactive.ty.display_name()
                        ),
                    ));
                }
                HirViewItem::RadioGroup {
                    title: htitle,
                    options: hoptions,
                    active_idx: Box::new(hactive),
                    action_prefix: Box::new(hpref),
                }
            }
            ViewItemKind::MeterBar { title, meters } => {
                let htitle = self.analyze_expr(title)?;
                let hmeters = self.analyze_expr(meters)?;
                for e in [&htitle, &hmeters] {
                    if let Some(impure) = self.find_impure_effect(e) {
                        return Err(Diagnostic::error(
                            "NX500",
                            e.span,
                            format!(
                                "meter_bar(...) en vista pura no permite efecto '{impure:?}' (FR-03)"
                            ),
                        ));
                    }
                }
                if htitle.ty != TypeId::String {
                    return Err(Diagnostic::error(
                        "NX300",
                        title.span,
                        format!(
                            "meter_bar(...) requiere String en título (recibido '{}')",
                            htitle.ty.display_name()
                        ),
                    ));
                }
                if hmeters.ty != TypeId::ListString {
                    return Err(Diagnostic::error(
                        "NX300",
                        meters.span,
                        format!(
                            "meter_bar(...) requiere List<String> (recibido '{}')",
                            hmeters.ty.display_name()
                        ),
                    ));
                }
                HirViewItem::MeterBar {
                    title: htitle,
                    meters: hmeters,
                }
            }
            ViewItemKind::TabStrip {
                title,
                tabs,
                active_idx,
                action_prefix,
            } => {
                let htitle = self.analyze_expr(title)?;
                let htabs = self.analyze_expr(tabs)?;
                let hactive = self.analyze_expr(active_idx)?;
                let hpref = self.analyze_expr(action_prefix)?;
                for e in [&htitle, &htabs, &hactive, &hpref] {
                    if let Some(impure) = self.find_impure_effect(e) {
                        return Err(Diagnostic::error(
                            "NX500",
                            e.span,
                            format!(
                                "tab_strip(...) en vista pura no permite efecto '{impure:?}' (FR-03)"
                            ),
                        ));
                    }
                }
                if htitle.ty != TypeId::String {
                    return Err(Diagnostic::error(
                        "NX300",
                        title.span,
                        format!(
                            "tab_strip(...) requiere String en título (recibido '{}')",
                            htitle.ty.display_name()
                        ),
                    ));
                }
                if htabs.ty != TypeId::ListString {
                    return Err(Diagnostic::error(
                        "NX300",
                        tabs.span,
                        format!(
                            "tab_strip(...) requiere List<String> (recibido '{}')",
                            htabs.ty.display_name()
                        ),
                    ));
                }
                if hactive.ty != TypeId::I64 {
                    return Err(Diagnostic::error(
                        "NX300",
                        active_idx.span,
                        format!(
                            "tab_strip(...) requiere i64 en pestaña activa (recibido '{}')",
                            hactive.ty.display_name()
                        ),
                    ));
                }
                if hpref.ty != TypeId::String {
                    return Err(Diagnostic::error(
                        "NX300",
                        action_prefix.span,
                        format!(
                            "tab_strip(...) requiere String en prefijo de acción (recibido '{}')",
                            hpref.ty.display_name()
                        ),
                    ));
                }
                HirViewItem::TabStrip {
                    title: htitle,
                    tabs: htabs,
                    active_idx: Box::new(hactive),
                    action_prefix: Box::new(hpref),
                }
            }
            ViewItemKind::DonutChart { title, slices } => {
                let htitle = self.analyze_expr(title)?;
                let hslices = self.analyze_expr(slices)?;
                for e in [&htitle, &hslices] {
                    if let Some(impure) = self.find_impure_effect(e) {
                        return Err(Diagnostic::error(
                            "NX500",
                            e.span,
                            format!(
                                "donut_chart(...) en vista pura no permite efecto '{impure:?}' (FR-03)"
                            ),
                        ));
                    }
                }
                if htitle.ty != TypeId::String {
                    return Err(Diagnostic::error(
                        "NX300",
                        title.span,
                        format!(
                            "donut_chart(...) requiere String en título (recibido '{}')",
                            htitle.ty.display_name()
                        ),
                    ));
                }
                if hslices.ty != TypeId::ListString {
                    return Err(Diagnostic::error(
                        "NX300",
                        slices.span,
                        format!(
                            "donut_chart(...) requiere List<String> (recibido '{}')",
                            hslices.ty.display_name()
                        ),
                    ));
                }
                HirViewItem::DonutChart {
                    title: htitle,
                    slices: hslices,
                }
            }
            ViewItemKind::ChipBar {
                title,
                chips,
                active_idx,
                action_prefix,
            } => {
                let htitle = self.analyze_expr(title)?;
                let hchips = self.analyze_expr(chips)?;
                let hactive = self.analyze_expr(active_idx)?;
                let hpref = self.analyze_expr(action_prefix)?;
                for e in [&htitle, &hchips, &hactive, &hpref] {
                    if let Some(impure) = self.find_impure_effect(e) {
                        return Err(Diagnostic::error(
                            "NX500",
                            e.span,
                            format!(
                                "chip_bar(...) en vista pura no permite efecto '{impure:?}' (FR-03)"
                            ),
                        ));
                    }
                }
                if htitle.ty != TypeId::String {
                    return Err(Diagnostic::error(
                        "NX300",
                        title.span,
                        format!(
                            "chip_bar(...) requiere String en título (recibido '{}')",
                            htitle.ty.display_name()
                        ),
                    ));
                }
                if hchips.ty != TypeId::ListString {
                    return Err(Diagnostic::error(
                        "NX300",
                        chips.span,
                        format!(
                            "chip_bar(...) requiere List<String> (recibido '{}')",
                            hchips.ty.display_name()
                        ),
                    ));
                }
                if hactive.ty != TypeId::I64 {
                    return Err(Diagnostic::error(
                        "NX300",
                        active_idx.span,
                        format!(
                            "chip_bar(...) requiere i64 en índice activo (recibido '{}')",
                            hactive.ty.display_name()
                        ),
                    ));
                }
                if hpref.ty != TypeId::String {
                    return Err(Diagnostic::error(
                        "NX300",
                        action_prefix.span,
                        format!(
                            "chip_bar(...) requiere String en prefijo de acción (recibido '{}')",
                            hpref.ty.display_name()
                        ),
                    ));
                }
                HirViewItem::ChipBar {
                    title: htitle,
                    chips: hchips,
                    active_idx: Box::new(hactive),
                    action_prefix: Box::new(hpref),
                }
            }
            _ => {
                return Err(Diagnostic::error(
                    "NX300",
                    span,
                    "elemento de vista no soportado",
                ));
            }
        })
    }
}
