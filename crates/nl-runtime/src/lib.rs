pub mod runtime_impl;

pub use runtime_impl::*;

/// Verbatim Rust source of the safe NL runtime, embedded into generated standalone Cargo projects.
pub const EMBEDDED_RUNTIME_SOURCE: &str = include_str!("runtime_impl.rs");
