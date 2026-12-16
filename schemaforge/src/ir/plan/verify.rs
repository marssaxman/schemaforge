use std::collections::{HashMap, HashSet};

use crate::ir::ast::Spanned;
use crate::ir::schema::catalog::{find_field, Catalog, DataKind, Entry};
use crate::ir::schema::{
    Binding, DeclId, Diagnostic, Field, First, Let, LocalId, Scalar, Scan,
    SelectSource, Type,
};

use super::types::*;
use crate::passes::resolve_schema::compute_type;

/// Check physical addresses, typed values, and operation signatures.
pub fn verify(plan: &PlanIr) -> Result<(), Diagnostic> {
    let catalog = Catalog::new(plan.declarations.iter().map(|decl| {
        let kind = match &decl.value.kind {
            DeclKind::Record(fields) => DataKind::Record(fields),
            DeclKind::Enum(members) => DataKind::Enum(members),
            DeclKind::Specialization(base) => DataKind::Specialization(base),
            DeclKind::Opaque => DataKind::Opaque,
            DeclKind::Table(layout) => DataKind::Table(&layout.slots),
            DeclKind::Proc { parameters, .. } => DataKind::Proc(parameters),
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
    let transactional_appends = plan
        .declarations
        .iter()
        .filter_map(|decl| match &decl.value.kind {
            DeclKind::Table(layout) if layout.transactional_append() => {
                Some(decl.value.id)
            }
            _ => None,
        })
        .collect();
    let verifier = Verifier {
        catalog,
        transactional_appends,
    };
    for decl in &plan.declarations {
        verifier.declaration(&decl.value.kind)?;
    }
    Ok(())
}

struct Verifier<'a> {
    catalog: Catalog<'a>,
    transactional_appends: HashSet<DeclId>,
}

#[derive(Default)]
struct Scope {
    bindings: HashMap<LocalId, Binding>,
    used: HashSet<LocalId>,
}

impl Verifier<'_> {
    fn declaration(&self, kind: &DeclKind) -> Result<(), Diagnostic> {
        match kind {
            DeclKind::Record(_)
            | DeclKind::Enum(_)
            | DeclKind::Specialization(_)
            | DeclKind::Opaque => Ok(()),
            DeclKind::Table(layout) => {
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
                        self.transactional_appends.contains(&id)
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
                let returns =
                    self.block(&body.value, result.as_ref(), &mut scope)?;
                if result.is_some() && !returns {
                    return Err(Diagnostic::new(
                        "missing procedure return",
                        &body.span,
                    ));
                }
                Ok(())
            }
        }
    }

    fn block(
        &self,
        statements: &[Spanned<Statement>],
        result: Option<&Spanned<Type>>,
        scope: &mut Scope,
    ) -> Result<bool, Diagnostic> {
        let mut returns = false;
        for statement in statements {
            match &statement.value {
                Statement::If(branch) => {
                    let value = &branch.condition;
                    self.value(value, scope)?;
                    self.catalog.expect_type(
                        &Type::Scalar(Scalar::Bool),
                        &value.value.ty,
                        &value.span,
                    )?;
                    let yes =
                        self.block(&branch.then_block.value, result, scope)?;
                    let no = branch
                        .else_block
                        .as_ref()
                        .map(|block| self.block(&block.value, result, scope))
                        .transpose()?
                        .unwrap_or(false);
                    returns |= yes && no;
                }
                Statement::Assert(value) => {
                    self.value(value, scope)?;
                    self.catalog.expect_type(
                        &Type::Scalar(Scalar::Bool),
                        &value.value.ty,
                        &value.span,
                    )?;
                }
                Statement::Call(call) => {
                    let parameters = self
                        .catalog
                        .procedure(&call.procedure, call.arguments.len())?;
                    for (value, parameter) in
                        call.arguments.iter().zip(parameters)
                    {
                        self.value(value, scope)?;
                        self.catalog.expect_type(
                            &parameter.value.ty.value,
                            &value.value.ty,
                            &value.span,
                        )?;
                    }
                }
                Statement::Let(local) => {
                    self.let_binding(local, &statement.span, scope)?;
                }
                Statement::LetTake(local) => {
                    let ty = self.take(&local.value.value, scope)?;
                    if let Some(annotation) = &local.annotation {
                        self.catalog.expect_type(
                            &annotation.value,
                            &ty,
                            &annotation.span,
                        )?;
                    }
                    scope.bind(&Spanned {
                        value: Binding {
                            id: local.id,
                            name: local.name.clone(),
                            ty: Spanned::new(ty),
                        },
                        span: statement.span.clone(),
                    })?;
                }
                Statement::LetInsert(local) => {
                    let append = &local.value.value;
                    self.append(append, scope)?;
                    let ty = Type::Ref(append.table.value);
                    self.catalog.valid_type(&ty, &append.table.span)?;
                    if let Some(annotation) = &local.annotation {
                        self.catalog.expect_type(
                            &annotation.value,
                            &ty,
                            &annotation.span,
                        )?;
                    }
                    scope.bind(&Spanned {
                        value: Binding {
                            id: local.id,
                            name: local.name.clone(),
                            ty: Spanned::new(ty),
                        },
                        span: statement.span.clone(),
                    })?;
                }
                Statement::Update(update) => {
                    let source = &update.rows.source.value;
                    self.enter_rows(source, scope)?;
                    self.filter(&update.rows.filter, scope)?;
                    for key in &update.order {
                        let value = &key.value.value;
                        self.value(value, scope)?;
                        self.catalog
                            .ordering_type(&value.value.ty, &value.span)?;
                    }
                    self.writes(&source.table, &update.fields, scope, false)?;
                    scope.leave_row(source.binding.as_ref());
                    if let Some(limit) = &update.limit {
                        limit.verify(|value| {
                            self.value(value, scope)?;
                            self.catalog
                                .limit_type(&value.value.ty, &value.span)
                        })?;
                    }
                }
                Statement::Delete { rows, .. } => {
                    self.enter_rows(&rows.source.value, scope)?;
                    self.filter(&rows.filter, scope)?;
                    scope.leave_row(rows.source.value.binding.as_ref());
                }
                Statement::Append(append) => self.append(append, scope)?,
                Statement::BulkInsert(bulk) => {
                    self.enter_source(&bulk.source, scope)?;
                    self.filter(&bulk.filter, scope)?;
                    self.append(&bulk.insert, scope)?;
                    scope.leave_row(bulk.source.binding());
                }
                Statement::ReturnTake(take) => {
                    let Some(result) = result else {
                        return Err(Diagnostic::new(
                            "return does not match procedure result",
                            &statement.span,
                        ));
                    };
                    let ty = self.take(&take.value, scope)?;
                    self.catalog.expect_type(&result.value, &ty, &take.span)?;
                    returns = true;
                }
                Statement::Return(value) => {
                    returns = true;
                    match (value, result) {
                        (Some(value), Some(result)) => {
                            self.result(value, result, scope)?
                        }
                        (None, None) => {}
                        _ => {
                            return Err(Diagnostic::new(
                                "return does not match procedure result",
                                &statement.span,
                            ))
                        }
                    }
                }
            }
        }

        for statement in statements {
            let id = match &statement.value {
                Statement::Let(local) => local.id,
                Statement::LetInsert(local) => local.id,
                Statement::LetTake(local) => local.id,
                _ => continue,
            };
            scope.bindings.remove(&id);
        }
        Ok(returns)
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

    fn take(
        &self,
        take: &crate::ir::schema::Take<ValueOp>,
        scope: &mut Scope,
    ) -> Result<Type, Diagnostic> {
        let source = &take.rows.source;
        if source.value.binding.is_none() {
            return Err(Diagnostic::new(
                "take requires a row binding",
                &source.span,
            ));
        }
        self.enter_rows(&source.value, scope)?;
        self.filter(&take.rows.filter, scope)?;
        for key in &take.order {
            let value = &key.value.value;
            self.value(value, scope)?;
            self.catalog.ordering_type(&value.value.ty, &value.span)?;
        }
        scope.leave_row(source.value.binding.as_ref());
        Ok(take.result_type())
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
            if field.identity {
                return Err(Diagnostic::new(
                    "cannot write a generated identity",
                    &slot.span,
                ));
            }
            if let Some(previous) = seen.insert(slot.value, &slot.span) {
                return Err(Diagnostic::new(
                    "duplicate append slot",
                    &slot.span,
                )
                .with_related(previous));
            }
            self.result(&input.value.value, &field.ty, scope)?;
        }
        if complete
            && seen.len()
                != fields.iter().filter(|field| !field.value.identity).count()
        {
            return Err(Diagnostic::new(
                "append must supply every layout slot",
                &table.span,
            ));
        }
        Ok(())
    }

    fn enter_rows(
        &self,
        source: &Scan,
        scope: &mut Scope,
    ) -> Result<(), Diagnostic> {
        let table = &source.table;
        self.catalog.table(table.value, &table.span)?;
        if let Some(binding) = &source.binding {
            self.catalog.expect_type(
                &Type::Row(table.value),
                &binding.value.ty.value,
                &binding.span,
            )?;
            scope.bind(binding)?;
        }
        Ok(())
    }

    fn enter_source(
        &self,
        source: &SelectSource<ValueOp>,
        scope: &mut Scope,
    ) -> Result<(), Diagnostic> {
        match source {
            SelectSource::Table(scan) => self.enter_rows(scan, scope),
            SelectSource::Sequence { value, binding } => {
                self.value(value, scope)?;
                self.catalog.sequence_binding(
                    &value.value.ty,
                    &value.span,
                    binding.as_ref(),
                )?;
                if let Some(binding) = binding {
                    scope.bind(binding)?;
                }
                Ok(())
            }
        }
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

    fn let_binding(
        &self,
        local: &Let<ValueOp>,
        span: &Option<std::ops::Range<usize>>,
        scope: &mut Scope,
    ) -> Result<(), Diagnostic> {
        self.value(&local.value, scope)?;
        let ty = &local.value.value.ty;
        if let Some(annotation) = &local.annotation {
            self.catalog.expect_type(
                &annotation.value,
                ty,
                &local.value.span,
            )?;
        }
        scope.bind(&Spanned {
            value: Binding {
                id: local.id,
                name: local.name.clone(),
                ty: Spanned::new(ty.clone()),
            },
            span: span.clone(),
        })
    }

    fn value(&self, op: &ValueOp, scope: &mut Scope) -> Result<(), Diagnostic> {
        let ty = &op.value.ty;
        match &op.value.kind {
            ValueKind::Body(body) => {
                for binding in &body.bindings {
                    self.let_binding(&binding.value, &binding.span, scope)?;
                }
                self.value(&body.result, scope)?;
                for binding in &body.bindings {
                    scope.bindings.remove(&binding.value.id);
                }
                self.catalog.expect_type(
                    ty,
                    &body.result.value.ty,
                    &body.result.span,
                )
            }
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
            ValueKind::Count(selection) | ValueKind::ExistsRows(selection) => {
                self.enter_source(&selection.source.value, scope)?;
                self.filter(&selection.filter, scope)?;
                scope.leave_row(selection.source.value.binding());
                self.catalog.expect_type(
                    &Type::Scalar(
                        if matches!(&op.value.kind, ValueKind::ExistsRows(_)) {
                            Scalar::Bool
                        } else {
                            Scalar::U64
                        },
                    ),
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
                if !literal.fits_type(ty) {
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
            ValueKind::LoadRefSlot { base, slot } => {
                self.value(base, scope)?;
                let Type::Ref(table) = base.value.ty else {
                    return Err(Diagnostic::new(
                        "reference slot load requires a table reference",
                        &base.span,
                    ));
                };
                self.catalog.valid_type(&base.value.ty, &base.span)?;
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
                let element = match &source.value {
                    ScanSource::Table(table) => {
                        self.catalog.table(table.value, &table.span)?;
                        Type::Row(table.value)
                    }
                    ScanSource::Sequence(input) => {
                        self.value(input, scope)?;
                        self.catalog
                            .sequence_element(&input.value.ty, &input.span)?
                            .clone()
                    }
                };
                if let Some(binding) = &projection.value.binding {
                    self.catalog.expect_type(
                        &element,
                        &binding.value.ty.value,
                        &binding.span,
                    )?;
                    scope.bind(binding)?;
                }
                self.filter(&projection.value.filter, scope)?;
                if projection.value.first.is_some()
                    && (projection.value.maybe_one.is_some()
                        || !projection.value.order.is_empty())
                {
                    return Err(Diagnostic::new(
                        "first cannot combine with maybe-one or separate sort keys",
                        &projection.span,
                    ));
                }
                if let Some(first) = &projection.value.first {
                    first.check_source(matches!(
                        source.value,
                        ScanSource::Sequence(_)
                    ))?;
                }
                for key in projection
                    .value
                    .first
                    .iter()
                    .flat_map(First::keys)
                    .chain(&projection.value.order)
                {
                    self.value(&key.value.value, scope)?;
                    self.catalog.ordering_type(
                        &key.value.value.value.ty,
                        &key.value.value.span,
                    )?;
                }
                self.value(&projection.value.value, scope)?;
                if let Some(binding) = &projection.value.binding {
                    scope.bindings.remove(&binding.value.id);
                }
                let element = projection.value.value.value.ty.clone();
                let element = Box::new(element);
                let expected = if projection.value.maybe_one.is_some()
                    || projection.value.first.is_some()
                {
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
