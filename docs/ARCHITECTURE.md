# NL Compiler Architecture

The NL Compiler (`nlc`) is structured as a modular Cargo workspace with strict separation of concerns:

```
.nl sources + nl.toml
       │
       ▼
  [nl-frontend]     ── Directives (@module, @import, @require), line spans,
       │               cycle detection, topological module graph
       ▼
   [nl-cache]       ── SHA-256 content-addressed IR lookup
       │ (on miss)
       ▼
    [nl-llm]        ── Configurable providers (OpenAI, Gemini, Ollama, Mock)
       │               with temperature=0 & IR schema prompts
       ▼
  [nl-semantic]     ── Schema validation, symbol tables, type checking,
       │               control-flow & capability policy enforcement
       │ (on error: bounded repair loop -> nl-llm)
       ▼
   [nl-codegen]     ── Deterministic Rust emitter + standalone Cargo project
       │               (#![forbid(unsafe_code)], BTreeMap, embedded nl-runtime)
       ▼
   [nl-build]       ── Cargo/rustc compilation + JSON diagnostic repair loop
       │               -> native .exe (Windows) / ELF binary (Linux)
       ▼
  [nl-runtime]      ── Safe, std-only runtime primitives linked into output
```

## Crate Responsibilities

- `crates/nl-ir`: Strongly typed JSON IR schema, canonical sorting, and prompt specification.
- `crates/nl-diagnostics`: Rust-style colored & JSON compiler diagnostics (`E01xx` frontend, `E02xx` symbols, `E03xx` types, `E04xx` security).
- `crates/nl-config`: `nl.toml` manifest, `~/.nl/config.toml` global LLM defaults (`provider`, `model`, `api_key`), `NLC_LLM_API_KEY` / `.env` overrides, and security policies (inline `api_key` in `nl.toml` is ignored).
- `crates/nl-frontend`: `.nl` preprocessor, span tracking, import path confinement, topological dependency graph.
- `crates/nl-llm`: `LlmProvider` trait, HTTP clients for OpenAI, Gemini, Ollama, OpenAI-compatible APIs, and an offline deterministic `MockProvider`.
- `crates/nl-semantic`: Type inference/checking, mutability/return checks, security policy verification, and `rustc` JSON error analyzer.
- `crates/nl-codegen`: Deterministic Rust generator emitting standalone, dependency-free Cargo projects.
- `crates/nl-runtime`: Safe std-only runtime (`nl_print`, `nl_fs_*`, `nl_list_*`, `nl_map_*`, `NlAdd`, `NlIndex`).
- `crates/nl-cache`: SHA-256 content-addressed IR cache and build fingerprinting for incremental builds.
- `crates/nl-build`: Pipeline orchestrator, bounded LLM repair loop, Cargo runner, and sandboxed binary executor.
- `crates/nl-cli`: `nlc` CLI exposing `new`, `init`, `build`, `run`, `check`, `transpile`, `inspect`, `clean`, `llm-setup`, `llm-test`, `version`, and `update`, plus first-run interactive setup when `~/.nl/config.toml` is absent.
