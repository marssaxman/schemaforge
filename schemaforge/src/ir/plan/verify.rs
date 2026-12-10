use std::collections::{HashMap, HashSet};

use crate::ir::ast::Spanned;
use crate::ir::schema::catalog::{find_field, Catalog, DataKind, Entry};
use crate::ir::schema::{
    Binding, Diagnostic, Field, Literal, LocalId, Scalar, Type,
};

use super::types::*;

/// Check physical addresses, typed values, and operation signatures.
pub fn verify(plan: &PlanIr) -> Result<(), Diagnostic> {
    let catalog = Catalog::new(plan.declarations.iter().map(|decl| {
        let kind = match &decl.value.kind {
            DeclKind::Record(fields) => DataKind::Record(fields),
            DeclKind::Table(layout) => DataKind::Table(&layout.slots),
            DeclKind::Proc { .. } | DeclKind::Query { .. } => {
                DataKind::Operation
            }
        };
        Entry {
            id: decl.value.id,
            name: &decl.value.name,
            kind,
        }
    }))?;
    let verifier = Verifier { catalog };
    for decl in &plan.declarations {
        verifier.declaration(&decl.value.kind)?;
    }
    Ok(())
}

struct Verifier<'a> {
    catalog: Catalog<'a>,
}

#[derive(Default)]
struct Scope<'a> {
    bindings: HashMap<LocalId, &'a Binding>,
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
                parameters,
                result,
                body,
            } => {
                let mut scope = self.parameters(parameters)?;
                if let Some(result) = result {
                    self.catalog.valid_type(&result.value, &result.span)?;
                }
                let mut returned = false;
                for statement in &body.value {
                    match &statement.value {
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

    fn parameters<'a>(
        &self,
        parameters: &'a [Spanned<Binding>],
    ) -> Result<Scope<'a>, Diagnostic> {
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

    fn result<'a>(
        &self,
        value: &'a ValueOp,
        result: &Spanned<Type>,
        scope: &mut Scope<'a>,
    ) -> Result<(), Diagnostic> {
        self.value(value, scope)?;
        self.catalog
            .expect_type(&result.value, &value.value.ty, &value.span)
            .map_err(|err| err.with_related(&result.span))
    }

    fn append<'a>(
        &self,
        append: &'a Append,
        scope: &mut Scope<'a>,
    ) -> Result<(), Diagnostic> {
        let fields =
            self.catalog.table(append.table.value, &append.table.span)?;
        let mut seen = HashMap::new();
        for input in &append.inputs {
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
        if seen.len() != fields.len() {
            return Err(Diagnostic::new(
                "append must supply every layout slot",
                &append.table.span,
            ));
        }
        Ok(())
    }

    fn value<'a>(
        &self,
        op: &'a ValueOp,
        scope: &mut Scope<'a>,
    ) -> Result<(), Diagnostic> {
        let ty = &op.value.ty;
        match &op.value.kind {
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
                self.value(&projection.value.value, scope)?;
                if let Some(binding) = &projection.value.binding {
                    scope.bindings.remove(&binding.value.id);
                }
                let element = projection.value.value.value.ty.clone();
                self.catalog.expect_type(
                    &Type::Seq(Box::new(element)),
                    ty,
                    &op.span,
                )
            }
        }
    }
}

impl<'a> Scope<'a> {
    fn bind(
        &mut self,
        binding: &'a Spanned<Binding>,
    ) -> Result<(), Diagnostic> {
        if !self.used.insert(binding.value.id) {
            return Err(Diagnostic::new(
                "duplicate local ID in operation",
                &binding.span,
            ));
        }
        self.bindings.insert(binding.value.id, &binding.value);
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
