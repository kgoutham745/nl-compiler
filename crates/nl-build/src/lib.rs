use colored::Colorize;
use nl_cache::{fingerprint_files, BuildCacheState, CompilationCache};
use nl_codegen::{generate_rust_project, GeneratedProject};
use nl_config::{NlManifest, ProviderKind, SecurityConfig};
use nl_diagnostics::DiagnosticBag;
use nl_frontend::{NlModuleGraph, NlSourceUnit};
use nl_ir::{NlModuleIr, NlProgramIr};
use nl_llm::{create_provider, LlmError, LlmProvider, ParseRequest, RepairRequest};
use nl_semantic::{
    analyze_module, analyze_program, analyze_rustc_json_output, ModuleExports, SemanticSummary,
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

#[derive(Debug, thiserror::Error)]
pub enum BuildError {
    #[error("LLM error: {0}")]
    Llm(#[from] LlmError),
    #[error("cache error: {0}")]
    Cache(#[from] nl_cache::CacheError),
    #[error("semantic validation failed:\n{}", .0.render_plain())]
    Semantic(DiagnosticBag),
    #[error("offline mode enabled but module `{0}` is not in compilation cache")]
    OfflineCacheMiss(String),
    #[error("Rust compilation failed after {attempts} repair attempt(s):\n{details}")]
    CargoCompile { attempts: usize, details: String },
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("process execution timed out after {0}s")]
    ExecutionTimeout(u64),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BuildMode {
    Check,
    Transpile,
    Build,
}

#[derive(Debug, Clone)]
pub struct BuildOptions {
    pub mode: BuildMode,
    pub use_cache: bool,
    pub offline: bool,
    pub release: bool,
    pub out_dir_override: Option<PathBuf>,
    pub verbose: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BuildStats {
    pub modules_total: usize,
    pub modules_from_cache: usize,
    pub modules_parsed_by_llm: usize,
    pub repair_attempts_used: usize,
    pub incremental_cargo_skipped: bool,
    pub elapsed_ms: u128,
}

#[derive(Debug, Clone)]
pub struct BuildArtifact {
    pub program_ir: NlProgramIr,
    pub semantic_summary: SemanticSummary,
    pub generated_project: GeneratedProject,
    pub generated_dir: PathBuf,
    pub binary_path: Option<PathBuf>,
    pub stats: BuildStats,
}

pub async fn execute_pipeline(
    graph: &NlModuleGraph,
    manifest: &NlManifest,
    project_root: &Path,
    opts: &BuildOptions,
) -> Result<BuildArtifact, BuildError> {
    let started = Instant::now();
    let cache_dir = resolve_rel(project_root, &manifest.compiler.cache_dir);
    let build_dir = match (&opts.out_dir_override, opts.mode) {
        (Some(dir), BuildMode::Transpile) => dir.clone(),
        _ => resolve_rel(project_root, &manifest.compiler.build_dir)
            .join(sanitize_dir_name(&manifest.package.name)),
    };
    let output_dir = match (&opts.out_dir_override, opts.mode) {
        (Some(dir), BuildMode::Build) => dir.clone(),
        _ => resolve_rel(project_root, &manifest.compiler.output_dir),
    };

    let cache = CompilationCache::new(&cache_dir);
    let prev_build_state = cache.load_build_state();

    let provider_name = manifest.llm.provider.as_str().to_string();
    let model_name = manifest.llm.effective_model();
    let mut provider: Option<Box<dyn LlmProvider>> = None;

    if opts.verbose {
        eprintln!(
            "   {} `{}` ({} module(s), provider: {} / {})",
            "Resolving".cyan().bold(),
            manifest.package.name,
            graph.modules.len(),
            provider_name,
            model_name
        );
    }

    let mut parsed_modules: Vec<NlModuleIr> = Vec::with_capacity(graph.modules.len());
    let mut exports_by_module: BTreeMap<String, ModuleExports> = BTreeMap::new();
    let mut ir_hashes_by_module: BTreeMap<String, String> = BTreeMap::new();

    let mut modules_from_cache = 0usize;
    let mut modules_parsed_by_llm = 0usize;
    let mut repair_attempts_used = 0usize;
    let total_modules = graph.modules.len();

    for (mod_idx, unit) in graph.modules.iter().enumerate() {
        let step_tag = format!("[{}/{}]", mod_idx + 1, total_modules);
        let is_entry = unit.module_name == graph.entry_module;
        let dep_hashes = collect_dep_hashes(unit, &ir_hashes_by_module);
        let cache_key = CompilationCache::compute_module_key(
            &unit.content_hash,
            &provider_name,
            &model_name,
            &dep_hashes,
        );

        let mut module_ir: Option<NlModuleIr> = if opts.use_cache && manifest.compiler.use_cache {
            cache.load_module_ir(&cache_key).map(|rec| {
                modules_from_cache += 1;
                if opts.verbose {
                    eprintln!(
                        "      {} {} `{}` ({})",
                        "Cached".green().bold(),
                        step_tag.dimmed(),
                        unit.module_name,
                        unit.display_path
                    );
                }
                rec.ir
            })
        } else {
            None
        };

        if module_ir.is_none() {
            if opts.offline && manifest.llm.provider != ProviderKind::Mock {
                return Err(BuildError::OfflineCacheMiss(unit.module_name.clone()));
            }
            if provider.is_none() {
                provider = Some(create_provider(&manifest.llm)?);
            }
            let llm = provider.as_ref().expect("provider initialized");
            let imported_exports = collect_imported_exports(unit, &exports_by_module);
            let req = ParseRequest {
                unit: unit.clone(),
                imported_exports: imported_exports.clone(),
                is_entry,
            };
            if opts.verbose {
                eprintln!(
                    "     {} {} `{}` ({}) -> IR...",
                    "Parsing".cyan().bold(),
                    step_tag.dimmed(),
                    unit.module_name,
                    unit.display_path
                );
            }
            let mut attempt = 0usize;
            let mut candidate = loop {
                match llm.parse_to_ir(&req).await {
                    Ok(ir) => break ir,
                    Err(LlmError::InvalidJson { message, .. })
                        if attempt < manifest.llm.max_repair_attempts =>
                    {
                        attempt += 1;
                        repair_attempts_used += 1;
                        if opts.verbose {
                            eprintln!(
                                "   {} {} `{}` JSON schema (attempt {}/{})",
                                "Repairing".yellow().bold(),
                                step_tag.dimmed(),
                                unit.module_name,
                                attempt,
                                manifest.llm.max_repair_attempts
                            );
                        }
                        let repair_req = RepairRequest {
                            unit: unit.clone(),
                            imported_exports: imported_exports.clone(),
                            previous_ir: NlModuleIr::new(&unit.module_name),
                            diagnostics_summary: format!("JSON IR schema error: {message}"),
                            attempt,
                        };
                        if let Ok(ir) = llm.repair_ir(&repair_req).await {
                            break ir;
                        }
                    }
                    Err(e) => return Err(BuildError::Llm(e)),
                }
            };
            modules_parsed_by_llm += 1;

            // Semantic validation + bounded LLM-assisted repair loop
            loop {
                match analyze_module(&candidate, &exports_by_module, is_entry, &manifest.security) {
                    Ok(_) => break,
                    Err(diags) => {
                        if attempt >= manifest.llm.max_repair_attempts {
                            return Err(BuildError::Semantic(diags));
                        }
                        attempt += 1;
                        repair_attempts_used += 1;
                        if opts.verbose {
                            eprintln!(
                                "   {} {} `{}` semantics (attempt {}/{}): {} error(s)",
                                "Repairing".yellow().bold(),
                                step_tag.dimmed(),
                                unit.module_name,
                                attempt,
                                manifest.llm.max_repair_attempts,
                                diags.error_count()
                            );
                        }
                        let repair_req = RepairRequest {
                            unit: unit.clone(),
                            imported_exports: imported_exports.clone(),
                            previous_ir: candidate.clone(),
                            diagnostics_summary: diags.render_plain(),
                            attempt,
                        };
                        match llm.repair_ir(&repair_req).await {
                            Ok(ir) => candidate = ir,
                            Err(LlmError::InvalidJson { message, .. })
                                if attempt < manifest.llm.max_repair_attempts =>
                            {
                                // Retry once more with JSON error context on next loop iteration
                                let _ = message;
                            }
                            Err(e) => return Err(BuildError::Llm(e)),
                        }
                    }
                }
            }

            if opts.verbose {
                eprintln!(
                    "   {} {} `{}` ({} function(s), {} struct(s))",
                    "Validated".green().bold(),
                    step_tag.dimmed(),
                    unit.module_name,
                    candidate.functions.len(),
                    candidate.structs.len()
                );
            }

            if opts.use_cache && manifest.compiler.use_cache {
                let rec = cache.store_module_ir(&cache_key, &candidate)?;
                ir_hashes_by_module.insert(unit.module_name.clone(), rec.ir_hash);
            } else {
                ir_hashes_by_module.insert(
                    unit.module_name.clone(),
                    CompilationCache::compute_ir_hash(&candidate),
                );
            }
            module_ir = Some(candidate);
        } else if let Some(ref ir) = module_ir {
            ir_hashes_by_module.insert(
                unit.module_name.clone(),
                CompilationCache::compute_ir_hash(ir),
            );
        }

        let ir = module_ir.expect("module IR resolved");
        let (exports, _) = analyze_module(&ir, &exports_by_module, is_entry, &manifest.security)
            .map_err(BuildError::Semantic)?;
        exports_by_module.insert(unit.module_name.clone(), exports);
        parsed_modules.push(ir);
    }

    let mut program_ir = NlProgramIr {
        project_name: manifest.package.name.clone(),
        entry_module: graph.entry_module.clone(),
        modules: parsed_modules,
    };

    let mut semantic_summary =
        analyze_program(&program_ir, &manifest.security).map_err(BuildError::Semantic)?;
    let mut generated_project = generate_rust_project(&program_ir, manifest);

    if opts.mode == BuildMode::Check {
        // Also verify generated Rust compiles cleanly via `cargo check` unless skipped
        if opts.verbose {
        eprintln!(
            "  {} Rust source -> {}",
            "Generating".cyan().bold(),
            build_dir.display()
        );
    }

    write_generated_project(&build_dir, &generated_project)?;
        run_cargo_check(&build_dir)?;
        return Ok(BuildArtifact {
            program_ir,
            semantic_summary,
            generated_project,
            generated_dir: build_dir,
            binary_path: None,
            stats: BuildStats {
                modules_total: graph.modules.len(),
                modules_from_cache,
                modules_parsed_by_llm,
                repair_attempts_used,
                incremental_cargo_skipped: false,
                elapsed_ms: started.elapsed().as_millis(),
            },
        });
    }

    if opts.verbose {
        eprintln!(
            "  {} Rust source -> {}",
            "Generating".cyan().bold(),
            build_dir.display()
        );
    }

    write_generated_project(&build_dir, &generated_project)?;

    // Optionally emit IR JSON alongside generated project
    if manifest.compiler.emit_ir {
        let ir_out = serde_json::to_string_pretty(&program_ir).unwrap_or_default();
        std::fs::write(build_dir.join("program.ir.json"), ir_out)?;
    }

    if opts.mode == BuildMode::Transpile {
        return Ok(BuildArtifact {
            program_ir,
            semantic_summary,
            generated_project,
            generated_dir: build_dir,
            binary_path: None,
            stats: BuildStats {
                modules_total: graph.modules.len(),
                modules_from_cache,
                modules_parsed_by_llm,
                repair_attempts_used,
                incremental_cargo_skipped: false,
                elapsed_ms: started.elapsed().as_millis(),
            },
        });
    }

    // BuildMode::Build -> compile with Cargo + bounded rustc error repair loop
    let release = opts.release || manifest.compiler.release;
    let rust_fp = fingerprint_files(&generated_project.cargo_toml, &generated_project.files, release);
    let expected_out_bin = output_binary_path(&output_dir, &manifest.package.name);

    let can_skip_cargo = opts.use_cache
        && manifest.compiler.use_cache
        && prev_build_state.last_rust_fingerprint.as_deref() == Some(rust_fp.as_str())
        && expected_out_bin.exists();

    let mut incremental_cargo_skipped = false;
    if can_skip_cargo {
        incremental_cargo_skipped = true;
        if opts.verbose {
            eprintln!(
                "       {} Cargo build up-to-date ({})",
                "Fresh".green().bold(),
                expected_out_bin.display()
            );
        }
    } else {
        if opts.verbose {
            eprintln!(
                "   {} native binary via Cargo ({})...",
                "Compiling".cyan().bold(),
                if release { "release" } else { "debug" }
            );
        }
        let mut cargo_attempt = 0usize;
        loop {
            match run_cargo_build(&build_dir, release, manifest.compiler.target_triple.as_deref()) {
                Ok(built_bin) => {
                    std::fs::create_dir_all(&output_dir)?;
                    std::fs::copy(&built_bin, &expected_out_bin)?;
                    break;
                }
                Err(rustc_err_text) => {
                    if cargo_attempt >= manifest.llm.max_repair_attempts || opts.offline {
                        return Err(BuildError::CargoCompile {
                            attempts: cargo_attempt,
                            details: rustc_err_text,
                        });
                    }
                    cargo_attempt += 1;
                    repair_attempts_used += 1;
                    if opts.verbose {
                        eprintln!(
                            "   {} rustc error (attempt {}/{})",
                            "Repairing".yellow().bold(),
                            cargo_attempt,
                            manifest.llm.max_repair_attempts
                        );
                    }

                    if provider.is_none() {
                        provider = Some(create_provider(&manifest.llm)?);
                    }
                    let llm = provider.as_ref().expect("provider initialized");

                    // Repair the entry module using the analyzed rustc diagnostics
                    if let Some(entry_unit) = graph.modules.last() {
                        if let Some(entry_ir) = program_ir.modules.last_mut() {
                            let imported_exports =
                                collect_imported_exports(entry_unit, &exports_by_module);
                            let repair_req = RepairRequest {
                                unit: entry_unit.clone(),
                                imported_exports,
                                previous_ir: entry_ir.clone(),
                                diagnostics_summary: rustc_err_text,
                                attempt: cargo_attempt,
                            };
                            *entry_ir = llm.repair_ir(&repair_req).await?;
                        }
                    }

                    semantic_summary = analyze_program(&program_ir, &manifest.security)
                        .map_err(BuildError::Semantic)?;
                    generated_project = generate_rust_project(&program_ir, manifest);
                    if opts.verbose {
        eprintln!(
            "  {} Rust source -> {}",
            "Generating".cyan().bold(),
            build_dir.display()
        );
    }

    write_generated_project(&build_dir, &generated_project)?;
                }
            }
        }

        let new_fp =
            fingerprint_files(&generated_project.cargo_toml, &generated_project.files, release);
        let new_state = BuildCacheState {
            last_rust_fingerprint: Some(new_fp),
            last_binary_path: Some(expected_out_bin.display().to_string()),
            module_ir_hashes: ir_hashes_by_module,
        };
        if opts.use_cache && manifest.compiler.use_cache {
            cache.store_build_state(&new_state)?;
        }
    }

    Ok(BuildArtifact {
        program_ir,
        semantic_summary,
        generated_project,
        generated_dir: build_dir,
        binary_path: Some(expected_out_bin),
        stats: BuildStats {
            modules_total: graph.modules.len(),
            modules_from_cache,
            modules_parsed_by_llm,
            repair_attempts_used,
            incremental_cargo_skipped,
            elapsed_ms: started.elapsed().as_millis(),
        },
    })
}

/// Runs the compiled native binary with sandboxed environment and optional timeout.
pub fn run_compiled_binary(
    binary_path: &Path,
    args: &[String],
    security: &SecurityConfig,
) -> Result<i32, BuildError> {
    let mut cmd = Command::new(binary_path);
    cmd.args(args);
    cmd.stdin(Stdio::inherit());
    cmd.stdout(Stdio::inherit());
    cmd.stderr(Stdio::inherit());

    if security.sandbox_env {
        cmd.env_clear();
        if let Ok(path_var) = std::env::var("PATH") {
            cmd.env("PATH", path_var);
        }
        #[cfg(windows)]
        if let Ok(sys_root) = std::env::var("SYSTEMROOT") {
            cmd.env("SYSTEMROOT", sys_root);
        }
        for allowed in &security.allow_env_vars {
            if let Ok(val) = std::env::var(allowed) {
                cmd.env(allowed, val);
            }
        }
    }

    let mut child = cmd.spawn()?;
    if security.run_timeout_secs == 0 {
        let status = child.wait()?;
        return Ok(status.code().unwrap_or(1));
    }

    let deadline = Instant::now() + Duration::from_secs(security.run_timeout_secs);
    loop {
        if let Some(status) = child.try_wait()? {
            return Ok(status.code().unwrap_or(1));
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            return Err(BuildError::ExecutionTimeout(security.run_timeout_secs));
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn write_generated_project(dir: &Path, proj: &GeneratedProject) -> std::io::Result<()> {
    std::fs::create_dir_all(dir.join("src"))?;
    write_if_changed(&dir.join("Cargo.toml"), &proj.cargo_toml)?;
    for (rel, content) in &proj.files {
        let full = dir.join(rel);
        if let Some(parent) = full.parent() {
            std::fs::create_dir_all(parent)?;
        }
        write_if_changed(&full, content)?;
    }
    Ok(())
}

/// Writes a file only when contents differ so Cargo's mtime-based incremental build is preserved.
fn write_if_changed(path: &Path, content: &str) -> std::io::Result<()> {
    if let Ok(existing) = std::fs::read_to_string(path) {
        if existing == content {
            return Ok(());
        }
    }
    std::fs::write(path, content)
}

fn run_cargo_check(build_dir: &Path) -> Result<(), BuildError> {
    let output = Command::new("cargo")
        .arg("check")
        .arg("--message-format=json")
        .current_dir(build_dir)
        .output()?;

    if output.status.success() {
        return Ok(());
    }
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    let diags = analyze_rustc_json_output(&stdout, &stderr);
    let rendered = diags
        .iter()
        .map(|d| d.rendered.clone())
        .collect::<Vec<_>>()
        .join("\n");
    Err(BuildError::CargoCompile {
        attempts: 0,
        details: rendered,
    })
}

fn run_cargo_build(
    build_dir: &Path,
    release: bool,
    target_triple: Option<&str>,
) -> Result<PathBuf, String> {
    let mut cmd = Command::new("cargo");
    cmd.arg("build").arg("--message-format=json");
    if release {
        cmd.arg("--release");
    }
    if let Some(triple) = target_triple {
        cmd.arg("--target").arg(triple);
    }
    cmd.current_dir(build_dir);

    let output = cmd
        .output()
        .map_err(|e| format!("failed to invoke `cargo build`: {e}"))?;

    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);

    if !output.status.success() {
        let diags = analyze_rustc_json_output(&stdout, &stderr);
        let msg = diags
            .iter()
            .map(|d| d.rendered.clone())
            .collect::<Vec<_>>()
            .join("\n");
        return Err(msg);
    }

    // Parse exact executable path from Cargo JSON artifact message
    for line in stdout.lines() {
        let Ok(val) = serde_json::from_str::<serde_json::Value>(line) else {
            continue;
        };
        if val.get("reason").and_then(|r| r.as_str()) == Some("compiler-artifact") {
            if let Some(exe) = val.get("executable").and_then(|e| e.as_str()) {
                return Ok(PathBuf::from(exe));
            }
        }
    }

    Err("cargo build succeeded but did not report an executable artifact".to_string())
}

fn output_binary_path(output_dir: &Path, package_name: &str) -> PathBuf {
    let clean = sanitize_dir_name(package_name);
    if cfg!(windows) {
        output_dir.join(format!("{clean}.exe"))
    } else {
        output_dir.join(clean)
    }
}

fn collect_dep_hashes<'a>(
    unit: &NlSourceUnit,
    ir_hashes: &'a BTreeMap<String, String>,
) -> Vec<(&'a str, &'a str)> {
    let mut deps = Vec::new();
    for imp in &unit.imports {
        let stem = Path::new(&imp.path)
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or(&imp.alias);
        if let Some((k, v)) = ir_hashes
            .get_key_value(&imp.alias)
            .or_else(|| ir_hashes.get_key_value(stem))
        {
            deps.push((k.as_str(), v.as_str()));
        }
    }
    deps.sort();
    deps
}

fn collect_imported_exports(
    unit: &NlSourceUnit,
    exports_by_module: &BTreeMap<String, ModuleExports>,
) -> BTreeMap<String, ModuleExports> {
    let mut out = BTreeMap::new();
    for imp in &unit.imports {
        let stem = Path::new(&imp.path)
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or(&imp.alias);
        if let Some(exp) = exports_by_module
            .get(&imp.alias)
            .or_else(|| exports_by_module.get(stem))
        {
            out.insert(imp.alias.clone(), exp.clone());
        }
    }
    out
}

fn resolve_rel(root: &Path, rel: &str) -> PathBuf {
    let p = Path::new(rel);
    if p.is_absolute() {
        p.to_path_buf()
    } else {
        root.join(p)
    }
}

fn sanitize_dir_name(name: &str) -> String {
    name.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' {
                c.to_ascii_lowercase()
            } else {
                '_'
            }
        })
        .collect()
}
