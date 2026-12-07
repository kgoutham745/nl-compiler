use crate::expr::NlLiteral;
use crate::stmt::NlStmt;
use crate::types::NlType;
use serde::{Deserialize, Serialize};

pub const IR_SCHEMA_VERSION: &str = "1.0.0";

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct SourceSpan {
    pub file: String,
    pub start_line: usize,
    pub end_line: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Capability {
    FsRead,
    FsWrite,
    EnvRead,
    ProcessArgs,
    Clock,
}

impl Capability {
    pub fn as_str(&self) -> &'static str {
        match self {
            Capability::FsRead => "fs_read",
            Capability::FsWrite => "fs_write",
            Capability::EnvRead => "env_read",
            Capability::ProcessArgs => "process_args",
            Capability::Clock => "clock",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct NlImport {
    pub path: String,
    pub alias: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NlConstant {
    pub name: String,
    pub ty: NlType,
    pub value: NlLiteral,
    #[serde(default)]
    pub is_public: bool,
    #[serde(default)]
    pub span: Option<SourceSpan>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NlFieldDef {
    pub name: String,
    pub ty: NlType,
    #[serde(default)]
    pub doc: Option<String>,
    #[serde(default)]
    pub is_public: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NlStructDef {
    pub name: String,
    #[serde(default)]
    pub doc: Option<String>,
    #[serde(default)]
    pub is_public: bool,
    pub fields: Vec<NlFieldDef>,
    #[serde(default)]
    pub span: Option<SourceSpan>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NlEnumVariant {
    pub name: String,
    #[serde(default)]
    pub payload: Option<NlType>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NlEnumDef {
    pub name: String,
    #[serde(default)]
    pub doc: Option<String>,
    #[serde(default)]
    pub is_public: bool,
    pub variants: Vec<NlEnumVariant>,
    #[serde(default)]
    pub span: Option<SourceSpan>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NlParam {
    pub name: String,
    pub ty: NlType,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NlFunction {
    pub name: String,
    #[serde(default)]
    pub doc: Option<String>,
    #[serde(default)]
    pub is_public: bool,
    #[serde(default)]
    pub params: Vec<NlParam>,
    pub return_type: NlType,
    pub body: Vec<NlStmt>,
    #[serde(default)]
    pub capabilities: Vec<Capability>,
    #[serde(default)]
    pub span: Option<SourceSpan>,
}

/// Typed Intermediate Representation for a single `.nl` source module.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NlModuleIr {
    pub schema_version: String,
    pub module_name: String,
    #[serde(default)]
    pub doc: Option<String>,
    #[serde(default)]
    pub imports: Vec<NlImport>,
    #[serde(default)]
    pub capabilities: Vec<Capability>,
    #[serde(default)]
    pub constants: Vec<NlConstant>,
    #[serde(default)]
    pub structs: Vec<NlStructDef>,
    #[serde(default)]
    pub enums: Vec<NlEnumDef>,
    #[serde(default)]
    pub functions: Vec<NlFunction>,
}

impl NlModuleIr {
    pub fn new(module_name: impl Into<String>) -> Self {
        Self {
            schema_version: IR_SCHEMA_VERSION.to_string(),
            module_name: module_name.into(),
            doc: None,
            imports: Vec::new(),
            capabilities: Vec::new(),
            constants: Vec::new(),
            structs: Vec::new(),
            enums: Vec::new(),
            functions: Vec::new(),
        }
    }

    /// Deterministically canonicalizes ordering inside the module IR so identical
    /// semantic structures hash and generate identical Rust output.
    pub fn canonicalize(&mut self) {
        self.imports.sort();
        self.imports.dedup();
        self.capabilities.sort();
        self.capabilities.dedup();
        self.constants.sort_by(|a, b| a.name.cmp(&b.name));
        self.structs.sort_by(|a, b| a.name.cmp(&b.name));
        self.enums.sort_by(|a, b| a.name.cmp(&b.name));
        self.functions.sort_by(|a, b| {
            // Keep `main` last for readability, otherwise sort lexicographically.
            match (a.name.as_str(), b.name.as_str()) {
                ("main", "main") => std::cmp::Ordering::Equal,
                ("main", _) => std::cmp::Ordering::Greater,
                (_, "main") => std::cmp::Ordering::Less,
                _ => a.name.cmp(&b.name),
            }
        });
        for func in &mut self.functions {
            func.capabilities.sort();
            func.capabilities.dedup();
        }
    }

    pub fn to_canonical_json(&self) -> Result<String, serde_json::Error> {
        let mut copy = self.clone();
        copy.canonicalize();
        serde_json::to_string_pretty(&copy)
    }
}

/// Complete multi-module NL program IR ordered topologically from dependencies to entry module.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NlProgramIr {
    pub project_name: String,
    pub entry_module: String,
    pub modules: Vec<NlModuleIr>,
}
