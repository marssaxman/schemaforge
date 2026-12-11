//! Names emitted into a generated Rust module.

use std::fmt::Write;

use crate::ir::schema::{DeclId, LocalId};

// Local names in generated Rust templates also use this prefix.
const INTERNAL_PREFIX: &str = "__sf_";
const ROW_TYPE_PREFIX: &str = "__SfRow";
const REFERENCE_TYPE_PREFIX: &str = "__SfRef";
const OPAQUE_PARAMETER_PREFIX: &str = "__SfOpaque";
pub(super) const STORE_ID_TYPE: &str = "__SfStoreId";

const GENERATED_PREFIXES: &[&str] = &[
    INTERNAL_PREFIX,
    ROW_TYPE_PREFIX,
    REFERENCE_TYPE_PREFIX,
    OPAQUE_PARAMETER_PREFIX,
];

fn indexed_internal(stem: &str, id: u32) -> String {
    format!("{INTERNAL_PREFIX}{stem}_{id}")
}

pub(super) fn binding_name(id: LocalId) -> String {
    indexed_internal("binding", id.0)
}

pub(super) fn proc_implementation(id: DeclId) -> String {
    indexed_internal("proc", id.0)
}

pub(super) fn query_implementation(id: DeclId) -> String {
    indexed_internal("query", id.0)
}

pub(super) fn unique_check_name(id: DeclId) -> String {
    indexed_internal("unique", id.0)
}

pub(super) fn table_name(id: DeclId) -> String {
    indexed_internal("table", id.0)
}

pub(super) fn row_type(id: DeclId) -> String {
    format!("{ROW_TYPE_PREFIX}{}", id.0)
}

pub(super) fn ref_type(id: DeclId) -> String {
    format!("{REFERENCE_TYPE_PREFIX}{}", id.0)
}

pub(super) fn opaque_parameter(id: DeclId) -> String {
    format!("{OPAQUE_PARAMETER_PREFIX}{}", id.0)
}

pub(super) fn ident(name: &str) -> String {
    let mut chars = name.chars();
    let valid = chars
        .next()
        .is_some_and(|ch| ch == '_' || ch.is_ascii_alphabetic())
        && chars.all(|ch| ch == '_' || ch.is_ascii_alphanumeric());
    if !valid
        || GENERATED_PREFIXES
            .iter()
            .any(|&prefix| name.starts_with(prefix))
        || matches!(
            name,
            "_" | "self"
                | "Self"
                | "super"
                | "crate"
                | "Db"
                | "Error"
                | STORE_ID_TYPE
                | "default"
                | "new"
                | "Ok"
                | "Err"
                | "Some"
                | "None"
        )
    {
        let mut escaped = format!("{INTERNAL_PREFIX}name_");
        for byte in name.bytes() {
            write!(escaped, "{byte:02x}").unwrap();
        }
        return escaped;
    }
    if matches!(
        name,
        "as" | "async"
            | "await"
            | "break"
            | "const"
            | "continue"
            | "dyn"
            | "else"
            | "enum"
            | "extern"
            | "false"
            | "fn"
            | "for"
            | "if"
            | "impl"
            | "in"
            | "let"
            | "loop"
            | "match"
            | "mod"
            | "move"
            | "mut"
            | "pub"
            | "ref"
            | "return"
            | "static"
            | "struct"
            | "trait"
            | "true"
            | "type"
            | "unsafe"
            | "use"
            | "where"
            | "while"
            | "abstract"
            | "become"
            | "box"
            | "do"
            | "final"
            | "macro"
            | "override"
            | "priv"
            | "try"
            | "typeof"
            | "unsized"
            | "virtual"
            | "yield"
    ) {
        return format!("r#{name}");
    }
    name.into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn schema_names_are_escaped_away_from_generated_names() {
        let id = DeclId(2);
        for generated in [
            proc_implementation(id),
            row_type(id),
            ref_type(id),
            opaque_parameter(id),
            STORE_ID_TYPE.to_owned(),
        ] {
            let escaped = ident(&generated);
            assert_ne!(escaped, generated);
            assert_ne!(ident(&escaped), escaped);
        }
        assert_eq!(ident("report"), "report");
        assert_eq!(ident("match"), "r#match");
    }
}
