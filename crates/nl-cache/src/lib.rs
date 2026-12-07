use nl_ir::{NlModuleIr, IR_SCHEMA_VERSION};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

#[derive(Debug, thiserror::Error)]
pub enum CacheError {
    #[error("cache I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("cache serialization error: {0}")]
    Json(#[from] serde_json::Error),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CachedModuleRecord {
    pub cache_key: String,
    pub module_name: String,
    pub ir_hash: String,
    pub ir: NlModuleIr,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct BuildCacheState {
    pub last_rust_fingerprint: Option<String>,
    pub last_binary_path: Option<String>,
    pub module_ir_hashes: BTreeMap<String, String>,
}

pub struct CompilationCache {
    root: PathBuf,
}

impl CompilationCache {
    pub fn new(cache_dir: impl AsRef<Path>) -> Self {
        Self {
            root: cache_dir.as_ref().to_path_buf(),
        }
    }

    pub fn cache_dir(&self) -> &Path {
        &self.root
    }

    pub fn ensure_dirs(&self) -> Result<(), CacheError> {
        std::fs::create_dir_all(self.root.join("ir"))?;
        Ok(())
    }

    /// Computes a deterministic SHA-256 cache key for a module's parsed IR.
    pub fn compute_module_key(
        content_hash: &str,
        provider: &str,
        model: &str,
        dependency_ir_hashes: &[(&str, &str)],
    ) -> String {
        let mut hasher = Sha256::new();
        hasher.update(IR_SCHEMA_VERSION.as_bytes());
        hasher.update(b"|");
        hasher.update(content_hash.as_bytes());
        hasher.update(b"|");
        hasher.update(provider.as_bytes());
        hasher.update(b"|");
        hasher.update(model.as_bytes());
        for (dep, dep_hash) in dependency_ir_hashes {
            hasher.update(b"|");
            hasher.update(dep.as_bytes());
            hasher.update(b":");
            hasher.update(dep_hash.as_bytes());
        }
        hex::encode(hasher.finalize())
    }

    pub fn compute_ir_hash(ir: &NlModuleIr) -> String {
        let json = ir.to_canonical_json().unwrap_or_default();
        let mut hasher = Sha256::new();
        hasher.update(json.as_bytes());
        hex::encode(hasher.finalize())
    }

    pub fn load_module_ir(&self, cache_key: &str) -> Option<CachedModuleRecord> {
        let path = self.root.join("ir").join(format!("{cache_key}.json"));
        let data = std::fs::read_to_string(path).ok()?;
        let rec: CachedModuleRecord = serde_json::from_str(&data).ok()?;
        if rec.cache_key == cache_key && rec.ir.schema_version == IR_SCHEMA_VERSION {
            Some(rec)
        } else {
            None
        }
    }

    pub fn store_module_ir(
        &self,
        cache_key: &str,
        ir: &NlModuleIr,
    ) -> Result<CachedModuleRecord, CacheError> {
        self.ensure_dirs()?;
        let ir_hash = Self::compute_ir_hash(ir);
        let rec = CachedModuleRecord {
            cache_key: cache_key.to_string(),
            module_name: ir.module_name.clone(),
            ir_hash,
            ir: ir.clone(),
        };
        let path = self.root.join("ir").join(format!("{cache_key}.json"));
        let json = serde_json::to_string_pretty(&rec)?;
        std::fs::write(path, json)?;
        Ok(rec)
    }

    pub fn load_build_state(&self) -> BuildCacheState {
        let path = self.root.join("build_state.json");
        std::fs::read_to_string(path)
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default()
    }

    pub fn store_build_state(&self, state: &BuildCacheState) -> Result<(), CacheError> {
        self.ensure_dirs()?;
        let path = self.root.join("build_state.json");
        let json = serde_json::to_string_pretty(state)?;
        std::fs::write(path, json)?;
        Ok(())
    }

    pub fn count_cached_modules(&self) -> usize {
        let dir = self.root.join("ir");
        std::fs::read_dir(dir)
            .map(|entries| entries.filter_map(Result::ok).count())
            .unwrap_or(0)
    }
}

pub fn fingerprint_files(cargo_toml: &str, files: &BTreeMap<String, String>, release: bool) -> String {
    let mut hasher = Sha256::new();
    hasher.update(if release { b"release".as_slice() } else { b"debug".as_slice() });
    hasher.update(b"|");
    hasher.update(cargo_toml.as_bytes());
    for (path, content) in files {
        hasher.update(b"|");
        hasher.update(path.as_bytes());
        hasher.update(b":");
        hasher.update(content.as_bytes());
    }
    hex::encode(hasher.finalize())
}
