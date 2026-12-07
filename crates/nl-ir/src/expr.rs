use crate::module::Capability;
use crate::types::NlType;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "value", rename_all = "snake_case")]
pub enum NlLiteral {
    Unit,
    Bool(bool),
    Int(i64),
    Float(f64),
    String(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NlBinaryOp {
    Add,
    Sub,
    Mul,
    Div,
    Mod,
    Eq,
    Neq,
    Lt,
    Lte,
    Gt,
    Gte,
    And,
    Or,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NlUnaryOp {
    Neg,
    Not,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NlBuiltin {
    // Console I/O
    Print,
    Println,
    ReadLine,
    Args,
    // String operations
    StrLen,
    StrContains,
    StrSplit,
    StrTrim,
    StrUpper,
    StrLower,
    StrReplace,
    ToString,
    ParseInt,
    ParseFloat,
    // List operations
    ListLen,
    ListPush,
    ListGet,
    ListJoin,
    ListSort,
    ListContains,
    // Map operations
    MapLen,
    MapGet,
    MapInsert,
    MapContainsKey,
    MapKeys,
    // Math operations
    Abs,
    Min,
    Max,
    Sqrt,
    Pow,
    Floor,
    Ceil,
    Round,
    // Filesystem operations (capability-gated)
    FsReadText,
    FsWriteText,
    FsAppendText,
    FsExists,
    // Environment & Time (capability-gated)
    EnvGet,
    TimeNowUnix,
    // Control / Verification
    Assert,
    Exit,
}

impl NlBuiltin {
    /// Returns the security capability required by this builtin, if any.
    pub fn required_capability(&self) -> Option<Capability> {
        match self {
            NlBuiltin::FsReadText | NlBuiltin::FsExists => Some(Capability::FsRead),
            NlBuiltin::FsWriteText | NlBuiltin::FsAppendText => Some(Capability::FsWrite),
            NlBuiltin::EnvGet => Some(Capability::EnvRead),
            NlBuiltin::Args => Some(Capability::ProcessArgs),
            NlBuiltin::TimeNowUnix => Some(Capability::Clock),
            _ => None,
        }
    }

    pub fn name(&self) -> &'static str {
        match self {
            NlBuiltin::Print => "print",
            NlBuiltin::Println => "println",
            NlBuiltin::ReadLine => "read_line",
            NlBuiltin::Args => "args",
            NlBuiltin::StrLen => "str_len",
            NlBuiltin::StrContains => "str_contains",
            NlBuiltin::StrSplit => "str_split",
            NlBuiltin::StrTrim => "str_trim",
            NlBuiltin::StrUpper => "str_upper",
            NlBuiltin::StrLower => "str_lower",
            NlBuiltin::StrReplace => "str_replace",
            NlBuiltin::ToString => "to_string",
            NlBuiltin::ParseInt => "parse_int",
            NlBuiltin::ParseFloat => "parse_float",
            NlBuiltin::ListLen => "list_len",
            NlBuiltin::ListPush => "list_push",
            NlBuiltin::ListGet => "list_get",
            NlBuiltin::ListJoin => "list_join",
            NlBuiltin::ListSort => "list_sort",
            NlBuiltin::ListContains => "list_contains",
            NlBuiltin::MapLen => "map_len",
            NlBuiltin::MapGet => "map_get",
            NlBuiltin::MapInsert => "map_insert",
            NlBuiltin::MapContainsKey => "map_contains_key",
            NlBuiltin::MapKeys => "map_keys",
            NlBuiltin::Abs => "abs",
            NlBuiltin::Min => "min",
            NlBuiltin::Max => "max",
            NlBuiltin::Sqrt => "sqrt",
            NlBuiltin::Pow => "pow",
            NlBuiltin::Floor => "floor",
            NlBuiltin::Ceil => "ceil",
            NlBuiltin::Round => "round",
            NlBuiltin::FsReadText => "fs_read_text",
            NlBuiltin::FsWriteText => "fs_write_text",
            NlBuiltin::FsAppendText => "fs_append_text",
            NlBuiltin::FsExists => "fs_exists",
            NlBuiltin::EnvGet => "env_get",
            NlBuiltin::TimeNowUnix => "time_now_unix",
            NlBuiltin::Assert => "assert",
            NlBuiltin::Exit => "exit",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NlFieldInit {
    pub name: String,
    pub value: NlExpr,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NlMapEntry {
    pub key: NlExpr,
    pub value: NlExpr,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "value", rename_all = "snake_case")]
pub enum NlInterpPart {
    Literal(String),
    Expr(NlExpr),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "data", rename_all = "snake_case")]
pub enum NlExpr {
    Literal(NlLiteral),
    Var(String),
    Binary {
        op: NlBinaryOp,
        left: Box<NlExpr>,
        right: Box<NlExpr>,
    },
    Unary {
        op: NlUnaryOp,
        operand: Box<NlExpr>,
    },
    Call {
        function: String,
        args: Vec<NlExpr>,
    },
    Builtin {
        func: NlBuiltin,
        args: Vec<NlExpr>,
    },
    StructInit {
        struct_name: String,
        fields: Vec<NlFieldInit>,
    },
    FieldAccess {
        object: Box<NlExpr>,
        field: String,
    },
    ListLiteral(Vec<NlExpr>),
    MapLiteral(Vec<NlMapEntry>),
    Index {
        target: Box<NlExpr>,
        index: Box<NlExpr>,
    },
    EnumVariant {
        enum_name: String,
        variant: String,
        #[serde(default)]
        payload: Option<Box<NlExpr>>,
    },
    Some(Box<NlExpr>),
    None {
        #[serde(default)]
        inner_type: Option<NlType>,
    },
    Ok(Box<NlExpr>),
    Err(Box<NlExpr>),
    Try(Box<NlExpr>),
    StringInterp(Vec<NlInterpPart>),
    Cast {
        expr: Box<NlExpr>,
        target_type: NlType,
    },
}
