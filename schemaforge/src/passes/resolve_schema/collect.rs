use std::collections::{hash_map::Entry, HashMap};

use crate::ir::ast::{Decl, DeclKind, Document, Name};
use crate::ir::schema::{DeclId, Diagnostic, Scalar};

pub struct Declarations<'a> {
    pub(super) input: &'a Document,
    pub(super) symbols: HashMap<&'a str, Symbol<'a>>,
}

pub(super) struct Symbol<'a> {
    pub id: DeclId,
    pub name: &'a Name,
    pub decl: &'a Decl,
}

pub fn collect(input: &Document) -> Result<Declarations<'_>, Diagnostic> {
    let mut symbols = HashMap::new();
    for (index, decl) in input.schema.value.declarations.iter().enumerate() {
        let name = declaration_name(decl);
        if predeclared(&name.value) {
            return Err(Diagnostic::new(
                format!(
                    "declaration {} conflicts with a built-in name",
                    name.value
                ),
                &name.span,
            ));
        }
        match symbols.entry(name.value.as_str()) {
            Entry::Vacant(slot) => {
                let id = DeclId(
                    u32::try_from(index).expect("declaration index fits u32"),
                );
                slot.insert(Symbol { id, name, decl });
            }
            Entry::Occupied(slot) => {
                return Err(Diagnostic::new(
                    format!("duplicate declaration {}", name.value),
                    &name.span,
                )
                .with_related(&slot.get().name.span));
            }
        }
    }
    Ok(Declarations { input, symbols })
}

pub(super) fn declaration_name(decl: &Decl) -> &Name {
    match &decl.value {
        DeclKind::Type { name, .. }
        | DeclKind::Opaque(name)
        | DeclKind::Table { name, .. }
        | DeclKind::Proc { name, .. }
        | DeclKind::Query { name, .. } => name,
    }
}

pub(super) fn predeclared(name: &str) -> bool {
    Scalar::from_name(name).is_some() || matches!(name, "some" | "count")
}
