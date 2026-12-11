//! Resolved and type-checked schema IR.
//!
//! Declaration IDs are schema-wide. Field IDs belong to a record or table,
//! and local IDs belong to a query or proc. These IDs identify resolved uses
//! without relying on names or positions in the serialized IR. Source byte
//! ranges are optional so fixtures can omit them.

pub(crate) mod catalog;
pub(super) mod kdl;
pub mod prototype;
mod types;

pub use kdl::{parse_kdl, print_kdl};
pub use types::*;

/// Verify the invariants required by logical lowering.
pub fn verify(schema: &SchemaIr) -> Result<(), Diagnostic> {
    crate::passes::resolve_schema::verify_types(schema)?;
    crate::passes::resolve_schema::check_effects(schema)
}
