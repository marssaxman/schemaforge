//! Physical plans consumed by code generation.
//!
//! The scan planner gives each table a vector of rows. A slot number is a
//! position in that table's row layout. Appends evaluate their inputs in
//! order before adding the completed row, and vector scans build sequences
//! by evaluating the projection once per row.

mod kdl;
mod types;
mod verify;

pub use kdl::{parse_kdl, print_kdl};
pub use types::*;
pub use verify::verify;
pub(crate) use verify::verify_with_catalog;
