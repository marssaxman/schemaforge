use std::collections::{HashMap, HashSet};

use crate::ir::ast::Spanned;
use crate::ir::schema::catalog::{find_field, Catalog, DataKind, Entry};
use crate::ir::schema::{
    Binding, DeclId, Diagnostic, Field, Literal, LocalId, Scalar, Scan, Type,
};

use super::types::*;
use crate::passes::resolve_schema::compute_type;

/// Check physical addresses, typed values, and operation signatures.
pub fn verify(plan: &PlanIr) -> Result<(), Diagnostic> {
    let catalog = Catalog::new(plan.declarations.iter().map(|decl| {
        let kind = match &decl.value.kind {
            DeclKind::Record(fields) => DataKind::Record(fields),
            DeclKind::Table(layout) => DataKind::Table(&layout.slots),
            DeclKind::Proc { .. } => DataKind::Operation,
            DeclKind::Query {
                parameters, result, ..
            } => DataKind::Query(parameters, result),
        };
        Entry {
            id: decl.value.id,
            name: &decl.value.name,
            kind,
        }
    }))?;
    let constrained = plan
        .declarations
        .iter()
        .filter_map(|decl| match &decl.value.kind {
            DeclKind::Table(layout) if !layout.unique.is_empty() => {
                Some(decl.value.id)
            }
            _ => None,
        })
        .collect();
    let verifier = Verifier {
        catalog,
        constrained,
    };
    for decl in &plan.declarations {
        verifier.declaration(&decl.value.kind)?;
    }
    Ok(())
}

struct Verifier<'a> {
    catalog: Catalog<'a>,
    constrained: HashSet<DeclId>,
}

#[derive(Default)]
struct Scope {
    bindings: HashMap<LocalId, Binding>,
    used: HashSet<LocalId>,
}

impl Verifier<'_> {
    fn declaration(&self, kind: &DeclKind) -> Result<(), Diagnostic> {
        match kind {
            DeclKind::Record(_) => Ok(()),
            DeclKind::Table(layout) => {
                if let Some(field) =
                    layout.slots.iter().find(|field| field.value.identity)
                {
                    return Err(Diagnostic::new(
                        "the vector layout does not support table identities",
                        &field.value.name.span,
                    ));
                }
                for clause in &layout.unique {
                    if clause.value.is_empty() {
                        return Err(Diagnostic::new(
                            "a unique constraint needs a slot",
                            &clause.span,
                        ));
                    }
                    for slot in &clause.value {
                        let field = field_at_slot(&layout.slots, slot)?;
                        self.catalog
                            .equality_type(&field.ty.value, &slot.span)?;
                    }
                }
                Ok(())
            }
            DeclKind::Query {
                parameters,
                result,
                body,
            } => {
                let mut scope = self.parameters(parameters)?;
                self.catalog.valid_type(&result.value, &result.span)?;
                self.result(body, result, &mut scope)
            }
            DeclKind::Proc {
                transactional,
                parameters,
                result,
                body,
            } => {
                if !transactional
                    && requires_transaction(&body.value, |id| {
                        self.constrained.contains(&id)
                    })
                {
                    return Err(Diagnostic::new(
                        "editing proc requires a transaction",
                        &body.span,
                    ));
                }
                let mut scope = self.parameters(parameters)?;
                if let Some(result) = result {
                    self.catalog.valid_type(&result.value, &result.span)?;
                }
                let mut returned = false;
                for statement in &body.value {
                    match &statement.value {
                        Statement::Let(local) => {
                            self.value(&local.value, &mut scope)?;
                            if let Some(ty) = &local.annotation {
                                self.catalog.expect_type(
                                    &ty.value,
                                    &local.value.value.ty,
                                    &local.value.span,
                                )?;
                            }
                            scope.bind(&Spanned {
                                value: Binding {
                                    id: local.id,
                                    name: local.name.clone(),
                                    ty: Spanned::new(
                                        local.value.value.ty.clone(),
                                    ),
                                },
                                span: statement.span.clone(),
                            })?;
                        }
                        Statement::Update { rows, inputs } => {
                            let table = &rows.source.value.table;
                            self.enter_rows(&rows.source, &mut scope)?;
                            self.filter(&rows.filter, &mut scope)?;
                            self.writes(table, inputs, &mut scope, false)?;
                            scope.leave_row(rows.source.value.binding.as_ref());
                        }
                        Statement::Append(append) => {
                            self.append(append, &mut scope)?
                        }
                        Statement::Return(value) => {
                            returned = true;
                            match (value, result) {
                                (Some(value), Some(result)) => {
                                    self.result(value, result, &mut scope)?
                                }
                                (None, None) => {}
                                _ => return Err(Diagnostic::new(
                                    "return does not match procedure result",
                                    &statement.span,
                                )),
                            }
                        }
                    }
                }
                if result.is_some() && !returned {
                    return Err(Diagnostic::new(
                        "missing procedure return",
                        &body.span,
                    ));
                }
                Ok(())
            }
        }
    }

    fn parameters(
        &self,
        parameters: &[Spanned<Binding>],
    ) -> Result<Scope, Diagnostic> {
        let mut scope = Scope::default();
        let mut names = HashSet::new();
        for param in parameters {
            if !names.insert(&param.value.name.value) {
                return Err(Diagnostic::new(
                    "duplicate parameter name",
                    &param.value.name.span,
                ));
            }
            self.catalog
                .valid_type(&param.value.ty.value, &param.value.ty.span)?;
            scope.bind(param)?;
        }
        Ok(scope)
    }

    fn result(
        &self,
        value: &ValueOp,
        result: &Spanned<Type>,
        scope: &mut Scope,
    ) -> Result<(), Diagnostic> {
        self.value(value, scope)?;
        self.catalog
            .expect_type(&result.value, &value.value.ty, &value.span)
            .map_err(|err| err.with_related(&result.span))
    }

    fn append(
        &self,
        append: &Append,
        scope: &mut Scope,
    ) -> Result<(), Diagnostic> {
        self.writes(&append.table, &append.inputs, scope, true)
    }

    fn writes(
        &self,
        table: &Spanned<DeclId>,
        inputs: &[Spanned<SlotValue>],
        scope: &mut Scope,
        complete: bool,
    ) -> Result<(), Diagnostic> {
        let fields = self.catalog.table(table.value, &table.span)?;
        if !complete && inputs.is_empty() {
            return Err(Diagnostic::new(
                "an update needs a slot assignment",
                &table.span,
            ));
        }
        let mut seen = HashMap::new();
        for input in inputs {
            let slot = &input.value.slot;
            let field = field_at_slot(fields, slot)?;
            if let Some(previous) = seen.insert(slot.value, &slot.span) {
                return Err(Diagnostic::new(
                    "duplicate append slot",
                    &slot.span,
                )
                .with_related(previous));
            }
            self.result(&input.value.value, &field.ty, scope)?;
        }
        if complete && seen.len() != fields.len() {
            return Err(Diagnostic::new(
                "append must supply every layout slot",
                &table.span,
            ));
        }
        Ok(())
    }

    fn enter_rows(
        &self,
        source: &Spanned<Scan>,
        scope: &mut Scope,
    ) -> Result<(), Diagnostic> {
        let table = &source.value.table;
        self.catalog.table(table.value, &table.span)?;
        if let Some(binding) = &source.value.binding {
            self.catalog.expect_type(
                &Type::Row(table.value),
                &binding.value.ty.value,
                &binding.span,
            )?;
            scope.bind(binding)?;
        }
        Ok(())
    }

    fn filter(
        &self,
        input: &Option<Box<ValueOp>>,
        scope: &mut Scope,
    ) -> Result<(), Diagnostic> {
        if let Some(filter) = input {
            self.value(filter, scope)?;
            self.catalog.expect_type(
                &Type::Scalar(Scalar::Bool),
                &filter.value.ty,
                &filter.span,
            )?;
        }
        Ok(())
    }

    fn value(&self, op: &ValueOp, scope: &mut Scope) -> Result<(), Diagnostic> {
        let ty = &op.value.ty;
        match &op.value.kind {
            ValueKind::Compute(compute) => {
                for input in compute.inputs() {
                    self.value(input, scope)?;
                }
                let expected = compute_type(
                    &self.catalog,
                    compute,
                    |value| (&value.value.ty, &value.span),
                    &op.span,
                )?;
                self.catalog.expect_type(&expected, ty, &op.span)
            }
            ValueKind::Count(rows) => {
                self.enter_rows(&rows.source, scope)?;
                self.filter(&rows.filter, scope)?;
                scope.leave_row(rows.source.value.binding.as_ref());
                self.catalog.expect_type(
                    &Type::Scalar(Scalar::U64),
                    ty,
                    &op.span,
                )
            }
            ValueKind::Local(id) => {
                let bound = scope.bindings.get(id).ok_or_else(|| {
                    Diagnostic::new(
                        format!(
                            "local ID {} is outside its binding scope",
                            id.0
                        ),
                        &op.span,
                    )
                })?;
                self.catalog
                    .expect_type(&bound.ty.value, ty, &op.span)
                    .map_err(|err| err.with_related(&bound.ty.span))
            }
            ValueKind::Literal(literal) => {
                let valid = match (literal, ty) {
                    (Literal::Integer(value), Type::Scalar(scalar)) => scalar
                        .max_unsigned_literal()
                        .is_some_and(|max| *value <= max),
                    (Literal::Bool(_), Type::Scalar(Scalar::Bool))
                    | (Literal::Text(_), Type::Scalar(Scalar::Text)) => true,
                    _ => false,
                };
                if !valid {
                    return Err(Diagnostic::new(
                        "literal does not fit its type",
                        &op.span,
                    ));
                }
                Ok(())
            }
            ValueKind::LoadSlot { base, slot } => {
                self.value(base, scope)?;
                let Type::Row(table) = base.value.ty else {
                    return Err(Diagnostic::new(
                        "slot load requires a table row",
                        &base.span,
                    ));
                };
                let fields = self.catalog.table(table, &base.span)?;
                let field = field_at_slot(fields, slot)?;
                self.catalog
                    .expect_type(&field.ty.value, ty, &op.span)
                    .map_err(|err| err.with_related(&field.ty.span))
            }
            ValueKind::ReadField { base, field } => {
                self.value(base, scope)?;
                let Type::Named(record) = base.value.ty else {
                    return Err(Diagnostic::new(
                        "field read requires a named record",
                        &base.span,
                    ));
                };
                let fields = self.catalog.record(record, &base.span)?;
                let field = find_field(fields, field)?;
                self.catalog
                    .expect_type(&field.ty.value, ty, &op.span)
                    .map_err(|err| err.with_related(&field.ty.span))
            }
            ValueKind::Construct { record, fields } => {
                let declared =
                    self.catalog.record(record.value, &record.span)?;
                let mut seen = HashMap::new();
                for input in fields {
                    let id = &input.value.field;
                    let field = find_field(declared, id)?;
                    if let Some(previous) = seen.insert(id.value, &id.span) {
                        return Err(Diagnostic::new(
                            "duplicate record initializer",
                            &id.span,
                        )
                        .with_related(previous));
                    }
                    self.result(&input.value.value, &field.ty, scope)?;
                }
                if seen.len() != declared.len() {
                    return Err(Diagnostic::new(
                        "record construction must supply every field",
                        &record.span,
                    ));
                }
                self.catalog.expect_type(
                    &Type::Named(record.value),
                    ty,
                    &op.span,
                )
            }
            ValueKind::VectorScan { source, projection } => {
                let table = &source.value.table;
                self.catalog.table(table.value, &table.span)?;
                if let Some(binding) = &projection.value.binding {
                    self.catalog.expect_type(
                        &Type::Row(table.value),
                        &binding.value.ty.value,
                        &binding.span,
                    )?;
                    scope.bind(binding)?;
                }
                self.filter(&projection.value.filter, scope)?;
                self.value(&projection.value.value, scope)?;
                if let Some(binding) = &projection.value.binding {
                    scope.bindings.remove(&binding.value.id);
                }
                let element = projection.value.value.value.ty.clone();
                let element = Box::new(element);
                let expected = if projection.value.maybe_one.is_some() {
                    Type::Optional(element)
                } else {
                    Type::Seq(element)
                };
                self.catalog.expect_type(&expected, ty, &op.span)
            }
        }
    }
}

impl Scope {
    fn leave_row(&mut self, binding: Option<&Spanned<Binding>>) {
        if let Some(binding) = binding {
            self.bindings.remove(&binding.value.id);
        }
    }

    fn bind(&mut self, binding: &Spanned<Binding>) -> Result<(), Diagnostic> {
        if !self.used.insert(binding.value.id) {
            return Err(Diagnostic::new(
                "duplicate local ID in operation",
                &binding.span,
            ));
        }
        self.bindings
            .insert(binding.value.id, binding.value.clone());
        Ok(())
    }
}

fn field_at_slot<'a>(
    fields: &'a [Spanned<Field>],
    slot: &Spanned<Slot>,
) -> Result<&'a Field, Diagnostic> {
    usize::try_from(slot.value.0)
        .ok()
        .and_then(|index| fields.get(index))
        .map(|field| &field.value)
        .ok_or_else(|| {
            Diagnostic::new(
                format!("unknown layout slot {}", slot.value.0),
                &slot.span,
            )
        })
}
