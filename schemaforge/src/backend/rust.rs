//! Rust code generation for the scan backend.
//!
//! `render` handles source formatting and the generated error type. `scan`
//! supplies concrete Rust types and owns the physical plan and execution rules.

mod render;
mod scan;

pub use scan::emit;
