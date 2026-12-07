use crate::expr::{NlExpr, NlLiteral};
use crate::module::SourceSpan;
use crate::types::NlType;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "data", rename_all = "snake_case")]
pub enum NlAssignTarget {
    Var(String),
    Field { object: String, field: String },
    Index { target: String, index: Box<NlExpr> },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "data", rename_all = "snake_case")]
pub enum NlPattern {
    Wildcard,
    Binding(String),
    Literal(NlLiteral),
    Some(String),
    None,
    Ok(String),
    Err(String),
    EnumVariant {
        enum_name: String,
        variant: String,
        #[serde(default)]
        binding: Option<String>,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NlMatchArm {
    pub pattern: NlPattern,
    pub body: Vec<NlStmt>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "data", rename_all = "snake_case")]
pub enum NlStmt {
    Let {
        name: String,
        #[serde(default)]
        mutable: bool,
        #[serde(default)]
        ty: Option<NlType>,
        value: NlExpr,
        #[serde(default)]
        span: Option<SourceSpan>,
    },
    Assign {
        target: NlAssignTarget,
        value: NlExpr,
        #[serde(default)]
        span: Option<SourceSpan>,
    },
    Expr {
        expr: NlExpr,
        #[serde(default)]
        span: Option<SourceSpan>,
    },
    Return {
        #[serde(default)]
        value: Option<NlExpr>,
        #[serde(default)]
        span: Option<SourceSpan>,
    },
    If {
        condition: NlExpr,
        then_branch: Vec<NlStmt>,
        #[serde(default)]
        else_branch: Vec<NlStmt>,
        #[serde(default)]
        span: Option<SourceSpan>,
    },
    While {
        condition: NlExpr,
        body: Vec<NlStmt>,
        #[serde(default)]
        span: Option<SourceSpan>,
    },
    ForEach {
        var: String,
        iterable: NlExpr,
        body: Vec<NlStmt>,
        #[serde(default)]
        span: Option<SourceSpan>,
    },
    ForRange {
        var: String,
        start: NlExpr,
        end: NlExpr,
        #[serde(default)]
        inclusive: bool,
        body: Vec<NlStmt>,
        #[serde(default)]
        span: Option<SourceSpan>,
    },
    Match {
        scrutinee: NlExpr,
        arms: Vec<NlMatchArm>,
        #[serde(default)]
        span: Option<SourceSpan>,
    },
    Break {
        #[serde(default)]
        span: Option<SourceSpan>,
    },
    Continue {
        #[serde(default)]
        span: Option<SourceSpan>,
    },
}

impl NlStmt {
    pub fn span(&self) -> Option<&SourceSpan> {
        match self {
            NlStmt::Let { span, .. }
            | NlStmt::Assign { span, .. }
            | NlStmt::Expr { span, .. }
            | NlStmt::Return { span, .. }
            | NlStmt::If { span, .. }
            | NlStmt::While { span, .. }
            | NlStmt::ForEach { span, .. }
            | NlStmt::ForRange { span, .. }
            | NlStmt::Match { span, .. }
            | NlStmt::Break { span }
            | NlStmt::Continue { span } => span.as_ref(),
        }
    }
}
