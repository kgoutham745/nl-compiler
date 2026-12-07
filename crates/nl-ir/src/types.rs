use serde::{Deserialize, Serialize};
use std::fmt;

/// Strongly typed type system for the NL language.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, PartialOrd, Ord)]
#[serde(tag = "kind", content = "value", rename_all = "snake_case")]
pub enum NlType {
    Unit,
    Bool,
    Int,
    Float,
    String,
    List(Box<NlType>),
    Map {
        key: Box<NlType>,
        value: Box<NlType>,
    },
    Option(Box<NlType>),
    Result {
        ok: Box<NlType>,
        err: Box<NlType>,
    },
    /// User-defined struct or enum name (optionally module-qualified as `mod::Type`).
    Named(String),
}

impl NlType {
    pub fn is_numeric(&self) -> bool {
        matches!(self, NlType::Int | NlType::Float)
    }

    pub fn is_unit(&self) -> bool {
        matches!(self, NlType::Unit)
    }

    pub fn is_comparable(&self) -> bool {
        matches!(
            self,
            NlType::Int | NlType::Float | NlType::String | NlType::Bool
        )
    }
}

impl fmt::Display for NlType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            NlType::Unit => write!(f, "Unit"),
            NlType::Bool => write!(f, "Bool"),
            NlType::Int => write!(f, "Int"),
            NlType::Float => write!(f, "Float"),
            NlType::String => write!(f, "String"),
            NlType::List(inner) => write!(f, "List<{inner}>"),
            NlType::Map { key, value } => write!(f, "Map<{key}, {value}>"),
            NlType::Option(inner) => write!(f, "Option<{inner}>"),
            NlType::Result { ok, err } => write!(f, "Result<{ok}, {err}>"),
            NlType::Named(name) => write!(f, "{name}"),
        }
    }
}
