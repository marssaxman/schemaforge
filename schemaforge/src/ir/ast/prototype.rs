//! Syntax IR used by the prototype frontend and compiler passes.

mod kdl;
mod types;

pub use kdl::{parse_kdl, print_kdl};
pub use types::{AstField, AstParam, AstProc, AstQuery, AstSchema, AstTable};
