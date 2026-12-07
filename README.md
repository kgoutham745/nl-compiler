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
