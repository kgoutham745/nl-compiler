use nl_ir::Capability;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

#[derive(Debug, thiserror::Error)]
pub enum ConfigError {
    #[error("failed to read config `{path}`: {source}")]
    Io {
        path: String,
        source: std::io::Error,
    },
    #[error("failed to parse TOML config `{path}`: {source}")]
    Parse {
        path: String,
        source: toml::de::Error,
    },
    #[error("invalid configuration: {0}")]
    Validation(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum ProviderKind {
    #[default]
    Mock,
    OpenAi,
    Gemini,
    Ollama,
    OpenAiCompatible,
}

impl ProviderKind {
    pub fn from_str_loose(s: &str) -> Result<Self, ConfigError> {
        match s.trim().to_ascii_lowercase().as_str() {
            "mock" | "offline" | "deterministic" => Ok(ProviderKind::Mock),
            "openai" => Ok(ProviderKind::OpenAi),
            "gemini" | "google" => Ok(ProviderKind::Gemini),
            "ollama" => Ok(ProviderKind::Ollama),
            "openai-compatible" | "openai_compatible" | "compat" => {
                Ok(ProviderKind::OpenAiCompatible)
            }
            other => Err(ConfigError::Validation(format!(
                "unknown LLM provider `{other}` (expected: mock, openai, gemini, ollama, openai_compatible)"
            ))),
        }
    }

    pub fn as_str(&self) -> &'static str {
        match self {
            ProviderKind::Mock => "mock",
            ProviderKind::OpenAi => "openai",
            ProviderKind::Gemini => "gemini",
            ProviderKind::Ollama => "ollama",
            ProviderKind::OpenAiCompatible => "openai_compatible",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct PackageConfig {
    pub name: String,
    pub version: String,
    pub entry: String,
    pub description: Option<String>,
}

impl Default for PackageConfig {
    fn default() -> Self {
        Self {
            name: "nl_app".to_string(),
            version: "0.1.0".to_string(),
            entry: "main.nl".to_string(),
            description: None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct CompilerConfig {
    pub release: bool,
    pub cache_dir: String,
    pub build_dir: String,
    pub output_dir: String,
    pub emit_ir: bool,
    pub emit_rust: bool,
    pub target_triple: Option<String>,
    pub use_cache: bool,
}

impl Default for CompilerConfig {
    fn default() -> Self {
        Self {
            release: false,
            cache_dir: ".nl-cache".to_string(),
            build_dir: ".nl-build".to_string(),
            output_dir: "dist".to_string(),
            emit_ir: true,
            emit_rust: true,
            target_triple: None,
            use_cache: true,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct LlmConfig {
    pub provider: ProviderKind,
    pub model: String,
    pub endpoint: Option<String>,
    pub api_key: Option<String>,
    pub api_key_env: Option<String>,
    pub temperature: f32,
    pub max_repair_attempts: usize,
    pub timeout_secs: u64,
}

impl Default for LlmConfig {
    fn default() -> Self {
        Self {
            provider: ProviderKind::Mock,
            model: "deterministic-nl-v1".to_string(),
            endpoint: None,
            api_key: None,
            api_key_env: None,
            temperature: 0.0,
            max_repair_attempts: 3,
            timeout_secs: 60,
        }
    }
}

impl LlmConfig {
    pub fn default_model_for(provider: ProviderKind) -> &'static str {
        match provider {
            ProviderKind::OpenAi | ProviderKind::OpenAiCompatible => "gpt-4o-mini",
            ProviderKind::Gemini => "gemini-2.5-flash",
            ProviderKind::Ollama => "qwen2.5-coder:7b",
            ProviderKind::Mock => "deterministic-nl-v1",
        }
    }

    pub fn effective_endpoint(&self) -> String {
        if let Some(ep) = &self.endpoint {
            return ep.trim_end_matches('/').to_string();
        }
        match self.provider {
            ProviderKind::OpenAi | ProviderKind::OpenAiCompatible => {
                "https://api.openai.com/v1".to_string()
            }
            ProviderKind::Gemini => {
                "https://generativelanguage.googleapis.com/v1beta".to_string()
            }
            ProviderKind::Ollama => std::env::var("OLLAMA_HOST")
                .unwrap_or_else(|_| "http://127.0.0.1:11434".to_string())
                .trim_end_matches('/')
                .to_string(),
            ProviderKind::Mock => "mock://local".to_string(),
        }
    }

    pub fn effective_model(&self) -> String {
        if !self.model.is_empty() && self.model != "deterministic-nl-v1" {
            return self.model.clone();
        }
        match self.provider {
            ProviderKind::OpenAi => "gpt-4o-mini".to_string(),
            ProviderKind::Gemini => "gemini-2.5-flash".to_string(),
            ProviderKind::Ollama => "qwen2.5-coder:7b".to_string(),
            ProviderKind::OpenAiCompatible => self.model.clone(),
            ProviderKind::Mock => "deterministic-nl-v1".to_string(),
        }
    }

    pub fn resolve_api_key(&self) -> Option<String> {
        if let Some(env_name) = &self.api_key_env {
            let env_name = env_name.trim();
            if !env_name.is_empty() {
                if let Ok(val) = std::env::var(env_name) {
                    if !val.trim().is_empty() {
                        return Some(val);
                    }
                }
            }
        }
        if let Ok(val) = std::env::var("NLC_LLM_API_KEY") {
            if !val.trim().is_empty() {
                return Some(val);
            }
        }
        if let Some(key) = &self.api_key {
            let trimmed = key.trim();
            if !trimmed.is_empty() {
                return Some(trimmed.to_string());
            }
        }
        if let Ok(val) = std::env::var("NL_LLM_API_KEY") {
            if !val.trim().is_empty() {
                return Some(val);
            }
        }
        match self.provider {
            ProviderKind::OpenAi | ProviderKind::OpenAiCompatible => {
                std::env::var("OPENAI_API_KEY").ok().filter(|s| !s.is_empty())
            }
            ProviderKind::Gemini => std::env::var("GEMINI_API_KEY")
                .or_else(|_| std::env::var("GOOGLE_API_KEY"))
                .ok()
                .filter(|s| !s.is_empty()),
            ProviderKind::Ollama | ProviderKind::Mock => None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct SecurityConfig {
    /// Capabilities granted to the compiled program (`fs_read`, `fs_write`, `env_read`, `process_args`, `clock`).
    pub allow_capabilities: Vec<Capability>,
    /// If true, any capability used in IR must be explicitly listed in `allow_capabilities`.
    pub strict_capabilities: bool,
    /// If true, `#![forbid(unsafe_code)]` is enforced in generated Rust code.
    pub forbid_unsafe_rust: bool,
    /// When running via `nlc run`, clears inherited environment except `allow_env_vars`.
    pub sandbox_env: bool,
    pub allow_env_vars: Vec<String>,
    /// Maximum execution timeout in seconds for `nlc run` (0 = unlimited).
    pub run_timeout_secs: u64,
}

impl Default for SecurityConfig {
    fn default() -> Self {
        Self {
            allow_capabilities: vec![Capability::ProcessArgs, Capability::Clock],
            strict_capabilities: true,
            forbid_unsafe_rust: true,
            sandbox_env: true,
            allow_env_vars: vec![],
            run_timeout_secs: 30,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(untagged)]
pub enum DependencySpec {
    PathString(String),
    Detailed {
        path: Option<String>,
        version: Option<String>,
    },
}

impl DependencySpec {
    pub fn local_path(&self) -> Option<&str> {
        match self {
            DependencySpec::PathString(p) => Some(p.as_str()),
            DependencySpec::Detailed { path, .. } => path.as_deref(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct NlManifest {
    pub package: PackageConfig,
    pub compiler: CompilerConfig,
    pub llm: LlmConfig,
    pub security: SecurityConfig,
    pub dependencies: BTreeMap<String, DependencySpec>,
}

impl NlManifest {
    pub fn load_from_file(path: &Path) -> Result<Self, ConfigError> {
        let content = std::fs::read_to_string(path).map_err(|source| ConfigError::Io {
            path: path.display().to_string(),
            source,
        })?;
        toml::from_str(&content).map_err(|source| ConfigError::Parse {
            path: path.display().to_string(),
            source,
        })
    }

    pub fn load_with_base(path: &Path, global_llm: Option<&LlmConfig>) -> Result<Self, ConfigError> {
        let content = std::fs::read_to_string(path).map_err(|source| ConfigError::Io {
            path: path.display().to_string(),
            source,
        })?;
        let raw_table: toml::Value = toml::from_str(&content).map_err(|source| ConfigError::Parse {
            path: path.display().to_string(),
            source,
        })?;
        let has_llm_section = raw_table.get("llm").is_some();
        let mut parsed: Self = raw_table.try_into().map_err(|source| ConfigError::Parse {
            path: path.display().to_string(),
            source,
        })?;
        // Project `nl.toml` must not carry or override `api_key`; keys come from
        // `NLC_LLM_API_KEY` (env / `.env`) or global `~/.nl/config.toml`.
        if parsed
            .llm
            .api_key
            .as_deref()
            .map(str::trim)
            .is_some_and(|k| !k.is_empty())
        {
            eprintln!(
                "warning: ignoring `[llm].api_key` in `{}`; set `NLC_LLM_API_KEY` or run `nlc llm-setup`",
                path.display()
            );
        }
        parsed.llm.api_key = None;

        if !has_llm_section {
            if let Some(llm) = global_llm {
                parsed.llm = llm.clone();
            }
        } else if let Some(llm) = global_llm {
            if parsed.llm.provider == llm.provider {
                parsed.llm.api_key = llm.api_key.clone();
            }
        }
        Ok(parsed)
    }

    pub fn global_config_path() -> Option<PathBuf> {
        std::env::var_os("USERPROFILE")
            .or_else(|| std::env::var_os("HOME"))
            .map(|home| PathBuf::from(home).join(".nl").join("config.toml"))
    }

    pub fn load_global_llm() -> Option<LlmConfig> {
        let cfg = Self::global_config_path()?;
        if !cfg.exists() {
            return None;
        }
        Self::load_from_file(&cfg).ok().map(|m| m.llm)
    }

    pub fn save_global_llm(llm: &LlmConfig) -> Result<PathBuf, ConfigError> {
        let path = Self::global_config_path().ok_or_else(|| {
            ConfigError::Validation(
                "could not locate home directory (`USERPROFILE` or `HOME`) for `~/.nl/config.toml`"
                    .to_string(),
            )
        })?;
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|source| ConfigError::Io {
                path: parent.display().to_string(),
                source,
            })?;
        }

        #[derive(Serialize)]
        struct GlobalCfgFile<'a> {
            llm: &'a LlmConfig,
        }

        let toml_text = toml::to_string_pretty(&GlobalCfgFile { llm })
            .map_err(|e| ConfigError::Validation(format!("failed to serialize global config: {e}")))?;
        std::fs::write(&path, toml_text).map_err(|source| ConfigError::Io {
            path: path.display().to_string(),
            source,
        })?;

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600));
        }

        Ok(path)
    }

    /// Loads project config from `project_dir/nl.toml` if present, or synthesizes
    /// defaults for a standalone `.nl` file. Also applies environment overrides.
    pub fn resolve(input_path: &Path, explicit_config: Option<&Path>) -> Result<(Self, PathBuf, PathBuf), ConfigError> {
        let mut manifest = Self::default();
        let global_llm = Self::load_global_llm();
        if let Some(llm) = &global_llm {
            manifest.llm = llm.clone();
        }

        let (project_root, entry_file) = if input_path.is_dir() {
            let cfg_path = explicit_config
                .map(PathBuf::from)
                .unwrap_or_else(|| input_path.join("nl.toml"));
            if cfg_path.exists() {
                manifest = Self::load_with_base(&cfg_path, global_llm.as_ref())?;
            }
            let entry = input_path.join(&manifest.package.entry);
            (input_path.to_path_buf(), entry)
        } else {
            let parent = input_path
                .parent()
                .filter(|p| !p.as_os_str().is_empty())
                .unwrap_or_else(|| Path::new("."))
                .to_path_buf();
            let cfg_path = explicit_config
                .map(PathBuf::from)
                .unwrap_or_else(|| parent.join("nl.toml"));
            if cfg_path.exists() {
                manifest = Self::load_with_base(&cfg_path, global_llm.as_ref())?;
            } else {
                let stem = input_path
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .unwrap_or("nl_app")
                    .replace('-', "_");
                manifest.package.name = stem;
                manifest.package.entry = input_path
                    .file_name()
                    .and_then(|s| s.to_str())
                    .unwrap_or("main.nl")
                    .to_string();
            }
            (parent, input_path.to_path_buf())
        };

        load_dotenv_if_present(&project_root);
        manifest.apply_env_overrides()?;
        manifest.validate()?;
        Ok((manifest, project_root, entry_file))
    }

    pub fn apply_env_overrides(&mut self) -> Result<(), ConfigError> {
        if let Ok(provider) = std::env::var("NLC_LLM_PROVIDER").or_else(|_| std::env::var("NL_LLM_PROVIDER")) {
            if !provider.trim().is_empty() {
                self.llm.provider = ProviderKind::from_str_loose(&provider)?;
            }
        }
        if let Ok(model) = std::env::var("NLC_LLM_MODEL").or_else(|_| std::env::var("NL_LLM_MODEL")) {
            if !model.trim().is_empty() {
                self.llm.model = model;
            }
        }
        if let Ok(endpoint) = std::env::var("NLC_LLM_ENDPOINT").or_else(|_| std::env::var("NL_LLM_ENDPOINT")) {
            if !endpoint.trim().is_empty() {
                self.llm.endpoint = Some(endpoint);
            }
        }
        Ok(())
    }

    pub fn validate(&self) -> Result<(), ConfigError> {
        if self.package.name.trim().is_empty() {
            return Err(ConfigError::Validation(
                "package.name must not be empty".to_string(),
            ));
        }
        if !(0.0..=2.0).contains(&self.llm.temperature) {
            return Err(ConfigError::Validation(
                "llm.temperature must be between 0.0 and 2.0".to_string(),
            ));
        }
        if self.llm.max_repair_attempts > 10 {
            return Err(ConfigError::Validation(
                "llm.max_repair_attempts cannot exceed 10".to_string(),
            ));
        }
        Ok(())
    }
}

/// Loads key=value pairs from `<project_root>/.env` without overwriting existing process env vars.
fn load_dotenv_if_present(project_root: &Path) {
    let dotenv_path = project_root.join(".env");
    let Ok(contents) = std::fs::read_to_string(dotenv_path) else {
        return;
    };
    for line in contents.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let Some((k, v)) = trimmed.split_once('=') else {
            continue;
        };
        let key = k.trim();
        let val = v.trim().trim_matches('"').trim_matches('\'');
        if !key.is_empty() && std::env::var_os(key).is_none() {
            std::env::set_var(key, val);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_global_api_key_and_rejects_nl_toml_override() {
        let mut cfg = LlmConfig {
            provider: ProviderKind::Gemini,
            api_key: Some("global-secret".to_string()),
            ..Default::default()
        };
        assert_eq!(cfg.resolve_api_key().as_deref(), Some("global-secret"));

        cfg.api_key = Some("".to_string());
        cfg.api_key_env = Some("NONEXISTENT_NL_TEST_VAR_XYZ".to_string());
        assert_ne!(cfg.resolve_api_key().as_deref(), Some(""));

        let dir = std::env::temp_dir().join("nl_config_no_toml_key_override");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let toml_path = dir.join("nl.toml");
        std::fs::write(
            &toml_path,
            "[package]\nname = \"demo\"\n[llm]\nprovider = \"gemini\"\nmodel = \"gemini-2.5-flash\"\napi_key = \"should-be-ignored\"\n",
        )
        .unwrap();

        let global = LlmConfig {
            provider: ProviderKind::Gemini,
            model: "gemini-2.5-flash".to_string(),
            api_key: Some("from-global".to_string()),
            ..Default::default()
        };
        let manifest = NlManifest::load_with_base(&toml_path, Some(&global)).unwrap();
        assert_eq!(manifest.llm.api_key.as_deref(), Some("from-global"));

        let manifest_no_global = NlManifest::load_with_base(&toml_path, None).unwrap();
        assert_eq!(manifest_no_global.llm.api_key, None);

        let _ = std::fs::remove_dir_all(&dir);
    }
}
