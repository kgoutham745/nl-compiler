# NL Language Specification (`1.0.0`)

NL is a statically typed, capability-secured programming language whose source files (`.nl`) are written in structured natural language and compiled deterministically via a typed JSON Intermediate Representation (`nl-ir`) into native binaries through Rust (`rustc`/`cargo`).

## 1. Source File Directives

| Directive | Purpose | Example |
|---|---|---|
| `@module <name>` | Declares the module name (defaults to file stem) | `@module math` |
| `@import "<path>" as <alias>` | Imports a local `.nl` module or `nl.toml` dependency | `@import "./math.nl" as math` |
| `@require <capability>` | Declares a required security capability | `@require fs_read` |
| `# ...` or `// ...` | Comments (ignored by frontend normalization) | `# Utility module` |

## 2. Type System

NL enforces strict static typing during semantic analysis (`nl-semantic`):

- **Scalars:** `Unit`, `Bool`, `Int` (`i64`), `Float` (`f64`), `String`
- **Collections:** `List<T>` (`Vec<T>`), `Map<K, V>` (`BTreeMap<K, V>` for deterministic iteration)
- **Algebraic / Error Types:** `Option<T>`, `Result<T, E>`
- **User-Defined Types:** `struct` and `enum` (with optional typed payloads)

## 3. Constructs & Determinism

- All `.nl` files are translated into a canonical JSON IR (`IR_SCHEMA_VERSION = "1.0.0"`).
- Arbitrary raw Rust code is **never** permitted in the IR. Every statement and expression belongs to a closed, typed AST (`NlStmt`, `NlExpr`, `NlBuiltin`).
- Identifiers must be valid ASCII and cannot collide with Rust reserved keywords.
- Functions with non-`Unit` return types must return on all control-flow paths.
- Variable bindings are immutable by default (`let` / `Create variable`) unless explicitly declared mutable (`let mut` / `Create mutable variable`).

## 4. Security & Capabilities

Dangerous or host-interacting builtins are gated by capabilities configured in `nl.toml`:

| Capability | Builtins |
|---|---|
| `fs_read` | `fs_read_text`, `fs_exists` |
| `fs_write` | `fs_write_text`, `fs_append_text` |
| `env_read` | `env_get` |
| `process_args` | `args` |
| `clock` | `time_now_unix` |

By default:
- `strict_capabilities = true` rejects any program invoking unpermitted capabilities (`E0401`).
- `forbid_unsafe_rust = true` injects `#![forbid(unsafe_code)]` into every generated Rust crate.
- `sandbox_env = true` clears inherited environment variables when running via `nlc run` except explicitly allowlisted `allow_env_vars`.

## 5. Multi-File Projects (`nl.toml`)

```toml
[package]
name = "my_app"
version = "0.1.0"
entry = "src/main.nl"

[compiler]
release = false
use_cache = true

[llm]
provider = "mock" # or "openai", "gemini", "ollama", "openai_compatible"
model = "gpt-4o-mini"
temperature = 0.0
max_repair_attempts = 3

[security]
allow_capabilities = ["process_args", "clock"]
strict_capabilities = true
forbid_unsafe_rust = true
sandbox_env = true

[dependencies]
math = "src/math.nl"
```
