//! Declaration collection and semantic checks for the source AST.

mod bind;
mod check;
mod collect;
mod effects;

pub use bind::bind;
pub use collect::{collect, Declarations};

pub use check::check_types;
pub(crate) use check::{compute_type, verify_types};
pub use effects::check_effects;

use crate::ir::{ast, schema};
use schema::{Diagnostic, SchemaIr};

pub fn run(input: &ast::Document) -> Result<SchemaIr, Diagnostic> {
    let declarations = collect(input)?;
    let bound = bind(&declarations)?;
    let typed = check_types(&bound)?;
    check_effects(&typed)?;
    Ok(typed)
}
