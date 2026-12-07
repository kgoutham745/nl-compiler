use anyhow::{bail, Result};
use colored::Colorize;
use nl_config::{LlmConfig, NlManifest, ProviderKind};
use nl_frontend::NlSourceUnit;
use nl_llm::{create_provider, ParseRequest};
use serde::Serialize;
use std::collections::BTreeMap;
use std::io::{self, BufRead, IsTerminal, Write};
use std::path::{Path, PathBuf};
use std::time::Instant;

const DEFAULT_API_KEY_ENV: &str = "NLC_LLM_API_KEY";

#[derive(Debug, Serialize)]
pub struct LlmTestReport {
    pub status: &'static str,
    pub provider: String,
    pub model: String,
    pub endpoint: String,
    pub key_source: String,
    pub elapsed_ms: u128,
    pub ir_schema_version: String,
    pub function_count: usize,
}

pub fn ensure_initialized_if_interactive() -> Result<()> {
    if std::env::var_os("NLC_NO_PROMPT").is_some() {
        return Ok(());
    }
    let Some(cfg_path) = NlManifest::global_config_path() else {
        return Ok(());
    };
    if cfg_path.exists() {
        return Ok(());
    }
    if !io::stdin().is_terminal() {
        return Ok(());
    }

    println!(
        "\n{} Welcome to NL Compiler (`nlc`)!",
        "Setup".cyan().bold()
    );
    println!(
        "No global LLM configuration was found at {}.",
        cfg_path.display()
    );
    println!("Please configure your default LLM provider, model, and API key:\n");

    let default_cfg = LlmConfig {
        provider: ProviderKind::Gemini,
        model: LlmConfig::default_model_for(ProviderKind::Gemini).to_string(),
        api_key_env: Some(DEFAULT_API_KEY_ENV.to_string()),
        ..Default::default()
    };
    let stdin = io::stdin();
    let mut reader = stdin.lock();
    let mut out = io::stdout();
    let cfg = prompt_llm_config(&default_cfg, &mut reader, &mut out)?;
    let saved_path = NlManifest::save_global_llm(&cfg)?;
    print_saved_summary(&saved_path, &cfg);
    println!();
    Ok(())
}

pub async fn run_llm_setup_cmd(
    provider: Option<String>,
    model: Option<String>,
    api_key: Option<String>,
    endpoint: Option<String>,
    clear_api_key: bool,
    show: bool,
    run_test: bool,
) -> Result<()> {
    let mut current = NlManifest::load_global_llm().unwrap_or_else(|| LlmConfig {
        provider: ProviderKind::Gemini,
        model: LlmConfig::default_model_for(ProviderKind::Gemini).to_string(),
        api_key_env: Some(DEFAULT_API_KEY_ENV.to_string()),
        ..Default::default()
    });
    if current
        .api_key_env
        .as_deref()
        .map(str::trim)
        .unwrap_or("")
        .is_empty()
    {
        current.api_key_env = Some(DEFAULT_API_KEY_ENV.to_string());
    }

    if show {
        let path_str = NlManifest::global_config_path()
            .map(|p| p.display().to_string())
            .unwrap_or_else(|| "~/.nl/config.toml".to_string());
        println!("{} {}", "Config file:".bold(), path_str);
        println!("{}    {}", "Provider:".bold(), current.provider.as_str());
        println!("{}       {}", "Model:".bold(), current.effective_model());
        if matches!(
            current.provider,
            ProviderKind::Ollama | ProviderKind::OpenAiCompatible
        ) {
            println!("{}    {}", "Endpoint:".bold(), current.effective_endpoint());
        }
        println!(
            "{}  {}",
            "Env variable:".bold(),
            current
                .api_key_env
                .as_deref()
                .unwrap_or(DEFAULT_API_KEY_ENV)
        );
        let key_display = match current.api_key.as_deref().map(str::trim) {
            Some(k) if !k.is_empty() => format!("saved ({})", mask_secret(k)),
            _ => format!(
                "not stored in config (checks `{}`)",
                DEFAULT_API_KEY_ENV
            ),
        };
        println!("{}     {}", "API key:".bold(), key_display);
        return Ok(());
    }

    let has_flags = provider.is_some()
        || model.is_some()
        || api_key.is_some()
        || endpoint.is_some()
        || clear_api_key;

    let updated = if has_flags || !io::stdin().is_terminal() {
        apply_non_interactive_setup(
            current,
            provider.as_deref(),
            model.as_deref(),
            api_key.as_deref(),
            endpoint.as_deref(),
            clear_api_key,
        )?
    } else {
        println!(
            "{} Configure global LLM settings ({}):\n",
            "LLM Setup".cyan().bold(),
            NlManifest::global_config_path()
                .map(|p| p.display().to_string())
                .unwrap_or_else(|| "~/.nl/config.toml".to_string())
        );
        let stdin = io::stdin();
        let mut reader = stdin.lock();
        let mut out = io::stdout();
        prompt_llm_config(&current, &mut reader, &mut out)?
    };

    let saved_path = NlManifest::save_global_llm(&updated)?;
    print_saved_summary(&saved_path, &updated);

    if run_test {
        println!();
        run_llm_test_cmd(None, None, None, None, false).await?;
    } else {
        println!(
            "Run `{}` to verify your setup.",
            "nlc llm-test".cyan().bold()
        );
    }
    Ok(())
}

pub async fn run_llm_test_cmd(
    path: Option<PathBuf>,
    config: Option<PathBuf>,
    provider_override: Option<String>,
    model_override: Option<String>,
    json: bool,
) -> Result<()> {
    let mut llm = resolve_test_llm_config(path.as_deref(), config.as_deref())?;
    if let Some(p) = provider_override {
        let parsed = ProviderKind::from_str_loose(&p)?;
        if parsed != llm.provider && model_override.is_none() {
            llm.model = LlmConfig::default_model_for(parsed).to_string();
        }
        llm.provider = parsed;
    }
    if let Some(m) = model_override {
        llm.model = m;
    }

    let key_source = detect_key_source(&llm);
    if !json {
        eprintln!(
            "  {} provider=`{}`, model=`{}`, endpoint=`{}`, key=`{}`...",
            "Testing".cyan().bold(),
            llm.provider.as_str(),
            llm.effective_model(),
            llm.effective_endpoint(),
            key_source
        );
    }

    let report = verify_llm_config(&llm, key_source).await?;
    if json {
        println!("{}", serde_json::to_string_pretty(&report)?);
    } else {
        println!(
            "{} LLM setup verified in {}ms (provider={}, model={}, IR schema {}, {} function(s))",
            "Verified".green().bold(),
            report.elapsed_ms,
            report.provider,
            report.model,
            report.ir_schema_version,
            report.function_count
        );
    }
    Ok(())
}

fn resolve_test_llm_config(path: Option<&Path>, config: Option<&Path>) -> Result<LlmConfig> {
    if path.is_some() || config.is_some() || Path::new("nl.toml").exists() {
        let target = path.unwrap_or_else(|| Path::new("."));
        let (manifest, _, _) = NlManifest::resolve(target, config)?;
        return Ok(manifest.llm);
    }

    let mut manifest = NlManifest::default();
    if let Some(global) = NlManifest::load_global_llm() {
        manifest.llm = global;
    }
    // Load `.env` from cwd if present without failing when cwd has no `.env`
    let cwd_dotenv = Path::new(".env");
    if let Ok(contents) = std::fs::read_to_string(cwd_dotenv) {
        for line in contents.lines() {
            let trimmed = line.trim();
            if trimmed.is_empty() || trimmed.starts_with('#') {
                continue;
            }
            if let Some((k, v)) = trimmed.split_once('=') {
                let key = k.trim();
                let val = v.trim().trim_matches('"').trim_matches('\'');
                if !key.is_empty() && std::env::var_os(key).is_none() {
                    std::env::set_var(key, val);
                }
            }
        }
    }
    manifest.apply_env_overrides()?;
    Ok(manifest.llm)
}

pub async fn verify_llm_config(llm: &LlmConfig, key_source: String) -> Result<LlmTestReport> {
    let provider = create_provider(llm)?;
    let ping_source = "@module llm_test\n\nfunction ping() returns Int {\n  Return 1.\n}\n";
    let req = ParseRequest {
        unit: NlSourceUnit {
            module_name: "llm_test".to_string(),
            file_path: PathBuf::from("llm_test.nl"),
            display_path: "llm_test.nl".to_string(),
            raw_source: ping_source.to_string(),
            normalized_source: ping_source.to_string(),
            content_hash: "llm_test_ping".to_string(),
            imports: Vec::new(),
            declared_capabilities: Vec::new(),
            blocks: Vec::new(),
        },
        imported_exports: BTreeMap::new(),
        is_entry: false,
    };

    let start = Instant::now();
    let ir = provider.parse_to_ir(&req).await?;
    let elapsed_ms = start.elapsed().as_millis();

    Ok(LlmTestReport {
        status: "ok",
        provider: llm.provider.as_str().to_string(),
        model: llm.effective_model(),
        endpoint: llm.effective_endpoint(),
        key_source,
        elapsed_ms,
        ir_schema_version: ir.schema_version,
        function_count: ir.functions.len(),
    })
}

fn apply_non_interactive_setup(
    mut cfg: LlmConfig,
    provider: Option<&str>,
    model: Option<&str>,
    api_key: Option<&str>,
    endpoint: Option<&str>,
    clear_api_key: bool,
) -> Result<LlmConfig> {
    let old_provider = cfg.provider;
    if let Some(p) = provider {
        cfg.provider = ProviderKind::from_str_loose(p)?;
        if cfg.provider != old_provider && model.is_none() {
            cfg.model = LlmConfig::default_model_for(cfg.provider).to_string();
        }
    }
    if let Some(m) = model {
        let trimmed = m.trim();
        if trimmed.is_empty() {
            bail!("--model cannot be empty");
        }
        cfg.model = trimmed.to_string();
    }
    if let Some(ep) = endpoint {
        let trimmed = ep.trim();
        cfg.endpoint = if trimmed.is_empty() {
            None
        } else {
            Some(trimmed.to_string())
        };
    }
    if clear_api_key {
        cfg.api_key = None;
    } else if let Some(k) = api_key {
        let trimmed = k.trim();
        cfg.api_key = if trimmed.is_empty() {
            None
        } else {
            Some(trimmed.to_string())
        };
    }
    cfg.api_key_env = Some(DEFAULT_API_KEY_ENV.to_string());
    Ok(cfg)
}

fn prompt_llm_config<R: BufRead, W: Write>(
    current: &LlmConfig,
    reader: &mut R,
    out: &mut W,
) -> Result<LlmConfig> {
    let mut cfg = current.clone();
    cfg.api_key_env = Some(DEFAULT_API_KEY_ENV.to_string());

    writeln!(
        out,
        "Providers: [1] gemini, [2] openai, [3] ollama, [4] openai_compatible, [5] mock"
    )?;
    let provider_input = prompt_line(
        reader,
        out,
        &format!("LLM provider (default: {}): ", cfg.provider.as_str()),
    )?;
    let selected_provider = parse_provider_choice(&provider_input, cfg.provider)?;
    let default_model = if selected_provider == cfg.provider && !cfg.model.trim().is_empty() {
        cfg.model.clone()
    } else {
        LlmConfig::default_model_for(selected_provider).to_string()
    };
    cfg.provider = selected_provider;

    let model_input = prompt_line(
        reader,
        out,
        &format!("Model name (default: {default_model}): "),
    )?;
    cfg.model = if model_input.is_empty() {
        default_model
    } else {
        model_input
    };

    if matches!(
        cfg.provider,
        ProviderKind::Ollama | ProviderKind::OpenAiCompatible
    ) {
        let default_ep = cfg.effective_endpoint();
        let ep_input = prompt_line(
            reader,
            out,
            &format!("Endpoint URL (default: {default_ep}): "),
        )?;
        cfg.endpoint = if ep_input.is_empty() {
            Some(default_ep)
        } else {
            Some(ep_input)
        };
    } else {
        cfg.endpoint = None;
    }

    if matches!(
        cfg.provider,
        ProviderKind::Gemini | ProviderKind::OpenAi | ProviderKind::OpenAiCompatible
    ) {
        let has_env = std::env::var(DEFAULT_API_KEY_ENV)
            .ok()
            .is_some_and(|v| !v.trim().is_empty());
        let existing_key = cfg
            .api_key
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty());

        let prompt = match (existing_key, has_env) {
            (Some(k), _) => format!(
                "API key [saved: {}] (Enter to keep, '-' to clear, or enter new key): ",
                mask_secret(k)
            ),
            (None, true) => format!(
                "API key ({DEFAULT_API_KEY_ENV} detected in env; Enter to use env or paste key to save): "
            ),
            (None, false) => format!(
                "API key (saved in ~/.nl/config.toml, or Enter to use `{DEFAULT_API_KEY_ENV}`): "
            ),
        };
        let key_input = prompt_line(reader, out, &prompt)?;
        if key_input == "-" {
            cfg.api_key = None;
        } else if !key_input.is_empty() {
            cfg.api_key = Some(key_input);
        }
    } else {
        cfg.api_key = None;
    }

    Ok(cfg)
}

fn prompt_line<R: BufRead, W: Write>(reader: &mut R, out: &mut W, label: &str) -> Result<String> {
    write!(out, "{label}")?;
    out.flush()?;
    let mut buf = String::new();
    reader.read_line(&mut buf)?;
    Ok(buf.trim().to_string())
}

fn parse_provider_choice(raw: &str, default: ProviderKind) -> Result<ProviderKind> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(default);
    }
    match trimmed {
        "1" => Ok(ProviderKind::Gemini),
        "2" => Ok(ProviderKind::OpenAi),
        "3" => Ok(ProviderKind::Ollama),
        "4" => Ok(ProviderKind::OpenAiCompatible),
        "5" => Ok(ProviderKind::Mock),
        other => Ok(ProviderKind::from_str_loose(other)?),
    }
}

fn detect_key_source(llm: &LlmConfig) -> String {
    if matches!(llm.provider, ProviderKind::Mock | ProviderKind::Ollama) {
        return "not required".to_string();
    }
    if let Some(env_name) = &llm.api_key_env {
        let env_name = env_name.trim();
        if !env_name.is_empty()
            && std::env::var(env_name)
                .ok()
                .is_some_and(|v| !v.trim().is_empty())
        {
            return format!("env:{env_name}");
        }
    }
    if std::env::var(DEFAULT_API_KEY_ENV)
        .ok()
        .is_some_and(|v| !v.trim().is_empty())
    {
        return format!("env:{DEFAULT_API_KEY_ENV}");
    }
    if llm
        .api_key
        .as_deref()
        .is_some_and(|v| !v.trim().is_empty())
    {
        return "global ~/.nl/config.toml".to_string();
    }
    for legacy in ["NL_LLM_API_KEY", "GEMINI_API_KEY", "GOOGLE_API_KEY", "OPENAI_API_KEY"] {
        if std::env::var(legacy)
            .ok()
            .is_some_and(|v| !v.trim().is_empty())
        {
            return format!("env:{legacy}");
        }
    }
    "missing".to_string()
}

fn mask_secret(secret: &str) -> String {
    let chars: Vec<char> = secret.chars().collect();
    if chars.len() <= 8 {
        return "****".to_string();
    }
    let prefix: String = chars.iter().take(4).collect();
    let suffix: String = chars.iter().skip(chars.len() - 4).collect();
    format!("{prefix}...{suffix}")
}

fn print_saved_summary(path: &Path, cfg: &LlmConfig) {
    let key_status = match cfg.api_key.as_deref().map(str::trim) {
        Some(k) if !k.is_empty() => format!("saved ({})", mask_secret(k)),
        _ => format!("unset (uses `{DEFAULT_API_KEY_ENV}`)"),
    };
    println!(
        "{} LLM config -> {} (provider={}, model={}, api_key={})",
        "Saved".green().bold(),
        path.display(),
        cfg.provider.as_str(),
        cfg.effective_model(),
        key_status
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn provider_choice_parsing_supports_numbers_names_and_default() {
        assert_eq!(
            parse_provider_choice("", ProviderKind::Gemini).unwrap(),
            ProviderKind::Gemini
        );
        assert_eq!(
            parse_provider_choice("2", ProviderKind::Gemini).unwrap(),
            ProviderKind::OpenAi
        );
        assert_eq!(
            parse_provider_choice("ollama", ProviderKind::Gemini).unwrap(),
            ProviderKind::Ollama
        );
        assert_eq!(
            parse_provider_choice("5", ProviderKind::Gemini).unwrap(),
            ProviderKind::Mock
        );
    }

    #[test]
    fn non_interactive_setup_updates_provider_and_resets_default_model() {
        let current = LlmConfig {
            provider: ProviderKind::Gemini,
            model: "gemini-2.5-flash".to_string(),
            api_key: Some("old-key".to_string()),
            api_key_env: Some(DEFAULT_API_KEY_ENV.to_string()),
            ..Default::default()
        };
        let updated = apply_non_interactive_setup(
            current,
            Some("openai"),
            None,
            Some("sk-new-1234567890"),
            None,
            false,
        )
        .unwrap();
        assert_eq!(updated.provider, ProviderKind::OpenAi);
        assert_eq!(updated.model, "gpt-4o-mini");
        assert_eq!(updated.api_key.as_deref(), Some("sk-new-1234567890"));
        assert_eq!(updated.api_key_env.as_deref(), Some(DEFAULT_API_KEY_ENV));
    }

    #[test]
    fn interactive_prompt_captures_provider_model_and_key() {
        let input = Cursor::new(b"2\ngpt-4o\nsk-demo-123456\n");
        let mut reader = io::BufReader::new(input);
        let mut out = Vec::new();
        let initial = LlmConfig {
            provider: ProviderKind::Gemini,
            model: "gemini-2.5-flash".to_string(),
            ..Default::default()
        };
        let cfg = prompt_llm_config(&initial, &mut reader, &mut out).unwrap();
        assert_eq!(cfg.provider, ProviderKind::OpenAi);
        assert_eq!(cfg.model, "gpt-4o");
        assert_eq!(cfg.api_key.as_deref(), Some("sk-demo-123456"));
        assert_eq!(cfg.api_key_env.as_deref(), Some(DEFAULT_API_KEY_ENV));
    }

    #[tokio::test]
    async fn verify_llm_config_works_with_mock_provider() {
        let cfg = LlmConfig {
            provider: ProviderKind::Mock,
            model: "deterministic-nl-v1".to_string(),
            ..Default::default()
        };
        let report = verify_llm_config(&cfg, "not required".to_string())
            .await
            .unwrap();
        assert_eq!(report.status, "ok");
        assert_eq!(report.provider, "mock");
        assert!(report.function_count >= 1);
    }
}
