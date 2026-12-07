mod llm_setup;
mod self_update;

use anyhow::Result;
use clap::{Args, Parser, Subcommand};
use colored::Colorize;
use nl_build::{execute_pipeline, run_compiled_binary, BuildError, BuildMode, BuildOptions};
use nl_cache::CompilationCache;
use nl_config::{NlManifest, ProviderKind};
use nl_frontend::{resolve_project, FrontendError};
use nl_ir::ir_schema_overview;
use std::path::PathBuf;
use std::process::ExitCode;

#[derive(Parser)]
#[command(
    name = "nlc",
    version,
    about = "Natural Language Programming Language Compiler (NL -> IR -> Rust -> Native Binary)"
)]
struct Cli {
    #[command(subcommand)]
    command: Commands,
}

#[derive(Args, Clone)]
struct CommonOpts {
    /// Path to `.nl` file or project directory containing `nl.toml`
    #[arg(default_value = ".")]
    path: PathBuf,

    /// Explicit path to `nl.toml` config file
    #[arg(long)]
    config: Option<PathBuf>,

    /// Override LLM provider (`mock`, `openai`, `gemini`, `ollama`, `openai_compatible`)
    #[arg(long)]
    provider: Option<String>,

    /// Override LLM model name
    #[arg(long)]
    model: Option<String>,

    /// Disable IR and build caching for this invocation
    #[arg(long)]
    no_cache: bool,

    /// Fail on IR cache misses instead of calling external LLM providers
    #[arg(long)]
    offline: bool,
}

#[derive(Subcommand)]
enum Commands {
    /// Create a new NL project directory with `nl.toml`, `src/main.nl`, and `.gitignore`
    New {
        /// Project directory name to create
        name: PathBuf,
        /// LLM provider (`mock`, `openai`, `gemini`, `ollama`, `openai_compatible`)
        #[arg(long)]
        provider: Option<String>,
        /// LLM model name
        #[arg(long)]
        model: Option<String>,
    },
    /// Initialize an NL project in an existing directory (default `.`)
    Init {
        /// Target project directory
        #[arg(default_value = ".")]
        path: PathBuf,
        /// LLM provider (`mock`, `openai`, `gemini`, `ollama`, `openai_compatible`)
        #[arg(long)]
        provider: Option<String>,
        /// LLM model name
        #[arg(long)]
        model: Option<String>,
        /// Overwrite existing `nl.toml` / `src/main.nl` if present
        #[arg(long)]
        force: bool,
    },
    /// Compile `.nl` source(s) to a native executable
    Build {
        #[command(flatten)]
        common: CommonOpts,
        /// Build with release optimizations (`cargo build --release`)
        #[arg(long)]
        release: bool,
        /// Output directory for compiled native binary
        #[arg(long, short = 'o')]
        out: Option<PathBuf>,
    },
    /// Compile (incrementally) and execute the native binary in a sandboxed environment
    Run {
        #[command(flatten)]
        common: CommonOpts,
        /// Build with release optimizations
        #[arg(long)]
        release: bool,
        /// Arguments forwarded to the compiled NL program
        #[arg(last = true)]
        args: Vec<String>,
    },
    /// Parse, semantically analyze, type-check, and verify generated Rust without producing a binary
    Check {
        #[command(flatten)]
        common: CommonOpts,
        /// Emit machine-readable JSON diagnostics and summary
        #[arg(long)]
        json: bool,
    },
    /// Translate `.nl` source(s) into a standalone Rust Cargo project without compiling
    Transpile {
        #[command(flatten)]
        common: CommonOpts,
        /// Target directory for the generated Cargo project
        #[arg(long, short = 'o')]
        out: Option<PathBuf>,
    },
    /// Inspect module graph, IR JSON, generated Rust code, cache state, or language schema
    Inspect {
        #[command(flatten)]
        common: CommonOpts,
        /// Print canonical JSON Intermediate Representation
        #[arg(long)]
        ir: bool,
        /// Print resolved multi-file module dependency graph
        #[arg(long)]
        graph: bool,
        /// Print deterministically generated Rust source files
        #[arg(long)]
        rust: bool,
        /// Print compilation cache status
        #[arg(long)]
        cache: bool,
        /// Print NL IR schema overview
        #[arg(long)]
        schema: bool,
        /// Format output as JSON
        #[arg(long)]
        json: bool,
    },
    /// Remove cached IR, generated Rust build artifacts, and output binaries
    Clean {
        /// Path to `.nl` file or project directory containing `nl.toml`
        #[arg(default_value = ".")]
        path: PathBuf,
        /// Explicit path to `nl.toml` config file
        #[arg(long)]
        config: Option<PathBuf>,
        /// Only remove the IR compilation cache (`.nl-cache`)
        #[arg(long)]
        cache: bool,
        /// Only remove the generated Rust build directory (`.nl-build`)
        #[arg(long)]
        build: bool,
        /// Only remove the compiled binary output directory (`dist`)
        #[arg(long)]
        dist: bool,
    },
    /// Show compiler version, host toolchain, and optionally check for updates
    Version {
        /// Check GitHub Releases for a newer version
        #[arg(long)]
        check: bool,
        /// Format output as JSON
        #[arg(long)]
        json: bool,
    },
    /// Configure or change global LLM provider, model, and API key (`~/.nl/config.toml`)
    LlmSetup {
        /// LLM provider (`mock`, `openai`, `gemini`, `ollama`, `openai_compatible`)
        #[arg(long)]
        provider: Option<String>,
        /// Default LLM model name
        #[arg(long)]
        model: Option<String>,
        /// API key to store in `~/.nl/config.toml`
        #[arg(long)]
        api_key: Option<String>,
        /// Custom endpoint URL (for `ollama` or `openai_compatible`)
        #[arg(long)]
        endpoint: Option<String>,
        /// Clear any stored API key from `~/.nl/config.toml` (fall back to `NLC_LLM_API_KEY`)
        #[arg(long)]
        clear_api_key: bool,
        /// Show current global LLM configuration (with key masked)
        #[arg(long)]
        show: bool,
        /// Verify the configuration with `nlc llm-test` immediately after saving
        #[arg(long)]
        test: bool,
    },
    /// Verify the configured LLM provider, model, and API key connectivity
    LlmTest {
        /// Optional path to `.nl` file or project directory containing `nl.toml`
        #[arg(long)]
        path: Option<PathBuf>,
        /// Explicit path to `nl.toml` config file
        #[arg(long)]
        config: Option<PathBuf>,
        /// Override LLM provider for this test
        #[arg(long)]
        provider: Option<String>,
        /// Override LLM model name for this test
        #[arg(long)]
        model: Option<String>,
        /// Format verification result as JSON
        #[arg(long)]
        json: bool,
    },
    /// Self-update `nlc` from GitHub Releases
    Update {
        /// Check for an available update without downloading
        #[arg(long)]
        check: bool,
        /// Install a specific release tag (e.g. `v0.1.0`)
        #[arg(long)]
        tag: Option<String>,
        /// Reinstall even if already on the latest version
        #[arg(long)]
        force: bool,
    },
}

#[tokio::main]
async fn main() -> ExitCode {
    self_update::cleanup_stale_old_binary();
    let cli = Cli::parse();
    match run_cli(cli).await {
        Ok(code) => code,
        Err(err) => {
            eprintln!("{} {err}", "error:".red().bold());
            ExitCode::FAILURE
        }
    }
}

async fn run_cli(cli: Cli) -> Result<ExitCode> {
    if !matches!(cli.command, Commands::LlmSetup { .. }) {
        llm_setup::ensure_initialized_if_interactive()?;
    }

    match cli.command {
        Commands::New {
            name,
            provider,
            model,
        } => {
            scaffold_project(&name, provider.as_deref(), model.as_deref(), false, true)?;
            Ok(ExitCode::SUCCESS)
        }
        Commands::Init {
            path,
            provider,
            model,
            force,
        } => {
            scaffold_project(&path, provider.as_deref(), model.as_deref(), force, false)?;
            Ok(ExitCode::SUCCESS)
        }
        Commands::Build {
            common,
            release,
            out,
        } => {
            let (manifest, project_root, graph) = load_and_resolve(&common)?;
            let opts = BuildOptions {
                mode: BuildMode::Build,
                use_cache: !common.no_cache,
                offline: common.offline,
                release,
                out_dir_override: out,
                verbose: true,
            };
            match execute_pipeline(&graph, &manifest, &project_root, &opts).await {
                Ok(artifact) => {
                    let bin = artifact
                        .binary_path
                        .as_ref()
                        .map(|p| p.display().to_string())
                        .unwrap_or_default();
                    println!(
                        "{} `{}` -> {} ({}ms, cache hits: {}/{}, repairs: {})",
                        "Built".green().bold(),
                        manifest.package.name,
                        bin,
                        artifact.stats.elapsed_ms,
                        artifact.stats.modules_from_cache,
                        artifact.stats.modules_total,
                        artifact.stats.repair_attempts_used
                    );
                    Ok(ExitCode::SUCCESS)
                }
                Err(e) => print_build_error(e),
            }
        }
        Commands::Run {
            common,
            release,
            args,
        } => {
            let (manifest, project_root, graph) = load_and_resolve(&common)?;
            let opts = BuildOptions {
                mode: BuildMode::Build,
                use_cache: !common.no_cache,
                offline: common.offline,
                release,
                out_dir_override: None,
                verbose: true,
            };
            match execute_pipeline(&graph, &manifest, &project_root, &opts).await {
                Ok(artifact) => {
                    let bin = artifact
                        .binary_path
                        .ok_or_else(|| anyhow::anyhow!("missing output binary"))?;
                    eprintln!(
                        "     {} `{}` ({})",
                        "Running".green().bold(),
                        manifest.package.name,
                        bin.display()
                    );
                    let code = run_compiled_binary(&bin, &args, &manifest.security)?;
                    Ok(ExitCode::from(code as u8))
                }
                Err(e) => print_build_error(e),
            }
        }
        Commands::Check { common, json } => {
            let (manifest, project_root, graph) = load_and_resolve(&common)?;
            let opts = BuildOptions {
                mode: BuildMode::Check,
                use_cache: !common.no_cache,
                offline: common.offline,
                release: false,
                out_dir_override: None,
                verbose: !json,
            };
            match execute_pipeline(&graph, &manifest, &project_root, &opts).await {
                Ok(artifact) => {
                    if json {
                        println!(
                            "{}",
                            serde_json::to_string_pretty(&serde_json::json!({
                                "status": "ok",
                                "project": manifest.package.name,
                                "semantic": artifact.semantic_summary,
                                "stats": artifact.stats,
                            }))?
                        );
                    } else {
                        println!(
                            "{} `{}`: {} module(s), {} function(s), {} struct(s), {} enum(s) ({}ms)",
                            "Checked".green().bold(),
                            manifest.package.name,
                            artifact.stats.modules_total,
                            artifact.semantic_summary.function_count,
                            artifact.semantic_summary.struct_count,
                            artifact.semantic_summary.enum_count,
                            artifact.stats.elapsed_ms
                        );
                    }
                    Ok(ExitCode::SUCCESS)
                }
                Err(BuildError::Semantic(bag)) if json => {
                    println!("{}", bag.to_json()?);
                    Ok(ExitCode::FAILURE)
                }
                Err(e) => print_build_error(e),
            }
        }
        Commands::Transpile { common, out } => {
            let (manifest, project_root, graph) = load_and_resolve(&common)?;
            let opts = BuildOptions {
                mode: BuildMode::Transpile,
                use_cache: !common.no_cache,
                offline: common.offline,
                release: false,
                out_dir_override: out,
                verbose: true,
            };
            match execute_pipeline(&graph, &manifest, &project_root, &opts).await {
                Ok(artifact) => {
                    println!(
                        "{} `{}` -> {} ({} Rust file(s), {}ms)",
                        "Transpiled".green().bold(),
                        manifest.package.name,
                        artifact.generated_dir.display(),
                        artifact.generated_project.files.len(),
                        artifact.stats.elapsed_ms
                    );
                    Ok(ExitCode::SUCCESS)
                }
                Err(e) => print_build_error(e),
            }
        }
        Commands::Inspect {
            common,
            ir,
            graph: show_graph,
            rust,
            cache: show_cache,
            schema,
            json,
        } => {
            if schema {
                println!("{}", serde_json::to_string_pretty(&ir_schema_overview())?);
                return Ok(ExitCode::SUCCESS);
            }

            let (manifest, project_root, mod_graph) = load_and_resolve(&common)?;

            if show_graph && !ir && !rust {
                if json {
                    println!("{}", serde_json::to_string_pretty(&mod_graph)?);
                } else {
                    println!("Project: {}", mod_graph.project_name.bold());
                    println!("Entry module: {}", mod_graph.entry_module);
                    for m in &mod_graph.modules {
                        let deps = mod_graph
                            .dependency_edges
                            .get(&m.module_name)
                            .cloned()
                            .unwrap_or_default();
                        println!(
                            "  - {} ({}) hash={} deps=[{}]",
                            m.module_name.cyan(),
                            m.display_path,
                            &m.content_hash[..12],
                            deps.join(", ")
                        );
                    }
                }
                return Ok(ExitCode::SUCCESS);
            }

            if show_cache && !ir && !rust {
                let cache_dir = project_root.join(&manifest.compiler.cache_dir);
                let cache = CompilationCache::new(&cache_dir);
                let state = cache.load_build_state();
                let count = cache.count_cached_modules();
                if json {
                    println!(
                        "{}",
                        serde_json::to_string_pretty(&serde_json::json!({
                            "cache_dir": cache_dir,
                            "cached_module_ir_count": count,
                            "build_state": state
                        }))?
                    );
                } else {
                    println!("Cache directory: {}", cache_dir.display());
                    println!("Cached module IR entries: {count}");
                    println!(
                        "Last Rust fingerprint: {}",
                        state.last_rust_fingerprint.as_deref().unwrap_or("<none>")
                    );
                    println!(
                        "Last binary path: {}",
                        state.last_binary_path.as_deref().unwrap_or("<none>")
                    );
                }
                return Ok(ExitCode::SUCCESS);
            }

            let opts = BuildOptions {
                mode: BuildMode::Transpile,
                use_cache: !common.no_cache,
                offline: common.offline,
                release: false,
                out_dir_override: None,
                verbose: false,
            };
            let artifact = match execute_pipeline(&mod_graph, &manifest, &project_root, &opts).await
            {
                Ok(a) => a,
                Err(e) => return print_build_error(e),
            };

            if ir {
                println!("{}", serde_json::to_string_pretty(&artifact.program_ir)?);
            } else if rust {
                for (path, content) in &artifact.generated_project.files {
                    println!("// ===== {path} =====");
                    println!("{content}");
                }
            } else if json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&serde_json::json!({
                        "graph": mod_graph,
                        "program_ir": artifact.program_ir,
                        "semantic": artifact.semantic_summary,
                        "stats": artifact.stats,
                    }))?
                );
            } else {
                println!("Project: {}", manifest.package.name.bold());
                println!(
                    "Provider: {} ({})",
                    manifest.llm.provider.as_str(),
                    manifest.llm.effective_model()
                );
                println!("Modules (topological order):");
                for m in &artifact.program_ir.modules {
                    println!(
                        "  - {}: {} struct(s), {} enum(s), {} function(s)",
                        m.module_name.cyan(),
                        m.structs.len(),
                        m.enums.len(),
                        m.functions.len()
                    );
                }
                println!(
                    "Capabilities used: {:?}",
                    artifact.semantic_summary.capabilities_used
                );
            }
            Ok(ExitCode::SUCCESS)
        }
        Commands::Clean {
            path,
            config,
            cache,
            build,
            dist,
        } => {
            let (manifest, project_root, _) = NlManifest::resolve(&path, config.as_deref())?;
            let clean_all = !cache && !build && !dist;

            let mut targets: Vec<(&str, PathBuf)> = Vec::new();
            if clean_all || cache {
                targets.push(("cache", resolve_rel(&project_root, &manifest.compiler.cache_dir)));
            }
            if clean_all || build {
                targets.push(("build", resolve_rel(&project_root, &manifest.compiler.build_dir)));
            }
            if clean_all || dist {
                targets.push(("dist", resolve_rel(&project_root, &manifest.compiler.output_dir)));
            }

            let mut removed = 0usize;
            for (label, dir) in targets {
                if dir.exists() {
                    std::fs::remove_dir_all(&dir)?;
                    println!("{} {} ({})", "Removed".green().bold(), label, dir.display());
                    removed += 1;
                }
            }
            if removed == 0 {
                println!("{} nothing to clean in {}", "Clean".cyan().bold(), project_root.display());
            }
            Ok(ExitCode::SUCCESS)
        }
        Commands::Version { check, json } => {
            self_update::run_version_cmd(check, json).await?;
            Ok(ExitCode::SUCCESS)
        }
        Commands::LlmSetup {
            provider,
            model,
            api_key,
            endpoint,
            clear_api_key,
            show,
            test,
        } => {
            llm_setup::run_llm_setup_cmd(
                provider,
                model,
                api_key,
                endpoint,
                clear_api_key,
                show,
                test,
            )
            .await?;
            Ok(ExitCode::SUCCESS)
        }
        Commands::LlmTest {
            path,
            config,
            provider,
            model,
            json,
        } => {
            llm_setup::run_llm_test_cmd(path, config, provider, model, json).await?;
            Ok(ExitCode::SUCCESS)
        }
        Commands::Update { check, tag, force } => {
            self_update::run_update_cmd(check, tag.as_deref(), force).await?;
            Ok(ExitCode::SUCCESS)
        }
    }
}

fn resolve_rel(root: &std::path::Path, rel: &str) -> PathBuf {
    let p = std::path::Path::new(rel);
    if p.is_absolute() {
        p.to_path_buf()
    } else {
        root.join(p)
    }
}

fn scaffold_project(
    target_dir: &PathBuf,
    provider_override: Option<&str>,
    model_override: Option<&str>,
    force: bool,
    is_new: bool,
) -> Result<()> {
    if is_new && target_dir.exists() {
        let is_empty = std::fs::read_dir(target_dir)?.next().is_none();
        if !is_empty {
            anyhow::bail!(
                "destination `{}` already exists and is not empty",
                target_dir.display()
            );
        }
    }

    std::fs::create_dir_all(target_dir.join("src"))?;
    let canonical = target_dir
        .canonicalize()
        .unwrap_or_else(|_| target_dir.clone());
    let raw_name = canonical
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("nl_app");
    let pkg_name: String = raw_name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' {
                c.to_ascii_lowercase()
            } else {
                '_'
            }
        })
        .collect();

    // Inherit provider/model defaults from ~/.nl/config.toml if available
    let mut default_provider = ProviderKind::Gemini;
    let mut default_model = "gemini-2.5-flash".to_string();
    if let Some(home) = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME")) {
        let global_cfg = PathBuf::from(home).join(".nl").join("config.toml");
        if global_cfg.exists() {
            if let Ok(global) = NlManifest::load_from_file(&global_cfg) {
                default_provider = global.llm.provider;
                default_model = global.llm.effective_model();
            }
        }
    }

    let provider = match provider_override {
        Some(p) => ProviderKind::from_str_loose(p)?,
        None => default_provider,
    };
    let model = model_override
        .map(ToString::to_string)
        .unwrap_or_else(|| {
            if provider_override.is_some() && provider != default_provider {
                match provider {
                    ProviderKind::OpenAi => "gpt-4o-mini".to_string(),
                    ProviderKind::Gemini => "gemini-2.5-flash".to_string(),
                    ProviderKind::Ollama => "qwen2.5-coder:7b".to_string(),
                    ProviderKind::Mock => "deterministic-nl-v1".to_string(),
                    ProviderKind::OpenAiCompatible => "gpt-4o-mini".to_string(),
                }
            } else {
                default_model
            }
        });

    let nl_toml_path = target_dir.join("nl.toml");
    if nl_toml_path.exists() && !force {
        anyhow::bail!(
            "`{}` already exists (pass `--force` to overwrite)",
            nl_toml_path.display()
        );
    }

    let nl_toml = format!(
        r#"[package]
name = "{pkg_name}"
version = "0.1.0"
entry = "src/main.nl"

[compiler]
release = false
use_cache = true

[llm]
provider = "{}"
model = "{model}"
api_key_env = "NLC_LLM_API_KEY"
temperature = 0.0
max_repair_attempts = 3

[security]
allow_capabilities = ["process_args", "clock"]
strict_capabilities = true
forbid_unsafe_rust = true
sandbox_env = true

[dependencies]
"#,
        provider.as_str()
    );
    std::fs::write(&nl_toml_path, nl_toml)?;

    let main_nl_path = target_dir.join("src").join("main.nl");
    if !main_nl_path.exists() || force {
        let main_nl = format!(
            r#"@module main

function main() {{
  Print "Hello from {pkg_name}!".
}}
"#
        );
        std::fs::write(&main_nl_path, main_nl)?;
    }

    let gitignore_path = target_dir.join(".gitignore");
    if !gitignore_path.exists() {
        std::fs::write(
            &gitignore_path,
            "/target\n.nl-cache/\n.nl-build/\ndist/\n**/*.exe\n.env\n.env.*\n*.key\n",
        )?;
    }

    println!(
        "{} NL project `{}` at {} (provider={}, model={})",
        if is_new { "Created" } else { "Initialized" }.green().bold(),
        pkg_name,
        target_dir.display(),
        provider.as_str(),
        model
    );
    Ok(())
}

fn load_and_resolve(common: &CommonOpts) -> Result<(NlManifest, PathBuf, nl_frontend::NlModuleGraph)> {
    let (mut manifest, project_root, entry_file) =
        NlManifest::resolve(&common.path, common.config.as_deref())?;

    if let Some(p) = &common.provider {
        manifest.llm.provider = ProviderKind::from_str_loose(p)?;
    }
    if let Some(m) = &common.model {
        manifest.llm.model = m.clone();
    }
    manifest.validate()?;

    let graph = match resolve_project(&manifest, &project_root, &entry_file) {
        Ok(g) => g,
        Err(FrontendError::Diagnostics(bag)) => {
            eprintln!("{}", bag.render_colored());
            anyhow::bail!("frontend resolution failed with {} error(s)", bag.error_count());
        }
        Err(e) => return Err(e.into()),
    };
    Ok((manifest, project_root, graph))
}

fn print_build_error(err: BuildError) -> Result<ExitCode> {
    match err {
        BuildError::Semantic(bag) => {
            eprintln!("{}", bag.render_colored());
        }
        other => {
            eprintln!("{} {other}", "error:".red().bold());
        }
    }
    Ok(ExitCode::FAILURE)
}
