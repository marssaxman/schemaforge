//! Emit the vector scan store and its execution logic from a physical plan.

use std::collections::{HashMap, HashSet};
use std::fmt::Write;

use crate::ir::ast::Spanned;
use crate::ir::plan::{
    self, DeclKind, Declaration, Statement, ValueKind, ValueOp,
};
use crate::ir::schema::catalog::Catalog;
use crate::ir::schema::{
    Binding, Compute, DeclId, Diagnostic, Field, First, Let, Limit, LocalId,
    OrderKey, Rows, Scalar, SelectSource, SequenceEnd, Take, Type, Update,
};

use super::names::{
    binding_name, ident, opaque_parameter, proc_implementation,
    query_implementation, ref_type, row_type, table_name, unique_check_name,
    STORE_ID_TYPE,
};
use super::render::{self, span_literal, Visibility, ERROR_API};

pub fn emit(plan: &plan::PlanIr) -> Result<String, Diagnostic> {
    let catalog = plan::verify_with_catalog(plan)?;
    for decl in &plan.declarations {
        if let DeclKind::Specialization(base) = &decl.value.kind {
            if !matches!(
                catalog.underlying_type(&base.value, &base.span)?,
                Type::Optional(_)
            ) {
                return Err(Diagnostic::new(
                    "Rust generation currently supports only optional type specializations",
                    &base.span,
                ));
            }
        }
    }
    Ok(Emitter::new(plan, catalog).library(plan))
}

struct Emitter<'a> {
    catalog: Catalog<'a>,
    declarations: HashMap<DeclId, &'a Declaration>,
    opaques: Vec<DeclId>,
    opaque_dependencies: HashMap<DeclId, Vec<DeclId>>,
}

// Lowest to highest Rust precedence among the emitted infix operators.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Precedence {
    LogicalOr,
    LogicalAnd,
    Comparison,
}

impl<'a> Emitter<'a> {
    fn new(plan: &'a plan::PlanIr, catalog: Catalog<'a>) -> Self {
        let mut emitter = Self {
            catalog,
            declarations: plan
                .declarations
                .iter()
                .map(|decl| (decl.value.id, &decl.value))
                .collect(),
            opaques: plan
                .declarations
                .iter()
                .filter_map(|decl| {
                    matches!(decl.value.kind, DeclKind::Opaque)
                        .then_some(decl.value.id)
                })
                .collect(),
            opaque_dependencies: HashMap::new(),
        };
        if !emitter.opaques.is_empty() {
            for decl in &plan.declarations {
                let id = decl.value.id;
                let ty = match decl.value.kind {
                    DeclKind::Record(_) | DeclKind::Specialization(_) => {
                        Type::Named(id)
                    }
                    DeclKind::Table(_) => Type::Row(id),
                    _ => continue,
                };
                let mut opaques = HashSet::new();
                emitter.collect_opaques(&ty, &mut HashSet::new(), &mut opaques);
                let ordered = emitter
                    .opaques
                    .iter()
                    .copied()
                    .filter(|id| opaques.contains(id))
                    .collect();
                emitter.opaque_dependencies.insert(id, ordered);
            }
        }
        emitter
    }

    fn collect_opaques(
        &self,
        ty: &Type,
        visited: &mut HashSet<DeclId>,
        opaques: &mut HashSet<DeclId>,
    ) {
        match self.underlying_type(ty) {
            Type::Opaque(id) => {
                opaques.insert(*id);
            }
            Type::Named(id) | Type::Row(id) => {
                if visited.insert(*id) {
                    for field in self.fields(*id) {
                        self.collect_opaques(
                            &field.value.ty.value,
                            visited,
                            opaques,
                        );
                    }
                }
            }
            Type::Seq(inner) | Type::Optional(inner) => {
                self.collect_opaques(inner, visited, opaques)
            }
            Type::Scalar(_) | Type::Ref(_) => {}
        }
    }

    fn opaques_in(&self, id: DeclId) -> &[DeclId] {
        self.opaque_dependencies.get(&id).map_or(&[], Vec::as_slice)
    }

    fn library(&self, plan: &plan::PlanIr) -> String {
        let mut out = String::from(ERROR_API);
        let mut has_identities = false;
        for decl in &plan.declarations {
            let decl = &decl.value;
            match &decl.kind {
                DeclKind::Record(fields) => {
                    self.record(
                        &mut out,
                        decl.id,
                        &ident(&decl.name.value),
                        fields,
                    );
                }
                DeclKind::Enum(members) => {
                    let name = ident(&decl.name.value);
                    writeln!(out, "#[allow(non_camel_case_types)]\n#[derive(Clone, Debug, PartialEq, Eq)]\npub enum {name} {{").unwrap();
                    for member in members {
                        writeln!(out, "    {},", ident(&member.value)).unwrap();
                    }
                    out.push_str("}\n\n");
                }
                DeclKind::Table(layout) => {
                    if layout.slots.iter().any(|field| field.value.identity) {
                        has_identities = true;
                        let reference = ref_type(decl.id);
                        writeln!(out, "#[derive(Clone, Copy, Debug, PartialEq, Eq)]\npub struct {reference} {{\n    store: u64,\n    row: u64,\n}}\n").unwrap();
                    }
                    out.push_str("#[doc(hidden)]\n");
                    self.record(
                        &mut out,
                        decl.id,
                        &row_type(decl.id),
                        &layout.slots,
                    );
                }
                DeclKind::Opaque
                | DeclKind::Proc { .. }
                | DeclKind::Query { .. } => {}
                DeclKind::Specialization(base) => {
                    let name = ident(&decl.name.value);
                    let parameters = type_arguments(self.opaques_in(decl.id));
                    let base = self.ty(&base.value);
                    writeln!(out, "#[allow(non_camel_case_types)]\npub type {name}{parameters} = {base};\n").unwrap();
                }
            }
        }
        if has_identities {
            writeln!(out, "#[derive(Clone, Copy)]\nstruct {STORE_ID_TYPE}(u64);\n\nimpl Default for {STORE_ID_TYPE} {{").unwrap();
            out.push_str(STORE_ID_DEFAULT);
        }

        let generics = type_parameters(&self.opaques);
        let arguments = type_arguments(&self.opaques);
        let unused_opaques = self
            .opaques
            .iter()
            .copied()
            .filter(|id| {
                !plan.declarations.iter().any(|decl| {
                    matches!(decl.value.kind, DeclKind::Table(_))
                        && self.opaques_in(decl.value.id).contains(id)
                })
            })
            .map(opaque_parameter)
            .collect::<Vec<_>>();

        if self.opaques.is_empty() {
            out.push_str("#[derive(Default)]\n");
        } else {
            let names = self
                .opaques
                .iter()
                .map(|id| format!("`{}`", self.declarations[id].name.value))
                .collect::<Vec<_>>()
                .join(", ");
            writeln!(out, "/// Supply Rust types for the opaque declarations in order ({names}).").unwrap();
        }
        writeln!(out, "pub struct Db{generics} {{").unwrap();
        if has_identities {
            writeln!(
                out,
                "    __sf_store: {STORE_ID_TYPE},\n    __sf_next_row: u64,"
            )
            .unwrap();
        }
        for decl in &plan.declarations {
            if matches!(decl.value.kind, DeclKind::Table(_)) {
                let id = decl.value.id;
                writeln!(
                    out,
                    "    {}: ::std::vec::Vec<{}>,",
                    table_name(id),
                    self.ty(&Type::Row(id)),
                )
                .unwrap();
            }
        }
        if !unused_opaques.is_empty() {
            writeln!(
                out,
                "    __sf_opaque: ::core::marker::PhantomData<fn() -> ({},)>,",
                unused_opaques.join(", ")
            )
            .unwrap();
        }
        writeln!(out, "}}\n\nimpl{generics} Db{arguments} {{").unwrap();
        if self.opaques.is_empty() {
            out.push_str("    pub fn new() -> Self {\n        Self::default()\n    }\n\n");
        } else {
            out.push_str("    pub fn new() -> Self {\n        Self {\n");
            if has_identities {
                out.push_str("            __sf_store: ::core::default::Default::default(),\n            __sf_next_row: 0,\n");
            }
            for decl in &plan.declarations {
                if matches!(decl.value.kind, DeclKind::Table(_)) {
                    writeln!(
                        out,
                        "            {}: ::std::vec::Vec::new(),",
                        table_name(decl.value.id)
                    )
                    .unwrap();
                }
            }
            if !unused_opaques.is_empty() {
                out.push_str(
                    "            __sf_opaque: ::core::marker::PhantomData,\n",
                );
            }
            out.push_str("        }\n    }\n\n");
        }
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
            if !unused_opaques.is_empty() {
                out.push_str(
                    "            __sf_opaque: ::core::marker::PhantomData,\n",
                );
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
                    let implementation = proc_implementation(decl.value.id);
                    let args = argument_names(parameters);
                    if *transactional {
                        out.push_str("        let mut __sf_next = self.__sf_candidate();\n");
                        writeln!(out, "        let __sf_result = __sf_next.{implementation}({args})?;").unwrap();
                        out.push_str("        *self = __sf_next;\n        Ok(__sf_result)\n    }\n\n");
                    } else {
                        writeln!(
                            out,
                            "        self.{implementation}({args})\n    }}\n"
                        )
                        .unwrap();
                    }
                    self.signature(
                        &mut out,
                        &implementation,
                        parameters,
                        result,
                        "&mut self",
                        Visibility::Private,
                    );
                    if !self.body(&mut out, &body.value, parameters, false) {
                        out.push_str("        Ok(())\n");
                    }
                    out.push_str("    }\n\n");
                }
                DeclKind::Table(layout) if !layout.unique.is_empty() => {
                    self.unique_checks(&mut out, decl.value.id, layout);
                }
                DeclKind::Opaque
                | DeclKind::Record(_)
                | DeclKind::Enum(_)
                | DeclKind::Specialization(_)
                | DeclKind::Table(_) => {}
            }
        }
        out.push_str("}\n");
        if !self.opaques.is_empty() {
            writeln!(out, "\nimpl{generics} ::core::default::Default for Db{arguments} {{\n    fn default() -> Self {{\n        Self::new()\n    }}\n}}").unwrap();
        }
        out
    }

    fn record(
        &self,
        out: &mut String,
        id: DeclId,
        name: &str,
        fields: &[Spanned<Field>],
    ) {
        let opaques = self.opaques_in(id);
        let name = format!("{name}{}", type_parameters(opaques));
        let derives = if opaques.is_empty() {
            &["Clone", "Debug", "PartialEq", "Eq"][..]
        } else {
            &["Clone"][..]
        };
        render::record(
            out,
            &name,
            derives,
            fields.iter().map(|field| {
                let field = &field.value;
                (field.name.value.as_str(), self.ty(&field.ty.value))
            }),
        );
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
        render::signature(
            out,
            name,
            parameters.iter().map(|parameter| {
                let parameter = &parameter.value;
                (parameter.name.value.as_str(), self.ty(&parameter.ty.value))
            }),
            result.map(|ty| self.ty(ty)),
            receiver,
            visibility,
        );
    }

    fn body(
        &self,
        out: &mut String,
        statements: &[Spanned<Statement>],
        parameters: &[Spanned<Binding>],
        nested: bool,
    ) -> bool {
        for stmt in statements {
            match &stmt.value {
                Statement::Let(binding) => {
                    self.let_binding(out, binding, parameters, "        ");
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
                Statement::If(branch) => {
                    let condition =
                        self.value(&branch.condition, parameters, "        ");
                    writeln!(out, "        if {condition} {{").unwrap();
                    let yes = self.branch_body(
                        out,
                        &branch.then_block.value,
                        parameters,
                    );
                    let no = if let Some(otherwise) = &branch.else_block {
                        out.push_str("        } else {\n");
                        self.branch_body(out, &otherwise.value, parameters)
                    } else {
                        false
                    };
                    out.push_str("        }\n");
                    if yes && no {
                        return true;
                    }
                }
                Statement::Assert(condition) => {
                    let condition =
                        self.value(condition, parameters, "        ");
                    let span = span_literal(&stmt.span);
                    writeln!(out, "        if !({condition}) {{\n            return Err(Error::AssertionFailed {{ span: {span} }});\n        }}").unwrap();
                }
                Statement::Call(call) => {
                    let implementation =
                        proc_implementation(call.procedure.value);
                    let arguments = call
                        .arguments
                        .iter()
                        .map(|arg| self.value(arg, parameters, "        "))
                        .collect::<Vec<_>>();
                    writeln!(
                        out,
                        "        self.{implementation}({})?;",
                        arguments.join(", ")
                    )
                    .unwrap();
                }
                Statement::LetTake(binding) => {
                    self.take(
                        out,
                        &binding.value,
                        &binding_name(binding.id),
                        parameters,
                    );
                }
                Statement::ReturnTake(take) => {
                    self.take(out, take, "__sf_taken", parameters);
                    Self::write_return(out, "__sf_taken", nested);
                    return true;
                }
                Statement::Update(update) => {
                    self.update(out, update, &stmt.span, parameters)
                }
                Statement::Delete { rows, just_one } => self.delete(
                    out,
                    rows,
                    just_one.as_ref(),
                    &stmt.span,
                    parameters,
                ),
                Statement::Append(append) => {
                    self.append_row(out, append, parameters, &stmt.span, None);
                }
                Statement::BulkInsert(bulk) => {
                    let table = bulk.insert.table.value;
                    let storage = match &bulk.source {
                        SelectSource::Table(scan) => {
                            format!("self.{}", table_name(scan.table.value))
                        }
                        SelectSource::Sequence { value, .. } => self
                            .sequence_storage(
                                out, value, parameters, "        ",
                            )
                            .into(),
                    };
                    let binding = bulk.source.binding();
                    self.select_indices(
                        out,
                        &storage,
                        binding,
                        bulk.filter.as_deref(),
                        parameters,
                        "        ",
                    );
                    let row = self.insert_row(
                        &bulk.insert,
                        parameters,
                        "            ",
                    );
                    writeln!(out, "        let mut __sf_batch = ::std::vec::Vec::with_capacity(__sf_selected.len());\n        for __sf_index in __sf_selected {{").unwrap();
                    Self::bind_index(out, &storage, binding, "            ");
                    writeln!(
                        out,
                        "            __sf_batch.push({row});\n        }}"
                    )
                    .unwrap();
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
                    Self::write_return(out, &result, nested);
                    return true;
                }
            }
        }
        false
    }

    fn write_return(out: &mut String, result: &str, nested: bool) {
        if nested {
            writeln!(out, "        return Ok({result});").unwrap();
        } else {
            writeln!(out, "        Ok({result})").unwrap();
        }
    }

    fn branch_body(
        &self,
        out: &mut String,
        statements: &[Spanned<Statement>],
        parameters: &[Spanned<Binding>],
    ) -> bool {
        let mut branch = String::new();
        let returns = self.body(&mut branch, statements, parameters, true);
        for line in branch.lines() {
            writeln!(out, "    {line}").unwrap();
        }
        returns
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
                    &|_, value| {
                        Some(format!("({value}).store != self.__sf_store.0"))
                    },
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
        self.layout(table)
            .slots
            .iter()
            .filter(|field| !field.value.identity)
            .map(|field| {
                let field = &field.value;
                self.reference_checks(
                    &field.ty.value,
                    &format!("__sf_row.{}", ident(&field.name.value)),
                    indent,
                    &self.stored_reference_error(table, field, span),
                    &|target, value| {
                        Some(format!(
                            "!{}",
                            self.reference_exists(target, value)
                        ))
                    },
                )
            })
            .collect()
    }

    fn reference_exists(&self, table: DeclId, reference: &str) -> String {
        let storage = table_name(table);
        let identity = self
            .identity_field(table)
            .expect("verified reference target");
        let identity = ident(&identity.name.value);
        format!("self.{storage}.iter().any(|row| row.{identity}.eq(&({reference})))")
    }

    fn stored_reference_error(
        &self,
        table: DeclId,
        field: &Field,
        span: &Option<std::ops::Range<usize>>,
    ) -> String {
        let name = &self.declarations[&table].name.value;
        let field_name = &field.name.value;
        format!(
            "Error::StoredReference {{ table: {name:?}, field: {field_name:?}, edit: {}, constraint: {} }}",
            span_literal(span),
            span_literal(&field.name.span),
        )
    }

    fn reference_checks(
        &self,
        ty: &Type,
        value: &str,
        indent: &str,
        failure: &str,
        invalid: &impl Fn(DeclId, &str) -> Option<String>,
    ) -> String {
        let ty = self.underlying_type(ty);
        match ty {
            Type::Ref(id) => invalid(*id, value).map_or_else(String::new, |condition| {
                format!("{indent}if {condition} {{\n{indent}    return Err({failure});\n{indent}}}\n")
            }),
            Type::Optional(element) | Type::Seq(element) => {
                let checks = self.reference_checks(element, "__sf_arg", &format!("{indent}    "), failure, invalid);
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
                self.fields(*id).iter().filter(|field| !field.value.identity).map(|field| self.reference_checks(
                    &field.value.ty.value,
                    &format!("({value}).{}", ident(&field.value.name.value)),
                    indent,
                    failure,
                    invalid,
                )).collect()
            }
            Type::Scalar(_) | Type::Opaque(_) => String::new(),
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
                "        Self::{}(&self.{}, {})?;",
                unique_check_name(table),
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
                self.slot(table, input.value.slot.value).name.value.as_str(),
                self.value(&input.value.value, parameters, &inner),
            )
        });
        let identity = self.identity_field(table).map(|field| {
            let reference = ref_type(table);
            (field.name.value.as_str(), format!("{{ let row = self.__sf_next_row; self.__sf_next_row = row.checked_add(1).expect(\"row identity space exhausted\"); {reference} {{ store: self.__sf_store.0, row }} }}"))
        });
        render::construct(&row_type(table), fields.chain(identity), indent)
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
        writeln!(out, "    fn {}(rows: &[{}], edit: Option<(usize, usize)>) -> Result<(), Error> {{", unique_check_name(table), self.ty(&Type::Row(table))).unwrap();
        out.push_str("        for (index, row) in rows.iter().enumerate() {\n            for previous in &rows[..index] {\n");
        for clause in &layout.unique {
            let key = clause
                .value
                .iter()
                .map(|slot| self.slot(table, slot.value))
                .collect::<Vec<_>>();
            let fields = key
                .iter()
                .map(|field| &field.name.value)
                .collect::<Vec<_>>();
            let presence = key
                .iter()
                .filter(|field| {
                    matches!(
                        self.underlying_type(&field.ty.value),
                        Type::Optional(_)
                    )
                })
                .map(|field| {
                    let field = ident(&field.name.value);
                    format!(
                        "row.{field}.is_some() && previous.{field}.is_some()"
                    )
                });
            let comparisons = fields.iter().map(|field| {
                let field = ident(field);
                format!("previous.{field} == row.{field}")
            });
            let conflict =
                presence.chain(comparisons).collect::<Vec<_>>().join(" && ");
            writeln!(out, "                if {conflict} {{").unwrap();
            writeln!(out, "                    return Err(Error::Unique {{ table: {name:?}, fields: &{fields:?}, edit, constraint: {} }});", span_literal(&clause.span)).unwrap();
            out.push_str("                }\n");
        }
        out.push_str("            }\n        }\n        Ok(())\n    }\n\n");
    }

    fn update(
        &self,
        out: &mut String,
        update: &Update<ValueOp, plan::SlotValue>,
        span: &Option<std::ops::Range<usize>>,
        parameters: &[Spanned<Binding>],
    ) {
        let source = &update.rows.source.value;
        let table = source.table.value;
        let storage = table_name(table);
        let row_storage = format!("self.{storage}");
        let binding = source.binding.as_ref();
        out.push_str("        {\n");
        self.select_indices(
            out,
            &row_storage,
            binding,
            update.rows.filter.as_deref(),
            parameters,
            "            ",
        );
        self.order_indices(
            out,
            &row_storage,
            binding,
            &update.order,
            parameters,
            "            ",
        );
        if let Some(limit) = &update.limit {
            let (count, span) = match limit {
                Limit::Literal(value) => {
                    (format!("{}i128", value.value), &value.span)
                }
                Limit::Value(value) => (
                    format!(
                        "i128::from({})",
                        self.value(value, parameters, "            ")
                    ),
                    &value.span,
                ),
            };
            writeln!(out, "            let __sf_limit = {count};\n            if __sf_limit < 0 {{\n                return Err(Error::NegativeLimit {{ span: {} }});\n            }}\n            let __sf_selected = __sf_selected.into_iter().take(usize::try_from(__sf_limit).unwrap_or(usize::MAX));", span_literal(span)).unwrap();
        }
        Self::require_one(out, update.just_one.as_ref());
        writeln!(
            out,
            "            let mut __sf_replacement = self.{storage}.clone();"
        )
        .unwrap();
        out.push_str("            for __sf_index in __sf_selected {\n");
        Self::bind_index(out, &row_storage, binding, "                ");
        for input in &update.fields {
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
                "            Self::{}(&__sf_replacement, {})?;",
                unique_check_name(table),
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

    fn take(
        &self,
        out: &mut String,
        input: &Spanned<Take<ValueOp>>,
        result: &str,
        parameters: &[Spanned<Binding>],
    ) {
        let take = &input.value;
        let source = &take.rows.source.value;
        let table = source.table.value;
        let storage = format!("self.{}", table_name(table));
        writeln!(out, "        let {result} = {{").unwrap();
        self.select_indices(
            out,
            &storage,
            source.binding.as_ref(),
            take.rows.filter.as_deref(),
            parameters,
            "            ",
        );
        self.order_indices(
            out,
            &storage,
            source.binding.as_ref(),
            &take.order,
            parameters,
            "            ",
        );
        if let Some(selector) = &take.maybe_one {
            writeln!(out, "            if __sf_selected.len() > 1 {{\n                return Err(Error::MultipleMatches {{ span: {} }});\n            }}", span_literal(&selector.span)).unwrap();
        }
        self.remove_rows(out, table, &input.span, true);
        let result = if take.maybe_one.is_some() {
            "__sf_out.pop()"
        } else {
            "__sf_out"
        };
        writeln!(out, "            {result}\n        }};").unwrap();
    }

    fn delete(
        &self,
        out: &mut String,
        rows: &Rows<ValueOp>,
        just_one: Option<&Spanned<()>>,
        span: &Option<std::ops::Range<usize>>,
        parameters: &[Spanned<Binding>],
    ) {
        let source = &rows.source.value;
        let table = source.table.value;
        if rows.filter.is_none()
            && just_one.is_none()
            && self.identity_field(table).is_none()
        {
            writeln!(out, "        self.{}.clear();", table_name(table))
                .unwrap();
            return;
        }
        out.push_str("        {\n");
        self.select_indices(
            out,
            &format!("self.{}", table_name(table)),
            source.binding.as_ref(),
            rows.filter.as_deref(),
            parameters,
            "            ",
        );
        Self::require_one(out, just_one);
        self.remove_rows(out, table, span, false);
        out.push_str("        }\n");
    }

    fn require_one(out: &mut String, selector: Option<&Spanned<()>>) {
        if let Some(selector) = selector {
            let span = span_literal(&selector.span);
            writeln!(out, "            let __sf_matches = __sf_selected.len();\n            if __sf_matches != 1 {{\n                return Err(Error::ExpectedOne {{ matches: __sf_matches, span: {span} }});\n            }}").unwrap();
        }
    }

    fn remove_rows(
        &self,
        out: &mut String,
        table: DeclId,
        span: &Option<std::ops::Range<usize>>,
        returning: bool,
    ) {
        let storage = table_name(table);
        if returning {
            out.push_str("            let mut __sf_out = ::std::vec::Vec::with_capacity(__sf_selected.len());\n");
        }
        writeln!(out, "            let mut __sf_removed = vec![false; self.{storage}.len()];").unwrap();
        out.push_str("            for __sf_index in __sf_selected {\n                __sf_removed[__sf_index] = true;\n");
        if returning {
            writeln!(out, "                __sf_out.push(self.{storage}[__sf_index].clone());").unwrap();
        }
        out.push_str("            }\n            let mut __sf_removed = __sf_removed.into_iter();\n");

        // Removal runs on the transaction's candidate. A surviving required
        // reference can reject the edit after the selected rows are removed.
        if let Some(identity) = self.identity_field(table) {
            let checks = self.repair_incoming_references(table, span);
            if !checks.is_empty() {
                let identity = ident(&identity.name.value);
                writeln!(out, "            let mut __sf_removed_ids = ::std::vec::Vec::new();\n            self.{storage}.retain(|row| {{\n                let removed = __sf_removed.next().unwrap();\n                if removed {{ __sf_removed_ids.push(row.{identity}); }}\n                !removed\n            }});\n            if !__sf_removed_ids.is_empty() {{\n{checks}            }}").unwrap();
                return;
            }
        }
        writeln!(out, "            self.{storage}.retain(|_| !__sf_removed.next().unwrap());").unwrap();
    }

    fn repair_incoming_references(
        &self,
        removed: DeclId,
        span: &Option<std::ops::Range<usize>>,
    ) -> String {
        let mut tables: Vec<_> = self
            .declarations
            .values()
            .filter_map(|decl| {
                matches!(decl.kind, DeclKind::Table(_)).then_some(decl.id)
            })
            .collect();
        tables.sort_unstable_by_key(|id| id.0);
        let mut out = String::new();
        for table in tables {
            let mut checks = String::new();
            for field in &self.layout(table).slots {
                let field = &field.value;
                if field.identity {
                    continue;
                }
                let value = format!("__sf_row.{}", ident(&field.name.value));
                if matches!(self.underlying_type(&field.ty.value), Type::Optional(inner)
                    if *self.underlying_type(inner) == Type::Ref(removed))
                {
                    writeln!(checks, "                    if {value}.is_some_and(|id| __sf_removed_ids.contains(&id)) {{ {value} = None; }}").unwrap();
                } else {
                    checks.push_str(&self.reference_checks(
                        &field.ty.value,
                        &value,
                        "                    ",
                        &self.stored_reference_error(table, field, span),
                        &|target, value| {
                            (target == removed).then(|| {
                                format!("__sf_removed_ids.contains(&({value}))")
                            })
                        },
                    ));
                }
            }
            if !checks.is_empty() {
                let storage = table_name(table);
                writeln!(out, "                for __sf_row in &mut self.{storage} {{\n{checks}                }}").unwrap();
            }
        }
        out
    }

    fn select_indices(
        &self,
        out: &mut String,
        storage: &str,
        binding: Option<&Spanned<Binding>>,
        filter: Option<&ValueOp>,
        parameters: &[Spanned<Binding>],
        indent: &str,
    ) {
        if let Some(filter) = filter {
            let row = binding.map_or_else(
                || "_".into(),
                |binding| {
                    format!(
                        "{}{}",
                        copy_binding_prefix(binding),
                        binding_name(binding.value.id)
                    )
                },
            );
            let nested = format!("{indent}    ");
            writeln!(
                out,
                "{indent}let mut __sf_selected = ::std::vec::Vec::new();"
            )
            .unwrap();
            writeln!(out, "{indent}for (__sf_index, {row}) in {storage}.iter().enumerate() {{").unwrap();
            let condition = self.value(filter, parameters, &nested);
            writeln!(out, "{nested}if {condition} {{ __sf_selected.push(__sf_index); }}\n{indent}}}").unwrap();
        } else {
            writeln!(out, "{indent}let __sf_selected = 0..{storage}.len();")
                .unwrap();
        }
    }

    fn sequence_storage(
        &self,
        out: &mut String,
        source: &ValueOp,
        parameters: &[Spanned<Binding>],
        indent: &str,
    ) -> &'static str {
        let value = self.value(source, parameters, indent);
        writeln!(out, "{indent}let __sf_input = {value};").unwrap();
        "__sf_input"
    }

    fn bind_index(
        out: &mut String,
        storage: &str,
        binding: Option<&Spanned<Binding>>,
        indent: &str,
    ) {
        if let Some(binding) = binding {
            writeln!(
                out,
                "{indent}let {}{} = &{storage}[__sf_index];",
                copy_binding_prefix(binding),
                binding_name(binding.value.id),
            )
            .unwrap();
        }
    }

    fn order_indices(
        &self,
        out: &mut String,
        storage: &str,
        binding: Option<&Spanned<Binding>>,
        order: &[Spanned<OrderKey<ValueOp>>],
        parameters: &[Spanned<Binding>],
        indent: &str,
    ) {
        if order.is_empty() {
            return;
        }
        let nested = format!("{indent}    ");
        writeln!(out, "{indent}let mut __sf_ordered = ::std::vec::Vec::with_capacity(__sf_selected.len());\n{indent}for __sf_index in __sf_selected {{").unwrap();
        Self::bind_index(out, storage, binding, &nested);
        writeln!(out, "{nested}let __sf_keys = (").unwrap();
        for key in order {
            let value = self.value(
                &key.value.value,
                parameters,
                &format!("{nested}    "),
            );
            writeln!(out, "{nested}    {value},").unwrap();
        }
        writeln!(out, "{nested});\n{nested}__sf_ordered.push((__sf_keys, __sf_index));\n{indent}}}").unwrap();
        writeln!(
            out,
            "{indent}__sf_ordered.sort_by(|(left, _), (right, _)| {{"
        )
        .unwrap();
        let mut comparisons = order.iter().enumerate().map(|(index, key)| {
            let (first, second) = if key.value.descending {
                ("right", "left")
            } else {
                ("left", "right")
            };
            format!("{first}.{index}.cmp(&{second}.{index})")
        });
        writeln!(out, "{nested}{}", comparisons.next().unwrap()).unwrap();
        for comparison in comparisons {
            writeln!(out, "{nested}    .then_with(|| {comparison})").unwrap();
        }
        writeln!(out, "{indent}}});\n{indent}let __sf_selected = __sf_ordered.into_iter().map(|(_, index)| index);").unwrap();
    }

    fn vector_scan(
        &self,
        source: &plan::ScanSource,
        projection: &plan::Projection,
        parameters: &[Spanned<Binding>],
        indent: &str,
    ) -> String {
        let binding = projection.binding.as_ref();
        let mut out = String::from("{\n");
        let inner = format!("{indent}    ");
        let storage = match source {
            plan::ScanSource::Table(table) => {
                format!("self.{}", table_name(table.value))
            }
            plan::ScanSource::Sequence(value) => self
                .sequence_storage(&mut out, value, parameters, &inner)
                .into(),
        };
        self.select_indices(
            &mut out,
            &storage,
            binding,
            projection.filter.as_deref(),
            parameters,
            &inner,
        );
        self.order_indices(
            &mut out,
            &storage,
            binding,
            &projection.order,
            parameters,
            &inner,
        );
        if let Some(first) = &projection.first {
            let body = format!("{inner}    ");
            let winner = match first {
                First::ByKeys(keys) => {
                    if let [order] = keys.as_slice() {
                        let comparison =
                            if order.value.descending { ">" } else { "<" };
                        writeln!(out, "{inner}let mut __sf_best = None;\n{inner}for __sf_index in __sf_selected {{").unwrap();
                        Self::bind_index(&mut out, &storage, binding, &body);
                        let key =
                            self.value(&order.value.value, parameters, &body);
                        writeln!(out, "{body}let __sf_key = {key};\n{body}if __sf_best.as_ref().map_or(true, |(_, key)| &__sf_key {comparison} key) {{\n{body}    __sf_best = Some((__sf_index, __sf_key));\n{body}}}\n{inner}}}").unwrap();
                        "__sf_best.map(|(index, _)| index)"
                    } else {
                        self.order_indices(
                            &mut out, &storage, binding, keys, parameters,
                            &inner,
                        );
                        "__sf_selected.into_iter().next()"
                    }
                }
                First::InSequence(end) => match end.value {
                    SequenceEnd::Front => "__sf_selected.into_iter().next()",
                    SequenceEnd::Back => {
                        "__sf_selected.into_iter().next_back()"
                    }
                },
            };
            writeln!(out, "{inner}if let Some(__sf_index) = {winner} {{")
                .unwrap();
            Self::bind_index(&mut out, &storage, binding, &body);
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
            Self::bind_index(&mut out, &storage, binding, &arm);
            let value = self.value(&projection.value, parameters, &arm);
            writeln!(out, "{arm}Some({value})\n{inner}    }}").unwrap();
            writeln!(out, "{inner}    _ => return Err(Error::MultipleMatches {{ span: {} }}),\n{inner}}}", span_literal(&selector.span)).unwrap();
        } else {
            let body = format!("{inner}    ");
            writeln!(out, "{inner}let mut __sf_out = ::std::vec::Vec::with_capacity(__sf_selected.len());").unwrap();
            writeln!(out, "{inner}for __sf_index in __sf_selected {{").unwrap();
            Self::bind_index(&mut out, &storage, binding, &body);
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

    fn let_binding(
        &self,
        out: &mut String,
        binding: &Let<ValueOp>,
        parameters: &[Spanned<Binding>],
        indent: &str,
    ) {
        let value = self.value(&binding.value, parameters, indent);
        writeln!(out, "{indent}let {} = {value};", binding_name(binding.id))
            .unwrap();
    }

    fn value(
        &self,
        op: &ValueOp,
        parameters: &[Spanned<Binding>],
        indent: &str,
    ) -> String {
        match &op.value.kind {
            ValueKind::Local(id) => owned(local(*id, parameters), &op.value.ty),
            ValueKind::Body(body) => {
                let mut out = String::from("{\n");
                let inner = format!("{indent}    ");
                for binding in &body.bindings {
                    self.let_binding(
                        &mut out,
                        &binding.value,
                        parameters,
                        &inner,
                    );
                }
                let result = self.value(&body.result, parameters, &inner);
                write!(out, "{inner}{result}\n{indent}}}").unwrap();
                out
            }
            ValueKind::Compute(operation) => {
                let render = |arg| self.value(arg, parameters, indent);
                let operand = |value: &ValueOp, parent: Precedence| {
                    let rendered = self.value(value, parameters, indent);
                    let group = match &value.value.kind {
                        // Rust requires parentheses around nested comparisons.
                        ValueKind::Compute(
                            Compute::Equal(..)
                            | Compute::NotEqual(..)
                            | Compute::Greater(..)
                            | Compute::GreaterEqual(..)
                            | Compute::Less(..)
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
                    Compute::NotEqual(a, b) => {
                        infix(a, b, "!=", Precedence::Comparison)
                    }
                    Compute::Not(value) => format!("!({})", render(value)),
                    Compute::Some(value) => format!("Some({})", render(value)),
                    Compute::Specialize { value, .. } => {
                        format!("::core::convert::identity({})", render(value))
                    }
                    Compute::EnumMember { enumeration, member } => {
                        format!("{}::{}", self.ty(&Type::Named(enumeration.value)), ident(&member.value))
                    }
                    Compute::Add(a, b) => format!(
                        "({}).checked_add({}).ok_or(Error::IntegerOverflow {{ span: {} }})?",
                        render(a),
                        render(b),
                        span_literal(&op.span)
                    ),
                    Compute::Greater(a, b) => {
                        infix(a, b, ">", Precedence::Comparison)
                    }
                    Compute::GreaterEqual(a, b) => {
                        infix(a, b, ">=", Precedence::Comparison)
                    }
                    Compute::Less(a, b) => {
                        infix(a, b, "<", Precedence::Comparison)
                    }
                    Compute::In(value, sequence) => format!(
                        "{{ let __sf_member = {}; ({}).contains(&__sf_member) }}",
                        render(value),
                        render(sequence),
                    ),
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
                    Compute::Exists(value) => match self.underlying_type(&value.value.ty) {
                        Type::Seq(_) => format!("!({}).is_empty()", render(value)),
                        Type::Optional(_) => format!("({}).is_some()", render(value)),
                        Type::Ref(table) => {
                            let exists = self.reference_exists(*table, "__sf_reference");
                            format!("{{ let __sf_reference = {}; {exists} }}", render(value))
                        }
                        _ => unreachable!("verified exists operand"),
                    },
                    Compute::CountSequence(value) => format!(
                        "u64::try_from(({}).len()).map_err(|_| Error::CountOverflow {{ span: {} }})?",
                        render(value),
                        span_literal(&op.span)
                    ),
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
            ValueKind::Count(selection) | ValueKind::ExistsRows(selection) => {
                let mut out = String::from("{\n");
                let inner = format!("{indent}    ");
                let source = &selection.source.value;
                let storage = match source {
                    SelectSource::Table(scan) => {
                        format!("self.{}", table_name(scan.table.value))
                    }
                    SelectSource::Sequence { value, .. } => self
                        .sequence_storage(&mut out, value, parameters, &inner)
                        .into(),
                };
                self.select_indices(
                    &mut out,
                    &storage,
                    source.binding(),
                    selection.filter.as_deref(),
                    parameters,
                    &inner,
                );
                if matches!(op.value.kind, ValueKind::ExistsRows(_)) {
                    writeln!(out, "{inner}!__sf_selected.is_empty()").unwrap();
                } else {
                    writeln!(out, "{inner}u64::try_from(__sf_selected.len()).map_err(|_| Error::CountOverflow {{ span: {} }})?", span_literal(&op.span)).unwrap();
                }
                write!(out, "{indent}}}").unwrap();
                out
            }
            ValueKind::Literal(literal) => {
                render::literal(literal, || self.ty(&op.value.ty))
            }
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
            ValueKind::LoadRefSlot { base, slot } => {
                let Type::Ref(table) = base.value.ty else {
                    unreachable!("verified reference slot base")
                };
                let field = self.slot(table, slot.value);
                let identity = self
                    .identity_field(table)
                    .expect("verified identity field");
                let table_label = &self.declarations[&table].name.value;
                let rows = table_name(table);
                let identity = ident(&identity.name.value);
                let span = span_literal(&op.span);
                let inner = format!("{indent}    ");
                let reference = self.value(base, parameters, &inner);
                let value = owned(
                    format!("__sf_target.{}", ident(&field.name.value)),
                    &field.ty.value,
                );
                format!(
                    "{{\n{inner}let __sf_reference = {reference};\n\
                     {inner}let __sf_target = self.{rows}.iter().find(|row| row.{identity} == __sf_reference)\n\
                     {inner}    .ok_or(Error::MissingTarget {{ table: {table_label:?}, span: {span} }})?;\n\
                     {inner}{value}\n{indent}}}"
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
                render::construct(
                    &ident(&decl.name.value),
                    fields.iter().map(|input| {
                        let field =
                            self.field(record.value, input.value.field.value);
                        (
                            field.name.value.as_str(),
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

    fn fields(&self, id: DeclId) -> &[Spanned<Field>] {
        match &self.declarations[&id].kind {
            DeclKind::Record(fields) => fields,
            DeclKind::Enum(_) => &[],
            DeclKind::Table(layout) => &layout.slots,
            _ => unreachable!("verified data declaration"),
        }
    }

    fn ty(&self, ty: &Type) -> String {
        match ty {
            Type::Scalar(Scalar::Text) => "::std::vec::Vec<u8>".into(),
            Type::Scalar(scalar) => scalar.name().into(),
            Type::Named(id) => format!(
                "{}{}",
                ident(&self.declarations[id].name.value),
                type_arguments(self.opaques_in(*id))
            ),
            Type::Opaque(id) => opaque_parameter(*id),
            Type::Row(id) => format!(
                "{}{}",
                row_type(*id),
                type_arguments(self.opaques_in(*id))
            ),
            Type::Seq(element) => {
                format!("::std::vec::Vec<{}>", self.ty(element))
            }
            Type::Optional(element) => {
                format!("::core::option::Option<{}>", self.ty(element))
            }
            Type::Ref(table) => ref_type(*table),
        }
    }

    fn underlying_type<'ty>(&'ty self, ty: &'ty Type) -> &'ty Type {
        self.catalog
            .underlying_type(ty, &None)
            .expect("verified plan type")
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

fn copy_binding_prefix(binding: &Spanned<Binding>) -> &str {
    match &binding.value.ty.value {
        Type::Scalar(scalar) if *scalar != Scalar::Text => "&",
        Type::Ref(_) => "&",
        _ => "",
    }
}

fn owned(place: String, ty: &Type) -> String {
    match ty {
        Type::Scalar(scalar) if *scalar != Scalar::Text => place,
        Type::Ref(_) => place,
        _ => format!("{place}.clone()"),
    }
}

fn type_parameters(opaques: &[DeclId]) -> String {
    generic_list(
        opaques.iter().map(|&id| {
            format!("{}: ::core::clone::Clone", opaque_parameter(id))
        }),
    )
}

fn type_arguments(opaques: &[DeclId]) -> String {
    generic_list(opaques.iter().copied().map(opaque_parameter))
}

fn generic_list(items: impl Iterator<Item = String>) -> String {
    let items: Vec<_> = items.collect();
    if items.is_empty() {
        String::new()
    } else {
        format!("<{}>", items.join(", "))
    }
}

fn argument_names(parameters: &[Spanned<Binding>]) -> String {
    parameters
        .iter()
        .map(|param| ident(&param.value.name.value))
        .collect::<Vec<_>>()
        .join(", ")
}

const STORE_ID_DEFAULT: &str = r#"    fn default() -> Self {
        use ::std::sync::atomic::{AtomicU64, Ordering};
        static NEXT_STORE: AtomicU64 = AtomicU64::new(0);
        Self(NEXT_STORE.fetch_update(Ordering::Relaxed, Ordering::Relaxed, |id| id.checked_add(1))
            .expect("store identity space exhausted"))
    }
}

"#;
