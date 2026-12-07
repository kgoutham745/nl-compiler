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
    desc: "Translates pure braced `.nl` blueprints and prose into structured `NlModuleIr` JSON using `temperature = 0.0` and strict JSON mode across Gemini, OpenAI, Ollama, OpenAI-compatible APIs, or the built-in deterministic `MockProvider`.",
    input: "Input: ParseRequest + Imported Signatures",
    output: "Output: Candidate NlModuleIr JSON",
    guarantee: "Invariant: Zero raw Rust strings in IR"
  },
  semantic: {
    title: "crates/nl-semantic",
    desc: "Enforces schema version, ASCII non-keyword identifiers, symbol resolution, static type inference/checking, mutability (`E0310`), cross-module private field encapsulation (`E0357`), all-path return checks (`E0320`), and capability policies (`E0401`).",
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
    desc: "Streams live build progress and runs `cargo build --message-format=json` to produce native executables (`.exe` on Windows, native ELF binaries on Linux). JSON/semantic/`rustc` errors trigger bounded LLM repair loops.",
    input: "Input: Generated Cargo Project",
    output: "Output: Native Binary (dist/<name>.exe)",
    guarantee: "Invariant: Sandboxed execution & bounded repair"
  }
};

const EXAMPLES = {
  product: {
    badge: "examples/ecommerce_system/src/product.nl",
    nl: `@module product

public class Product {
  public sku: String
  public name: String
  public price: Float
  public stock: Int
  private wholesale_cost: Float

  create_product(sku: String, name: String, price: Float, stock: Int) returns Product {
    Creates a Product with wholesale_cost initialized to price * 0.6.
  }

  apply_discount(percent: Float) returns Product {
    Returns updated Product whose price is price * (1.0 - percent / 100.0), clamped to at least 0.0.
  }

  describe() returns String {
    Returns formatted string "<sku>: <name> ($<price>, stock=<stock>)".
  }
}

public class DigitalProduct extends Product {
  public base: Product
  public download_url: String

  create_digital_product(sku: String, name: String, price: Float, download_url: String) returns DigitalProduct {
    Creates a DigitalProduct wrapping a base Product with stock 999.
  }
}`,
    ir: `{
  "schema_version": "1.0.0",
  "module_name": "product",
  "structs": [
    {
      "name": "Product",
      "is_public": true,
      "fields": [
        { "name": "sku", "ty": { "kind": "string" }, "is_public": true },
        { "name": "price", "ty": { "kind": "float" }, "is_public": true },
        { "name": "wholesale_cost", "ty": { "kind": "float" }, "is_public": false }
      ]
    },
    {
      "name": "DigitalProduct",
      "is_public": true,
      "fields": [
        { "name": "base", "ty": { "kind": "named", "value": "Product" }, "is_public": true },
        { "name": "download_url", "ty": { "kind": "string" }, "is_public": true }
      ]
    }
  ],
  "functions": [ ... ]
}`,
    rust: `#[derive(Debug, Clone, PartialEq)]
pub struct Product {
    pub sku: String,
    pub name: String,
    pub price: f64,
    pub stock: i64,
    wholesale_cost: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct DigitalProduct {
    pub base: Product,
    pub download_url: String,
}

pub fn apply_discount(p: Product, percent: f64) -> Product {
    let mut new_price = p.price.clone() * (1.0_f64 - (percent.clone() / 100.0_f64));
    if new_price < 0.0_f64 { new_price = 0.0_f64; }
    Product { price: new_price, ..p }
}`
  },
  pricing: {
    badge: "examples/ecommerce_system/src/pricing.nl",
    nl: `@module pricing

public class StandardPricing {
  public label: String
}

public class PercentageDiscount {
  public percent: Float
}

public class ThresholdDiscount {
  public min_total: Float
  public flat_off: Float
}

public interface PricingStrategy {
  implementations: StandardPricing, PercentageDiscount, ThresholdDiscount

  calculate_price(raw_total: Float) returns Float {
    If StandardPricing, return raw_total.
    If PercentageDiscount, return raw_total * (1.0 - percent / 100.0) clamped to >= 0.0.
    If ThresholdDiscount, subtract flat_off when raw_total >= min_total (clamped to >= 0.0), otherwise return raw_total.
  }

  strategy_name() returns String {
    Returns readable name of the active pricing strategy.
  }
}`,
    ir: `{
  "schema_version": "1.0.0",
  "module_name": "pricing",
  "structs": [
    { "name": "StandardPricing", "is_public": true, "fields": [ ... ] },
    { "name": "PercentageDiscount", "is_public": true, "fields": [ ... ] },
    { "name": "ThresholdDiscount", "is_public": true, "fields": [ ... ] }
  ],
  "enums": [
    {
      "name": "PricingStrategy",
      "is_public": true,
      "variants": [
        { "name": "StandardPricing", "payload": { "kind": "named", "value": "StandardPricing" } },
        { "name": "PercentageDiscount", "payload": { "kind": "named", "value": "PercentageDiscount" } },
        { "name": "ThresholdDiscount", "payload": { "kind": "named", "value": "ThresholdDiscount" } }
      ]
    }
  ],
  "functions": [ ... ]
}`,
    rust: `#[derive(Debug, Clone, PartialEq)]
pub enum PricingStrategy {
    StandardPricing(StandardPricing),
    PercentageDiscount(PercentageDiscount),
    ThresholdDiscount(ThresholdDiscount),
}

pub fn calculate_price(strategy: PricingStrategy, raw_total: f64) -> f64 {
    match strategy {
        PricingStrategy::StandardPricing(_s) => return raw_total,
        PricingStrategy::PercentageDiscount(p) => { ... }
        PricingStrategy::ThresholdDiscount(t) => { ... }
    }
}`
  },
  order: {
    badge: "examples/ecommerce_system/src/order.nl",
    nl: `@module order
@import "cart" as cart
@import "pricing" as pricing

public enum OrderStatus {
  Pending
  Confirmed
  Cancelled(String)
}

public class OrderBuilder {
  public order_id: String
  public cart_ref: cart::ShoppingCart
  public strategy: pricing::PricingStrategy

  new_order_builder(order_id: String, cart_ref: cart::ShoppingCart) returns OrderBuilder {
    Initializes OrderBuilder with default StandardPricing strategy.
  }

  build() returns Order or error {
    Compute subtotal from cart_ref.
    If subtotal <= 0.0, fail with error "Cannot build order for empty cart".
    Otherwise compute final_total and strategy_label via pricing::calculate_price and pricing::strategy_name, and succeed with Order in Pending status.
  }
}`,
    ir: `{
  "module_name": "order",
  "enums": [
    {
      "name": "OrderStatus",
      "variants": [
        { "name": "Pending", "payload": null },
        { "name": "Confirmed", "payload": null },
        { "name": "Cancelled", "payload": { "kind": "string" } }
      ]
    }
  ],
  "functions": [
    {
      "name": "build",
      "return_type": { "kind": "result", "value": { "ok": { "kind": "named", "value": "Order" }, "err": { "kind": "string" } } },
      "body": [ ... ]
    }
  ]
}`,
    rust: `#[derive(Debug, Clone, PartialEq)]
pub enum OrderStatus {
    Pending,
    Confirmed,
    Cancelled(String),
}

pub fn build(builder: OrderBuilder) -> Result<Order, String> {
    let subtotal = crate::cart::total_amount(builder.cart_ref.clone());
    if subtotal <= 0.0_f64 {
        return Err("Cannot build order for empty cart".to_string());
    }
    let final_total = crate::pricing::calculate_price(builder.strategy.clone(), subtotal);
    Ok(Order { status: OrderStatus::Pending, final_total, ... })
}`
  },
  main: {
    badge: "examples/ecommerce_system/src/main.nl",
    nl: `@module main
@import "product" as product
@import "pricing" as pricing
@import "cart" as cart
@import "notifier" as notifier
@import "order" as order

function main() {
  Use the Product class to create a keyboard ("SKU-101", "Mechanical Keyboard", 120.0, 5) and a hub ("SKU-202", "USB-C Hub", 40.0, 10),
  and create a DigitalProduct ("SKU-303", "Rust E-Book", 30.0, "https://books.example/rust").
  Apply a 10.0 percent discount to the keyboard and print descriptions for keyboard, hub, and digital_book.
  Create a ShoppingCart for "Alice", add 1 discounted keyboard and 2 hubs to the cart,
  then pass the cart to OrderBuilder with ThresholdDiscount (150.0, 20.0) to build order "ORD-1001".
  Confirm the order, print the formatted receipt, and notify ConsoleObserver ("EMAIL") and AuditObserver ("AUDIT") via EventBus.
}`,
    ir: `{
  "project_name": "ecommerce_system",
  "entry_module": "main",
  "modules": [
    { "module_name": "product" },
    { "module_name": "pricing" },
    { "module_name": "cart" },
    { "module_name": "notifier" },
    { "module_name": "order" },
    { "module_name": "main", "functions": [ { "name": "main", "return_type": { "kind": "unit" } } ] }
  ]
}`,
    rust: `#![forbid(unsafe_code)]
pub mod nl_runtime;
pub mod cart;
pub mod notifier;
pub mod order;
pub mod pricing;
pub mod product;

fn main() {
    let mut keyboard = crate::product::create_product("SKU-101".to_string(), ...);
    keyboard = crate::product::apply_discount(keyboard.clone(), 10.0_f64);
    nl_println(&crate::product::describe(keyboard.clone()));
    ...
    crate::notifier::notify_all(bus, "Order ORD-1001 confirmed for Alice".to_string());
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
renderExample("product");
