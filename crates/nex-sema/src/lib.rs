#![forbid(unsafe_code)]

//! `nex-sema`: AST -> HIR tipado con `SymbolId`, `TypeId`, `EffectSet` y validación
//! de capacidades (`NX500`), tipos (`NX300`) y destinos (`NX600`).

use nex_syntax::{
    AppDecl, BinaryOp, Block, Diagnostic, EnumDecl, Expr, ExprKind, FnDecl, ImplDecl, MatchArm,
    MatchExprArm, Pattern, Program, Span, Stmt, StmtKind, StructDecl, TraitDecl, TypeRef, UnaryOp,
    ViewDecl, ViewItem, ViewItemKind,
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeSet, HashMap, HashSet};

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
    OptionF64,
    OptionBool,
    OptionString,
    OptionStruct(StructId),
    OptionEnum(EnumId),
    ResultI64,
    ResultF64,
    ResultBool,
    ResultString,
    ResultStruct(StructId),
    ResultEnum(EnumId),
    ListI64,
    ListF64,
    ListBool,
    ListString,
    ListStruct(StructId),
    ListEnum(EnumId),
    MapStringI64,
    MapStringF64,
    MapStringBool,
    MapStringString,
    Bytes,
    ChannelI64,
    ChannelString,
    CancelToken,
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
                | TypeId::OptionF64
                | TypeId::OptionBool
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
            TypeId::OptionF64 => "Option<f64>".to_string(),
            TypeId::OptionBool => "Option<bool>".to_string(),
            TypeId::OptionString => "Option<String>".to_string(),
            TypeId::OptionStruct(sid) => format!("Option<NexStruct{}>", sid.0),
            TypeId::OptionEnum(eid) => format!("Option<NexEnum{}>", eid.0),
            TypeId::ResultI64 => "Result<i64, String>".to_string(),
            TypeId::ResultF64 => "Result<f64, String>".to_string(),
            TypeId::ResultBool => "Result<bool, String>".to_string(),
            TypeId::ResultString => "Result<String, String>".to_string(),
            TypeId::ResultStruct(sid) => format!("Result<NexStruct{}, String>", sid.0),
            TypeId::ResultEnum(eid) => format!("Result<NexEnum{}, String>", eid.0),
            TypeId::ListI64 => "Vec<i64>".to_string(),
            TypeId::ListF64 => "Vec<f64>".to_string(),
            TypeId::ListBool => "Vec<bool>".to_string(),
            TypeId::ListString => "Vec<String>".to_string(),
            TypeId::ListStruct(sid) => format!("Vec<NexStruct{}>", sid.0),
            TypeId::ListEnum(eid) => format!("Vec<NexEnum{}>", eid.0),
            TypeId::MapStringI64 => "std::collections::BTreeMap<String, i64>".to_string(),
            TypeId::MapStringF64 => "std::collections::BTreeMap<String, f64>".to_string(),
            TypeId::MapStringBool => "std::collections::BTreeMap<String, bool>".to_string(),
            TypeId::MapStringString => "std::collections::BTreeMap<String, String>".to_string(),
            TypeId::Bytes => "Vec<u8>".to_string(),
            TypeId::ChannelI64 => "NexChannel<i64>".to_string(),
            TypeId::ChannelString => "NexChannel<String>".to_string(),
            TypeId::CancelToken => "NexCancelToken".to_string(),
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
            TypeId::OptionF64 => "Option<f64>",
            TypeId::OptionBool => "Option<bool>",
            TypeId::OptionString => "Option<String>",
            TypeId::OptionStruct(_) => "Option<struct>",
            TypeId::OptionEnum(_) => "Option<enum>",
            TypeId::ResultI64 => "Result<i64, String>",
            TypeId::ResultF64 => "Result<f64, String>",
            TypeId::ResultBool => "Result<bool, String>",
            TypeId::ResultString => "Result<String, String>",
            TypeId::ResultStruct(_) => "Result<struct, String>",
            TypeId::ResultEnum(_) => "Result<enum, String>",
            TypeId::ListI64 => "List<i64>",
            TypeId::ListF64 => "List<f64>",
            TypeId::ListBool => "List<bool>",
            TypeId::ListString => "List<String>",
            TypeId::ListStruct(_) => "List<struct>",
            TypeId::ListEnum(_) => "List<enum>",
            TypeId::MapStringI64 => "Map<String, i64>",
            TypeId::MapStringF64 => "Map<String, f64>",
            TypeId::MapStringBool => "Map<String, bool>",
            TypeId::MapStringString => "Map<String, String>",
            TypeId::Bytes => "Bytes",
            TypeId::ChannelI64 => "Channel<i64>",
            TypeId::ChannelString => "Channel<String>",
            TypeId::CancelToken => "CancelToken",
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
    Card {
        title: HirExpr,
        items: Vec<HirViewItem>,
    },
    Badge(HirExpr),
    Divider,
    Progress {
        label: HirExpr,
        percent: HirExpr,
    },
    CheckBox {
        label: HirExpr,
        checked: HirExpr,
        action_id: HirExpr,
    },
    Slider {
        label: HirExpr,
        value: HirExpr,
        min: Box<HirExpr>,
        max: Box<HirExpr>,
        action_id: Box<HirExpr>,
    },
    Tabs {
        labels: HirExpr,
        active: HirExpr,
        action_prefix: HirExpr,
    },
    VirtualList {
        label: HirExpr,
        items: HirExpr,
        viewport_height: HirExpr,
    },
    Select {
        label: HirExpr,
        options: HirExpr,
        selected: Box<HirExpr>,
        action_prefix: Box<HirExpr>,
    },
    Banner {
        kind: HirExpr,
        text: HirExpr,
    },
    Stat {
        label: HirExpr,
        value: HirExpr,
        delta: HirExpr,
    },
    Toggle {
        label: HirExpr,
        on: HirExpr,
        action_id: HirExpr,
    },
    Table {
        headers: HirExpr,
        rows: HirExpr,
    },
    CodeBlock(HirExpr),
    Chip {
        label: HirExpr,
        selected: HirExpr,
        action_id: HirExpr,
    },
    Modal {
        title: HirExpr,
        visible: Box<HirExpr>,
        close_action_id: Box<HirExpr>,
        items: Vec<HirViewItem>,
    },
    Accordion {
        title: HirExpr,
        expanded: Box<HirExpr>,
        toggle_action_id: Box<HirExpr>,
        items: Vec<HirViewItem>,
    },
    Toast {
        kind: HirExpr,
        text: HirExpr,
        visible: Box<HirExpr>,
        dismiss_action_id: Box<HirExpr>,
    },
    Breadcrumb {
        items: HirExpr,
        action_prefix: HirExpr,
    },
    Pagination {
        page: HirExpr,
        total_pages: HirExpr,
        action_prefix: HirExpr,
    },
    Stepper {
        steps: HirExpr,
        active_step: HirExpr,
        action_prefix: HirExpr,
    },
    TreeView {
        label: HirExpr,
        nodes: HirExpr,
        selected: Box<HirExpr>,
        action_prefix: Box<HirExpr>,
    },
    Gauge {
        label: HirExpr,
        value: HirExpr,
        max: Box<HirExpr>,
        unit: Box<HirExpr>,
    },
    SplitPane {
        ratio_pct: HirExpr,
        left: Vec<HirViewItem>,
        right: Vec<HirViewItem>,
    },
    Sparkline {
        label: HirExpr,
        samples: HirExpr,
        unit: Box<HirExpr>,
    },
    TagGroup {
        label: HirExpr,
        tags: HirExpr,
        active_idx: Box<HirExpr>,
        action_prefix: Box<HirExpr>,
    },
    StatusDot {
        label: HirExpr,
        level: HirExpr,
    },
    KeyValueList {
        title: HirExpr,
        pairs: HirExpr,
    },
    ProgressRing {
        label: HirExpr,
        percent: HirExpr,
    },
    Timeline {
        title: HirExpr,
        events: HirExpr,
    },
    BarChart {
        title: HirExpr,
        entries: HirExpr,
        unit: Box<HirExpr>,
    },
    Callout {
        kind: HirExpr,
        title: HirExpr,
        body: Box<HirExpr>,
    },
    MetricGrid {
        title: HirExpr,
        items: HirExpr,
    },
    LogStream {
        title: HirExpr,
        lines: HirExpr,
    },
    Heatmap {
        title: HirExpr,
        rows: HirExpr,
    },
    DiffView {
        title: HirExpr,
        lines: HirExpr,
    },
    Flamegraph {
        title: HirExpr,
        frames: HirExpr,
    },
    CommandPalette {
        title: HirExpr,
        items: HirExpr,
        selected: Box<HirExpr>,
        action_prefix: Box<HirExpr>,
    },
    KanbanBoard {
        title: HirExpr,
        columns: HirExpr,
    },
    AlertFeed {
        title: HirExpr,
        alerts: HirExpr,
        selected: Box<HirExpr>,
        action_prefix: Box<HirExpr>,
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
    pub high_contrast: Option<HirExpr>,
    pub rtl: Option<HirExpr>,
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
    pub param_inouts: Vec<bool>,
    pub return_type: TypeId,
    pub effects: EffectSet,
    pub requires: Vec<HirExpr>,
    pub ensures: Vec<HirExpr>,
    pub result_symbol: Option<SymbolId>,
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
    FieldAssign {
        symbol: SymbolId,
        struct_id: StructId,
        field: String,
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
        invariants: Vec<HirExpr>,
        decreases: Option<HirExpr>,
        body: Vec<HirStmt>,
    },
    For {
        var: SymbolId,
        var_ty: TypeId,
        iter: HirExpr,
        body: Vec<HirStmt>,
    },
    ForRange {
        var: SymbolId,
        start: Box<HirExpr>,
        end: Box<HirExpr>,
        inclusive: bool,
        body: Vec<HirStmt>,
    },
    Break,
    Continue,
    Match {
        scrutinee: HirExpr,
        arms: Vec<HirMatchArm>,
    },
    Scope(Vec<HirStmt>),
    Spawn(Vec<HirStmt>),
    Return(Option<HirExpr>),
    Expr(HirExpr),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HirMatchArm {
    pub pattern: HirPattern,
    pub guard: Option<Box<HirExpr>>,
    pub body: Vec<HirStmt>,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HirMatchExprArm {
    pub pattern: HirPattern,
    pub guard: Option<Box<HirExpr>>,
    pub body: HirExpr,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum HirPattern {
    Some(SymbolId),
    None,
    Ok(SymbolId),
    Err(SymbolId),
    Bool(bool),
    Int(i64),
    IntRange(i64, i64),
    Or(Vec<HirPattern>),
    EnumVariant {
        enum_id: EnumId,
        variant_idx: u32,
        bind: Option<SymbolId>,
    },
    Bind(SymbolId),
    Tuple {
        struct_id: StructId,
        elems: Vec<HirPattern>,
    },
    Struct {
        struct_id: StructId,
        fields: Vec<(String, usize, HirPattern)>,
        has_rest: bool,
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
    Sqrt,
    Floor,
    Ceil,
    Trunc,
    Round,
    CopysignF64,
    IsNanF64,
    IsFiniteF64,
    PowF64,
    SinF64,
    CosF64,
    LnF64,
    ExpF64,
    Log10F64,
    Atan2F64,
    HypotF64,
    F64Min,
    F64Max,
    F64Clamp,
    LerpF64,
    F64Signum,
    F64RemEuclid,
    F64Fract,
    F64ToRadians,
    F64ToDegrees,
    F64Cbrt,
    F64Log2,
    F64Exp2,
    F64Tan,
    F64Asin,
    F64Acos,
    F64Sinh,
    F64Cosh,
    F64Tanh,
    F64Asinh,
    F64Acosh,
    F64Atanh,
    I64ToF64,
    F64ToI64,
    F64ToI64Checked,
    Min,
    Max,
    Clamp,
    Contains,
    Trim,
    ToUpper,
    ToLower,
    Split,
    Join,
    Replace,
    Append,
    ListSlice,
    ListConcat,
    ListTake,
    ListDrop,
    ListFirst,
    ListLast,
    ListContains,
    ListDedup,
    ListSumI64,
    ListSumF64,
    ListMinI64,
    ListMaxI64,
    ListMinF64,
    ListMaxF64,
    ListCount,
    ListIndexOf,
    ListRange,
    ListSortDesc,
    ListZipStr,
    ListUniqueCount,
    MapKeys,
    MapValues,
    MapRemove,
    MapContainsKey,
    MapGetOr,
    MapMerge,
    MapIsEmpty,
    Sort,
    Reverse,
    StartsWith,
    EndsWith,
    CharsLen,
    StrSlice,
    StrIndexOf,
    StrRepeat,
    StrPadLeft,
    StrPadRight,
    StrLines,
    StrChars,
    StrSplitWhitespace,
    StrReplaceFirst,
    StrTrimStart,
    StrTrimEnd,
    StrCount,
    StrStripPrefix,
    StrStripSuffix,
    StrIsAscii,
    StrReverse,
    StrIsEmpty,
    StrTrimMatches,
    ParseI64,
    ParseF64,
    ParseBool,
    ParseI64Radix,
    I64ToHex,
    I64ToBin,
    IsSome,
    IsNone,
    IsOk,
    IsErr,
    UnwrapOr,
    InputValue,
    ClearInput,
    ChannelNew,
    ChannelStrNew,
    ChanSend,
    ChanTrySend,
    ChanRecv,
    ChanTryRecv,
    ChanSelectRecv,
    ChanLen,
    ChanIsClosed,
    ChanClose,
    CancelTokenNew,
    CancelChild,
    Cancel,
    IsCancelled,
    BytesNew,
    BytesFromStr,
    BytesToStr,
    BytesToHex,
    BytesPush,
    BytesGet,
    BytesSlice,
    BytesConcat,
    BytesXor,
    BytesStartsWith,
    BytesEndsWith,
    BytesEq,
    BytesRepeat,
    BytesFind,
    BytesFromHex,
    BytesReverse,
    BytesPadLeft,
    BytesCountByte,
    BytesSliceEq,
    BytesChunksHex,
    BytesStartsWithHex,
    BytesHammingDistance,
    BytesEndsWithHex,
    BytesXorHex,
    BytesTrimZeroPrefix,
    BytesCrc32,
    StrSplitOnce,
    StrRsplitOnce,
    StrLinesCount,
    StrCapitalize,
    StrTruncate,
    StrEnsurePrefix,
    StrEnsureSuffix,
    StrBetween,
    StrRsplitN,
    StrRemoveMatches,
    StrCommonPrefix,
    StrWrapWords,
    StrCommonSuffix,
    StrEscapeJson,
    StrIndentLines,
    StrDedentLines,
    ListChunk,
    ListWindowSum,
    ListEnumerate,
    ListPartitionCount,
    ListFlattenStr,
    ListInterleave,
    ListPrefixSumI64,
    ListJoinI64,
    ListRunningMaxI64,
    ListDedupAdjacentStr,
    ListRunningMinI64,
    ListFrequenciesStr,
    ListArgmaxI64,
    ListArgminI64,
    ListMedianI64,
    ListWindowMaxI64,
    MapFilterValues,
    MapInvertStr,
    MapEntries,
    MapFromPairs,
    MapFilterKeysPrefix,
    MapCountValuesGe,
    MapUpdateAddI64,
    MapSumValuesI64,
    MapKeysSortedByValI64,
    MapFilterMinI64,
    MapFilterMaxI64,
    Sha256Hex,
    BitAnd,
    BitOr,
    BitXor,
    BitNot,
    CountOnes,
    LeadingZeros,
    TrailingZeros,
    Shl,
    Shr,
    RotateLeft,
    RotateRight,
    SaturatingAdd,
    SaturatingSub,
    SaturatingMul,
    WrappingAdd,
    WrappingSub,
    WrappingMul,
    CheckedAdd,
    CheckedSub,
    CheckedMul,
    CheckedDiv,
    PowI64,
    Signum,
    Midpoint,
    DivEuclid,
    RemEuclid,
    IsPowerOfTwo,
    Ilog2,
    NextPowerOfTwo,
    AbsDiff,
    SwapBytes,
    ReverseBits,
    Isqrt,
    SaturatingAbs,
    SaturatingNeg,
    CheckedRem,
    LeadingOnes,
    TrailingOnes,
    NextMultipleOf,
    DivCeil,
    DivFloor,
    Sar,
    CheckedShl,
    CheckedShr,
    BitGet,
    BitSet,
    BitClear,
    CheckedPow,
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
    ListMap {
        list: Box<HirExpr>,
        param: SymbolId,
        param_ty: TypeId,
        body: Box<HirExpr>,
    },
    ListFilter {
        list: Box<HirExpr>,
        param: SymbolId,
        param_ty: TypeId,
        body: Box<HirExpr>,
    },
    ListAny {
        list: Box<HirExpr>,
        param: SymbolId,
        param_ty: TypeId,
        body: Box<HirExpr>,
    },
    ListAll {
        list: Box<HirExpr>,
        param: SymbolId,
        param_ty: TypeId,
        body: Box<HirExpr>,
    },
    ListFind {
        list: Box<HirExpr>,
        param: SymbolId,
        param_ty: TypeId,
        body: Box<HirExpr>,
    },
    ListFold {
        list: Box<HirExpr>,
        init: Box<HirExpr>,
        acc: SymbolId,
        elem: SymbolId,
        elem_ty: TypeId,
        body: Box<HirExpr>,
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
    Try(Box<HirExpr>),
    InoutVar(SymbolId),
    EnumVariant {
        enum_id: EnumId,
        variant_idx: u32,
        payload: Option<Box<HirExpr>>,
    },
    IfExpr {
        cond: Box<HirExpr>,
        then_expr: Box<HirExpr>,
        else_expr: Box<HirExpr>,
    },
    MatchExpr {
        scrutinee: Box<HirExpr>,
        arms: Vec<HirMatchExprArm>,
    },
}

#[derive(Debug, Clone)]
struct FnSig {
    id: FnId,
    params: Vec<TypeId>,
    param_inouts: Vec<bool>,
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
        type_aliases: HashMap::new(),
        resolving_aliases: HashSet::new(),
        consts: HashMap::new(),
        structs: Vec::new(),
        struct_names: HashMap::new(),
        generic_structs: HashMap::new(),
        struct_instantiations: HashMap::new(),
        struct_instantiation_args: HashMap::new(),
        enums: Vec::new(),
        enum_names: HashMap::new(),
        generic_enums: HashMap::new(),
        enum_instantiations: HashMap::new(),
        enum_instantiation_args: HashMap::new(),
        traits: HashMap::new(),
        implemented_traits: HashSet::new(),
        fn_sigs: HashMap::new(),
        generic_fns: HashMap::new(),
        fn_instantiations: HashMap::new(),
        hir_functions: Vec::new(),
        method_sigs: HashMap::new(),
        generic_impls: Vec::new(),
        generic_impl_instantiated: HashSet::new(),
        type_subst: HashMap::new(),
        scopes: vec![HashMap::new()],
        loop_depth: 0,
        scope_depth: 0,
        spawn_symbol_floor: None,
        in_app_handler: false,
        in_app_view: false,
        current_return_type: None,
        policy,
        inferred_effects: EffectSet::default(),
    };

    // 2a-0. Pre-register module-level `type Alias = Target;` declarations
    for ta in &program.type_aliases {
        if ctx.type_aliases.contains_key(&ta.name) {
            return Err(Diagnostic::error(
                "NX300",
                ta.span,
                format!("alias de tipo duplicado: '{}'", ta.name),
            ));
        }
        ctx.type_aliases.insert(ta.name.clone(), ta.target.clone());
    }

    // 2a. Pre-register module-level compile-time `const` declarations
    for c in &program.consts {
        if ctx.consts.contains_key(&c.name) {
            return Err(Diagnostic::error(
                "NX300",
                c.span,
                format!("constante duplicada: '{}'", c.name),
            ));
        }
        let declared_ty = ctx.resolve_type_ref(&c.ty)?;
        if !matches!(
            declared_ty,
            TypeId::I64 | TypeId::F64 | TypeId::Bool | TypeId::String
        ) {
            return Err(Diagnostic::error(
                "NX300",
                c.ty.span,
                format!(
                    "const '{}' solo soporta tipos primitivos i64, f64, bool o String (recibido '{}')",
                    c.name,
                    declared_ty.display_name()
                ),
            ));
        }
        let val = ctx.eval_const_expr(&c.value)?;
        if val.ty() != declared_ty {
            return Err(Diagnostic::error(
                "NX300",
                c.value.span,
                format!(
                    "const '{}' declaró '{}', pero la expresión constante es '{}'",
                    c.name,
                    declared_ty.display_name(),
                    val.ty().display_name()
                ),
            ));
        }
        ctx.consts.insert(c.name.clone(), val);
    }

    // 2a'. Pre-register enum names (concrete vs generic templates), trait names, and struct names
    let mut concrete_enums: Vec<&EnumDecl> = Vec::new();
    for en in &program.enums {
        if ctx.enum_names.contains_key(&en.name) || ctx.generic_enums.contains_key(&en.name) {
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
        if en.type_params.is_empty() {
            let id = EnumId(concrete_enums.len() as u32);
            ctx.enum_names.insert(en.name.clone(), id);
            concrete_enums.push(en);
        } else {
            ctx.generic_enums.insert(en.name.clone(), en.clone());
        }
    }

    // Reserve concrete enum slots so generic instantiations append strictly after them
    for (idx, en) in concrete_enums.iter().enumerate() {
        ctx.enums.push(HirEnum {
            id: EnumId(idx as u32),
            name: en.name.clone(),
            variants: Vec::new(),
            span: en.span,
        });
    }

    for tr in &program.traits {
        if ctx.traits.contains_key(&tr.name) {
            return Err(Diagnostic::error(
                "NX300",
                tr.span,
                format!("trait duplicado: '{}'", tr.name),
            ));
        }
        ctx.traits.insert(tr.name.clone(), tr.clone());
    }

    // 2b. Pre-register concrete struct names and generic struct templates
    let mut concrete_structs: Vec<&StructDecl> = Vec::new();
    for st in &program.structs {
        if ctx.struct_names.contains_key(&st.name)
            || ctx.generic_structs.contains_key(&st.name)
            || ctx.enum_names.contains_key(&st.name)
            || ctx.generic_enums.contains_key(&st.name)
        {
            return Err(Diagnostic::error(
                "NX300",
                st.span,
                format!("tipo duplicado: '{}'", st.name),
            ));
        }
        if st.type_params.is_empty() {
            let id = StructId(concrete_structs.len() as u32);
            ctx.struct_names.insert(st.name.clone(), id);
            concrete_structs.push(st);
        } else {
            ctx.generic_structs.insert(st.name.clone(), st.clone());
        }
    }

    // Reserve concrete struct slots so generic instantiations append strictly after them
    for (idx, st) in concrete_structs.iter().enumerate() {
        ctx.structs.push(HirStruct {
            id: StructId(idx as u32),
            name: st.name.clone(),
            fields: Vec::new(),
            span: st.span,
        });
    }

    // Validate all type aliases eagerly (detects cycles and unknown targets even if unused)
    for ta in &program.type_aliases {
        ctx.resolving_aliases.clear();
        ctx.resolving_aliases.insert(ta.name.clone());
        let res = ctx.resolve_type_ref(&ta.target);
        ctx.resolving_aliases.remove(&ta.name);
        res?;
    }

    // 2c. Resolve concrete enum variant payloads
    for (idx, en) in concrete_enums.iter().enumerate() {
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
                    let resolved = ctx.resolve_type_ref(pty)?;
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
        ctx.enums[idx].variants = variants;
    }

    // 2d. Resolve concrete struct fields
    for (idx, st) in concrete_structs.iter().enumerate() {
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
            let fty = ctx.resolve_type_ref(&f.ty)?;
            fields.push((f.name.clone(), fty));
        }
        ctx.structs[idx].fields = fields;
    }

    // 3. Pre-register function signatures (concrete) and generic function templates
    let mut concrete_fns: Vec<&FnDecl> = Vec::new();
    for f in &program.functions {
        if ctx.fn_sigs.contains_key(&f.name) || ctx.generic_fns.contains_key(&f.name) {
            return Err(Diagnostic::error(
                "NX300",
                f.span,
                format!("función duplicada: '{}'", f.name),
            ));
        }
        if !f.type_params.is_empty() {
            ctx.generic_fns.insert(f.name.clone(), f.clone());
            continue;
        }
        let mut params = Vec::with_capacity(f.params.len());
        let mut param_inouts = Vec::with_capacity(f.params.len());
        for p in &f.params {
            params.push(ctx.resolve_type_ref(&p.ty)?);
            param_inouts.push(p.is_inout);
        }
        let return_type = match &f.return_type {
            Some(t) => ctx.resolve_type_ref(t)?,
            None => TypeId::Unit,
        };
        let effects = ctx.parse_effects(&f.name, &f.effects, f.span)?;
        let fn_id = FnId(ctx.hir_functions.len() as u32);
        ctx.hir_functions.push(None);
        ctx.fn_sigs.insert(
            f.name.clone(),
            FnSig {
                id: fn_id,
                params,
                param_inouts,
                return_type,
                effects,
            },
        );
        concrete_fns.push(f);
    }

    // 3b. Pre-register impl & trait-impl method signatures for structs & enums (concrete and generic)
    let mut method_entries: Vec<(TypeId, String, FnSig, &FnDecl)> = Vec::new();
    for imp in &program.impls {
        if !imp.type_params.is_empty() {
            if !ctx.generic_structs.contains_key(&imp.target_type)
                && !ctx.generic_enums.contains_key(&imp.target_type)
            {
                return Err(Diagnostic::error(
                    "NX300",
                    imp.span,
                    format!(
                        "tipo genérico desconocido en 'impl<...> {}'",
                        imp.target_type
                    ),
                ));
            }
            if let Some(ref trait_name) = imp.trait_name {
                if !ctx.traits.contains_key(trait_name) {
                    return Err(Diagnostic::error(
                        "NX300",
                        imp.span,
                        format!("trait no definido: '{trait_name}'"),
                    ));
                }
            }
            ctx.generic_impls.push(imp.clone());
            continue;
        }
        let target_ty = if !imp.target_type_args.is_empty() {
            ctx.resolve_type_ref(&TypeRef {
                name: imp.target_type.clone(),
                args: imp.target_type_args.clone(),
                span: imp.span,
            })?
        } else if let Some(&sid) = ctx.struct_names.get(&imp.target_type) {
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

        let mut impl_method_sigs: HashMap<String, (Vec<TypeId>, Vec<bool>, TypeId)> =
            HashMap::new();
        for m in &imp.methods {
            if ctx.method_sigs.contains_key(&(target_ty, m.name.clone())) {
                return Err(Diagnostic::error(
                    "NX300",
                    m.span,
                    format!("método duplicado '{}::{}'", imp.target_type, m.name),
                ));
            }
            let mut params = Vec::with_capacity(m.params.len());
            let mut param_inouts = Vec::with_capacity(m.params.len());
            for p in &m.params {
                params.push(ctx.resolve_type_ref(&p.ty)?);
                param_inouts.push(p.is_inout);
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
                Some(t) => ctx.resolve_type_ref(t)?,
                None => TypeId::Unit,
            };
            let full_name = format!("{}::{}", imp.target_type, m.name);
            let effects = ctx.parse_effects(&full_name, &m.effects, m.span)?;
            let fn_id = FnId(ctx.hir_functions.len() as u32);
            ctx.hir_functions.push(None);
            let sig = FnSig {
                id: fn_id,
                params: params.clone(),
                param_inouts: param_inouts.clone(),
                return_type,
                effects,
            };
            ctx.method_sigs
                .insert((target_ty, m.name.clone()), sig.clone());
            impl_method_sigs.insert(m.name.clone(), (params, param_inouts, return_type));
            method_entries.push((target_ty, full_name, sig, m));
        }

        // Verify trait conformance for `impl Trait for Type`
        if let Some(ref trait_name) = imp.trait_name {
            let Some(tr_decl) = ctx.traits.get(trait_name).cloned() else {
                return Err(Diagnostic::error(
                    "NX300",
                    imp.span,
                    format!("trait no definido: '{trait_name}'"),
                ));
            };
            if !ctx
                .implemented_traits
                .insert((target_ty, trait_name.clone()))
            {
                return Err(Diagnostic::error(
                    "NX300",
                    imp.span,
                    format!(
                        "implementación duplicada de trait '{trait_name}' para '{}'",
                        imp.target_type
                    ),
                ));
            }
            for req in &tr_decl.methods {
                let Some((got_params, got_inouts, got_ret)) = impl_method_sigs.get(&req.name)
                else {
                    return Err(Diagnostic::error(
                        "NX300",
                        imp.span,
                        format!(
                            "falta implementar método '{}' del trait '{trait_name}' para '{}'",
                            req.name, imp.target_type
                        ),
                    ));
                };
                let mut exp_params = Vec::with_capacity(req.params.len());
                let mut exp_inouts = Vec::with_capacity(req.params.len());
                for p in &req.params {
                    if p.ty.name == "Self" && p.ty.args.is_empty() {
                        exp_params.push(target_ty);
                    } else {
                        exp_params.push(ctx.resolve_type_ref(&p.ty)?);
                    }
                    exp_inouts.push(p.is_inout);
                }
                let exp_ret = match &req.return_type {
                    Some(t) if t.name == "Self" && t.args.is_empty() => target_ty,
                    Some(t) => ctx.resolve_type_ref(t)?,
                    None => TypeId::Unit,
                };
                if *got_params != exp_params || *got_inouts != exp_inouts || *got_ret != exp_ret {
                    return Err(Diagnostic::error(
                        "NX300",
                        imp.span,
                        format!(
                            "la firma de '{}::{}' no coincide con el trait '{trait_name}'",
                            imp.target_type, req.name
                        ),
                    ));
                }
            }
        }
    }

    // Instantiate generic impls for any generic structs/enums already instantiated in signatures
    let pre_instantiated: Vec<TypeId> = ctx
        .struct_instantiation_args
        .keys()
        .copied()
        .map(TypeId::Struct)
        .chain(
            ctx.enum_instantiation_args
                .keys()
                .copied()
                .map(TypeId::Enum),
        )
        .collect();
    for ty in pre_instantiated {
        ctx.ensure_generic_impls_for(ty, Span::zero())?;
    }

    // 4. Analyze concrete function bodies & impl methods into their reserved FnId slots
    for f in concrete_fns {
        let hir_fn = ctx.analyze_fn(f)?;
        let slot = hir_fn.id.0 as usize;
        ctx.hir_functions[slot] = Some(hir_fn);
    }
    for (_tty, full_name, sig, m) in method_entries {
        let slot = sig.id.0 as usize;
        let hir_fn = ctx.analyze_fn_with_sig(m, sig, full_name)?;
        ctx.hir_functions[slot] = Some(hir_fn);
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
        ctx.analyze_stmt_into(stmt, None, &mut main_stmts)?;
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

    let hir_functions: Vec<HirFn> = ctx.hir_functions.into_iter().flatten().collect();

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

fn coerce_contextual_expr(expr: &mut HirExpr, expected: TypeId) {
    match (&expr.kind, expected) {
        (
            HirExprKind::ListLit(v),
            TypeId::ListString
            | TypeId::ListF64
            | TypeId::ListBool
            | TypeId::ListStruct(_)
            | TypeId::ListEnum(_),
        ) if v.is_empty() => {
            expr.ty = expected;
        }
        (
            HirExprKind::MapLit(v),
            TypeId::MapStringString | TypeId::MapStringF64 | TypeId::MapStringBool,
        ) if v.is_empty() => {
            expr.ty = expected;
        }
        (
            HirExprKind::NoneLit,
            TypeId::OptionString
            | TypeId::OptionF64
            | TypeId::OptionBool
            | TypeId::OptionStruct(_)
            | TypeId::OptionEnum(_),
        ) => {
            expr.ty = expected;
        }
        (
            HirExprKind::Err(_),
            TypeId::ResultF64
            | TypeId::ResultBool
            | TypeId::ResultString
            | TypeId::ResultStruct(_)
            | TypeId::ResultEnum(_),
        ) => {
            expr.ty = expected;
        }
        (
            HirExprKind::Builtin {
                op: BuiltinOp::ChannelNew,
                ..
            },
            TypeId::ChannelString,
        ) => {
            expr.ty = TypeId::ChannelString;
        }
        _ => {}
    }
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
        HirStmtKind::Scope(body) => stmts_definitely_return(body),
        _ => false,
    })
}

fn collect_hir_expr_vars(expr: &HirExpr, out: &mut HashSet<SymbolId>) {
    match &expr.kind {
        HirExprKind::Var(sid) | HirExprKind::InoutVar(sid) => {
            out.insert(*sid);
        }
        HirExprKind::Unary { operand, .. }
        | HirExprKind::Some(operand)
        | HirExprKind::Ok(operand)
        | HirExprKind::Err(operand)
        | HirExprKind::Len(operand)
        | HirExprKind::ToString(operand)
        | HirExprKind::DbGet(operand)
        | HirExprKind::HttpStatus(operand)
        | HirExprKind::FieldAccess {
            target: operand, ..
        }
        | HirExprKind::Try(operand) => collect_hir_expr_vars(operand, out),
        HirExprKind::Binary { left, right, .. }
        | HirExprKind::Index {
            target: left,
            index: right,
        }
        | HirExprKind::DbPut {
            key: left,
            value: right,
        } => {
            collect_hir_expr_vars(left, out);
            collect_hir_expr_vars(right, out);
        }
        HirExprKind::Call { args, .. }
        | HirExprKind::Builtin { args, .. }
        | HirExprKind::ListLit(args) => {
            for a in args {
                collect_hir_expr_vars(a, out);
            }
        }
        HirExprKind::ListMap { list, body, .. }
        | HirExprKind::ListFilter { list, body, .. }
        | HirExprKind::ListAny { list, body, .. }
        | HirExprKind::ListAll { list, body, .. }
        | HirExprKind::ListFind { list, body, .. } => {
            collect_hir_expr_vars(list, out);
            collect_hir_expr_vars(body, out);
        }
        HirExprKind::ListFold {
            list, init, body, ..
        } => {
            collect_hir_expr_vars(list, out);
            collect_hir_expr_vars(init, out);
            collect_hir_expr_vars(body, out);
        }
        HirExprKind::MapLit(entries) => {
            for (k, v) in entries {
                collect_hir_expr_vars(k, out);
                collect_hir_expr_vars(v, out);
            }
        }
        HirExprKind::StructInit { fields, .. } => {
            for (_, f) in fields {
                collect_hir_expr_vars(f, out);
            }
        }
        HirExprKind::EnumVariant {
            payload: Some(p), ..
        } => collect_hir_expr_vars(p, out),
        HirExprKind::IfExpr {
            cond,
            then_expr,
            else_expr,
        } => {
            collect_hir_expr_vars(cond, out);
            collect_hir_expr_vars(then_expr, out);
            collect_hir_expr_vars(else_expr, out);
        }
        HirExprKind::MatchExpr { scrutinee, arms } => {
            collect_hir_expr_vars(scrutinee, out);
            for arm in arms {
                collect_hir_expr_vars(&arm.body, out);
            }
        }
        _ => {}
    }
}

#[derive(Debug, Clone)]
enum ConstVal {
    I64(i64),
    F64(u64),
    Bool(bool),
    String(String),
}

impl ConstVal {
    fn ty(&self) -> TypeId {
        match self {
            Self::I64(_) => TypeId::I64,
            Self::F64(_) => TypeId::F64,
            Self::Bool(_) => TypeId::Bool,
            Self::String(_) => TypeId::String,
        }
    }

    fn to_hir_expr(&self, span: Span) -> HirExpr {
        match self {
            Self::I64(v) => HirExpr {
                kind: HirExprKind::IntLit(*v),
                ty: TypeId::I64,
                span,
            },
            Self::F64(bits) => HirExpr {
                kind: HirExprKind::FloatLit(*bits),
                ty: TypeId::F64,
                span,
            },
            Self::Bool(b) => HirExpr {
                kind: HirExprKind::BoolLit(*b),
                ty: TypeId::Bool,
                span,
            },
            Self::String(s) => HirExpr {
                kind: HirExprKind::StringLit(s.clone()),
                ty: TypeId::String,
                span,
            },
        }
    }
}

fn parse_i64_literal(raw: &str) -> Option<i64> {
    let (neg, body) = match raw.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, raw),
    };
    let clean: String = body.chars().filter(|&c| c != '_').collect();
    if clean.is_empty() {
        return None;
    }
    let mag = if let Some(hex) = clean
        .strip_prefix("0x")
        .or_else(|| clean.strip_prefix("0X"))
    {
        u64::from_str_radix(hex, 16).ok()?
    } else if let Some(bin) = clean
        .strip_prefix("0b")
        .or_else(|| clean.strip_prefix("0B"))
    {
        u64::from_str_radix(bin, 2).ok()?
    } else if let Some(oct) = clean
        .strip_prefix("0o")
        .or_else(|| clean.strip_prefix("0O"))
    {
        u64::from_str_radix(oct, 8).ok()?
    } else {
        clean.parse::<u64>().ok()?
    };
    if neg {
        if mag == (i64::MAX as u64) + 1 {
            Some(i64::MIN)
        } else if mag <= i64::MAX as u64 {
            Some(-(mag as i64))
        } else {
            None
        }
    } else {
        i64::try_from(mag).ok()
    }
}

fn parse_f64_literal(raw: &str) -> Option<f64> {
    let clean: String = raw.chars().filter(|&c| c != '_').collect();
    clean.parse::<f64>().ok().filter(|v| v.is_finite())
}

struct SemaCtx<'a> {
    symbols: Vec<SymbolInfo>,
    type_aliases: HashMap<String, TypeRef>,
    resolving_aliases: HashSet<String>,
    consts: HashMap<String, ConstVal>,
    structs: Vec<HirStruct>,
    struct_names: HashMap<String, StructId>,
    generic_structs: HashMap<String, StructDecl>,
    struct_instantiations: HashMap<(String, Vec<TypeId>), StructId>,
    struct_instantiation_args: HashMap<StructId, (String, Vec<TypeId>)>,
    enums: Vec<HirEnum>,
    enum_names: HashMap<String, EnumId>,
    generic_enums: HashMap<String, EnumDecl>,
    enum_instantiations: HashMap<(String, Vec<TypeId>), EnumId>,
    enum_instantiation_args: HashMap<EnumId, (String, Vec<TypeId>)>,
    traits: HashMap<String, TraitDecl>,
    implemented_traits: HashSet<(TypeId, String)>,
    fn_sigs: HashMap<String, FnSig>,
    generic_fns: HashMap<String, FnDecl>,
    fn_instantiations: HashMap<(String, Vec<TypeId>), FnSig>,
    hir_functions: Vec<Option<HirFn>>,
    method_sigs: HashMap<(TypeId, String), FnSig>,
    generic_impls: Vec<ImplDecl>,
    generic_impl_instantiated: HashSet<(usize, TypeId)>,
    type_subst: HashMap<String, TypeId>,
    scopes: Vec<HashMap<String, SymbolId>>,
    loop_depth: usize,
    scope_depth: usize,
    spawn_symbol_floor: Option<u32>,
    in_app_handler: bool,
    in_app_view: bool,
    current_return_type: Option<TypeId>,
    policy: &'a CompilePolicy,
    inferred_effects: EffectSet,
}

impl<'a> SemaCtx<'a> {
    fn eval_const_expr(&self, expr: &Expr) -> Result<ConstVal, Diagnostic> {
        match &expr.kind {
            ExprKind::IntLit(raw) => {
                let v = parse_i64_literal(raw).ok_or_else(|| {
                    Diagnostic::error("NX300", expr.span, "literal i64 fuera de rango")
                })?;
                Ok(ConstVal::I64(v))
            }
            ExprKind::FloatLit(raw) => {
                let v = parse_f64_literal(raw).ok_or_else(|| {
                    Diagnostic::error("NX300", expr.span, "literal f64 inválido o no finito")
                })?;
                Ok(ConstVal::F64(v.to_bits()))
            }
            ExprKind::BoolLit(b) => Ok(ConstVal::Bool(*b)),
            ExprKind::StringLit(s) => Ok(ConstVal::String(s.clone())),
            ExprKind::Ident(name) => self.consts.get(name).cloned().ok_or_else(|| {
                Diagnostic::error(
                    "NX300",
                    expr.span,
                    format!("constante no definida en expresión constante: '{name}'"),
                )
            }),
            ExprKind::Unary { op, operand } => {
                let val = self.eval_const_expr(operand)?;
                match (op, val) {
                    (UnaryOp::Neg, ConstVal::I64(v)) => {
                        v.checked_neg().map(ConstVal::I64).ok_or_else(|| {
                            Diagnostic::error("NX300", expr.span, "overflow i64 en constante")
                        })
                    }
                    (UnaryOp::Neg, ConstVal::F64(bits)) => {
                        let f = -f64::from_bits(bits);
                        if !f.is_finite() {
                            return Err(Diagnostic::error(
                                "NX300",
                                expr.span,
                                "constante f64 no finita",
                            ));
                        }
                        Ok(ConstVal::F64(f.to_bits()))
                    }
                    (UnaryOp::Not, ConstVal::Bool(b)) => Ok(ConstVal::Bool(!b)),
                    _ => Err(Diagnostic::error(
                        "NX300",
                        expr.span,
                        "operador unario incompatible en expresión constante",
                    )),
                }
            }
            ExprKind::Binary { op, left, right } => {
                let lv = self.eval_const_expr(left)?;
                let rv = self.eval_const_expr(right)?;
                match (op, lv, rv) {
                    (BinaryOp::Add, ConstVal::I64(a), ConstVal::I64(b)) => {
                        a.checked_add(b).map(ConstVal::I64).ok_or_else(|| {
                            Diagnostic::error("NX300", expr.span, "overflow i64 en constante")
                        })
                    }
                    (BinaryOp::Sub, ConstVal::I64(a), ConstVal::I64(b)) => {
                        a.checked_sub(b).map(ConstVal::I64).ok_or_else(|| {
                            Diagnostic::error("NX300", expr.span, "overflow i64 en constante")
                        })
                    }
                    (BinaryOp::Mul, ConstVal::I64(a), ConstVal::I64(b)) => {
                        a.checked_mul(b).map(ConstVal::I64).ok_or_else(|| {
                            Diagnostic::error("NX300", expr.span, "overflow i64 en constante")
                        })
                    }
                    (BinaryOp::Div, ConstVal::I64(a), ConstVal::I64(b)) => {
                        a.checked_div(b).map(ConstVal::I64).ok_or_else(|| {
                            Diagnostic::error(
                                "NX300",
                                expr.span,
                                "división por cero u overflow i64 en constante",
                            )
                        })
                    }
                    (BinaryOp::Rem, ConstVal::I64(a), ConstVal::I64(b)) => {
                        a.checked_rem(b).map(ConstVal::I64).ok_or_else(|| {
                            Diagnostic::error(
                                "NX300",
                                expr.span,
                                "módulo por cero u overflow i64 en constante",
                            )
                        })
                    }
                    (BinaryOp::Add, ConstVal::String(a), ConstVal::String(b)) => {
                        Ok(ConstVal::String(format!("{a}{b}")))
                    }
                    (
                        op @ (BinaryOp::Add | BinaryOp::Sub | BinaryOp::Mul | BinaryOp::Div),
                        ConstVal::F64(ab),
                        ConstVal::F64(bb),
                    ) => {
                        let a = f64::from_bits(ab);
                        let b = f64::from_bits(bb);
                        let r = match op {
                            BinaryOp::Add => a + b,
                            BinaryOp::Sub => a - b,
                            BinaryOp::Mul => a * b,
                            _ => a / b,
                        };
                        if !r.is_finite() {
                            return Err(Diagnostic::error(
                                "NX300",
                                expr.span,
                                "resultado f64 no finito en expresión constante",
                            ));
                        }
                        Ok(ConstVal::F64(r.to_bits()))
                    }
                    (BinaryOp::And, ConstVal::Bool(a), ConstVal::Bool(b)) => {
                        Ok(ConstVal::Bool(a && b))
                    }
                    (BinaryOp::Or, ConstVal::Bool(a), ConstVal::Bool(b)) => {
                        Ok(ConstVal::Bool(a || b))
                    }
                    (BinaryOp::Eq, ConstVal::I64(a), ConstVal::I64(b)) => {
                        Ok(ConstVal::Bool(a == b))
                    }
                    (BinaryOp::Ne, ConstVal::I64(a), ConstVal::I64(b)) => {
                        Ok(ConstVal::Bool(a != b))
                    }
                    (BinaryOp::Lt, ConstVal::I64(a), ConstVal::I64(b)) => Ok(ConstVal::Bool(a < b)),
                    (BinaryOp::Le, ConstVal::I64(a), ConstVal::I64(b)) => {
                        Ok(ConstVal::Bool(a <= b))
                    }
                    (BinaryOp::Gt, ConstVal::I64(a), ConstVal::I64(b)) => Ok(ConstVal::Bool(a > b)),
                    (BinaryOp::Ge, ConstVal::I64(a), ConstVal::I64(b)) => {
                        Ok(ConstVal::Bool(a >= b))
                    }
                    (BinaryOp::Eq, ConstVal::Bool(a), ConstVal::Bool(b)) => {
                        Ok(ConstVal::Bool(a == b))
                    }
                    (BinaryOp::Ne, ConstVal::Bool(a), ConstVal::Bool(b)) => {
                        Ok(ConstVal::Bool(a != b))
                    }
                    (BinaryOp::Eq, ConstVal::String(a), ConstVal::String(b)) => {
                        Ok(ConstVal::Bool(a == b))
                    }
                    (BinaryOp::Ne, ConstVal::String(a), ConstVal::String(b)) => {
                        Ok(ConstVal::Bool(a != b))
                    }
                    _ => Err(Diagnostic::error(
                        "NX300",
                        expr.span,
                        "operación binaria incompatible en expresión constante",
                    )),
                }
            }
            _ => Err(Diagnostic::error(
                "NX300",
                expr.span,
                "la expresión en declaración 'const' debe ser evaluable en tiempo de compilación",
            )),
        }
    }

    fn parse_effects(
        &self,
        owner: &str,
        effects_raw: &[String],
        span: Span,
    ) -> Result<EffectSet, Diagnostic> {
        let mut effects = EffectSet::default();
        for eff_name in effects_raw {
            let Some(eff) = Effect::from_name(eff_name) else {
                return Err(Diagnostic::error(
                    "NX500",
                    span,
                    format!("efecto desconocido en '{owner}': '{eff_name}'"),
                ));
            };
            if !self.policy.allowed_capabilities.contains(&eff) {
                return Err(Diagnostic::error(
                    "NX500",
                    span,
                    format!(
                        "'{owner}' declara efecto '{}' no concedido por el manifiesto",
                        eff.as_str()
                    ),
                ));
            }
            effects.insert(eff);
        }
        Ok(effects)
    }

    fn resolve_type_ref(&mut self, t: &TypeRef) -> Result<TypeId, Diagnostic> {
        if t.args.is_empty() {
            if let Some(&sub) = self.type_subst.get(&t.name) {
                return Ok(sub);
            }
        }
        match (t.name.as_str(), t.args.as_slice()) {
            ("i64" | "Int", []) => Ok(TypeId::I64),
            ("f64" | "Float", []) => Ok(TypeId::F64),
            ("bool" | "Bool", []) => Ok(TypeId::Bool),
            ("String", []) => Ok(TypeId::String),
            ("Bytes", []) => Ok(TypeId::Bytes),
            ("CancelToken", []) => Ok(TypeId::CancelToken),
            ("Unit", []) => Ok(TypeId::Unit),
            ("__Tuple", elems) if (2..=4).contains(&elems.len()) => {
                let mut resolved = Vec::with_capacity(elems.len());
                for e in elems {
                    resolved.push(self.resolve_type_ref(e)?);
                }
                let sid = self.intern_tuple_struct(&resolved, t.span);
                Ok(TypeId::Struct(sid))
            }
            ("Option", [inner]) => match self.resolve_type_ref(inner)? {
                TypeId::I64 => Ok(TypeId::OptionI64),
                TypeId::F64 => Ok(TypeId::OptionF64),
                TypeId::Bool => Ok(TypeId::OptionBool),
                TypeId::String => Ok(TypeId::OptionString),
                TypeId::Struct(sid) => Ok(TypeId::OptionStruct(sid)),
                TypeId::Enum(eid) => Ok(TypeId::OptionEnum(eid)),
                _ => Err(Diagnostic::error(
                    "NX300",
                    t.span,
                    "Option soporta Option<i64>, Option<f64>, Option<bool>, Option<String>, Option<Struct> y Option<Enum>",
                )),
            },
            ("Result", [ok_t, err_t]) => {
                if self.resolve_type_ref(err_t)? != TypeId::String {
                    return Err(Diagnostic::error(
                        "NX300",
                        t.span,
                        "Result soporta tipo de error String (Result<i64|String|Struct, String>)",
                    ));
                }
                match self.resolve_type_ref(ok_t)? {
                    TypeId::I64 => Ok(TypeId::ResultI64),
                    TypeId::F64 => Ok(TypeId::ResultF64),
                    TypeId::Bool => Ok(TypeId::ResultBool),
                    TypeId::String => Ok(TypeId::ResultString),
                    TypeId::Struct(sid) => Ok(TypeId::ResultStruct(sid)),
                    TypeId::Enum(eid) => Ok(TypeId::ResultEnum(eid)),
                    _ => Err(Diagnostic::error(
                        "NX300",
                        t.span,
                        "Result soporta Result<i64|f64|bool|String|Struct|Enum, String>",
                    )),
                }
            }
            ("List", [inner]) => match self.resolve_type_ref(inner)? {
                TypeId::I64 => Ok(TypeId::ListI64),
                TypeId::F64 => Ok(TypeId::ListF64),
                TypeId::Bool => Ok(TypeId::ListBool),
                TypeId::String => Ok(TypeId::ListString),
                TypeId::Struct(sid) => Ok(TypeId::ListStruct(sid)),
                TypeId::Enum(eid) => Ok(TypeId::ListEnum(eid)),
                _ => Err(Diagnostic::error(
                    "NX300",
                    t.span,
                    "List soporta List<i64>, List<f64>, List<bool>, List<String>, List<Struct> y List<Enum>",
                )),
            },
            ("Map", [k_t, v_t]) => {
                if self.resolve_type_ref(k_t)? != TypeId::String {
                    return Err(Diagnostic::error(
                        "NX300",
                        t.span,
                        "Map requiere clave String (Map<String, i64|f64|bool|String>)",
                    ));
                }
                match self.resolve_type_ref(v_t)? {
                    TypeId::I64 => Ok(TypeId::MapStringI64),
                    TypeId::F64 => Ok(TypeId::MapStringF64),
                    TypeId::Bool => Ok(TypeId::MapStringBool),
                    TypeId::String => Ok(TypeId::MapStringString),
                    _ => Err(Diagnostic::error(
                        "NX300",
                        t.span,
                        "Map soporta Map<String, i64>, Map<String, f64>, Map<String, bool> y Map<String, String>",
                    )),
                }
            }
            ("Channel", [inner]) => match self.resolve_type_ref(inner)? {
                TypeId::I64 => Ok(TypeId::ChannelI64),
                TypeId::String => Ok(TypeId::ChannelString),
                _ => Err(Diagnostic::error(
                    "NX300",
                    t.span,
                    "Channel soporta Channel<i64> y Channel<String>",
                )),
            },
            (name, []) if self.type_aliases.contains_key(name) => {
                if !self.resolving_aliases.insert(name.to_string()) {
                    return Err(Diagnostic::error(
                        "NX300",
                        t.span,
                        format!("alias de tipo cíclico detectado: '{name}'"),
                    ));
                }
                let target = self.type_aliases[name].clone();
                let res = self.resolve_type_ref(&target);
                self.resolving_aliases.remove(name);
                res
            }
            (name, []) if self.struct_names.contains_key(name) => {
                Ok(TypeId::Struct(self.struct_names[name]))
            }
            (name, []) if self.enum_names.contains_key(name) => {
                Ok(TypeId::Enum(self.enum_names[name]))
            }
            (name, args) if self.generic_structs.contains_key(name) => {
                let mut resolved_args = Vec::with_capacity(args.len());
                for a in args {
                    resolved_args.push(self.resolve_type_ref(a)?);
                }
                let sid = self.instantiate_generic_struct(name, resolved_args, t.span)?;
                Ok(TypeId::Struct(sid))
            }
            (name, args) if self.generic_enums.contains_key(name) => {
                let mut resolved_args = Vec::with_capacity(args.len());
                for a in args {
                    resolved_args.push(self.resolve_type_ref(a)?);
                }
                let eid = self.instantiate_generic_enum(name, resolved_args, t.span)?;
                Ok(TypeId::Enum(eid))
            }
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

    fn instantiate_generic_struct(
        &mut self,
        name: &str,
        type_args: Vec<TypeId>,
        span: Span,
    ) -> Result<StructId, Diagnostic> {
        let key = (name.to_string(), type_args.clone());
        if let Some(&existing) = self.struct_instantiations.get(&key) {
            return Ok(existing);
        }
        let decl = self.generic_structs.get(name).cloned().ok_or_else(|| {
            Diagnostic::error(
                "NX300",
                span,
                format!("struct genérico no definido: '{name}'"),
            )
        })?;
        if decl.type_params.len() != type_args.len() {
            return Err(Diagnostic::error(
                "NX300",
                span,
                format!(
                    "struct '{}' espera {} parámetros genéricos, se recibieron {}",
                    name,
                    decl.type_params.len(),
                    type_args.len()
                ),
            ));
        }
        let mut next_subst = HashMap::new();
        for (tp, &ty) in decl.type_params.iter().zip(type_args.iter()) {
            if let Some(ref bound) = tp.bound {
                if !self.implemented_traits.contains(&(ty, bound.clone())) {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        format!(
                            "el tipo '{}' no implementa el trait requerido '{bound}'",
                            ty.display_name()
                        ),
                    ));
                }
            }
            next_subst.insert(tp.name.clone(), ty);
        }
        let sid = StructId(self.structs.len() as u32);
        let mangled = format!("{name}__mono_{}", sid.0);
        self.struct_instantiations.insert(key, sid);
        self.struct_instantiation_args
            .insert(sid, (name.to_string(), type_args));
        self.structs.push(HirStruct {
            id: sid,
            name: mangled,
            fields: Vec::new(),
            span: decl.span,
        });

        let saved_subst = std::mem::replace(&mut self.type_subst, next_subst);
        let mut fields = Vec::with_capacity(decl.fields.len());
        let mut seen = BTreeSet::new();
        for f in &decl.fields {
            if !seen.insert(f.name.clone()) {
                self.type_subst = saved_subst;
                return Err(Diagnostic::error(
                    "NX300",
                    f.span,
                    format!("campo duplicado '{}' en struct '{name}'", f.name),
                ));
            }
            match self.resolve_type_ref(&f.ty) {
                Ok(fty) => fields.push((f.name.clone(), fty)),
                Err(d) => {
                    self.type_subst = saved_subst;
                    return Err(d);
                }
            }
        }
        self.type_subst = saved_subst;
        self.structs[sid.0 as usize].fields = fields;
        self.ensure_generic_impls_for(TypeId::Struct(sid), span)?;
        Ok(sid)
    }

    fn instantiate_generic_enum(
        &mut self,
        name: &str,
        type_args: Vec<TypeId>,
        span: Span,
    ) -> Result<EnumId, Diagnostic> {
        let key = (name.to_string(), type_args.clone());
        if let Some(&existing) = self.enum_instantiations.get(&key) {
            return Ok(existing);
        }
        let decl = self.generic_enums.get(name).cloned().ok_or_else(|| {
            Diagnostic::error(
                "NX300",
                span,
                format!("enum genérico no definido: '{name}'"),
            )
        })?;
        if decl.type_params.len() != type_args.len() {
            return Err(Diagnostic::error(
                "NX300",
                span,
                format!(
                    "enum '{}' espera {} parámetros genéricos, se recibieron {}",
                    name,
                    decl.type_params.len(),
                    type_args.len()
                ),
            ));
        }
        let mut next_subst = HashMap::new();
        for (tp, &ty) in decl.type_params.iter().zip(type_args.iter()) {
            if let Some(ref bound) = tp.bound {
                if !self.implemented_traits.contains(&(ty, bound.clone())) {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        format!(
                            "el tipo '{}' no implementa el trait requerido '{bound}'",
                            ty.display_name()
                        ),
                    ));
                }
            }
            next_subst.insert(tp.name.clone(), ty);
        }
        let eid = EnumId(self.enums.len() as u32);
        self.enum_instantiations.insert(key, eid);
        self.enum_instantiation_args
            .insert(eid, (name.to_string(), type_args));
        self.enums.push(HirEnum {
            id: eid,
            name: name.to_string(),
            variants: Vec::new(),
            span: decl.span,
        });

        let saved_subst = std::mem::replace(&mut self.type_subst, next_subst);
        let mut variants = Vec::with_capacity(decl.variants.len());
        let mut seen = BTreeSet::new();
        for v in &decl.variants {
            if !seen.insert(v.name.clone()) {
                self.type_subst = saved_subst;
                return Err(Diagnostic::error(
                    "NX300",
                    v.span,
                    format!("variante duplicada '{}' en enum '{name}'", v.name),
                ));
            }
            let payload = match &v.payload {
                Some(pty) => match self.resolve_type_ref(pty) {
                    Ok(resolved) => {
                        if resolved == TypeId::Enum(eid) {
                            self.type_subst = saved_subst;
                            return Err(Diagnostic::error(
                                "NX300",
                                v.span,
                                format!("enum recursivo directo no permitido en '{name}'"),
                            ));
                        }
                        Some(resolved)
                    }
                    Err(d) => {
                        self.type_subst = saved_subst;
                        return Err(d);
                    }
                },
                None => None,
            };
            variants.push(HirEnumVariant {
                name: v.name.clone(),
                payload,
            });
        }
        self.type_subst = saved_subst;
        self.enums[eid.0 as usize].variants = variants;
        self.ensure_generic_impls_for(TypeId::Enum(eid), span)?;
        Ok(eid)
    }

    #[inline(never)]
    fn ensure_generic_impls_for(
        &mut self,
        concrete_ty: TypeId,
        span: Span,
    ) -> Result<(), Diagnostic> {
        if self.generic_impls.is_empty() {
            return Ok(());
        }
        let (base_name, type_args) = match concrete_ty {
            TypeId::Struct(sid) => {
                let Some((b, a)) = self.struct_instantiation_args.get(&sid) else {
                    return Ok(());
                };
                (b.clone(), a.clone())
            }
            TypeId::Enum(eid) => {
                let Some((b, a)) = self.enum_instantiation_args.get(&eid) else {
                    return Ok(());
                };
                (b.clone(), a.clone())
            }
            _ => return Ok(()),
        };

        let impl_count = self.generic_impls.len();
        for imp_idx in 0..impl_count {
            if self
                .generic_impl_instantiated
                .contains(&(imp_idx, concrete_ty))
            {
                continue;
            }
            let imp = self.generic_impls[imp_idx].clone();
            if imp.target_type != base_name || imp.target_type_args.len() != type_args.len() {
                continue;
            }
            let param_names: HashSet<String> =
                imp.type_params.iter().map(|tp| tp.name.clone()).collect();
            let mut inferred = HashMap::new();
            let mut matched = true;
            for (pat, &arg_ty) in imp.target_type_args.iter().zip(type_args.iter()) {
                if self
                    .unify_type_ref(pat, arg_ty, &param_names, &mut inferred, span)
                    .is_err()
                {
                    matched = false;
                    break;
                }
            }
            if !matched || inferred.len() != imp.type_params.len() {
                continue;
            }
            // Conditional trait bounds on `impl<T: Trait>`: skip if type_arg does not implement bound
            let mut bounds_ok = true;
            for tp in &imp.type_params {
                if let Some(ref bound) = tp.bound {
                    let Some(&ty) = inferred.get(&tp.name) else {
                        bounds_ok = false;
                        break;
                    };
                    if !self.implemented_traits.contains(&(ty, bound.clone())) {
                        bounds_ok = false;
                        break;
                    }
                }
            }
            if !bounds_ok {
                continue;
            }

            self.generic_impl_instantiated
                .insert((imp_idx, concrete_ty));

            let saved_subst = std::mem::replace(&mut self.type_subst, inferred);
            let saved_scopes = std::mem::replace(&mut self.scopes, vec![HashMap::new()]);
            let saved_loop = self.loop_depth;
            let saved_scope_depth = self.scope_depth;
            let saved_spawn_floor = self.spawn_symbol_floor;
            let saved_ret = self.current_return_type;
            self.loop_depth = 0;
            self.scope_depth = 0;
            self.spawn_symbol_floor = None;
            self.current_return_type = None;

            let res = self.instantiate_one_generic_impl(&imp, concrete_ty);

            self.type_subst = saved_subst;
            self.scopes = saved_scopes;
            self.loop_depth = saved_loop;
            self.scope_depth = saved_scope_depth;
            self.spawn_symbol_floor = saved_spawn_floor;
            self.current_return_type = saved_ret;

            res?;
        }
        Ok(())
    }

    #[inline(never)]
    fn instantiate_one_generic_impl(
        &mut self,
        imp: &ImplDecl,
        target_ty: TypeId,
    ) -> Result<(), Diagnostic> {
        let mut impl_method_sigs: HashMap<String, (Vec<TypeId>, Vec<bool>, TypeId)> =
            HashMap::new();
        let mut entries: Vec<(String, FnSig, &FnDecl)> = Vec::new();

        for m in &imp.methods {
            if self.method_sigs.contains_key(&(target_ty, m.name.clone())) {
                return Err(Diagnostic::error(
                    "NX300",
                    m.span,
                    format!("método duplicado '{}::{}'", imp.target_type, m.name),
                ));
            }
            let mut params = Vec::with_capacity(m.params.len());
            let mut param_inouts = Vec::with_capacity(m.params.len());
            for p in &m.params {
                params.push(self.resolve_type_ref(&p.ty)?);
                param_inouts.push(p.is_inout);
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
                Some(t) => self.resolve_type_ref(t)?,
                None => TypeId::Unit,
            };
            let fn_id = FnId(self.hir_functions.len() as u32);
            self.hir_functions.push(None);
            let full_name = format!("{}__mono_{}::{}", imp.target_type, fn_id.0, m.name);
            let effects = self.parse_effects(&full_name, &m.effects, m.span)?;
            let sig = FnSig {
                id: fn_id,
                params: params.clone(),
                param_inouts: param_inouts.clone(),
                return_type,
                effects,
            };
            self.method_sigs
                .insert((target_ty, m.name.clone()), sig.clone());
            impl_method_sigs.insert(m.name.clone(), (params, param_inouts, return_type));
            entries.push((full_name, sig, m));
        }

        if let Some(ref trait_name) = imp.trait_name {
            let Some(tr_decl) = self.traits.get(trait_name).cloned() else {
                return Err(Diagnostic::error(
                    "NX300",
                    imp.span,
                    format!("trait no definido: '{trait_name}'"),
                ));
            };
            if !self
                .implemented_traits
                .insert((target_ty, trait_name.clone()))
            {
                return Err(Diagnostic::error(
                    "NX300",
                    imp.span,
                    format!(
                        "implementación duplicada de trait '{trait_name}' para '{}'",
                        imp.target_type
                    ),
                ));
            }
            for req in &tr_decl.methods {
                let Some((got_params, got_inouts, got_ret)) = impl_method_sigs.get(&req.name)
                else {
                    return Err(Diagnostic::error(
                        "NX300",
                        imp.span,
                        format!(
                            "falta implementar método '{}' del trait '{trait_name}' para '{}'",
                            req.name, imp.target_type
                        ),
                    ));
                };
                let mut exp_params = Vec::with_capacity(req.params.len());
                let mut exp_inouts = Vec::with_capacity(req.params.len());
                for p in &req.params {
                    if p.ty.name == "Self" && p.ty.args.is_empty() {
                        exp_params.push(target_ty);
                    } else {
                        exp_params.push(self.resolve_type_ref(&p.ty)?);
                    }
                    exp_inouts.push(p.is_inout);
                }
                let exp_ret = match &req.return_type {
                    Some(t) if t.name == "Self" && t.args.is_empty() => target_ty,
                    Some(t) => self.resolve_type_ref(t)?,
                    None => TypeId::Unit,
                };
                if *got_params != exp_params || *got_inouts != exp_inouts || *got_ret != exp_ret {
                    return Err(Diagnostic::error(
                        "NX300",
                        imp.span,
                        format!(
                            "la firma de '{}::{}' no coincide con el trait '{trait_name}'",
                            imp.target_type, req.name
                        ),
                    ));
                }
            }
        }

        for (full_name, sig, m) in entries {
            let slot = sig.id.0 as usize;
            let hir_fn = self.analyze_fn_with_sig(m, sig, full_name)?;
            self.hir_functions[slot] = Some(hir_fn);
        }
        Ok(())
    }

    fn unify_type_ref(
        &self,
        pattern: &TypeRef,
        concrete: TypeId,
        param_names: &HashSet<String>,
        inferred: &mut HashMap<String, TypeId>,
        span: Span,
    ) -> Result<(), Diagnostic> {
        if pattern.args.is_empty() && param_names.contains(&pattern.name) {
            if let Some(&prev) = inferred.get(&pattern.name) {
                if prev != concrete {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        format!(
                            "conflicto de tipo genérico '{}': '{}' vs '{}'",
                            pattern.name,
                            prev.display_name(),
                            concrete.display_name()
                        ),
                    ));
                }
            } else {
                inferred.insert(pattern.name.clone(), concrete);
            }
            return Ok(());
        }
        if !pattern.args.is_empty() {
            match (pattern.name.as_str(), pattern.args.as_slice(), concrete) {
                ("Option", [inner], TypeId::OptionI64) => {
                    self.unify_type_ref(inner, TypeId::I64, param_names, inferred, span)?;
                }
                ("Option", [inner], TypeId::OptionF64) => {
                    self.unify_type_ref(inner, TypeId::F64, param_names, inferred, span)?;
                }
                ("Option", [inner], TypeId::OptionBool) => {
                    self.unify_type_ref(inner, TypeId::Bool, param_names, inferred, span)?;
                }
                ("Option", [inner], TypeId::OptionString) => {
                    self.unify_type_ref(inner, TypeId::String, param_names, inferred, span)?;
                }
                ("Option", [inner], TypeId::OptionStruct(sid)) => {
                    self.unify_type_ref(inner, TypeId::Struct(sid), param_names, inferred, span)?;
                }
                ("Option", [inner], TypeId::OptionEnum(eid)) => {
                    self.unify_type_ref(inner, TypeId::Enum(eid), param_names, inferred, span)?;
                }
                ("Result", [ok_t, err_t], TypeId::ResultI64) => {
                    self.unify_type_ref(ok_t, TypeId::I64, param_names, inferred, span)?;
                    self.unify_type_ref(err_t, TypeId::String, param_names, inferred, span)?;
                }
                ("Result", [ok_t, err_t], TypeId::ResultF64) => {
                    self.unify_type_ref(ok_t, TypeId::F64, param_names, inferred, span)?;
                    self.unify_type_ref(err_t, TypeId::String, param_names, inferred, span)?;
                }
                ("Result", [ok_t, err_t], TypeId::ResultBool) => {
                    self.unify_type_ref(ok_t, TypeId::Bool, param_names, inferred, span)?;
                    self.unify_type_ref(err_t, TypeId::String, param_names, inferred, span)?;
                }
                ("Result", [ok_t, err_t], TypeId::ResultString) => {
                    self.unify_type_ref(ok_t, TypeId::String, param_names, inferred, span)?;
                    self.unify_type_ref(err_t, TypeId::String, param_names, inferred, span)?;
                }
                ("Result", [ok_t, err_t], TypeId::ResultStruct(sid)) => {
                    self.unify_type_ref(ok_t, TypeId::Struct(sid), param_names, inferred, span)?;
                    self.unify_type_ref(err_t, TypeId::String, param_names, inferred, span)?;
                }
                ("Result", [ok_t, err_t], TypeId::ResultEnum(eid)) => {
                    self.unify_type_ref(ok_t, TypeId::Enum(eid), param_names, inferred, span)?;
                    self.unify_type_ref(err_t, TypeId::String, param_names, inferred, span)?;
                }
                ("List", [inner], TypeId::ListI64) => {
                    self.unify_type_ref(inner, TypeId::I64, param_names, inferred, span)?;
                }
                ("List", [inner], TypeId::ListF64) => {
                    self.unify_type_ref(inner, TypeId::F64, param_names, inferred, span)?;
                }
                ("List", [inner], TypeId::ListBool) => {
                    self.unify_type_ref(inner, TypeId::Bool, param_names, inferred, span)?;
                }
                ("List", [inner], TypeId::ListString) => {
                    self.unify_type_ref(inner, TypeId::String, param_names, inferred, span)?;
                }
                ("List", [inner], TypeId::ListStruct(sid)) => {
                    self.unify_type_ref(inner, TypeId::Struct(sid), param_names, inferred, span)?;
                }
                ("List", [inner], TypeId::ListEnum(eid)) => {
                    self.unify_type_ref(inner, TypeId::Enum(eid), param_names, inferred, span)?;
                }
                ("Map", [k_t, v_t], TypeId::MapStringI64) => {
                    self.unify_type_ref(k_t, TypeId::String, param_names, inferred, span)?;
                    self.unify_type_ref(v_t, TypeId::I64, param_names, inferred, span)?;
                }
                ("Map", [k_t, v_t], TypeId::MapStringF64) => {
                    self.unify_type_ref(k_t, TypeId::String, param_names, inferred, span)?;
                    self.unify_type_ref(v_t, TypeId::F64, param_names, inferred, span)?;
                }
                ("Map", [k_t, v_t], TypeId::MapStringBool) => {
                    self.unify_type_ref(k_t, TypeId::String, param_names, inferred, span)?;
                    self.unify_type_ref(v_t, TypeId::Bool, param_names, inferred, span)?;
                }
                ("Map", [k_t, v_t], TypeId::MapStringString) => {
                    self.unify_type_ref(k_t, TypeId::String, param_names, inferred, span)?;
                    self.unify_type_ref(v_t, TypeId::String, param_names, inferred, span)?;
                }
                ("Channel", [inner], TypeId::ChannelI64) => {
                    self.unify_type_ref(inner, TypeId::I64, param_names, inferred, span)?;
                }
                ("Channel", [inner], TypeId::ChannelString) => {
                    self.unify_type_ref(inner, TypeId::String, param_names, inferred, span)?;
                }
                (_, _, TypeId::Struct(sid)) => {
                    if let Some((gname, gargs)) = self.struct_instantiation_args.get(&sid) {
                        if gname == &pattern.name && gargs.len() == pattern.args.len() {
                            for (p_arg, &c_arg) in pattern.args.iter().zip(gargs.iter()) {
                                self.unify_type_ref(p_arg, c_arg, param_names, inferred, span)?;
                            }
                        }
                    }
                }
                (_, _, TypeId::Enum(eid)) => {
                    if let Some((gname, gargs)) = self.enum_instantiation_args.get(&eid) {
                        if gname == &pattern.name && gargs.len() == pattern.args.len() {
                            for (p_arg, &c_arg) in pattern.args.iter().zip(gargs.iter()) {
                                self.unify_type_ref(p_arg, c_arg, param_names, inferred, span)?;
                            }
                        }
                    }
                }
                _ => {}
            }
        }
        Ok(())
    }

    fn instantiate_generic_fn(
        &mut self,
        name: &str,
        type_args: Vec<TypeId>,
        span: Span,
    ) -> Result<FnSig, Diagnostic> {
        let key = (name.to_string(), type_args.clone());
        if let Some(existing) = self.fn_instantiations.get(&key).cloned() {
            return Ok(existing);
        }
        let decl = self.generic_fns.get(name).cloned().ok_or_else(|| {
            Diagnostic::error(
                "NX300",
                span,
                format!("función genérica no definida: '{name}'"),
            )
        })?;
        if decl.type_params.len() != type_args.len() {
            return Err(Diagnostic::error(
                "NX300",
                span,
                format!(
                    "función genérica '{name}' espera {} tipos, se infirieron {}",
                    decl.type_params.len(),
                    type_args.len()
                ),
            ));
        }
        let mut next_subst = HashMap::new();
        for (tp, &ty) in decl.type_params.iter().zip(type_args.iter()) {
            if let Some(ref bound) = tp.bound {
                if !self.implemented_traits.contains(&(ty, bound.clone())) {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        format!(
                            "el tipo '{}' no implementa el trait '{bound}' requerido por '{name}'",
                            ty.display_name()
                        ),
                    ));
                }
            }
            next_subst.insert(tp.name.clone(), ty);
        }

        let saved_subst = std::mem::replace(&mut self.type_subst, next_subst);
        let mut params = Vec::with_capacity(decl.params.len());
        let mut param_inouts = Vec::with_capacity(decl.params.len());
        for p in &decl.params {
            match self.resolve_type_ref(&p.ty) {
                Ok(pt) => {
                    params.push(pt);
                    param_inouts.push(p.is_inout);
                }
                Err(d) => {
                    self.type_subst = saved_subst;
                    return Err(d);
                }
            }
        }
        let return_type = match &decl.return_type {
            Some(t) => match self.resolve_type_ref(t) {
                Ok(rt) => rt,
                Err(d) => {
                    self.type_subst = saved_subst;
                    return Err(d);
                }
            },
            None => TypeId::Unit,
        };
        let effects = match self.parse_effects(name, &decl.effects, decl.span) {
            Ok(e) => e,
            Err(d) => {
                self.type_subst = saved_subst;
                return Err(d);
            }
        };

        let fn_id = FnId(self.hir_functions.len() as u32);
        self.hir_functions.push(None);
        let sig = FnSig {
            id: fn_id,
            params,
            param_inouts,
            return_type,
            effects,
        };
        self.fn_instantiations.insert(key, sig.clone());

        let saved_scopes = std::mem::replace(&mut self.scopes, vec![HashMap::new()]);
        let saved_loop = self.loop_depth;
        let saved_scope_depth = self.scope_depth;
        let saved_spawn_floor = self.spawn_symbol_floor;
        self.loop_depth = 0;
        self.scope_depth = 0;
        self.spawn_symbol_floor = None;
        let full_name = format!("{name}__mono_{}", fn_id.0);
        let res = self.analyze_fn_with_sig(&decl, sig.clone(), full_name);
        self.loop_depth = saved_loop;
        self.scope_depth = saved_scope_depth;
        self.spawn_symbol_floor = saved_spawn_floor;
        self.scopes = saved_scopes;
        self.type_subst = saved_subst;

        let hir_fn = res?;
        self.hir_functions[fn_id.0 as usize] = Some(hir_fn);
        Ok(sig)
    }
    fn check_no_spawn_mutation(&self, sid: SymbolId, span: Span) -> Result<(), Diagnostic> {
        if let Some(floor) = self.spawn_symbol_floor {
            if sid.0 < floor {
                let name = &self.symbols[sid.0 as usize].name;
                return Err(Diagnostic::error(
                    "NX400",
                    span,
                    format!(
                        "carrera de datos prevenida: no se puede mutar variable externa '{name}' dentro de 'spawn'; usa Channel<i64>"
                    ),
                ));
            }
        }
        Ok(())
    }

    fn check_inout_aliasing(&self, args: &[HirExpr], call_span: Span) -> Result<(), Diagnostic> {
        let mut inout_sids: HashSet<SymbolId> = HashSet::new();
        for arg in args {
            if let HirExprKind::InoutVar(sid) = arg.kind {
                if !inout_sids.insert(sid) {
                    let name = &self.symbols[sid.0 as usize].name;
                    return Err(Diagnostic::error(
                        "NX400",
                        arg.span,
                        format!(
                            "doble préstamo mutable exclusivo (alias 'inout') prohibido sobre variable '{name}'"
                        ),
                    ));
                }
            }
        }
        if inout_sids.is_empty() {
            return Ok(());
        }
        for arg in args {
            if matches!(arg.kind, HirExprKind::InoutVar(_)) {
                continue;
            }
            let mut read_sids = HashSet::new();
            collect_hir_expr_vars(arg, &mut read_sids);
            for sid in read_sids {
                if inout_sids.contains(&sid) {
                    let name = &self.symbols[sid.0 as usize].name;
                    return Err(Diagnostic::error(
                        "NX400",
                        call_span,
                        format!(
                            "conflicto de préstamo: variable '{name}' prestada como 'inout' y leída simultáneamente en la misma llamada"
                        ),
                    ));
                }
            }
        }
        Ok(())
    }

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

    fn undefined_ident_error(&self, span: Span, name: &str) -> Diagnostic {
        let diag = Diagnostic::error("NX300", span, format!("nombre no definido: '{name}'"));
        let candidates = self
            .scopes
            .iter()
            .flat_map(|s| s.keys().map(String::as_str))
            .chain(self.consts.keys().map(String::as_str));
        if let Some(cand) = did_you_mean(name, candidates) {
            diag.with_help(format!("¿quisiste decir '{cand}'?"))
        } else {
            diag
        }
    }

    fn undefined_fn_error(&self, span: Span, callee: &str) -> Diagnostic {
        let diag = Diagnostic::error("NX300", span, format!("función no definida: '{callee}'"));
        let candidates = self
            .fn_sigs
            .keys()
            .map(String::as_str)
            .chain(self.generic_fns.keys().map(String::as_str))
            .chain(KNOWN_BUILTINS.iter().copied());
        if let Some(cand) = did_you_mean(callee, candidates) {
            diag.with_help(format!("¿quisiste decir '{cand}'?"))
        } else {
            diag
        }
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
        let saved_ret = self.current_return_type.replace(sig.return_type);
        let mut params = Vec::with_capacity(f.params.len());
        for (p, (&pty, &is_inout)) in f
            .params
            .iter()
            .zip(sig.params.iter().zip(sig.param_inouts.iter()))
        {
            let sid = match self.define_symbol(p.name.clone(), pty, is_inout, p.span) {
                Ok(s) => s,
                Err(d) => {
                    self.current_return_type = saved_ret;
                    self.pop_scope();
                    return Err(d);
                }
            };
            params.push((sid, pty));
        }

        let mut requires = Vec::with_capacity(f.requires.len());
        for req in &f.requires {
            let hr = match self.analyze_expr(req) {
                Ok(e) => e,
                Err(d) => {
                    self.current_return_type = saved_ret;
                    self.pop_scope();
                    return Err(d);
                }
            };
            if let Some(impure) = self.find_impure_effect(&hr) {
                self.current_return_type = saved_ret;
                self.pop_scope();
                return Err(Diagnostic::error(
                    "NX500",
                    req.span,
                    format!(
                        "contrato 'requires' debe ser puro (efecto '{}' no permitido)",
                        impure.as_str()
                    ),
                ));
            }
            if hr.ty != TypeId::Bool {
                self.current_return_type = saved_ret;
                self.pop_scope();
                return Err(Diagnostic::error(
                    "NX300",
                    req.span,
                    format!(
                        "contrato 'requires' debe ser bool (recibido '{}')",
                        hr.ty.display_name()
                    ),
                ));
            }
            if matches!(hr.kind, HirExprKind::BoolLit(false)) {
                self.current_return_type = saved_ret;
                self.pop_scope();
                return Err(Diagnostic::error(
                    "NX300",
                    req.span,
                    format!("precondición 'requires' insatisfacible (siempre falsa) en '{display_name}'"),
                ));
            }
            requires.push(hr);
        }

        let mut ensures = Vec::with_capacity(f.ensures.len());
        let mut result_symbol = None;
        if !f.ensures.is_empty() {
            self.push_scope();
            if sig.return_type != TypeId::Unit {
                match self.define_symbol("result".to_string(), sig.return_type, false, f.span) {
                    Ok(rsid) => result_symbol = Some(rsid),
                    Err(d) => {
                        self.pop_scope();
                        self.current_return_type = saved_ret;
                        self.pop_scope();
                        return Err(d);
                    }
                }
            }
            for ens in &f.ensures {
                let he = match self.analyze_expr(ens) {
                    Ok(e) => e,
                    Err(d) => {
                        self.pop_scope();
                        self.current_return_type = saved_ret;
                        self.pop_scope();
                        return Err(d);
                    }
                };
                if let Some(impure) = self.find_impure_effect(&he) {
                    self.pop_scope();
                    self.current_return_type = saved_ret;
                    self.pop_scope();
                    return Err(Diagnostic::error(
                        "NX500",
                        ens.span,
                        format!(
                            "contrato 'ensures' debe ser puro (efecto '{}' no permitido)",
                            impure.as_str()
                        ),
                    ));
                }
                if he.ty != TypeId::Bool {
                    self.pop_scope();
                    self.current_return_type = saved_ret;
                    self.pop_scope();
                    return Err(Diagnostic::error(
                        "NX300",
                        ens.span,
                        format!(
                            "contrato 'ensures' debe ser bool (recibido '{}')",
                            he.ty.display_name()
                        ),
                    ));
                }
                ensures.push(he);
            }
            self.pop_scope();
        }

        let mut body = Vec::with_capacity(f.body.statements.len() + f.params.len());
        for (p, &(param_sid, pty)) in f.params.iter().zip(params.iter()) {
            let Some(pat) = &p.destructure else {
                continue;
            };
            let TypeId::Struct(sid) = pty else {
                self.current_return_type = saved_ret;
                self.pop_scope();
                return Err(Diagnostic::error(
                    "NX300",
                    p.span,
                    format!(
                        "desestructuración de parámetro '{} {{ ... }}' requiere struct (recibido '{}')",
                        pat.struct_name,
                        pty.display_name()
                    ),
                ));
            };
            let st_info = self.structs[sid.0 as usize].clone();
            if st_info.name.starts_with("__Tuple") {
                self.current_return_type = saved_ret;
                self.pop_scope();
                return Err(Diagnostic::error(
                    "NX300",
                    p.span,
                    format!(
                        "desestructuración de struct '{}' en parámetro no es válida para tuplas",
                        pat.struct_name
                    ),
                ));
            }
            let mut name_matches = st_info.name == pat.struct_name;
            if !name_matches {
                if let Some((base_name, _)) = self.struct_instantiation_args.get(&sid) {
                    if base_name == &pat.struct_name {
                        name_matches = true;
                    }
                }
            }
            if !name_matches {
                if let Some(alias_ref) = self.type_aliases.get(&pat.struct_name).cloned() {
                    if let Ok(resolved) = self.resolve_type_ref(&alias_ref) {
                        if resolved == TypeId::Struct(sid) {
                            name_matches = true;
                        }
                    }
                }
            }
            if !name_matches {
                self.current_return_type = saved_ret;
                self.pop_scope();
                return Err(Diagnostic::error(
                    "NX300",
                    p.span,
                    format!(
                        "desestructuración de parámetro '{} {{ ... }}' incompatible con tipo '{}'",
                        pat.struct_name, st_info.name
                    ),
                ));
            }
            let mut seen_fields: HashSet<String> = HashSet::new();
            let mut seen_binds: HashSet<String> = HashSet::new();
            let mut resolved_fields: Vec<(String, bool, String, TypeId)> =
                Vec::with_capacity(pat.fields.len());
            for (fname, is_mut, bname) in &pat.fields {
                if !seen_fields.insert(fname.clone()) {
                    self.current_return_type = saved_ret;
                    self.pop_scope();
                    return Err(Diagnostic::error(
                        "NX300",
                        p.span,
                        format!(
                            "campo duplicado '{fname}' en desestructuración de parámetro de struct '{}'",
                            st_info.name
                        ),
                    ));
                }
                let Some((_, fty)) = st_info.fields.iter().find(|(n, _)| n == fname) else {
                    let diag = Diagnostic::error(
                        "NX300",
                        p.span,
                        format!(
                            "campo desconocido '{fname}' en desestructuración de parámetro de struct '{}'",
                            st_info.name
                        ),
                    );
                    let cands = st_info.fields.iter().map(|(n, _)| n.as_str());
                    let err = match did_you_mean(fname, cands) {
                        Some(c) => diag.with_help(format!("¿quisiste decir '{c}'?")),
                        None => diag,
                    };
                    self.current_return_type = saved_ret;
                    self.pop_scope();
                    return Err(err);
                };
                if bname != "_" {
                    if !seen_binds.insert(bname.clone()) {
                        self.current_return_type = saved_ret;
                        self.pop_scope();
                        return Err(Diagnostic::error(
                            "NX300",
                            p.span,
                            format!(
                                "identificador duplicado '{bname}' en desestructuración de parámetro"
                            ),
                        ));
                    }
                    if *fty == TypeId::Unit {
                        self.current_return_type = saved_ret;
                        self.pop_scope();
                        return Err(Diagnostic::error(
                            "NX300",
                            p.span,
                            "no se puede enlazar campo de struct de tipo Unit en parámetro",
                        ));
                    }
                }
                resolved_fields.push((fname.clone(), *is_mut, bname.clone(), *fty));
            }
            if !pat.has_rest && seen_fields.len() < st_info.fields.len() {
                self.current_return_type = saved_ret;
                self.pop_scope();
                return Err(Diagnostic::error(
                    "NX300",
                    p.span,
                    format!(
                        "la desestructuración de struct '{}' en parámetro omite campos (especifica todos o añade '..')",
                        st_info.name
                    ),
                ));
            }
            for (fname, is_mut, bname, fty) in resolved_fields {
                if bname == "_" {
                    continue;
                }
                let bsym = match self.define_symbol(bname, fty, is_mut, p.span) {
                    Ok(s) => s,
                    Err(d) => {
                        self.current_return_type = saved_ret;
                        self.pop_scope();
                        return Err(d);
                    }
                };
                body.push(HirStmt {
                    kind: HirStmtKind::Let {
                        symbol: bsym,
                        ty: fty,
                        mutable: is_mut,
                        expr: HirExpr {
                            kind: HirExprKind::FieldAccess {
                                target: Box::new(HirExpr {
                                    kind: HirExprKind::Var(param_sid),
                                    ty: TypeId::Struct(sid),
                                    span: p.span,
                                }),
                                struct_id: sid,
                                field: fname,
                            },
                            ty: fty,
                            span: p.span,
                        },
                    },
                    span: p.span,
                });
            }
        }
        for stmt in &f.body.statements {
            if let Err(d) = self.analyze_stmt_into(stmt, Some(sig.return_type), &mut body) {
                self.current_return_type = saved_ret;
                self.pop_scope();
                return Err(d);
            }
        }
        self.current_return_type = saved_ret;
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
            param_inouts: sig.param_inouts,
            return_type: sig.return_type,
            effects: sig.effects,
            requires,
            ensures,
            result_symbol,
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
            let expected_ty = self.resolve_type_ref(&s.ty)?;
            let mut init = self.analyze_expr_with_hint(&s.init, Some(expected_ty))?;
            coerce_contextual_expr(&mut init, expected_ty);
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
        let hc_res = match &a.high_contrast {
            Some(e) => self.analyze_pure_view_bool(e).map(Some),
            None => Ok(None),
        };
        let rtl_res = match &a.rtl {
            Some(e) => self.analyze_pure_view_bool(e).map(Some),
            None => Ok(None),
        };
        let view_res = self.analyze_view_items(&a.view_items);
        self.in_app_view = false;
        let high_contrast = match hc_res {
            Ok(v) => v,
            Err(d) => {
                self.pop_scope();
                return Err(d);
            }
        };
        let rtl = match rtl_res {
            Ok(v) => v,
            Err(d) => {
                self.pop_scope();
                return Err(d);
            }
        };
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
            high_contrast,
            rtl,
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
                    let hoptions =
                        self.analyze_expr_with_hint(options, Some(TypeId::ListString))?;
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
                                format!("callout(...) en vista pura no permite efecto '{impure:?}' (FR-03)"),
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
                                format!("heatmap(...) en vista pura no permite efecto '{impure:?}' (FR-03)"),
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
            | HirExprKind::Err(operand)
            | HirExprKind::Try(operand) => self.find_impure_effect(operand),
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
            HirExprKind::IfExpr {
                cond,
                then_expr,
                else_expr,
            } => self
                .find_impure_effect(cond)
                .or_else(|| self.find_impure_effect(then_expr))
                .or_else(|| self.find_impure_effect(else_expr)),
            HirExprKind::MatchExpr { scrutinee, arms } => self
                .find_impure_effect(scrutinee)
                .or_else(|| arms.iter().find_map(|a| self.find_impure_effect(&a.body))),
            HirExprKind::Builtin { op, args } => {
                if matches!(
                    op,
                    BuiltinOp::ChannelNew
                        | BuiltinOp::ChannelStrNew
                        | BuiltinOp::ChanSend
                        | BuiltinOp::ChanTrySend
                        | BuiltinOp::ChanRecv
                        | BuiltinOp::ChanTryRecv
                        | BuiltinOp::ChanSelectRecv
                        | BuiltinOp::ChanLen
                        | BuiltinOp::ChanIsClosed
                        | BuiltinOp::ChanClose
                        | BuiltinOp::CancelTokenNew
                        | BuiltinOp::CancelChild
                        | BuiltinOp::Cancel
                        | BuiltinOp::IsCancelled
                        | BuiltinOp::ClearInput
                ) {
                    return Some(Effect::Io);
                }
                args.iter().find_map(|a| self.find_impure_effect(a))
            }
            HirExprKind::ListMap { list, body, .. }
            | HirExprKind::ListFilter { list, body, .. }
            | HirExprKind::ListAny { list, body, .. }
            | HirExprKind::ListAll { list, body, .. }
            | HirExprKind::ListFind { list, body, .. } => self
                .find_impure_effect(list)
                .or_else(|| self.find_impure_effect(body)),
            HirExprKind::ListFold {
                list, init, body, ..
            } => self
                .find_impure_effect(list)
                .or_else(|| self.find_impure_effect(init))
                .or_else(|| self.find_impure_effect(body)),
            HirExprKind::DbPut { .. } | HirExprKind::DbGet(_) => Some(Effect::Fs),
            HirExprKind::HttpStatus(_) => Some(Effect::Net),
            HirExprKind::Call { callee, args } => {
                for sig in self
                    .fn_sigs
                    .values()
                    .chain(self.method_sigs.values())
                    .chain(self.fn_instantiations.values())
                {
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

    fn type_mangle(ty: TypeId) -> String {
        match ty {
            TypeId::I64 => "i64".to_string(),
            TypeId::F64 => "f64".to_string(),
            TypeId::Bool => "bool".to_string(),
            TypeId::String => "String".to_string(),
            TypeId::OptionI64 => "Opt_i64".to_string(),
            TypeId::OptionF64 => "Opt_f64".to_string(),
            TypeId::OptionBool => "Opt_bool".to_string(),
            TypeId::OptionString => "Opt_Str".to_string(),
            TypeId::OptionStruct(s) => format!("Opt_S{}", s.0),
            TypeId::OptionEnum(e) => format!("Opt_E{}", e.0),
            TypeId::ResultI64 => "Res_i64".to_string(),
            TypeId::ResultF64 => "Res_f64".to_string(),
            TypeId::ResultBool => "Res_bool".to_string(),
            TypeId::ResultString => "Res_Str".to_string(),
            TypeId::ResultStruct(s) => format!("Res_S{}", s.0),
            TypeId::ResultEnum(e) => format!("Res_E{}", e.0),
            TypeId::ListI64 => "Lst_i64".to_string(),
            TypeId::ListF64 => "Lst_f64".to_string(),
            TypeId::ListBool => "Lst_bool".to_string(),
            TypeId::ListString => "Lst_Str".to_string(),
            TypeId::ListStruct(s) => format!("Lst_S{}", s.0),
            TypeId::ListEnum(e) => format!("Lst_E{}", e.0),
            TypeId::MapStringI64 => "Map_i64".to_string(),
            TypeId::MapStringF64 => "Map_f64".to_string(),
            TypeId::MapStringBool => "Map_bool".to_string(),
            TypeId::MapStringString => "Map_Str".to_string(),
            TypeId::Bytes => "Bytes".to_string(),
            TypeId::ChannelI64 => "Ch_i64".to_string(),
            TypeId::ChannelString => "Ch_Str".to_string(),
            TypeId::CancelToken => "Cancel".to_string(),
            TypeId::Struct(s) => format!("S{}", s.0),
            TypeId::Enum(e) => format!("E{}", e.0),
            TypeId::Unit => "Unit".to_string(),
        }
    }

    fn intern_tuple_struct(&mut self, elem_tys: &[TypeId], span: Span) -> StructId {
        let parts: Vec<String> = elem_tys.iter().map(|t| Self::type_mangle(*t)).collect();
        let name = format!("__Tuple{}__{}", elem_tys.len(), parts.join("__"));
        if let Some(&sid) = self.struct_names.get(&name) {
            return sid;
        }
        let sid = StructId(self.structs.len() as u32);
        let fields: Vec<(String, TypeId)> = elem_tys
            .iter()
            .enumerate()
            .map(|(i, &ty)| (format!("_{i}"), ty))
            .collect();
        self.structs.push(HirStruct {
            id: sid,
            name: name.clone(),
            fields,
            span,
        });
        self.struct_names.insert(name, sid);
        sid
    }

    fn analyze_block(
        &mut self,
        block: &Block,
        expected_ret: Option<TypeId>,
    ) -> Result<Vec<HirStmt>, Diagnostic> {
        self.push_scope();
        let mut out = Vec::with_capacity(block.statements.len());
        for stmt in &block.statements {
            self.analyze_stmt_into(stmt, expected_ret, &mut out)?;
        }
        self.pop_scope();
        Ok(out)
    }

    fn analyze_stmt_into(
        &mut self,
        stmt: &Stmt,
        expected_ret: Option<TypeId>,
        out: &mut Vec<HirStmt>,
    ) -> Result<(), Diagnostic> {
        if let StmtKind::LetTuple { bindings, ty, expr } = &stmt.kind {
            let resolved_opt = match ty {
                Some(t) => Some(self.resolve_type_ref(t)?),
                None => None,
            };
            let mut hir_expr = self.analyze_expr_with_hint(expr, resolved_opt)?;
            if let Some(resolved) = resolved_opt {
                coerce_contextual_expr(&mut hir_expr, resolved);
                if resolved != hir_expr.ty {
                    return Err(Diagnostic::error(
                        "NX300",
                        expr.span,
                        format!(
                            "tipo incompatible en desestructuración de tupla: se esperaba '{}', se encontró '{}'",
                            resolved.display_name(),
                            hir_expr.ty.display_name()
                        ),
                    ));
                }
            }
            let TypeId::Struct(tuple_sid) = hir_expr.ty else {
                return Err(Diagnostic::error(
                    "NX300",
                    expr.span,
                    format!(
                        "desestructuración de tupla requiere una tupla, se encontró '{}'",
                        hir_expr.ty.display_name()
                    ),
                ));
            };
            let st_info = self.structs[tuple_sid.0 as usize].clone();
            if !st_info.name.starts_with("__Tuple") {
                return Err(Diagnostic::error(
                    "NX300",
                    expr.span,
                    format!(
                        "desestructuración de tupla requiere una tupla, se encontró struct '{}'",
                        st_info.name
                    ),
                ));
            }
            if st_info.fields.len() != bindings.len() {
                return Err(Diagnostic::error(
                    "NX300",
                    stmt.span,
                    format!(
                        "aridad incompatible en tupla: el patrón tiene {} enlaces pero la tupla tiene {} elementos",
                        bindings.len(),
                        st_info.fields.len()
                    ),
                ));
            }
            let tmp_name = format!("__tuple_tmp_{}", self.symbols.len());
            let tmp_sym = self.define_symbol(tmp_name, hir_expr.ty, false, stmt.span)?;
            out.push(HirStmt {
                kind: HirStmtKind::Let {
                    symbol: tmp_sym,
                    mutable: false,
                    ty: hir_expr.ty,
                    expr: hir_expr,
                },
                span: stmt.span,
            });
            for (idx, (is_mut, bname)) in bindings.iter().enumerate() {
                if bname == "_" {
                    continue;
                }
                let (fname, fty) = &st_info.fields[idx];
                if *fty == TypeId::Unit {
                    return Err(Diagnostic::error(
                        "NX300",
                        stmt.span,
                        "no se puede enlazar elemento de tupla de tipo Unit",
                    ));
                }
                let bsym = self.define_symbol(bname.clone(), *fty, *is_mut, stmt.span)?;
                out.push(HirStmt {
                    kind: HirStmtKind::Let {
                        symbol: bsym,
                        mutable: *is_mut,
                        ty: *fty,
                        expr: HirExpr {
                            kind: HirExprKind::FieldAccess {
                                target: Box::new(HirExpr {
                                    kind: HirExprKind::Var(tmp_sym),
                                    ty: TypeId::Struct(tuple_sid),
                                    span: stmt.span,
                                }),
                                struct_id: tuple_sid,
                                field: fname.clone(),
                            },
                            ty: *fty,
                            span: stmt.span,
                        },
                    },
                    span: stmt.span,
                });
            }
            return Ok(());
        }
        if let StmtKind::LetStruct {
            struct_name,
            fields,
            has_rest,
            ty,
            expr,
        } = &stmt.kind
        {
            let resolved_opt = match ty {
                Some(t) => Some(self.resolve_type_ref(t)?),
                None => None,
            };
            let mut hir_expr = self.analyze_expr_with_hint(expr, resolved_opt)?;
            if let Some(resolved) = resolved_opt {
                coerce_contextual_expr(&mut hir_expr, resolved);
                if resolved != hir_expr.ty {
                    return Err(Diagnostic::error(
                        "NX300",
                        expr.span,
                        format!(
                            "tipo incompatible en desestructuración de struct: se esperaba '{}', se encontró '{}'",
                            resolved.display_name(),
                            hir_expr.ty.display_name()
                        ),
                    ));
                }
            }
            let TypeId::Struct(sid) = hir_expr.ty else {
                return Err(Diagnostic::error(
                    "NX300",
                    expr.span,
                    format!(
                        "desestructuración 'let {struct_name} {{ ... }}' requiere struct, se encontró '{}'",
                        hir_expr.ty.display_name()
                    ),
                ));
            };
            let st_info = self.structs[sid.0 as usize].clone();
            if st_info.name.starts_with("__Tuple") {
                return Err(Diagnostic::error(
                    "NX300",
                    stmt.span,
                    format!(
                        "desestructuración de struct '{struct_name}' no es válida para una tupla"
                    ),
                ));
            }
            let mut name_matches = st_info.name == *struct_name;
            if !name_matches {
                if let Some((base_name, _)) = self.struct_instantiation_args.get(&sid) {
                    if base_name == struct_name {
                        name_matches = true;
                    }
                }
            }
            if !name_matches {
                if let Some(alias_ref) = self.type_aliases.get(struct_name).cloned() {
                    if let Ok(resolved) = self.resolve_type_ref(&alias_ref) {
                        if resolved == TypeId::Struct(sid) {
                            name_matches = true;
                        }
                    }
                }
            }
            if !name_matches {
                return Err(Diagnostic::error(
                    "NX300",
                    stmt.span,
                    format!(
                        "desestructuración 'let {struct_name} {{ ... }}' incompatible con tipo '{}'",
                        st_info.name
                    ),
                ));
            }
            let mut seen_fields: HashSet<String> = HashSet::new();
            let mut seen_binds: HashSet<String> = HashSet::new();
            let mut resolved_fields: Vec<(String, bool, String, TypeId)> =
                Vec::with_capacity(fields.len());
            for (fname, is_mut, bname) in fields {
                if !seen_fields.insert(fname.clone()) {
                    return Err(Diagnostic::error(
                        "NX300",
                        stmt.span,
                        format!(
                            "campo duplicado '{fname}' en desestructuración de struct '{}'",
                            st_info.name
                        ),
                    ));
                }
                let Some((_, fty)) = st_info.fields.iter().find(|(n, _)| n == fname) else {
                    let diag = Diagnostic::error(
                        "NX300",
                        stmt.span,
                        format!(
                            "campo desconocido '{fname}' en desestructuración de struct '{}'",
                            st_info.name
                        ),
                    );
                    let cands = st_info.fields.iter().map(|(n, _)| n.as_str());
                    return Err(match did_you_mean(fname, cands) {
                        Some(c) => diag.with_help(format!("¿quisiste decir '{c}'?")),
                        None => diag,
                    });
                };
                if bname != "_" {
                    if !seen_binds.insert(bname.clone()) {
                        return Err(Diagnostic::error(
                            "NX300",
                            stmt.span,
                            format!(
                                "identificador duplicado '{bname}' en desestructuración de struct"
                            ),
                        ));
                    }
                    if *fty == TypeId::Unit {
                        return Err(Diagnostic::error(
                            "NX300",
                            stmt.span,
                            "no se puede enlazar campo de struct de tipo Unit",
                        ));
                    }
                }
                resolved_fields.push((fname.clone(), *is_mut, bname.clone(), *fty));
            }
            if !has_rest && seen_fields.len() < st_info.fields.len() {
                return Err(Diagnostic::error(
                    "NX300",
                    stmt.span,
                    format!(
                        "la desestructuración de struct '{}' omite campos (especifica todos o añade '..')",
                        st_info.name
                    ),
                ));
            }
            let tmp_name = format!("__struct_tmp_{}", self.symbols.len());
            let tmp_sym = self.define_symbol(tmp_name, hir_expr.ty, false, stmt.span)?;
            out.push(HirStmt {
                kind: HirStmtKind::Let {
                    symbol: tmp_sym,
                    mutable: false,
                    ty: hir_expr.ty,
                    expr: hir_expr,
                },
                span: stmt.span,
            });
            for (fname, is_mut, bname, fty) in resolved_fields {
                if bname == "_" {
                    continue;
                }
                let bsym = self.define_symbol(bname, fty, is_mut, stmt.span)?;
                out.push(HirStmt {
                    kind: HirStmtKind::Let {
                        symbol: bsym,
                        mutable: is_mut,
                        ty: fty,
                        expr: HirExpr {
                            kind: HirExprKind::FieldAccess {
                                target: Box::new(HirExpr {
                                    kind: HirExprKind::Var(tmp_sym),
                                    ty: TypeId::Struct(sid),
                                    span: stmt.span,
                                }),
                                struct_id: sid,
                                field: fname,
                            },
                            ty: fty,
                            span: stmt.span,
                        },
                    },
                    span: stmt.span,
                });
            }
            return Ok(());
        }
        out.push(self.analyze_stmt(stmt, expected_ret)?);
        Ok(())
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
                let resolved_opt = match ty {
                    Some(t) => Some(self.resolve_type_ref(t)?),
                    None => None,
                };
                let mut hir_expr = self.analyze_expr_with_hint(expr, resolved_opt)?;
                let declared_ty = match resolved_opt {
                    Some(resolved) => {
                        coerce_contextual_expr(&mut hir_expr, resolved);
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
            StmtKind::LetTuple { .. } | StmtKind::LetStruct { .. } => {
                return Err(Diagnostic::error(
                    "NX300",
                    stmt.span,
                    "desestructuración solo permitida dentro de un bloque de sentencias",
                ));
            }
            StmtKind::Assign { name, expr } => {
                if self.lookup_symbol(name).is_none() && self.consts.contains_key(name) {
                    return Err(Diagnostic::error(
                        "NX300",
                        stmt.span,
                        format!("no se puede reasignar la constante '{name}'"),
                    ));
                }
                let info = self
                    .lookup_symbol(name)
                    .cloned()
                    .ok_or_else(|| self.undefined_ident_error(stmt.span, name))?;
                self.check_no_spawn_mutation(info.id, stmt.span)?;
                let mut hir_expr = self.analyze_expr_with_hint(expr, Some(info.ty))?;
                coerce_contextual_expr(&mut hir_expr, info.ty);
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
                let info = self
                    .lookup_symbol(name)
                    .cloned()
                    .ok_or_else(|| self.undefined_ident_error(stmt.span, name))?;
                self.check_no_spawn_mutation(info.id, stmt.span)?;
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
                    TypeId::MapStringF64 => {
                        if hi.ty != TypeId::String {
                            return Err(Diagnostic::error(
                                "NX300",
                                index.span,
                                "la clave de Map<String, f64> debe ser String",
                            ));
                        }
                        if hv.ty != TypeId::F64 {
                            return Err(Diagnostic::error(
                                "NX300",
                                expr.span,
                                "el valor de Map<String, f64> debe ser f64",
                            ));
                        }
                    }
                    TypeId::MapStringBool => {
                        if hi.ty != TypeId::String {
                            return Err(Diagnostic::error(
                                "NX300",
                                index.span,
                                "la clave de Map<String, bool> debe ser String",
                            ));
                        }
                        if hv.ty != TypeId::Bool {
                            return Err(Diagnostic::error(
                                "NX300",
                                expr.span,
                                "el valor de Map<String, bool> debe ser bool",
                            ));
                        }
                    }
                    TypeId::MapStringString => {
                        if hi.ty != TypeId::String {
                            return Err(Diagnostic::error(
                                "NX300",
                                index.span,
                                "la clave de Map<String, String> debe ser String",
                            ));
                        }
                        if hv.ty != TypeId::String {
                            return Err(Diagnostic::error(
                                "NX300",
                                expr.span,
                                "el valor de Map<String, String> debe ser String",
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
                    TypeId::ListF64 => {
                        if hi.ty != TypeId::I64 || hv.ty != TypeId::F64 {
                            return Err(Diagnostic::error(
                                "NX300",
                                stmt.span,
                                "la asignación indexada en List<f64> requiere índice i64 y valor f64",
                            ));
                        }
                    }
                    TypeId::ListBool => {
                        if hi.ty != TypeId::I64 || hv.ty != TypeId::Bool {
                            return Err(Diagnostic::error(
                                "NX300",
                                stmt.span,
                                "la asignación indexada en List<bool> requiere índice i64 y valor bool",
                            ));
                        }
                    }
                    TypeId::ListString => {
                        if hi.ty != TypeId::I64 || hv.ty != TypeId::String {
                            return Err(Diagnostic::error(
                                "NX300",
                                stmt.span,
                                "la asignación indexada en List<String> requiere índice i64 y valor String",
                            ));
                        }
                    }
                    TypeId::ListStruct(sid) => {
                        if hi.ty != TypeId::I64 || hv.ty != TypeId::Struct(sid) {
                            return Err(Diagnostic::error(
                                "NX300",
                                stmt.span,
                                "la asignación indexada en List<Struct> requiere índice i64 y struct del mismo tipo",
                            ));
                        }
                    }
                    TypeId::ListEnum(eid) => {
                        if hi.ty != TypeId::I64 || hv.ty != TypeId::Enum(eid) {
                            return Err(Diagnostic::error(
                                "NX300",
                                stmt.span,
                                "la asignación indexada en List<Enum> requiere índice i64 y enum del mismo tipo",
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
            StmtKind::FieldAssign { name, field, expr } => {
                let info = self
                    .lookup_symbol(name)
                    .cloned()
                    .ok_or_else(|| self.undefined_ident_error(stmt.span, name))?;
                self.check_no_spawn_mutation(info.id, stmt.span)?;
                if !info.mutable {
                    return Err(Diagnostic::error(
                        "NX400",
                        stmt.span,
                        format!("no se puede mutar campo '{field}' de variable inmutable '{name}'"),
                    ));
                }
                let TypeId::Struct(sid) = info.ty else {
                    return Err(Diagnostic::error(
                        "NX300",
                        stmt.span,
                        format!(
                            "asignación de campo '.{field}' requiere struct (recibido '{}')",
                            info.ty.display_name()
                        ),
                    ));
                };
                let (st_name, expected_ty) = {
                    let st_info = &self.structs[sid.0 as usize];
                    let Some((_, fty)) = st_info.fields.iter().find(|(n, _)| n == field) else {
                        return Err(Diagnostic::error(
                            "NX300",
                            stmt.span,
                            format!("el struct '{}' no tiene campo '{field}'", st_info.name),
                        ));
                    };
                    (st_info.name.clone(), *fty)
                };
                let mut hv = self.analyze_expr(expr)?;
                coerce_contextual_expr(&mut hv, expected_ty);
                if hv.ty != expected_ty {
                    return Err(Diagnostic::error(
                        "NX300",
                        expr.span,
                        format!(
                            "campo '{st_name}.{field}' esperaba '{}', se encontró '{}'",
                            expected_ty.display_name(),
                            hv.ty.display_name()
                        ),
                    ));
                }
                HirStmtKind::FieldAssign {
                    symbol: info.id,
                    struct_id: sid,
                    field: field.clone(),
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
            StmtKind::While {
                cond,
                invariants,
                decreases,
                body,
            } => {
                let hir_cond = self.analyze_expr(cond)?;
                if hir_cond.ty != TypeId::Bool {
                    return Err(Diagnostic::error(
                        "NX300",
                        cond.span,
                        "la condición de 'while' debe ser bool",
                    ));
                }
                let mut hir_invariants = Vec::with_capacity(invariants.len());
                for inv in invariants {
                    let hinv = self.analyze_expr(inv)?;
                    if hinv.ty != TypeId::Bool {
                        return Err(Diagnostic::error(
                            "NX300",
                            inv.span,
                            "la cláusula 'invariant(...)' debe evaluar a bool",
                        ));
                    }
                    if let Some(impure) = self.find_impure_effect(&hinv) {
                        return Err(Diagnostic::error(
                            "NX500",
                            inv.span,
                            format!(
                                "efecto impuro '{}' no permitido dentro de 'invariant(...)'",
                                impure.as_str()
                            ),
                        ));
                    }
                    hir_invariants.push(hinv);
                }
                let hir_decreases = match decreases {
                    Some(dec) => {
                        let hdec = self.analyze_expr(dec)?;
                        if hdec.ty != TypeId::I64 {
                            return Err(Diagnostic::error(
                                "NX300",
                                dec.span,
                                "la cláusula 'decreases(...)' debe evaluar a i64",
                            ));
                        }
                        if let Some(impure) = self.find_impure_effect(&hdec) {
                            return Err(Diagnostic::error(
                                "NX500",
                                dec.span,
                                format!(
                                    "efecto impuro '{}' no permitido dentro de 'decreases(...)'",
                                    impure.as_str()
                                ),
                            ));
                        }
                        Some(hdec)
                    }
                    None => None,
                };
                self.loop_depth += 1;
                let res = self.analyze_block(body, expected_ret);
                self.loop_depth -= 1;
                let body_stmts = res?;
                HirStmtKind::While {
                    cond: hir_cond,
                    invariants: hir_invariants,
                    decreases: hir_decreases,
                    body: body_stmts,
                }
            }
            StmtKind::For { var, iter, body } => {
                let hir_iter = self.analyze_expr(iter)?;
                let var_ty = match hir_iter.ty {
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
                                "'for ... in' requiere List o Map (recibido '{}')",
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
                    if let Err(d) = self.analyze_stmt_into(s, expected_ret, &mut body_stmts) {
                        err = Some(d);
                        break;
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
            StmtKind::ForTuple { vars, iter, body } => {
                let hir_iter = self.analyze_expr(iter)?;
                let TypeId::ListStruct(sid) = hir_iter.ty else {
                    return Err(Diagnostic::error(
                        "NX300",
                        iter.span,
                        format!(
                            "'for (a, b) in ...' requiere List de tuplas (recibido '{}')",
                            hir_iter.ty.display_name()
                        ),
                    ));
                };
                let (st_name, field_tys): (String, Vec<TypeId>) = {
                    let st = &self.structs[sid.0 as usize];
                    (
                        st.name.clone(),
                        st.fields.iter().map(|(_, ty)| *ty).collect(),
                    )
                };
                if !st_name.starts_with("__Tuple") {
                    return Err(Diagnostic::error(
                        "NX300",
                        iter.span,
                        format!(
                            "'for (a, b) in ...' requiere List de tuplas (recibido 'List<{st_name}>')"
                        ),
                    ));
                }
                if vars.len() != field_tys.len() {
                    return Err(Diagnostic::error(
                        "NX300",
                        stmt.span,
                        format!(
                            "aridad de desestructuración en 'for' ({}) no coincide con tupla de {} elementos",
                            vars.len(),
                            field_tys.len()
                        ),
                    ));
                }
                let mut seen_vars = HashSet::new();
                for v in vars {
                    if v != "_" && !seen_vars.insert(v.clone()) {
                        return Err(Diagnostic::error(
                            "NX300",
                            stmt.span,
                            format!("identificador duplicado '{v}' en desestructuración de 'for'"),
                        ));
                    }
                }
                self.push_scope();
                let tmp_name = format!("__for_tup_{}", stmt.span.start);
                let tmp_sid =
                    self.define_symbol(tmp_name, TypeId::Struct(sid), false, stmt.span)?;
                let mut body_stmts = Vec::with_capacity(vars.len() + body.statements.len());
                for (idx, (vname, fty)) in vars.iter().zip(field_tys).enumerate() {
                    if vname == "_" {
                        continue;
                    }
                    let elem_sid = self.define_symbol(vname.clone(), fty, false, stmt.span)?;
                    body_stmts.push(HirStmt {
                        kind: HirStmtKind::Let {
                            symbol: elem_sid,
                            ty: fty,
                            mutable: false,
                            expr: HirExpr {
                                kind: HirExprKind::FieldAccess {
                                    target: Box::new(HirExpr {
                                        kind: HirExprKind::Var(tmp_sid),
                                        ty: TypeId::Struct(sid),
                                        span: stmt.span,
                                    }),
                                    struct_id: sid,
                                    field: format!("_{idx}"),
                                },
                                ty: fty,
                                span: stmt.span,
                            },
                        },
                        span: stmt.span,
                    });
                }
                self.loop_depth += 1;
                let mut err = None;
                for s in &body.statements {
                    if let Err(d) = self.analyze_stmt_into(s, expected_ret, &mut body_stmts) {
                        err = Some(d);
                        break;
                    }
                }
                self.loop_depth -= 1;
                self.pop_scope();
                if let Some(d) = err {
                    return Err(d);
                }
                HirStmtKind::For {
                    var: tmp_sid,
                    var_ty: TypeId::Struct(sid),
                    iter: hir_iter,
                    body: body_stmts,
                }
            }
            StmtKind::ForStruct {
                struct_name,
                fields,
                has_rest,
                iter,
                body,
            } => {
                let hir_iter = self.analyze_expr(iter)?;
                let TypeId::ListStruct(sid) = hir_iter.ty else {
                    return Err(Diagnostic::error(
                        "NX300",
                        iter.span,
                        format!(
                            "'for {struct_name} {{ ... }} in ...' requiere List de struct (recibido '{}')",
                            hir_iter.ty.display_name()
                        ),
                    ));
                };
                let st_info = self.structs[sid.0 as usize].clone();
                if st_info.name.starts_with("__Tuple") {
                    return Err(Diagnostic::error(
                        "NX300",
                        stmt.span,
                        format!(
                            "desestructuración de struct '{struct_name}' en 'for' no es válida para tuplas"
                        ),
                    ));
                }
                let mut name_matches = st_info.name == *struct_name;
                if !name_matches {
                    if let Some((base_name, _)) = self.struct_instantiation_args.get(&sid) {
                        if base_name == struct_name {
                            name_matches = true;
                        }
                    }
                }
                if !name_matches {
                    if let Some(alias_ref) = self.type_aliases.get(struct_name).cloned() {
                        if let Ok(resolved) = self.resolve_type_ref(&alias_ref) {
                            if resolved == TypeId::Struct(sid) {
                                name_matches = true;
                            }
                        }
                    }
                }
                if !name_matches {
                    return Err(Diagnostic::error(
                        "NX300",
                        stmt.span,
                        format!(
                            "desestructuración 'for {struct_name} {{ ... }}' incompatible con 'List<{}>'",
                            st_info.name
                        ),
                    ));
                }
                let mut seen_fields: HashSet<String> = HashSet::new();
                let mut seen_binds: HashSet<String> = HashSet::new();
                let mut resolved_fields: Vec<(String, bool, String, TypeId)> =
                    Vec::with_capacity(fields.len());
                for (fname, is_mut, bname) in fields {
                    if !seen_fields.insert(fname.clone()) {
                        return Err(Diagnostic::error(
                            "NX300",
                            stmt.span,
                            format!(
                                "campo duplicado '{fname}' en desestructuración 'for' de struct '{}'",
                                st_info.name
                            ),
                        ));
                    }
                    let Some((_, fty)) = st_info.fields.iter().find(|(n, _)| n == fname) else {
                        let diag = Diagnostic::error(
                            "NX300",
                            stmt.span,
                            format!(
                                "campo desconocido '{fname}' en desestructuración 'for' de struct '{}'",
                                st_info.name
                            ),
                        );
                        let cands = st_info.fields.iter().map(|(n, _)| n.as_str());
                        return Err(match did_you_mean(fname, cands) {
                            Some(c) => diag.with_help(format!("¿quisiste decir '{c}'?")),
                            None => diag,
                        });
                    };
                    if bname != "_" {
                        if !seen_binds.insert(bname.clone()) {
                            return Err(Diagnostic::error(
                                "NX300",
                                stmt.span,
                                format!(
                                    "identificador duplicado '{bname}' en desestructuración 'for' de struct"
                                ),
                            ));
                        }
                        if *fty == TypeId::Unit {
                            return Err(Diagnostic::error(
                                "NX300",
                                stmt.span,
                                "no se puede enlazar campo de struct de tipo Unit en 'for'",
                            ));
                        }
                    }
                    resolved_fields.push((fname.clone(), *is_mut, bname.clone(), *fty));
                }
                if !has_rest && seen_fields.len() < st_info.fields.len() {
                    return Err(Diagnostic::error(
                        "NX300",
                        stmt.span,
                        format!(
                            "la desestructuración de struct '{}' en 'for' omite campos (especifica todos o añade '..')",
                            st_info.name
                        ),
                    ));
                }
                self.push_scope();
                let tmp_name = format!("__for_struct_{}", stmt.span.start);
                let tmp_sid =
                    self.define_symbol(tmp_name, TypeId::Struct(sid), false, stmt.span)?;
                let mut body_stmts =
                    Vec::with_capacity(resolved_fields.len() + body.statements.len());
                for (fname, is_mut, bname, fty) in resolved_fields {
                    if bname == "_" {
                        continue;
                    }
                    let bsym = self.define_symbol(bname, fty, is_mut, stmt.span)?;
                    body_stmts.push(HirStmt {
                        kind: HirStmtKind::Let {
                            symbol: bsym,
                            ty: fty,
                            mutable: is_mut,
                            expr: HirExpr {
                                kind: HirExprKind::FieldAccess {
                                    target: Box::new(HirExpr {
                                        kind: HirExprKind::Var(tmp_sid),
                                        ty: TypeId::Struct(sid),
                                        span: stmt.span,
                                    }),
                                    struct_id: sid,
                                    field: fname,
                                },
                                ty: fty,
                                span: stmt.span,
                            },
                        },
                        span: stmt.span,
                    });
                }
                self.loop_depth += 1;
                let mut err = None;
                for s in &body.statements {
                    if let Err(d) = self.analyze_stmt_into(s, expected_ret, &mut body_stmts) {
                        err = Some(d);
                        break;
                    }
                }
                self.loop_depth -= 1;
                self.pop_scope();
                if let Some(d) = err {
                    return Err(d);
                }
                HirStmtKind::For {
                    var: tmp_sid,
                    var_ty: TypeId::Struct(sid),
                    iter: hir_iter,
                    body: body_stmts,
                }
            }
            StmtKind::ForRange {
                var,
                start,
                end,
                inclusive,
                body,
            } => {
                let op_str = if *inclusive { "..=" } else { ".." };
                let hstart = self.analyze_expr(start)?;
                if hstart.ty != TypeId::I64 {
                    return Err(Diagnostic::error(
                        "NX300",
                        start.span,
                        format!(
                            "inicio de rango 'for ... in a{op_str}b' requiere i64 (recibido '{}')",
                            hstart.ty.display_name()
                        ),
                    ));
                }
                let hend = self.analyze_expr(end)?;
                if hend.ty != TypeId::I64 {
                    return Err(Diagnostic::error(
                        "NX300",
                        end.span,
                        format!(
                            "fin de rango 'for ... in a{op_str}b' requiere i64 (recibido '{}')",
                            hend.ty.display_name()
                        ),
                    ));
                }
                self.push_scope();
                let var_sid = self.define_symbol(var.clone(), TypeId::I64, false, stmt.span)?;
                self.loop_depth += 1;
                let mut body_stmts = Vec::with_capacity(body.statements.len());
                let mut err = None;
                for s in &body.statements {
                    if let Err(d) = self.analyze_stmt_into(s, expected_ret, &mut body_stmts) {
                        err = Some(d);
                        break;
                    }
                }
                self.loop_depth -= 1;
                self.pop_scope();
                if let Some(d) = err {
                    return Err(d);
                }
                HirStmtKind::ForRange {
                    var: var_sid,
                    start: Box::new(hstart),
                    end: Box::new(hend),
                    inclusive: *inclusive,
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
                    TypeId::OptionI64
                        | TypeId::OptionF64
                        | TypeId::OptionBool
                        | TypeId::OptionString
                        | TypeId::OptionStruct(_)
                        | TypeId::OptionEnum(_)
                        | TypeId::ResultI64
                        | TypeId::ResultF64
                        | TypeId::ResultBool
                        | TypeId::ResultString
                        | TypeId::ResultStruct(_)
                        | TypeId::ResultEnum(_)
                        | TypeId::Bool
                        | TypeId::I64
                        | TypeId::Enum(_)
                        | TypeId::Struct(_)
                ) {
                    return Err(Diagnostic::error(
                        "NX300",
                        scrutinee.span,
                        format!(
                            "match requiere Option, Result, bool, i64, enum, struct o tupla (recibido '{}')",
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
                let mut seen_ints: BTreeSet<i64> = BTreeSet::new();
                let mut seen_enum_variants: BTreeSet<u32> = BTreeSet::new();
                let mut seen_wild = false;
                let mut hir_arms = Vec::with_capacity(arms.len());

                for arm in arms {
                    let has_guard = arm.guard.is_some();
                    self.push_scope();
                    let hpat = match (&hs.ty, &arm.pattern) {
                        (
                            TypeId::OptionI64
                            | TypeId::OptionF64
                            | TypeId::OptionBool
                            | TypeId::OptionString
                            | TypeId::OptionStruct(_)
                            | TypeId::OptionEnum(_),
                            Pattern::Some(b),
                        ) => {
                            if !has_guard {
                                if seen_some {
                                    self.pop_scope();
                                    return Err(Diagnostic::error(
                                        "NX300",
                                        arm.span,
                                        "rama duplicada 'Some' en match",
                                    ));
                                }
                                seen_some = true;
                            }
                            let inner_ty = match hs.ty {
                                TypeId::OptionString => TypeId::String,
                                TypeId::OptionF64 => TypeId::F64,
                                TypeId::OptionBool | TypeId::ResultBool => TypeId::Bool,
                                TypeId::OptionStruct(sid) => TypeId::Struct(sid),
                                TypeId::OptionEnum(eid) | TypeId::ResultEnum(eid) => {
                                    TypeId::Enum(eid)
                                }
                                _ => TypeId::I64,
                            };
                            let sid = self.define_symbol(b.clone(), inner_ty, false, arm.span)?;
                            HirPattern::Some(sid)
                        }
                        (
                            TypeId::OptionI64
                            | TypeId::OptionF64
                            | TypeId::OptionBool
                            | TypeId::OptionString
                            | TypeId::OptionStruct(_)
                            | TypeId::OptionEnum(_),
                            Pattern::None,
                        ) => {
                            if !has_guard {
                                if seen_none {
                                    self.pop_scope();
                                    return Err(Diagnostic::error(
                                        "NX300",
                                        arm.span,
                                        "rama duplicada 'None' en match",
                                    ));
                                }
                                seen_none = true;
                            }
                            HirPattern::None
                        }
                        (
                            TypeId::ResultI64
                            | TypeId::ResultF64
                            | TypeId::ResultBool
                            | TypeId::ResultString
                            | TypeId::ResultStruct(_)
                            | TypeId::ResultEnum(_),
                            Pattern::Ok(b),
                        ) => {
                            if !has_guard {
                                if seen_ok {
                                    self.pop_scope();
                                    return Err(Diagnostic::error(
                                        "NX300",
                                        arm.span,
                                        "rama duplicada 'Ok' en match",
                                    ));
                                }
                                seen_ok = true;
                            }
                            let ok_ty = match hs.ty {
                                TypeId::ResultF64 => TypeId::F64,
                                TypeId::ResultBool => TypeId::Bool,
                                TypeId::ResultString => TypeId::String,
                                TypeId::ResultStruct(sid) => TypeId::Struct(sid),
                                TypeId::ResultEnum(eid) => TypeId::Enum(eid),
                                _ => TypeId::I64,
                            };
                            let sid = self.define_symbol(b.clone(), ok_ty, false, arm.span)?;
                            HirPattern::Ok(sid)
                        }
                        (
                            TypeId::ResultI64
                            | TypeId::ResultF64
                            | TypeId::ResultBool
                            | TypeId::ResultString
                            | TypeId::ResultStruct(_)
                            | TypeId::ResultEnum(_),
                            Pattern::Err(b),
                        ) => {
                            if !has_guard {
                                if seen_err {
                                    self.pop_scope();
                                    return Err(Diagnostic::error(
                                        "NX300",
                                        arm.span,
                                        "rama duplicada 'Err' en match",
                                    ));
                                }
                                seen_err = true;
                            }
                            let sid =
                                self.define_symbol(b.clone(), TypeId::String, false, arm.span)?;
                            HirPattern::Err(sid)
                        }
                        (TypeId::Bool, Pattern::Bool(true)) => {
                            if !has_guard {
                                if seen_true {
                                    self.pop_scope();
                                    return Err(Diagnostic::error(
                                        "NX300",
                                        arm.span,
                                        "rama duplicada 'true' en match",
                                    ));
                                }
                                seen_true = true;
                            }
                            HirPattern::Bool(true)
                        }
                        (TypeId::Bool, Pattern::Bool(false)) => {
                            if !has_guard {
                                if seen_false {
                                    self.pop_scope();
                                    return Err(Diagnostic::error(
                                        "NX300",
                                        arm.span,
                                        "rama duplicada 'false' en match",
                                    ));
                                }
                                seen_false = true;
                            }
                            HirPattern::Bool(false)
                        }
                        (TypeId::I64, Pattern::Int(raw)) => {
                            let Some(v) = parse_i64_literal(raw) else {
                                self.pop_scope();
                                return Err(Diagnostic::error(
                                    "NX300",
                                    arm.span,
                                    format!("literal i64 fuera de rango en patrón match: '{raw}'"),
                                ));
                            };
                            if !has_guard && !seen_ints.insert(v) {
                                self.pop_scope();
                                return Err(Diagnostic::error(
                                    "NX300",
                                    arm.span,
                                    format!("rama duplicada '{v}' en match"),
                                ));
                            }
                            HirPattern::Int(v)
                        }
                        (TypeId::I64, Pattern::IntRange(lo_s, hi_s)) => {
                            let (Some(lo), Some(hi)) =
                                (parse_i64_literal(lo_s), parse_i64_literal(hi_s))
                            else {
                                self.pop_scope();
                                return Err(Diagnostic::error(
                                    "NX300",
                                    arm.span,
                                    format!("rango i64 fuera de rango en patrón match: '{lo_s}..={hi_s}'"),
                                ));
                            };
                            if lo > hi {
                                self.pop_scope();
                                return Err(Diagnostic::error(
                                    "NX300",
                                    arm.span,
                                    format!("rango vacío en patrón match: {lo}..={hi} (lo > hi)"),
                                ));
                            }
                            if !has_guard && lo == i64::MIN && hi == i64::MAX {
                                seen_wild = true;
                            }
                            HirPattern::IntRange(lo, hi)
                        }
                        (ty, Pattern::Or(alts)) => {
                            let res = if has_guard {
                                let (mut st, mut sf, mut sw) = (false, false, false);
                                let mut si = BTreeSet::new();
                                let mut se = BTreeSet::new();
                                self.analyze_or_pattern(
                                    *ty, alts, arm.span, &mut st, &mut sf, &mut si, &mut se,
                                    &mut sw,
                                )
                            } else {
                                self.analyze_or_pattern(
                                    *ty,
                                    alts,
                                    arm.span,
                                    &mut seen_true,
                                    &mut seen_false,
                                    &mut seen_ints,
                                    &mut seen_enum_variants,
                                    &mut seen_wild,
                                )
                            };
                            match res {
                                Ok(hp) => hp,
                                Err(d) => {
                                    self.pop_scope();
                                    return Err(d);
                                }
                            }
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
                            if !has_guard && !seen_enum_variants.insert(vidx) {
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
                        (TypeId::Struct(sid), Pattern::Tuple(elems)) => {
                            let mut bound_names = HashSet::new();
                            let (hpat, irrefutable) = match self.analyze_tuple_pattern(
                                *sid,
                                elems,
                                arm.span,
                                &mut bound_names,
                            ) {
                                Ok(v) => v,
                                Err(d) => {
                                    self.pop_scope();
                                    return Err(d);
                                }
                            };
                            if !has_guard && irrefutable {
                                seen_wild = true;
                            }
                            hpat
                        }
                        (
                            TypeId::Struct(sid),
                            Pattern::Struct {
                                struct_name,
                                fields,
                                has_rest,
                            },
                        ) => {
                            let mut bound_names = HashSet::new();
                            let (hpat, irrefutable) = match self.analyze_struct_pattern(
                                *sid,
                                struct_name,
                                fields,
                                *has_rest,
                                arm.span,
                                &mut bound_names,
                            ) {
                                Ok(v) => v,
                                Err(d) => {
                                    self.pop_scope();
                                    return Err(d);
                                }
                            };
                            if !has_guard && irrefutable {
                                seen_wild = true;
                            }
                            hpat
                        }
                        (_, Pattern::Wildcard) => {
                            if !has_guard {
                                seen_wild = true;
                            }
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
                    let hguard = if let Some(g) = &arm.guard {
                        let hg = match self.analyze_expr(g) {
                            Ok(e) => e,
                            Err(d) => {
                                self.pop_scope();
                                return Err(d);
                            }
                        };
                        if hg.ty != TypeId::Bool {
                            self.pop_scope();
                            return Err(Diagnostic::error(
                                "NX300",
                                g.span,
                                format!(
                                    "guarda 'if' en rama match requiere bool (recibido '{}')",
                                    hg.ty.display_name()
                                ),
                            ));
                        }
                        Some(Box::new(hg))
                    } else {
                        None
                    };
                    let mut body = Vec::with_capacity(arm.body.statements.len());
                    for s in &arm.body.statements {
                        self.analyze_stmt_into(s, expected_ret, &mut body)?;
                    }
                    self.pop_scope();
                    hir_arms.push(HirMatchArm {
                        pattern: hpat,
                        guard: hguard,
                        body,
                        span: arm.span,
                    });
                }

                // Exhaustiveness check (docs/02_lenguaje.md)
                let exhaustive = seen_wild
                    || match hs.ty {
                        TypeId::OptionI64
                        | TypeId::OptionF64
                        | TypeId::OptionBool
                        | TypeId::OptionString
                        | TypeId::OptionStruct(_)
                        | TypeId::OptionEnum(_) => seen_some && seen_none,
                        TypeId::ResultI64
                        | TypeId::ResultF64
                        | TypeId::ResultBool
                        | TypeId::ResultString
                        | TypeId::ResultStruct(_)
                        | TypeId::ResultEnum(_) => seen_ok && seen_err,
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
            StmtKind::IfLet {
                pattern,
                expr,
                then_block,
                else_block,
            } => {
                let mut arms = vec![MatchArm {
                    pattern: pattern.clone(),
                    guard: None,
                    body: then_block.clone(),
                    span: then_block.span,
                }];
                if !matches!(pattern, Pattern::Wildcard) {
                    arms.push(MatchArm {
                        pattern: Pattern::Wildcard,
                        guard: None,
                        body: else_block.clone().unwrap_or(Block {
                            statements: Vec::new(),
                            span: stmt.span,
                        }),
                        span: stmt.span,
                    });
                }
                let synth = Stmt {
                    kind: StmtKind::Match {
                        scrutinee: expr.clone(),
                        arms,
                    },
                    span: stmt.span,
                };
                return self.analyze_stmt(&synth, expected_ret);
            }
            StmtKind::WhileLet {
                pattern,
                expr,
                body,
            } => {
                let mut arms = vec![MatchArm {
                    pattern: pattern.clone(),
                    guard: None,
                    body: body.clone(),
                    span: body.span,
                }];
                if !matches!(pattern, Pattern::Wildcard) {
                    arms.push(MatchArm {
                        pattern: Pattern::Wildcard,
                        guard: None,
                        body: Block {
                            statements: vec![Stmt {
                                kind: StmtKind::Break,
                                span: stmt.span,
                            }],
                            span: stmt.span,
                        },
                        span: stmt.span,
                    });
                }
                let match_stmt = Stmt {
                    kind: StmtKind::Match {
                        scrutinee: expr.clone(),
                        arms,
                    },
                    span: stmt.span,
                };
                let synth = Stmt {
                    kind: StmtKind::While {
                        cond: Expr {
                            kind: ExprKind::BoolLit(true),
                            span: stmt.span,
                        },
                        invariants: Vec::new(),
                        decreases: None,
                        body: Block {
                            statements: vec![match_stmt],
                            span: body.span,
                        },
                    },
                    span: stmt.span,
                };
                return self.analyze_stmt(&synth, expected_ret);
            }
            StmtKind::Scope(body) => {
                self.scope_depth += 1;
                let res = self.analyze_block(body, expected_ret);
                self.scope_depth -= 1;
                HirStmtKind::Scope(res?)
            }
            StmtKind::Spawn(body) => {
                if self.scope_depth == 0 {
                    return Err(Diagnostic::error(
                        "NX300",
                        stmt.span,
                        "'spawn' solo es válido dentro de un bloque 'scope { ... }' (concurrencia estructurada)",
                    ));
                }
                let prev_floor = self.spawn_symbol_floor;
                let prev_loop = self.loop_depth;
                self.spawn_symbol_floor = Some(self.symbols.len() as u32);
                self.loop_depth = 0;
                let res = self.analyze_block(body, None);
                self.spawn_symbol_floor = prev_floor;
                self.loop_depth = prev_loop;
                HirStmtKind::Spawn(res?)
            }
            StmtKind::Return(opt_expr) => {
                if self.scope_depth > 0 || self.spawn_symbol_floor.is_some() {
                    return Err(Diagnostic::error(
                        "NX300",
                        stmt.span,
                        "'return' no está permitido dentro de 'scope'/'spawn'; retorna tras cerrar el bloque 'scope'",
                    ));
                }
                let Some(ret_ty) = expected_ret else {
                    return Err(Diagnostic::error(
                        "NX300",
                        stmt.span,
                        "'return' solo es válido dentro de una función",
                    ));
                };
                match opt_expr {
                    Some(e) => {
                        let mut he = self.analyze_expr_with_hint(e, Some(ret_ty))?;
                        coerce_contextual_expr(&mut he, ret_ty);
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
        self.analyze_expr_with_hint(expr, None)
    }

    fn analyze_expr_with_hint(
        &mut self,
        expr: &Expr,
        expected: Option<TypeId>,
    ) -> Result<HirExpr, Diagnostic> {
        let (kind, ty) = match &expr.kind {
            ExprKind::IntLit(raw) => {
                let val = parse_i64_literal(raw).ok_or_else(|| {
                    Diagnostic::error("NX300", expr.span, "literal i64 fuera de rango")
                })?;
                (HirExprKind::IntLit(val), TypeId::I64)
            }
            ExprKind::FloatLit(raw) => {
                let val = parse_f64_literal(raw).ok_or_else(|| {
                    Diagnostic::error(
                        "NX300",
                        expr.span,
                        "literal f64 inválido o fuera de rango finito IEEE-754",
                    )
                })?;
                (HirExprKind::FloatLit(val.to_bits()), TypeId::F64)
            }
            ExprKind::BoolLit(b) => (HirExprKind::BoolLit(*b), TypeId::Bool),
            ExprKind::StringLit(s) => (HirExprKind::StringLit(s.clone()), TypeId::String),
            ExprKind::Ident(name) => {
                if let Some(info) = self.lookup_symbol(name) {
                    (HirExprKind::Var(info.id), info.ty)
                } else if let Some(cv) = self.consts.get(name) {
                    let h = cv.to_hir_expr(expr.span);
                    (h.kind, h.ty)
                } else {
                    return Err(self.undefined_ident_error(expr.span, name));
                }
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
                    for (arg, (&expected, &exp_inout)) in args
                        .iter()
                        .zip(sig.params.iter().zip(sig.param_inouts.iter()))
                    {
                        let mut ha = self.analyze_expr_with_hint(arg, Some(expected))?;
                        coerce_contextual_expr(&mut ha, expected);
                        if exp_inout && !matches!(ha.kind, HirExprKind::InoutVar(_)) {
                            return Err(Diagnostic::error(
                                "NX400",
                                arg.span,
                                format!("parámetro 'inout' de '{callee}' requiere pasar 'inout <variable_mutable>'"),
                            ));
                        }
                        if !exp_inout && matches!(ha.kind, HirExprKind::InoutVar(_)) {
                            return Err(Diagnostic::error(
                                "NX300",
                                arg.span,
                                format!("parámetro de '{callee}' no es 'inout'"),
                            ));
                        }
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
                    self.check_inout_aliasing(&hir_args, expr.span)?;
                    self.inferred_effects.union_with(&sig.effects);
                    (
                        HirExprKind::Call {
                            callee: sig.id,
                            args: hir_args,
                        },
                        sig.return_type,
                    )
                } else if let Some(gdecl) = self.generic_fns.get(callee).cloned() {
                    if args.len() != gdecl.params.len() {
                        return Err(Diagnostic::error(
                            "NX300",
                            expr.span,
                            format!(
                                "función genérica '{}' espera {} argumentos, se recibieron {}",
                                callee,
                                gdecl.params.len(),
                                args.len()
                            ),
                        ));
                    }
                    let mut hir_args = Vec::with_capacity(args.len());
                    for arg in args {
                        hir_args.push(self.analyze_expr(arg)?);
                    }
                    let param_names: HashSet<String> =
                        gdecl.type_params.iter().map(|tp| tp.name.clone()).collect();
                    let mut inferred = HashMap::new();
                    for (p, ha) in gdecl.params.iter().zip(hir_args.iter()) {
                        self.unify_type_ref(&p.ty, ha.ty, &param_names, &mut inferred, ha.span)?;
                    }
                    let mut type_args = Vec::with_capacity(gdecl.type_params.len());
                    for tp in &gdecl.type_params {
                        let Some(&ty) = inferred.get(&tp.name) else {
                            return Err(Diagnostic::error(
                                "NX300",
                                expr.span,
                                format!(
                                    "no se pudo inferir el tipo genérico '{}' al llamar '{callee}'",
                                    tp.name
                                ),
                            ));
                        };
                        type_args.push(ty);
                    }
                    let sig = self.instantiate_generic_fn(callee, type_args, expr.span)?;
                    for (ha, (&expected, &exp_inout)) in hir_args
                        .iter()
                        .zip(sig.params.iter().zip(sig.param_inouts.iter()))
                    {
                        if exp_inout && !matches!(ha.kind, HirExprKind::InoutVar(_)) {
                            return Err(Diagnostic::error(
                                "NX400",
                                ha.span,
                                format!("parámetro 'inout' de '{callee}' requiere pasar 'inout <variable_mutable>'"),
                            ));
                        }
                        if !exp_inout && matches!(ha.kind, HirExprKind::InoutVar(_)) {
                            return Err(Diagnostic::error(
                                "NX300",
                                ha.span,
                                format!("parámetro de '{callee}' no es 'inout'"),
                            ));
                        }
                        if ha.ty != expected {
                            return Err(Diagnostic::error(
                                "NX300",
                                ha.span,
                                format!(
                                    "argumento incompatible para '{callee}': se esperaba '{}', se encontró '{}'",
                                    expected.display_name(),
                                    ha.ty.display_name()
                                ),
                            ));
                        }
                    }
                    self.check_inout_aliasing(&hir_args, expr.span)?;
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
                match hi.ty {
                    TypeId::I64 => (HirExprKind::Some(Box::new(hi)), TypeId::OptionI64),
                    TypeId::F64 => (HirExprKind::Some(Box::new(hi)), TypeId::OptionF64),
                    TypeId::Bool => (HirExprKind::Some(Box::new(hi)), TypeId::OptionBool),
                    TypeId::String => (HirExprKind::Some(Box::new(hi)), TypeId::OptionString),
                    TypeId::Struct(sid) => {
                        (HirExprKind::Some(Box::new(hi)), TypeId::OptionStruct(sid))
                    }
                    TypeId::Enum(eid) => (HirExprKind::Some(Box::new(hi)), TypeId::OptionEnum(eid)),
                    _ => {
                        return Err(Diagnostic::error(
                            "NX300",
                            inner.span,
                            "Some(...) espera i64, f64, bool, String, struct o enum",
                        ));
                    }
                }
            }
            ExprKind::NoneLit => {
                let ty = match expected {
                    Some(TypeId::OptionString) => TypeId::OptionString,
                    Some(TypeId::OptionF64) => TypeId::OptionF64,
                    Some(TypeId::OptionBool) => TypeId::OptionBool,
                    Some(TypeId::OptionStruct(sid)) => TypeId::OptionStruct(sid),
                    Some(TypeId::OptionEnum(eid)) => TypeId::OptionEnum(eid),
                    _ => TypeId::OptionI64,
                };
                (HirExprKind::NoneLit, ty)
            }
            ExprKind::Ok(inner) => {
                let hi = self.analyze_expr(inner)?;
                match hi.ty {
                    TypeId::I64 => (HirExprKind::Ok(Box::new(hi)), TypeId::ResultI64),
                    TypeId::F64 => (HirExprKind::Ok(Box::new(hi)), TypeId::ResultF64),
                    TypeId::Bool => (HirExprKind::Ok(Box::new(hi)), TypeId::ResultBool),
                    TypeId::String => (HirExprKind::Ok(Box::new(hi)), TypeId::ResultString),
                    TypeId::Struct(sid) => {
                        (HirExprKind::Ok(Box::new(hi)), TypeId::ResultStruct(sid))
                    }
                    TypeId::Enum(eid) => (HirExprKind::Ok(Box::new(hi)), TypeId::ResultEnum(eid)),
                    _ => {
                        return Err(Diagnostic::error(
                            "NX300",
                            inner.span,
                            "Ok(...) espera i64, f64, bool, String, struct o enum",
                        ));
                    }
                }
            }
            ExprKind::Err(inner) => {
                let hi = self.analyze_expr(inner)?;
                if hi.ty != TypeId::String {
                    return Err(Diagnostic::error(
                        "NX300",
                        inner.span,
                        "Err(...) espera String",
                    ));
                }
                let ty = match expected {
                    Some(TypeId::ResultF64) => TypeId::ResultF64,
                    Some(TypeId::ResultBool) => TypeId::ResultBool,
                    Some(TypeId::ResultString) => TypeId::ResultString,
                    Some(TypeId::ResultStruct(sid)) => TypeId::ResultStruct(sid),
                    Some(TypeId::ResultEnum(eid)) => TypeId::ResultEnum(eid),
                    _ => TypeId::ResultI64,
                };
                (HirExprKind::Err(Box::new(hi)), ty)
            }
            ExprKind::TupleLit(elems) => {
                if elems.len() < 2 || elems.len() > 4 {
                    return Err(Diagnostic::error(
                        "NX300",
                        expr.span,
                        "las tuplas admiten entre 2 y 4 elementos",
                    ));
                }
                let expected_fields: Option<Vec<TypeId>> = match expected {
                    Some(TypeId::Struct(sid)) => {
                        let st = &self.structs[sid.0 as usize];
                        if st.name.starts_with("__Tuple") && st.fields.len() == elems.len() {
                            Some(st.fields.iter().map(|(_, t)| *t).collect())
                        } else {
                            None
                        }
                    }
                    _ => None,
                };
                let mut hir_elems = Vec::with_capacity(elems.len());
                let mut elem_tys = Vec::with_capacity(elems.len());
                for (i, el) in elems.iter().enumerate() {
                    let hint = expected_fields.as_ref().map(|fs| fs[i]);
                    let mut he = self.analyze_expr_with_hint(el, hint)?;
                    if let Some(h) = hint {
                        coerce_contextual_expr(&mut he, h);
                    }
                    if he.ty == TypeId::Unit {
                        return Err(Diagnostic::error(
                            "NX300",
                            el.span,
                            "los elementos de tupla no pueden tener tipo Unit",
                        ));
                    }
                    elem_tys.push(he.ty);
                    hir_elems.push(he);
                }
                let sid = self.intern_tuple_struct(&elem_tys, expr.span);
                let fields: Vec<(String, HirExpr)> = hir_elems
                    .into_iter()
                    .enumerate()
                    .map(|(i, he)| (format!("_{i}"), he))
                    .collect();
                (
                    HirExprKind::StructInit {
                        struct_id: sid,
                        fields,
                    },
                    TypeId::Struct(sid),
                )
            }
            ExprKind::ListLit(elems) => {
                let mut hir_elems = Vec::with_capacity(elems.len());
                let mut elem_ty: Option<TypeId> = None;
                for el in elems {
                    let he = self.analyze_expr(el)?;
                    if !matches!(
                        he.ty,
                        TypeId::I64
                            | TypeId::F64
                            | TypeId::Bool
                            | TypeId::String
                            | TypeId::Struct(_)
                            | TypeId::Enum(_)
                    ) {
                        return Err(Diagnostic::error(
                            "NX300",
                            el.span,
                            "los literales de lista soportan elementos i64, f64, bool, String, struct o enum",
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
                    Some(TypeId::F64) => TypeId::ListF64,
                    Some(TypeId::Bool) => TypeId::ListBool,
                    Some(TypeId::I64) => TypeId::ListI64,
                    Some(TypeId::Struct(sid)) => TypeId::ListStruct(sid),
                    Some(TypeId::Enum(eid)) => TypeId::ListEnum(eid),
                    _ => match expected {
                        Some(TypeId::ListString) => TypeId::ListString,
                        Some(TypeId::ListF64) => TypeId::ListF64,
                        Some(TypeId::ListBool) => TypeId::ListBool,
                        Some(TypeId::ListStruct(sid)) => TypeId::ListStruct(sid),
                        Some(TypeId::ListEnum(eid)) => TypeId::ListEnum(eid),
                        _ => TypeId::ListI64,
                    },
                };
                (HirExprKind::ListLit(hir_elems), list_ty)
            }
            ExprKind::MapLit(entries) => {
                let mut hir_entries = Vec::with_capacity(entries.len());
                let mut val_ty: Option<TypeId> = None;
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
                    if !matches!(
                        hv.ty,
                        TypeId::I64 | TypeId::F64 | TypeId::Bool | TypeId::String
                    ) {
                        return Err(Diagnostic::error(
                            "NX300",
                            v.span,
                            "los valores de map { ... } deben ser i64, f64, bool o String",
                        ));
                    }
                    if let Some(prev) = val_ty {
                        if prev != hv.ty {
                            return Err(Diagnostic::error(
                                "NX300",
                                v.span,
                                format!(
                                    "mapa heterogéneo no permitido: se esperaba '{}', se encontró '{}'",
                                    prev.display_name(),
                                    hv.ty.display_name()
                                ),
                            ));
                        }
                    } else {
                        val_ty = Some(hv.ty);
                    }
                    hir_entries.push((hk, hv));
                }
                let map_ty = match val_ty {
                    Some(TypeId::String) => TypeId::MapStringString,
                    Some(TypeId::F64) => TypeId::MapStringF64,
                    Some(TypeId::Bool) => TypeId::MapStringBool,
                    Some(TypeId::I64) => TypeId::MapStringI64,
                    _ => match expected {
                        Some(TypeId::MapStringString) => TypeId::MapStringString,
                        Some(TypeId::MapStringF64) => TypeId::MapStringF64,
                        Some(TypeId::MapStringBool) => TypeId::MapStringBool,
                        _ => TypeId::MapStringI64,
                    },
                };
                (HirExprKind::MapLit(hir_entries), map_ty)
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
                    TypeId::ListF64 => {
                        if hi.ty != TypeId::I64 {
                            return Err(Diagnostic::error(
                                "NX300",
                                index.span,
                                "el índice de lista debe ser i64",
                            ));
                        }
                        TypeId::F64
                    }
                    TypeId::ListBool => {
                        if hi.ty != TypeId::I64 {
                            return Err(Diagnostic::error(
                                "NX300",
                                index.span,
                                "el índice de lista debe ser i64",
                            ));
                        }
                        TypeId::Bool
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
                    TypeId::ListStruct(sid) => {
                        if hi.ty != TypeId::I64 {
                            return Err(Diagnostic::error(
                                "NX300",
                                index.span,
                                "el índice de lista debe ser i64",
                            ));
                        }
                        TypeId::Struct(sid)
                    }
                    TypeId::ListEnum(eid) => {
                        if hi.ty != TypeId::I64 {
                            return Err(Diagnostic::error(
                                "NX300",
                                index.span,
                                "el índice de lista debe ser i64",
                            ));
                        }
                        TypeId::Enum(eid)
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
                    TypeId::MapStringF64 => {
                        if hi.ty != TypeId::String {
                            return Err(Diagnostic::error(
                                "NX300",
                                index.span,
                                "la clave de Map<String, f64> debe ser String",
                            ));
                        }
                        TypeId::OptionF64
                    }
                    TypeId::MapStringBool => {
                        if hi.ty != TypeId::String {
                            return Err(Diagnostic::error(
                                "NX300",
                                index.span,
                                "la clave de Map<String, bool> debe ser String",
                            ));
                        }
                        TypeId::OptionBool
                    }
                    TypeId::MapStringString => {
                        if hi.ty != TypeId::String {
                            return Err(Diagnostic::error(
                                "NX300",
                                index.span,
                                "la clave de Map<String, String> debe ser String",
                            ));
                        }
                        TypeId::OptionString
                    }
                    _ => {
                        return Err(Diagnostic::error(
                            "NX300",
                            target.span,
                            "la indexación [...] requiere List o Map",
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
                    TypeId::ListI64
                        | TypeId::ListF64
                        | TypeId::ListBool
                        | TypeId::ListString
                        | TypeId::ListStruct(_)
                        | TypeId::ListEnum(_)
                        | TypeId::MapStringI64
                        | TypeId::MapStringF64
                        | TypeId::MapStringBool
                        | TypeId::MapStringString
                        | TypeId::String
                        | TypeId::Bytes
                ) {
                    return Err(Diagnostic::error(
                        "NX300",
                        inner.span,
                        "len(...) requiere List, Map, String o Bytes",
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
                if let Some(&sid) = self.struct_names.get(name) {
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
                        let Some((_, expected_ty)) =
                            expected_fields.iter().find(|(n, _)| n == fname)
                        else {
                            return Err(Diagnostic::error(
                                "NX300",
                                fexpr.span,
                                format!("campo desconocido '{fname}' en struct '{name}'"),
                            ));
                        };
                        let mut hf = self.analyze_expr_with_hint(fexpr, Some(*expected_ty))?;
                        coerce_contextual_expr(&mut hf, *expected_ty);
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
                } else if let Some(gdecl) = self.generic_structs.get(name).cloned() {
                    let mut provided: HashMap<String, HirExpr> = HashMap::new();
                    let param_names: HashSet<String> =
                        gdecl.type_params.iter().map(|tp| tp.name.clone()).collect();
                    let mut inferred = HashMap::new();
                    for (fname, fexpr) in fields {
                        if provided.contains_key(fname) {
                            return Err(Diagnostic::error(
                                "NX300",
                                fexpr.span,
                                format!("campo duplicado '{fname}' en inicialización de '{name}'"),
                            ));
                        }
                        let Some(fdecl) = gdecl.fields.iter().find(|f| f.name == *fname) else {
                            return Err(Diagnostic::error(
                                "NX300",
                                fexpr.span,
                                format!("campo desconocido '{fname}' en struct '{name}'"),
                            ));
                        };
                        let hf = self.analyze_expr(fexpr)?;
                        self.unify_type_ref(
                            &fdecl.ty,
                            hf.ty,
                            &param_names,
                            &mut inferred,
                            hf.span,
                        )?;
                        provided.insert(fname.clone(), hf);
                    }
                    let mut type_args = Vec::with_capacity(gdecl.type_params.len());
                    for tp in &gdecl.type_params {
                        let Some(&ty) = inferred.get(&tp.name) else {
                            return Err(Diagnostic::error(
                                "NX300",
                                expr.span,
                                format!(
                                    "no se pudo inferir el tipo genérico '{}' para struct '{name}'",
                                    tp.name
                                ),
                            ));
                        };
                        type_args.push(ty);
                    }
                    let sid = self.instantiate_generic_struct(name, type_args, expr.span)?;
                    let expected_fields = self.structs[sid.0 as usize].fields.clone();
                    let mut ordered = Vec::with_capacity(expected_fields.len());
                    for (fname, expected_ty) in &expected_fields {
                        let Some(val) = provided.remove(fname) else {
                            return Err(Diagnostic::error(
                                "NX300",
                                expr.span,
                                format!("falta el campo '{fname}' en struct '{name}'"),
                            ));
                        };
                        if val.ty != *expected_ty {
                            return Err(Diagnostic::error(
                                "NX300",
                                val.span,
                                format!(
                                    "campo '{fname}' esperaba '{}', se encontró '{}'",
                                    expected_ty.display_name(),
                                    val.ty.display_name()
                                ),
                            ));
                        }
                        ordered.push((fname.clone(), val));
                    }
                    (
                        HirExprKind::StructInit {
                            struct_id: sid,
                            fields: ordered,
                        },
                        TypeId::Struct(sid),
                    )
                } else {
                    return Err(Diagnostic::error(
                        "NX300",
                        expr.span,
                        format!("struct no definido: '{name}'"),
                    ));
                }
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
                self.ensure_generic_impls_for(hrecv.ty, expr.span)?;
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
                if sig.param_inouts.first().copied().unwrap_or(false) {
                    let HirExprKind::Var(recv_sid) = hrecv.kind else {
                        return Err(Diagnostic::error(
                            "NX400",
                            receiver.span,
                            format!(
                                "el método mutador '{method}' (inout self) requiere una variable mutable como receptor"
                            ),
                        ));
                    };
                    if !self.symbols[recv_sid.0 as usize].mutable {
                        return Err(Diagnostic::error(
                            "NX400",
                            receiver.span,
                            format!(
                                "no se puede invocar método 'inout self' '{method}' sobre variable inmutable '{}'",
                                self.symbols[recv_sid.0 as usize].name
                            ),
                        ));
                    }
                    self.check_no_spawn_mutation(recv_sid, receiver.span)?;
                    call_args.push(HirExpr {
                        kind: HirExprKind::InoutVar(recv_sid),
                        ty: hrecv.ty,
                        span: hrecv.span,
                    });
                } else {
                    call_args.push(hrecv);
                }
                for (arg, (&expected, &exp_inout)) in args.iter().zip(
                    sig.params
                        .iter()
                        .skip(1)
                        .zip(sig.param_inouts.iter().skip(1)),
                ) {
                    let ha = self.analyze_expr(arg)?;
                    if exp_inout && !matches!(ha.kind, HirExprKind::InoutVar(_)) {
                        return Err(Diagnostic::error(
                            "NX400",
                            arg.span,
                            format!("parámetro 'inout' de '{method}' requiere pasar 'inout <variable_mutable>'"),
                        ));
                    }
                    if !exp_inout && matches!(ha.kind, HirExprKind::InoutVar(_)) {
                        return Err(Diagnostic::error(
                            "NX300",
                            arg.span,
                            format!("parámetro de '{method}' no es 'inout'"),
                        ));
                    }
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
                self.check_inout_aliasing(&call_args, expr.span)?;
                self.inferred_effects.union_with(&sig.effects);
                (
                    HirExprKind::Call {
                        callee: sig.id,
                        args: call_args,
                    },
                    sig.return_type,
                )
            }
            ExprKind::IfExpr {
                cond,
                then_expr,
                else_expr,
            } => {
                let hcond = self.analyze_expr(cond)?;
                if hcond.ty != TypeId::Bool {
                    return Err(Diagnostic::error(
                        "NX300",
                        cond.span,
                        format!(
                            "condición de expresión 'if' requiere bool (recibido '{}')",
                            hcond.ty.display_name()
                        ),
                    ));
                }
                let mut hthen = self.analyze_expr_with_hint(then_expr, expected)?;
                let mut helse =
                    self.analyze_expr_with_hint(else_expr, expected.or(Some(hthen.ty)))?;
                if hthen.ty != helse.ty {
                    coerce_contextual_expr(&mut hthen, helse.ty);
                    coerce_contextual_expr(&mut helse, hthen.ty);
                }
                if hthen.ty != helse.ty {
                    return Err(Diagnostic::error(
                        "NX300",
                        expr.span,
                        format!(
                            "ramas incompatibles en expresión 'if': '{}' vs '{}'",
                            hthen.ty.display_name(),
                            helse.ty.display_name()
                        ),
                    ));
                }
                let ty = hthen.ty;
                (
                    HirExprKind::IfExpr {
                        cond: Box::new(hcond),
                        then_expr: Box::new(hthen),
                        else_expr: Box::new(helse),
                    },
                    ty,
                )
            }
            ExprKind::MatchExpr { scrutinee, arms } => {
                self.analyze_match_expr(scrutinee, arms, expected, expr.span)?
            }
            ExprKind::Try(inner) => {
                let hi = self.analyze_expr(inner)?;
                let ret_is_option = matches!(
                    self.current_return_type,
                    Some(
                        TypeId::OptionI64
                            | TypeId::OptionF64
                            | TypeId::OptionBool
                            | TypeId::OptionString
                            | TypeId::OptionStruct(_)
                            | TypeId::OptionEnum(_)
                    )
                );
                let ret_is_result = matches!(
                    self.current_return_type,
                    Some(
                        TypeId::ResultI64
                            | TypeId::ResultF64
                            | TypeId::ResultBool
                            | TypeId::ResultString
                            | TypeId::ResultStruct(_)
                            | TypeId::ResultEnum(_)
                    )
                );
                let ok_ty = match hi.ty {
                    TypeId::OptionI64 if ret_is_option => Some(TypeId::I64),
                    TypeId::OptionF64 if ret_is_option => Some(TypeId::F64),
                    TypeId::OptionBool if ret_is_option => Some(TypeId::Bool),
                    TypeId::OptionString if ret_is_option => Some(TypeId::String),
                    TypeId::OptionStruct(s) if ret_is_option => Some(TypeId::Struct(s)),
                    TypeId::OptionEnum(e) if ret_is_option => Some(TypeId::Enum(e)),
                    TypeId::ResultI64 if ret_is_result => Some(TypeId::I64),
                    TypeId::ResultF64 if ret_is_result => Some(TypeId::F64),
                    TypeId::ResultBool if ret_is_result => Some(TypeId::Bool),
                    TypeId::ResultString if ret_is_result => Some(TypeId::String),
                    TypeId::ResultStruct(s) if ret_is_result => Some(TypeId::Struct(s)),
                    TypeId::ResultEnum(e) if ret_is_result => Some(TypeId::Enum(e)),
                    _ => None,
                };
                match ok_ty {
                    Some(inner_ty) => (HirExprKind::Try(Box::new(hi)), inner_ty),
                    None => {
                        return Err(Diagnostic::error(
                            "NX300",
                            expr.span,
                            format!(
                                "operador '?' requiere Option o Result compatible con el tipo de retorno de la función (recibido '{}')",
                                hi.ty.display_name()
                            ),
                        ));
                    }
                }
            }
            ExprKind::InoutArg(name) => {
                if self.in_app_view {
                    return Err(Diagnostic::error(
                        "NX500",
                        expr.span,
                        "préstamo mutable 'inout' no permitido dentro de 'view' pura (FR-03)",
                    ));
                }
                let info = self
                    .lookup_symbol(name)
                    .cloned()
                    .ok_or_else(|| self.undefined_ident_error(expr.span, name))?;
                if !info.mutable {
                    return Err(Diagnostic::error(
                        "NX400",
                        expr.span,
                        format!(
                            "no se puede pasar variable inmutable '{name}' como parámetro 'inout'"
                        ),
                    ));
                }
                self.check_no_spawn_mutation(info.id, expr.span)?;
                (HirExprKind::InoutVar(info.id), info.ty)
            }
            ExprKind::Closure { .. } => {
                return Err(Diagnostic::error(
                    "NX300",
                    expr.span,
                    "en v0.2 los closures '|x| ...' se pasan directamente a list_map, list_filter, list_fold, list_any, list_all o list_find",
                ));
            }
            ExprKind::EnumVariant {
                enum_name,
                type_args,
                variant,
                payload,
            } => self.analyze_enum_variant(
                enum_name,
                type_args,
                variant,
                payload.as_deref(),
                expected,
                expr.span,
            )?,
        };

        Ok(HirExpr {
            kind,
            ty,
            span: expr.span,
        })
    }

    #[inline(never)]
    fn analyze_enum_variant(
        &mut self,
        enum_name: &str,
        type_args: &[TypeRef],
        variant: &str,
        payload: Option<&Expr>,
        expected: Option<TypeId>,
        span: Span,
    ) -> Result<(HirExprKind, TypeId), Diagnostic> {
        let (eid, pre_payload) = if let Some(&eid) = self.enum_names.get(enum_name) {
            if !type_args.is_empty() {
                return Err(Diagnostic::error(
                    "NX300",
                    span,
                    format!("el enum concreto '{enum_name}' no acepta argumentos genéricos"),
                ));
            }
            (eid, None)
        } else if let Some(gdecl) = self.generic_enums.get(enum_name).cloned() {
            let Some(vdecl) = gdecl.variants.iter().find(|v| v.name == variant) else {
                return Err(Diagnostic::error(
                    "NX300",
                    span,
                    format!("el enum '{enum_name}' no tiene variante '{variant}'"),
                ));
            };
            let (resolved_args, pre_payload) = if !type_args.is_empty() {
                let mut resolved = Vec::with_capacity(type_args.len());
                for ta in type_args {
                    resolved.push(self.resolve_type_ref(ta)?);
                }
                (resolved, None)
            } else {
                let param_names: HashSet<String> =
                    gdecl.type_params.iter().map(|tp| tp.name.clone()).collect();
                let mut inferred: HashMap<String, TypeId> = HashMap::new();
                if let Some(TypeId::Enum(exp_eid)) = expected {
                    if let Some((base, exp_args)) = self.enum_instantiation_args.get(&exp_eid) {
                        if base == enum_name && exp_args.len() == gdecl.type_params.len() {
                            for (tp, &ty) in gdecl.type_params.iter().zip(exp_args.iter()) {
                                inferred.insert(tp.name.clone(), ty);
                            }
                        }
                    }
                }
                let analyzed_payload = match (&vdecl.payload, payload) {
                    (Some(pty), Some(pexpr)) => {
                        let hint = if pty.args.is_empty() {
                            inferred.get(&pty.name).copied()
                        } else {
                            None
                        };
                        let hp = self.analyze_expr_with_hint(pexpr, hint)?;
                        self.unify_type_ref(pty, hp.ty, &param_names, &mut inferred, hp.span)?;
                        Some(hp)
                    }
                    _ => None,
                };
                let mut resolved = Vec::with_capacity(gdecl.type_params.len());
                for tp in &gdecl.type_params {
                    let Some(&ty) = inferred.get(&tp.name) else {
                        return Err(Diagnostic::error(
                            "NX300",
                            span,
                            format!(
                                "no se pudo inferir el tipo genérico '{}' para enum '{enum_name}' (usa '{enum_name}::<T>::{variant}' o anota el tipo)",
                                tp.name
                            ),
                        ));
                    };
                    resolved.push(ty);
                }
                (resolved, analyzed_payload)
            };
            let eid = self.instantiate_generic_enum(enum_name, resolved_args, span)?;
            (eid, pre_payload)
        } else {
            return Err(Diagnostic::error(
                "NX300",
                span,
                format!("enum no definido: '{enum_name}'"),
            ));
        };

        let variant_info = self.enums[eid.0 as usize]
            .variants
            .iter()
            .enumerate()
            .find(|(_, v)| v.name == variant)
            .map(|(i, v)| (i as u32, v.payload));
        let Some((vidx, expected_pty)) = variant_info else {
            return Err(Diagnostic::error(
                "NX300",
                span,
                format!("el enum '{enum_name}' no tiene variante '{variant}'"),
            ));
        };
        let hir_payload = match (expected_pty, payload) {
            (Some(pty), Some(pexpr)) => {
                let mut hp = match pre_payload {
                    Some(already) => already,
                    None => self.analyze_expr_with_hint(pexpr, Some(pty))?,
                };
                coerce_contextual_expr(&mut hp, pty);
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
                    span,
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
                    format!("variante unitaria '{enum_name}::{variant}' no acepta argumentos"),
                ));
            }
        };
        Ok((
            HirExprKind::EnumVariant {
                enum_id: eid,
                variant_idx: vidx,
                payload: hir_payload,
            },
            TypeId::Enum(eid),
        ))
    }

    #[inline(never)]
    fn analyze_tuple_pattern(
        &mut self,
        sid: StructId,
        elems: &[Pattern],
        span: Span,
        bound_names: &mut HashSet<String>,
    ) -> Result<(HirPattern, bool), Diagnostic> {
        let st_name = self.structs[sid.0 as usize].name.clone();
        if !st_name.starts_with("__Tuple") {
            return Err(Diagnostic::error(
                "NX300",
                span,
                format!("patrón de tupla requiere scrutinee de tipo tupla (recibido '{st_name}')"),
            ));
        }
        let field_tys: Vec<TypeId> = self.structs[sid.0 as usize]
            .fields
            .iter()
            .map(|(_, ty)| *ty)
            .collect();
        if elems.len() != field_tys.len() {
            return Err(Diagnostic::error(
                "NX300",
                span,
                format!(
                    "aridad de patrón de tupla ({}) no coincide con tupla de {} elementos",
                    elems.len(),
                    field_tys.len()
                ),
            ));
        }
        let mut hir_elems = Vec::with_capacity(elems.len());
        let mut all_irrefutable = true;
        for (pat, fty) in elems.iter().zip(field_tys) {
            let (hp, irref) = self.analyze_subpattern(pat, fty, span, bound_names)?;
            if !irref {
                all_irrefutable = false;
            }
            hir_elems.push(hp);
        }
        Ok((
            HirPattern::Tuple {
                struct_id: sid,
                elems: hir_elems,
            },
            all_irrefutable,
        ))
    }

    #[inline(never)]
    fn analyze_struct_pattern(
        &mut self,
        sid: StructId,
        struct_name: &str,
        fields: &[(String, Pattern)],
        has_rest: bool,
        span: Span,
        bound_names: &mut HashSet<String>,
    ) -> Result<(HirPattern, bool), Diagnostic> {
        let st_name = self.structs[sid.0 as usize].name.clone();
        if st_name.starts_with("__Tuple") {
            return Err(Diagnostic::error(
                "NX300",
                span,
                format!("patrón de struct '{struct_name}' no es válido para una tupla"),
            ));
        }
        let mut name_matches = st_name == struct_name;
        if !name_matches {
            if let Some((base_name, _)) = self.struct_instantiation_args.get(&sid) {
                if base_name == struct_name {
                    name_matches = true;
                }
            }
        }
        if !name_matches {
            if let Some(alias_ref) = self.type_aliases.get(struct_name).cloned() {
                if let Ok(resolved) = self.resolve_type_ref(&alias_ref) {
                    if resolved == TypeId::Struct(sid) {
                        name_matches = true;
                    }
                }
            }
        }
        if !name_matches {
            return Err(Diagnostic::error(
                "NX300",
                span,
                format!("patrón de struct '{struct_name}' incompatible con tipo '{st_name}'"),
            ));
        }
        let st_fields = self.structs[sid.0 as usize].fields.clone();
        let mut seen_fields: HashSet<String> = HashSet::new();
        let mut hir_fields: Vec<(String, usize, HirPattern)> = Vec::with_capacity(fields.len());
        let mut all_irrefutable = true;
        for (fname, fpat) in fields {
            if !seen_fields.insert(fname.clone()) {
                return Err(Diagnostic::error(
                    "NX300",
                    span,
                    format!("campo duplicado '{fname}' en patrón de struct '{st_name}'"),
                ));
            }
            let Some((fidx, (_, fty))) =
                st_fields.iter().enumerate().find(|(_, (n, _))| n == fname)
            else {
                let diag = Diagnostic::error(
                    "NX300",
                    span,
                    format!("campo desconocido '{fname}' en patrón de struct '{st_name}'"),
                );
                let cands = st_fields.iter().map(|(n, _)| n.as_str());
                return Err(match did_you_mean(fname, cands) {
                    Some(c) => diag.with_help(format!("¿quisiste decir '{c}'?")),
                    None => diag,
                });
            };
            let (hp, irref) = self.analyze_subpattern(fpat, *fty, span, bound_names)?;
            if !irref {
                all_irrefutable = false;
            }
            hir_fields.push((fname.clone(), fidx, hp));
        }
        if !has_rest && seen_fields.len() < st_fields.len() {
            return Err(Diagnostic::error(
                "NX300",
                span,
                format!(
                    "el patrón de struct '{st_name}' omite campos (especifica todos o añade '..')"
                ),
            ));
        }
        Ok((
            HirPattern::Struct {
                struct_id: sid,
                fields: hir_fields,
                has_rest,
            },
            all_irrefutable,
        ))
    }

    #[inline(never)]
    fn analyze_subpattern(
        &mut self,
        pat: &Pattern,
        expected_ty: TypeId,
        span: Span,
        bound_names: &mut HashSet<String>,
    ) -> Result<(HirPattern, bool), Diagnostic> {
        match (expected_ty, pat) {
            (_, Pattern::Wildcard) => Ok((HirPattern::Wildcard, true)),
            (_, Pattern::Bind(name)) => {
                if !bound_names.insert(name.clone()) {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        format!("identificador duplicado '{name}' en patrón de tupla"),
                    ));
                }
                let sym = self.define_symbol(name.clone(), expected_ty, false, span)?;
                Ok((HirPattern::Bind(sym), true))
            }
            (TypeId::Bool, Pattern::Bool(b)) => Ok((HirPattern::Bool(*b), false)),
            (TypeId::I64, Pattern::Int(raw)) => {
                let Some(v) = parse_i64_literal(raw) else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        format!("literal i64 fuera de rango en patrón de tupla: '{raw}'"),
                    ));
                };
                Ok((HirPattern::Int(v), false))
            }
            (TypeId::I64, Pattern::IntRange(lo_s, hi_s)) => {
                let (Some(lo), Some(hi)) = (parse_i64_literal(lo_s), parse_i64_literal(hi_s))
                else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        format!("rango i64 fuera de rango en patrón de tupla: '{lo_s}..={hi_s}'"),
                    ));
                };
                if lo > hi {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        format!("rango vacío en patrón de tupla: {lo}..={hi}"),
                    ));
                }
                Ok((
                    HirPattern::IntRange(lo, hi),
                    lo == i64::MIN && hi == i64::MAX,
                ))
            }
            (ty, Pattern::Or(alts)) => {
                let mut t = false;
                let mut f = false;
                let mut ints = BTreeSet::new();
                let mut evars = BTreeSet::new();
                let mut wild = false;
                let hp = self.analyze_or_pattern(
                    ty, alts, span, &mut t, &mut f, &mut ints, &mut evars, &mut wild,
                )?;
                let irref = wild || (ty == TypeId::Bool && t && f);
                Ok((hp, irref))
            }
            (
                TypeId::OptionI64
                | TypeId::OptionF64
                | TypeId::OptionBool
                | TypeId::OptionString
                | TypeId::OptionStruct(_)
                | TypeId::OptionEnum(_),
                Pattern::Some(b),
            ) => {
                if !bound_names.insert(b.clone()) {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        format!("identificador duplicado '{b}' en patrón de tupla"),
                    ));
                }
                let inner_ty = match expected_ty {
                    TypeId::OptionString => TypeId::String,
                    TypeId::OptionF64 => TypeId::F64,
                    TypeId::OptionBool => TypeId::Bool,
                    TypeId::OptionStruct(s) => TypeId::Struct(s),
                    TypeId::OptionEnum(e) => TypeId::Enum(e),
                    _ => TypeId::I64,
                };
                let sym = self.define_symbol(b.clone(), inner_ty, false, span)?;
                Ok((HirPattern::Some(sym), false))
            }
            (
                TypeId::OptionI64
                | TypeId::OptionF64
                | TypeId::OptionBool
                | TypeId::OptionString
                | TypeId::OptionStruct(_)
                | TypeId::OptionEnum(_),
                Pattern::None,
            ) => Ok((HirPattern::None, false)),
            (
                TypeId::ResultI64
                | TypeId::ResultF64
                | TypeId::ResultBool
                | TypeId::ResultString
                | TypeId::ResultStruct(_)
                | TypeId::ResultEnum(_),
                Pattern::Ok(b),
            ) => {
                if !bound_names.insert(b.clone()) {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        format!("identificador duplicado '{b}' en patrón de tupla"),
                    ));
                }
                let inner_ty = match expected_ty {
                    TypeId::ResultString => TypeId::String,
                    TypeId::ResultF64 => TypeId::F64,
                    TypeId::ResultBool => TypeId::Bool,
                    TypeId::ResultStruct(s) => TypeId::Struct(s),
                    TypeId::ResultEnum(e) => TypeId::Enum(e),
                    _ => TypeId::I64,
                };
                let sym = self.define_symbol(b.clone(), inner_ty, false, span)?;
                Ok((HirPattern::Ok(sym), false))
            }
            (
                TypeId::ResultI64
                | TypeId::ResultF64
                | TypeId::ResultBool
                | TypeId::ResultString
                | TypeId::ResultStruct(_)
                | TypeId::ResultEnum(_),
                Pattern::Err(b),
            ) => {
                if !bound_names.insert(b.clone()) {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        format!("identificador duplicado '{b}' en patrón de tupla"),
                    ));
                }
                let sym = self.define_symbol(b.clone(), TypeId::String, false, span)?;
                Ok((HirPattern::Err(sym), false))
            }
            (
                TypeId::Enum(eid),
                Pattern::EnumVariant {
                    enum_name,
                    variant,
                    bind,
                },
            ) => {
                let (ename, vidx, payload_ty) = {
                    let en = &self.enums[eid.0 as usize];
                    if en.name != *enum_name {
                        return Err(Diagnostic::error(
                            "NX300",
                            span,
                            format!(
                                "patrón '{enum_name}::{variant}' no coincide con enum '{}'",
                                en.name
                            ),
                        ));
                    }
                    let Some((idx, v)) = en
                        .variants
                        .iter()
                        .enumerate()
                        .find(|(_, v)| v.name == *variant)
                    else {
                        return Err(Diagnostic::error(
                            "NX300",
                            span,
                            format!("variante desconocida '{variant}' en enum '{}'", en.name),
                        ));
                    };
                    (en.name.clone(), idx as u32, v.payload)
                };
                let bound_sid = match (payload_ty, bind) {
                    (Some(pty), Some(bname)) => {
                        if !bound_names.insert(bname.clone()) {
                            return Err(Diagnostic::error(
                                "NX300",
                                span,
                                format!("identificador duplicado '{bname}' en patrón de tupla"),
                            ));
                        }
                        Some(self.define_symbol(bname.clone(), pty, false, span)?)
                    }
                    (None, None) => None,
                    (Some(_), None) => {
                        return Err(Diagnostic::error(
                            "NX300",
                            span,
                            format!("la variante '{ename}::{variant}' espera enlace de datos"),
                        ));
                    }
                    (None, Some(_)) => {
                        return Err(Diagnostic::error(
                            "NX300",
                            span,
                            format!("la variante unitaria '{ename}::{variant}' no acepta enlace"),
                        ));
                    }
                };
                Ok((
                    HirPattern::EnumVariant {
                        enum_id: eid,
                        variant_idx: vidx,
                        bind: bound_sid,
                    },
                    false,
                ))
            }
            (TypeId::Struct(sub_sid), Pattern::Tuple(sub_elems)) => {
                self.analyze_tuple_pattern(sub_sid, sub_elems, span, bound_names)
            }
            (
                TypeId::Struct(sub_sid),
                Pattern::Struct {
                    struct_name,
                    fields,
                    has_rest,
                },
            ) => self.analyze_struct_pattern(
                sub_sid,
                struct_name,
                fields,
                *has_rest,
                span,
                bound_names,
            ),
            _ => Err(Diagnostic::error(
                "NX300",
                span,
                format!(
                    "subpatrón de tupla incompatible con tipo '{}'",
                    expected_ty.display_name()
                ),
            )),
        }
    }

    #[inline(never)]
    #[allow(clippy::too_many_arguments)]
    fn analyze_or_pattern(
        &self,
        scrutinee_ty: TypeId,
        alts: &[Pattern],
        span: Span,
        seen_true: &mut bool,
        seen_false: &mut bool,
        seen_ints: &mut BTreeSet<i64>,
        seen_enum_variants: &mut BTreeSet<u32>,
        seen_wild: &mut bool,
    ) -> Result<HirPattern, Diagnostic> {
        let mut hir_alts = Vec::with_capacity(alts.len());
        for alt in alts {
            match (scrutinee_ty, alt) {
                (TypeId::I64, Pattern::Int(raw)) => {
                    let Some(v) = parse_i64_literal(raw) else {
                        return Err(Diagnostic::error(
                            "NX300",
                            span,
                            format!("literal i64 fuera de rango en patrón '|': '{raw}'"),
                        ));
                    };
                    if !seen_ints.insert(v) {
                        return Err(Diagnostic::error(
                            "NX300",
                            span,
                            format!("rama duplicada '{v}' en patrón '|'"),
                        ));
                    }
                    hir_alts.push(HirPattern::Int(v));
                }
                (TypeId::I64, Pattern::IntRange(lo_s, hi_s)) => {
                    let (Some(lo), Some(hi)) = (parse_i64_literal(lo_s), parse_i64_literal(hi_s))
                    else {
                        return Err(Diagnostic::error(
                            "NX300",
                            span,
                            format!("rango i64 fuera de rango en patrón '|': '{lo_s}..={hi_s}'"),
                        ));
                    };
                    if lo > hi {
                        return Err(Diagnostic::error(
                            "NX300",
                            span,
                            format!("rango vacío en patrón match: {lo}..={hi} (lo > hi)"),
                        ));
                    }
                    if lo == i64::MIN && hi == i64::MAX {
                        *seen_wild = true;
                    }
                    hir_alts.push(HirPattern::IntRange(lo, hi));
                }
                (TypeId::Bool, Pattern::Bool(true)) => {
                    if *seen_true {
                        return Err(Diagnostic::error(
                            "NX300",
                            span,
                            "rama duplicada 'true' en patrón '|'",
                        ));
                    }
                    *seen_true = true;
                    hir_alts.push(HirPattern::Bool(true));
                }
                (TypeId::Bool, Pattern::Bool(false)) => {
                    if *seen_false {
                        return Err(Diagnostic::error(
                            "NX300",
                            span,
                            "rama duplicada 'false' en patrón '|'",
                        ));
                    }
                    *seen_false = true;
                    hir_alts.push(HirPattern::Bool(false));
                }
                (
                    TypeId::Enum(eid),
                    Pattern::EnumVariant {
                        enum_name,
                        variant,
                        bind,
                    },
                ) => {
                    if bind.is_some() {
                        return Err(Diagnostic::error(
                            "NX300",
                            span,
                            "los patrones alternativos '|' solo soportan variantes unitarias sin enlace de datos",
                        ));
                    }
                    let en = &self.enums[eid.0 as usize];
                    if en.name != *enum_name {
                        return Err(Diagnostic::error(
                            "NX300",
                            span,
                            format!(
                                "patrón '{enum_name}::{variant}' no coincide con enum '{}'",
                                en.name
                            ),
                        ));
                    }
                    let Some((vidx, payload)) = en
                        .variants
                        .iter()
                        .enumerate()
                        .find(|(_, v)| v.name == *variant)
                        .map(|(i, v)| (i as u32, v.payload))
                    else {
                        return Err(Diagnostic::error(
                            "NX300",
                            span,
                            format!("variante desconocida '{variant}' en enum '{}'", en.name),
                        ));
                    };
                    if payload.is_some() {
                        return Err(Diagnostic::error(
                            "NX300",
                            span,
                            format!("variante '{enum_name}::{variant}' con payload no soportada dentro de patrón '|'"),
                        ));
                    }
                    if !seen_enum_variants.insert(vidx) {
                        return Err(Diagnostic::error(
                            "NX300",
                            span,
                            format!("rama duplicada '{enum_name}::{variant}' en patrón '|'"),
                        ));
                    }
                    hir_alts.push(HirPattern::EnumVariant {
                        enum_id: eid,
                        variant_idx: vidx,
                        bind: None,
                    });
                }
                (_, Pattern::Wildcard) => {
                    *seen_wild = true;
                    hir_alts.push(HirPattern::Wildcard);
                }
                _ => {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        format!(
                            "patrón alternativo '|' incompatible con tipo '{}'",
                            scrutinee_ty.display_name()
                        ),
                    ));
                }
            }
        }
        Ok(HirPattern::Or(hir_alts))
    }

    #[inline(never)]
    fn analyze_match_expr(
        &mut self,
        scrutinee: &Expr,
        arms: &[MatchExprArm],
        expected: Option<TypeId>,
        span: Span,
    ) -> Result<(HirExprKind, TypeId), Diagnostic> {
        let hs = self.analyze_expr(scrutinee)?;
        if !matches!(
            hs.ty,
            TypeId::OptionI64
                | TypeId::OptionF64
                | TypeId::OptionBool
                | TypeId::OptionString
                | TypeId::OptionStruct(_)
                | TypeId::OptionEnum(_)
                | TypeId::ResultI64
                | TypeId::ResultF64
                | TypeId::ResultBool
                | TypeId::ResultString
                | TypeId::ResultStruct(_)
                | TypeId::ResultEnum(_)
                | TypeId::Bool
                | TypeId::I64
                | TypeId::Enum(_)
                | TypeId::Struct(_)
        ) {
            return Err(Diagnostic::error(
                "NX300",
                scrutinee.span,
                format!(
                    "match requiere Option, Result, bool, i64, enum, struct o tupla (recibido '{}')",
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
        let mut seen_ints: BTreeSet<i64> = BTreeSet::new();
        let mut seen_enum_variants: BTreeSet<u32> = BTreeSet::new();
        let mut seen_wild = false;
        let mut hir_arms: Vec<HirMatchExprArm> = Vec::with_capacity(arms.len());
        let mut arm_ty: Option<TypeId> = expected;

        for arm in arms {
            let has_guard = arm.guard.is_some();
            self.push_scope();
            let hpat = match (&hs.ty, &arm.pattern) {
                (
                    TypeId::OptionI64
                    | TypeId::OptionF64
                    | TypeId::OptionBool
                    | TypeId::OptionString
                    | TypeId::OptionStruct(_)
                    | TypeId::OptionEnum(_),
                    Pattern::Some(b),
                ) => {
                    if !has_guard {
                        if seen_some {
                            self.pop_scope();
                            return Err(Diagnostic::error(
                                "NX300",
                                arm.span,
                                "rama duplicada 'Some' en match",
                            ));
                        }
                        seen_some = true;
                    }
                    let inner_ty = match hs.ty {
                        TypeId::OptionString => TypeId::String,
                        TypeId::OptionF64 => TypeId::F64,
                        TypeId::OptionBool | TypeId::ResultBool => TypeId::Bool,
                        TypeId::OptionStruct(sid) => TypeId::Struct(sid),
                        TypeId::OptionEnum(eid) | TypeId::ResultEnum(eid) => TypeId::Enum(eid),
                        _ => TypeId::I64,
                    };
                    let sid = self.define_symbol(b.clone(), inner_ty, false, arm.span)?;
                    HirPattern::Some(sid)
                }
                (
                    TypeId::OptionI64
                    | TypeId::OptionF64
                    | TypeId::OptionBool
                    | TypeId::OptionString
                    | TypeId::OptionStruct(_)
                    | TypeId::OptionEnum(_),
                    Pattern::None,
                ) => {
                    if !has_guard {
                        if seen_none {
                            self.pop_scope();
                            return Err(Diagnostic::error(
                                "NX300",
                                arm.span,
                                "rama duplicada 'None' en match",
                            ));
                        }
                        seen_none = true;
                    }
                    HirPattern::None
                }
                (
                    TypeId::ResultI64
                    | TypeId::ResultF64
                    | TypeId::ResultBool
                    | TypeId::ResultString
                    | TypeId::ResultStruct(_)
                    | TypeId::ResultEnum(_),
                    Pattern::Ok(b),
                ) => {
                    if !has_guard {
                        if seen_ok {
                            self.pop_scope();
                            return Err(Diagnostic::error(
                                "NX300",
                                arm.span,
                                "rama duplicada 'Ok' en match",
                            ));
                        }
                        seen_ok = true;
                    }
                    let ok_ty = match hs.ty {
                        TypeId::ResultF64 => TypeId::F64,
                        TypeId::ResultBool => TypeId::Bool,
                        TypeId::ResultString => TypeId::String,
                        TypeId::ResultStruct(sid) => TypeId::Struct(sid),
                        TypeId::ResultEnum(eid) => TypeId::Enum(eid),
                        _ => TypeId::I64,
                    };
                    let sid = self.define_symbol(b.clone(), ok_ty, false, arm.span)?;
                    HirPattern::Ok(sid)
                }
                (
                    TypeId::ResultI64
                    | TypeId::ResultF64
                    | TypeId::ResultBool
                    | TypeId::ResultString
                    | TypeId::ResultStruct(_)
                    | TypeId::ResultEnum(_),
                    Pattern::Err(b),
                ) => {
                    if !has_guard {
                        if seen_err {
                            self.pop_scope();
                            return Err(Diagnostic::error(
                                "NX300",
                                arm.span,
                                "rama duplicada 'Err' en match",
                            ));
                        }
                        seen_err = true;
                    }
                    let sid = self.define_symbol(b.clone(), TypeId::String, false, arm.span)?;
                    HirPattern::Err(sid)
                }
                (TypeId::Bool, Pattern::Bool(true)) => {
                    if !has_guard {
                        if seen_true {
                            self.pop_scope();
                            return Err(Diagnostic::error(
                                "NX300",
                                arm.span,
                                "rama duplicada 'true' en match",
                            ));
                        }
                        seen_true = true;
                    }
                    HirPattern::Bool(true)
                }
                (TypeId::Bool, Pattern::Bool(false)) => {
                    if !has_guard {
                        if seen_false {
                            self.pop_scope();
                            return Err(Diagnostic::error(
                                "NX300",
                                arm.span,
                                "rama duplicada 'false' en match",
                            ));
                        }
                        seen_false = true;
                    }
                    HirPattern::Bool(false)
                }
                (TypeId::I64, Pattern::Int(raw)) => {
                    let Some(v) = parse_i64_literal(raw) else {
                        self.pop_scope();
                        return Err(Diagnostic::error(
                            "NX300",
                            arm.span,
                            format!("literal i64 fuera de rango en patrón match: '{raw}'"),
                        ));
                    };
                    if !has_guard && !seen_ints.insert(v) {
                        self.pop_scope();
                        return Err(Diagnostic::error(
                            "NX300",
                            arm.span,
                            format!("rama duplicada '{v}' en match"),
                        ));
                    }
                    HirPattern::Int(v)
                }
                (TypeId::I64, Pattern::IntRange(lo_s, hi_s)) => {
                    let (Some(lo), Some(hi)) = (parse_i64_literal(lo_s), parse_i64_literal(hi_s))
                    else {
                        self.pop_scope();
                        return Err(Diagnostic::error(
                            "NX300",
                            arm.span,
                            format!("rango i64 fuera de rango en patrón match: '{lo_s}..={hi_s}'"),
                        ));
                    };
                    if lo > hi {
                        self.pop_scope();
                        return Err(Diagnostic::error(
                            "NX300",
                            arm.span,
                            format!("rango vacío en patrón match: {lo}..={hi} (lo > hi)"),
                        ));
                    }
                    if !has_guard && lo == i64::MIN && hi == i64::MAX {
                        seen_wild = true;
                    }
                    HirPattern::IntRange(lo, hi)
                }
                (ty, Pattern::Or(alts)) => {
                    let res = if has_guard {
                        let (mut st, mut sf, mut sw) = (false, false, false);
                        let mut si = BTreeSet::new();
                        let mut se = BTreeSet::new();
                        self.analyze_or_pattern(
                            *ty, alts, arm.span, &mut st, &mut sf, &mut si, &mut se, &mut sw,
                        )
                    } else {
                        self.analyze_or_pattern(
                            *ty,
                            alts,
                            arm.span,
                            &mut seen_true,
                            &mut seen_false,
                            &mut seen_ints,
                            &mut seen_enum_variants,
                            &mut seen_wild,
                        )
                    };
                    match res {
                        Ok(hp) => hp,
                        Err(d) => {
                            self.pop_scope();
                            return Err(d);
                        }
                    }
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
                    if !has_guard && !seen_enum_variants.insert(vidx) {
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
                (TypeId::Struct(sid), Pattern::Tuple(elems)) => {
                    let mut bound_names = HashSet::new();
                    let (hpat, irrefutable) =
                        match self.analyze_tuple_pattern(*sid, elems, arm.span, &mut bound_names) {
                            Ok(v) => v,
                            Err(d) => {
                                self.pop_scope();
                                return Err(d);
                            }
                        };
                    if !has_guard && irrefutable {
                        seen_wild = true;
                    }
                    hpat
                }
                (
                    TypeId::Struct(sid),
                    Pattern::Struct {
                        struct_name,
                        fields,
                        has_rest,
                    },
                ) => {
                    let mut bound_names = HashSet::new();
                    let (hpat, irrefutable) = match self.analyze_struct_pattern(
                        *sid,
                        struct_name,
                        fields,
                        *has_rest,
                        arm.span,
                        &mut bound_names,
                    ) {
                        Ok(v) => v,
                        Err(d) => {
                            self.pop_scope();
                            return Err(d);
                        }
                    };
                    if !has_guard && irrefutable {
                        seen_wild = true;
                    }
                    hpat
                }
                (_, Pattern::Wildcard) => {
                    if !has_guard {
                        seen_wild = true;
                    }
                    HirPattern::Wildcard
                }
                _ => {
                    self.pop_scope();
                    return Err(Diagnostic::error(
                        "NX300",
                        arm.span,
                        format!(
                            "patrón incompatible con tipo '{}' en expresión match",
                            hs.ty.display_name()
                        ),
                    ));
                }
            };
            let hguard = if let Some(g) = &arm.guard {
                let hg = match self.analyze_expr(g) {
                    Ok(e) => e,
                    Err(d) => {
                        self.pop_scope();
                        return Err(d);
                    }
                };
                if hg.ty != TypeId::Bool {
                    self.pop_scope();
                    return Err(Diagnostic::error(
                        "NX300",
                        g.span,
                        format!(
                            "guarda 'if' en rama match requiere bool (recibido '{}')",
                            hg.ty.display_name()
                        ),
                    ));
                }
                Some(Box::new(hg))
            } else {
                None
            };
            let hbody_res = self.analyze_expr_with_hint(&arm.body, arm_ty);
            self.pop_scope();
            let mut hbody = hbody_res?;
            if let Some(prev_ty) = arm_ty {
                if hbody.ty != prev_ty {
                    coerce_contextual_expr(&mut hbody, prev_ty);
                }
                if hbody.ty != prev_ty {
                    return Err(Diagnostic::error(
                        "NX300",
                        arm.body.span,
                        format!(
                            "ramas incompatibles en expresión match: esperado '{}', recibido '{}'",
                            prev_ty.display_name(),
                            hbody.ty.display_name()
                        ),
                    ));
                }
            } else {
                arm_ty = Some(hbody.ty);
            }
            hir_arms.push(HirMatchExprArm {
                pattern: hpat,
                guard: hguard,
                body: hbody,
                span: arm.span,
            });
        }

        let exhaustive = seen_wild
            || match hs.ty {
                TypeId::OptionI64
                | TypeId::OptionF64
                | TypeId::OptionBool
                | TypeId::OptionString
                | TypeId::OptionStruct(_)
                | TypeId::OptionEnum(_) => seen_some && seen_none,
                TypeId::ResultI64
                | TypeId::ResultF64
                | TypeId::ResultBool
                | TypeId::ResultString
                | TypeId::ResultStruct(_)
                | TypeId::ResultEnum(_) => seen_ok && seen_err,
                TypeId::Bool => seen_true && seen_false,
                TypeId::Enum(eid) => {
                    seen_enum_variants.len() == self.enums[eid.0 as usize].variants.len()
                }
                _ => false,
            };
        if !exhaustive || hir_arms.is_empty() {
            return Err(Diagnostic::error(
                "NX300",
                span,
                format!(
                    "match no exhaustivo sobre '{}' (cubre todas las variantes o añade '_')",
                    hs.ty.display_name()
                ),
            ));
        }

        let final_ty = arm_ty.unwrap_or(TypeId::Unit);
        Ok((
            HirExprKind::MatchExpr {
                scrutinee: Box::new(hs),
                arms: hir_arms,
            },
            final_ty,
        ))
    }

    #[inline(never)]
    fn analyze_builtin_call(
        &mut self,
        callee: &str,
        args: &[Expr],
        span: Span,
    ) -> Result<(HirExprKind, TypeId), Diagnostic> {
        match callee {
            "abs" | "abs_f64" | "sqrt" | "floor" | "ceil" | "trunc" | "round" | "copysign_f64"
            | "is_nan_f64" | "is_finite_f64" | "pow_f64" | "sin_f64" | "cos_f64" | "ln_f64"
            | "exp_f64" | "log10_f64" | "atan2_f64" | "hypot_f64" | "f64_min" | "f64_max"
            | "f64_clamp" | "lerp_f64" | "f64_signum" | "f64_rem_euclid" | "f64_fract"
            | "f64_to_radians" | "f64_to_degrees" | "f64_cbrt" | "f64_log2" | "f64_exp2"
            | "f64_tan" | "f64_asin" | "f64_acos" | "f64_sinh" | "f64_cosh" | "f64_tanh"
            | "f64_asinh" | "f64_acosh" | "f64_atanh" | "i64_to_f64" | "f64_to_i64"
            | "f64_to_i64_checked" | "min" | "max" | "clamp" => {
                self.analyze_builtin_call_math(callee, args, span)
            }
            "contains"
            | "trim"
            | "to_upper"
            | "to_lower"
            | "split"
            | "join"
            | "replace"
            | "append"
            | "list_slice"
            | "list_concat"
            | "list_take"
            | "list_drop"
            | "list_first"
            | "list_last"
            | "list_contains"
            | "str_lines"
            | "str_chars"
            | "str_split_whitespace"
            | "str_replace_first"
            | "list_dedup"
            | "list_sum_i64"
            | "list_sum_f64"
            | "list_min_i64"
            | "list_max_i64"
            | "str_trim_start"
            | "str_trim_end"
            | "str_count"
            | "map_contains_key" => self.analyze_builtin_call_collections(callee, args, span),
            "str_strip_prefix"
            | "str_strip_suffix"
            | "str_is_ascii"
            | "str_is_empty"
            | "str_trim_matches"
            | "list_min_f64"
            | "list_max_f64"
            | "list_count"
            | "list_sort_desc"
            | "list_zip_str"
            | "list_unique_count"
            | "list_chunk"
            | "list_window_sum"
            | "list_enumerate"
            | "list_partition_count"
            | "list_flatten_str"
            | "list_interleave"
            | "list_prefix_sum_i64"
            | "list_join_i64"
            | "list_running_max_i64"
            | "list_dedup_adjacent_str"
            | "list_running_min_i64"
            | "list_frequencies_str"
            | "list_argmax_i64"
            | "list_argmin_i64"
            | "list_median_i64"
            | "list_window_max_i64"
            | "map_get_or"
            | "map_merge"
            | "map_is_empty"
            | "map_filter_values"
            | "map_invert_str"
            | "map_entries"
            | "map_from_pairs"
            | "map_filter_keys_prefix"
            | "map_count_values_ge"
            | "map_update_add_i64"
            | "map_sum_values_i64"
            | "map_keys_sorted_by_val_i64"
            | "map_filter_min_i64"
            | "map_filter_max_i64"
            | "list_index_of"
            | "list_range"
            | "str_reverse"
            | "str_split_once"
            | "str_rsplit_once"
            | "str_lines_count"
            | "str_capitalize"
            | "str_truncate"
            | "str_ensure_prefix"
            | "str_ensure_suffix"
            | "str_between"
            | "str_rsplit_n"
            | "str_remove_matches"
            | "str_common_prefix"
            | "str_wrap_words"
            | "str_common_suffix"
            | "str_escape_json"
            | "str_indent_lines"
            | "str_dedent_lines"
            | "map_keys"
            | "map_values"
            | "map_remove"
            | "sort"
            | "reverse"
            | "starts_with"
            | "ends_with"
            | "parse_i64"
            | "parse_f64"
            | "parse_bool"
            | "parse_i64_radix"
            | "i64_to_hex"
            | "i64_to_bin"
            | "chars_len"
            | "str_slice"
            | "str_index_of"
            | "str_repeat"
            | "str_pad_left"
            | "str_pad_right" => self.analyze_builtin_call_tier8_and_str(callee, args, span),
            "list_map" | "list_filter" | "list_any" | "list_all" | "list_find" | "is_some"
            | "is_none" | "is_ok" | "is_err" | "unwrap_or" | "list_fold" => {
                self.analyze_builtin_call_hof_and_opt(callee, args, span)
            }
            "input_value" | "clear_input" | "channel" | "channel_str" | "chan_send"
            | "chan_try_send" | "chan_select_recv" | "chan_recv" | "chan_try_recv" | "chan_len"
            | "chan_is_closed" | "cancel_token" | "cancel_child" | "cancel" | "is_cancelled"
            | "chan_close" => self.analyze_builtin_call_runtime_and_bits(callee, args, span),
            _ => self.analyze_builtin_call_bytes_and_bits(callee, args, span),
        }
    }

    #[inline(never)]
    fn analyze_builtin_call_math(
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
            "abs_f64" | "sqrt" | "floor" | "ceil" | "trunc" | "round" | "sin_f64" | "cos_f64"
            | "ln_f64" | "exp_f64" | "log10_f64" => {
                if args.len() != 1 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        format!("{callee} espera 1 argumento f64"),
                    ));
                }
                let ha = self.analyze_expr(&args[0])?;
                if ha.ty != TypeId::F64 {
                    return Err(Diagnostic::error(
                        "NX300",
                        args[0].span,
                        format!(
                            "{callee} requiere operando f64 (recibido '{}')",
                            ha.ty.display_name()
                        ),
                    ));
                }
                let op = match callee {
                    "abs_f64" => BuiltinOp::Abs,
                    "sqrt" => BuiltinOp::Sqrt,
                    "floor" => BuiltinOp::Floor,
                    "ceil" => BuiltinOp::Ceil,
                    "trunc" => BuiltinOp::Trunc,
                    "sin_f64" => BuiltinOp::SinF64,
                    "cos_f64" => BuiltinOp::CosF64,
                    "ln_f64" => BuiltinOp::LnF64,
                    "exp_f64" => BuiltinOp::ExpF64,
                    "log10_f64" => BuiltinOp::Log10F64,
                    _ => BuiltinOp::Round,
                };
                Ok((HirExprKind::Builtin { op, args: vec![ha] }, TypeId::F64))
            }
            "copysign_f64" | "pow_f64" | "atan2_f64" | "hypot_f64" | "f64_min" | "f64_max"
            | "f64_rem_euclid" => {
                if args.len() != 2 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        format!("{callee} espera 2 argumentos (f64, f64)"),
                    ));
                }
                let a = self.analyze_expr(&args[0])?;
                let b = self.analyze_expr(&args[1])?;
                if a.ty != TypeId::F64 || b.ty != TypeId::F64 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        format!("{callee} requiere dos operandos f64"),
                    ));
                }
                let op = match callee {
                    "copysign_f64" => BuiltinOp::CopysignF64,
                    "pow_f64" => BuiltinOp::PowF64,
                    "atan2_f64" => BuiltinOp::Atan2F64,
                    "hypot_f64" => BuiltinOp::HypotF64,
                    "f64_min" => BuiltinOp::F64Min,
                    "f64_max" => BuiltinOp::F64Max,
                    _ => BuiltinOp::F64RemEuclid,
                };
                Ok((
                    HirExprKind::Builtin {
                        op,
                        args: vec![a, b],
                    },
                    TypeId::F64,
                ))
            }
            "f64_signum" | "f64_fract" | "f64_to_radians" | "f64_to_degrees" | "f64_cbrt"
            | "f64_log2" | "f64_exp2" | "f64_tan" | "f64_asin" | "f64_acos" | "f64_sinh"
            | "f64_cosh" | "f64_tanh" | "f64_asinh" | "f64_acosh" | "f64_atanh" => {
                if args.len() != 1 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        format!("{callee} espera 1 argumento f64"),
                    ));
                }
                let ha = self.analyze_expr(&args[0])?;
                if ha.ty != TypeId::F64 {
                    return Err(Diagnostic::error(
                        "NX300",
                        args[0].span,
                        format!(
                            "{callee} requiere operando f64 (recibido '{}')",
                            ha.ty.display_name()
                        ),
                    ));
                }
                let op = match callee {
                    "f64_signum" => BuiltinOp::F64Signum,
                    "f64_fract" => BuiltinOp::F64Fract,
                    "f64_to_radians" => BuiltinOp::F64ToRadians,
                    "f64_to_degrees" => BuiltinOp::F64ToDegrees,
                    "f64_cbrt" => BuiltinOp::F64Cbrt,
                    "f64_log2" => BuiltinOp::F64Log2,
                    "f64_exp2" => BuiltinOp::F64Exp2,
                    "f64_tan" => BuiltinOp::F64Tan,
                    "f64_asin" => BuiltinOp::F64Asin,
                    "f64_acos" => BuiltinOp::F64Acos,
                    "f64_sinh" => BuiltinOp::F64Sinh,
                    "f64_cosh" => BuiltinOp::F64Cosh,
                    "f64_tanh" => BuiltinOp::F64Tanh,
                    "f64_asinh" => BuiltinOp::F64Asinh,
                    "f64_acosh" => BuiltinOp::F64Acosh,
                    _ => BuiltinOp::F64Atanh,
                };
                Ok((HirExprKind::Builtin { op, args: vec![ha] }, TypeId::F64))
            }
            "f64_clamp" | "lerp_f64" => {
                if args.len() != 3 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        format!("{callee} espera 3 argumentos (f64, f64, f64)"),
                    ));
                }
                let a = self.analyze_expr(&args[0])?;
                let b = self.analyze_expr(&args[1])?;
                let c = self.analyze_expr(&args[2])?;
                if a.ty != TypeId::F64 || b.ty != TypeId::F64 || c.ty != TypeId::F64 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        format!("{callee} requiere tres operandos f64"),
                    ));
                }
                let op = if callee == "f64_clamp" {
                    BuiltinOp::F64Clamp
                } else {
                    BuiltinOp::LerpF64
                };
                Ok((
                    HirExprKind::Builtin {
                        op,
                        args: vec![a, b, c],
                    },
                    TypeId::F64,
                ))
            }
            "is_nan_f64" | "is_finite_f64" => {
                if args.len() != 1 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        format!("{callee} espera 1 argumento f64"),
                    ));
                }
                let ha = self.analyze_expr(&args[0])?;
                if ha.ty != TypeId::F64 {
                    return Err(Diagnostic::error(
                        "NX300",
                        args[0].span,
                        format!(
                            "{callee} requiere operando f64 (recibido '{}')",
                            ha.ty.display_name()
                        ),
                    ));
                }
                let op = if callee == "is_nan_f64" {
                    BuiltinOp::IsNanF64
                } else {
                    BuiltinOp::IsFiniteF64
                };
                Ok((HirExprKind::Builtin { op, args: vec![ha] }, TypeId::Bool))
            }
            "i64_to_f64" => {
                if args.len() != 1 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "i64_to_f64 espera 1 argumento i64",
                    ));
                }
                let ha = self.analyze_expr(&args[0])?;
                if ha.ty != TypeId::I64 {
                    return Err(Diagnostic::error(
                        "NX300",
                        args[0].span,
                        format!(
                            "i64_to_f64 requiere i64 (recibido '{}')",
                            ha.ty.display_name()
                        ),
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::I64ToF64,
                        args: vec![ha],
                    },
                    TypeId::F64,
                ))
            }
            "f64_to_i64" | "f64_to_i64_checked" => {
                if args.len() != 1 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        format!("{callee} espera 1 argumento f64"),
                    ));
                }
                let ha = self.analyze_expr(&args[0])?;
                if ha.ty != TypeId::F64 {
                    return Err(Diagnostic::error(
                        "NX300",
                        args[0].span,
                        format!(
                            "{callee} requiere f64 (recibido '{}')",
                            ha.ty.display_name()
                        ),
                    ));
                }
                if callee == "f64_to_i64" {
                    Ok((
                        HirExprKind::Builtin {
                            op: BuiltinOp::F64ToI64,
                            args: vec![ha],
                        },
                        TypeId::I64,
                    ))
                } else {
                    Ok((
                        HirExprKind::Builtin {
                            op: BuiltinOp::F64ToI64Checked,
                            args: vec![ha],
                        },
                        TypeId::OptionI64,
                    ))
                }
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
            "clamp" => {
                if args.len() != 3 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "clamp espera 3 argumentos (valor, min, max)",
                    ));
                }
                let x = self.analyze_expr(&args[0])?;
                let lo = self.analyze_expr(&args[1])?;
                let hi = self.analyze_expr(&args[2])?;
                if x.ty != lo.ty || x.ty != hi.ty || !matches!(x.ty, TypeId::I64 | TypeId::F64) {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "clamp requiere tres operandos homogéneos i64 o f64",
                    ));
                }
                let ty = x.ty;
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::Clamp,
                        args: vec![x, lo, hi],
                    },
                    ty,
                ))
            }
            _ => Err(Diagnostic::error(
                "NX300",
                span,
                format!("función no definida: '{callee}'"),
            )),
        }
    }

    #[inline(never)]
    fn analyze_builtin_call_collections(
        &mut self,
        callee: &str,
        args: &[Expr],
        span: Span,
    ) -> Result<(HirExprKind, TypeId), Diagnostic> {
        match callee {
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
                if !matches!(
                    target.ty,
                    TypeId::String
                        | TypeId::MapStringI64
                        | TypeId::MapStringF64
                        | TypeId::MapStringBool
                        | TypeId::MapStringString
                ) || needle.ty != TypeId::String
                {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "contains requiere (String, String) o (Map<String, _>, String)",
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
                    (TypeId::ListF64, TypeId::F64) => TypeId::ListF64,
                    (TypeId::ListBool, TypeId::Bool) => TypeId::ListBool,
                    (TypeId::ListString, TypeId::String) => TypeId::ListString,
                    (TypeId::ListStruct(s1), TypeId::Struct(s2)) if s1 == s2 => {
                        TypeId::ListStruct(s1)
                    }
                    (TypeId::ListEnum(e1), TypeId::Enum(e2)) if e1 == e2 => TypeId::ListEnum(e1),
                    _ => {
                        return Err(Diagnostic::error(
                            "NX300",
                            span,
                            format!(
                                "append requiere (List<T>, T) homogéneo, se encontró ('{}', '{}')",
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
            "list_slice" => {
                if args.len() != 3 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "list_slice espera 3 argumentos (List<T>, start: i64, end: i64)",
                    ));
                }
                let list = self.analyze_expr(&args[0])?;
                let start = self.analyze_expr(&args[1])?;
                let end = self.analyze_expr(&args[2])?;
                if !matches!(
                    list.ty,
                    TypeId::ListI64
                        | TypeId::ListF64
                        | TypeId::ListBool
                        | TypeId::ListString
                        | TypeId::ListStruct(_)
                        | TypeId::ListEnum(_)
                ) {
                    return Err(Diagnostic::error(
                        "NX300",
                        args[0].span,
                        format!(
                            "list_slice requiere List (recibido '{}')",
                            list.ty.display_name()
                        ),
                    ));
                }
                if start.ty != TypeId::I64 || end.ty != TypeId::I64 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "list_slice requiere límites start y end de tipo i64",
                    ));
                }
                let out_ty = list.ty;
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::ListSlice,
                        args: vec![list, start, end],
                    },
                    out_ty,
                ))
            }
            "list_concat" => {
                if args.len() != 2 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "list_concat espera 2 argumentos (List<T>, List<T>)",
                    ));
                }
                let a = self.analyze_expr(&args[0])?;
                let b = self.analyze_expr(&args[1])?;
                if !matches!(
                    a.ty,
                    TypeId::ListI64
                        | TypeId::ListF64
                        | TypeId::ListBool
                        | TypeId::ListString
                        | TypeId::ListStruct(_)
                        | TypeId::ListEnum(_)
                ) || a.ty != b.ty
                {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        format!(
                            "list_concat requiere dos listas homogéneas del mismo tipo (recibido '{}' y '{}')",
                            a.ty.display_name(),
                            b.ty.display_name()
                        ),
                    ));
                }
                let out_ty = a.ty;
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::ListConcat,
                        args: vec![a, b],
                    },
                    out_ty,
                ))
            }
            "list_take" | "list_drop" => {
                if args.len() != 2 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        format!("{callee} espera 2 argumentos (List<T>, n: i64)"),
                    ));
                }
                let list = self.analyze_expr(&args[0])?;
                if !matches!(
                    list.ty,
                    TypeId::ListI64
                        | TypeId::ListF64
                        | TypeId::ListBool
                        | TypeId::ListString
                        | TypeId::ListStruct(_)
                        | TypeId::ListEnum(_)
                ) {
                    return Err(Diagnostic::error(
                        "NX300",
                        args[0].span,
                        format!(
                            "{callee} requiere List (recibido '{}')",
                            list.ty.display_name()
                        ),
                    ));
                }
                let n = self.analyze_expr(&args[1])?;
                if n.ty != TypeId::I64 {
                    return Err(Diagnostic::error(
                        "NX300",
                        args[1].span,
                        format!(
                            "{callee} requiere conteo i64 (recibido '{}')",
                            n.ty.display_name()
                        ),
                    ));
                }
                let out_ty = list.ty;
                let op = if callee == "list_take" {
                    BuiltinOp::ListTake
                } else {
                    BuiltinOp::ListDrop
                };
                Ok((
                    HirExprKind::Builtin {
                        op,
                        args: vec![list, n],
                    },
                    out_ty,
                ))
            }
            "list_first" | "list_last" => {
                if args.len() != 1 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        format!("{callee} espera 1 argumento List<T>"),
                    ));
                }
                let list = self.analyze_expr(&args[0])?;
                let out_ty = match list.ty {
                    TypeId::ListI64 => TypeId::OptionI64,
                    TypeId::ListF64 => TypeId::OptionF64,
                    TypeId::ListBool => TypeId::OptionBool,
                    TypeId::ListString => TypeId::OptionString,
                    TypeId::ListStruct(sid) => TypeId::OptionStruct(sid),
                    TypeId::ListEnum(eid) => TypeId::OptionEnum(eid),
                    other => {
                        return Err(Diagnostic::error(
                            "NX300",
                            args[0].span,
                            format!(
                                "{callee} requiere List (recibido '{}')",
                                other.display_name()
                            ),
                        ));
                    }
                };
                let op = if callee == "list_first" {
                    BuiltinOp::ListFirst
                } else {
                    BuiltinOp::ListLast
                };
                Ok((
                    HirExprKind::Builtin {
                        op,
                        args: vec![list],
                    },
                    out_ty,
                ))
            }
            "list_contains" => {
                if args.len() != 2 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "list_contains espera 2 argumentos (List<T>, item: T)",
                    ));
                }
                let list = self.analyze_expr(&args[0])?;
                let item = self.analyze_expr(&args[1])?;
                let ok = matches!(
                    (list.ty, item.ty),
                    (TypeId::ListI64, TypeId::I64)
                        | (TypeId::ListF64, TypeId::F64)
                        | (TypeId::ListBool, TypeId::Bool)
                        | (TypeId::ListString, TypeId::String)
                );
                if !ok {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        format!(
                            "list_contains requiere (List<T>, T) homogéneo sobre i64/f64/bool/String (recibido '{}' y '{}')",
                            list.ty.display_name(),
                            item.ty.display_name()
                        ),
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::ListContains,
                        args: vec![list, item],
                    },
                    TypeId::Bool,
                ))
            }
            "str_lines" | "str_chars" | "str_split_whitespace" => {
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
                        format!(
                            "{callee} requiere String (recibido '{}')",
                            s.ty.display_name()
                        ),
                    ));
                }
                let op = match callee {
                    "str_lines" => BuiltinOp::StrLines,
                    "str_chars" => BuiltinOp::StrChars,
                    _ => BuiltinOp::StrSplitWhitespace,
                };
                Ok((
                    HirExprKind::Builtin { op, args: vec![s] },
                    TypeId::ListString,
                ))
            }
            "str_replace_first" => {
                if args.len() != 3 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "str_replace_first espera 3 argumentos (String, from: String, to: String)",
                    ));
                }
                let s = self.analyze_expr(&args[0])?;
                let from = self.analyze_expr(&args[1])?;
                let to = self.analyze_expr(&args[2])?;
                if s.ty != TypeId::String || from.ty != TypeId::String || to.ty != TypeId::String {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "str_replace_first requiere (String, String, String)",
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::StrReplaceFirst,
                        args: vec![s, from, to],
                    },
                    TypeId::String,
                ))
            }
            "list_dedup" => {
                if args.len() != 1 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "list_dedup espera 1 argumento List<i64|bool|String>",
                    ));
                }
                let list = self.analyze_expr(&args[0])?;
                let out_ty = match list.ty {
                    TypeId::ListI64 | TypeId::ListBool | TypeId::ListString => list.ty,
                    other => {
                        return Err(Diagnostic::error(
                            "NX300",
                            args[0].span,
                            format!(
                                "list_dedup requiere List<i64>, List<bool> o List<String> (recibido '{}')",
                                other.display_name()
                            ),
                        ));
                    }
                };
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::ListDedup,
                        args: vec![list],
                    },
                    out_ty,
                ))
            }
            "list_sum_i64" => {
                if args.len() != 1 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "list_sum_i64 espera 1 argumento List<i64>",
                    ));
                }
                let list = self.analyze_expr(&args[0])?;
                if list.ty != TypeId::ListI64 {
                    return Err(Diagnostic::error(
                        "NX300",
                        args[0].span,
                        format!(
                            "list_sum_i64 requiere List<i64> (recibido '{}')",
                            list.ty.display_name()
                        ),
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::ListSumI64,
                        args: vec![list],
                    },
                    TypeId::I64,
                ))
            }
            "list_sum_f64" => {
                if args.len() != 1 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "list_sum_f64 espera 1 argumento List<f64>",
                    ));
                }
                let list = self.analyze_expr(&args[0])?;
                if list.ty != TypeId::ListF64 {
                    return Err(Diagnostic::error(
                        "NX300",
                        args[0].span,
                        format!(
                            "list_sum_f64 requiere List<f64> (recibido '{}')",
                            list.ty.display_name()
                        ),
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::ListSumF64,
                        args: vec![list],
                    },
                    TypeId::F64,
                ))
            }
            "list_min_i64" | "list_max_i64" => {
                if args.len() != 1 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        format!("{callee} espera 1 argumento List<i64>"),
                    ));
                }
                let list = self.analyze_expr(&args[0])?;
                if list.ty != TypeId::ListI64 {
                    return Err(Diagnostic::error(
                        "NX300",
                        args[0].span,
                        format!(
                            "{callee} requiere List<i64> (recibido '{}')",
                            list.ty.display_name()
                        ),
                    ));
                }
                let op = if callee == "list_min_i64" {
                    BuiltinOp::ListMinI64
                } else {
                    BuiltinOp::ListMaxI64
                };
                Ok((
                    HirExprKind::Builtin {
                        op,
                        args: vec![list],
                    },
                    TypeId::OptionI64,
                ))
            }
            "str_trim_start" | "str_trim_end" => {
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
                        format!(
                            "{callee} requiere String (recibido '{}')",
                            s.ty.display_name()
                        ),
                    ));
                }
                let op = if callee == "str_trim_start" {
                    BuiltinOp::StrTrimStart
                } else {
                    BuiltinOp::StrTrimEnd
                };
                Ok((HirExprKind::Builtin { op, args: vec![s] }, TypeId::String))
            }
            "str_count" => {
                if args.len() != 2 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "str_count espera 2 argumentos (haystack: String, needle: String)",
                    ));
                }
                let hay = self.analyze_expr(&args[0])?;
                let needle = self.analyze_expr(&args[1])?;
                if hay.ty != TypeId::String || needle.ty != TypeId::String {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "str_count requiere (String, String)",
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::StrCount,
                        args: vec![hay, needle],
                    },
                    TypeId::I64,
                ))
            }
            "map_contains_key" => {
                if args.len() != 2 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "map_contains_key espera 2 argumentos (Map<String, V>, key: String)",
                    ));
                }
                let m = self.analyze_expr(&args[0])?;
                let k = self.analyze_expr(&args[1])?;
                if !matches!(
                    m.ty,
                    TypeId::MapStringI64
                        | TypeId::MapStringF64
                        | TypeId::MapStringBool
                        | TypeId::MapStringString
                ) {
                    return Err(Diagnostic::error(
                        "NX300",
                        args[0].span,
                        format!(
                            "map_contains_key requiere Map (recibido '{}')",
                            m.ty.display_name()
                        ),
                    ));
                }
                if k.ty != TypeId::String {
                    return Err(Diagnostic::error(
                        "NX300",
                        args[1].span,
                        format!(
                            "map_contains_key requiere clave String (recibido '{}')",
                            k.ty.display_name()
                        ),
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::MapContainsKey,
                        args: vec![m, k],
                    },
                    TypeId::Bool,
                ))
            }
            _ => Err(Diagnostic::error(
                "NX300",
                span,
                format!("función no definida: '{callee}'"),
            )),
        }
    }

    #[inline(never)]
    fn analyze_builtin_call_tier8_and_str(
        &mut self,
        callee: &str,
        args: &[Expr],
        span: Span,
    ) -> Result<(HirExprKind, TypeId), Diagnostic> {
        match callee {
            "str_strip_prefix" | "str_strip_suffix" => {
                if args.len() != 2 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        format!("{callee} espera 2 argumentos (String, String)"),
                    ));
                }
                let s = self.analyze_expr(&args[0])?;
                let pat = self.analyze_expr(&args[1])?;
                if s.ty != TypeId::String || pat.ty != TypeId::String {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        format!("{callee} requiere (String, String)"),
                    ));
                }
                let op = if callee == "str_strip_prefix" {
                    BuiltinOp::StrStripPrefix
                } else {
                    BuiltinOp::StrStripSuffix
                };
                Ok((
                    HirExprKind::Builtin {
                        op,
                        args: vec![s, pat],
                    },
                    TypeId::OptionString,
                ))
            }
            "str_is_ascii" => {
                if args.len() != 1 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "str_is_ascii espera 1 argumento String",
                    ));
                }
                let s = self.analyze_expr(&args[0])?;
                if s.ty != TypeId::String {
                    return Err(Diagnostic::error(
                        "NX300",
                        args[0].span,
                        format!(
                            "str_is_ascii requiere String (recibido '{}')",
                            s.ty.display_name()
                        ),
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::StrIsAscii,
                        args: vec![s],
                    },
                    TypeId::Bool,
                ))
            }
            "list_min_f64" | "list_max_f64" => {
                if args.len() != 1 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        format!("{callee} espera 1 argumento List<f64>"),
                    ));
                }
                let list = self.analyze_expr(&args[0])?;
                if list.ty != TypeId::ListF64 {
                    return Err(Diagnostic::error(
                        "NX300",
                        args[0].span,
                        format!(
                            "{callee} requiere List<f64> (recibido '{}')",
                            list.ty.display_name()
                        ),
                    ));
                }
                let op = if callee == "list_min_f64" {
                    BuiltinOp::ListMinF64
                } else {
                    BuiltinOp::ListMaxF64
                };
                Ok((
                    HirExprKind::Builtin {
                        op,
                        args: vec![list],
                    },
                    TypeId::OptionF64,
                ))
            }
            "list_count" => {
                if args.len() != 2 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "list_count espera 2 argumentos (List<T>, item: T)",
                    ));
                }
                let list = self.analyze_expr(&args[0])?;
                let item = self.analyze_expr(&args[1])?;
                let ok = matches!(
                    (list.ty, item.ty),
                    (TypeId::ListI64, TypeId::I64)
                        | (TypeId::ListF64, TypeId::F64)
                        | (TypeId::ListBool, TypeId::Bool)
                        | (TypeId::ListString, TypeId::String)
                );
                if !ok {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        format!(
                            "list_count requiere (List<T>, T) homogéneo sobre i64/f64/bool/String (recibido '{}' y '{}')",
                            list.ty.display_name(),
                            item.ty.display_name()
                        ),
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::ListCount,
                        args: vec![list, item],
                    },
                    TypeId::I64,
                ))
            }
            "map_get_or" => {
                if args.len() != 3 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "map_get_or espera 3 argumentos (Map<String, V>, key: String, default: V)",
                    ));
                }
                let m = self.analyze_expr(&args[0])?;
                let k = self.analyze_expr(&args[1])?;
                let d = self.analyze_expr(&args[2])?;
                let val_ty = match m.ty {
                    TypeId::MapStringI64 => TypeId::I64,
                    TypeId::MapStringF64 => TypeId::F64,
                    TypeId::MapStringBool => TypeId::Bool,
                    TypeId::MapStringString => TypeId::String,
                    _ => {
                        return Err(Diagnostic::error(
                            "NX300",
                            args[0].span,
                            format!(
                                "map_get_or requiere Map (recibido '{}')",
                                m.ty.display_name()
                            ),
                        ));
                    }
                };
                if k.ty != TypeId::String {
                    return Err(Diagnostic::error(
                        "NX300",
                        args[1].span,
                        format!(
                            "map_get_or requiere clave String (recibido '{}')",
                            k.ty.display_name()
                        ),
                    ));
                }
                if d.ty != val_ty {
                    return Err(Diagnostic::error(
                        "NX300",
                        args[2].span,
                        format!(
                            "map_get_or requiere valor por defecto '{}' compatible con el mapa (recibido '{}')",
                            val_ty.display_name(),
                            d.ty.display_name()
                        ),
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::MapGetOr,
                        args: vec![m, k, d],
                    },
                    val_ty,
                ))
            }
            "map_merge" => {
                if args.len() != 2 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "map_merge espera 2 argumentos (Map<String, V>, Map<String, V>)",
                    ));
                }
                let a = self.analyze_expr(&args[0])?;
                let b = self.analyze_expr(&args[1])?;
                if !matches!(
                    a.ty,
                    TypeId::MapStringI64
                        | TypeId::MapStringF64
                        | TypeId::MapStringBool
                        | TypeId::MapStringString
                ) || a.ty != b.ty
                {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        format!(
                            "map_merge requiere dos Map homogéneos del mismo tipo (recibido '{}' y '{}')",
                            a.ty.display_name(),
                            b.ty.display_name()
                        ),
                    ));
                }
                let out_ty = a.ty;
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::MapMerge,
                        args: vec![a, b],
                    },
                    out_ty,
                ))
            }
            "map_is_empty" => {
                if args.len() != 1 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "map_is_empty espera 1 argumento Map",
                    ));
                }
                let m = self.analyze_expr(&args[0])?;
                if !matches!(
                    m.ty,
                    TypeId::MapStringI64
                        | TypeId::MapStringF64
                        | TypeId::MapStringBool
                        | TypeId::MapStringString
                ) {
                    return Err(Diagnostic::error(
                        "NX300",
                        args[0].span,
                        format!(
                            "map_is_empty requiere Map (recibido '{}')",
                            m.ty.display_name()
                        ),
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::MapIsEmpty,
                        args: vec![m],
                    },
                    TypeId::Bool,
                ))
            }
            "i64_to_hex" | "i64_to_bin" => {
                if args.len() != 1 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        format!("{callee} espera 1 argumento i64"),
                    ));
                }
                let n = self.analyze_expr(&args[0])?;
                if n.ty != TypeId::I64 {
                    return Err(Diagnostic::error(
                        "NX300",
                        args[0].span,
                        format!("{callee} requiere i64 (recibido '{}')", n.ty.display_name()),
                    ));
                }
                let op = if callee == "i64_to_hex" {
                    BuiltinOp::I64ToHex
                } else {
                    BuiltinOp::I64ToBin
                };
                Ok((HirExprKind::Builtin { op, args: vec![n] }, TypeId::String))
            }
            "parse_i64_radix" => {
                if args.len() != 2 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "parse_i64_radix espera 2 argumentos (String, radix: i64)",
                    ));
                }
                let s = self.analyze_expr(&args[0])?;
                let r = self.analyze_expr(&args[1])?;
                if s.ty != TypeId::String || r.ty != TypeId::I64 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "parse_i64_radix requiere (String, i64)",
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::ParseI64Radix,
                        args: vec![s, r],
                    },
                    TypeId::ResultI64,
                ))
            }
            "list_unique_count" => {
                if args.len() != 1 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "list_unique_count espera 1 argumento List",
                    ));
                }
                let xs = self.analyze_expr(&args[0])?;
                if !matches!(
                    xs.ty,
                    TypeId::ListI64 | TypeId::ListF64 | TypeId::ListBool | TypeId::ListString
                ) {
                    return Err(Diagnostic::error(
                        "NX300",
                        args[0].span,
                        format!(
                            "list_unique_count requiere List<i64|f64|bool|String> (recibido '{}')",
                            xs.ty.display_name()
                        ),
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::ListUniqueCount,
                        args: vec![xs],
                    },
                    TypeId::I64,
                ))
            }
            "str_split_once" | "str_rsplit_once" => {
                if args.len() != 2 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        format!("{callee} espera 2 argumentos (String, String)"),
                    ));
                }
                let s = self.analyze_expr(&args[0])?;
                let sep = self.analyze_expr(&args[1])?;
                if s.ty != TypeId::String || sep.ty != TypeId::String {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        format!("{callee} requiere (String, String)"),
                    ));
                }
                let pair_sid = self.intern_tuple_struct(&[TypeId::String, TypeId::String], span);
                let op = if callee == "str_split_once" {
                    BuiltinOp::StrSplitOnce
                } else {
                    BuiltinOp::StrRsplitOnce
                };
                Ok((
                    HirExprKind::Builtin {
                        op,
                        args: vec![s, sep],
                    },
                    TypeId::OptionStruct(pair_sid),
                ))
            }
            "list_chunk" => {
                if args.len() != 3 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "list_chunk espera 3 argumentos (List<String>, size: i64, sep: String)",
                    ));
                }
                let xs = self.analyze_expr(&args[0])?;
                let sz = self.analyze_expr(&args[1])?;
                let sep = self.analyze_expr(&args[2])?;
                if xs.ty != TypeId::ListString || sz.ty != TypeId::I64 || sep.ty != TypeId::String {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "list_chunk requiere (List<String>, i64, String)",
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::ListChunk,
                        args: vec![xs, sz, sep],
                    },
                    TypeId::ListString,
                ))
            }
            "list_window_sum" => {
                if args.len() != 2 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "list_window_sum espera 2 argumentos (List<i64>, window: i64)",
                    ));
                }
                let xs = self.analyze_expr(&args[0])?;
                let win = self.analyze_expr(&args[1])?;
                if xs.ty != TypeId::ListI64 || win.ty != TypeId::I64 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "list_window_sum requiere (List<i64>, i64)",
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::ListWindowSum,
                        args: vec![xs, win],
                    },
                    TypeId::ListI64,
                ))
            }
            "map_filter_values" => {
                if args.len() != 3 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "map_filter_values espera 3 argumentos (Map<String, i64>, min: i64, max: i64)",
                    ));
                }
                let m = self.analyze_expr(&args[0])?;
                let lo = self.analyze_expr(&args[1])?;
                let hi = self.analyze_expr(&args[2])?;
                if m.ty != TypeId::MapStringI64 || lo.ty != TypeId::I64 || hi.ty != TypeId::I64 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "map_filter_values requiere (Map<String, i64>, i64, i64)",
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::MapFilterValues,
                        args: vec![m, lo, hi],
                    },
                    TypeId::MapStringI64,
                ))
            }
            "str_lines_count" | "str_capitalize" => {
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
                        format!(
                            "{callee} requiere String (recibido '{}')",
                            s.ty.display_name()
                        ),
                    ));
                }
                if callee == "str_lines_count" {
                    Ok((
                        HirExprKind::Builtin {
                            op: BuiltinOp::StrLinesCount,
                            args: vec![s],
                        },
                        TypeId::I64,
                    ))
                } else {
                    Ok((
                        HirExprKind::Builtin {
                            op: BuiltinOp::StrCapitalize,
                            args: vec![s],
                        },
                        TypeId::String,
                    ))
                }
            }
            "list_enumerate" => {
                if args.len() != 1 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "list_enumerate espera 1 argumento List<String>",
                    ));
                }
                let xs = self.analyze_expr(&args[0])?;
                if xs.ty != TypeId::ListString {
                    return Err(Diagnostic::error(
                        "NX300",
                        args[0].span,
                        format!(
                            "list_enumerate requiere List<String> (recibido '{}')",
                            xs.ty.display_name()
                        ),
                    ));
                }
                let pair_sid = self.intern_tuple_struct(&[TypeId::I64, TypeId::String], span);
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::ListEnumerate,
                        args: vec![xs],
                    },
                    TypeId::ListStruct(pair_sid),
                ))
            }
            "list_partition_count" => {
                if args.len() != 2 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "list_partition_count espera 2 argumentos (List<i64>, threshold: i64)",
                    ));
                }
                let xs = self.analyze_expr(&args[0])?;
                let thr = self.analyze_expr(&args[1])?;
                if xs.ty != TypeId::ListI64 || thr.ty != TypeId::I64 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "list_partition_count requiere (List<i64>, i64)",
                    ));
                }
                let pair_sid = self.intern_tuple_struct(&[TypeId::I64, TypeId::I64], span);
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::ListPartitionCount,
                        args: vec![xs, thr],
                    },
                    TypeId::Struct(pair_sid),
                ))
            }
            "map_invert_str" => {
                if args.len() != 1 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "map_invert_str espera 1 argumento Map<String, String>",
                    ));
                }
                let m = self.analyze_expr(&args[0])?;
                if m.ty != TypeId::MapStringString {
                    return Err(Diagnostic::error(
                        "NX300",
                        args[0].span,
                        format!(
                            "map_invert_str requiere Map<String, String> (recibido '{}')",
                            m.ty.display_name()
                        ),
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::MapInvertStr,
                        args: vec![m],
                    },
                    TypeId::MapStringString,
                ))
            }
            "str_truncate" => {
                if args.len() != 2 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "str_truncate espera 2 argumentos (String, max_chars: i64)",
                    ));
                }
                let s = self.analyze_expr(&args[0])?;
                let n = self.analyze_expr(&args[1])?;
                if s.ty != TypeId::String || n.ty != TypeId::I64 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "str_truncate requiere (String, i64)",
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::StrTruncate,
                        args: vec![s, n],
                    },
                    TypeId::String,
                ))
            }
            "str_ensure_prefix" | "str_ensure_suffix" => {
                if args.len() != 2 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        format!("{callee} espera 2 argumentos (String, String)"),
                    ));
                }
                let s = self.analyze_expr(&args[0])?;
                let affix = self.analyze_expr(&args[1])?;
                if s.ty != TypeId::String || affix.ty != TypeId::String {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        format!("{callee} requiere (String, String)"),
                    ));
                }
                let op = if callee == "str_ensure_prefix" {
                    BuiltinOp::StrEnsurePrefix
                } else {
                    BuiltinOp::StrEnsureSuffix
                };
                Ok((
                    HirExprKind::Builtin {
                        op,
                        args: vec![s, affix],
                    },
                    TypeId::String,
                ))
            }
            "list_flatten_str" => {
                if args.len() != 2 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "list_flatten_str espera 2 argumentos (List<String>, sep: String)",
                    ));
                }
                let xs = self.analyze_expr(&args[0])?;
                let sep = self.analyze_expr(&args[1])?;
                if xs.ty != TypeId::ListString || sep.ty != TypeId::String {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "list_flatten_str requiere (List<String>, String)",
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::ListFlattenStr,
                        args: vec![xs, sep],
                    },
                    TypeId::ListString,
                ))
            }
            "list_interleave" => {
                if args.len() != 2 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "list_interleave espera 2 argumentos (List<String>, List<String>)",
                    ));
                }
                let a = self.analyze_expr(&args[0])?;
                let b = self.analyze_expr(&args[1])?;
                if a.ty != TypeId::ListString || b.ty != TypeId::ListString {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "list_interleave requiere (List<String>, List<String>)",
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::ListInterleave,
                        args: vec![a, b],
                    },
                    TypeId::ListString,
                ))
            }
            "map_entries" => {
                if args.len() != 1 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "map_entries espera 1 argumento Map<String, String>",
                    ));
                }
                let m = self.analyze_expr(&args[0])?;
                if m.ty != TypeId::MapStringString {
                    return Err(Diagnostic::error(
                        "NX300",
                        args[0].span,
                        format!(
                            "map_entries requiere Map<String, String> (recibido '{}')",
                            m.ty.display_name()
                        ),
                    ));
                }
                let pair_sid = self.intern_tuple_struct(&[TypeId::String, TypeId::String], span);
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::MapEntries,
                        args: vec![m],
                    },
                    TypeId::ListStruct(pair_sid),
                ))
            }
            "map_from_pairs" => {
                if args.len() != 1 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "map_from_pairs espera 1 argumento List<(String, String)>",
                    ));
                }
                let pair_sid = self.intern_tuple_struct(&[TypeId::String, TypeId::String], span);
                let expected_ty = TypeId::ListStruct(pair_sid);
                let pairs = self.analyze_expr_with_hint(&args[0], Some(expected_ty))?;
                if pairs.ty != expected_ty {
                    return Err(Diagnostic::error(
                        "NX300",
                        args[0].span,
                        format!(
                            "map_from_pairs requiere List<(String, String)> (recibido '{}')",
                            pairs.ty.display_name()
                        ),
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::MapFromPairs,
                        args: vec![pairs],
                    },
                    TypeId::MapStringString,
                ))
            }
            "str_between" => {
                if args.len() != 3 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "str_between espera 3 argumentos (String, start: String, end: String)",
                    ));
                }
                let s = self.analyze_expr(&args[0])?;
                let st = self.analyze_expr(&args[1])?;
                let en = self.analyze_expr(&args[2])?;
                if s.ty != TypeId::String || st.ty != TypeId::String || en.ty != TypeId::String {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "str_between requiere (String, String, String)",
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::StrBetween,
                        args: vec![s, st, en],
                    },
                    TypeId::OptionString,
                ))
            }
            "list_prefix_sum_i64" => {
                if args.len() != 1 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "list_prefix_sum_i64 espera 1 argumento List<i64>",
                    ));
                }
                let xs = self.analyze_expr(&args[0])?;
                if xs.ty != TypeId::ListI64 {
                    return Err(Diagnostic::error(
                        "NX300",
                        args[0].span,
                        format!(
                            "list_prefix_sum_i64 requiere List<i64> (recibido '{}')",
                            xs.ty.display_name()
                        ),
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::ListPrefixSumI64,
                        args: vec![xs],
                    },
                    TypeId::ListI64,
                ))
            }
            "list_join_i64" => {
                if args.len() != 2 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "list_join_i64 espera 2 argumentos (List<i64>, sep: String)",
                    ));
                }
                let xs = self.analyze_expr(&args[0])?;
                let sep = self.analyze_expr(&args[1])?;
                if xs.ty != TypeId::ListI64 || sep.ty != TypeId::String {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "list_join_i64 requiere (List<i64>, String)",
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::ListJoinI64,
                        args: vec![xs, sep],
                    },
                    TypeId::String,
                ))
            }
            "map_filter_keys_prefix" => {
                if args.len() != 2 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "map_filter_keys_prefix espera 2 argumentos (Map<String, String>, prefix: String)",
                    ));
                }
                let m = self.analyze_expr(&args[0])?;
                let pref = self.analyze_expr(&args[1])?;
                if m.ty != TypeId::MapStringString || pref.ty != TypeId::String {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "map_filter_keys_prefix requiere (Map<String, String>, String)",
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::MapFilterKeysPrefix,
                        args: vec![m, pref],
                    },
                    TypeId::MapStringString,
                ))
            }
            "map_count_values_ge" => {
                if args.len() != 2 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "map_count_values_ge espera 2 argumentos (Map<String, i64>, threshold: i64)",
                    ));
                }
                let m = self.analyze_expr(&args[0])?;
                let thr = self.analyze_expr(&args[1])?;
                if m.ty != TypeId::MapStringI64 || thr.ty != TypeId::I64 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        format!(
                            "map_count_values_ge requiere (Map<String, i64>, i64) (recibido '{}')",
                            m.ty.display_name()
                        ),
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::MapCountValuesGe,
                        args: vec![m, thr],
                    },
                    TypeId::I64,
                ))
            }
            "str_rsplit_n" => {
                if args.len() != 3 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "str_rsplit_n espera 3 argumentos (String, sep: String, max_parts: i64)",
                    ));
                }
                let s = self.analyze_expr(&args[0])?;
                let sep = self.analyze_expr(&args[1])?;
                let n = self.analyze_expr(&args[2])?;
                if s.ty != TypeId::String || sep.ty != TypeId::String || n.ty != TypeId::I64 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "str_rsplit_n requiere (String, String, i64)",
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::StrRsplitN,
                        args: vec![s, sep, n],
                    },
                    TypeId::ListString,
                ))
            }
            "str_remove_matches" => {
                if args.len() != 2 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "str_remove_matches espera 2 argumentos (String, pat: String)",
                    ));
                }
                let s = self.analyze_expr(&args[0])?;
                let pat = self.analyze_expr(&args[1])?;
                if s.ty != TypeId::String || pat.ty != TypeId::String {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "str_remove_matches requiere (String, String)",
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::StrRemoveMatches,
                        args: vec![s, pat],
                    },
                    TypeId::String,
                ))
            }
            "list_running_max_i64" => {
                if args.len() != 1 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "list_running_max_i64 espera 1 argumento List<i64>",
                    ));
                }
                let xs = self.analyze_expr(&args[0])?;
                if xs.ty != TypeId::ListI64 {
                    return Err(Diagnostic::error(
                        "NX300",
                        args[0].span,
                        format!(
                            "list_running_max_i64 requiere List<i64> (recibido '{}')",
                            xs.ty.display_name()
                        ),
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::ListRunningMaxI64,
                        args: vec![xs],
                    },
                    TypeId::ListI64,
                ))
            }
            "list_dedup_adjacent_str" => {
                if args.len() != 1 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "list_dedup_adjacent_str espera 1 argumento List<String>",
                    ));
                }
                let xs = self.analyze_expr(&args[0])?;
                if xs.ty != TypeId::ListString {
                    return Err(Diagnostic::error(
                        "NX300",
                        args[0].span,
                        format!(
                            "list_dedup_adjacent_str requiere List<String> (recibido '{}')",
                            xs.ty.display_name()
                        ),
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::ListDedupAdjacentStr,
                        args: vec![xs],
                    },
                    TypeId::ListString,
                ))
            }
            "map_update_add_i64" => {
                if args.len() != 3 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "map_update_add_i64 espera 3 argumentos (Map<String, i64>, key: String, delta: i64)",
                    ));
                }
                let m = self.analyze_expr(&args[0])?;
                let k = self.analyze_expr(&args[1])?;
                let d = self.analyze_expr(&args[2])?;
                if m.ty != TypeId::MapStringI64 || k.ty != TypeId::String || d.ty != TypeId::I64 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "map_update_add_i64 requiere (Map<String, i64>, String, i64)",
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::MapUpdateAddI64,
                        args: vec![m, k, d],
                    },
                    TypeId::MapStringI64,
                ))
            }
            "map_sum_values_i64" => {
                if args.len() != 1 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "map_sum_values_i64 espera 1 argumento Map<String, i64>",
                    ));
                }
                let m = self.analyze_expr(&args[0])?;
                if m.ty != TypeId::MapStringI64 {
                    return Err(Diagnostic::error(
                        "NX300",
                        args[0].span,
                        format!(
                            "map_sum_values_i64 requiere Map<String, i64> (recibido '{}')",
                            m.ty.display_name()
                        ),
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::MapSumValuesI64,
                        args: vec![m],
                    },
                    TypeId::I64,
                ))
            }
            "str_common_prefix" => {
                if args.len() != 2 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "str_common_prefix espera 2 argumentos (String, String)",
                    ));
                }
                let a = self.analyze_expr(&args[0])?;
                let b = self.analyze_expr(&args[1])?;
                if a.ty != TypeId::String || b.ty != TypeId::String {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "str_common_prefix requiere (String, String)",
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::StrCommonPrefix,
                        args: vec![a, b],
                    },
                    TypeId::String,
                ))
            }
            "str_wrap_words" => {
                if args.len() != 2 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "str_wrap_words espera 2 argumentos (String, max_width: i64)",
                    ));
                }
                let s = self.analyze_expr(&args[0])?;
                let w = self.analyze_expr(&args[1])?;
                if s.ty != TypeId::String || w.ty != TypeId::I64 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "str_wrap_words requiere (String, i64)",
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::StrWrapWords,
                        args: vec![s, w],
                    },
                    TypeId::ListString,
                ))
            }
            "list_running_min_i64" => {
                if args.len() != 1 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "list_running_min_i64 espera 1 argumento List<i64>",
                    ));
                }
                let xs = self.analyze_expr(&args[0])?;
                if xs.ty != TypeId::ListI64 {
                    return Err(Diagnostic::error(
                        "NX300",
                        args[0].span,
                        format!(
                            "list_running_min_i64 requiere List<i64> (recibido '{}')",
                            xs.ty.display_name()
                        ),
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::ListRunningMinI64,
                        args: vec![xs],
                    },
                    TypeId::ListI64,
                ))
            }
            "list_frequencies_str" => {
                if args.len() != 1 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "list_frequencies_str espera 1 argumento List<String>",
                    ));
                }
                let xs = self.analyze_expr(&args[0])?;
                if xs.ty != TypeId::ListString {
                    return Err(Diagnostic::error(
                        "NX300",
                        args[0].span,
                        format!(
                            "list_frequencies_str requiere List<String> (recibido '{}')",
                            xs.ty.display_name()
                        ),
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::ListFrequenciesStr,
                        args: vec![xs],
                    },
                    TypeId::MapStringI64,
                ))
            }
            "map_keys_sorted_by_val_i64" => {
                if args.len() != 1 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "map_keys_sorted_by_val_i64 espera 1 argumento Map<String, i64>",
                    ));
                }
                let m = self.analyze_expr(&args[0])?;
                if m.ty != TypeId::MapStringI64 {
                    return Err(Diagnostic::error(
                        "NX300",
                        args[0].span,
                        format!(
                            "map_keys_sorted_by_val_i64 requiere Map<String, i64> (recibido '{}')",
                            m.ty.display_name()
                        ),
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::MapKeysSortedByValI64,
                        args: vec![m],
                    },
                    TypeId::ListString,
                ))
            }
            "str_common_suffix" => {
                if args.len() != 2 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "str_common_suffix espera 2 argumentos (String, String)",
                    ));
                }
                let a = self.analyze_expr(&args[0])?;
                let b = self.analyze_expr(&args[1])?;
                if a.ty != TypeId::String || b.ty != TypeId::String {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "str_common_suffix requiere (String, String)",
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::StrCommonSuffix,
                        args: vec![a, b],
                    },
                    TypeId::String,
                ))
            }
            "str_escape_json" => {
                if args.len() != 1 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "str_escape_json espera 1 argumento String",
                    ));
                }
                let s = self.analyze_expr(&args[0])?;
                if s.ty != TypeId::String {
                    return Err(Diagnostic::error(
                        "NX300",
                        args[0].span,
                        format!(
                            "str_escape_json requiere String (recibido '{}')",
                            s.ty.display_name()
                        ),
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::StrEscapeJson,
                        args: vec![s],
                    },
                    TypeId::String,
                ))
            }
            "list_argmax_i64" | "list_argmin_i64" => {
                if args.len() != 1 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        format!("{callee} espera 1 argumento List<i64>"),
                    ));
                }
                let xs = self.analyze_expr(&args[0])?;
                if xs.ty != TypeId::ListI64 {
                    return Err(Diagnostic::error(
                        "NX300",
                        args[0].span,
                        format!(
                            "{callee} requiere List<i64> (recibido '{}')",
                            xs.ty.display_name()
                        ),
                    ));
                }
                let op = if callee == "list_argmax_i64" {
                    BuiltinOp::ListArgmaxI64
                } else {
                    BuiltinOp::ListArgminI64
                };
                Ok((
                    HirExprKind::Builtin { op, args: vec![xs] },
                    TypeId::OptionI64,
                ))
            }
            "map_filter_min_i64" => {
                if args.len() != 2 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "map_filter_min_i64 espera 2 argumentos (Map<String, i64>, min_val: i64)",
                    ));
                }
                let m = self.analyze_expr(&args[0])?;
                let mv = self.analyze_expr(&args[1])?;
                if m.ty != TypeId::MapStringI64 || mv.ty != TypeId::I64 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "map_filter_min_i64 requiere (Map<String, i64>, i64)",
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::MapFilterMinI64,
                        args: vec![m, mv],
                    },
                    TypeId::MapStringI64,
                ))
            }
            "str_indent_lines" => {
                if args.len() != 2 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "str_indent_lines espera 2 argumentos (String, prefix: String)",
                    ));
                }
                let s = self.analyze_expr(&args[0])?;
                let p = self.analyze_expr(&args[1])?;
                if s.ty != TypeId::String || p.ty != TypeId::String {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "str_indent_lines requiere (String, String)",
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::StrIndentLines,
                        args: vec![s, p],
                    },
                    TypeId::String,
                ))
            }
            "str_dedent_lines" => {
                if args.len() != 1 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "str_dedent_lines espera 1 argumento String",
                    ));
                }
                let s = self.analyze_expr(&args[0])?;
                if s.ty != TypeId::String {
                    return Err(Diagnostic::error(
                        "NX300",
                        args[0].span,
                        format!(
                            "str_dedent_lines requiere String (recibido '{}')",
                            s.ty.display_name()
                        ),
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::StrDedentLines,
                        args: vec![s],
                    },
                    TypeId::String,
                ))
            }
            "list_median_i64" => {
                if args.len() != 1 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "list_median_i64 espera 1 argumento List<i64>",
                    ));
                }
                let xs = self.analyze_expr(&args[0])?;
                if xs.ty != TypeId::ListI64 {
                    return Err(Diagnostic::error(
                        "NX300",
                        args[0].span,
                        format!(
                            "list_median_i64 requiere List<i64> (recibido '{}')",
                            xs.ty.display_name()
                        ),
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::ListMedianI64,
                        args: vec![xs],
                    },
                    TypeId::OptionI64,
                ))
            }
            "list_window_max_i64" => {
                if args.len() != 2 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "list_window_max_i64 espera 2 argumentos (List<i64>, window: i64)",
                    ));
                }
                let xs = self.analyze_expr(&args[0])?;
                let k = self.analyze_expr(&args[1])?;
                if xs.ty != TypeId::ListI64 || k.ty != TypeId::I64 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "list_window_max_i64 requiere (List<i64>, i64)",
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::ListWindowMaxI64,
                        args: vec![xs, k],
                    },
                    TypeId::ListI64,
                ))
            }
            "map_filter_max_i64" => {
                if args.len() != 2 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "map_filter_max_i64 espera 2 argumentos (Map<String, i64>, max_val: i64)",
                    ));
                }
                let m = self.analyze_expr(&args[0])?;
                let mv = self.analyze_expr(&args[1])?;
                if m.ty != TypeId::MapStringI64 || mv.ty != TypeId::I64 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "map_filter_max_i64 requiere (Map<String, i64>, i64)",
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::MapFilterMaxI64,
                        args: vec![m, mv],
                    },
                    TypeId::MapStringI64,
                ))
            }
            "str_is_empty" => {
                if args.len() != 1 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "str_is_empty espera 1 argumento String",
                    ));
                }
                let s = self.analyze_expr(&args[0])?;
                if s.ty != TypeId::String {
                    return Err(Diagnostic::error(
                        "NX300",
                        args[0].span,
                        format!(
                            "str_is_empty requiere String (recibido '{}')",
                            s.ty.display_name()
                        ),
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::StrIsEmpty,
                        args: vec![s],
                    },
                    TypeId::Bool,
                ))
            }
            "str_trim_matches" => {
                if args.len() != 2 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "str_trim_matches espera 2 argumentos (s: String, chars: String)",
                    ));
                }
                let s = self.analyze_expr(&args[0])?;
                let ch = self.analyze_expr(&args[1])?;
                if s.ty != TypeId::String || ch.ty != TypeId::String {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "str_trim_matches requiere (String, String)",
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::StrTrimMatches,
                        args: vec![s, ch],
                    },
                    TypeId::String,
                ))
            }
            "list_sort_desc" => {
                if args.len() != 1 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "list_sort_desc espera 1 argumento List<i64|f64|String>",
                    ));
                }
                let xs = self.analyze_expr(&args[0])?;
                if !matches!(
                    xs.ty,
                    TypeId::ListI64 | TypeId::ListF64 | TypeId::ListString
                ) {
                    return Err(Diagnostic::error(
                        "NX300",
                        args[0].span,
                        format!(
                            "list_sort_desc requiere List<i64|f64|String> (recibido '{}')",
                            xs.ty.display_name()
                        ),
                    ));
                }
                let ty = xs.ty;
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::ListSortDesc,
                        args: vec![xs],
                    },
                    ty,
                ))
            }
            "list_zip_str" => {
                if args.len() != 3 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "list_zip_str espera 3 argumentos (List<String>, List<String>, sep: String)",
                    ));
                }
                let a = self.analyze_expr(&args[0])?;
                let b = self.analyze_expr(&args[1])?;
                let sep = self.analyze_expr(&args[2])?;
                if a.ty != TypeId::ListString
                    || b.ty != TypeId::ListString
                    || sep.ty != TypeId::String
                {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "list_zip_str requiere (List<String>, List<String>, String)",
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::ListZipStr,
                        args: vec![a, b, sep],
                    },
                    TypeId::ListString,
                ))
            }
            "list_index_of" => {
                if args.len() != 2 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "list_index_of espera 2 argumentos (List<T>, item: T)",
                    ));
                }
                let list = self.analyze_expr(&args[0])?;
                let item = self.analyze_expr(&args[1])?;
                let ok = matches!(
                    (list.ty, item.ty),
                    (TypeId::ListI64, TypeId::I64)
                        | (TypeId::ListF64, TypeId::F64)
                        | (TypeId::ListBool, TypeId::Bool)
                        | (TypeId::ListString, TypeId::String)
                );
                if !ok {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        format!(
                            "list_index_of requiere (List<T>, T) homogéneo sobre i64/f64/bool/String (recibido '{}' y '{}')",
                            list.ty.display_name(),
                            item.ty.display_name()
                        ),
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::ListIndexOf,
                        args: vec![list, item],
                    },
                    TypeId::OptionI64,
                ))
            }
            "list_range" => {
                if args.len() != 2 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "list_range espera 2 argumentos (start: i64, end: i64)",
                    ));
                }
                let start = self.analyze_expr(&args[0])?;
                let end = self.analyze_expr(&args[1])?;
                if start.ty != TypeId::I64 || end.ty != TypeId::I64 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "list_range requiere (i64, i64)",
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::ListRange,
                        args: vec![start, end],
                    },
                    TypeId::ListI64,
                ))
            }
            "str_reverse" => {
                if args.len() != 1 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "str_reverse espera 1 argumento String",
                    ));
                }
                let s = self.analyze_expr(&args[0])?;
                if s.ty != TypeId::String {
                    return Err(Diagnostic::error(
                        "NX300",
                        args[0].span,
                        format!(
                            "str_reverse requiere String (recibido '{}')",
                            s.ty.display_name()
                        ),
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::StrReverse,
                        args: vec![s],
                    },
                    TypeId::String,
                ))
            }
            "map_keys" => {
                if args.len() != 1 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "map_keys espera 1 argumento Map<String, V>",
                    ));
                }
                let m = self.analyze_expr(&args[0])?;
                if !matches!(
                    m.ty,
                    TypeId::MapStringI64
                        | TypeId::MapStringF64
                        | TypeId::MapStringBool
                        | TypeId::MapStringString
                ) {
                    return Err(Diagnostic::error(
                        "NX300",
                        args[0].span,
                        format!("map_keys requiere Map (recibido '{}')", m.ty.display_name()),
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::MapKeys,
                        args: vec![m],
                    },
                    TypeId::ListString,
                ))
            }
            "map_values" => {
                if args.len() != 1 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "map_values espera 1 argumento Map<String, V>",
                    ));
                }
                let m = self.analyze_expr(&args[0])?;
                let out_ty = match m.ty {
                    TypeId::MapStringI64 => TypeId::ListI64,
                    TypeId::MapStringF64 => TypeId::ListF64,
                    TypeId::MapStringBool => TypeId::ListBool,
                    TypeId::MapStringString => TypeId::ListString,
                    other => {
                        return Err(Diagnostic::error(
                            "NX300",
                            args[0].span,
                            format!(
                                "map_values requiere Map (recibido '{}')",
                                other.display_name()
                            ),
                        ));
                    }
                };
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::MapValues,
                        args: vec![m],
                    },
                    out_ty,
                ))
            }
            "map_remove" => {
                if args.len() != 2 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "map_remove espera 2 argumentos (Map<String, V>, key: String)",
                    ));
                }
                let m = self.analyze_expr(&args[0])?;
                let k = self.analyze_expr(&args[1])?;
                if !matches!(
                    m.ty,
                    TypeId::MapStringI64
                        | TypeId::MapStringF64
                        | TypeId::MapStringBool
                        | TypeId::MapStringString
                ) {
                    return Err(Diagnostic::error(
                        "NX300",
                        args[0].span,
                        format!(
                            "map_remove requiere Map (recibido '{}')",
                            m.ty.display_name()
                        ),
                    ));
                }
                if k.ty != TypeId::String {
                    return Err(Diagnostic::error(
                        "NX300",
                        args[1].span,
                        "map_remove requiere clave String",
                    ));
                }
                let out_ty = m.ty;
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::MapRemove,
                        args: vec![m, k],
                    },
                    out_ty,
                ))
            }
            "sort" | "reverse" => {
                if args.len() != 1 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        format!("{callee} espera 1 argumento List"),
                    ));
                }
                let list = self.analyze_expr(&args[0])?;
                let ok_ty = if callee == "reverse" {
                    matches!(
                        list.ty,
                        TypeId::ListI64
                            | TypeId::ListF64
                            | TypeId::ListBool
                            | TypeId::ListString
                            | TypeId::ListStruct(_)
                            | TypeId::ListEnum(_)
                    )
                } else {
                    matches!(
                        list.ty,
                        TypeId::ListI64 | TypeId::ListF64 | TypeId::ListBool | TypeId::ListString
                    )
                };
                if !ok_ty {
                    return Err(Diagnostic::error(
                        "NX300",
                        args[0].span,
                        format!("{callee} no soporta tipo '{}'", list.ty.display_name()),
                    ));
                }
                let out_ty = list.ty;
                let op = if callee == "sort" {
                    BuiltinOp::Sort
                } else {
                    BuiltinOp::Reverse
                };
                Ok((
                    HirExprKind::Builtin {
                        op,
                        args: vec![list],
                    },
                    out_ty,
                ))
            }
            "starts_with" | "ends_with" => {
                if args.len() != 2 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        format!("{callee} espera 2 argumentos (String, String)"),
                    ));
                }
                let s = self.analyze_expr(&args[0])?;
                let pat = self.analyze_expr(&args[1])?;
                if s.ty != TypeId::String || pat.ty != TypeId::String {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        format!("{callee} requiere (String, String)"),
                    ));
                }
                let op = if callee == "starts_with" {
                    BuiltinOp::StartsWith
                } else {
                    BuiltinOp::EndsWith
                };
                Ok((
                    HirExprKind::Builtin {
                        op,
                        args: vec![s, pat],
                    },
                    TypeId::Bool,
                ))
            }
            "parse_i64" => {
                if args.len() != 1 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "parse_i64 espera 1 argumento String",
                    ));
                }
                let s = self.analyze_expr(&args[0])?;
                if s.ty != TypeId::String {
                    return Err(Diagnostic::error(
                        "NX300",
                        args[0].span,
                        "parse_i64 requiere String",
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::ParseI64,
                        args: vec![s],
                    },
                    TypeId::ResultI64,
                ))
            }
            "parse_f64" => {
                if args.len() != 1 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "parse_f64 espera 1 argumento String",
                    ));
                }
                let s = self.analyze_expr(&args[0])?;
                if s.ty != TypeId::String {
                    return Err(Diagnostic::error(
                        "NX300",
                        args[0].span,
                        format!(
                            "parse_f64 requiere String (recibido '{}')",
                            s.ty.display_name()
                        ),
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::ParseF64,
                        args: vec![s],
                    },
                    TypeId::ResultF64,
                ))
            }
            "parse_bool" => {
                if args.len() != 1 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "parse_bool espera 1 argumento String",
                    ));
                }
                let s = self.analyze_expr(&args[0])?;
                if s.ty != TypeId::String {
                    return Err(Diagnostic::error(
                        "NX300",
                        args[0].span,
                        format!(
                            "parse_bool requiere String (recibido '{}')",
                            s.ty.display_name()
                        ),
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::ParseBool,
                        args: vec![s],
                    },
                    TypeId::ResultBool,
                ))
            }
            "chars_len" => {
                if args.len() != 1 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "chars_len espera 1 argumento String",
                    ));
                }
                let s = self.analyze_expr(&args[0])?;
                if s.ty != TypeId::String {
                    return Err(Diagnostic::error(
                        "NX300",
                        args[0].span,
                        format!(
                            "chars_len requiere String (recibido '{}')",
                            s.ty.display_name()
                        ),
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::CharsLen,
                        args: vec![s],
                    },
                    TypeId::I64,
                ))
            }
            "str_slice" => {
                if args.len() != 3 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "str_slice espera 3 argumentos (String, start: i64, end: i64)",
                    ));
                }
                let s = self.analyze_expr(&args[0])?;
                if s.ty != TypeId::String {
                    return Err(Diagnostic::error(
                        "NX300",
                        args[0].span,
                        format!(
                            "str_slice requiere String (recibido '{}')",
                            s.ty.display_name()
                        ),
                    ));
                }
                let start = self.analyze_expr(&args[1])?;
                let end = self.analyze_expr(&args[2])?;
                if start.ty != TypeId::I64 || end.ty != TypeId::I64 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "str_slice requiere índices start y end i64",
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::StrSlice,
                        args: vec![s, start, end],
                    },
                    TypeId::String,
                ))
            }
            "str_index_of" => {
                if args.len() != 2 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "str_index_of espera 2 argumentos (haystack: String, needle: String)",
                    ));
                }
                let hay = self.analyze_expr(&args[0])?;
                let needle = self.analyze_expr(&args[1])?;
                if hay.ty != TypeId::String || needle.ty != TypeId::String {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "str_index_of requiere (String, String)",
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::StrIndexOf,
                        args: vec![hay, needle],
                    },
                    TypeId::OptionI64,
                ))
            }
            "str_repeat" => {
                if args.len() != 2 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "str_repeat espera 2 argumentos (String, count: i64)",
                    ));
                }
                let s = self.analyze_expr(&args[0])?;
                let count = self.analyze_expr(&args[1])?;
                if s.ty != TypeId::String {
                    return Err(Diagnostic::error(
                        "NX300",
                        args[0].span,
                        format!(
                            "str_repeat requiere String (recibido '{}')",
                            s.ty.display_name()
                        ),
                    ));
                }
                if count.ty != TypeId::I64 {
                    return Err(Diagnostic::error(
                        "NX300",
                        args[1].span,
                        format!(
                            "str_repeat requiere count i64 (recibido '{}')",
                            count.ty.display_name()
                        ),
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::StrRepeat,
                        args: vec![s, count],
                    },
                    TypeId::String,
                ))
            }
            "str_pad_left" | "str_pad_right" => {
                if args.len() != 3 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        format!("{callee} espera 3 argumentos (String, width: i64, fill: String)"),
                    ));
                }
                let s = self.analyze_expr(&args[0])?;
                let width = self.analyze_expr(&args[1])?;
                let fill = self.analyze_expr(&args[2])?;
                if s.ty != TypeId::String || fill.ty != TypeId::String {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        format!("{callee} requiere String en texto y relleno"),
                    ));
                }
                if width.ty != TypeId::I64 {
                    return Err(Diagnostic::error(
                        "NX300",
                        args[1].span,
                        format!("{callee} requiere width i64"),
                    ));
                }
                let op = if callee == "str_pad_left" {
                    BuiltinOp::StrPadLeft
                } else {
                    BuiltinOp::StrPadRight
                };
                Ok((
                    HirExprKind::Builtin {
                        op,
                        args: vec![s, width, fill],
                    },
                    TypeId::String,
                ))
            }
            _ => Err(Diagnostic::error(
                "NX300",
                span,
                format!("función no definida: '{callee}'"),
            )),
        }
    }

    #[inline(never)]
    fn analyze_builtin_call_hof_and_opt(
        &mut self,
        callee: &str,
        args: &[Expr],
        span: Span,
    ) -> Result<(HirExprKind, TypeId), Diagnostic> {
        match callee {
            "list_map" => {
                if args.len() != 2 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "list_map espera 2 argumentos (lista, |x| expr)",
                    ));
                }
                let list = self.analyze_expr(&args[0])?;
                let param_ty = match list.ty {
                    TypeId::ListI64 => TypeId::I64,
                    TypeId::ListF64 => TypeId::F64,
                    TypeId::ListBool => TypeId::Bool,
                    TypeId::ListString => TypeId::String,
                    TypeId::ListStruct(sid) => TypeId::Struct(sid),
                    TypeId::ListEnum(eid) => TypeId::Enum(eid),
                    other => {
                        return Err(Diagnostic::error(
                            "NX300",
                            args[0].span,
                            format!(
                                "list_map requiere List (recibido '{}')",
                                other.display_name()
                            ),
                        ));
                    }
                };
                let ExprKind::Closure { params, body } = &args[1].kind else {
                    return Err(Diagnostic::error(
                        "NX300",
                        args[1].span,
                        "list_map requiere un closure '|x| ...' como segundo argumento",
                    ));
                };
                if params.len() != 1 {
                    return Err(Diagnostic::error(
                        "NX300",
                        args[1].span,
                        "el closure de list_map espera exactamente 1 parámetro",
                    ));
                }
                self.push_scope();
                let sid = self.define_symbol(params[0].clone(), param_ty, false, args[1].span)?;
                let hbody = self.analyze_expr(body);
                self.pop_scope();
                let hbody = hbody?;
                let out_ty = match hbody.ty {
                    TypeId::I64 => TypeId::ListI64,
                    TypeId::F64 => TypeId::ListF64,
                    TypeId::Bool => TypeId::ListBool,
                    TypeId::String => TypeId::ListString,
                    TypeId::Struct(osid) => TypeId::ListStruct(osid),
                    TypeId::Enum(oeid) => TypeId::ListEnum(oeid),
                    other => {
                        return Err(Diagnostic::error(
                            "NX300",
                            body.span,
                            format!(
                                "list_map soporta resultados i64, f64, bool, String, struct o enum (recibido '{}')",
                                other.display_name()
                            ),
                        ));
                    }
                };
                Ok((
                    HirExprKind::ListMap {
                        list: Box::new(list),
                        param: sid,
                        param_ty,
                        body: Box::new(hbody),
                    },
                    out_ty,
                ))
            }
            "list_filter" => {
                if args.len() != 2 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "list_filter espera 2 argumentos (lista, |x| pred)",
                    ));
                }
                let list = self.analyze_expr(&args[0])?;
                let (param_ty, out_ty) = match list.ty {
                    TypeId::ListI64 => (TypeId::I64, TypeId::ListI64),
                    TypeId::ListF64 => (TypeId::F64, TypeId::ListF64),
                    TypeId::ListBool => (TypeId::Bool, TypeId::ListBool),
                    TypeId::ListString => (TypeId::String, TypeId::ListString),
                    TypeId::ListStruct(sid) => (TypeId::Struct(sid), TypeId::ListStruct(sid)),
                    TypeId::ListEnum(eid) => (TypeId::Enum(eid), TypeId::ListEnum(eid)),
                    other => {
                        return Err(Diagnostic::error(
                            "NX300",
                            args[0].span,
                            format!(
                                "list_filter requiere List (recibido '{}')",
                                other.display_name()
                            ),
                        ));
                    }
                };
                let ExprKind::Closure { params, body } = &args[1].kind else {
                    return Err(Diagnostic::error(
                        "NX300",
                        args[1].span,
                        "list_filter requiere un closure '|x| ...' como segundo argumento",
                    ));
                };
                if params.len() != 1 {
                    return Err(Diagnostic::error(
                        "NX300",
                        args[1].span,
                        "el closure de list_filter espera exactamente 1 parámetro",
                    ));
                }
                self.push_scope();
                let sid = self.define_symbol(params[0].clone(), param_ty, false, args[1].span)?;
                let hbody = self.analyze_expr(body);
                self.pop_scope();
                let hbody = hbody?;
                if hbody.ty != TypeId::Bool {
                    return Err(Diagnostic::error(
                        "NX300",
                        body.span,
                        format!(
                            "el predicado de list_filter debe retornar bool (recibido '{}')",
                            hbody.ty.display_name()
                        ),
                    ));
                }
                Ok((
                    HirExprKind::ListFilter {
                        list: Box::new(list),
                        param: sid,
                        param_ty,
                        body: Box::new(hbody),
                    },
                    out_ty,
                ))
            }
            "list_any" | "list_all" => {
                if args.len() != 2 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        format!("{callee} espera 2 argumentos (lista, |x| pred)"),
                    ));
                }
                let list = self.analyze_expr(&args[0])?;
                let param_ty = match list.ty {
                    TypeId::ListI64 => TypeId::I64,
                    TypeId::ListF64 => TypeId::F64,
                    TypeId::ListBool => TypeId::Bool,
                    TypeId::ListString => TypeId::String,
                    TypeId::ListStruct(sid) => TypeId::Struct(sid),
                    TypeId::ListEnum(eid) => TypeId::Enum(eid),
                    other => {
                        return Err(Diagnostic::error(
                            "NX300",
                            args[0].span,
                            format!(
                                "{callee} requiere List (recibido '{}')",
                                other.display_name()
                            ),
                        ));
                    }
                };
                let ExprKind::Closure { params, body } = &args[1].kind else {
                    return Err(Diagnostic::error(
                        "NX300",
                        args[1].span,
                        format!("{callee} requiere un closure '|x| ...' como segundo argumento"),
                    ));
                };
                if params.len() != 1 {
                    return Err(Diagnostic::error(
                        "NX300",
                        args[1].span,
                        format!("el closure de {callee} espera exactamente 1 parámetro"),
                    ));
                }
                self.push_scope();
                let sid = self.define_symbol(params[0].clone(), param_ty, false, args[1].span)?;
                let hbody = self.analyze_expr(body);
                self.pop_scope();
                let hbody = hbody?;
                if hbody.ty != TypeId::Bool {
                    return Err(Diagnostic::error(
                        "NX300",
                        body.span,
                        format!(
                            "el predicado de {callee} debe retornar bool (recibido '{}')",
                            hbody.ty.display_name()
                        ),
                    ));
                }
                let kind = if callee == "list_any" {
                    HirExprKind::ListAny {
                        list: Box::new(list),
                        param: sid,
                        param_ty,
                        body: Box::new(hbody),
                    }
                } else {
                    HirExprKind::ListAll {
                        list: Box::new(list),
                        param: sid,
                        param_ty,
                        body: Box::new(hbody),
                    }
                };
                Ok((kind, TypeId::Bool))
            }
            "list_find" => {
                if args.len() != 2 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "list_find espera 2 argumentos (lista, |x| pred)",
                    ));
                }
                let list = self.analyze_expr(&args[0])?;
                let (param_ty, out_ty) = match list.ty {
                    TypeId::ListI64 => (TypeId::I64, TypeId::OptionI64),
                    TypeId::ListF64 => (TypeId::F64, TypeId::OptionF64),
                    TypeId::ListBool => (TypeId::Bool, TypeId::OptionBool),
                    TypeId::ListString => (TypeId::String, TypeId::OptionString),
                    TypeId::ListStruct(sid) => (TypeId::Struct(sid), TypeId::OptionStruct(sid)),
                    TypeId::ListEnum(eid) => (TypeId::Enum(eid), TypeId::OptionEnum(eid)),
                    other => {
                        return Err(Diagnostic::error(
                            "NX300",
                            args[0].span,
                            format!(
                                "list_find requiere List (recibido '{}')",
                                other.display_name()
                            ),
                        ));
                    }
                };
                let ExprKind::Closure { params, body } = &args[1].kind else {
                    return Err(Diagnostic::error(
                        "NX300",
                        args[1].span,
                        "list_find requiere un closure '|x| ...' como segundo argumento",
                    ));
                };
                if params.len() != 1 {
                    return Err(Diagnostic::error(
                        "NX300",
                        args[1].span,
                        "el closure de list_find espera exactamente 1 parámetro",
                    ));
                }
                self.push_scope();
                let sid = self.define_symbol(params[0].clone(), param_ty, false, args[1].span)?;
                let hbody = self.analyze_expr(body);
                self.pop_scope();
                let hbody = hbody?;
                if hbody.ty != TypeId::Bool {
                    return Err(Diagnostic::error(
                        "NX300",
                        body.span,
                        format!(
                            "el predicado de list_find debe retornar bool (recibido '{}')",
                            hbody.ty.display_name()
                        ),
                    ));
                }
                Ok((
                    HirExprKind::ListFind {
                        list: Box::new(list),
                        param: sid,
                        param_ty,
                        body: Box::new(hbody),
                    },
                    out_ty,
                ))
            }
            "is_some" | "is_none" => {
                if args.len() != 1 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        format!("{callee} espera 1 argumento Option<T>"),
                    ));
                }
                let opt = self.analyze_expr(&args[0])?;
                if !matches!(
                    opt.ty,
                    TypeId::OptionI64
                        | TypeId::OptionF64
                        | TypeId::OptionBool
                        | TypeId::OptionString
                        | TypeId::OptionStruct(_)
                        | TypeId::OptionEnum(_)
                ) {
                    return Err(Diagnostic::error(
                        "NX300",
                        args[0].span,
                        format!(
                            "{callee} requiere Option<T> (recibido '{}')",
                            opt.ty.display_name()
                        ),
                    ));
                }
                let op = if callee == "is_some" {
                    BuiltinOp::IsSome
                } else {
                    BuiltinOp::IsNone
                };
                Ok((
                    HirExprKind::Builtin {
                        op,
                        args: vec![opt],
                    },
                    TypeId::Bool,
                ))
            }
            "is_ok" | "is_err" => {
                if args.len() != 1 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        format!("{callee} espera 1 argumento Result<T, String>"),
                    ));
                }
                let res = self.analyze_expr(&args[0])?;
                if !matches!(
                    res.ty,
                    TypeId::ResultI64
                        | TypeId::ResultF64
                        | TypeId::ResultBool
                        | TypeId::ResultString
                        | TypeId::ResultStruct(_)
                        | TypeId::ResultEnum(_)
                ) {
                    return Err(Diagnostic::error(
                        "NX300",
                        args[0].span,
                        format!(
                            "{callee} requiere Result<T, String> (recibido '{}')",
                            res.ty.display_name()
                        ),
                    ));
                }
                let op = if callee == "is_ok" {
                    BuiltinOp::IsOk
                } else {
                    BuiltinOp::IsErr
                };
                Ok((
                    HirExprKind::Builtin {
                        op,
                        args: vec![res],
                    },
                    TypeId::Bool,
                ))
            }
            "unwrap_or" => {
                if args.len() != 2 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "unwrap_or espera 2 argumentos (Option/Result, valor_por_defecto)",
                    ));
                }
                let container = self.analyze_expr(&args[0])?;
                let inner_ty = match container.ty {
                    TypeId::OptionI64 | TypeId::ResultI64 => TypeId::I64,
                    TypeId::OptionF64 | TypeId::ResultF64 => TypeId::F64,
                    TypeId::OptionBool | TypeId::ResultBool => TypeId::Bool,
                    TypeId::OptionString | TypeId::ResultString => TypeId::String,
                    TypeId::OptionStruct(sid) | TypeId::ResultStruct(sid) => TypeId::Struct(sid),
                    TypeId::OptionEnum(eid) | TypeId::ResultEnum(eid) => TypeId::Enum(eid),
                    other => {
                        return Err(Diagnostic::error(
                            "NX300",
                            args[0].span,
                            format!(
                                "unwrap_or requiere Option<T> o Result<T, String> (recibido '{}')",
                                other.display_name()
                            ),
                        ));
                    }
                };
                let default_val = self.analyze_expr_with_hint(&args[1], Some(inner_ty))?;
                if default_val.ty != inner_ty {
                    return Err(Diagnostic::error(
                        "NX300",
                        args[1].span,
                        format!(
                            "valor por defecto de unwrap_or incompatible: esperado '{}', recibido '{}'",
                            inner_ty.display_name(),
                            default_val.ty.display_name()
                        ),
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::UnwrapOr,
                        args: vec![container, default_val],
                    },
                    inner_ty,
                ))
            }
            "list_fold" => {
                if args.len() != 3 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "list_fold espera 3 argumentos (lista, inicial, |acc, x| expr)",
                    ));
                }
                let list = self.analyze_expr(&args[0])?;
                let elem_ty = match list.ty {
                    TypeId::ListI64 => TypeId::I64,
                    TypeId::ListF64 => TypeId::F64,
                    TypeId::ListBool => TypeId::Bool,
                    TypeId::ListString => TypeId::String,
                    TypeId::ListStruct(sid) => TypeId::Struct(sid),
                    TypeId::ListEnum(eid) => TypeId::Enum(eid),
                    other => {
                        return Err(Diagnostic::error(
                            "NX300",
                            args[0].span,
                            format!(
                                "list_fold requiere List (recibido '{}')",
                                other.display_name()
                            ),
                        ));
                    }
                };
                let init = self.analyze_expr(&args[1])?;
                let acc_ty = init.ty;
                let ExprKind::Closure { params, body } = &args[2].kind else {
                    return Err(Diagnostic::error(
                        "NX300",
                        args[2].span,
                        "list_fold requiere un closure '|acc, x| ...' como tercer argumento",
                    ));
                };
                if params.len() != 2 {
                    return Err(Diagnostic::error(
                        "NX300",
                        args[2].span,
                        "el closure de list_fold espera exactamente 2 parámetros (acc, elem)",
                    ));
                }
                self.push_scope();
                let acc_sid = self.define_symbol(params[0].clone(), acc_ty, false, args[2].span)?;
                let elem_sid =
                    match self.define_symbol(params[1].clone(), elem_ty, false, args[2].span) {
                        Ok(s) => s,
                        Err(d) => {
                            self.pop_scope();
                            return Err(d);
                        }
                    };
                let hbody = self.analyze_expr(body);
                self.pop_scope();
                let hbody = hbody?;
                if hbody.ty != acc_ty {
                    return Err(Diagnostic::error(
                        "NX300",
                        body.span,
                        format!(
                            "list_fold esperaba tipo de acumulador '{}', se encontró '{}'",
                            acc_ty.display_name(),
                            hbody.ty.display_name()
                        ),
                    ));
                }
                Ok((
                    HirExprKind::ListFold {
                        list: Box::new(list),
                        init: Box::new(init),
                        acc: acc_sid,
                        elem: elem_sid,
                        elem_ty,
                        body: Box::new(hbody),
                    },
                    acc_ty,
                ))
            }
            _ => Err(Diagnostic::error(
                "NX300",
                span,
                format!("función no definida: '{callee}'"),
            )),
        }
    }

    #[inline(never)]
    fn analyze_builtin_call_runtime_and_bits(
        &mut self,
        callee: &str,
        args: &[Expr],
        span: Span,
    ) -> Result<(HirExprKind, TypeId), Diagnostic> {
        match callee {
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
            "channel" => {
                if self.in_app_view {
                    return Err(Diagnostic::error(
                        "NX500",
                        span,
                        "channel no está permitido dentro de 'view' pura (FR-03)",
                    ));
                }
                if args.len() != 1 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "channel espera 1 argumento i64 (capacidad acotada)",
                    ));
                }
                let cap = self.analyze_expr(&args[0])?;
                if cap.ty != TypeId::I64 {
                    return Err(Diagnostic::error(
                        "NX300",
                        args[0].span,
                        "channel requiere capacidad i64",
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::ChannelNew,
                        args: vec![cap],
                    },
                    TypeId::ChannelI64,
                ))
            }
            "channel_str" => {
                if self.in_app_view {
                    return Err(Diagnostic::error(
                        "NX500",
                        span,
                        "channel_str no está permitido dentro de 'view' pura (FR-03)",
                    ));
                }
                if args.len() != 1 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "channel_str espera 1 argumento i64 (capacidad acotada)",
                    ));
                }
                let cap = self.analyze_expr(&args[0])?;
                if cap.ty != TypeId::I64 {
                    return Err(Diagnostic::error(
                        "NX300",
                        args[0].span,
                        "channel_str requiere capacidad i64",
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::ChannelStrNew,
                        args: vec![cap],
                    },
                    TypeId::ChannelString,
                ))
            }
            "chan_send" | "chan_try_send" => {
                if self.in_app_view {
                    return Err(Diagnostic::error(
                        "NX500",
                        span,
                        format!("{callee} no está permitido dentro de 'view' pura (FR-03)"),
                    ));
                }
                if args.len() != 2 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        format!("{callee} espera 2 argumentos (Channel<T>, T)"),
                    ));
                }
                let ch = self.analyze_expr(&args[0])?;
                let val = self.analyze_expr(&args[1])?;
                let valid = matches!(
                    (ch.ty, val.ty),
                    (TypeId::ChannelI64, TypeId::I64) | (TypeId::ChannelString, TypeId::String)
                );
                if !valid {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        format!(
                            "{callee} requiere (Channel<i64>, i64) o (Channel<String>, String), se encontró ('{}', '{}')",
                            ch.ty.display_name(),
                            val.ty.display_name()
                        ),
                    ));
                }
                let op = if callee == "chan_try_send" {
                    BuiltinOp::ChanTrySend
                } else {
                    BuiltinOp::ChanSend
                };
                Ok((
                    HirExprKind::Builtin {
                        op,
                        args: vec![ch, val],
                    },
                    TypeId::Bool,
                ))
            }
            "chan_select_recv" => {
                if self.in_app_view {
                    return Err(Diagnostic::error(
                        "NX500",
                        span,
                        "chan_select_recv no está permitido dentro de 'view' pura (FR-03)",
                    ));
                }
                if args.len() != 2 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "chan_select_recv espera 2 argumentos (Channel<T>, Channel<T>)",
                    ));
                }
                let a = self.analyze_expr(&args[0])?;
                let b = self.analyze_expr(&args[1])?;
                let out_ty = match (a.ty, b.ty) {
                    (TypeId::ChannelI64, TypeId::ChannelI64) => TypeId::OptionI64,
                    (TypeId::ChannelString, TypeId::ChannelString) => TypeId::OptionString,
                    _ => {
                        return Err(Diagnostic::error(
                            "NX300",
                            span,
                            format!(
                                "chan_select_recv requiere dos canales homogéneos del mismo tipo (recibido '{}' y '{}')",
                                a.ty.display_name(),
                                b.ty.display_name()
                            ),
                        ));
                    }
                };
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::ChanSelectRecv,
                        args: vec![a, b],
                    },
                    out_ty,
                ))
            }
            "chan_recv" | "chan_try_recv" => {
                if self.in_app_view {
                    return Err(Diagnostic::error(
                        "NX500",
                        span,
                        format!("{callee} no está permitido dentro de 'view' pura (FR-03)"),
                    ));
                }
                if args.len() != 1 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        format!("{callee} espera 1 argumento Channel<i64> o Channel<String>"),
                    ));
                }
                let ch = self.analyze_expr(&args[0])?;
                let out_ty = match ch.ty {
                    TypeId::ChannelI64 => TypeId::OptionI64,
                    TypeId::ChannelString => TypeId::OptionString,
                    _ => {
                        return Err(Diagnostic::error(
                            "NX300",
                            args[0].span,
                            format!("{callee} requiere Channel<i64> o Channel<String>"),
                        ));
                    }
                };
                let op = if callee == "chan_try_recv" {
                    BuiltinOp::ChanTryRecv
                } else {
                    BuiltinOp::ChanRecv
                };
                Ok((HirExprKind::Builtin { op, args: vec![ch] }, out_ty))
            }
            "chan_len" => {
                if self.in_app_view {
                    return Err(Diagnostic::error(
                        "NX500",
                        span,
                        "chan_len no está permitido dentro de 'view' pura (FR-03)",
                    ));
                }
                if args.len() != 1 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "chan_len espera 1 argumento Channel<i64> o Channel<String>",
                    ));
                }
                let ch = self.analyze_expr(&args[0])?;
                if !matches!(ch.ty, TypeId::ChannelI64 | TypeId::ChannelString) {
                    return Err(Diagnostic::error(
                        "NX300",
                        args[0].span,
                        "chan_len requiere Channel<i64> o Channel<String>",
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::ChanLen,
                        args: vec![ch],
                    },
                    TypeId::I64,
                ))
            }
            "chan_is_closed" => {
                if self.in_app_view {
                    return Err(Diagnostic::error(
                        "NX500",
                        span,
                        "chan_is_closed no está permitido dentro de 'view' pura (FR-03)",
                    ));
                }
                if args.len() != 1 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "chan_is_closed espera 1 argumento Channel<i64> o Channel<String>",
                    ));
                }
                let ch = self.analyze_expr(&args[0])?;
                if !matches!(ch.ty, TypeId::ChannelI64 | TypeId::ChannelString) {
                    return Err(Diagnostic::error(
                        "NX300",
                        args[0].span,
                        "chan_is_closed requiere Channel<i64> o Channel<String>",
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::ChanIsClosed,
                        args: vec![ch],
                    },
                    TypeId::Bool,
                ))
            }
            "cancel_token" => {
                if self.in_app_view {
                    return Err(Diagnostic::error(
                        "NX500",
                        span,
                        "cancel_token no está permitido dentro de 'view' pura (FR-03)",
                    ));
                }
                if !args.is_empty() {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "cancel_token no espera argumentos",
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::CancelTokenNew,
                        args: Vec::new(),
                    },
                    TypeId::CancelToken,
                ))
            }
            "cancel_child" => {
                if self.in_app_view {
                    return Err(Diagnostic::error(
                        "NX500",
                        span,
                        "cancel_child no está permitido dentro de 'view' pura (FR-03)",
                    ));
                }
                if args.len() != 1 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "cancel_child espera 1 argumento CancelToken",
                    ));
                }
                let tok = self.analyze_expr(&args[0])?;
                if tok.ty != TypeId::CancelToken {
                    return Err(Diagnostic::error(
                        "NX300",
                        args[0].span,
                        "cancel_child requiere CancelToken",
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::CancelChild,
                        args: vec![tok],
                    },
                    TypeId::CancelToken,
                ))
            }
            "cancel" => {
                if self.in_app_view {
                    return Err(Diagnostic::error(
                        "NX500",
                        span,
                        "cancel no está permitido dentro de 'view' pura (FR-03)",
                    ));
                }
                if args.len() != 1 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "cancel espera 1 argumento CancelToken",
                    ));
                }
                let tok = self.analyze_expr(&args[0])?;
                if tok.ty != TypeId::CancelToken {
                    return Err(Diagnostic::error(
                        "NX300",
                        args[0].span,
                        "cancel requiere CancelToken",
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::Cancel,
                        args: vec![tok],
                    },
                    TypeId::Unit,
                ))
            }
            "is_cancelled" => {
                if self.in_app_view {
                    return Err(Diagnostic::error(
                        "NX500",
                        span,
                        "is_cancelled no está permitido dentro de 'view' pura (FR-03)",
                    ));
                }
                if args.len() != 1 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "is_cancelled espera 1 argumento CancelToken",
                    ));
                }
                let tok = self.analyze_expr(&args[0])?;
                if tok.ty != TypeId::CancelToken {
                    return Err(Diagnostic::error(
                        "NX300",
                        args[0].span,
                        "is_cancelled requiere CancelToken",
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::IsCancelled,
                        args: vec![tok],
                    },
                    TypeId::Bool,
                ))
            }
            "chan_close" => {
                if self.in_app_view {
                    return Err(Diagnostic::error(
                        "NX500",
                        span,
                        "chan_close no está permitido dentro de 'view' pura (FR-03)",
                    ));
                }
                if args.len() != 1 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "chan_close espera 1 argumento Channel<i64> o Channel<String>",
                    ));
                }
                let ch = self.analyze_expr(&args[0])?;
                if !matches!(ch.ty, TypeId::ChannelI64 | TypeId::ChannelString) {
                    return Err(Diagnostic::error(
                        "NX300",
                        args[0].span,
                        "chan_close requiere Channel<i64> o Channel<String>",
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::ChanClose,
                        args: vec![ch],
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

    #[inline(never)]
    fn analyze_builtin_call_bytes_and_bits(
        &mut self,
        callee: &str,
        args: &[Expr],
        span: Span,
    ) -> Result<(HirExprKind, TypeId), Diagnostic> {
        match callee {
            "bytes_new" => {
                if !args.is_empty() {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "bytes_new no espera argumentos",
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::BytesNew,
                        args: Vec::new(),
                    },
                    TypeId::Bytes,
                ))
            }
            "bytes_from_str" => {
                if args.len() != 1 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "bytes_from_str espera 1 argumento String",
                    ));
                }
                let s = self.analyze_expr(&args[0])?;
                if s.ty != TypeId::String {
                    return Err(Diagnostic::error(
                        "NX300",
                        args[0].span,
                        "bytes_from_str requiere String",
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::BytesFromStr,
                        args: vec![s],
                    },
                    TypeId::Bytes,
                ))
            }
            "bytes_to_str" => {
                if args.len() != 1 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "bytes_to_str espera 1 argumento Bytes",
                    ));
                }
                let b = self.analyze_expr(&args[0])?;
                if b.ty != TypeId::Bytes {
                    return Err(Diagnostic::error(
                        "NX300",
                        args[0].span,
                        "bytes_to_str requiere Bytes",
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::BytesToStr,
                        args: vec![b],
                    },
                    TypeId::ResultString,
                ))
            }
            "bytes_to_hex" => {
                if args.len() != 1 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "bytes_to_hex espera 1 argumento Bytes",
                    ));
                }
                let b = self.analyze_expr(&args[0])?;
                if b.ty != TypeId::Bytes {
                    return Err(Diagnostic::error(
                        "NX300",
                        args[0].span,
                        "bytes_to_hex requiere Bytes",
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::BytesToHex,
                        args: vec![b],
                    },
                    TypeId::String,
                ))
            }
            "bytes_starts_with" | "bytes_ends_with" | "bytes_eq" => {
                if args.len() != 2 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        format!("{callee} espera 2 argumentos (Bytes, Bytes)"),
                    ));
                }
                let a = self.analyze_expr(&args[0])?;
                let b = self.analyze_expr(&args[1])?;
                if a.ty != TypeId::Bytes || b.ty != TypeId::Bytes {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        format!("{callee} requiere (Bytes, Bytes)"),
                    ));
                }
                let op = match callee {
                    "bytes_starts_with" => BuiltinOp::BytesStartsWith,
                    "bytes_ends_with" => BuiltinOp::BytesEndsWith,
                    _ => BuiltinOp::BytesEq,
                };
                Ok((
                    HirExprKind::Builtin {
                        op,
                        args: vec![a, b],
                    },
                    TypeId::Bool,
                ))
            }
            "bytes_repeat" => {
                if args.len() != 2 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "bytes_repeat espera 2 argumentos (Bytes, count: i64)",
                    ));
                }
                let b = self.analyze_expr(&args[0])?;
                let c = self.analyze_expr(&args[1])?;
                if b.ty != TypeId::Bytes || c.ty != TypeId::I64 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "bytes_repeat requiere (Bytes, i64)",
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::BytesRepeat,
                        args: vec![b, c],
                    },
                    TypeId::Bytes,
                ))
            }
            "bytes_find" => {
                if args.len() != 2 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "bytes_find espera 2 argumentos (haystack: Bytes, needle: Bytes)",
                    ));
                }
                let hay = self.analyze_expr(&args[0])?;
                let needle = self.analyze_expr(&args[1])?;
                if hay.ty != TypeId::Bytes || needle.ty != TypeId::Bytes {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "bytes_find requiere (Bytes, Bytes)",
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::BytesFind,
                        args: vec![hay, needle],
                    },
                    TypeId::OptionI64,
                ))
            }
            "bytes_from_hex" => {
                if args.len() != 1 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "bytes_from_hex espera 1 argumento String",
                    ));
                }
                let s = self.analyze_expr(&args[0])?;
                if s.ty != TypeId::String {
                    return Err(Diagnostic::error(
                        "NX300",
                        args[0].span,
                        format!(
                            "bytes_from_hex requiere String (recibido '{}')",
                            s.ty.display_name()
                        ),
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::BytesFromHex,
                        args: vec![s],
                    },
                    TypeId::Bytes,
                ))
            }
            "bytes_reverse" => {
                if args.len() != 1 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "bytes_reverse espera 1 argumento Bytes",
                    ));
                }
                let b = self.analyze_expr(&args[0])?;
                if b.ty != TypeId::Bytes {
                    return Err(Diagnostic::error(
                        "NX300",
                        args[0].span,
                        format!(
                            "bytes_reverse requiere Bytes (recibido '{}')",
                            b.ty.display_name()
                        ),
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::BytesReverse,
                        args: vec![b],
                    },
                    TypeId::Bytes,
                ))
            }
            "bytes_pad_left" => {
                if args.len() != 3 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "bytes_pad_left espera 3 argumentos (Bytes, target_len: i64, fill: i64)",
                    ));
                }
                let b = self.analyze_expr(&args[0])?;
                let target_len = self.analyze_expr(&args[1])?;
                let fill = self.analyze_expr(&args[2])?;
                if b.ty != TypeId::Bytes || target_len.ty != TypeId::I64 || fill.ty != TypeId::I64 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "bytes_pad_left requiere (Bytes, i64, i64)",
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::BytesPadLeft,
                        args: vec![b, target_len, fill],
                    },
                    TypeId::Bytes,
                ))
            }
            "bytes_count_byte" => {
                if args.len() != 2 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "bytes_count_byte espera 2 argumentos (Bytes, byte: i64)",
                    ));
                }
                let b = self.analyze_expr(&args[0])?;
                let byte = self.analyze_expr(&args[1])?;
                if b.ty != TypeId::Bytes || byte.ty != TypeId::I64 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "bytes_count_byte requiere (Bytes, i64)",
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::BytesCountByte,
                        args: vec![b, byte],
                    },
                    TypeId::I64,
                ))
            }
            "bytes_slice_eq" => {
                if args.len() != 3 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "bytes_slice_eq espera 3 argumentos (Bytes, offset: i64, needle: Bytes)",
                    ));
                }
                let b = self.analyze_expr(&args[0])?;
                let off = self.analyze_expr(&args[1])?;
                let needle = self.analyze_expr(&args[2])?;
                if b.ty != TypeId::Bytes || off.ty != TypeId::I64 || needle.ty != TypeId::Bytes {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "bytes_slice_eq requiere (Bytes, i64, Bytes)",
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::BytesSliceEq,
                        args: vec![b, off, needle],
                    },
                    TypeId::Bool,
                ))
            }
            "bytes_chunks_hex" => {
                if args.len() != 2 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "bytes_chunks_hex espera 2 argumentos (Bytes, chunk_size: i64)",
                    ));
                }
                let b = self.analyze_expr(&args[0])?;
                let csz = self.analyze_expr(&args[1])?;
                if b.ty != TypeId::Bytes || csz.ty != TypeId::I64 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "bytes_chunks_hex requiere (Bytes, i64)",
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::BytesChunksHex,
                        args: vec![b, csz],
                    },
                    TypeId::ListString,
                ))
            }
            "bytes_starts_with_hex" => {
                if args.len() != 2 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "bytes_starts_with_hex espera 2 argumentos (Bytes, hex_prefix: String)",
                    ));
                }
                let b = self.analyze_expr(&args[0])?;
                let hp = self.analyze_expr(&args[1])?;
                if b.ty != TypeId::Bytes || hp.ty != TypeId::String {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "bytes_starts_with_hex requiere (Bytes, String)",
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::BytesStartsWithHex,
                        args: vec![b, hp],
                    },
                    TypeId::Bool,
                ))
            }
            "bytes_hamming_distance" => {
                if args.len() != 2 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "bytes_hamming_distance espera 2 argumentos (Bytes, Bytes)",
                    ));
                }
                let a = self.analyze_expr(&args[0])?;
                let b = self.analyze_expr(&args[1])?;
                if a.ty != TypeId::Bytes || b.ty != TypeId::Bytes {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "bytes_hamming_distance requiere (Bytes, Bytes)",
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::BytesHammingDistance,
                        args: vec![a, b],
                    },
                    TypeId::I64,
                ))
            }
            "bytes_ends_with_hex" => {
                if args.len() != 2 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "bytes_ends_with_hex espera 2 argumentos (Bytes, hex_suffix: String)",
                    ));
                }
                let b = self.analyze_expr(&args[0])?;
                let hs = self.analyze_expr(&args[1])?;
                if b.ty != TypeId::Bytes || hs.ty != TypeId::String {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "bytes_ends_with_hex requiere (Bytes, String)",
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::BytesEndsWithHex,
                        args: vec![b, hs],
                    },
                    TypeId::Bool,
                ))
            }
            "bytes_xor_hex" => {
                if args.len() != 2 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "bytes_xor_hex espera 2 argumentos (Bytes, hex_key: String)",
                    ));
                }
                let b = self.analyze_expr(&args[0])?;
                let hk = self.analyze_expr(&args[1])?;
                if b.ty != TypeId::Bytes || hk.ty != TypeId::String {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "bytes_xor_hex requiere (Bytes, String)",
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::BytesXorHex,
                        args: vec![b, hk],
                    },
                    TypeId::Bytes,
                ))
            }
            "bytes_trim_zero_prefix" => {
                if args.len() != 1 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "bytes_trim_zero_prefix espera 1 argumento Bytes",
                    ));
                }
                let b = self.analyze_expr(&args[0])?;
                if b.ty != TypeId::Bytes {
                    return Err(Diagnostic::error(
                        "NX300",
                        args[0].span,
                        format!(
                            "bytes_trim_zero_prefix requiere Bytes (recibido '{}')",
                            b.ty.display_name()
                        ),
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::BytesTrimZeroPrefix,
                        args: vec![b],
                    },
                    TypeId::Bytes,
                ))
            }
            "bytes_crc32" => {
                if args.len() != 1 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "bytes_crc32 espera 1 argumento Bytes",
                    ));
                }
                let b = self.analyze_expr(&args[0])?;
                if b.ty != TypeId::Bytes {
                    return Err(Diagnostic::error(
                        "NX300",
                        args[0].span,
                        format!(
                            "bytes_crc32 requiere Bytes (recibido '{}')",
                            b.ty.display_name()
                        ),
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::BytesCrc32,
                        args: vec![b],
                    },
                    TypeId::I64,
                ))
            }
            "bytes_push" => {
                if args.len() != 2 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "bytes_push espera 2 argumentos (Bytes, i64 en 0..=255)",
                    ));
                }
                let b = self.analyze_expr(&args[0])?;
                let v = self.analyze_expr(&args[1])?;
                if b.ty != TypeId::Bytes || v.ty != TypeId::I64 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "bytes_push requiere (Bytes, i64)",
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::BytesPush,
                        args: vec![b, v],
                    },
                    TypeId::Bytes,
                ))
            }
            "bytes_get" => {
                if args.len() != 2 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "bytes_get espera 2 argumentos (Bytes, i64)",
                    ));
                }
                let b = self.analyze_expr(&args[0])?;
                let i = self.analyze_expr(&args[1])?;
                if b.ty != TypeId::Bytes || i.ty != TypeId::I64 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "bytes_get requiere (Bytes, i64)",
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::BytesGet,
                        args: vec![b, i],
                    },
                    TypeId::OptionI64,
                ))
            }
            "bytes_slice" => {
                if args.len() != 3 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "bytes_slice espera 3 argumentos (Bytes, start: i64, end: i64)",
                    ));
                }
                let b = self.analyze_expr(&args[0])?;
                let start = self.analyze_expr(&args[1])?;
                let end = self.analyze_expr(&args[2])?;
                if b.ty != TypeId::Bytes || start.ty != TypeId::I64 || end.ty != TypeId::I64 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "bytes_slice requiere (Bytes, i64, i64)",
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::BytesSlice,
                        args: vec![b, start, end],
                    },
                    TypeId::Bytes,
                ))
            }
            "bytes_concat" | "bytes_xor" => {
                if args.len() != 2 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        format!("{callee} espera 2 argumentos (Bytes, Bytes)"),
                    ));
                }
                let a = self.analyze_expr(&args[0])?;
                let b = self.analyze_expr(&args[1])?;
                if a.ty != TypeId::Bytes || b.ty != TypeId::Bytes {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        format!("{callee} requiere (Bytes, Bytes)"),
                    ));
                }
                let op = if callee == "bytes_concat" {
                    BuiltinOp::BytesConcat
                } else {
                    BuiltinOp::BytesXor
                };
                Ok((
                    HirExprKind::Builtin {
                        op,
                        args: vec![a, b],
                    },
                    TypeId::Bytes,
                ))
            }
            "sha256_hex" => {
                if args.len() != 1 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "sha256_hex espera 1 argumento String o Bytes",
                    ));
                }
                let inp = self.analyze_expr(&args[0])?;
                if !matches!(inp.ty, TypeId::String | TypeId::Bytes) {
                    return Err(Diagnostic::error(
                        "NX300",
                        args[0].span,
                        "sha256_hex requiere String o Bytes",
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::Sha256Hex,
                        args: vec![inp],
                    },
                    TypeId::String,
                ))
            }
            "bit_not" | "count_ones" | "leading_zeros" | "trailing_zeros" | "leading_ones"
            | "trailing_ones" | "signum" | "ilog2" | "next_power_of_two" | "swap_bytes"
            | "reverse_bits" | "isqrt" | "saturating_abs" | "saturating_neg" => {
                if args.len() != 1 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        format!("{callee} espera 1 argumento i64"),
                    ));
                }
                let a = self.analyze_expr(&args[0])?;
                if a.ty != TypeId::I64 {
                    return Err(Diagnostic::error(
                        "NX300",
                        args[0].span,
                        format!("{callee} requiere i64 (recibido '{}')", a.ty.display_name()),
                    ));
                }
                let op = match callee {
                    "bit_not" => BuiltinOp::BitNot,
                    "count_ones" => BuiltinOp::CountOnes,
                    "leading_zeros" => BuiltinOp::LeadingZeros,
                    "trailing_zeros" => BuiltinOp::TrailingZeros,
                    "leading_ones" => BuiltinOp::LeadingOnes,
                    "trailing_ones" => BuiltinOp::TrailingOnes,
                    "signum" => BuiltinOp::Signum,
                    "ilog2" => BuiltinOp::Ilog2,
                    "next_power_of_two" => BuiltinOp::NextPowerOfTwo,
                    "swap_bytes" => BuiltinOp::SwapBytes,
                    "reverse_bits" => BuiltinOp::ReverseBits,
                    "isqrt" => BuiltinOp::Isqrt,
                    "saturating_abs" => BuiltinOp::SaturatingAbs,
                    _ => BuiltinOp::SaturatingNeg,
                };
                Ok((HirExprKind::Builtin { op, args: vec![a] }, TypeId::I64))
            }
            "is_power_of_two" => {
                if args.len() != 1 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "is_power_of_two espera 1 argumento i64",
                    ));
                }
                let a = self.analyze_expr(&args[0])?;
                if a.ty != TypeId::I64 {
                    return Err(Diagnostic::error(
                        "NX300",
                        args[0].span,
                        format!(
                            "is_power_of_two requiere i64 (recibido '{}')",
                            a.ty.display_name()
                        ),
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::IsPowerOfTwo,
                        args: vec![a],
                    },
                    TypeId::Bool,
                ))
            }
            "bit_and" | "bit_or" | "bit_xor" | "shl" | "shr" | "sar" | "bit_get" | "bit_set"
            | "bit_clear" | "rotate_left" | "rotate_right" | "saturating_add"
            | "saturating_sub" | "saturating_mul" | "wrapping_add" | "wrapping_sub"
            | "wrapping_mul" | "pow_i64" | "midpoint" | "div_euclid" | "rem_euclid"
            | "abs_diff" | "next_multiple_of" | "div_ceil" | "div_floor" => {
                if args.len() != 2 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        format!("{callee} espera 2 argumentos (i64, i64)"),
                    ));
                }
                let a = self.analyze_expr(&args[0])?;
                let b = self.analyze_expr(&args[1])?;
                if a.ty != TypeId::I64 || b.ty != TypeId::I64 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        format!("{callee} requiere (i64, i64)"),
                    ));
                }
                let op = match callee {
                    "bit_and" => BuiltinOp::BitAnd,
                    "bit_or" => BuiltinOp::BitOr,
                    "bit_xor" => BuiltinOp::BitXor,
                    "shl" => BuiltinOp::Shl,
                    "shr" => BuiltinOp::Shr,
                    "sar" => BuiltinOp::Sar,
                    "bit_get" => BuiltinOp::BitGet,
                    "bit_set" => BuiltinOp::BitSet,
                    "bit_clear" => BuiltinOp::BitClear,
                    "rotate_left" => BuiltinOp::RotateLeft,
                    "rotate_right" => BuiltinOp::RotateRight,
                    "saturating_add" => BuiltinOp::SaturatingAdd,
                    "saturating_sub" => BuiltinOp::SaturatingSub,
                    "saturating_mul" => BuiltinOp::SaturatingMul,
                    "wrapping_add" => BuiltinOp::WrappingAdd,
                    "wrapping_sub" => BuiltinOp::WrappingSub,
                    "wrapping_mul" => BuiltinOp::WrappingMul,
                    "pow_i64" => BuiltinOp::PowI64,
                    "midpoint" => BuiltinOp::Midpoint,
                    "div_euclid" => BuiltinOp::DivEuclid,
                    "rem_euclid" => BuiltinOp::RemEuclid,
                    "abs_diff" => BuiltinOp::AbsDiff,
                    "next_multiple_of" => BuiltinOp::NextMultipleOf,
                    "div_ceil" => BuiltinOp::DivCeil,
                    _ => BuiltinOp::DivFloor,
                };
                Ok((
                    HirExprKind::Builtin {
                        op,
                        args: vec![a, b],
                    },
                    TypeId::I64,
                ))
            }
            "checked_add" | "checked_sub" | "checked_mul" | "checked_div" | "checked_rem"
            | "checked_shl" | "checked_shr" | "checked_pow" => {
                if args.len() != 2 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        format!("{callee} espera 2 argumentos (i64, i64)"),
                    ));
                }
                let a = self.analyze_expr(&args[0])?;
                let b = self.analyze_expr(&args[1])?;
                if a.ty != TypeId::I64 || b.ty != TypeId::I64 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        format!("{callee} requiere (i64, i64)"),
                    ));
                }
                let op = match callee {
                    "checked_add" => BuiltinOp::CheckedAdd,
                    "checked_sub" => BuiltinOp::CheckedSub,
                    "checked_mul" => BuiltinOp::CheckedMul,
                    "checked_div" => BuiltinOp::CheckedDiv,
                    "checked_rem" => BuiltinOp::CheckedRem,
                    "checked_shl" => BuiltinOp::CheckedShl,
                    "checked_shr" => BuiltinOp::CheckedShr,
                    _ => BuiltinOp::CheckedPow,
                };
                Ok((
                    HirExprKind::Builtin {
                        op,
                        args: vec![a, b],
                    },
                    TypeId::OptionI64,
                ))
            }
            _ => Err(self.undefined_fn_error(span, callee)),
        }
    }
}

const KNOWN_BUILTINS: &[&str] = &[
    "print",
    "len",
    "to_string",
    "abs",
    "abs_f64",
    "sqrt",
    "floor",
    "ceil",
    "trunc",
    "round",
    "copysign_f64",
    "is_nan_f64",
    "is_finite_f64",
    "pow_f64",
    "sin_f64",
    "cos_f64",
    "ln_f64",
    "exp_f64",
    "log10_f64",
    "atan2_f64",
    "hypot_f64",
    "f64_min",
    "f64_max",
    "f64_clamp",
    "lerp_f64",
    "f64_signum",
    "f64_rem_euclid",
    "f64_fract",
    "f64_to_radians",
    "f64_to_degrees",
    "f64_cbrt",
    "f64_log2",
    "f64_exp2",
    "f64_tan",
    "f64_asin",
    "f64_acos",
    "f64_sinh",
    "f64_cosh",
    "f64_tanh",
    "f64_asinh",
    "f64_acosh",
    "f64_atanh",
    "i64_to_f64",
    "f64_to_i64",
    "f64_to_i64_checked",
    "i64_to_hex",
    "i64_to_bin",
    "parse_i64_radix",
    "pow_i64",
    "signum",
    "midpoint",
    "div_euclid",
    "rem_euclid",
    "is_power_of_two",
    "ilog2",
    "next_power_of_two",
    "abs_diff",
    "swap_bytes",
    "reverse_bits",
    "isqrt",
    "saturating_abs",
    "saturating_neg",
    "checked_rem",
    "leading_ones",
    "trailing_ones",
    "next_multiple_of",
    "min",
    "max",
    "clamp",
    "saturating_add",
    "saturating_sub",
    "saturating_mul",
    "wrapping_add",
    "wrapping_sub",
    "wrapping_mul",
    "checked_add",
    "checked_sub",
    "checked_mul",
    "checked_div",
    "contains",
    "trim",
    "to_upper",
    "to_lower",
    "chars_len",
    "str_slice",
    "str_index_of",
    "str_repeat",
    "str_pad_left",
    "str_pad_right",
    "str_lines",
    "str_lines_count",
    "str_capitalize",
    "str_truncate",
    "str_ensure_prefix",
    "str_ensure_suffix",
    "str_between",
    "str_rsplit_n",
    "str_remove_matches",
    "str_common_prefix",
    "str_wrap_words",
    "str_chars",
    "str_split_whitespace",
    "str_replace_first",
    "str_trim_start",
    "str_trim_end",
    "str_count",
    "str_strip_prefix",
    "str_strip_suffix",
    "str_is_ascii",
    "str_reverse",
    "str_is_empty",
    "str_trim_matches",
    "str_split_once",
    "str_rsplit_once",
    "split",
    "join",
    "replace",
    "append",
    "list_slice",
    "list_concat",
    "list_take",
    "list_drop",
    "list_first",
    "list_last",
    "list_contains",
    "list_dedup",
    "list_unique_count",
    "list_chunk",
    "list_window_sum",
    "list_enumerate",
    "list_partition_count",
    "list_flatten_str",
    "list_interleave",
    "list_prefix_sum_i64",
    "list_join_i64",
    "list_running_max_i64",
    "list_dedup_adjacent_str",
    "list_running_min_i64",
    "list_frequencies_str",
    "list_sum_i64",
    "list_sum_f64",
    "list_min_i64",
    "list_max_i64",
    "list_min_f64",
    "list_max_f64",
    "list_count",
    "list_index_of",
    "list_range",
    "list_sort_desc",
    "list_zip_str",
    "list_map",
    "list_filter",
    "list_fold",
    "list_any",
    "list_all",
    "list_find",
    "map_keys",
    "map_values",
    "map_remove",
    "map_contains_key",
    "map_get_or",
    "map_merge",
    "map_is_empty",
    "map_filter_values",
    "map_invert_str",
    "map_entries",
    "map_from_pairs",
    "map_filter_keys_prefix",
    "map_count_values_ge",
    "map_update_add_i64",
    "map_sum_values_i64",
    "map_keys_sorted_by_val_i64",
    "map_filter_min_i64",
    "str_common_suffix",
    "str_escape_json",
    "list_argmax_i64",
    "list_argmin_i64",
    "list_median_i64",
    "list_window_max_i64",
    "map_filter_max_i64",
    "str_indent_lines",
    "str_dedent_lines",
    "sort",
    "reverse",
    "starts_with",
    "ends_with",
    "parse_i64",
    "parse_f64",
    "parse_bool",
    "is_some",
    "is_none",
    "is_ok",
    "is_err",
    "unwrap_or",
    "input_value",
    "clear_input",
    "channel",
    "channel_str",
    "chan_send",
    "chan_try_send",
    "chan_recv",
    "chan_try_recv",
    "chan_select_recv",
    "chan_len",
    "chan_is_closed",
    "chan_close",
    "cancel_token",
    "cancel_child",
    "cancel",
    "is_cancelled",
    "bytes_new",
    "bytes_from_str",
    "bytes_to_str",
    "bytes_to_hex",
    "bytes_from_hex",
    "bytes_push",
    "bytes_get",
    "bytes_slice",
    "bytes_concat",
    "bytes_xor",
    "bytes_starts_with",
    "bytes_ends_with",
    "bytes_eq",
    "bytes_repeat",
    "bytes_find",
    "bytes_reverse",
    "bytes_pad_left",
    "bytes_count_byte",
    "bytes_slice_eq",
    "bytes_chunks_hex",
    "bytes_starts_with_hex",
    "bytes_hamming_distance",
    "bytes_ends_with_hex",
    "bytes_xor_hex",
    "bytes_trim_zero_prefix",
    "bytes_crc32",
    "sha256_hex",
    "bit_and",
    "bit_or",
    "bit_xor",
    "bit_not",
    "count_ones",
    "leading_zeros",
    "trailing_zeros",
    "rotate_left",
    "rotate_right",
    "shl",
    "shr",
    "sar",
    "div_ceil",
    "div_floor",
    "checked_shl",
    "checked_shr",
    "bit_get",
    "bit_set",
    "bit_clear",
    "checked_pow",
    "assert",
    "assert_eq",
    "db_put",
    "db_get",
    "http_status",
];

fn levenshtein(a: &str, b: &str) -> usize {
    let av: Vec<char> = a.chars().collect();
    let bv: Vec<char> = b.chars().collect();
    let m = av.len();
    let n = bv.len();
    if m == 0 {
        return n;
    }
    if n == 0 {
        return m;
    }
    let mut prev: Vec<usize> = (0..=n).collect();
    let mut curr = vec![0usize; n + 1];
    for (i, &ac) in av.iter().enumerate() {
        curr[0] = i + 1;
        for (j, &bc) in bv.iter().enumerate() {
            let cost = usize::from(ac != bc);
            curr[j + 1] = (prev[j + 1] + 1).min(curr[j] + 1).min(prev[j] + cost);
        }
        std::mem::swap(&mut prev, &mut curr);
    }
    prev[n]
}

fn did_you_mean<'a>(needle: &str, candidates: impl Iterator<Item = &'a str>) -> Option<String> {
    let nlen = needle.chars().count();
    if nlen < 2 {
        return None;
    }
    let max_dist = if nlen <= 3 { 1 } else { 2 };
    let mut best: Option<(usize, &str)> = None;
    for cand in candidates {
        if cand == needle || cand.starts_with("__") {
            continue;
        }
        let clen = cand.chars().count();
        if clen.abs_diff(nlen) > max_dist {
            continue;
        }
        let d = levenshtein(needle, cand);
        if d > 0 && d <= max_dist && d < nlen {
            let replace = match best {
                None => true,
                Some((bd, bc)) => d < bd || (d == bd && cand < bc),
            };
            if replace {
                best = Some((d, cand));
            }
        }
    }
    best.map(|(_, c)| c.to_string())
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

    #[test]
    fn suggests_did_you_mean_for_typos_in_idents_and_functions() {
        let p1 = parse("let total = 10; print(totla);").expect("parse");
        let e1 = analyze(&p1).expect_err("typo ident");
        assert_eq!(e1.code, "NX300");
        assert_eq!(e1.help.as_deref(), Some("¿quisiste decir 'total'?"));

        let p2 = parse("print(abs_dif(10, 3));").expect("parse");
        let e2 = analyze(&p2).expect_err("typo builtin");
        assert_eq!(e2.code, "NX300");
        assert_eq!(e2.help.as_deref(), Some("¿quisiste decir 'abs_diff'?"));

        let p3 = parse("fn compute_tax(x: i64) -> i64 { return x; } print(compute_txa(5));")
            .expect("parse");
        let e3 = analyze(&p3).expect_err("typo user fn");
        assert_eq!(e3.code, "NX300");
        assert_eq!(e3.help.as_deref(), Some("¿quisiste decir 'compute_tax'?"));
    }
}
