//! Rust declarations and syntax shared independently of the physical plan.

use std::fmt::Write;
use std::ops::Range;

use crate::ir::schema::Literal;

pub(super) enum Visibility {
    Public,
    Private,
}

pub(super) fn record<'a>(
    out: &mut String,
    name: &str,
    fields: impl Iterator<Item = (&'a str, String)>,
) {
    writeln!(
        out,
        "#[derive(Clone, Debug, PartialEq, Eq)]\npub struct {name} {{"
    )
    .unwrap();
    for (field, ty) in fields {
        writeln!(out, "    pub {}: {ty},", ident(field)).unwrap();
    }
    out.push_str("}\n\n");
}

pub(super) fn signature<'a>(
    out: &mut String,
    name: &str,
    parameters: impl Iterator<Item = (&'a str, String)>,
    result: Option<String>,
    receiver: &str,
    visibility: Visibility,
) {
    let visibility = match visibility {
        Visibility::Public => "pub ",
        Visibility::Private => "",
    };
    write!(out, "    {visibility}fn {name}({receiver}").unwrap();
    for (parameter, ty) in parameters {
        write!(out, ", {}: {ty}", ident(parameter)).unwrap();
    }
    let result = result.as_deref().unwrap_or("()");
    writeln!(out, ") -> ::core::result::Result<{result}, Error> {{").unwrap();
}

pub(super) fn construct<'a>(
    name: &str,
    fields: impl Iterator<Item = (&'a str, String)>,
    indent: &str,
) -> String {
    let inner = format!("{indent}    ");
    let mut out = format!("{name} {{\n");
    for (field, value) in fields {
        writeln!(out, "{inner}{}: {value},", ident(field)).unwrap();
    }
    write!(out, "{indent}}}").unwrap();
    out
}

pub(super) fn literal(
    literal: &Literal,
    integer_suffix: impl FnOnce() -> String,
) -> String {
    match literal {
        Literal::Integer(_) | Literal::NegativeInteger(_) => {
            let value = literal.integer_value().unwrap();
            format!("{value}{}", integer_suffix())
        }
        Literal::Bool(value) => value.to_string(),
        Literal::Text(value) => format!("{value:?}.as_bytes().to_vec()"),
    }
}

pub(super) fn ident(name: &str) -> String {
    let mut chars = name.chars();
    let valid = chars
        .next()
        .is_some_and(|ch| ch == '_' || ch.is_ascii_alphabetic())
        && chars.all(|ch| ch == '_' || ch.is_ascii_alphanumeric());
    if !valid
        || name.starts_with("__sf_")
        || name.starts_with("__SfRow")
        || name.starts_with("__SfRef")
        || matches!(
            name,
            "_" | "self"
                | "Self"
                | "super"
                | "crate"
                | "Db"
                | "Error"
                | "__SfStoreId"
                | "default"
                | "new"
                | "Ok"
                | "Err"
                | "Some"
                | "None"
        )
    {
        let mut escaped = String::from("__sf_name_");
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

pub(super) fn span_literal(span: &Option<Range<usize>>) -> String {
    span.as_ref().map_or_else(
        || "None".into(),
        |range| format!("Some(({}, {}))", range.start, range.end),
    )
}

pub(super) const ERROR_API: &str = r#"#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Error {
    MissingValue { span: Option<(usize, usize)> },
    MultipleMatches { span: Option<(usize, usize)> },
    CountOverflow { span: Option<(usize, usize)> },
    IntegerOverflow { span: Option<(usize, usize)> },
    WrongStore,
    StoredReference {
        table: &'static str,
        field: &'static str,
        edit: Option<(usize, usize)>,
        constraint: Option<(usize, usize)>,
    },
    Unique {
        table: &'static str,
        fields: &'static [&'static str],
        edit: Option<(usize, usize)>,
        constraint: Option<(usize, usize)>,
    },
}

impl ::core::fmt::Display for Error {
    fn fmt(&self, f: &mut ::core::fmt::Formatter<'_>) -> ::core::fmt::Result {
        write!(f, "{self:?}")
    }
}

impl ::std::error::Error for Error {}

"#;
