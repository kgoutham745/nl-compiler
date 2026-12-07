# NL Language Specification (`1.0.0`)

NL is a statically typed, capability-secured programming language whose source files (`.nl`) are written in structured natural language and compiled deterministically via a typed JSON Intermediate Representation (`nl-ir`) into native binaries through Rust (`rustc`/`cargo`).

## 1. Source File Directives

| Directive | Purpose | Example |
|---|---|---|
| `@module <name>` | Declares the module name (defaults to file stem) | `@module math` |
| `@import "<path>" as <alias>` | Imports a local `.nl` module or `nl.toml` dependency | `@import "./math.nl" as math` |
| `@require <capability>` | Declares a required security capability | `@require fs_read` |
| `# ...` or `// ...` | Comments (ignored by frontend normalization) | `# Utility module` |

## 2. Writing `.nl` Programs (Pure Braced Syntax)

> **Syntax Rule:** Use `{ ... }` braces for all blocks (`class`, `interface`, `enum`, `function`, and class methods), `returns <Type>` for return types (and `returns <Type> or error` for fallible operations like `build() returns Order or error`), bare `<visibility> <name>: <Type>` lines for class fields (no `field` keyword or field descriptions), and bare `<name>(<params>) returns <Type> { ... }` blocks for class methods (no `method` keyword).

NL supports mixing three levels of abstraction inside the same `.nl` file:

1. **Free-Form Prose**: Unstructured natural-language sentences describing program goals (translated by configured LLM providers such as Gemini, OpenAI, or Ollama):
   ```nl
   Write a factorial function taking integer n and returning n!, then print factorial of 6 in main.
   ```
2. **Function & Entry-Point Intent Specifications**:
   ```nl
   function factorial(n) returns Int { takes n as integer input and returns factorial of n }

   function main() {
     Use the Product class to create a new product, pass it to Order,
     and send a confirmation notification via EventBus.
   }
   ```
3. **Class & Interface Blueprints (OOP + Design Patterns)**:
   ```nl
   public class Product {
     public sku: String
     private wholesale_cost: Float

     create_product(sku: String, cost: Float) returns Product {
       Creates and returns a Product.
     }

     apply_discount(percent: Float) returns Product {
       Reduce price by percent using price * (1.0 - percent / 100.0),
       clamp to at least 0.0, and return the updated Product.
     }
   }

   public interface PricingStrategy {
     implementations: StandardPricing, PercentageDiscount
     calculate_price(raw_total: Float) returns Float {
       Applies the active pricing strategy to raw_total.
     }
   }
   ```
   Supported OOP & design patterns lowered into deterministic, safe Rust:
   - **Encapsulation** (`public`/`private` fields and helpers enforced by `E0357`)
   - **Inheritance / Specialization** (`extends Base` via embedded `base: Base` struct composition)
   - **Interfaces & Polymorphism** (enum dispatch wrappers + exhaustive `match`)
   - **Creational, Structural, and Behavioral Patterns** (Builder, Factory, Prototype, Singleton Context, Adapter, Decorator, Composite, Facade, Proxy, Strategy, State, Observer, Command, Template Method, Chain of Responsibility, Visitor, Iterator, Memento)
4. **Explicit Definitions**: Step-by-step control flow, structs, enums, and expressions.

## 3. Type System

NL enforces strict static typing during semantic analysis (`nl-semantic`):

- **Scalars:** `Unit`, `Bool`, `Int` (`i64`), `Float` (`f64`), `String`
- **Collections:** `List<T>` (`Vec<T>`), `Map<K, V>` (`BTreeMap<K, V>` for deterministic iteration)
- **Optional / Fallible Types:** `Option<T>` (or `optional T`), `T or error` (lowered safely to `Result<T, String>`)
- **User-Defined Types:** `struct` and `enum` (with optional typed payloads)

## 4. Constructs & Determinism

- All `.nl` files are translated into a canonical JSON IR (`IR_SCHEMA_VERSION = "1.0.0"`).
- Arbitrary raw Rust code is **never** permitted in the IR. Every statement and expression belongs to a closed, typed AST (`NlStmt`, `NlExpr`, `NlBuiltin`).
- Identifiers must be valid ASCII and cannot collide with Rust reserved keywords.
- Functions with non-`Unit` return types must return on all control-flow paths.
- Variable bindings are immutable by default (`let` / `Create variable`) unless explicitly declared mutable (`let mut` / `Create mutable variable`).

## 5. Security & Capabilities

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

## 6. Multi-File Projects (`nl.toml`)

```toml
[package]
name = "my_app"
version = "0.1.0"
entry = "src/main.nl"

[compiler]
release = false
use_cache = true

[llm]
provider = "gemini" # or "openai", "ollama", "openai_compatible", "mock"
model = "gemini-2.5-flash"
api_key_env = "NLC_LLM_API_KEY"
temperature = 0.0
max_repair_attempts = 3

> **API Key Management:** Project `nl.toml` files do not override `api_key`. Run `nlc llm-setup` (or set `NLC_LLM_API_KEY` in your shell / `.env`) to configure your credentials globally in `~/.nl/config.toml`, and `nlc llm-test` to verify connectivity.

[security]
allow_capabilities = ["process_args", "clock"]
strict_capabilities = true
forbid_unsafe_rust = true
sandbox_env = true

[dependencies]
math = "src/math.nl"
```
