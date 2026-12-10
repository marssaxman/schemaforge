//! Backend-independent operations over the resolved schema.
//!
//! A scan produces a stream of table rows. Projection maps a value over a
//! stream, and collection materializes that stream as a DSL sequence.
//! Initializers and procedure statements appear in evaluation order.

mod kdl;
mod types;
mod verify;

pub use kdl::{parse_kdl, print_kdl};
pub use types::*;
pub use verify::verify;
