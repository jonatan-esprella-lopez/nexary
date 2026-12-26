#![forbid(unsafe_code)]

//! `nex-sema`: AST -> HIR tipado con `SymbolId`, `TypeId`, `EffectSet` y validación
//! de capacidades (`NX500`), tipos (`NX300`) y destinos (`NX600`).

use nex_syntax::{
    BinaryOp, Block, Diagnostic, Expr, ExprKind, FnDecl, Program, Span, Stmt, StmtKind, UnaryOp,
    ViewDecl, ViewItemKind,
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeSet, HashMap};

pub const KNOWN_TARGETS: &[&str] = &[
    "windows",
    "linux",
    "android",
    "macos",
    "ios",
    "ipados",
    "x86_64-pc-windows-msvc",
    "x86_64-unknown-linux-gnu",
    "aarch64-linux-android",
    "aarch64-apple-darwin",
    "aarch64-apple-ios",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct SymbolId(pub u32);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct FnId(pub u32);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum TypeId {
    I64,
    Bool,
    String,
    Unit,
}

impl TypeId {
    pub fn is_copy(self) -> bool {
        matches!(self, TypeId::I64 | TypeId::Bool | TypeId::Unit)
    }

    pub fn rust_name(self) -> &'static str {
        match self {
            TypeId::I64 => "i64",
            TypeId::Bool => "bool",
            TypeId::String => "String",
            TypeId::Unit => "()",
        }
    }

    pub fn display_name(self) -> &'static str {
        self.rust_name()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Effect {
    Io,
    Fs,
    Net,
    Ui,
    Clock,
    Random,
    Camera,
    Microphone,
    Location,
}

impl Effect {
    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "io" => Some(Self::Io),
            "fs" | "filesystem" => Some(Self::Fs),
            "net" | "network" => Some(Self::Net),
            "ui" => Some(Self::Ui),
            "clock" => Some(Self::Clock),
            "random" => Some(Self::Random),
            "camera" => Some(Self::Camera),
            "microphone" => Some(Self::Microphone),
            "location" => Some(Self::Location),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Io => "io",
            Self::Fs => "fs",
            Self::Net => "net",
            Self::Ui => "ui",
            Self::Clock => "clock",
            Self::Random => "random",
            Self::Camera => "camera",
            Self::Microphone => "microphone",
            Self::Location => "location",
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct EffectSet {
    pub effects: BTreeSet<Effect>,
}

impl EffectSet {
    pub fn insert(&mut self, eff: Effect) {
        self.effects.insert(eff);
    }

    pub fn union_with(&mut self, other: &EffectSet) {
        for eff in &other.effects {
            self.effects.insert(*eff);
        }
    }
}

/// Compile-time capability & target policy (deny-by-default for restricted effects).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompilePolicy {
    pub allowed_capabilities: BTreeSet<Effect>,
    pub target: Option<String>,
    pub allowed_targets: Option<BTreeSet<String>>,
}

impl Default for CompilePolicy {
    fn default() -> Self {
        let mut allowed_capabilities = BTreeSet::new();
        // Console I/O (`print`) and declarative UI (`view`) are allowed by default in standalone scripts;
        // sensitive capabilities (fs, net, camera, microphone, location) are deny-by-default.
        allowed_capabilities.insert(Effect::Io);
        allowed_capabilities.insert(Effect::Ui);
        Self {
            allowed_capabilities,
            target: None,
            allowed_targets: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HirView {
    pub name: String,
    pub items: Vec<HirViewItem>,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum HirViewItem {
    Heading(HirExpr),
    Text(HirExpr),
    Button {
        label: HirExpr,
        action_id: HirExpr,
    },
    Input {
        label: HirExpr,
        placeholder: HirExpr,
        input_id: HirExpr,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SymbolInfo {
    pub id: SymbolId,
    pub name: String,
    pub ty: TypeId,
    pub mutable: bool,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HirProgram {
    pub declared_capabilities: BTreeSet<Effect>,
    pub inferred_effects: EffectSet,
    pub symbols: Vec<SymbolInfo>,
    pub functions: Vec<HirFn>,
    pub views: Vec<HirView>,
    pub main_stmts: Vec<HirStmt>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HirFn {
    pub id: FnId,
    pub name: String,
    pub params: Vec<(SymbolId, TypeId)>,
    pub return_type: TypeId,
    pub effects: EffectSet,
    pub body: Vec<HirStmt>,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HirStmt {
    pub kind: HirStmtKind,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum HirStmtKind {
    Let {
        symbol: SymbolId,
        mutable: bool,
        ty: TypeId,
        expr: HirExpr,
    },
    Assign {
        symbol: SymbolId,
        expr: HirExpr,
    },
    Print(HirExpr),
    If {
        cond: HirExpr,
        then_stmts: Vec<HirStmt>,
        else_stmts: Vec<HirStmt>,
    },
    While {
        cond: HirExpr,
        body: Vec<HirStmt>,
    },
    Return(Option<HirExpr>),
    Expr(HirExpr),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HirExpr {
    pub kind: HirExprKind,
    pub ty: TypeId,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum HirExprKind {
    IntLit(i64),
    BoolLit(bool),
    StringLit(String),
    Var(SymbolId),
    Unary {
        op: UnaryOp,
        operand: Box<HirExpr>,
    },
    Binary {
        op: BinaryOp,
        left: Box<HirExpr>,
        right: Box<HirExpr>,
    },
    Call {
        callee: FnId,
        args: Vec<HirExpr>,
    },
}

#[derive(Debug, Clone)]
struct FnSig {
    id: FnId,
    params: Vec<TypeId>,
    return_type: TypeId,
    effects: EffectSet,
}

pub fn analyze(program: &Program) -> Result<HirProgram, Diagnostic> {
    analyze_with_policy(program, &CompilePolicy::default())
}

pub fn analyze_with_policy(
    program: &Program,
    policy: &CompilePolicy,
) -> Result<HirProgram, Diagnostic> {
    // 1. Validate target (NX600)
    if let Some(target) = &policy.target {
        if !KNOWN_TARGETS.contains(&target.as_str()) {
            return Err(Diagnostic::error(
                "NX600",
                Span::zero(),
                format!("destino incompatible o desconocido: '{target}'"),
            ));
        }
        if let Some(allowed) = &policy.allowed_targets {
            if !allowed.contains(target) {
                return Err(Diagnostic::error(
                    "NX600",
                    Span::zero(),
                    format!("destino '{target}' no declarado en manifiesto"),
                ));
            }
        }
    }

    // 2. Validate declared capabilities against policy (NX500)
    let mut declared_capabilities = BTreeSet::new();
    for cap in &program.capabilities {
        let Some(eff) = Effect::from_name(&cap.name) else {
            return Err(Diagnostic::error(
                "NX500",
                cap.span,
                format!("capacidad desconocida: '{}'", cap.name),
            ));
        };
        if !policy.allowed_capabilities.contains(&eff) {
            return Err(Diagnostic::error(
                "NX500",
                cap.span,
                format!(
                    "capacidad '{}' denegada por política de manifiesto (deny-by-default)",
                    eff.as_str()
                ),
            )
            .with_help("declara y autoriza esta capacidad en manifest.json"));
        }
        declared_capabilities.insert(eff);
    }

    let mut ctx = SemaCtx {
        symbols: Vec::new(),
        fn_sigs: HashMap::new(),
        scopes: vec![HashMap::new()],
        policy,
        inferred_effects: EffectSet::default(),
    };

    // 3. Pre-register function signatures
    for (idx, f) in program.functions.iter().enumerate() {
        if ctx.fn_sigs.contains_key(&f.name) {
            return Err(Diagnostic::error(
                "NX300",
                f.span,
                format!("función duplicada: '{}'", f.name),
            ));
        }
        let mut params = Vec::with_capacity(f.params.len());
        for p in &f.params {
            params.push(resolve_type(&p.ty.name, p.ty.span)?);
        }
        let return_type = match &f.return_type {
            Some(t) => resolve_type(&t.name, t.span)?,
            None => TypeId::Unit,
        };
        let mut effects = EffectSet::default();
        for eff_name in &f.effects {
            let Some(eff) = Effect::from_name(eff_name) else {
                return Err(Diagnostic::error(
                    "NX500",
                    f.span,
                    format!("efecto desconocido en '{}': '{}'", f.name, eff_name),
                ));
            };
            if !policy.allowed_capabilities.contains(&eff) {
                return Err(Diagnostic::error(
                    "NX500",
                    f.span,
                    format!(
                        "función '{}' declara efecto '{}' no concedido por el manifiesto",
                        f.name,
                        eff.as_str()
                    ),
                ));
            }
            effects.insert(eff);
        }
        ctx.fn_sigs.insert(
            f.name.clone(),
            FnSig {
                id: FnId(idx as u32),
                params,
                return_type,
                effects,
            },
        );
    }

    // 4. Analyze function bodies
    let mut hir_functions = Vec::with_capacity(program.functions.len());
    for f in &program.functions {
        hir_functions.push(ctx.analyze_fn(f)?);
    }

    // 4b. Analyze declarative UI views (FR-03: render must be pure, no I/O/net/fs effects!)
    let mut hir_views = Vec::with_capacity(program.views.len());
    for v in &program.views {
        hir_views.push(ctx.analyze_view(v)?);
    }

    // 5. Analyze top-level statements
    let mut main_stmts = Vec::with_capacity(program.statements.len());
    for stmt in &program.statements {
        main_stmts.push(ctx.analyze_stmt(stmt, None)?);
    }

    // 6. Verify all inferred effects against policy (NX500)
    for eff in &ctx.inferred_effects.effects {
        if !policy.allowed_capabilities.contains(eff) {
            return Err(Diagnostic::error(
                "NX500",
                Span::zero(),
                format!(
                    "efecto inferido '{}' no autorizado por el manifiesto",
                    eff.as_str()
                ),
            ));
        }
    }

    Ok(HirProgram {
        declared_capabilities,
        inferred_effects: ctx.inferred_effects,
        symbols: ctx.symbols,
        functions: hir_functions,
        views: hir_views,
        main_stmts,
    })
}

fn resolve_type(name: &str, span: Span) -> Result<TypeId, Diagnostic> {
    match name {
        "i64" | "Int" => Ok(TypeId::I64),
        "bool" | "Bool" => Ok(TypeId::Bool),
        "String" => Ok(TypeId::String),
        "Unit" => Ok(TypeId::Unit),
        _ => Err(Diagnostic::error(
            "NX300",
            span,
            format!("tipo desconocido: '{name}'"),
        )),
    }
}

struct SemaCtx<'a> {
    symbols: Vec<SymbolInfo>,
    fn_sigs: HashMap<String, FnSig>,
    scopes: Vec<HashMap<String, SymbolId>>,
    policy: &'a CompilePolicy,
    inferred_effects: EffectSet,
}

impl<'a> SemaCtx<'a> {
    fn push_scope(&mut self) {
        self.scopes.push(HashMap::new());
    }

    fn pop_scope(&mut self) {
        self.scopes.pop();
    }

    fn define_symbol(
        &mut self,
        name: String,
        ty: TypeId,
        mutable: bool,
        span: Span,
    ) -> Result<SymbolId, Diagnostic> {
        // RFC-001: no shadowing in the same scope (or top-level duplicate)
        if let Some(current) = self.scopes.last() {
            if current.contains_key(&name) {
                return Err(Diagnostic::error(
                    "NX300",
                    span,
                    format!("nombre duplicado: '{name}'"),
                ));
            }
        }
        let id = SymbolId(self.symbols.len() as u32);
        self.symbols.push(SymbolInfo {
            id,
            name: name.clone(),
            ty,
            mutable,
            span,
        });
        if let Some(current) = self.scopes.last_mut() {
            current.insert(name, id);
        }
        Ok(id)
    }

    fn lookup_symbol(&self, name: &str) -> Option<&SymbolInfo> {
        for scope in self.scopes.iter().rev() {
            if let Some(id) = scope.get(name) {
                return self.symbols.get(id.0 as usize);
            }
        }
        None
    }

    fn analyze_fn(&mut self, f: &FnDecl) -> Result<HirFn, Diagnostic> {
        let sig = self
            .fn_sigs
            .get(&f.name)
            .cloned()
            .ok_or_else(|| Diagnostic::error("NX300", f.span, "función no registrada"))?;
        self.push_scope();
        let mut params = Vec::with_capacity(f.params.len());
        for (p, &pty) in f.params.iter().zip(sig.params.iter()) {
            let sid = self.define_symbol(p.name.clone(), pty, false, p.span)?;
            params.push((sid, pty));
        }

        let mut body = Vec::with_capacity(f.body.statements.len());
        let mut has_return = false;
        for stmt in &f.body.statements {
            if matches!(stmt.kind, StmtKind::Return(_)) {
                has_return = true;
            }
            body.push(self.analyze_stmt(stmt, Some(sig.return_type))?);
        }
        self.pop_scope();

        if sig.return_type != TypeId::Unit && !has_return {
            return Err(Diagnostic::error(
                "NX300",
                f.span,
                format!(
                    "función '{}' debe retornar '{}'",
                    f.name,
                    sig.return_type.display_name()
                ),
            ));
        }

        self.inferred_effects.union_with(&sig.effects);
        Ok(HirFn {
            id: sig.id,
            name: f.name.clone(),
            params,
            return_type: sig.return_type,
            effects: sig.effects,
            body,
            span: f.span,
        })
    }

    fn analyze_view(&mut self, v: &ViewDecl) -> Result<HirView, Diagnostic> {
        self.inferred_effects.insert(Effect::Ui);
        let mut items = Vec::with_capacity(v.items.len());
        for item in &v.items {
            let hir_item = match &item.kind {
                ViewItemKind::Heading(e) => {
                    let he = self.analyze_pure_view_string(e)?;
                    HirViewItem::Heading(he)
                }
                ViewItemKind::Text(e) => {
                    let he = self.analyze_pure_view_string(e)?;
                    HirViewItem::Text(he)
                }
                ViewItemKind::Button { label, action_id } => {
                    let hl = self.analyze_pure_view_string(label)?;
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
            };
            items.push(hir_item);
        }
        Ok(HirView {
            name: v.name.clone(),
            items,
            span: v.span,
        })
    }

    fn analyze_pure_view_string(&mut self, expr: &Expr) -> Result<HirExpr, Diagnostic> {
        let he = self.analyze_expr(expr)?;
        // FR-03: render expressions must not call any function with impure side effects!
        if let Some(impure) = self.find_impure_effect(&he) {
            return Err(Diagnostic::error(
                "NX500",
                expr.span,
                format!(
                    "efecto impuro '{}' no permitido dentro de 'view' (FR-03: render determinista)",
                    impure.as_str()
                ),
            ));
        }
        if he.ty != TypeId::String {
            return Err(Diagnostic::error(
                "NX300",
                expr.span,
                format!(
                    "los argumentos de vista requieren String, se encontró '{}'",
                    he.ty.display_name()
                ),
            ));
        }
        Ok(he)
    }

    fn find_impure_effect(&self, expr: &HirExpr) -> Option<Effect> {
        match &expr.kind {
            HirExprKind::Unary { operand, .. } => self.find_impure_effect(operand),
            HirExprKind::Binary { left, right, .. } => self
                .find_impure_effect(left)
                .or_else(|| self.find_impure_effect(right)),
            HirExprKind::Call { callee, args } => {
                for sig in self.fn_sigs.values() {
                    if sig.id == *callee {
                        if let Some(&eff) = sig.effects.effects.iter().find(|&&e| e != Effect::Ui) {
                            return Some(eff);
                        }
                    }
                }
                for a in args {
                    if let Some(eff) = self.find_impure_effect(a) {
                        return Some(eff);
                    }
                }
                None
            }
            _ => None,
        }
    }

    fn analyze_block(
        &mut self,
        block: &Block,
        expected_ret: Option<TypeId>,
    ) -> Result<Vec<HirStmt>, Diagnostic> {
        self.push_scope();
        let mut out = Vec::with_capacity(block.statements.len());
        for stmt in &block.statements {
            out.push(self.analyze_stmt(stmt, expected_ret)?);
        }
        self.pop_scope();
        Ok(out)
    }

    fn analyze_stmt(
        &mut self,
        stmt: &Stmt,
        expected_ret: Option<TypeId>,
    ) -> Result<HirStmt, Diagnostic> {
        let kind = match &stmt.kind {
            StmtKind::Let {
                mutable,
                name,
                ty,
                expr,
            } => {
                let hir_expr = self.analyze_expr(expr)?;
                let declared_ty = match ty {
                    Some(t) => {
                        let resolved = resolve_type(&t.name, t.span)?;
                        if resolved != hir_expr.ty {
                            return Err(Diagnostic::error(
                                "NX300",
                                expr.span,
                                format!(
                                    "tipo incompatible en 'let {name}': se esperaba '{}', se encontró '{}'",
                                    resolved.display_name(),
                                    hir_expr.ty.display_name()
                                ),
                            ));
                        }
                        resolved
                    }
                    None => hir_expr.ty,
                };
                if declared_ty == TypeId::Unit {
                    return Err(Diagnostic::error(
                        "NX300",
                        stmt.span,
                        "no se puede enlazar valor de tipo Unit",
                    ));
                }
                let sid = self.define_symbol(name.clone(), declared_ty, *mutable, stmt.span)?;
                HirStmtKind::Let {
                    symbol: sid,
                    mutable: *mutable,
                    ty: declared_ty,
                    expr: hir_expr,
                }
            }
            StmtKind::Assign { name, expr } => {
                let info = self.lookup_symbol(name).cloned().ok_or_else(|| {
                    Diagnostic::error("NX300", stmt.span, format!("nombre no definido: '{name}'"))
                })?;
                let hir_expr = self.analyze_expr(expr)?;
                if info.ty != hir_expr.ty {
                    return Err(Diagnostic::error(
                        "NX300",
                        expr.span,
                        format!(
                            "tipo incompatible en asignación a '{name}': se esperaba '{}', se encontró '{}'",
                            info.ty.display_name(),
                            hir_expr.ty.display_name()
                        ),
                    ));
                }
                HirStmtKind::Assign {
                    symbol: info.id,
                    expr: hir_expr,
                }
            }
            StmtKind::Print(expr) => {
                let hir_expr = self.analyze_expr(expr)?;
                if hir_expr.ty == TypeId::Unit {
                    return Err(Diagnostic::error(
                        "NX300",
                        expr.span,
                        "print no acepta valor de tipo Unit",
                    ));
                }
                if !self.policy.allowed_capabilities.contains(&Effect::Io) {
                    return Err(Diagnostic::error(
                        "NX500",
                        stmt.span,
                        "print requiere capacidad 'io' autorizada",
                    ));
                }
                self.inferred_effects.insert(Effect::Io);
                HirStmtKind::Print(hir_expr)
            }
            StmtKind::If {
                cond,
                then_block,
                else_block,
            } => {
                let hir_cond = self.analyze_expr(cond)?;
                if hir_cond.ty != TypeId::Bool {
                    return Err(Diagnostic::error(
                        "NX300",
                        cond.span,
                        "la condición de 'if' debe ser bool",
                    ));
                }
                let then_stmts = self.analyze_block(then_block, expected_ret)?;
                let else_stmts = match else_block {
                    Some(eb) => self.analyze_block(eb, expected_ret)?,
                    None => Vec::new(),
                };
                HirStmtKind::If {
                    cond: hir_cond,
                    then_stmts,
                    else_stmts,
                }
            }
            StmtKind::While { cond, body } => {
                let hir_cond = self.analyze_expr(cond)?;
                if hir_cond.ty != TypeId::Bool {
                    return Err(Diagnostic::error(
                        "NX300",
                        cond.span,
                        "la condición de 'while' debe ser bool",
                    ));
                }
                let body_stmts = self.analyze_block(body, expected_ret)?;
                HirStmtKind::While {
                    cond: hir_cond,
                    body: body_stmts,
                }
            }
            StmtKind::Return(opt_expr) => {
                let Some(ret_ty) = expected_ret else {
                    return Err(Diagnostic::error(
                        "NX300",
                        stmt.span,
                        "'return' solo es válido dentro de una función",
                    ));
                };
                match opt_expr {
                    Some(e) => {
                        let he = self.analyze_expr(e)?;
                        if he.ty != ret_ty {
                            return Err(Diagnostic::error(
                                "NX300",
                                e.span,
                                format!(
                                    "tipo de retorno incompatible: se esperaba '{}', se encontró '{}'",
                                    ret_ty.display_name(),
                                    he.ty.display_name()
                                ),
                            ));
                        }
                        HirStmtKind::Return(Some(he))
                    }
                    None => {
                        if ret_ty != TypeId::Unit {
                            return Err(Diagnostic::error(
                                "NX300",
                                stmt.span,
                                format!("se esperaba valor de retorno '{}'", ret_ty.display_name()),
                            ));
                        }
                        HirStmtKind::Return(None)
                    }
                }
            }
            StmtKind::Expr(expr) => HirStmtKind::Expr(self.analyze_expr(expr)?),
        };

        Ok(HirStmt {
            kind,
            span: stmt.span,
        })
    }

    fn analyze_expr(&mut self, expr: &Expr) -> Result<HirExpr, Diagnostic> {
        let (kind, ty) = match &expr.kind {
            ExprKind::IntLit(raw) => {
                if raw.len() > 19 {
                    return Err(Diagnostic::error(
                        "NX300",
                        expr.span,
                        "literal i64 fuera de rango",
                    ));
                }
                let val: i64 = raw.parse().map_err(|_| {
                    Diagnostic::error("NX300", expr.span, "literal i64 fuera de rango")
                })?;
                (HirExprKind::IntLit(val), TypeId::I64)
            }
            ExprKind::BoolLit(b) => (HirExprKind::BoolLit(*b), TypeId::Bool),
            ExprKind::StringLit(s) => (HirExprKind::StringLit(s.clone()), TypeId::String),
            ExprKind::Ident(name) => {
                let info = self.lookup_symbol(name).ok_or_else(|| {
                    Diagnostic::error("NX300", expr.span, format!("nombre no definido: '{name}'"))
                })?;
                (HirExprKind::Var(info.id), info.ty)
            }
            ExprKind::Unary { op, operand } => {
                let ho = self.analyze_expr(operand)?;
                match op {
                    UnaryOp::Neg => {
                        if ho.ty != TypeId::I64 {
                            return Err(Diagnostic::error(
                                "NX300",
                                expr.span,
                                "negación requiere i64",
                            ));
                        }
                        (
                            HirExprKind::Unary {
                                op: *op,
                                operand: Box::new(ho),
                            },
                            TypeId::I64,
                        )
                    }
                    UnaryOp::Not => {
                        if ho.ty != TypeId::Bool {
                            return Err(Diagnostic::error(
                                "NX300",
                                expr.span,
                                "operador '!' requiere bool",
                            ));
                        }
                        (
                            HirExprKind::Unary {
                                op: *op,
                                operand: Box::new(ho),
                            },
                            TypeId::Bool,
                        )
                    }
                }
            }
            ExprKind::Binary { op, left, right } => {
                let hl = self.analyze_expr(left)?;
                let hr = self.analyze_expr(right)?;
                let out_ty = match op {
                    BinaryOp::Add
                    | BinaryOp::Sub
                    | BinaryOp::Mul
                    | BinaryOp::Div
                    | BinaryOp::Rem => {
                        if hl.ty != TypeId::I64 || hr.ty != TypeId::I64 {
                            return Err(Diagnostic::error(
                                "NX300",
                                expr.span,
                                "operador aritmético requiere i64",
                            ));
                        }
                        TypeId::I64
                    }
                    BinaryOp::Lt | BinaryOp::Le | BinaryOp::Gt | BinaryOp::Ge => {
                        if hl.ty != TypeId::I64 || hr.ty != TypeId::I64 {
                            return Err(Diagnostic::error(
                                "NX300",
                                expr.span,
                                "comparación ordenada requiere i64",
                            ));
                        }
                        TypeId::Bool
                    }
                    BinaryOp::Eq | BinaryOp::Ne => {
                        if hl.ty != hr.ty {
                            return Err(Diagnostic::error(
                                "NX300",
                                expr.span,
                                "igualdad requiere operandos del mismo tipo",
                            ));
                        }
                        TypeId::Bool
                    }
                    BinaryOp::And | BinaryOp::Or => {
                        if hl.ty != TypeId::Bool || hr.ty != TypeId::Bool {
                            return Err(Diagnostic::error(
                                "NX300",
                                expr.span,
                                "operador lógico requiere bool",
                            ));
                        }
                        TypeId::Bool
                    }
                };
                (
                    HirExprKind::Binary {
                        op: *op,
                        left: Box::new(hl),
                        right: Box::new(hr),
                    },
                    out_ty,
                )
            }
            ExprKind::Call { callee, args } => {
                let sig = self.fn_sigs.get(callee).cloned().ok_or_else(|| {
                    Diagnostic::error(
                        "NX300",
                        expr.span,
                        format!("función no definida: '{callee}'"),
                    )
                })?;
                if args.len() != sig.params.len() {
                    return Err(Diagnostic::error(
                        "NX300",
                        expr.span,
                        format!(
                            "función '{}' espera {} argumentos, se recibieron {}",
                            callee,
                            sig.params.len(),
                            args.len()
                        ),
                    ));
                }
                let mut hir_args = Vec::with_capacity(args.len());
                for (arg, &expected) in args.iter().zip(sig.params.iter()) {
                    let ha = self.analyze_expr(arg)?;
                    if ha.ty != expected {
                        return Err(Diagnostic::error(
                            "NX300",
                            arg.span,
                            format!(
                                "argumento incompatible para '{}': se esperaba '{}', se encontró '{}'",
                                callee,
                                expected.display_name(),
                                ha.ty.display_name()
                            ),
                        ));
                    }
                    hir_args.push(ha);
                }
                self.inferred_effects.union_with(&sig.effects);
                (
                    HirExprKind::Call {
                        callee: sig.id,
                        args: hir_args,
                    },
                    sig.return_type,
                )
            }
        };

        Ok(HirExpr {
            kind,
            ty,
            span: expr.span,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nex_syntax::parse;

    #[test]
    fn rejects_type_mismatch_and_undefined() {
        let p = parse("print(true + 1);").expect("parse");
        assert_eq!(analyze(&p).expect_err("type err").code, "NX300");

        let p2 = parse("print(missing);").expect("parse");
        assert_eq!(analyze(&p2).expect_err("undef").code, "NX300");
    }

    #[test]
    fn enforces_deny_by_default_capabilities() {
        let p = parse("capability camera; print(1);").expect("parse");
        let err = analyze(&p).expect_err("camera denied by default");
        assert_eq!(err.code, "NX500");

        let mut policy = CompilePolicy::default();
        policy.allowed_capabilities.insert(Effect::Camera);
        assert!(analyze_with_policy(&p, &policy).is_ok());
    }

    #[test]
    fn enforces_target_validation() {
        let p = parse("print(1);").expect("parse");
        let policy = CompilePolicy {
            target: Some("mars-os".to_string()),
            ..Default::default()
        };
        assert_eq!(
            analyze_with_policy(&p, &policy)
                .expect_err("bad target")
                .code,
            "NX600"
        );
    }
}
