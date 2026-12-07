# NL Compiler (`nlc`)

A **Natural Language Programming Language Compiler** written in Rust. `nlc` compiles `.nl` natural-language source files into a strongly typed JSON Intermediate Representation (`nl-ir`), validates types and security capabilities, deterministically emits safe Rust (`#![forbid(unsafe_code)]`), and builds native executables (`.exe` on Windows, native binaries on Linux) via Cargo/rustc.

**Website & Docs:** https://kgoutham745.github.io/nl-compiler/

## Features

- **Pure Braced Natural Language Syntax**: Write classes, interfaces, enums, functions, and entry points using `{ ... }` blocks and `returns <Type>` (`returns <Type> or error` for fallible operations), mixing high-level intent descriptions with explicit steps.
- **OOP & Design Patterns**: Encapsulation (`public`/`private` fields enforced across modules), inheritance (`extends`), interface polymorphism, Strategy, Builder, State, Observer, Factory, and Facade patterns.
- **Configurable LLM Providers**: `gemini`, `openai`, `ollama`, `openai_compatible`, plus a built-in deterministic offline `mock` provider.
- **Strongly Typed JSON IR (`nl-ir`)**: Closed AST with schema versioning (`1.0.0`), canonical ordering, and zero raw-Rust injection.
- **Semantic Analysis & Diagnostics (`nl-semantic`, `nl-diagnostics`)**: Type checking, mutability checks, return-path verification, cycle detection, and security capability enforcement.
- **Bounded LLM-Assisted Error Repair**: Automatically repairs JSON schema issues, semantic errors, and `rustc --message-format=json` errors within `max_repair_attempts`.
- **Multi-File Projects & Incremental Caching (`nl-cache`)**: `nl.toml` manifest + `@import` module graph, SHA-256 content-addressed IR caching, and file-fingerprint Cargo incremental builds.
- **Live Build Progress & Sandboxed Execution**: Real-time `Resolving` / `Parsing` / `Cached` / `Repairing` / `Validated` / `Compiling` / `Running` status, `#![forbid(unsafe_code)]`, and environment-sandboxed `nlc run`.

## Installation

### Option 1: Download Prebuilt Binaries

Download from [GitHub Releases](https://github.com/kgoutham745/nl-compiler/releases/latest):
- **Windows (`x86_64`)**: `nlc.exe`
- **Linux (`x86_64`)**: `nlc-linux-x86_64`

### Option 2: Install from Source with Cargo

```bash
cargo install --git https://github.com/kgoutham745/nl-compiler.git nl-cli
# Or from a local clone:
cargo install --path crates/nl-cli --locked
```

## Quick Start

On a fresh install, running any `nlc` command interactively prompts once for your default LLM **provider**, **model**, and **API key** (saved to `~/.nl/config.toml`), or you can configure/change it anytime with `nlc llm-setup` and verify it with `nlc llm-test`:

```bash
# Configure or change provider, model, and API key (~/.nl/config.toml)
nlc llm-setup

# Verify your LLM provider, model, and API key connectivity
nlc llm-test
```

Create a new project (or initialize an existing directory):
```bash
nlc new my_app
cd my_app
# Or initialize the current directory:
# nlc init
```

Build and run the multi-file OOP example project (`examples/ecommerce_system`):
```bash
nlc build examples/ecommerce_system
nlc run examples/ecommerce_system
```

Inspect IR, generated Rust, and module dependency graph:
```bash
nlc inspect examples/ecommerce_system --ir
nlc inspect examples/ecommerce_system --rust
nlc inspect examples/ecommerce_system --graph
```

Transpile to a standalone Rust Cargo project, check semantics, or clean artifacts:
```bash
nlc transpile examples/ecommerce_system --out ./transpiled_out
nlc check examples/ecommerce_system --json
nlc clean examples/ecommerce_system
```

Check version or self-update `nlc` from GitHub Releases:
```bash
nlc version --check
nlc update
```

## Configuring LLM Providers & API Keys

Global defaults (provider, model, and saved API key) live in `~/.nl/config.toml` and are managed via `nlc llm-setup`. Project `nl.toml` files can override `provider` / `model` without storing inline secrets (`[llm].api_key` is intentionally disallowed in `nl.toml`).

You can also supply your API key at runtime via `NLC_LLM_API_KEY` (or a `.env` file) or override settings with environment variables / CLI flags (`--provider`, `--model`):

```toml
# Project nl.toml
[llm]
provider = "gemini" # mock, openai, gemini, ollama, openai_compatible
model = "gemini-2.5-flash"
api_key_env = "NLC_LLM_API_KEY"
temperature = 0.0
max_repair_attempts = 3
```

- **Interactive setup & check**: `nlc llm-setup` then `nlc llm-test`
- **Gemini**: `NLC_LLM_PROVIDER=gemini NLC_LLM_API_KEY=... nlc build examples/ecommerce_system`
- **OpenAI**: `NLC_LLM_PROVIDER=openai NLC_LLM_API_KEY=... nlc build examples/ecommerce_system`
- **Ollama**: `NLC_LLM_PROVIDER=ollama NLC_LLM_MODEL=qwen2.5-coder:7b nlc build examples/ecommerce_system`

See [docs/LANGUAGE_SPEC.md](docs/LANGUAGE_SPEC.md) and [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) for full details.

## How to Contribute

Contributions are welcome—whether you are adding language constructs, new LLM provider backends, semantic checks, runtime builtins, or documentation.

### 1. Set Up Your Development Environment

1. Install the latest stable Rust toolchain (`rustc` + `cargo`) via [rustup](https://rustup.rs/).
2. Fork the repository on GitHub and clone your fork:
   ```bash
   git clone https://github.com/<your-username>/nl-compiler.git
   cd nl-compiler
   ```
3. Verify the workspace builds and all tests pass offline (using the built-in `mock` provider):
   ```bash
   cargo test --workspace
   ```

### 2. Project Structure

Each compiler stage lives in an independent crate under `crates/`:

- `nl-ir` — Strongly typed JSON Intermediate Representation (`NlModuleIr`, `NlStmt`, `NlExpr`, `NlBuiltin`)
- `nl-frontend` — `.nl` directive parser, span tracking, and topological module resolver
- `nl-llm` — `LlmProvider` trait, HTTP backends (`openai`, `gemini`, `ollama`), and deterministic `MockProvider`
- `nl-semantic` — Type checker, control-flow/mutability/encapsulation/capability checks, and `rustc` JSON diagnostic analyzer
- `nl-codegen` — Deterministic `#![forbid(unsafe_code)]` Rust code generator
- `nl-runtime` — Safe `std`-only runtime embedded into generated executables
- `nl-cache` — SHA-256 content-addressed IR cache and incremental build fingerprints
- `nl-build` — Build pipeline, live status reporter, bounded repair loop, and sandboxed binary execution
- `nl-cli` — `nlc` CLI (`new`, `init`, `build`, `run`, `check`, `transpile`, `inspect`, `clean`, `version`, `update`)

### 3. Making Changes

1. Create a feature branch from `main`:
   ```bash
   git checkout -b feat/your-feature-name
   ```
2. Keep compiler behavior **deterministic**: avoid emitting raw Rust strings in `nl-ir`, preserve canonical sorting in `nl-ir` / `nl-codegen`, and enforce capability checks in `nl-semantic`.
3. Add unit tests in the relevant crate and end-to-end tests in `crates/nl-build/tests/integration_test.rs`.
4. Format, lint, and test before opening a pull request:
   ```bash
   cargo fmt --all -- --check
   cargo clippy --workspace --all-targets
   cargo test --workspace
   ```
5. **Never commit API keys or local secrets** (`.env`, `~/.nl/config.toml`, etc.). Always test CI-facing code paths with the `mock` provider.

### 4. Submitting a Pull Request

Open a pull request against `main` with a clear summary of the change, motivation, and test output.

## License

This project is licensed under the [MIT License](LICENSE).
