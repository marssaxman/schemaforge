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

enum Visibility {
    Public,
    Private,
}

// Lowest to highest Rust precedence among the emitted infix operators.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Precedence {
    LogicalOr,
    LogicalAnd,
    Comparison,
}

impl Emitter<'_> {
    fn library(&self, plan: &plan::PlanIr) -> String {
        let mut out = String::from(ERROR_API);
        let mut has_identities = false;
        for decl in &plan.declarations {
            let decl = &decl.value;
            match &decl.kind {
                DeclKind::Record(fields) => {
                    self.record(&mut out, &ident(&decl.name.value), fields);
                }
                DeclKind::Table(layout) => {
                    if layout.slots.iter().any(|field| field.value.identity) {
                        has_identities = true;
                        let reference = ref_type(decl.id);
                        writeln!(out, "#[derive(Clone, Copy, Debug, PartialEq, Eq)]\npub struct {reference} {{\n    store: u64,\n    row: u64,\n}}\n").unwrap();
                    }
                    out.push_str("#[doc(hidden)]\n");
                    self.record(&mut out, &row_type(decl.id), &layout.slots);
                }
                DeclKind::Proc { .. } | DeclKind::Query { .. } => {}
            }
        }
        if has_identities {
            out.push_str(STORE_ID_API);
        }

        out.push_str("#[derive(Default)]\npub struct Db {\n");
        if has_identities {
            out.push_str(
                "    __sf_store: __SfStoreId,\n    __sf_next_row: u64,\n",
            );
        }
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
            if has_identities {
                out.push_str("            __sf_store: self.__sf_store,\n            __sf_next_row: self.__sf_next_row,\n");
            }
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
                        Visibility::Public,
                    );
                    let checks = self.argument_checks(parameters);
                    if !checks.is_empty() {
                        out.push_str(&checks);
                        let implementation =
                            query_implementation(decl.value.id);
                        writeln!(
                            out,
                            "        self.{implementation}({})\n    }}\n",
                            argument_names(parameters)
                        )
                        .unwrap();
                        self.signature(
                            &mut out,
                            &implementation,
                            parameters,
                            Some(&result.value),
                            "&self",
                            Visibility::Private,
                        );
                    }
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
                        Visibility::Public,
                    );
                    out.push_str(&self.argument_checks(parameters));
                    if *transactional {
                        let implementation =
                            format!("__sf_proc_{}", decl.value.id.0);
                        let args = argument_names(parameters);
                        out.push_str("        let mut __sf_next = self.__sf_candidate();\n");
                        writeln!(out, "        let __sf_result = __sf_next.{implementation}({args})?;").unwrap();
                        out.push_str("        *self = __sf_next;\n        Ok(__sf_result)\n    }\n\n");
                        self.signature(
                            &mut out,
                            &implementation,
                            parameters,
                            result,
                            "&mut self",
                            Visibility::Private,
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
        visibility: Visibility,
    ) {
        let visibility = match visibility {
            Visibility::Public => "pub ",
            Visibility::Private => "",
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
                Statement::LetInsert(binding) => {
                    let name = binding_name(binding.id);
                    self.append_row(
                        out,
                        &binding.value.value,
                        parameters,
                        &binding.value.span,
                        Some(&name),
                    );
                }
                Statement::Update { rows, inputs } => {
                    self.update(out, rows, inputs, &stmt.span, parameters)
                }
                Statement::Delete(rows) => self.delete(out, rows, parameters),
                Statement::Append(append) => {
                    self.append_row(out, append, parameters, &stmt.span, None);
                }
                Statement::BulkInsert(bulk) => {
                    let table = bulk.insert.table.value;
                    let source =
                        self.value(&bulk.source, parameters, "        ");
                    let binding = bulk.binding.as_ref().map_or_else(
                        || "_".into(),
                        |binding| binding_name(binding.value.id),
                    );
                    let row = self.insert_row(
                        &bulk.insert,
                        parameters,
                        "            ",
                    );
                    writeln!(out, "        let mut __sf_batch = ::std::vec::Vec::new();\n        for {binding} in {source} {{\n            __sf_batch.push({row});\n        }}").unwrap();
                    let checks = self.stored_reference_checks(
                        table,
                        &stmt.span,
                        "            ",
                    );
                    if !checks.is_empty() {
                        writeln!(out, "        for __sf_row in &__sf_batch {{\n{checks}        }}").unwrap();
                    }
                    writeln!(
                        out,
                        "        self.{}.extend(__sf_batch);",
                        table_name(table)
                    )
                    .unwrap();
                    self.check_insert_unique(out, table, &stmt.span);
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

    fn argument_checks(&self, parameters: &[Spanned<Binding>]) -> String {
        parameters
            .iter()
            .map(|parameter| {
                self.reference_checks(
                    &parameter.value.ty.value,
                    &ident(&parameter.value.name.value),
                    "        ",
                    "Error::WrongStore",
                )
            })
            .collect()
    }

    fn stored_reference_checks(
        &self,
        table: DeclId,
        span: &Option<std::ops::Range<usize>>,
        indent: &str,
    ) -> String {
        // The scan plan currently retains identity-bearing rows, so an issued
        // same-store reference remains live.
        let name = &self.declarations[&table].name.value;
        self.layout(table).slots.iter().filter(|field| !field.value.identity).map(|field| {
            let field = &field.value;
            let field_name = &field.name.value;
            let failure = format!("Error::StoredReference {{ table: {name:?}, field: {field_name:?}, edit: {}, constraint: {} }}", span_literal(span), span_literal(&field.name.span));
            self.reference_checks(&field.ty.value, &format!("__sf_row.{}", ident(field_name)), indent, &failure)
        }).collect()
    }

    fn reference_checks(
        &self,
        ty: &Type,
        value: &str,
        indent: &str,
        failure: &str,
    ) -> String {
        match ty {
            Type::Ref(_) => format!("{indent}if ({value}).store != self.__sf_store.0 {{\n{indent}    return Err({failure});\n{indent}}}\n"),
            Type::Optional(element) | Type::Seq(element) => {
                let checks = self.reference_checks(element, "__sf_arg", &format!("{indent}    "), failure);
                if checks.is_empty() {
                    return checks;
                }
                let header = if matches!(ty, Type::Optional(_)) {
                    format!("if let Some(__sf_arg) = ({value}).as_ref()")
                } else {
                    format!("for __sf_arg in ({value}).iter()")
                };
                format!("{indent}{header} {{\n{checks}{indent}}}\n")
            }
            Type::Named(id) | Type::Row(id) => {
                let fields = match &self.declarations[id].kind {
                    DeclKind::Record(fields) => fields,
                    DeclKind::Table(layout) => &layout.slots,
                    _ => unreachable!("verified data declaration"),
                };
                fields.iter().filter(|field| !field.value.identity).map(|field| self.reference_checks(
                    &field.value.ty.value,
                    &format!("({value}).{}", ident(&field.value.name.value)),
                    indent,
                    failure,
                )).collect()
            }
            Type::Scalar(_) => String::new(),
        }
    }

    fn append_row(
        &self,
        out: &mut String,
        append: &plan::Append,
        parameters: &[Spanned<Binding>],
        span: &Option<std::ops::Range<usize>>,
        binding: Option<&str>,
    ) {
        let table = append.table.value;
        let row = self.insert_row(append, parameters, "        ");
        writeln!(out, "        let __sf_row = {row};").unwrap();
        out.push_str(&self.stored_reference_checks(table, span, "        "));
        if let Some(binding) = binding {
            let field =
                self.identity_field(table).expect("verified identity field");
            writeln!(
                out,
                "        let {binding} = __sf_row.{};",
                ident(&field.name.value)
            )
            .unwrap();
        }
        writeln!(out, "        self.{}.push(__sf_row);", table_name(table))
            .unwrap();
        self.check_insert_unique(out, table, span);
    }

    fn check_insert_unique(
        &self,
        out: &mut String,
        table: DeclId,
        span: &Option<std::ops::Range<usize>>,
    ) {
        if !self.layout(table).unique.is_empty() {
            writeln!(
                out,
                "        Self::__sf_unique_{}(&self.{}, {})?;",
                table.0,
                table_name(table),
                span_literal(span)
            )
            .unwrap();
        }
    }

    fn insert_row(
        &self,
        append: &plan::Append,
        parameters: &[Spanned<Binding>],
        indent: &str,
    ) -> String {
        let table = append.table.value;
        let inner = format!("{indent}    ");
        let fields = append.inputs.iter().map(|input| {
            (
                self.slot(table, input.value.slot.value),
                self.value(&input.value.value, parameters, &inner),
            )
        });
        let identity = self.identity_field(table).map(|field| {
            let reference = ref_type(table);
            (field, format!("{{ let row = self.__sf_next_row; self.__sf_next_row = row.checked_add(1).expect(\"row identity space exhausted\"); {reference} {{ store: self.__sf_store.0, row }} }}"))
        });
        self.construct(&row_type(table), fields.chain(identity), indent)
    }

    fn identity_field(&self, table: DeclId) -> Option<&Field> {
        self.layout(table)
            .slots
            .iter()
            .find(|f| f.value.identity)
            .map(|f| &f.value)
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
        let checks =
            self.stored_reference_checks(table, span, "                ");
        if !checks.is_empty() {
            writeln!(out, "            for __sf_row in &__sf_replacement {{\n{checks}            }}").unwrap();
        }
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
        if projection.filter.is_none()
            && projection.maybe_one.is_none()
            && projection.first.is_none()
        {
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
        if let Some(order) = &projection.first {
            let body = format!("{inner}    ");
            let comparison = if order.value.descending { ">" } else { "<" };
            writeln!(out, "{inner}let mut __sf_best = None;\n{inner}for __sf_index in __sf_selected {{").unwrap();
            Self::bind_index(&mut out, table, binding, &body);
            let key = self.value(&order.value.value, parameters, &body);
            writeln!(out, "{body}let __sf_key = {key};\n{body}if __sf_best.as_ref().map_or(true, |(_, key)| &__sf_key {comparison} key) {{\n{body}    __sf_best = Some((__sf_index, __sf_key));\n{body}}}\n{inner}}}").unwrap();
            writeln!(out, "{inner}if let Some((__sf_index, _)) = __sf_best {{")
                .unwrap();
            Self::bind_index(&mut out, table, binding, &body);
            let value = self.value(&projection.value, parameters, &body);
            writeln!(
                out,
                "{body}Some({value})\n{inner}}} else {{\n{body}None\n{inner}}}"
            )
            .unwrap();
        } else if let Some(selector) = &projection.maybe_one {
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
                let operand = |value: &ValueOp, parent: Precedence| {
                    let rendered = self.value(value, parameters, indent);
                    let group = match &value.value.kind {
                        // Rust requires parentheses around nested comparisons.
                        ValueKind::Compute(
                            Compute::Equal(..)
                            | Compute::Greater(..)
                            | Compute::LessEqual(..),
                        ) => parent >= Precedence::Comparison,
                        ValueKind::Compute(Compute::And(..)) => {
                            parent > Precedence::LogicalAnd
                        }
                        ValueKind::Compute(Compute::Or(..)) => {
                            parent > Precedence::LogicalOr
                        }
                        ValueKind::Compute(Compute::If(..)) => true,
                        _ => false,
                    };
                    if group {
                        format!("({rendered})")
                    } else {
                        rendered
                    }
                };
                let infix = |a, b, operator, precedence| {
                    format!(
                        "{} {operator} {}",
                        operand(a, precedence),
                        operand(b, precedence)
                    )
                };
                match operation {
                    Compute::Equal(a, b) => {
                        infix(a, b, "==", Precedence::Comparison)
                    }
                    Compute::Greater(a, b) => {
                        infix(a, b, ">", Precedence::Comparison)
                    }
                    Compute::LessEqual(a, b) => {
                        infix(a, b, "<=", Precedence::Comparison)
                    }
                    Compute::Subtract(a, b) => format!(
                        "({}).checked_sub({}).ok_or(Error::IntegerOverflow {{ span: {} }})?",
                        render(a),
                        render(b),
                        span_literal(&op.span)
                    ),
                    Compute::Or(a, b) => {
                        infix(a, b, "||", Precedence::LogicalOr)
                    }
                    Compute::And(a, b) => {
                        infix(a, b, "&&", Precedence::LogicalAnd)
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
                    Compute::Exists(value) => format!("({}).is_some()", render(value)),
                    Compute::QueryCall { query, arguments } => {
                        let declaration = self.declarations[&query.value];
                        let DeclKind::Query { parameters: inputs, .. } = &declaration.kind else {
                            unreachable!("verified query");
                        };
                        let name = if self.argument_checks(inputs).is_empty() {
                            ident(&declaration.name.value)
                        } else {
                            query_implementation(query.value)
                        };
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
                let inner = format!("{indent}    ");
                self.construct(
                    &ident(&decl.name.value),
                    fields.iter().map(|input| {
                        (
                            self.field(record.value, input.value.field.value),
                            self.value(&input.value.value, parameters, &inner),
                        )
                    }),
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
        fields: impl Iterator<Item = (&'a Field, String)>,
        indent: &str,
    ) -> String {
        let inner = format!("{indent}    ");
        let mut out = format!("{name} {{\n");
        for (field, value) in fields {
            writeln!(out, "{inner}{}: {},", ident(&field.name.value), value)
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
            Type::Ref(table) => ref_type(*table),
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
        Type::Ref(_) => place,
        _ => format!("{place}.clone()"),
    }
}

fn binding_name(id: LocalId) -> String {
    format!("__sf_binding_{}", id.0)
}

fn row_type(id: DeclId) -> String {
    format!("__SfRow{}", id.0)
}

fn ref_type(id: DeclId) -> String {
    format!("__SfRef{}", id.0)
}

fn query_implementation(id: DeclId) -> String {
    format!("__sf_query_{}", id.0)
}

fn argument_names(parameters: &[Spanned<Binding>]) -> String {
    parameters
        .iter()
        .map(|param| ident(&param.value.name.value))
        .collect::<Vec<_>>()
        .join(", ")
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

const STORE_ID_API: &str = r#"#[derive(Clone, Copy)]
struct __SfStoreId(u64);

impl Default for __SfStoreId {
    fn default() -> Self {
        use ::std::sync::atomic::{AtomicU64, Ordering};
        static NEXT_STORE: AtomicU64 = AtomicU64::new(0);
        Self(NEXT_STORE.fetch_update(Ordering::Relaxed, Ordering::Relaxed, |id| id.checked_add(1))
            .expect("store identity space exhausted"))
    }
}

"#;
