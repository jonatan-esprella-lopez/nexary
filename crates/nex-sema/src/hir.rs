use nex_syntax::{BinaryOp, Span, UnaryOp};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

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
    I32,
    I16,
    I8,
    U64,
    U32,
    U16,
    U8,
    F64,
    F32,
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
    ResultBytes,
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
    Vec4f32,
    Vec4i64,
    Vec8u8,
    ChannelI64,
    ChannelString,
    CancelToken,
    FutureI64,
    FutureF64,
    FutureBool,
    FutureString,
    FutureBytes,
    FutureStruct(StructId),
    FutureEnum(EnumId),
    FutureOptionI64,
    FutureResultI64,
    FutureResultString,
    FutureUnit,
    Struct(StructId),
    Enum(EnumId),
    Unit,
}

impl TypeId {
    pub fn is_copy(self) -> bool {
        matches!(
            self,
            TypeId::I64
                | TypeId::I32
                | TypeId::I16
                | TypeId::I8
                | TypeId::U64
                | TypeId::U32
                | TypeId::U16
                | TypeId::U8
                | TypeId::F64
                | TypeId::F32
                | TypeId::Vec4f32
                | TypeId::Vec4i64
                | TypeId::Vec8u8
                | TypeId::Bool
                | TypeId::OptionI64
                | TypeId::OptionF64
                | TypeId::OptionBool
                | TypeId::Enum(_)
                | TypeId::Unit
        )
    }

    pub fn is_future(self) -> bool {
        self.future_inner().is_some()
    }

    pub fn into_future(self) -> Option<TypeId> {
        match self {
            TypeId::I64 => Some(TypeId::FutureI64),
            TypeId::F64 => Some(TypeId::FutureF64),
            TypeId::Bool => Some(TypeId::FutureBool),
            TypeId::String => Some(TypeId::FutureString),
            TypeId::Bytes => Some(TypeId::FutureBytes),
            TypeId::Struct(sid) => Some(TypeId::FutureStruct(sid)),
            TypeId::Enum(eid) => Some(TypeId::FutureEnum(eid)),
            TypeId::OptionI64 => Some(TypeId::FutureOptionI64),
            TypeId::ResultI64 => Some(TypeId::FutureResultI64),
            TypeId::ResultString => Some(TypeId::FutureResultString),
            TypeId::Unit => Some(TypeId::FutureUnit),
            _ => None,
        }
    }

    pub fn future_inner(self) -> Option<TypeId> {
        match self {
            TypeId::FutureI64 => Some(TypeId::I64),
            TypeId::FutureF64 => Some(TypeId::F64),
            TypeId::FutureBool => Some(TypeId::Bool),
            TypeId::FutureString => Some(TypeId::String),
            TypeId::FutureBytes => Some(TypeId::Bytes),
            TypeId::FutureStruct(sid) => Some(TypeId::Struct(sid)),
            TypeId::FutureEnum(eid) => Some(TypeId::Enum(eid)),
            TypeId::FutureOptionI64 => Some(TypeId::OptionI64),
            TypeId::FutureResultI64 => Some(TypeId::ResultI64),
            TypeId::FutureResultString => Some(TypeId::ResultString),
            TypeId::FutureUnit => Some(TypeId::Unit),
            _ => None,
        }
    }

    pub fn is_int(self) -> bool {
        matches!(
            self,
            TypeId::I8
                | TypeId::I16
                | TypeId::I32
                | TypeId::I64
                | TypeId::U8
                | TypeId::U16
                | TypeId::U32
                | TypeId::U64
        )
    }

    pub fn is_signed_int(self) -> bool {
        matches!(self, TypeId::I8 | TypeId::I16 | TypeId::I32 | TypeId::I64)
    }

    pub fn is_unsigned_int(self) -> bool {
        matches!(self, TypeId::U8 | TypeId::U16 | TypeId::U32 | TypeId::U64)
    }

    pub fn is_float(self) -> bool {
        matches!(self, TypeId::F32 | TypeId::F64)
    }

    pub fn int_bits(self) -> Option<u32> {
        match self {
            TypeId::I8 | TypeId::U8 => Some(8),
            TypeId::I16 | TypeId::U16 => Some(16),
            TypeId::I32 | TypeId::U32 => Some(32),
            TypeId::I64 | TypeId::U64 => Some(64),
            _ => None,
        }
    }

    pub fn int_bounds(self) -> Option<(i128, i128)> {
        match self {
            TypeId::U8 => Some((0, i128::from(u8::MAX))),
            TypeId::U16 => Some((0, i128::from(u16::MAX))),
            TypeId::U32 => Some((0, i128::from(u32::MAX))),
            TypeId::U64 => Some((0, i128::from(u64::MAX))),
            TypeId::I8 => Some((i128::from(i8::MIN), i128::from(i8::MAX))),
            TypeId::I16 => Some((i128::from(i16::MIN), i128::from(i16::MAX))),
            TypeId::I32 => Some((i128::from(i32::MIN), i128::from(i32::MAX))),
            TypeId::I64 => Some((i128::from(i64::MIN), i128::from(i64::MAX))),
            _ => None,
        }
    }

    pub fn rust_name(self) -> String {
        match self {
            TypeId::I64 => "i64".to_string(),
            TypeId::I32 => "i32".to_string(),
            TypeId::I16 => "i16".to_string(),
            TypeId::I8 => "i8".to_string(),
            TypeId::U64 => "u64".to_string(),
            TypeId::U32 => "u32".to_string(),
            TypeId::U16 => "u16".to_string(),
            TypeId::U8 => "u8".to_string(),
            TypeId::F64 => "f64".to_string(),
            TypeId::F32 => "f32".to_string(),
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
            TypeId::ResultBytes => "Result<Vec<u8>, String>".to_string(),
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
            TypeId::Vec4f32 => "[f32; 4]".to_string(),
            TypeId::Vec4i64 => "[i64; 4]".to_string(),
            TypeId::Vec8u8 => "[u8; 8]".to_string(),
            TypeId::ChannelI64 => "NexChannel<i64>".to_string(),
            TypeId::ChannelString => "NexChannel<String>".to_string(),
            TypeId::CancelToken => "NexCancelToken".to_string(),
            TypeId::FutureI64 => "NexFuture<i64>".to_string(),
            TypeId::FutureF64 => "NexFuture<f64>".to_string(),
            TypeId::FutureBool => "NexFuture<bool>".to_string(),
            TypeId::FutureString => "NexFuture<String>".to_string(),
            TypeId::FutureBytes => "NexFuture<Vec<u8>>".to_string(),
            TypeId::FutureStruct(sid) => format!("NexFuture<NexStruct{}>", sid.0),
            TypeId::FutureEnum(eid) => format!("NexFuture<NexEnum{}>", eid.0),
            TypeId::FutureOptionI64 => "NexFuture<Option<i64>>".to_string(),
            TypeId::FutureResultI64 => "NexFuture<Result<i64, String>>".to_string(),
            TypeId::FutureResultString => "NexFuture<Result<String, String>>".to_string(),
            TypeId::FutureUnit => "NexFuture<()>".to_string(),
            TypeId::Struct(sid) => format!("NexStruct{}", sid.0),
            TypeId::Enum(eid) => format!("NexEnum{}", eid.0),
            TypeId::Unit => "()".to_string(),
        }
    }

    pub fn display_name(self) -> &'static str {
        match self {
            TypeId::I64 => "i64",
            TypeId::I32 => "i32",
            TypeId::I16 => "i16",
            TypeId::I8 => "i8",
            TypeId::U64 => "u64",
            TypeId::U32 => "u32",
            TypeId::U16 => "u16",
            TypeId::U8 => "u8",
            TypeId::F64 => "f64",
            TypeId::F32 => "f32",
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
            TypeId::ResultBytes => "Result<Bytes, String>",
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
            TypeId::Vec4f32 => "Vec4f32",
            TypeId::Vec4i64 => "Vec4i64",
            TypeId::Vec8u8 => "Vec8u8",
            TypeId::ChannelI64 => "Channel<i64>",
            TypeId::ChannelString => "Channel<String>",
            TypeId::CancelToken => "CancelToken",
            TypeId::FutureI64 => "Future<i64>",
            TypeId::FutureF64 => "Future<f64>",
            TypeId::FutureBool => "Future<bool>",
            TypeId::FutureString => "Future<String>",
            TypeId::FutureBytes => "Future<Bytes>",
            TypeId::FutureStruct(_) => "Future<struct>",
            TypeId::FutureEnum(_) => "Future<enum>",
            TypeId::FutureOptionI64 => "Future<Option<i64>>",
            TypeId::FutureResultI64 => "Future<Result<i64, String>>",
            TypeId::FutureResultString => "Future<Result<String, String>>",
            TypeId::FutureUnit => "Future<()>",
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
    GanttChart {
        title: HirExpr,
        tasks: HirExpr,
    },
    Checklist {
        title: HirExpr,
        items: HirExpr,
        selected: Box<HirExpr>,
        action_prefix: Box<HirExpr>,
    },
    SparkBar {
        title: HirExpr,
        bars: HirExpr,
    },
    StepLog {
        title: HirExpr,
        steps: HirExpr,
        selected: Box<HirExpr>,
        action_prefix: Box<HirExpr>,
    },
    HexDump {
        title: HirExpr,
        rows: HirExpr,
    },
    FilterBar {
        title: HirExpr,
        filters: HirExpr,
        active_idx: Box<HirExpr>,
        action_prefix: Box<HirExpr>,
    },
    MatrixGrid {
        title: HirExpr,
        cells: HirExpr,
    },
    ActionBar {
        title: HirExpr,
        actions: HirExpr,
        active_idx: Box<HirExpr>,
        action_prefix: Box<HirExpr>,
    },
    RangeBar {
        title: HirExpr,
        ranges: HirExpr,
    },
    SegmentControl {
        title: HirExpr,
        segments: HirExpr,
        active_idx: Box<HirExpr>,
        action_prefix: Box<HirExpr>,
    },
    Candlestick {
        title: HirExpr,
        candles: HirExpr,
    },
    RadioGroup {
        title: HirExpr,
        options: HirExpr,
        active_idx: Box<HirExpr>,
        action_prefix: Box<HirExpr>,
    },
    MeterBar {
        title: HirExpr,
        meters: HirExpr,
    },
    TabStrip {
        title: HirExpr,
        tabs: HirExpr,
        active_idx: Box<HirExpr>,
        action_prefix: Box<HirExpr>,
    },
    DonutChart {
        title: HirExpr,
        slices: HirExpr,
    },
    ChipBar {
        title: HirExpr,
        chips: HirExpr,
        active_idx: Box<HirExpr>,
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
pub enum HirTestMock {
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
pub struct HirTest {
    pub name: String,
    #[serde(default)]
    pub mocks: Vec<HirTestMock>,
    pub body: Vec<HirStmt>,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HirPropertyParam {
    pub symbol: SymbolId,
    pub name: String,
    pub ty: TypeId,
    pub range: Option<(i64, i64, bool)>,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HirProperty {
    pub name: String,
    pub params: Vec<HirPropertyParam>,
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
    #[serde(default)]
    pub properties: Vec<HirProperty>,
    pub main_stmts: Vec<HirStmt>,
    /// Generic functions and methods with contracts that were never instantiated, so they have
    /// no entry in `functions` and nothing can be verified about them.
    #[serde(default)]
    pub uninstantiated_contract_fns: Vec<String>,
    /// For each of `functions`, its effects and those of the functions it calls.
    #[serde(default)]
    pub fn_effects: Vec<EffectSet>,
}

impl HirProgram {
    pub fn function_effects(&self) -> impl Iterator<Item = (&str, &EffectSet)> {
        self.functions
            .iter()
            .map(|f| f.name.as_str())
            .zip(&self.fn_effects)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HirFn {
    pub id: FnId,
    pub name: String,
    #[serde(default)]
    pub is_async: bool,
    pub params: Vec<(SymbolId, TypeId)>,
    pub param_inouts: Vec<bool>,
    #[serde(default)]
    pub param_refs: Vec<bool>,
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
    Some(Box<HirPattern>),
    None,
    Ok(Box<HirPattern>),
    Err(Box<HirPattern>),
    Bool(bool),
    Int(i64),
    IntRange(i64, i64),
    Or(Vec<HirPattern>),
    EnumVariant {
        enum_id: EnumId,
        variant_idx: u32,
        bind: Option<Box<HirPattern>>,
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
    F64ExpM1,
    F64Ln1p,
    F64Atan,
    F64MulAdd,
    F64IsSignPositive,
    F64IsSignNegative,
    F64IsInfinite,
    F64IsSubnormal,
    F64ClassifyStr,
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
    BytesTrimZeroSuffix,
    BytesAdler32,
    BytesIsUtf8,
    BytesFnv1a64,
    BytesToBase64,
    BytesFromBase64,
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
    StrStripAnsi,
    StrPadCenter,
    StrSlugify,
    StrLevenshtein,
    StrCamelToSnake,
    StrSnakeToCamel,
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
    ListWindowMinI64,
    ListPercentileI64,
    ListRotateLeftI64,
    ListDotI64,
    ListRotateRightI64,
    ListGcdI64,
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
    MapFilterKeysSuffix,
    MapPickKeysStr,
    MapOmitKeysStr,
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
    BitToggle,
    BitMask,
    BitExtract,
    BitReplace,
    CheckedPow,
    SaturatingPow,
    WrappingPow,
    SignExtend,
    ZeroExtend,
    GcdI64,
    LcmI64,
    IsMultipleOf,
    Ilog10,
    F64Recip,
    F64NextUp,
    F64NextDown,
    StrIsNumeric,
    ListLcmI64,
    ListIsSortedI64,
    MapMergeSumI64,
    MapRenameKeyStr,
    BytesToBase64Url,
    BytesFromBase64Url,
    Ilog2Ceil,
    MidpointCeil,
    BitParity,
    F64LerpInv,
    F64Smoothstep,
    F64IsNormal,
    StrHamming,
    StrTruncateWords,
    ListIsStrictlySortedI64,
    ListUniqueI64,
    MapFilterValuesGtI64,
    MapDiffKeysStr,
    BytesXorRepeat,
    BitExtractSigned,
    IsPow2OrZero,
    CheckedMulAdd,
    F64Hypot,
    F64Log1p,
    F64Expm1,
    StrIsAsciiAlnum,
    StrCollapseSpaces,
    ListCountGtI64,
    ListZipSumI64,
    MapIntersectKeysStr,
    BytesRleEncode,
    BytesRleDecode,
    AlignUpPow2,
    AlignDownPow2,
    IsAlignedPow2,
    F64Fma,
    F64DivEuclid,
    F64Midpoint,
    StrCountWords,
    StrReverseWords,
    StrIsAsciiHex,
    ListAllUniqueI64,
    ListDeltasI64,
    MapCountValuesGtI64,
    BitClearLsb,
    BitIsolateLsb,
    BitTrailingMask,
    F64ToBitsI64,
    F64FromBitsI64,
    F64Signbit,
    StrIsAsciiBinary,
    StrDedupChars,
    ListSlidingSumI64,
    ListZipDiffI64,
    MapHasAllKeysStr,
    BytesIndexOf,
    BytesCrc16Ccitt,
    ToU8,
    ToU16,
    ToU32,
    ToU64,
    ToI8,
    ToI16,
    ToI32,
    ToI64,
    ToF32,
    ToF64,
    AsU8Wrap,
    AsU16Wrap,
    AsU32Wrap,
    AsU64Bits,
    AsI64Bits,
    BytesGetU8,
    BytesPushU8,
    BytesReadU16Be,
    BytesReadU32Be,
    AsyncYield,
    AsyncJoin2,
    AsyncHttpGet,
    AsyncTcpRoundtrip,
    /// Host I/O & Clock: `read_file`, `write_file` (effect `fs`), `read_stdin`, `args` (effect `io`), `clock_now` (effect `clock`).
    ReadFile,
    WriteFile,
    ReadStdin,
    Args,
    ClockNow,
    /// Pure RFC 8259 JSON object field extractors backing `@derive(Json)`.
    JsonGetStr,
    JsonGetI64,
    JsonGetF64,
    JsonGetBool,
    JsonGetRaw,
    /// Portable explicit SIMD (Etapa 5): `Vec4f32`, `Vec4i64`, `Vec8u8`.
    Vec4f32Splat,
    Vec4f32New,
    Vec4f32Add,
    Vec4f32Sub,
    Vec4f32Mul,
    Vec4f32Div,
    Vec4f32Min,
    Vec4f32Max,
    Vec4f32Dot,
    Vec4f32Sum,
    Vec4f32Lane,
    Vec4i64Splat,
    Vec4i64New,
    Vec4i64Add,
    Vec4i64Sub,
    Vec4i64Mul,
    Vec4i64Dot,
    Vec4i64Sum,
    Vec4i64Lane,
    Vec8u8Splat,
    Vec8u8FromI64,
    Vec8u8AddSat,
    Vec8u8SubSat,
    Vec8u8Xor,
    Vec8u8Sum,
    Vec8u8Lane,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum HirExprKind {
    IntLit(i64),
    UIntLit(u64),
    /// IEEE-754 binary64 bit representation (`f64::to_bits`), preserving exact bit-level equality.
    FloatLit(u64),
    /// IEEE-754 binary32 bit representation (`f32::to_bits`), preserving exact bit-level equality.
    Float32Lit(u32),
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
    Await(Box<HirExpr>),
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

/// Variable a borrowed argument points into (`xs`, `s.field`), or `None` for a temporary value.
pub fn borrowed_root(expr: &HirExpr) -> Option<SymbolId> {
    match &expr.kind {
        HirExprKind::Var(sid) => Some(*sid),
        HirExprKind::FieldAccess { target, .. } => borrowed_root(target),
        _ => None,
    }
}
