//! Declaration collection and semantic checks for the source AST.

mod bind;
mod collect;

pub use bind::bind;
pub use collect::{collect, Declarations};

use crate::ir::{ast, schema};
use schema::{Diagnostic, SchemaIr};

pub fn check_types(bound: &SchemaIr<()>) -> Result<SchemaIr, Diagnostic> {
    schema::check_types(bound)
}

pub fn check_effects(schema: &SchemaIr) -> Result<(), Diagnostic> {
    schema::check_effects(schema)
}

pub fn run(input: &ast::Document) -> Result<SchemaIr, Diagnostic> {
    let declarations = collect(input)?;
    let bound = bind(&declarations)?;
    let typed = check_types(&bound)?;
    check_effects(&typed)?;
    Ok(typed)
}
