//! Emit a Rust library from a verified physical plan.

use std::collections::HashMap;
use std::fmt::Write;

use crate::ir::ast::Spanned;
use crate::ir::plan::{
    self, DeclKind, Declaration, Statement, ValueKind, ValueOp,
};
use crate::ir::schema::{
    Binding, DeclId, Diagnostic, Field, Literal, LocalId, Scalar, Type,
};

pub fn emit(plan: &plan::PlanIr) -> Result<String, Diagnostic> {
    plan::verify(plan)?;
    let emitter = Emitter {
        declarations: plan
            .declarations
            .iter()
            .map(|decl| (decl.value.id, &decl.value))
            .collect(),
    };
    Ok(emitter.library(plan))
}

struct Emitter<'a> {
    declarations: HashMap<DeclId, &'a Declaration>,
}

impl Emitter<'_> {
    fn library(&self, plan: &plan::PlanIr) -> String {
        let mut out =
            String::from("pub type Error = ::core::convert::Infallible;\n\n");
        for decl in &plan.declarations {
            let decl = &decl.value;
            match &decl.kind {
                DeclKind::Record(fields) => {
                    self.record(&mut out, &ident(&decl.name.value), fields);
                }
                DeclKind::Table(layout) => {
                    out.push_str("#[doc(hidden)]\n");
                    self.record(&mut out, &row_type(decl.id), &layout.slots);
                }
                DeclKind::Proc { .. } | DeclKind::Query { .. } => {}
            }
        }

        out.push_str("#[derive(Default)]\npub struct Db {\n");
        for decl in &plan.declarations {
            if matches!(decl.value.kind, DeclKind::Table(_)) {
                let id = decl.value.id;
                writeln!(
                    out,
                    "    {}: ::std::vec::Vec<{}>,",
                    table_name(id),
                    row_type(id)
                )
                .unwrap();
            }
        }
        out.push_str("}\n\nimpl Db {\n    pub fn new() -> Self {\n        Self::default()\n    }\n\n");
        for decl in &plan.declarations {
            let name = ident(&decl.value.name.value);
            match &decl.value.kind {
                DeclKind::Query {
                    parameters,
                    result,
                    body,
                } => {
                    self.signature(
                        &mut out,
                        &name,
                        parameters,
                        Some(&result.value),
                        "&self",
                    );
                    let value = self.value(body, parameters, "        ");
                    writeln!(out, "        Ok({value})\n    }}\n").unwrap();
                }
                DeclKind::Proc {
                    parameters,
                    result,
                    body,
                } => {
                    self.signature(
                        &mut out,
                        &name,
                        parameters,
                        result.as_ref().map(|ty| &ty.value),
                        "&mut self",
                    );
                    self.body(&mut out, &body.value, parameters);
                    out.push_str("    }\n\n");
                }
                DeclKind::Record(_) | DeclKind::Table(_) => {}
            }
        }
        out.push_str("}\n");
        out
    }

    fn record(&self, out: &mut String, name: &str, fields: &[Spanned<Field>]) {
        writeln!(
            out,
            "#[derive(Clone, Debug, PartialEq, Eq)]\npub struct {name} {{"
        )
        .unwrap();
        for field in fields {
            writeln!(
                out,
                "    pub {}: {},",
                ident(&field.value.name.value),
                self.ty(&field.value.ty.value),
            )
            .unwrap();
        }
        out.push_str("}\n\n");
    }

    fn signature(
        &self,
        out: &mut String,
        name: &str,
        parameters: &[Spanned<Binding>],
        result: Option<&Type>,
        receiver: &str,
    ) {
        write!(out, "    pub fn {name}({receiver}").unwrap();
        for param in parameters {
            write!(
                out,
                ", {}: {}",
                ident(&param.value.name.value),
                self.ty(&param.value.ty.value)
            )
            .unwrap();
        }
        let result = result.map_or_else(|| "()".into(), |ty| self.ty(ty));
        writeln!(out, ") -> ::core::result::Result<{result}, Error> {{")
            .unwrap();
    }

    fn body(
        &self,
        out: &mut String,
        statements: &[Spanned<Statement>],
        parameters: &[Spanned<Binding>],
    ) {
        for stmt in statements {
            match &stmt.value {
                Statement::Append(append) => {
                    let table = append.table.value;
                    let row = self.construct(
                        &row_type(table),
                        append.inputs.iter().map(|input| {
                            (
                                self.slot(table, input.value.slot.value),
                                &input.value.value,
                            )
                        }),
                        parameters,
                        "        ",
                    );
                    writeln!(out, "        let __sf_row = {row};").unwrap();
                    writeln!(
                        out,
                        "        self.{}.push(__sf_row);",
                        table_name(table)
                    )
                    .unwrap();
                }
                Statement::Return(value) => {
                    let result = value.as_ref().map_or_else(
                        || "()".into(),
                        |value| self.value(value, parameters, "        "),
                    );
                    writeln!(out, "        Ok({result})").unwrap();
                    return;
                }
            }
        }
        out.push_str("        Ok(())\n");
    }

    fn value(
        &self,
        op: &ValueOp,
        parameters: &[Spanned<Binding>],
        indent: &str,
    ) -> String {
        match &op.value.kind {
            ValueKind::Local(id) => {
                let place = parameter_name(*id, parameters)
                    .unwrap_or_else(|| format!("(*{})", binding_name(*id)));
                owned(place, &op.value.ty)
            }
            ValueKind::Literal(literal) => match literal {
                Literal::Integer(value) => {
                    format!("{value}{}", self.ty(&op.value.ty))
                }
                Literal::Bool(value) => value.to_string(),
                Literal::Text(value) => {
                    format!("{value:?}.as_bytes().to_vec()")
                }
            },
            ValueKind::LoadSlot { base, slot } => {
                let Type::Row(table) = base.value.ty else {
                    unreachable!("verified slot base")
                };
                self.read(
                    base,
                    self.slot(table, slot.value),
                    parameters,
                    indent,
                )
            }
            ValueKind::ReadField { base, field } => {
                let Type::Named(record) = base.value.ty else {
                    unreachable!("verified record base")
                };
                self.read(
                    base,
                    self.field(record, field.value),
                    parameters,
                    indent,
                )
            }
            ValueKind::Construct { record, fields } => {
                let decl = self.declarations[&record.value];
                self.construct(
                    &ident(&decl.name.value),
                    fields.iter().map(|input| {
                        (
                            self.field(record.value, input.value.field.value),
                            &input.value.value,
                        )
                    }),
                    parameters,
                    indent,
                )
            }
            ValueKind::VectorScan { source, projection } => {
                let binding = projection.value.binding.as_ref().map_or_else(
                    || "_".into(),
                    |binding| binding_name(binding.value.id),
                );
                let value = self.value(
                    &projection.value.value,
                    parameters,
                    &format!("{indent}        "),
                );
                let table = table_name(source.value.table.value);
                format!(
                    "{{\n{indent}    let mut __sf_out = ::std::vec::Vec::new();\n\
                     {indent}    for {binding} in &self.{table} {{\n\
                     {indent}        __sf_out.push({value});\n\
                     {indent}    }}\n{indent}    __sf_out\n{indent}}}",
                )
            }
        }
    }

    fn read(
        &self,
        base: &ValueOp,
        field: &Field,
        parameters: &[Spanned<Binding>],
        indent: &str,
    ) -> String {
        let base = match base.value.kind {
            ValueKind::Local(id) => local(id, parameters),
            _ => format!("({})", self.value(base, parameters, indent)),
        };
        owned(
            format!("{base}.{}", ident(&field.name.value)),
            &field.ty.value,
        )
    }

    fn construct<'a>(
        &self,
        name: &str,
        fields: impl Iterator<Item = (&'a Field, &'a ValueOp)>,
        parameters: &[Spanned<Binding>],
        indent: &str,
    ) -> String {
        let inner = format!("{indent}    ");
        let mut out = format!("{name} {{\n");
        for (field, value) in fields {
            writeln!(
                out,
                "{inner}{}: {},",
                ident(&field.name.value),
                self.value(value, parameters, &inner)
            )
            .unwrap();
        }
        write!(out, "{indent}}}").unwrap();
        out
    }

    fn slot(&self, table: DeclId, slot: plan::Slot) -> &Field {
        let DeclKind::Table(layout) = &self.declarations[&table].kind else {
            unreachable!("verified table slot")
        };
        &layout.slots[slot.0 as usize].value
    }

    fn field(&self, record: DeclId, id: crate::ir::schema::FieldId) -> &Field {
        let DeclKind::Record(fields) = &self.declarations[&record].kind else {
            unreachable!("verified record field")
        };
        &fields
            .iter()
            .find(|field| field.value.id == id)
            .expect("verified field")
            .value
    }

    fn ty(&self, ty: &Type) -> String {
        match ty {
            Type::Scalar(Scalar::Text) => "::std::vec::Vec<u8>".into(),
            Type::Scalar(scalar) => scalar.name().into(),
            Type::Named(id) => ident(&self.declarations[id].name.value),
            Type::Row(id) => row_type(*id),
            Type::Seq(element) => {
                format!("::std::vec::Vec<{}>", self.ty(element))
            }
            Type::Ref(_) => {
                unreachable!("vector plans lack generated identities")
            }
        }
    }
}

fn local(id: LocalId, parameters: &[Spanned<Binding>]) -> String {
    parameter_name(id, parameters).unwrap_or_else(|| binding_name(id))
}

fn parameter_name(
    id: LocalId,
    parameters: &[Spanned<Binding>],
) -> Option<String> {
    parameters
        .iter()
        .find(|parameter| parameter.value.id == id)
        .map(|parameter| ident(&parameter.value.name.value))
}

fn owned(place: String, ty: &Type) -> String {
    match ty {
        Type::Scalar(scalar) if *scalar != Scalar::Text => place,
        _ => format!("{place}.clone()"),
    }
}

fn binding_name(id: LocalId) -> String {
    format!("__sf_binding_{}", id.0)
}

fn row_type(id: DeclId) -> String {
    format!("__SfRow{}", id.0)
}

fn table_name(id: DeclId) -> String {
    format!("__sf_table_{}", id.0)
}

fn ident(name: &str) -> String {
    let mut chars = name.chars();
    let valid = chars
        .next()
        .is_some_and(|ch| ch == '_' || ch.is_ascii_alphabetic())
        && chars.all(|ch| ch == '_' || ch.is_ascii_alphanumeric());
    if !valid
        || name.starts_with("__sf_")
        || name.starts_with("__SfRow")
        || matches!(
            name,
            "_" | "self"
                | "Self"
                | "super"
                | "crate"
                | "Db"
                | "Error"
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
