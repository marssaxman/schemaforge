//! Emit a Rust library from a verified physical plan.

use std::collections::HashMap;
use std::fmt::Write;

use crate::ir::ast::Spanned;
use crate::ir::plan::{
    self, DeclKind, Declaration, Statement, ValueKind, ValueOp,
};
use crate::ir::schema::{
    Binding, Compute, DeclId, Diagnostic, Field, Literal, LocalId, Rows,
    Scalar, Type,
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
        let mut out = String::from(ERROR_API);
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
        if plan.declarations.iter().any(|decl| {
            matches!(
                decl.value.kind,
                DeclKind::Proc {
                    transactional: true,
                    ..
                }
            )
        }) {
            out.push_str(
                "    fn __sf_candidate(&self) -> Self {\n        Self {\n",
            );
            for decl in &plan.declarations {
                if matches!(decl.value.kind, DeclKind::Table(_)) {
                    let table = table_name(decl.value.id);
                    writeln!(out, "            {table}: self.{table}.clone(),")
                        .unwrap();
                }
            }
            out.push_str("        }\n    }\n\n");
        }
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
                    transactional,
                } => {
                    let result = result.as_ref().map(|ty| &ty.value);
                    self.signature(
                        &mut out,
                        &name,
                        parameters,
                        result,
                        "&mut self",
                    );
                    if *transactional {
                        let implementation =
                            format!("__sf_proc_{}", decl.value.id.0);
                        let args = parameters
                            .iter()
                            .map(|param| ident(&param.value.name.value))
                            .collect::<Vec<_>>();
                        out.push_str("        let mut __sf_next = self.__sf_candidate();\n");
                        writeln!(out, "        let __sf_result = __sf_next.{implementation}({})?;", args.join(", ")).unwrap();
                        out.push_str("        *self = __sf_next;\n        Ok(__sf_result)\n    }\n\n");
                        self.signature(
                            &mut out,
                            &implementation,
                            parameters,
                            result,
                            "&mut self",
                        );
                    }
                    self.body(&mut out, &body.value, parameters);
                    out.push_str("    }\n\n");
                }
                DeclKind::Table(layout) if !layout.unique.is_empty() => {
                    self.unique_checks(&mut out, decl.value.id, layout);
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
        let visibility = if name.starts_with("__sf_proc_") {
            ""
        } else {
            "pub "
        };
        write!(out, "    {visibility}fn {name}({receiver}").unwrap();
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
                Statement::Let(binding) => {
                    let value =
                        self.value(&binding.value, parameters, "        ");
                    writeln!(
                        out,
                        "        let {} = {value};",
                        binding_name(binding.id)
                    )
                    .unwrap();
                }
                Statement::Update { rows, inputs } => {
                    self.update(out, rows, inputs, &stmt.span, parameters)
                }
                Statement::Delete(rows) => self.delete(out, rows, parameters),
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
                    if !self.layout(table).unique.is_empty() {
                        writeln!(
                            out,
                            "        Self::__sf_unique_{}(&self.{}, {})?;",
                            table.0,
                            table_name(table),
                            span_literal(&stmt.span)
                        )
                        .unwrap();
                    }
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

    fn unique_checks(
        &self,
        out: &mut String,
        table: DeclId,
        layout: &plan::VectorLayout,
    ) {
        let name = &self.declarations[&table].name.value;
        writeln!(out, "    fn __sf_unique_{}(rows: &[{}], edit: Option<(usize, usize)>) -> Result<(), Error> {{", table.0, row_type(table)).unwrap();
        out.push_str("        for (index, row) in rows.iter().enumerate() {\n            for previous in &rows[..index] {\n");
        for clause in &layout.unique {
            let fields = clause
                .value
                .iter()
                .map(|slot| &self.slot(table, slot.value).name.value)
                .collect::<Vec<_>>();
            let comparisons = fields
                .iter()
                .map(|field| {
                    let field = ident(field);
                    format!("previous.{field} == row.{field}")
                })
                .collect::<Vec<_>>();
            writeln!(out, "                if {} {{", comparisons.join(" && "))
                .unwrap();
            writeln!(out, "                    return Err(Error::Unique {{ table: {name:?}, fields: &{fields:?}, edit, constraint: {} }});", span_literal(&clause.span)).unwrap();
            out.push_str("                }\n");
        }
        out.push_str("            }\n        }\n        Ok(())\n    }\n\n");
    }

    fn update(
        &self,
        out: &mut String,
        rows: &Rows<ValueOp>,
        inputs: &[Spanned<plan::SlotValue>],
        span: &Option<std::ops::Range<usize>>,
        parameters: &[Spanned<Binding>],
    ) {
        let table = rows.source.value.table.value;
        let storage = table_name(table);
        out.push_str("        {\n");
        self.select_indices(
            out,
            table,
            rows.source.value.binding.as_ref(),
            rows.filter.as_deref(),
            parameters,
            "            ",
        );
        writeln!(
            out,
            "            let mut __sf_replacement = self.{storage}.clone();"
        )
        .unwrap();
        out.push_str("            for __sf_index in __sf_selected {\n");
        Self::bind_index(
            out,
            table,
            rows.source.value.binding.as_ref(),
            "                ",
        );
        for input in inputs {
            let field = self.slot(table, input.value.slot.value);
            let value =
                self.value(&input.value.value, parameters, "                ");
            writeln!(
                out,
                "                __sf_replacement[__sf_index].{} = {value};",
                ident(&field.name.value)
            )
            .unwrap();
        }
        out.push_str("            }\n");
        if !self.layout(table).unique.is_empty() {
            writeln!(
                out,
                "            Self::__sf_unique_{}(&__sf_replacement, {})?;",
                table.0,
                span_literal(span)
            )
            .unwrap();
        }
        writeln!(
            out,
            "            self.{storage} = __sf_replacement;\n        }}"
        )
        .unwrap();
    }

    fn delete(
        &self,
        out: &mut String,
        rows: &Rows<ValueOp>,
        parameters: &[Spanned<Binding>],
    ) {
        let source = &rows.source.value;
        let table = source.table.value;
        let storage = table_name(table);
        let Some(filter) = rows.filter.as_deref() else {
            writeln!(out, "        self.{storage}.clear();").unwrap();
            return;
        };
        out.push_str("        {\n");
        self.select_indices(
            out,
            table,
            source.binding.as_ref(),
            Some(filter),
            parameters,
            "            ",
        );
        out.push_str(concat!(
            "            let mut __sf_selected = __sf_selected.into_iter().peekable();\n",
            "            let mut __sf_index = 0;\n",
        ));
        writeln!(out, "            self.{storage}.retain(|_| {{").unwrap();
        out.push_str(concat!(
            "                let selected = __sf_selected.next_if_eq(&__sf_index).is_some();\n",
            "                __sf_index += 1;\n",
            "                !selected\n",
            "            });\n",
            "        }\n",
        ));
    }

    fn select_indices(
        &self,
        out: &mut String,
        table: DeclId,
        binding: Option<&Spanned<Binding>>,
        filter: Option<&ValueOp>,
        parameters: &[Spanned<Binding>],
        indent: &str,
    ) {
        let storage = table_name(table);
        if let Some(filter) = filter {
            let row = binding.map_or_else(
                || "_".into(),
                |binding| binding_name(binding.value.id),
            );
            let nested = format!("{indent}    ");
            writeln!(
                out,
                "{indent}let mut __sf_selected = ::std::vec::Vec::new();"
            )
            .unwrap();
            writeln!(out, "{indent}for (__sf_index, {row}) in self.{storage}.iter().enumerate() {{").unwrap();
            let condition = self.value(filter, parameters, &nested);
            writeln!(out, "{nested}if {condition} {{ __sf_selected.push(__sf_index); }}\n{indent}}}").unwrap();
        } else {
            writeln!(
                out,
                "{indent}let __sf_selected = 0..self.{storage}.len();"
            )
            .unwrap();
        }
    }

    fn bind_index(
        out: &mut String,
        table: DeclId,
        binding: Option<&Spanned<Binding>>,
        indent: &str,
    ) {
        if let Some(binding) = binding {
            let storage = table_name(table);
            writeln!(
                out,
                "{indent}let {} = &self.{storage}[__sf_index];",
                binding_name(binding.value.id)
            )
            .unwrap();
        }
    }

    fn vector_scan(
        &self,
        source: &plan::ScanSource,
        projection: &plan::Projection,
        parameters: &[Spanned<Binding>],
        indent: &str,
    ) -> String {
        let table = source.table.value;
        let storage = table_name(table);
        let binding = projection.binding.as_ref();
        if projection.filter.is_none() && projection.maybe_one.is_none() {
            let row = binding.map_or_else(
                || "_".into(),
                |binding| binding_name(binding.value.id),
            );
            let value = self.value(
                &projection.value,
                parameters,
                &format!("{indent}        "),
            );
            return format!(
                "{{\n{indent}    let mut __sf_out = ::std::vec::Vec::new();\n\
                 {indent}    for {row} in &self.{storage} {{\n\
                 {indent}        __sf_out.push({value});\n\
                 {indent}    }}\n{indent}    __sf_out\n{indent}}}",
            );
        }

        let mut out = String::from("{\n");
        let inner = format!("{indent}    ");
        self.select_indices(
            &mut out,
            table,
            binding,
            projection.filter.as_deref(),
            parameters,
            &inner,
        );
        if let Some(selector) = &projection.maybe_one {
            let arm = format!("{inner}        ");
            writeln!(out, "{inner}match __sf_selected.len() {{\n{inner}    0 => None,\n{inner}    1 => {{").unwrap();
            writeln!(out, "{arm}let __sf_index = __sf_selected.into_iter().next().expect(\"one selected row\");").unwrap();
            Self::bind_index(&mut out, table, binding, &arm);
            let value = self.value(&projection.value, parameters, &arm);
            writeln!(out, "{arm}Some({value})\n{inner}    }}").unwrap();
            writeln!(out, "{inner}    _ => return Err(Error::MultipleMatches {{ span: {} }}),\n{inner}}}", span_literal(&selector.span)).unwrap();
        } else {
            let body = format!("{inner}    ");
            writeln!(out, "{inner}let mut __sf_out = ::std::vec::Vec::with_capacity(__sf_selected.len());").unwrap();
            writeln!(out, "{inner}for __sf_index in __sf_selected {{").unwrap();
            Self::bind_index(&mut out, table, binding, &body);
            let value = self.value(&projection.value, parameters, &body);
            writeln!(
                out,
                "{body}__sf_out.push({value});\n{inner}}}\n{inner}__sf_out"
            )
            .unwrap();
        }
        write!(out, "{indent}}}").unwrap();
        out
    }

    fn value(
        &self,
        op: &ValueOp,
        parameters: &[Spanned<Binding>],
        indent: &str,
    ) -> String {
        match &op.value.kind {
            ValueKind::Local(id) => owned(local(*id, parameters), &op.value.ty),
            ValueKind::Compute(operation) => {
                let render = |arg| self.value(arg, parameters, indent);
                let operand = |value: &ValueOp, or: bool| {
                    let rendered = self.value(value, parameters, indent);
                    let group = match &value.value.kind {
                        ValueKind::Compute(
                            Compute::Equal(..) | Compute::Greater(..),
                        ) => !or,
                        ValueKind::Compute(
                            Compute::Or(..) | Compute::If(..),
                        ) => true,
                        _ => false,
                    };
                    if group {
                        format!("({rendered})")
                    } else {
                        rendered
                    }
                };
                match operation {
                    Compute::Equal(a, b) => {
                        format!(
                            "{} == {}",
                            operand(a, false),
                            operand(b, false)
                        )
                    }
                    Compute::Greater(a, b) => {
                        format!("{} > {}", operand(a, false), operand(b, false))
                    }
                    Compute::Subtract(a, b) => format!(
                        "({}).checked_sub({}).ok_or(Error::IntegerOverflow {{ span: {} }})?",
                        render(a),
                        render(b),
                        span_literal(&op.span)
                    ),
                    Compute::Or(a, b) => {
                        format!("{} || {}", operand(a, true), operand(b, true))
                    }
                    Compute::If(a, b, c) => format!(
                        "if {} {{ {} }} else {{ {} }}",
                        render(a),
                        render(b),
                        render(c)
                    ),
                    Compute::Require(value) => format!(
                        "({}).ok_or(Error::MissingValue {{ span: {} }})?",
                        render(value),
                        span_literal(&op.span)
                    ),
                    Compute::QueryCall { query, arguments } => {
                        let name =
                            ident(&self.declarations[&query.value].name.value);
                        let arguments = arguments
                            .iter()
                            .map(|arg| self.value(arg, parameters, indent))
                            .collect::<Vec<_>>();
                        format!("self.{name}({})?", arguments.join(", "))
                    }
                }
            }
            ValueKind::Count(rows) => {
                let mut out = String::from("{\n");
                let inner = format!("{indent}    ");
                let source = &rows.source.value;
                self.select_indices(
                    &mut out,
                    source.table.value,
                    source.binding.as_ref(),
                    rows.filter.as_deref(),
                    parameters,
                    &inner,
                );
                writeln!(out, "{inner}u64::try_from(__sf_selected.len()).map_err(|_| Error::CountOverflow {{ span: {} }})?", span_literal(&op.span)).unwrap();
                write!(out, "{indent}}}").unwrap();
                out
            }
            ValueKind::Literal(literal) => match literal {
                Literal::Integer(_) | Literal::NegativeInteger(_) => {
                    let value = literal.integer_value().unwrap();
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
            ValueKind::VectorScan { source, projection } => self.vector_scan(
                &source.value,
                &projection.value,
                parameters,
                indent,
            ),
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
        &self.layout(table).slots[slot.0 as usize].value
    }

    fn layout(&self, table: DeclId) -> &plan::VectorLayout {
        let DeclKind::Table(layout) = &self.declarations[&table].kind else {
            unreachable!("verified table slot")
        };
        layout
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
            Type::Optional(element) => {
                format!("::core::option::Option<{}>", self.ty(element))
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

fn span_literal(span: &Option<std::ops::Range<usize>>) -> String {
    span.as_ref().map_or_else(
        || "None".into(),
        |range| format!("Some(({}, {}))", range.start, range.end),
    )
}

const ERROR_API: &str = r#"#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Error {
    MissingValue { span: Option<(usize, usize)> },
    MultipleMatches { span: Option<(usize, usize)> },
    CountOverflow { span: Option<(usize, usize)> },
    IntegerOverflow { span: Option<(usize, usize)> },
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
