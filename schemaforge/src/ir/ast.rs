//! Schemaforge syntax IR.
//!
//! The canonical serialization and source span policy are described in
//! `docs/AST_KDL.md`.

mod kdl;
pub mod prototype;
mod types;

pub use kdl::{parse_kdl, print_kdl};
pub use types::*;
