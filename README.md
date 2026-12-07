# NL Compiler (`nlc`)

A **Natural Language Programming Language Compiler** written in Rust. `nlc` compiles `.nl` natural-language source files into a strongly typed JSON Intermediate Representation (IR), validates types and security capabilities, deterministically emits safe Rust (`#![forbid(unsafe_code)]`), and builds native executables (`.exe` on Windows, native binaries on Linux) via Cargo/rustc.

## Features

- **Configurable LLM Providers**: `openai`, `gemini`, `ollama`, `openai_compatible`, and a built-in deterministic offline `mock` provider for reproducible builds and CI.
- **Strongly Typed JSON IR (`nl-ir`)**: Closed AST with schema versioning, canonical ordering, and zero raw-Rust injection.
- **Semantic Analysis & Diagnostics (`nl-semantic`, `nl-diagnostics`)**: Type checking, mutability checks, return-path verification, cycle detection, and security capability enforcement.
- **Bounded LLM-Assisted Error Repair**: Automatically analyzes semantic diagnostics and `rustc --message-format=json` errors and performs bounded repair retries (`max_repair_attempts`).
- **Multi-File Projects & Dependency Management**: `nl.toml` manifest + `@import` module graph with topological compilation.
- **Incremental Caching (`nl-cache`)**: SHA-256 content-addressed IR caching and file-fingerprint Cargo incremental builds.
- **Secure Build & Execution**: `#![forbid(unsafe_code)]`, import path confinement, capability gating, and environment-sandboxed `nlc run`.

## Quick Start

Build the compiler:
```bash
cargo build --release -p nl-cli
```

Run the single-file example:
```bash
cargo run -p nl-cli -- run examples/hello.nl
```

Build and run the multi-file project example:
```bash
cargo run -p nl-cli -- build examples/multi_file_project
cargo run -p nl-cli -- run examples/multi_file_project
```

Inspect IR and generated Rust:
```bash
cargo run -p nl-cli -- inspect examples/hello.nl --ir
cargo run -p nl-cli -- inspect examples/hello.nl --rust
cargo run -p nl-cli -- inspect examples/multi_file_project --graph
```

Transpile to a standalone Rust Cargo project:
```bash
cargo run -p nl-cli -- transpile examples/multi_file_project --out ./transpiled_out
```

Check without producing a binary:
```bash
cargo run -p nl-cli -- check examples/hello.nl --json
```

## Using Real LLM Providers

Configure via `nl.toml`, CLI flags (`--provider`, `--model`), or environment variables:

- **OpenAI**: `NL_LLM_PROVIDER=openai OPENAI_API_KEY=... nlc build examples/hello.nl`
- **Gemini**: `NL_LLM_PROVIDER=gemini GEMINI_API_KEY=... nlc build examples/hello.nl`
- **Ollama**: `NL_LLM_PROVIDER=ollama NL_LLM_MODEL=qwen2.5-coder:7b nlc build examples/hello.nl`

See [docs/LANGUAGE_SPEC.md](docs/LANGUAGE_SPEC.md) and [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) for full details.

## How to Contribute

Contributions are welcome—whether you are adding language constructs, new LLM provider backends, semantic checks, runtime builtins, or documentation.

### 1. Set Up Your Development Environment

1. Install the latest stable Rust toolchain (`rustc` + `cargo`) via [rustup](https://rustup.rs/).
2. Fork the repository on GitHub and clone your fork:
   ```bash
   git clone https://github.com/<your-username>/nl-lang-rust.git
   cd nl-lang-rust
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
- `nl-semantic` — Type checker, control-flow/mutability/capability checks, and `rustc` JSON diagnostic analyzer
- `nl-codegen` — Deterministic `#![forbid(unsafe_code)]` Rust code generator
- `nl-runtime` — Safe `std`-only runtime embedded into generated executables
- `nl-cache` — SHA-256 content-addressed IR cache and incremental build fingerprints
- `nl-build` — Build pipeline, bounded repair loop, and sandboxed binary execution
- `nl-cli` — `nlc` CLI (`build`, `run`, `check`, `transpile`, `inspect`)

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
