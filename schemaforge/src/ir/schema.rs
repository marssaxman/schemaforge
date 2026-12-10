//! Resolved and type-checked schema IR.
//!
//! Declaration IDs are schema-wide. Field IDs belong to a record or table,
//! and local IDs belong to a query or proc. These IDs identify resolved uses
//! without relying on names or positions in the serialized IR. Source byte
//! ranges are optional so fixtures can omit them.

pub(super) mod catalog;
mod check;
mod effects;
pub(super) mod kdl;
pub mod prototype;
mod types;

pub(crate) use check::check_types;
pub(crate) use effects::check_effects;
pub use kdl::{parse_kdl, print_kdl};
pub use types::*;

/// Verify the invariants required by logical lowering.
pub fn verify(schema: &SchemaIr) -> Result<(), Diagnostic> {
    check::verify_types(schema)?;
    check_effects(schema)
}
