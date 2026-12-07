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
}

#[tokio::main]
async fn main() -> ExitCode {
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
    match cli.command {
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
            };
            match execute_pipeline(&graph, &manifest, &project_root, &opts).await {
                Ok(artifact) => {
                    let bin = artifact
                        .binary_path
                        .ok_or_else(|| anyhow::anyhow!("missing output binary"))?;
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
    }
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
