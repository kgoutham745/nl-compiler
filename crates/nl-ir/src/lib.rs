pub mod expr;
pub mod module;
pub mod schema;
pub mod stmt;
pub mod types;

pub use expr::{
    NlBinaryOp, NlBuiltin, NlExpr, NlFieldInit, NlInterpPart, NlLiteral, NlMapEntry, NlUnaryOp,
};
pub use module::{
    Capability, NlConstant, NlEnumDef, NlEnumVariant, NlFieldDef, NlFunction, NlImport,
    NlModuleIr, NlParam, NlProgramIr, NlStructDef, SourceSpan, IR_SCHEMA_VERSION,
};
pub use schema::{ir_specification_prompt, ir_schema_overview};
pub use stmt::{NlAssignTarget, NlMatchArm, NlPattern, NlStmt};
pub use types::NlType;

#[derive(Debug, thiserror::Error)]
pub enum IrError {
    #[error("unsupported IR schema version `{0}` (expected `{IR_SCHEMA_VERSION}`)")]
    UnsupportedSchemaVersion(String),
    #[error("failed to deserialize IR JSON: {0}")]
    JsonDeserialize(#[from] serde_json::Error),
}
