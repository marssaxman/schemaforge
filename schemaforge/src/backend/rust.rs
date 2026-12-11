//! Rust code generation for the scan backend.
//!
//! `render` handles source formatting and the generated error type. `scan`
//! supplies concrete Rust types and owns the physical plan and execution rules.
//! The generated `Db` takes one `Clone` type argument per opaque declaration,
//! in schema declaration order.

mod names;
mod render;
mod scan;

pub use scan::emit;
