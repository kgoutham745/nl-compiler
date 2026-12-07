pub mod mock;
pub mod prompt;
pub mod providers;

use nl_config::{LlmConfig, ProviderKind};
use nl_frontend::NlSourceUnit;
use nl_ir::NlModuleIr;
use nl_semantic::ModuleExports;
use std::collections::BTreeMap;
use std::future::Future;
use std::pin::Pin;

#[derive(Debug, thiserror::Error)]
pub enum LlmError {
    #[error("missing API key for provider `{provider}` (run `nlc llm-setup`, set `{hint}`, or put `{hint}=...` in `.env` / `~/.nl/config.toml`)")]
    MissingApiKey { provider: String, hint: String },
    #[error("HTTP request to LLM provider failed: {0}")]
    Http(#[from] reqwest::Error),
    #[error("LLM provider returned HTTP {status}: {body}")]
    ApiStatus { status: u16, body: String },
    #[error("LLM response did not contain valid JSON IR: {message}\nRaw output:\n{raw}")]
    InvalidJson { message: String, raw: String },
    #[error("failed to parse `.nl` source deterministically: {0}")]
    DeterministicParse(String),
}

#[derive(Debug, Clone)]
pub struct ParseRequest {
    pub unit: NlSourceUnit,
    pub imported_exports: BTreeMap<String, ModuleExports>,
    pub is_entry: bool,
}

#[derive(Debug, Clone)]
pub struct RepairRequest {
    pub unit: NlSourceUnit,
    pub imported_exports: BTreeMap<String, ModuleExports>,
    pub previous_ir: NlModuleIr,
    pub diagnostics_summary: String,
    pub attempt: usize,
}

pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

pub trait LlmProvider: Send + Sync {
    fn name(&self) -> &str;
    fn parse_to_ir<'a>(&'a self, req: &'a ParseRequest) -> BoxFuture<'a, Result<NlModuleIr, LlmError>>;
    fn repair_ir<'a>(&'a self, req: &'a RepairRequest) -> BoxFuture<'a, Result<NlModuleIr, LlmError>>;
}

pub fn create_provider(config: &LlmConfig) -> Result<Box<dyn LlmProvider>, LlmError> {
    match config.provider {
        ProviderKind::Mock => Ok(Box::new(mock::MockProvider::new())),
        ProviderKind::OpenAi | ProviderKind::OpenAiCompatible => {
            let api_key = config.resolve_api_key().ok_or_else(|| LlmError::MissingApiKey {
                provider: config.provider.as_str().to_string(),
                hint: config
                    .api_key_env
                    .clone()
                    .filter(|s| !s.trim().is_empty())
                    .unwrap_or_else(|| "NLC_LLM_API_KEY".to_string()),
            })?;
            Ok(Box::new(providers::OpenAiProvider::new(
                config.effective_endpoint(),
                config.effective_model(),
                api_key,
                config.temperature,
                config.timeout_secs,
            )?))
        }
        ProviderKind::Gemini => {
            let api_key = config.resolve_api_key().ok_or_else(|| LlmError::MissingApiKey {
                provider: "gemini".to_string(),
                hint: config
                    .api_key_env
                    .clone()
                    .filter(|s| !s.trim().is_empty())
                    .unwrap_or_else(|| "NLC_LLM_API_KEY".to_string()),
            })?;
            Ok(Box::new(providers::GeminiProvider::new(
                config.effective_endpoint(),
                config.effective_model(),
                api_key,
                config.temperature,
                config.timeout_secs,
            )?))
        }
        ProviderKind::Ollama => Ok(Box::new(providers::OllamaProvider::new(
            config.effective_endpoint(),
            config.effective_model(),
            config.temperature,
            config.timeout_secs,
        )?)),
    }
}

/// Extracts JSON from an LLM response (stripping optional markdown code fences) and parses `NlModuleIr`.
pub fn parse_ir_json_response(raw: &str, unit: &NlSourceUnit) -> Result<NlModuleIr, LlmError> {
    let trimmed = raw.trim();
    let cleaned = if trimmed.starts_with("```") {
        let without_first = trimmed
            .split_once('\n')
            .map(|(_, rest)| rest)
            .unwrap_or(trimmed);
        without_first
            .rsplit_once("```")
            .map(|(body, _)| body.trim())
            .unwrap_or(without_first)
    } else if let (Some(start), Some(end)) = (trimmed.find('{'), trimmed.rfind('}')) {
        &trimmed[start..=end]
    } else {
        trimmed
    };

    let mut ir: NlModuleIr = serde_json::from_str(cleaned).map_err(|e| LlmError::InvalidJson {
        message: e.to_string(),
        raw: raw.to_string(),
    })?;

    // Ensure module name and declared directives stay consistent with frontend resolution.
    ir.module_name = unit.module_name.clone();
    if ir.imports.is_empty() && !unit.imports.is_empty() {
        ir.imports = unit.imports.clone();
    }
    for cap in &unit.declared_capabilities {
        if !ir.capabilities.contains(cap) {
            ir.capabilities.push(*cap);
        }
    }
    ir.canonicalize();
    Ok(ir)
}
