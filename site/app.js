const STAGES = {
  frontend: {
    title: "crates/nl-frontend",
    desc: "Reads `.nl` files, parses compiler directives (`@module`, `@import`, `@require`), tracks source line spans, confines imports within the project root, detects cyclic dependencies (`E0102`), and builds a topologically ordered `NlModuleGraph`.",
    input: "Input: .nl files + nl.toml",
    output: "Output: NlModuleGraph (SHA-256 content hashes)",
    guarantee: "Invariant: Path-traversal safe & cycle-free"
  },
  cache: {
    title: "crates/nl-cache",
    desc: "Computes content-addressed SHA-256 keys from normalized `.nl` source, IR schema version (`1.0.0`), provider/model, and imported dependency IR hashes. Unchanged modules skip LLM calls and unchanged Rust projects skip redundant Cargo builds.",
    input: "Input: NlSourceUnit + Dep IR Hashes",
    output: "Output: Cached NlModuleIr (.nl-cache/ir/*.json)",
    guarantee: "Invariant: Deterministic cache invalidation"
  },
  llm: {
    title: "crates/nl-llm",
    desc: "Translates natural-language blocks into structured `NlModuleIr` JSON using `temperature = 0.0` and strict JSON mode across OpenAI, Gemini, Ollama, OpenAI-compatible APIs, or the built-in deterministic offline `MockProvider`.",
    input: "Input: ParseRequest + Imported Signatures",
    output: "Output: Candidate NlModuleIr JSON",
    guarantee: "Invariant: Zero raw Rust strings in IR"
  },
  semantic: {
    title: "crates/nl-semantic",
    desc: "Enforces schema version, ASCII non-keyword identifiers, symbol resolution, static type inference/checking, mutability (`E0310`), all-path return checks (`E0320`), and security capability policies (`E0401`). Drives bounded LLM repair on errors.",
    input: "Input: NlModuleIr + ModuleExports + SecurityConfig",
    output: "Output: Validated NlProgramIr + SemanticSummary",
    guarantee: "Invariant: Sound types & capability enforcement"
  },
  codegen: {
    title: "crates/nl-codegen",
    desc: "Canonicalizes IR ordering and deterministically emits a self-contained Cargo project (`Cargo.toml` with isolated `[workspace]`, `src/main.rs`, module files, and embedded `src/nl_runtime.rs`) with `#![forbid(unsafe_code)]`.",
    input: "Input: Validated NlProgramIr",
    output: "Output: Standalone Rust Cargo Project",
    guarantee: "Invariant: Bit-for-bit reproducible Rust output"
  },
  build: {
    title: "crates/nl-build",
    desc: "Runs `cargo build --message-format=json` to produce native executables (`.exe` on Windows, native binaries on Linux). If `rustc` reports any error, `analyze_rustc_json_output` feeds structured diagnostics into a bounded LLM repair loop. `nlc run` executes binaries with cleared/allowlisted env vars and timeouts.",
    input: "Input: Generated Cargo Project",
    output: "Output: Native Binary (dist/<name>.exe)",
    guarantee: "Invariant: Sandboxed execution & bounded repair"
  }
};

const EXAMPLES = {
  hello: {
    badge: "examples/hello.nl",
    nl: `@module main

In main:
Create variable app_name = "NL Compiler".
Create mutable variable counter = 1.
While counter <= 3:
  Print "Step {counter}: Hello from {app_name}!".
  Set counter to counter + 1.
End while`,
    ir: `{
  "schema_version": "1.0.0",
  "module_name": "main",
  "functions": [
    {
      "name": "main",
      "is_public": true,
      "params": [],
      "return_type": { "kind": "unit" },
      "body": [
        { "kind": "let", "data": { "name": "app_name", "mutable": false, "value": { "kind": "literal", "data": { "kind": "string", "value": "NL Compiler" } } } },
        { "kind": "let", "data": { "name": "counter", "mutable": true, "value": { "kind": "literal", "data": { "kind": "int", "value": 1 } } } },
        { "kind": "while", "data": { "condition": { "kind": "binary", "data": { "op": "lte", "left": { "kind": "var", "data": "counter" }, "right": { "kind": "literal", "data": { "kind": "int", "value": 3 } } } }, "body": [ ... ] } }
      ]
    }
  ]
}`,
    rust: `#![forbid(unsafe_code)]
pub mod nl_runtime;
use crate::nl_runtime::*;

fn main() {
    let app_name = "NL Compiler".to_string();
    let mut counter = 1_i64;
    while (counter.clone() <= 3_i64) {
        nl_println(&format!("{}", format!("Step {}: Hello from {}!", counter.clone(), app_name.clone())));
        counter = NlAdd::nl_add(counter.clone(), 1_i64);
    }
}`
  },
  multifile: {
    badge: "examples/multi_file_project",
    nl: `// src/math.nl
@module math
Define a public function factorial taking n as Int returning Int:
  Create mutable variable acc = 1.
  For i from 1 through n:
    Set acc to acc * i.
  End for
  Return acc.
End function

// src/main.nl
@module main
@import "math" as math
@require clock
In main:
  Create variable fact5 = math::factorial(5).
  Print "5! = {fact5}".`,
    ir: `{
  "project_name": "multi_file_demo",
  "entry_module": "main",
  "modules": [
    { "module_name": "math", "functions": [ { "name": "factorial", "is_public": true, "return_type": { "kind": "int" } } ] },
    { "module_name": "main", "imports": [ { "path": "math", "alias": "math" } ], "capabilities": ["clock"], "functions": [ { "name": "main" } ] }
  ]
}`,
    rust: `// src/math.rs
pub fn factorial(n: i64) -> i64 {
    let mut acc = 1_i64;
    for i in (1_i64)..=(n.clone()) {
        acc = (acc.clone() * i.clone());
    }
    return acc.clone();
}

// src/main.rs
#![forbid(unsafe_code)]
pub mod math;
fn main() {
    let fact5 = crate::math::factorial(5_i64);
    nl_println(&format!("{}", format!("5! = {}", fact5.clone())));
}`
  },
  fileproc: {
    badge: "examples/file_processor",
    nl: `@module main
@require fs_read
@require fs_write

Define a struct Report with lines as Int and status as String.

In main:
  Create variable items = ["alpha", "beta", "gamma"].
  Create variable joined = list_join(items, ", ").
  Create variable target_file = "nl_demo_output.txt".
  Write "Items: {joined}" to file target_file.
  If fs_exists(target_file):
    Create variable rep = Report { lines: list_len(items), status: "written" }.
    Print "Report status={rep.status}, items={rep.lines}".`,
    ir: `{
  "module_name": "main",
  "capabilities": ["fs_read", "fs_write"],
  "structs": [
    { "name": "Report", "fields": [ { "name": "lines", "ty": { "kind": "int" } }, { "name": "status", "ty": { "kind": "string" } } ] }
  ],
  "functions": [
    { "name": "main", "capabilities": ["fs_read", "fs_write"], "return_type": { "kind": "unit" }, "body": [ ... ] }
  ]
}`,
    rust: `#![forbid(unsafe_code)]
#[derive(Debug, Clone, PartialEq)]
struct Report {
    lines: i64,
    status: String,
}

fn main() {
    let items = vec!["alpha".to_string(), "beta".to_string(), "gamma".to_string()];
    let joined = nl_list_join(&(items.clone()), &(", ".to_string()));
    let target_file = "nl_demo_output.txt".to_string();
    nl_fs_write_text(&(target_file.clone()), &(format!("Items: {}", joined.clone())));
    if nl_fs_exists(&(target_file.clone())) {
        let rep = Report { lines: nl_list_len(&(items.clone())), status: "written".to_string() };
        nl_println(&format!("{}", format!("Report status={}, items={}", (rep.clone()).status.clone(), (rep.clone()).lines.clone())));
    }
}`
  }
};

function renderStage(key) {
  const s = STAGES[key];
  const box = document.getElementById("stage-detail");
  box.innerHTML = `
    <h3>${s.title}</h3>
    <p>${s.desc}</p>
    <div class="stage-meta">
      <span>${s.input}</span>
      <span>${s.output}</span>
      <span>${s.guarantee}</span>
    </div>
  `;
}

function renderExample(key) {
  const ex = EXAMPLES[key];
  document.getElementById("ex-file-badge").textContent = ex.badge;
  document.getElementById("ex-nl").textContent = ex.nl;
  document.getElementById("ex-ir").textContent = ex.ir;
  document.getElementById("ex-rust").textContent = ex.rust;
}

document.querySelectorAll(".stage").forEach((btn) => {
  btn.addEventListener("click", () => {
    document.querySelectorAll(".stage").forEach((b) => b.classList.remove("active"));
    btn.classList.add("active");
    renderStage(btn.dataset.stage);
  });
});

document.querySelectorAll(".ex-tab").forEach((btn) => {
  btn.addEventListener("click", () => {
    document.querySelectorAll(".ex-tab").forEach((b) => b.classList.remove("active"));
    btn.classList.add("active");
    renderExample(btn.dataset.example);
  });
});

renderStage("frontend");
renderExample("hello");
