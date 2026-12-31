#![forbid(unsafe_code)]

use crate::diagnostic::Span;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Program {
    pub imports: Vec<ImportDecl>,
    pub capabilities: Vec<CapabilityDecl>,
    pub type_aliases: Vec<TypeAliasDecl>,
    pub consts: Vec<ConstDecl>,
    pub structs: Vec<StructDecl>,
    pub enums: Vec<EnumDecl>,
    pub traits: Vec<TraitDecl>,
    pub impls: Vec<ImplDecl>,
    pub functions: Vec<FnDecl>,
    pub views: Vec<ViewDecl>,
    pub apps: Vec<AppDecl>,
    pub tests: Vec<TestDecl>,
    #[serde(default)]
    pub properties: Vec<PropertyDecl>,
    pub statements: Vec<Stmt>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TypeAliasDecl {
    pub name: String,
    pub target: TypeRef,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConstDecl {
    pub name: String,
    pub ty: TypeRef,
    pub value: Expr,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum TestMockSpec {
    MockNet {
        url: String,
        status: i64,
        span: Span,
    },
    MockFs {
        path: String,
        content: String,
        span: Span,
    },
    MockClock {
        timestamp: i64,
        span: Span,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TestDecl {
    pub name: String,
    #[serde(default)]
    pub mocks: Vec<TestMockSpec>,
    pub body: Block,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PropertyParam {
    pub name: String,
    pub ty: TypeRef,
    /// Optional `(lo, hi, inclusive)` range constraint (`in lo..=hi` or `in lo..hi`).
    pub range: Option<(i64, i64, bool)>,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PropertyDecl {
    pub name: String,
    pub params: Vec<PropertyParam>,
    pub body: Block,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImportDecl {
    pub path: String,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StructFieldDecl {
    pub name: String,
    pub ty: TypeRef,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EnumVariantDecl {
    pub name: String,
    pub payload: Option<TypeRef>,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EnumDecl {
    pub name: String,
    pub type_params: Vec<TypeParam>,
    pub variants: Vec<EnumVariantDecl>,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TypeParam {
    pub name: String,
    pub bound: Option<String>,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StructDecl {
    pub name: String,
    pub type_params: Vec<TypeParam>,
    #[serde(default)]
    pub derives: Vec<String>,
    pub fields: Vec<StructFieldDecl>,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TraitMethodSig {
    pub name: String,
    pub params: Vec<Param>,
    pub return_type: Option<TypeRef>,
    pub effects: Vec<String>,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TraitDecl {
    pub name: String,
    pub methods: Vec<TraitMethodSig>,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImplDecl {
    pub type_params: Vec<TypeParam>,
    pub trait_name: Option<String>,
    pub target_type: String,
    pub target_type_args: Vec<TypeRef>,
    pub methods: Vec<FnDecl>,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AppStateDecl {
    pub name: String,
    pub ty: TypeRef,
    pub init: Expr,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AppHandlerDecl {
    pub action_id: String,
    pub body: Block,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AppDecl {
    pub name: String,
    pub high_contrast: Option<Expr>,
    pub rtl: Option<Expr>,
    pub states: Vec<AppStateDecl>,
    pub handlers: Vec<AppHandlerDecl>,
    pub view_items: Vec<ViewItem>,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ViewDecl {
    pub name: String,
    pub items: Vec<ViewItem>,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ViewItem {
    pub kind: ViewItemKind,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum ViewItemKind {
    Heading(Expr),
    Text(Expr),
    Button {
        label: Expr,
        action_id: Expr,
    },
    Input {
        label: Expr,
        placeholder: Expr,
        input_id: Expr,
    },
    If {
        cond: Expr,
        then_items: Vec<ViewItem>,
        else_items: Vec<ViewItem>,
    },
    For {
        var: String,
        iter: Expr,
        items: Vec<ViewItem>,
    },
    Row(Vec<ViewItem>),
    Card {
        title: Expr,
        items: Vec<ViewItem>,
    },
    Badge(Expr),
    Divider,
    Progress {
        label: Expr,
        percent: Expr,
    },
    CheckBox {
        label: Expr,
        checked: Expr,
        action_id: Expr,
    },
    Slider {
        label: Expr,
        value: Expr,
        min: Box<Expr>,
        max: Box<Expr>,
        action_id: Box<Expr>,
    },
    Tabs {
        labels: Expr,
        active: Expr,
        action_prefix: Expr,
    },
    VirtualList {
        label: Expr,
        items: Expr,
        viewport_height: Expr,
    },
    Select {
        label: Expr,
        options: Expr,
        selected: Box<Expr>,
        action_prefix: Box<Expr>,
    },
    Banner {
        kind: Expr,
        text: Expr,
    },
    Stat {
        label: Expr,
        value: Expr,
        delta: Expr,
    },
    Toggle {
        label: Expr,
        on: Expr,
        action_id: Expr,
    },
    Table {
        headers: Expr,
        rows: Expr,
    },
    CodeBlock(Expr),
    Chip {
        label: Expr,
        selected: Expr,
        action_id: Expr,
    },
    Modal {
        title: Expr,
        visible: Box<Expr>,
        close_action_id: Box<Expr>,
        items: Vec<ViewItem>,
    },
    Accordion {
        title: Expr,
        expanded: Box<Expr>,
        toggle_action_id: Box<Expr>,
        items: Vec<ViewItem>,
    },
    Toast {
        kind: Expr,
        text: Expr,
        visible: Box<Expr>,
        dismiss_action_id: Box<Expr>,
    },
    Breadcrumb {
        items: Expr,
        action_prefix: Expr,
    },
    Pagination {
        page: Expr,
        total_pages: Expr,
        action_prefix: Expr,
    },
    Stepper {
        steps: Expr,
        active_step: Expr,
        action_prefix: Expr,
    },
    TreeView {
        label: Expr,
        nodes: Expr,
        selected: Box<Expr>,
        action_prefix: Box<Expr>,
    },
    Gauge {
        label: Expr,
        value: Expr,
        max: Box<Expr>,
        unit: Box<Expr>,
    },
    SplitPane {
        ratio_pct: Expr,
        left: Vec<ViewItem>,
        right: Vec<ViewItem>,
    },
    Sparkline {
        label: Expr,
        samples: Expr,
        unit: Box<Expr>,
    },
    TagGroup {
        label: Expr,
        tags: Expr,
        active_idx: Box<Expr>,
        action_prefix: Box<Expr>,
    },
    StatusDot {
        label: Expr,
        level: Expr,
    },
    KeyValueList {
        title: Expr,
        pairs: Expr,
    },
    ProgressRing {
        label: Expr,
        percent: Expr,
    },
    Timeline {
        title: Expr,
        events: Expr,
    },
    BarChart {
        title: Expr,
        entries: Expr,
        unit: Box<Expr>,
    },
    Callout {
        kind: Expr,
        title: Expr,
        body: Box<Expr>,
    },
    MetricGrid {
        title: Expr,
        items: Expr,
    },
    LogStream {
        title: Expr,
        lines: Expr,
    },
    Heatmap {
        title: Expr,
        rows: Expr,
    },
    DiffView {
        title: Expr,
        lines: Expr,
    },
    Flamegraph {
        title: Expr,
        frames: Expr,
    },
    CommandPalette {
        title: Expr,
        items: Expr,
        selected: Box<Expr>,
        action_prefix: Box<Expr>,
    },
    KanbanBoard {
        title: Expr,
        columns: Expr,
    },
    AlertFeed {
        title: Expr,
        alerts: Expr,
        selected: Box<Expr>,
        action_prefix: Box<Expr>,
    },
    GanttChart {
        title: Expr,
        tasks: Expr,
    },
    Checklist {
        title: Expr,
        items: Expr,
        selected: Box<Expr>,
        action_prefix: Box<Expr>,
    },
    SparkBar {
        title: Expr,
        bars: Expr,
    },
    StepLog {
        title: Expr,
        steps: Expr,
        selected: Box<Expr>,
        action_prefix: Box<Expr>,
    },
    HexDump {
        title: Expr,
        rows: Expr,
    },
    FilterBar {
        title: Expr,
        filters: Expr,
        active_idx: Box<Expr>,
        action_prefix: Box<Expr>,
    },
    MatrixGrid {
        title: Expr,
        cells: Expr,
    },
    ActionBar {
        title: Expr,
        actions: Expr,
        active_idx: Box<Expr>,
        action_prefix: Box<Expr>,
    },
    RangeBar {
        title: Expr,
        ranges: Expr,
    },
    SegmentControl {
        title: Expr,
        segments: Expr,
        active_idx: Box<Expr>,
        action_prefix: Box<Expr>,
    },
    Candlestick {
        title: Expr,
        candles: Expr,
    },
    RadioGroup {
        title: Expr,
        options: Expr,
        active_idx: Box<Expr>,
        action_prefix: Box<Expr>,
    },
    MeterBar {
        title: Expr,
        meters: Expr,
    },
    TabStrip {
        title: Expr,
        tabs: Expr,
        active_idx: Box<Expr>,
        action_prefix: Box<Expr>,
    },
    DonutChart {
        title: Expr,
        slices: Expr,
    },
    ChipBar {
        title: Expr,
        chips: Expr,
        active_idx: Box<Expr>,
        action_prefix: Box<Expr>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CapabilityDecl {
    pub name: String,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TypeRef {
    pub name: String,
    pub args: Vec<TypeRef>,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ParamStructPattern {
    pub struct_name: String,
    pub fields: Vec<(String, bool, String)>,
    pub has_rest: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Param {
    pub name: String,
    pub ty: TypeRef,
    pub is_inout: bool,
    /// `ref` parameter: borrowed read-only, so the caller keeps ownership.
    #[serde(default)]
    pub is_ref: bool,
    pub destructure: Option<ParamStructPattern>,
    #[serde(default)]
    pub tuple_destructure: Option<Vec<(bool, String)>>,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FnDecl {
    pub name: String,
    #[serde(default)]
    pub is_async: bool,
    pub type_params: Vec<TypeParam>,
    pub params: Vec<Param>,
    pub return_type: Option<TypeRef>,
    pub effects: Vec<String>,
    pub requires: Vec<Expr>,
    pub ensures: Vec<Expr>,
    pub body: Block,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Block {
    pub statements: Vec<Stmt>,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Stmt {
    pub kind: StmtKind,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum StmtKind {
    Let {
        mutable: bool,
        name: String,
        ty: Option<TypeRef>,
        expr: Expr,
    },
    LetTuple {
        bindings: Vec<(bool, String)>,
        ty: Option<TypeRef>,
        expr: Expr,
    },
    LetElse {
        pattern: Pattern,
        expr: Expr,
        else_block: Block,
    },
    LetStruct {
        struct_name: String,
        fields: Vec<(String, bool, String)>,
        has_rest: bool,
        ty: Option<TypeRef>,
        expr: Expr,
    },
    Assign {
        name: String,
        expr: Expr,
    },
    IndexAssign {
        name: String,
        index: Expr,
        expr: Expr,
    },
    FieldAssign {
        name: String,
        field: String,
        expr: Expr,
    },
    Print(Expr),
    Assert(Expr),
    AssertEq {
        left: Expr,
        right: Expr,
    },
    AssertNe {
        left: Expr,
        right: Expr,
    },
    If {
        cond: Expr,
        then_block: Block,
        else_block: Option<Block>,
    },
    IfLet {
        pattern: Pattern,
        expr: Expr,
        then_block: Block,
        else_block: Option<Block>,
    },
    While {
        cond: Expr,
        invariants: Vec<Expr>,
        decreases: Option<Expr>,
        body: Block,
    },
    WhileLet {
        pattern: Pattern,
        expr: Expr,
        body: Block,
    },
    For {
        var: String,
        iter: Expr,
        body: Block,
    },
    ForTuple {
        vars: Vec<String>,
        iter: Expr,
        body: Block,
    },
    ForStruct {
        struct_name: String,
        fields: Vec<(String, bool, String)>,
        has_rest: bool,
        iter: Expr,
        body: Block,
    },
    ForRange {
        var: String,
        start: Box<Expr>,
        end: Box<Expr>,
        inclusive: bool,
        body: Block,
    },
    Break,
    Continue,
    Match {
        scrutinee: Expr,
        arms: Vec<MatchArm>,
    },
    Scope(Block),
    Spawn(Block),
    Return(Option<Expr>),
    Expr(Expr),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MatchArm {
    pub pattern: Pattern,
    pub guard: Option<Box<Expr>>,
    pub body: Block,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MatchExprArm {
    pub pattern: Pattern,
    pub guard: Option<Box<Expr>>,
    pub body: Expr,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Pattern {
    Some(Box<Pattern>),
    None,
    Ok(Box<Pattern>),
    Err(Box<Pattern>),
    Bool(bool),
    Int(String),
    IntRange(String, String),
    Or(Vec<Pattern>),
    EnumVariant {
        enum_name: String,
        variant: String,
        bind: Option<Box<Pattern>>,
    },
    Bind(String),
    Tuple(Vec<Pattern>),
    Struct {
        struct_name: String,
        fields: Vec<(String, Pattern)>,
        has_rest: bool,
    },
    Wildcard,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Expr {
    pub kind: ExprKind,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum ExprKind {
    IntLit(String),
    FloatLit(String),
    BoolLit(bool),
    StringLit(String),
    Ident(String),
    Unary {
        op: UnaryOp,
        operand: Box<Expr>,
    },
    Binary {
        op: BinaryOp,
        left: Box<Expr>,
        right: Box<Expr>,
    },
    Call {
        callee: String,
        args: Vec<Expr>,
    },
    Some(Box<Expr>),
    NoneLit,
    Ok(Box<Expr>),
    Err(Box<Expr>),
    ListLit(Vec<Expr>),
    TupleLit(Vec<Expr>),
    MapLit(Vec<(Expr, Expr)>),
    Index {
        target: Box<Expr>,
        index: Box<Expr>,
    },
    Len(Box<Expr>),
    ToString(Box<Expr>),
    DbPut {
        key: Box<Expr>,
        value: Box<Expr>,
    },
    DbGet(Box<Expr>),
    HttpStatus(Box<Expr>),
    StructInit {
        name: String,
        fields: Vec<(String, Expr)>,
    },
    FieldAccess {
        target: Box<Expr>,
        field: String,
    },
    MethodCall {
        receiver: Box<Expr>,
        method: String,
        args: Vec<Expr>,
    },
    Try(Box<Expr>),
    Await(Box<Expr>),
    InoutArg(String),
    Closure {
        params: Vec<String>,
        body: Box<Expr>,
    },
    EnumVariant {
        enum_name: String,
        type_args: Vec<TypeRef>,
        variant: String,
        payload: Option<Box<Expr>>,
    },
    IfExpr {
        cond: Box<Expr>,
        then_expr: Box<Expr>,
        else_expr: Box<Expr>,
    },
    IfLetExpr {
        pattern: Pattern,
        expr: Box<Expr>,
        then_expr: Box<Expr>,
        else_expr: Box<Expr>,
    },
    MatchExpr {
        scrutinee: Box<Expr>,
        arms: Vec<MatchExprArm>,
    },
    Matches {
        expr: Box<Expr>,
        pattern: Pattern,
        guard: Option<Box<Expr>>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum UnaryOp {
    Neg,
    Not,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum BinaryOp {
    Add,
    Sub,
    Mul,
    Div,
    Rem,
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
    And,
    Or,
}
