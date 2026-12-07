use nl_config::NlManifest;
use nl_diagnostics::{Diagnostic, DiagnosticBag};
use nl_ir::{Capability, NlImport, SourceSpan};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

#[derive(Debug, thiserror::Error)]
pub enum FrontendError {
    #[error("failed to read source `{path}`: {source}")]
    Io {
        path: String,
        source: std::io::Error,
    },
    #[error("frontend diagnostics reported errors")]
    Diagnostics(DiagnosticBag),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SourceBlock {
    pub index: usize,
    pub text: String,
    pub span: SourceSpan,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NlSourceUnit {
    pub module_name: String,
    pub file_path: PathBuf,
    pub display_path: String,
    pub raw_source: String,
    pub normalized_source: String,
    pub content_hash: String,
    pub imports: Vec<NlImport>,
    pub declared_capabilities: Vec<Capability>,
    pub blocks: Vec<SourceBlock>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NlModuleGraph {
    pub project_name: String,
    pub project_root: PathBuf,
    pub entry_module: String,
    /// Topologically ordered modules: dependencies appear before dependents.
    pub modules: Vec<NlSourceUnit>,
    pub dependency_edges: BTreeMap<String, Vec<String>>,
}

/// Parses a single `.nl` source file into an `NlSourceUnit` with directives and line spans.
pub fn parse_source_unit(
    file_path: &Path,
    project_root: &Path,
    default_module_name: Option<&str>,
) -> Result<NlSourceUnit, FrontendError> {
    let raw_source = std::fs::read_to_string(file_path).map_err(|source| FrontendError::Io {
        path: file_path.display().to_string(),
        source,
    })?;

    let display_path = file_path
        .strip_prefix(project_root)
        .unwrap_or(file_path)
        .to_string_lossy()
        .replace('\\', "/");

    let stem = file_path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("module")
        .to_string();
    let mut module_name = sanitize_module_name(default_module_name.unwrap_or(&stem));
    let mut imports = Vec::new();
    let mut declared_capabilities = Vec::new();
    let mut blocks = Vec::new();
    let mut body_lines = Vec::new();

    let mut block_lines: Vec<String> = Vec::new();
    let mut block_start_line: Option<usize> = None;
    let mut block_end_line: usize = 0;

    let mut diags = DiagnosticBag::new();

    for (idx, raw_line) in raw_source.lines().enumerate() {
        let line_no = idx + 1;
        let trimmed = raw_line.trim();

        // Comments (# or //) are ignored for normalized content but terminate current block if blank.
        if trimmed.starts_with("//") || trimmed.starts_with('#') {
            continue;
        }

        if trimmed.is_empty() {
            if let Some(start) = block_start_line.take() {
                blocks.push(SourceBlock {
                    index: blocks.len(),
                    text: block_lines.join("\n"),
                    span: SourceSpan {
                        file: display_path.clone(),
                        start_line: start,
                        end_line: block_end_line,
                    },
                });
                block_lines.clear();
            }
            continue;
        }

        if let Some(rest) = trimmed.strip_prefix('@') {
            if let Some(name) = rest.strip_prefix("module ") {
                let candidate = name.trim().trim_matches('"');
                if candidate.is_empty() {
                    diags.push(
                        Diagnostic::error("E0101", "empty `@module` directive")
                            .with_span(SourceSpan {
                                file: display_path.clone(),
                                start_line: line_no,
                                end_line: line_no,
                            }),
                    );
                } else {
                    module_name = sanitize_module_name(candidate);
                }
                body_lines.push(trimmed.to_string());
                continue;
            } else if let Some(import_expr) = rest.strip_prefix("import ") {
                match parse_import_directive(import_expr) {
                    Ok(imp) => {
                        imports.push(imp);
                        body_lines.push(trimmed.to_string());
                    }
                    Err(msg) => {
                        diags.push(
                            Diagnostic::error("E0103", msg).with_span(SourceSpan {
                                file: display_path.clone(),
                                start_line: line_no,
                                end_line: line_no,
                            }),
                        );
                    }
                }
                continue;
            } else if let Some(cap_expr) = rest.strip_prefix("require ") {
                match parse_capability(cap_expr.trim()) {
                    Some(cap) => {
                        if !declared_capabilities.contains(&cap) {
                            declared_capabilities.push(cap);
                        }
                        body_lines.push(trimmed.to_string());
                    }
                    None => {
                        diags.push(
                            Diagnostic::error(
                                "E0104",
                                format!("unknown capability `{}` in `@require`", cap_expr.trim()),
                            )
                            .with_span(SourceSpan {
                                file: display_path.clone(),
                                start_line: line_no,
                                end_line: line_no,
                            })
                            .with_hint(
                                "valid capabilities: fs_read, fs_write, env_read, process_args, clock",
                            ),
                        );
                    }
                }
                continue;
            }
        }

        if block_start_line.is_none() {
            block_start_line = Some(line_no);
        }
        block_end_line = line_no;
        block_lines.push(trimmed.to_string());
        body_lines.push(trimmed.to_string());
    }

    if let Some(start) = block_start_line.take() {
        blocks.push(SourceBlock {
            index: blocks.len(),
            text: block_lines.join("\n"),
            span: SourceSpan {
                file: display_path.clone(),
                start_line: start,
                end_line: block_end_line,
            },
        });
    }

    if diags.has_errors() {
        return Err(FrontendError::Diagnostics(diags));
    }

    let normalized_source = body_lines.join("\n");
    let content_hash = sha256_hex(normalized_source.as_bytes());
    declared_capabilities.sort();
    declared_capabilities.dedup();

    Ok(NlSourceUnit {
        module_name,
        file_path: file_path.to_path_buf(),
        display_path,
        raw_source,
        normalized_source,
        content_hash,
        imports,
        declared_capabilities,
        blocks,
    })
}

/// Resolves an entire multi-file NL project starting from the entry file and `nl.toml` dependencies.
pub fn resolve_project(
    manifest: &NlManifest,
    project_root: &Path,
    entry_file: &Path,
) -> Result<NlModuleGraph, FrontendError> {
    let mut diags = DiagnosticBag::new();
    let canonical_root = project_root
        .canonicalize()
        .unwrap_or_else(|_| project_root.to_path_buf());

    if !entry_file.exists() {
        diags.push(
            Diagnostic::error(
                "E0100",
                format!("entry source file `{}` does not exist", entry_file.display()),
            )
            .with_hint("check `[package].entry` in `nl.toml` or pass a valid `.nl` file path"),
        );
        return Err(FrontendError::Diagnostics(diags));
    }

    let mut units_by_path: BTreeMap<PathBuf, NlSourceUnit> = BTreeMap::new();
    let mut path_to_module: BTreeMap<PathBuf, String> = BTreeMap::new();
    let mut edges: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut visiting: BTreeSet<PathBuf> = BTreeSet::new();
    let mut visited: BTreeSet<PathBuf> = BTreeSet::new();
    let mut topo_order: Vec<NlSourceUnit> = Vec::new();

    #[allow(clippy::too_many_arguments)]
    fn dfs(
        file_path: &Path,
        default_name: Option<&str>,
        project_root: &Path,
        canonical_root: &Path,
        manifest: &NlManifest,
        visiting: &mut BTreeSet<PathBuf>,
        visited: &mut BTreeSet<PathBuf>,
        units_by_path: &mut BTreeMap<PathBuf, NlSourceUnit>,
        path_to_module: &mut BTreeMap<PathBuf, String>,
        edges: &mut BTreeMap<String, Vec<String>>,
        topo_order: &mut Vec<NlSourceUnit>,
        diags: &mut DiagnosticBag,
    ) -> Option<String> {
        let canonical = match file_path.canonicalize() {
            Ok(p) => p,
            Err(e) => {
                diags.push(Diagnostic::error(
                    "E0105",
                    format!("cannot resolve module `{}`: {e}", file_path.display()),
                ));
                return None;
            }
        };

        // Security check: keep module resolution confined within project_root.
        if !canonical.starts_with(canonical_root) {
            diags.push(
                Diagnostic::error(
                    "E0106",
                    format!(
                        "security policy violation: import `{}` escapes project root `{}`",
                        canonical.display(),
                        canonical_root.display()
                    ),
                )
                .with_hint("place shared modules inside the project directory or configure local dependencies"),
            );
            return None;
        }

        if visited.contains(&canonical) {
            return path_to_module.get(&canonical).cloned();
        }
        if visiting.contains(&canonical) {
            diags.push(Diagnostic::error(
                "E0102",
                format!("circular module import involving `{}`", canonical.display()),
            ));
            return None;
        }

        visiting.insert(canonical.clone());

        let mut unit = match parse_source_unit(&canonical, canonical_root, default_name) {
            Ok(u) => u,
            Err(FrontendError::Diagnostics(d)) => {
                diags.extend(d);
                visiting.remove(&canonical);
                return None;
            }
            Err(e) => {
                diags.push(Diagnostic::error("E0105", e.to_string()));
                visiting.remove(&canonical);
                return None;
            }
        };

        // Also allow resolving `@import "dep_name"` from `[dependencies]` in `nl.toml`.
        let parent_dir = canonical.parent().unwrap_or(project_root);
        let mut dep_names = Vec::new();
        for imp in &mut unit.imports {
            let target_path = if let Some(dep_spec) = manifest.dependencies.get(&imp.path) {
                if let Some(local) = dep_spec.local_path() {
                    project_root.join(local)
                } else {
                    diags.push(Diagnostic::error(
                        "E0107",
                        format!("dependency `{}` has no local path configured", imp.path),
                    ));
                    continue;
                }
            } else {
                parent_dir.join(&imp.path)
            };

            if let Some(dep_mod) = dfs(
                &target_path,
                Some(&imp.alias),
                project_root,
                canonical_root,
                manifest,
                visiting,
                visited,
                units_by_path,
                path_to_module,
                edges,
                topo_order,
                diags,
            ) {
                dep_names.push(dep_mod);
            }
        }

        visiting.remove(&canonical);
        visited.insert(canonical.clone());

        // Ensure unique module name across project.
        let mod_name = unit.module_name.clone();
        edges.insert(mod_name.clone(), dep_names);
        path_to_module.insert(canonical.clone(), mod_name.clone());
        units_by_path.insert(canonical, unit.clone());
        topo_order.push(unit);
        Some(mod_name)
    }

    let entry_mod = dfs(
        entry_file,
        Some("main"),
        project_root,
        &canonical_root,
        manifest,
        &mut visiting,
        &mut visited,
        &mut units_by_path,
        &mut path_to_module,
        &mut edges,
        &mut topo_order,
        &mut diags,
    );

    if diags.has_errors() {
        return Err(FrontendError::Diagnostics(diags));
    }

    Ok(NlModuleGraph {
        project_name: manifest.package.name.clone(),
        project_root: canonical_root,
        entry_module: entry_mod.unwrap_or_else(|| "main".to_string()),
        modules: topo_order,
        dependency_edges: edges,
    })
}

fn parse_import_directive(expr: &str) -> Result<NlImport, String> {
    // Expected: `"./math.nl" as math` or `./math.nl as math`
    let trimmed = expr.trim();
    let (path_part, alias_part) = if let Some((left, right)) = trimmed.split_once(" as ") {
        (left.trim(), Some(right.trim()))
    } else {
        (trimmed, None)
    };

    let path = path_part.trim_matches('"').trim_matches('\'').to_string();
    if path.is_empty() {
        return Err("empty import path in `@import` directive".to_string());
    }

    let alias = match alias_part {
        Some(a) if !a.is_empty() => sanitize_module_name(a),
        _ => {
            let stem = Path::new(&path)
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("mod");
            sanitize_module_name(stem)
        }
    };

    Ok(NlImport { path, alias })
}

fn parse_capability(s: &str) -> Option<Capability> {
    match s.to_ascii_lowercase().as_str() {
        "fs_read" => Some(Capability::FsRead),
        "fs_write" => Some(Capability::FsWrite),
        "env_read" => Some(Capability::EnvRead),
        "process_args" => Some(Capability::ProcessArgs),
        "clock" => Some(Capability::Clock),
        _ => None,
    }
}

pub fn sanitize_module_name(raw: &str) -> String {
    let mut out = String::new();
    for ch in raw.chars() {
        if ch.is_ascii_alphanumeric() || ch == '_' {
            out.push(ch.to_ascii_lowercase());
        } else if ch == '-' || ch == ' ' {
            out.push('_');
        }
    }
    if out.is_empty() || out.chars().next().is_some_and(|c| c.is_ascii_digit()) {
        format!("mod_{out}")
    } else {
        out
    }
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    hex::encode(hasher.finalize())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_directives_and_blocks() {
        let dir = std::env::temp_dir().join("nl_frontend_test_1");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("app.nl");
        std::fs::write(
            &file,
            r#"
# Comment line
@module main
@import "./math.nl" as math
@require process_args

Define a function greet that takes name as String and prints "Hello, {name}".

In main:
Print "Starting app".
"#,
        )
        .unwrap();

        let unit = parse_source_unit(&file, &dir, None).unwrap();
        assert_eq!(unit.module_name, "main");
        assert_eq!(unit.imports.len(), 1);
        assert_eq!(unit.imports[0].path, "./math.nl");
        assert_eq!(unit.imports[0].alias, "math");
        assert_eq!(unit.declared_capabilities, vec![Capability::ProcessArgs]);
        assert_eq!(unit.blocks.len(), 2);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
