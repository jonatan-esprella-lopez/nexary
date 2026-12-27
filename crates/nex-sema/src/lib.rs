#![forbid(unsafe_code)]

//! `nex-sema`: AST -> HIR tipado con `SymbolId`, `TypeId`, `EffectSet` y validación
//! de capacidades (`NX500`), tipos (`NX300`) y destinos (`NX600`).

use nex_syntax::{
    AppDecl, BinaryOp, Block, Diagnostic, Expr, ExprKind, FnDecl, Pattern, Program, Span, Stmt,
    StmtKind, TypeRef, UnaryOp, ViewDecl, ViewItem, ViewItemKind,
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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct StructId(pub u32);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct EnumId(pub u32);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum TypeId {
    I64,
    F64,
    Bool,
    String,
    OptionI64,
    ResultI64,
    ListI64,
    ListString,
    MapStringI64,
    Struct(StructId),
    Enum(EnumId),
    Unit,
}

impl TypeId {
    pub fn is_copy(self) -> bool {
        matches!(
            self,
            TypeId::I64
                | TypeId::F64
                | TypeId::Bool
                | TypeId::OptionI64
                | TypeId::Enum(_)
                | TypeId::Unit
        )
    }

    pub fn rust_name(self) -> String {
        match self {
            TypeId::I64 => "i64".to_string(),
            TypeId::F64 => "f64".to_string(),
            TypeId::Bool => "bool".to_string(),
            TypeId::String => "String".to_string(),
            TypeId::OptionI64 => "Option<i64>".to_string(),
            TypeId::ResultI64 => "Result<i64, String>".to_string(),
            TypeId::ListI64 => "Vec<i64>".to_string(),
            TypeId::ListString => "Vec<String>".to_string(),
            TypeId::MapStringI64 => "std::collections::BTreeMap<String, i64>".to_string(),
            TypeId::Struct(sid) => format!("NexStruct{}", sid.0),
            TypeId::Enum(eid) => format!("NexEnum{}", eid.0),
            TypeId::Unit => "()".to_string(),
        }
    }

    pub fn display_name(self) -> &'static str {
        match self {
            TypeId::I64 => "i64",
            TypeId::F64 => "f64",
            TypeId::Bool => "bool",
            TypeId::String => "String",
            TypeId::OptionI64 => "Option<i64>",
            TypeId::ResultI64 => "Result<i64, String>",
            TypeId::ListI64 => "List<i64>",
            TypeId::ListString => "List<String>",
            TypeId::MapStringI64 => "Map<String, i64>",
            TypeId::Struct(_) => "struct",
            TypeId::Enum(_) => "enum",
            TypeId::Unit => "()",
        }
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
    If {
        cond: HirExpr,
        then_items: Vec<HirViewItem>,
        else_items: Vec<HirViewItem>,
    },
    For {
        var: SymbolId,
        var_ty: TypeId,
        iter: HirExpr,
        items: Vec<HirViewItem>,
    },
    Row(Vec<HirViewItem>),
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
pub struct HirEnumVariant {
    pub name: String,
    pub payload: Option<TypeId>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HirEnum {
    pub id: EnumId,
    pub name: String,
    pub variants: Vec<HirEnumVariant>,
    pub span: Span,
}

impl HirEnum {
    pub fn is_unit_only(&self) -> bool {
        self.variants.iter().all(|v| v.payload.is_none())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HirStruct {
    pub id: StructId,
    pub name: String,
    pub fields: Vec<(String, TypeId)>,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HirAppState {
    pub symbol: SymbolId,
    pub name: String,
    pub ty: TypeId,
    pub init: HirExpr,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HirAppHandler {
    pub action_id: String,
    pub body: Vec<HirStmt>,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HirApp {
    pub name: String,
    pub states: Vec<HirAppState>,
    pub handlers: Vec<HirAppHandler>,
    pub view_items: Vec<HirViewItem>,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HirTest {
    pub name: String,
    pub body: Vec<HirStmt>,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HirProgram {
    pub declared_capabilities: BTreeSet<Effect>,
    pub inferred_effects: EffectSet,
    pub symbols: Vec<SymbolInfo>,
    pub structs: Vec<HirStruct>,
    pub enums: Vec<HirEnum>,
    pub functions: Vec<HirFn>,
    pub views: Vec<HirView>,
    pub apps: Vec<HirApp>,
    pub tests: Vec<HirTest>,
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
    IndexAssign {
        symbol: SymbolId,
        target_ty: TypeId,
        index: HirExpr,
        expr: HirExpr,
    },
    Print(HirExpr),
    Assert(HirExpr),
    AssertEq {
        left: HirExpr,
        right: HirExpr,
    },
    If {
        cond: HirExpr,
        then_stmts: Vec<HirStmt>,
        else_stmts: Vec<HirStmt>,
    },
    While {
        cond: HirExpr,
        body: Vec<HirStmt>,
    },
    For {
        var: SymbolId,
        var_ty: TypeId,
        iter: HirExpr,
        body: Vec<HirStmt>,
    },
    Break,
    Continue,
    Match {
        scrutinee: HirExpr,
        arms: Vec<HirMatchArm>,
    },
    Return(Option<HirExpr>),
    Expr(HirExpr),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HirMatchArm {
    pub pattern: HirPattern,
    pub body: Vec<HirStmt>,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum HirPattern {
    Some(SymbolId),
    None,
    Ok(SymbolId),
    Err(SymbolId),
    Bool(bool),
    EnumVariant {
        enum_id: EnumId,
        variant_idx: u32,
        bind: Option<SymbolId>,
    },
    Wildcard,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HirExpr {
    pub kind: HirExprKind,
    pub ty: TypeId,
    pub span: Span,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum BuiltinOp {
    Abs,
    Min,
    Max,
    Contains,
    Trim,
    ToUpper,
    ToLower,
    Split,
    Join,
    Replace,
    Append,
    InputValue,
    ClearInput,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum HirExprKind {
    IntLit(i64),
    /// IEEE-754 binary64 bit representation (`f64::to_bits`), preserving exact bit-level equality.
    FloatLit(u64),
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
    Builtin {
        op: BuiltinOp,
        args: Vec<HirExpr>,
    },
    Some(Box<HirExpr>),
    NoneLit,
    Ok(Box<HirExpr>),
    Err(Box<HirExpr>),
    ListLit(Vec<HirExpr>),
    MapLit(Vec<(HirExpr, HirExpr)>),
    Index {
        target: Box<HirExpr>,
        index: Box<HirExpr>,
    },
    Len(Box<HirExpr>),
    ToString(Box<HirExpr>),
    DbPut {
        key: Box<HirExpr>,
        value: Box<HirExpr>,
    },
    DbGet(Box<HirExpr>),
    HttpStatus(Box<HirExpr>),
    StructInit {
        struct_id: StructId,
        fields: Vec<(String, HirExpr)>,
    },
    FieldAccess {
        target: Box<HirExpr>,
        struct_id: StructId,
        field: String,
    },
    EnumVariant {
        enum_id: EnumId,
        variant_idx: u32,
        payload: Option<Box<HirExpr>>,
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
        structs: Vec::new(),
        struct_names: HashMap::new(),
        enums: Vec::new(),
        enum_names: HashMap::new(),
        fn_sigs: HashMap::new(),
        method_sigs: HashMap::new(),
        scopes: vec![HashMap::new()],
        loop_depth: 0,
        in_app_handler: false,
        in_app_view: false,
        policy,
        inferred_effects: EffectSet::default(),
    };

    // 2a. Pre-register enum names and struct names first so payloads & fields can reference both
    for (idx, en) in program.enums.iter().enumerate() {
        if ctx.enum_names.contains_key(&en.name) {
            return Err(Diagnostic::error(
                "NX300",
                en.span,
                format!("enum duplicado: '{}'", en.name),
            ));
        }
        if en.variants.is_empty() {
            return Err(Diagnostic::error(
                "NX300",
                en.span,
                format!("enum '{}' debe declarar al menos una variante", en.name),
            ));
        }
        let id = EnumId(idx as u32);
        ctx.enum_names.insert(en.name.clone(), id);
    }

    // 2b. Pre-register struct names
    for (idx, st) in program.structs.iter().enumerate() {
        if ctx.struct_names.contains_key(&st.name) || ctx.enum_names.contains_key(&st.name) {
            return Err(Diagnostic::error(
                "NX300",
                st.span,
                format!("tipo duplicado: '{}'", st.name),
            ));
        }
        ctx.struct_names
            .insert(st.name.clone(), StructId(idx as u32));
    }

    // 2c. Resolve enum variant payloads
    for (idx, en) in program.enums.iter().enumerate() {
        let mut seen = BTreeSet::new();
        let mut variants = Vec::with_capacity(en.variants.len());
        for v in &en.variants {
            if !seen.insert(v.name.clone()) {
                return Err(Diagnostic::error(
                    "NX300",
                    v.span,
                    format!("variante duplicada '{}' en enum '{}'", v.name, en.name),
                ));
            }
            let payload = match &v.payload {
                Some(pty) => {
                    let resolved = resolve_type_ref(pty, &ctx.struct_names, &ctx.enum_names)?;
                    if resolved == TypeId::Enum(EnumId(idx as u32)) {
                        return Err(Diagnostic::error(
                            "NX300",
                            v.span,
                            format!("enum recursivo directo no permitido en '{}'", en.name),
                        ));
                    }
                    Some(resolved)
                }
                None => None,
            };
            variants.push(HirEnumVariant {
                name: v.name.clone(),
                payload,
            });
        }
        ctx.enums.push(HirEnum {
            id: EnumId(idx as u32),
            name: en.name.clone(),
            variants,
            span: en.span,
        });
    }
    for (idx, st) in program.structs.iter().enumerate() {
        let mut fields = Vec::with_capacity(st.fields.len());
        let mut seen = BTreeSet::new();
        for f in &st.fields {
            if !seen.insert(f.name.clone()) {
                return Err(Diagnostic::error(
                    "NX300",
                    f.span,
                    format!("campo duplicado '{}' en struct '{}'", f.name, st.name),
                ));
            }
            let fty = resolve_type_ref(&f.ty, &ctx.struct_names, &ctx.enum_names)?;
            fields.push((f.name.clone(), fty));
        }
        ctx.structs.push(HirStruct {
            id: StructId(idx as u32),
            name: st.name.clone(),
            fields,
            span: st.span,
        });
    }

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
            params.push(resolve_type_ref(&p.ty, &ctx.struct_names, &ctx.enum_names)?);
        }
        let return_type = match &f.return_type {
            Some(t) => resolve_type_ref(t, &ctx.struct_names, &ctx.enum_names)?,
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

    // 3b. Pre-register impl method signatures for structs & enums
    let mut method_entries: Vec<(TypeId, String, FnSig, &FnDecl)> = Vec::new();
    let mut next_fn_id = program.functions.len() as u32;
    for imp in &program.impls {
        let target_ty = if let Some(&sid) = ctx.struct_names.get(&imp.target_type) {
            TypeId::Struct(sid)
        } else if let Some(&eid) = ctx.enum_names.get(&imp.target_type) {
            TypeId::Enum(eid)
        } else {
            return Err(Diagnostic::error(
                "NX300",
                imp.span,
                format!("tipo desconocido en 'impl {}'", imp.target_type),
            ));
        };
        for m in &imp.methods {
            if ctx.method_sigs.contains_key(&(target_ty, m.name.clone())) {
                return Err(Diagnostic::error(
                    "NX300",
                    m.span,
                    format!("método duplicado '{}::{}'", imp.target_type, m.name),
                ));
            }
            let mut params = Vec::with_capacity(m.params.len());
            for p in &m.params {
                params.push(resolve_type_ref(&p.ty, &ctx.struct_names, &ctx.enum_names)?);
            }
            if params.first().copied() != Some(target_ty)
                || m.params.first().map(|p| p.name.as_str()) != Some("self")
            {
                return Err(Diagnostic::error(
                    "NX300",
                    m.span,
                    format!(
                        "el primer parámetro del método '{}::{}' debe ser 'self'",
                        imp.target_type, m.name
                    ),
                ));
            }
            let return_type = match &m.return_type {
                Some(t) => resolve_type_ref(t, &ctx.struct_names, &ctx.enum_names)?,
                None => TypeId::Unit,
            };
            let mut effects = EffectSet::default();
            for eff_name in &m.effects {
                let Some(eff) = Effect::from_name(eff_name) else {
                    return Err(Diagnostic::error(
                        "NX500",
                        m.span,
                        format!(
                            "efecto desconocido en '{}::{}': '{}'",
                            imp.target_type, m.name, eff_name
                        ),
                    ));
                };
                if !policy.allowed_capabilities.contains(&eff) {
                    return Err(Diagnostic::error(
                        "NX500",
                        m.span,
                        format!(
                            "método '{}::{}' declara efecto '{}' no concedido por el manifiesto",
                            imp.target_type,
                            m.name,
                            eff.as_str()
                        ),
                    ));
                }
                effects.insert(eff);
            }
            let sig = FnSig {
                id: FnId(next_fn_id),
                params,
                return_type,
                effects,
            };
            next_fn_id += 1;
            ctx.method_sigs
                .insert((target_ty, m.name.clone()), sig.clone());
            method_entries.push((
                target_ty,
                format!("{}::{}", imp.target_type, m.name),
                sig,
                m,
            ));
        }
    }

    // 4. Analyze function bodies (and desugared impl methods in exact FnId order)
    let mut hir_functions = Vec::with_capacity(program.functions.len() + method_entries.len());
    for f in &program.functions {
        hir_functions.push(ctx.analyze_fn(f)?);
    }
    for (_tty, full_name, sig, m) in method_entries {
        hir_functions.push(ctx.analyze_fn_with_sig(m, sig, full_name)?);
    }

    // 4b. Analyze declarative UI views (FR-03: render must be pure, no I/O/net/fs effects!)
    let mut hir_views = Vec::with_capacity(program.views.len());
    for v in &program.views {
        hir_views.push(ctx.analyze_view(v)?);
    }

    // 4c. Analyze reactive `app` blocks (state + on handlers + pure view)
    let mut hir_apps = Vec::with_capacity(program.apps.len());
    for a in &program.apps {
        hir_apps.push(ctx.analyze_app(a)?);
    }

    // 4d. Analyze built-in unit test blocks (`test "..." { ... }`)
    let mut hir_tests = Vec::with_capacity(program.tests.len());
    for t in &program.tests {
        let body = ctx.analyze_block(&t.body, None)?;
        hir_tests.push(HirTest {
            name: t.name.clone(),
            body,
            span: t.span,
        });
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
        structs: ctx.structs,
        enums: ctx.enums,
        functions: hir_functions,
        views: hir_views,
        apps: hir_apps,
        tests: hir_tests,
        main_stmts,
    })
}

fn stmts_definitely_return(stmts: &[HirStmt]) -> bool {
    stmts.iter().any(|s| match &s.kind {
        HirStmtKind::Return(_) => true,
        HirStmtKind::If {
            then_stmts,
            else_stmts,
            ..
        } => {
            !else_stmts.is_empty()
                && stmts_definitely_return(then_stmts)
                && stmts_definitely_return(else_stmts)
        }
        HirStmtKind::Match { arms, .. } => {
            !arms.is_empty() && arms.iter().all(|a| stmts_definitely_return(&a.body))
        }
        _ => false,
    })
}

fn resolve_type_ref(
    t: &TypeRef,
    structs: &HashMap<String, StructId>,
    enums: &HashMap<String, EnumId>,
) -> Result<TypeId, Diagnostic> {
    match (t.name.as_str(), t.args.as_slice()) {
        ("i64" | "Int", []) => Ok(TypeId::I64),
        ("f64" | "Float", []) => Ok(TypeId::F64),
        ("bool" | "Bool", []) => Ok(TypeId::Bool),
        ("String", []) => Ok(TypeId::String),
        ("Unit", []) => Ok(TypeId::Unit),
        ("Option", [inner]) => {
            if resolve_type_ref(inner, structs, enums)? == TypeId::I64 {
                Ok(TypeId::OptionI64)
            } else {
                Err(Diagnostic::error(
                    "NX300",
                    t.span,
                    "en v0.1 Option solo soporta Option<i64>",
                ))
            }
        }
        ("Result", [ok_t, err_t]) => {
            if resolve_type_ref(ok_t, structs, enums)? == TypeId::I64
                && resolve_type_ref(err_t, structs, enums)? == TypeId::String
            {
                Ok(TypeId::ResultI64)
            } else {
                Err(Diagnostic::error(
                    "NX300",
                    t.span,
                    "en v0.1 Result solo soporta Result<i64, String>",
                ))
            }
        }
        ("List", [inner]) => match resolve_type_ref(inner, structs, enums)? {
            TypeId::I64 => Ok(TypeId::ListI64),
            TypeId::String => Ok(TypeId::ListString),
            _ => Err(Diagnostic::error(
                "NX300",
                t.span,
                "en v0.1 List soporta List<i64> y List<String>",
            )),
        },
        ("Map", [k_t, v_t]) => {
            if resolve_type_ref(k_t, structs, enums)? == TypeId::String
                && resolve_type_ref(v_t, structs, enums)? == TypeId::I64
            {
                Ok(TypeId::MapStringI64)
            } else {
                Err(Diagnostic::error(
                    "NX300",
                    t.span,
                    "en v0.1 Map soporta Map<String, i64>",
                ))
            }
        }
        (name, []) if structs.contains_key(name) => Ok(TypeId::Struct(structs[name])),
        (name, []) if enums.contains_key(name) => Ok(TypeId::Enum(enums[name])),
        _ => Err(Diagnostic::error(
            "NX300",
            t.span,
            format!(
                "tipo desconocido o argumentos genéricos inválidos: '{}'",
                t.name
            ),
        )),
    }
}

struct SemaCtx<'a> {
    symbols: Vec<SymbolInfo>,
    structs: Vec<HirStruct>,
    struct_names: HashMap<String, StructId>,
    enums: Vec<HirEnum>,
    enum_names: HashMap<String, EnumId>,
    fn_sigs: HashMap<String, FnSig>,
    method_sigs: HashMap<(TypeId, String), FnSig>,
    scopes: Vec<HashMap<String, SymbolId>>,
    loop_depth: usize,
    in_app_handler: bool,
    in_app_view: bool,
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
        self.analyze_fn_with_sig(f, sig, f.name.clone())
    }

    fn analyze_fn_with_sig(
        &mut self,
        f: &FnDecl,
        sig: FnSig,
        display_name: String,
    ) -> Result<HirFn, Diagnostic> {
        self.push_scope();
        let mut params = Vec::with_capacity(f.params.len());
        for (p, &pty) in f.params.iter().zip(sig.params.iter()) {
            let sid = self.define_symbol(p.name.clone(), pty, false, p.span)?;
            params.push((sid, pty));
        }

        let mut body = Vec::with_capacity(f.body.statements.len());
        for stmt in &f.body.statements {
            body.push(self.analyze_stmt(stmt, Some(sig.return_type))?);
        }
        self.pop_scope();

        if sig.return_type != TypeId::Unit && !stmts_definitely_return(&body) {
            return Err(Diagnostic::error(
                "NX300",
                f.span,
                format!(
                    "función '{}' debe retornar '{}'",
                    display_name,
                    sig.return_type.display_name()
                ),
            ));
        }

        self.inferred_effects.union_with(&sig.effects);
        Ok(HirFn {
            id: sig.id,
            name: display_name,
            params,
            return_type: sig.return_type,
            effects: sig.effects,
            body,
            span: f.span,
        })
    }

    fn analyze_view(&mut self, v: &ViewDecl) -> Result<HirView, Diagnostic> {
        self.inferred_effects.insert(Effect::Ui);
        let items = self.analyze_view_items(&v.items)?;
        Ok(HirView {
            name: v.name.clone(),
            items,
            span: v.span,
        })
    }

    fn analyze_app(&mut self, a: &AppDecl) -> Result<HirApp, Diagnostic> {
        self.inferred_effects.insert(Effect::Ui);
        self.push_scope();
        let mut states = Vec::with_capacity(a.states.len());
        for s in &a.states {
            let expected_ty = resolve_type_ref(&s.ty, &self.struct_names, &self.enum_names)?;
            let init = self.analyze_expr(&s.init)?;
            if init.ty != expected_ty {
                self.pop_scope();
                return Err(Diagnostic::error(
                    "NX300",
                    s.init.span,
                    format!(
                        "estado '{}' esperaba '{}', se encontró '{}'",
                        s.name,
                        expected_ty.display_name(),
                        init.ty.display_name()
                    ),
                ));
            }
            let sid = self.define_symbol(s.name.clone(), expected_ty, true, s.span)?;
            states.push(HirAppState {
                symbol: sid,
                name: s.name.clone(),
                ty: expected_ty,
                init,
            });
        }

        let mut handlers = Vec::with_capacity(a.handlers.len());
        self.in_app_handler = true;
        for h in &a.handlers {
            let body = match self.analyze_block(&h.body, None) {
                Ok(b) => b,
                Err(d) => {
                    self.in_app_handler = false;
                    self.pop_scope();
                    return Err(d);
                }
            };
            handlers.push(HirAppHandler {
                action_id: h.action_id.clone(),
                body,
                span: h.span,
            });
        }
        self.in_app_handler = false;

        self.in_app_view = true;
        let view_res = self.analyze_view_items(&a.view_items);
        self.in_app_view = false;
        let view_items = match view_res {
            Ok(v) => v,
            Err(d) => {
                self.pop_scope();
                return Err(d);
            }
        };
        self.pop_scope();

        Ok(HirApp {
            name: a.name.clone(),
            states,
            handlers,
            view_items,
            span: a.span,
        })
    }

    fn analyze_view_items(&mut self, items: &[ViewItem]) -> Result<Vec<HirViewItem>, Diagnostic> {
        let mut out = Vec::with_capacity(items.len());
        for item in items {
            let hir_item = match &item.kind {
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
                        TypeId::ListString | TypeId::MapStringI64 => TypeId::String,
                        other => {
                            return Err(Diagnostic::error(
                                "NX300",
                                iter.span,
                                format!(
                                    "'for ... in' en vista requiere List<i64>, List<String> o Map<String, i64> (recibido '{}')",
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
            };
            out.push(hir_item);
        }
        Ok(out)
    }

    fn analyze_pure_view_bool(&mut self, expr: &Expr) -> Result<HirExpr, Diagnostic> {
        let he = self.analyze_expr(expr)?;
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
        if he.ty != TypeId::Bool {
            return Err(Diagnostic::error(
                "NX300",
                expr.span,
                format!(
                    "la condición de 'if' en vista requiere bool, se encontró '{}'",
                    he.ty.display_name()
                ),
            ));
        }
        Ok(he)
    }

    fn analyze_pure_view_printable(&mut self, expr: &Expr) -> Result<HirExpr, Diagnostic> {
        let he = self.analyze_expr(expr)?;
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
        if he.ty == TypeId::Unit {
            return Err(Diagnostic::error(
                "NX300",
                expr.span,
                "la expresión de vista no puede ser Unit",
            ));
        }
        Ok(he)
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
            HirExprKind::Unary { operand, .. }
            | HirExprKind::Len(operand)
            | HirExprKind::ToString(operand)
            | HirExprKind::Some(operand)
            | HirExprKind::Ok(operand)
            | HirExprKind::Err(operand) => self.find_impure_effect(operand),
            HirExprKind::Binary { left, right, .. }
            | HirExprKind::Index {
                target: left,
                index: right,
            } => self
                .find_impure_effect(left)
                .or_else(|| self.find_impure_effect(right)),
            HirExprKind::FieldAccess { target, .. } => self.find_impure_effect(target),
            HirExprKind::ListLit(elems) => elems.iter().find_map(|e| self.find_impure_effect(e)),
            HirExprKind::MapLit(entries) => entries.iter().find_map(|(k, v)| {
                self.find_impure_effect(k)
                    .or_else(|| self.find_impure_effect(v))
            }),
            HirExprKind::StructInit { fields, .. } => {
                fields.iter().find_map(|(_, e)| self.find_impure_effect(e))
            }
            HirExprKind::EnumVariant { payload, .. } => {
                payload.as_deref().and_then(|p| self.find_impure_effect(p))
            }
            HirExprKind::Builtin { args, .. } => {
                args.iter().find_map(|a| self.find_impure_effect(a))
            }
            HirExprKind::DbPut { .. } | HirExprKind::DbGet(_) => Some(Effect::Fs),
            HirExprKind::HttpStatus(_) => Some(Effect::Net),
            HirExprKind::Call { callee, args } => {
                for sig in self.fn_sigs.values().chain(self.method_sigs.values()) {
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
                let mut hir_expr = self.analyze_expr(expr)?;
                let declared_ty = match ty {
                    Some(t) => {
                        let resolved = resolve_type_ref(t, &self.struct_names, &self.enum_names)?;
                        if resolved == TypeId::ListString
                            && matches!(&hir_expr.kind, HirExprKind::ListLit(v) if v.is_empty())
                        {
                            hir_expr.ty = TypeId::ListString;
                        }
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
            StmtKind::IndexAssign { name, index, expr } => {
                let info = self.lookup_symbol(name).cloned().ok_or_else(|| {
                    Diagnostic::error("NX300", stmt.span, format!("nombre no definido: '{name}'"))
                })?;
                let hi = self.analyze_expr(index)?;
                let hv = self.analyze_expr(expr)?;
                match info.ty {
                    TypeId::MapStringI64 => {
                        if hi.ty != TypeId::String {
                            return Err(Diagnostic::error(
                                "NX300",
                                index.span,
                                "la clave de Map<String, i64> debe ser String",
                            ));
                        }
                        if hv.ty != TypeId::I64 {
                            return Err(Diagnostic::error(
                                "NX300",
                                expr.span,
                                "el valor de Map<String, i64> debe ser i64",
                            ));
                        }
                    }
                    TypeId::ListI64 => {
                        if hi.ty != TypeId::I64 || hv.ty != TypeId::I64 {
                            return Err(Diagnostic::error(
                                "NX300",
                                stmt.span,
                                "la asignación indexada en List<i64> requiere índice y valor i64",
                            ));
                        }
                    }
                    other => {
                        return Err(Diagnostic::error(
                            "NX300",
                            stmt.span,
                            format!(
                                "asignación indexada no soportada en tipo '{}'",
                                other.display_name()
                            ),
                        ));
                    }
                }
                HirStmtKind::IndexAssign {
                    symbol: info.id,
                    target_ty: info.ty,
                    index: hi,
                    expr: hv,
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
            StmtKind::Assert(expr) => {
                let hir_expr = self.analyze_expr(expr)?;
                if hir_expr.ty != TypeId::Bool {
                    return Err(Diagnostic::error(
                        "NX300",
                        expr.span,
                        format!(
                            "assert(...) requiere bool (recibido '{}')",
                            hir_expr.ty.display_name()
                        ),
                    ));
                }
                HirStmtKind::Assert(hir_expr)
            }
            StmtKind::AssertEq { left, right } => {
                let hl = self.analyze_expr(left)?;
                let hr = self.analyze_expr(right)?;
                if hl.ty != hr.ty {
                    return Err(Diagnostic::error(
                        "NX300",
                        stmt.span,
                        format!(
                            "assert_eq requiere operandos del mismo tipo ('{}' vs '{}')",
                            hl.ty.display_name(),
                            hr.ty.display_name()
                        ),
                    ));
                }
                HirStmtKind::AssertEq {
                    left: hl,
                    right: hr,
                }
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
                self.loop_depth += 1;
                let res = self.analyze_block(body, expected_ret);
                self.loop_depth -= 1;
                let body_stmts = res?;
                HirStmtKind::While {
                    cond: hir_cond,
                    body: body_stmts,
                }
            }
            StmtKind::For { var, iter, body } => {
                let hir_iter = self.analyze_expr(iter)?;
                let var_ty = match hir_iter.ty {
                    TypeId::ListI64 => TypeId::I64,
                    TypeId::ListString | TypeId::MapStringI64 => TypeId::String,
                    other => {
                        return Err(Diagnostic::error(
                            "NX300",
                            iter.span,
                            format!(
                                "'for ... in' requiere List<i64>, List<String> o Map<String, i64> (recibido '{}')",
                                other.display_name()
                            ),
                        ));
                    }
                };
                self.push_scope();
                let var_sid = self.define_symbol(var.clone(), var_ty, false, stmt.span)?;
                self.loop_depth += 1;
                let mut body_stmts = Vec::with_capacity(body.statements.len());
                let mut err = None;
                for s in &body.statements {
                    match self.analyze_stmt(s, expected_ret) {
                        Ok(hs) => body_stmts.push(hs),
                        Err(d) => {
                            err = Some(d);
                            break;
                        }
                    }
                }
                self.loop_depth -= 1;
                self.pop_scope();
                if let Some(d) = err {
                    return Err(d);
                }
                HirStmtKind::For {
                    var: var_sid,
                    var_ty,
                    iter: hir_iter,
                    body: body_stmts,
                }
            }
            StmtKind::Break => {
                if self.loop_depth == 0 {
                    return Err(Diagnostic::error(
                        "NX300",
                        stmt.span,
                        "'break' solo es válido dentro de un bucle 'while' o 'for'",
                    ));
                }
                HirStmtKind::Break
            }
            StmtKind::Continue => {
                if self.loop_depth == 0 {
                    return Err(Diagnostic::error(
                        "NX300",
                        stmt.span,
                        "'continue' solo es válido dentro de un bucle 'while' o 'for'",
                    ));
                }
                HirStmtKind::Continue
            }
            StmtKind::Match { scrutinee, arms } => {
                let hs = self.analyze_expr(scrutinee)?;
                if !matches!(
                    hs.ty,
                    TypeId::OptionI64 | TypeId::ResultI64 | TypeId::Bool | TypeId::Enum(_)
                ) {
                    return Err(Diagnostic::error(
                        "NX300",
                        scrutinee.span,
                        format!(
                            "match requiere Option<i64>, Result<i64, String>, bool o enum (recibido '{}')",
                            hs.ty.display_name()
                        ),
                    ));
                }
                let mut seen_some = false;
                let mut seen_none = false;
                let mut seen_ok = false;
                let mut seen_err = false;
                let mut seen_true = false;
                let mut seen_false = false;
                let mut seen_enum_variants: BTreeSet<u32> = BTreeSet::new();
                let mut seen_wild = false;
                let mut hir_arms = Vec::with_capacity(arms.len());

                for arm in arms {
                    self.push_scope();
                    let hpat = match (&hs.ty, &arm.pattern) {
                        (TypeId::OptionI64, Pattern::Some(b)) => {
                            if seen_some {
                                self.pop_scope();
                                return Err(Diagnostic::error(
                                    "NX300",
                                    arm.span,
                                    "rama duplicada 'Some' en match",
                                ));
                            }
                            seen_some = true;
                            let sid =
                                self.define_symbol(b.clone(), TypeId::I64, false, arm.span)?;
                            HirPattern::Some(sid)
                        }
                        (TypeId::OptionI64, Pattern::None) => {
                            if seen_none {
                                self.pop_scope();
                                return Err(Diagnostic::error(
                                    "NX300",
                                    arm.span,
                                    "rama duplicada 'None' en match",
                                ));
                            }
                            seen_none = true;
                            HirPattern::None
                        }
                        (TypeId::ResultI64, Pattern::Ok(b)) => {
                            if seen_ok {
                                self.pop_scope();
                                return Err(Diagnostic::error(
                                    "NX300",
                                    arm.span,
                                    "rama duplicada 'Ok' en match",
                                ));
                            }
                            seen_ok = true;
                            let sid =
                                self.define_symbol(b.clone(), TypeId::I64, false, arm.span)?;
                            HirPattern::Ok(sid)
                        }
                        (TypeId::ResultI64, Pattern::Err(b)) => {
                            if seen_err {
                                self.pop_scope();
                                return Err(Diagnostic::error(
                                    "NX300",
                                    arm.span,
                                    "rama duplicada 'Err' en match",
                                ));
                            }
                            seen_err = true;
                            let sid =
                                self.define_symbol(b.clone(), TypeId::String, false, arm.span)?;
                            HirPattern::Err(sid)
                        }
                        (TypeId::Bool, Pattern::Bool(true)) => {
                            if seen_true {
                                self.pop_scope();
                                return Err(Diagnostic::error(
                                    "NX300",
                                    arm.span,
                                    "rama duplicada 'true' en match",
                                ));
                            }
                            seen_true = true;
                            HirPattern::Bool(true)
                        }
                        (TypeId::Bool, Pattern::Bool(false)) => {
                            if seen_false {
                                self.pop_scope();
                                return Err(Diagnostic::error(
                                    "NX300",
                                    arm.span,
                                    "rama duplicada 'false' en match",
                                ));
                            }
                            seen_false = true;
                            HirPattern::Bool(false)
                        }
                        (
                            TypeId::Enum(eid),
                            Pattern::EnumVariant {
                                enum_name,
                                variant,
                                bind,
                            },
                        ) => {
                            let en_name = self.enums[eid.0 as usize].name.clone();
                            if en_name != *enum_name {
                                self.pop_scope();
                                return Err(Diagnostic::error(
                                    "NX300",
                                    arm.span,
                                    format!(
                                        "patrón '{enum_name}::{variant}' no coincide con enum '{en_name}'"
                                    ),
                                ));
                            }
                            let variant_info = self.enums[eid.0 as usize]
                                .variants
                                .iter()
                                .enumerate()
                                .find(|(_, v)| v.name == *variant)
                                .map(|(i, v)| (i as u32, v.payload));
                            let Some((vidx, expected_payload)) = variant_info else {
                                self.pop_scope();
                                return Err(Diagnostic::error(
                                    "NX300",
                                    arm.span,
                                    format!("variante desconocida '{variant}' en enum '{en_name}'"),
                                ));
                            };
                            if !seen_enum_variants.insert(vidx) {
                                self.pop_scope();
                                return Err(Diagnostic::error(
                                    "NX300",
                                    arm.span,
                                    format!("rama duplicada '{enum_name}::{variant}' en match"),
                                ));
                            }
                            let bound_sid = match (expected_payload, bind) {
                                (Some(pty), Some(bname)) => {
                                    Some(self.define_symbol(bname.clone(), pty, false, arm.span)?)
                                }
                                (None, None) => None,
                                (Some(_), None) => {
                                    self.pop_scope();
                                    return Err(Diagnostic::error(
                                        "NX300",
                                        arm.span,
                                        format!(
                                            "la variante '{enum_name}::{variant}' espera enlace de datos en match"
                                        ),
                                    ));
                                }
                                (None, Some(_)) => {
                                    self.pop_scope();
                                    return Err(Diagnostic::error(
                                        "NX300",
                                        arm.span,
                                        format!(
                                            "la variante unitaria '{enum_name}::{variant}' no acepta enlace de datos"
                                        ),
                                    ));
                                }
                            };
                            HirPattern::EnumVariant {
                                enum_id: *eid,
                                variant_idx: vidx,
                                bind: bound_sid,
                            }
                        }
                        (_, Pattern::Wildcard) => {
                            seen_wild = true;
                            HirPattern::Wildcard
                        }
                        _ => {
                            self.pop_scope();
                            return Err(Diagnostic::error(
                                "NX300",
                                arm.span,
                                format!("patrón incompatible con tipo '{}'", hs.ty.display_name()),
                            ));
                        }
                    };
                    let mut body = Vec::with_capacity(arm.body.statements.len());
                    for s in &arm.body.statements {
                        body.push(self.analyze_stmt(s, expected_ret)?);
                    }
                    self.pop_scope();
                    hir_arms.push(HirMatchArm {
                        pattern: hpat,
                        body,
                        span: arm.span,
                    });
                }

                // Exhaustiveness check (docs/02_lenguaje.md)
                let exhaustive = seen_wild
                    || match hs.ty {
                        TypeId::OptionI64 => seen_some && seen_none,
                        TypeId::ResultI64 => seen_ok && seen_err,
                        TypeId::Bool => seen_true && seen_false,
                        TypeId::Enum(eid) => {
                            seen_enum_variants.len() == self.enums[eid.0 as usize].variants.len()
                        }
                        _ => false,
                    };
                if !exhaustive {
                    return Err(Diagnostic::error(
                        "NX300",
                        stmt.span,
                        format!(
                            "match no exhaustivo sobre '{}' (cubre todas las variantes o añade '_')",
                            hs.ty.display_name()
                        ),
                    ));
                }

                HirStmtKind::Match {
                    scrutinee: hs,
                    arms: hir_arms,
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
            ExprKind::FloatLit(raw) => {
                let val: f64 = raw
                    .parse()
                    .map_err(|_| Diagnostic::error("NX300", expr.span, "literal f64 inválido"))?;
                if !val.is_finite() {
                    return Err(Diagnostic::error(
                        "NX300",
                        expr.span,
                        "literal f64 fuera de rango finito IEEE-754",
                    ));
                }
                (HirExprKind::FloatLit(val.to_bits()), TypeId::F64)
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
                        if !matches!(ho.ty, TypeId::I64 | TypeId::F64) {
                            return Err(Diagnostic::error(
                                "NX300",
                                expr.span,
                                "negación requiere i64 o f64",
                            ));
                        }
                        let ty = ho.ty;
                        (
                            HirExprKind::Unary {
                                op: *op,
                                operand: Box::new(ho),
                            },
                            ty,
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
                    BinaryOp::Add => match (hl.ty, hr.ty) {
                        (TypeId::I64, TypeId::I64) => TypeId::I64,
                        (TypeId::F64, TypeId::F64) => TypeId::F64,
                        (TypeId::String, TypeId::String) => TypeId::String,
                        _ => {
                            return Err(Diagnostic::error(
                                "NX300",
                                expr.span,
                                format!(
                                    "operador '+' requiere operandos homogéneos i64, f64 o String (sin conversión implícita: '{}' vs '{}')",
                                    hl.ty.display_name(),
                                    hr.ty.display_name()
                                ),
                            ));
                        }
                    },
                    BinaryOp::Sub | BinaryOp::Mul | BinaryOp::Div => match (hl.ty, hr.ty) {
                        (TypeId::I64, TypeId::I64) => TypeId::I64,
                        (TypeId::F64, TypeId::F64) => TypeId::F64,
                        _ => {
                            return Err(Diagnostic::error(
                                "NX300",
                                expr.span,
                                format!(
                                    "operador aritmético requiere operandos homogéneos i64 o f64 (sin conversión implícita: '{}' vs '{}')",
                                    hl.ty.display_name(),
                                    hr.ty.display_name()
                                ),
                            ));
                        }
                    },
                    BinaryOp::Rem => {
                        if hl.ty != TypeId::I64 || hr.ty != TypeId::I64 {
                            return Err(Diagnostic::error(
                                "NX300",
                                expr.span,
                                "operador '%' requiere i64",
                            ));
                        }
                        TypeId::I64
                    }
                    BinaryOp::Lt | BinaryOp::Le | BinaryOp::Gt | BinaryOp::Ge => {
                        match (hl.ty, hr.ty) {
                            (TypeId::I64, TypeId::I64) | (TypeId::F64, TypeId::F64) => TypeId::Bool,
                            _ => {
                                return Err(Diagnostic::error(
                                    "NX300",
                                    expr.span,
                                    format!(
                                        "comparación ordenada requiere operandos homogéneos i64 o f64 (recibido '{}' vs '{}')",
                                        hl.ty.display_name(),
                                        hr.ty.display_name()
                                    ),
                                ));
                            }
                        }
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
                if let Some(sig) = self.fn_sigs.get(callee).cloned() {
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
                } else {
                    self.analyze_builtin_call(callee, args, expr.span)?
                }
            }
            ExprKind::Some(inner) => {
                let hi = self.analyze_expr(inner)?;
                if hi.ty != TypeId::I64 {
                    return Err(Diagnostic::error(
                        "NX300",
                        inner.span,
                        "Some(...) espera i64 en v0.1",
                    ));
                }
                (HirExprKind::Some(Box::new(hi)), TypeId::OptionI64)
            }
            ExprKind::NoneLit => (HirExprKind::NoneLit, TypeId::OptionI64),
            ExprKind::Ok(inner) => {
                let hi = self.analyze_expr(inner)?;
                if hi.ty != TypeId::I64 {
                    return Err(Diagnostic::error(
                        "NX300",
                        inner.span,
                        "Ok(...) espera i64 en v0.1",
                    ));
                }
                (HirExprKind::Ok(Box::new(hi)), TypeId::ResultI64)
            }
            ExprKind::Err(inner) => {
                let hi = self.analyze_expr(inner)?;
                if hi.ty != TypeId::String {
                    return Err(Diagnostic::error(
                        "NX300",
                        inner.span,
                        "Err(...) espera String en v0.1",
                    ));
                }
                (HirExprKind::Err(Box::new(hi)), TypeId::ResultI64)
            }
            ExprKind::ListLit(elems) => {
                let mut hir_elems = Vec::with_capacity(elems.len());
                let mut elem_ty: Option<TypeId> = None;
                for el in elems {
                    let he = self.analyze_expr(el)?;
                    if !matches!(he.ty, TypeId::I64 | TypeId::String) {
                        return Err(Diagnostic::error(
                            "NX300",
                            el.span,
                            "en v0.1 los literales de lista soportan elementos i64 o String",
                        ));
                    }
                    if let Some(prev) = elem_ty {
                        if prev != he.ty {
                            return Err(Diagnostic::error(
                                "NX300",
                                el.span,
                                format!(
                                    "lista heterogénea no permitida: se esperaba '{}', se encontró '{}'",
                                    prev.display_name(),
                                    he.ty.display_name()
                                ),
                            ));
                        }
                    } else {
                        elem_ty = Some(he.ty);
                    }
                    hir_elems.push(he);
                }
                let list_ty = match elem_ty {
                    Some(TypeId::String) => TypeId::ListString,
                    _ => TypeId::ListI64,
                };
                (HirExprKind::ListLit(hir_elems), list_ty)
            }
            ExprKind::MapLit(entries) => {
                let mut hir_entries = Vec::with_capacity(entries.len());
                for (k, v) in entries {
                    let hk = self.analyze_expr(k)?;
                    let hv = self.analyze_expr(v)?;
                    if hk.ty != TypeId::String {
                        return Err(Diagnostic::error(
                            "NX300",
                            k.span,
                            "las claves de map { ... } deben ser String",
                        ));
                    }
                    if hv.ty != TypeId::I64 {
                        return Err(Diagnostic::error(
                            "NX300",
                            v.span,
                            "los valores de map { ... } deben ser i64",
                        ));
                    }
                    hir_entries.push((hk, hv));
                }
                (HirExprKind::MapLit(hir_entries), TypeId::MapStringI64)
            }
            ExprKind::Index { target, index } => {
                let ht = self.analyze_expr(target)?;
                let hi = self.analyze_expr(index)?;
                let item_ty = match ht.ty {
                    TypeId::ListI64 => {
                        if hi.ty != TypeId::I64 {
                            return Err(Diagnostic::error(
                                "NX300",
                                index.span,
                                "el índice de lista debe ser i64",
                            ));
                        }
                        TypeId::I64
                    }
                    TypeId::ListString => {
                        if hi.ty != TypeId::I64 {
                            return Err(Diagnostic::error(
                                "NX300",
                                index.span,
                                "el índice de lista debe ser i64",
                            ));
                        }
                        TypeId::String
                    }
                    TypeId::MapStringI64 => {
                        if hi.ty != TypeId::String {
                            return Err(Diagnostic::error(
                                "NX300",
                                index.span,
                                "la clave de Map<String, i64> debe ser String",
                            ));
                        }
                        TypeId::OptionI64
                    }
                    _ => {
                        return Err(Diagnostic::error(
                            "NX300",
                            target.span,
                            "la indexación [...] requiere List<i64>, List<String> o Map<String, i64>",
                        ));
                    }
                };
                (
                    HirExprKind::Index {
                        target: Box::new(ht),
                        index: Box::new(hi),
                    },
                    item_ty,
                )
            }
            ExprKind::Len(inner) => {
                let hi = self.analyze_expr(inner)?;
                if !matches!(
                    hi.ty,
                    TypeId::ListI64 | TypeId::ListString | TypeId::MapStringI64 | TypeId::String
                ) {
                    return Err(Diagnostic::error(
                        "NX300",
                        inner.span,
                        "len(...) requiere List, Map o String",
                    ));
                }
                (HirExprKind::Len(Box::new(hi)), TypeId::I64)
            }
            ExprKind::ToString(inner) => {
                let hi = self.analyze_expr(inner)?;
                if !matches!(
                    hi.ty,
                    TypeId::I64 | TypeId::F64 | TypeId::Bool | TypeId::String | TypeId::Enum(_)
                ) {
                    return Err(Diagnostic::error(
                        "NX300",
                        inner.span,
                        format!(
                            "to_string(...) requiere i64, f64, bool, String o enum (recibido '{}')",
                            hi.ty.display_name()
                        ),
                    ));
                }
                (HirExprKind::ToString(Box::new(hi)), TypeId::String)
            }
            ExprKind::DbPut { key, value } => {
                if !self.policy.allowed_capabilities.contains(&Effect::Fs) {
                    return Err(Diagnostic::error(
                        "NX500",
                        expr.span,
                        "db_put requiere capacidad 'fs' autorizada en manifest.json (deny-by-default)",
                    )
                    .with_help("declara filesystem en manifest.json y 'capability fs;'"));
                }
                let hk = self.analyze_expr(key)?;
                let hv = self.analyze_expr(value)?;
                if hk.ty != TypeId::String {
                    return Err(Diagnostic::error(
                        "NX300",
                        key.span,
                        "db_put requiere clave String",
                    ));
                }
                if hv.ty != TypeId::I64 {
                    return Err(Diagnostic::error(
                        "NX300",
                        value.span,
                        "db_put requiere valor i64",
                    ));
                }
                self.inferred_effects.insert(Effect::Fs);
                (
                    HirExprKind::DbPut {
                        key: Box::new(hk),
                        value: Box::new(hv),
                    },
                    TypeId::I64,
                )
            }
            ExprKind::DbGet(key) => {
                if !self.policy.allowed_capabilities.contains(&Effect::Fs) {
                    return Err(Diagnostic::error(
                        "NX500",
                        expr.span,
                        "db_get requiere capacidad 'fs' autorizada en manifest.json (deny-by-default)",
                    )
                    .with_help("declara filesystem en manifest.json y 'capability fs;'"));
                }
                let hk = self.analyze_expr(key)?;
                if hk.ty != TypeId::String {
                    return Err(Diagnostic::error(
                        "NX300",
                        key.span,
                        "db_get requiere clave String",
                    ));
                }
                self.inferred_effects.insert(Effect::Fs);
                (HirExprKind::DbGet(Box::new(hk)), TypeId::OptionI64)
            }
            ExprKind::HttpStatus(url) => {
                if !self.policy.allowed_capabilities.contains(&Effect::Net) {
                    return Err(Diagnostic::error(
                        "NX500",
                        expr.span,
                        "http_status requiere capacidad 'net' autorizada en manifest.json (deny-by-default)",
                    )
                    .with_help("declara network.allowed_hosts en manifest.json y 'capability net;'"));
                }
                let hu = self.analyze_expr(url)?;
                if hu.ty != TypeId::String {
                    return Err(Diagnostic::error(
                        "NX300",
                        url.span,
                        "http_status requiere URL String",
                    ));
                }
                self.inferred_effects.insert(Effect::Net);
                (HirExprKind::HttpStatus(Box::new(hu)), TypeId::ResultI64)
            }
            ExprKind::StructInit { name, fields } => {
                let Some(&sid) = self.struct_names.get(name) else {
                    return Err(Diagnostic::error(
                        "NX300",
                        expr.span,
                        format!("struct no definido: '{name}'"),
                    ));
                };
                let expected_fields = self.structs[sid.0 as usize].fields.clone();
                let mut provided: HashMap<String, HirExpr> = HashMap::new();
                for (fname, fexpr) in fields {
                    if provided.contains_key(fname) {
                        return Err(Diagnostic::error(
                            "NX300",
                            fexpr.span,
                            format!("campo duplicado '{fname}' en inicialización de '{name}'"),
                        ));
                    }
                    let Some((_, expected_ty)) = expected_fields.iter().find(|(n, _)| n == fname)
                    else {
                        return Err(Diagnostic::error(
                            "NX300",
                            fexpr.span,
                            format!("campo desconocido '{fname}' en struct '{name}'"),
                        ));
                    };
                    let hf = self.analyze_expr(fexpr)?;
                    if hf.ty != *expected_ty {
                        return Err(Diagnostic::error(
                            "NX300",
                            fexpr.span,
                            format!(
                                "campo '{fname}' esperaba '{}', se encontró '{}'",
                                expected_ty.display_name(),
                                hf.ty.display_name()
                            ),
                        ));
                    }
                    provided.insert(fname.clone(), hf);
                }
                let mut ordered = Vec::with_capacity(expected_fields.len());
                for (fname, _) in &expected_fields {
                    let Some(val) = provided.remove(fname) else {
                        return Err(Diagnostic::error(
                            "NX300",
                            expr.span,
                            format!("falta el campo '{fname}' en struct '{name}'"),
                        ));
                    };
                    ordered.push((fname.clone(), val));
                }
                (
                    HirExprKind::StructInit {
                        struct_id: sid,
                        fields: ordered,
                    },
                    TypeId::Struct(sid),
                )
            }
            ExprKind::FieldAccess { target, field } => {
                let ht = self.analyze_expr(target)?;
                let TypeId::Struct(sid) = ht.ty else {
                    return Err(Diagnostic::error(
                        "NX300",
                        target.span,
                        format!(
                            "acceso a campo '.{field}' requiere struct, se encontró '{}'",
                            ht.ty.display_name()
                        ),
                    ));
                };
                let st_info = &self.structs[sid.0 as usize];
                let Some((_, fty)) = st_info.fields.iter().find(|(n, _)| n == field) else {
                    return Err(Diagnostic::error(
                        "NX300",
                        expr.span,
                        format!("el struct '{}' no tiene campo '{field}'", st_info.name),
                    ));
                };
                (
                    HirExprKind::FieldAccess {
                        target: Box::new(ht),
                        struct_id: sid,
                        field: field.clone(),
                    },
                    *fty,
                )
            }
            ExprKind::MethodCall {
                receiver,
                method,
                args,
            } => {
                let hrecv = self.analyze_expr(receiver)?;
                let Some(sig) = self.method_sigs.get(&(hrecv.ty, method.clone())).cloned() else {
                    return Err(Diagnostic::error(
                        "NX300",
                        expr.span,
                        format!(
                            "método desconocido '{method}' para tipo '{}'",
                            hrecv.ty.display_name()
                        ),
                    ));
                };
                let expected_extra = sig.params.len().saturating_sub(1);
                if args.len() != expected_extra {
                    return Err(Diagnostic::error(
                        "NX300",
                        expr.span,
                        format!(
                            "método '{method}' espera {expected_extra} argumentos, se recibieron {}",
                            args.len()
                        ),
                    ));
                }
                let mut call_args = Vec::with_capacity(sig.params.len());
                call_args.push(hrecv);
                for (arg, &expected) in args.iter().zip(sig.params.iter().skip(1)) {
                    let ha = self.analyze_expr(arg)?;
                    if ha.ty != expected {
                        return Err(Diagnostic::error(
                            "NX300",
                            arg.span,
                            format!(
                                "argumento incompatible para método '{method}': se esperaba '{}', se encontró '{}'",
                                expected.display_name(),
                                ha.ty.display_name()
                            ),
                        ));
                    }
                    call_args.push(ha);
                }
                self.inferred_effects.union_with(&sig.effects);
                (
                    HirExprKind::Call {
                        callee: sig.id,
                        args: call_args,
                    },
                    sig.return_type,
                )
            }
            ExprKind::EnumVariant {
                enum_name,
                variant,
                payload,
            } => {
                let Some(&eid) = self.enum_names.get(enum_name) else {
                    return Err(Diagnostic::error(
                        "NX300",
                        expr.span,
                        format!("enum no definido: '{enum_name}'"),
                    ));
                };
                let variant_info = self.enums[eid.0 as usize]
                    .variants
                    .iter()
                    .enumerate()
                    .find(|(_, v)| v.name == *variant)
                    .map(|(i, v)| (i as u32, v.payload));
                let Some((vidx, expected_pty)) = variant_info else {
                    return Err(Diagnostic::error(
                        "NX300",
                        expr.span,
                        format!("el enum '{enum_name}' no tiene variante '{variant}'"),
                    ));
                };
                let hir_payload = match (expected_pty, payload) {
                    (Some(pty), Some(pexpr)) => {
                        let hp = self.analyze_expr(pexpr)?;
                        if hp.ty != pty {
                            return Err(Diagnostic::error(
                                "NX300",
                                pexpr.span,
                                format!(
                                    "variante '{enum_name}::{variant}' esperaba '{}', se encontró '{}'",
                                    pty.display_name(),
                                    hp.ty.display_name()
                                ),
                            ));
                        }
                        Some(Box::new(hp))
                    }
                    (None, None) => None,
                    (Some(pty), None) => {
                        return Err(Diagnostic::error(
                            "NX300",
                            expr.span,
                            format!(
                                "variante '{enum_name}::{variant}' requiere argumento de tipo '{}'",
                                pty.display_name()
                            ),
                        ));
                    }
                    (None, Some(pexpr)) => {
                        return Err(Diagnostic::error(
                            "NX300",
                            pexpr.span,
                            format!(
                                "variante unitaria '{enum_name}::{variant}' no acepta argumentos"
                            ),
                        ));
                    }
                };
                (
                    HirExprKind::EnumVariant {
                        enum_id: eid,
                        variant_idx: vidx,
                        payload: hir_payload,
                    },
                    TypeId::Enum(eid),
                )
            }
        };

        Ok(HirExpr {
            kind,
            ty,
            span: expr.span,
        })
    }

    fn analyze_builtin_call(
        &mut self,
        callee: &str,
        args: &[Expr],
        span: Span,
    ) -> Result<(HirExprKind, TypeId), Diagnostic> {
        match callee {
            "abs" => {
                if args.len() != 1 {
                    return Err(Diagnostic::error("NX300", span, "abs espera 1 argumento"));
                }
                let ha = self.analyze_expr(&args[0])?;
                if !matches!(ha.ty, TypeId::I64 | TypeId::F64) {
                    return Err(Diagnostic::error(
                        "NX300",
                        args[0].span,
                        "abs requiere i64 o f64",
                    ));
                }
                let ty = ha.ty;
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::Abs,
                        args: vec![ha],
                    },
                    ty,
                ))
            }
            "min" | "max" => {
                if args.len() != 2 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        format!("{callee} espera 2 argumentos"),
                    ));
                }
                let a = self.analyze_expr(&args[0])?;
                let b = self.analyze_expr(&args[1])?;
                if a.ty != b.ty || !matches!(a.ty, TypeId::I64 | TypeId::F64) {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        format!("{callee} requiere dos operandos homogéneos i64 o f64"),
                    ));
                }
                let ty = a.ty;
                let op = if callee == "min" {
                    BuiltinOp::Min
                } else {
                    BuiltinOp::Max
                };
                Ok((
                    HirExprKind::Builtin {
                        op,
                        args: vec![a, b],
                    },
                    ty,
                ))
            }
            "contains" => {
                if args.len() != 2 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "contains espera 2 argumentos (objetivo, clave/subcadena)",
                    ));
                }
                let target = self.analyze_expr(&args[0])?;
                let needle = self.analyze_expr(&args[1])?;
                if !matches!(target.ty, TypeId::String | TypeId::MapStringI64)
                    || needle.ty != TypeId::String
                {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "contains requiere (String, String) o (Map<String, i64>, String)",
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::Contains,
                        args: vec![target, needle],
                    },
                    TypeId::Bool,
                ))
            }
            "trim" | "to_upper" | "to_lower" => {
                if args.len() != 1 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        format!("{callee} espera 1 argumento String"),
                    ));
                }
                let s = self.analyze_expr(&args[0])?;
                if s.ty != TypeId::String {
                    return Err(Diagnostic::error(
                        "NX300",
                        args[0].span,
                        format!("{callee} requiere String"),
                    ));
                }
                let op = match callee {
                    "trim" => BuiltinOp::Trim,
                    "to_upper" => BuiltinOp::ToUpper,
                    _ => BuiltinOp::ToLower,
                };
                Ok((HirExprKind::Builtin { op, args: vec![s] }, TypeId::String))
            }
            "split" => {
                if args.len() != 2 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "split espera 2 argumentos (String, String)",
                    ));
                }
                let s = self.analyze_expr(&args[0])?;
                let sep = self.analyze_expr(&args[1])?;
                if s.ty != TypeId::String || sep.ty != TypeId::String {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "split requiere (String, String)",
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::Split,
                        args: vec![s, sep],
                    },
                    TypeId::ListString,
                ))
            }
            "join" => {
                if args.len() != 2 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "join espera 2 argumentos (List<String>, String)",
                    ));
                }
                let list = self.analyze_expr(&args[0])?;
                let sep = self.analyze_expr(&args[1])?;
                if list.ty != TypeId::ListString || sep.ty != TypeId::String {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "join requiere (List<String>, String)",
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::Join,
                        args: vec![list, sep],
                    },
                    TypeId::String,
                ))
            }
            "replace" => {
                if args.len() != 3 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "replace espera 3 argumentos (String, String, String)",
                    ));
                }
                let s = self.analyze_expr(&args[0])?;
                let from = self.analyze_expr(&args[1])?;
                let to = self.analyze_expr(&args[2])?;
                if s.ty != TypeId::String || from.ty != TypeId::String || to.ty != TypeId::String {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "replace requiere (String, String, String)",
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::Replace,
                        args: vec![s, from, to],
                    },
                    TypeId::String,
                ))
            }
            "append" => {
                if args.len() != 2 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "append espera 2 argumentos (List<T>, T)",
                    ));
                }
                let list = self.analyze_expr(&args[0])?;
                let elem = self.analyze_expr(&args[1])?;
                let out_ty = match (list.ty, elem.ty) {
                    (TypeId::ListI64, TypeId::I64) => TypeId::ListI64,
                    (TypeId::ListString, TypeId::String) => TypeId::ListString,
                    _ => {
                        return Err(Diagnostic::error(
                            "NX300",
                            span,
                            format!(
                                "append requiere (List<i64>, i64) o (List<String>, String), se encontró ('{}', '{}')",
                                list.ty.display_name(),
                                elem.ty.display_name()
                            ),
                        ));
                    }
                };
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::Append,
                        args: vec![list, elem],
                    },
                    out_ty,
                ))
            }
            "input_value" => {
                if !self.in_app_handler && !self.in_app_view {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "input_value solo puede usarse dentro de un bloque 'app'",
                    ));
                }
                if args.len() != 1 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "input_value espera 1 argumento String (input_id)",
                    ));
                }
                let id = self.analyze_expr(&args[0])?;
                if id.ty != TypeId::String {
                    return Err(Diagnostic::error(
                        "NX300",
                        args[0].span,
                        "input_value requiere identificador String",
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::InputValue,
                        args: vec![id],
                    },
                    TypeId::String,
                ))
            }
            "clear_input" => {
                if self.in_app_view {
                    return Err(Diagnostic::error(
                        "NX500",
                        span,
                        "clear_input no está permitido dentro de 'view' (FR-03: render determinista puro)",
                    ));
                }
                if !self.in_app_handler {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "clear_input solo puede usarse dentro de un manejador 'on' en un bloque 'app'",
                    ));
                }
                if args.len() != 1 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "clear_input espera 1 argumento String (input_id)",
                    ));
                }
                let id = self.analyze_expr(&args[0])?;
                if id.ty != TypeId::String {
                    return Err(Diagnostic::error(
                        "NX300",
                        args[0].span,
                        "clear_input requiere identificador String",
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::ClearInput,
                        args: vec![id],
                    },
                    TypeId::Unit,
                ))
            }
            _ => Err(Diagnostic::error(
                "NX300",
                span,
                format!("función no definida: '{callee}'"),
            )),
        }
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
