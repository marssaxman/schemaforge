use std::collections::{HashMap, HashSet};
use std::ops::Range;

use crate::ir::ast::Spanned;
use crate::ir::schema::catalog::{find_field, Catalog, DataKind, Entry};
use crate::ir::schema::{
    Binding, Diagnostic, Field, First, Let, LocalId, Scalar, Scan,
    SelectSource, Type,
};

use super::types::*;
use crate::passes::resolve_schema::compute_type;

type Span = Option<Range<usize>>;

/// Check IDs, types, and effects at the boundary to physical planning.
pub fn verify(ir: &LogicalIr) -> Result<(), Diagnostic> {
    let catalog = Catalog::new(ir.declarations.iter().map(|decl| {
        let kind = match &decl.value.kind {
            DeclKind::Record(fields) => DataKind::Record(fields),
            DeclKind::Enum(members) => DataKind::Enum(members),
            DeclKind::Specialization(base) => DataKind::Specialization(base),
            DeclKind::Opaque => DataKind::Opaque,
            DeclKind::Table(table) => DataKind::Table(&table.fields),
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
    let verifier = Verifier { catalog };
    for decl in &ir.declarations {
        verifier.declaration(decl)?;
    }
    Ok(())
}

struct Verifier<'a> {
    catalog: Catalog<'a>,
}

#[derive(Default)]
struct Scope {
    visible: HashMap<LocalId, Binding>,
    used: HashSet<LocalId>,
}

#[derive(Clone, Copy)]
enum Context {
    ReadOnly,
    Mutable,
}

impl Verifier<'_> {
    fn declaration(
        &self,
        decl: &Spanned<Declaration>,
    ) -> Result<(), Diagnostic> {
        match &decl.value.kind {
            DeclKind::Record(_)
            | DeclKind::Enum(_)
            | DeclKind::Specialization(_)
            | DeclKind::Opaque => Ok(()),
            DeclKind::Table(table) => {
                self.catalog.check_unique(&table.fields, &table.unique)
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
            DeclKind::Query {
                parameters,
                result,
                body,
            } => {
                let mut scope = self.parameters(parameters)?;
                self.catalog.valid_type(&result.value, &result.span)?;
                self.value(body, &mut scope, Context::ReadOnly)?;
                self.catalog
                    .expect_type(&result.value, &body.value.ty, &body.span)
                    .map_err(|err| err.with_related(&result.span))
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
        for stmt in statements {
            match &stmt.value {
                Statement::If(branch) => {
                    let value = &branch.condition;
                    self.value(value, scope, Context::Mutable)?;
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
                    self.value(value, scope, Context::Mutable)?;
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
                        self.value(value, scope, Context::Mutable)?;
                        self.catalog.expect_type(
                            &parameter.value.ty.value,
                            &value.value.ty,
                            &value.span,
                        )?;
                    }
                }
                Statement::Let(local) => {
                    self.let_binding(
                        local,
                        &stmt.span,
                        scope,
                        Context::Mutable,
                    )?;
                }
                Statement::Update(update) => {
                    let source = &update.rows.source.value;
                    let table = &source.table;
                    let members =
                        self.catalog.table(table.value, &table.span)?;
                    self.enter_rows(source, scope)?;
                    self.filter(&update.rows.filter, scope)?;
                    for key in &update.order {
                        let value = &key.value.value;
                        self.value(value, scope, Context::ReadOnly)?;
                        self.catalog
                            .ordering_type(&value.value.ty, &value.span)?;
                    }
                    self.initializers(
                        members,
                        &update.fields,
                        &table.span,
                        scope,
                        Context::ReadOnly,
                        false,
                    )?;
                    scope.leave_row(source.binding.as_ref());
                    if let Some(limit) = &update.limit {
                        limit.verify(|value| {
                            self.value(value, scope, Context::ReadOnly)?;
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
                Statement::Insert(insert) => {
                    self.insert(insert, scope)?;
                }
                Statement::BulkInsert(bulk) => {
                    self.enter_source(&bulk.source, scope)?;
                    self.filter(&bulk.filter, scope)?;
                    self.insert(&bulk.insert, scope)?;
                    scope.leave_row(bulk.source.binding());
                }
                Statement::Return(value) => {
                    returns = true;
                    match (value, result) {
                        (Some(value), Some(result)) => {
                            self.value(value, scope, Context::Mutable)?;
                            self.catalog
                                .expect_type(
                                    &result.value,
                                    &value.value.ty,
                                    &value.span,
                                )
                                .map_err(|err| {
                                    err.with_related(&result.span)
                                })?;
                        }
                        (None, None) => {}
                        _ => {
                            return Err(Diagnostic::new(
                                "return does not match procedure result",
                                &stmt.span,
                            ))
                        }
                    }
                }
            }
        }

        for statement in statements {
            let id = match &statement.value {
                Statement::Let(local) => local.id,
                _ => continue,
            };
            scope.visible.remove(&id);
        }
        Ok(returns)
    }

    fn parameters(
        &self,
        parameters: &[Spanned<Binding>],
    ) -> Result<Scope, Diagnostic> {
        let mut scope = Scope::default();
        for param in parameters {
            self.catalog
                .valid_type(&param.value.ty.value, &param.value.ty.span)?;
            scope.bind(param)?;
        }
        Ok(scope)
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
                self.value(value, scope, Context::ReadOnly)?;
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
            self.value(filter, scope, Context::ReadOnly)?;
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
        context: Context,
    ) -> Result<(), Diagnostic> {
        self.value(&local.value, scope, context)?;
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

    fn value(
        &self,
        value: &ValueOp,
        scope: &mut Scope,
        context: Context,
    ) -> Result<(), Diagnostic> {
        let ty = &value.value.ty;
        match &value.value.kind {
            ValueKind::Body(body) => {
                for binding in &body.bindings {
                    self.let_binding(
                        &binding.value,
                        &binding.span,
                        scope,
                        context,
                    )?;
                }
                self.value(&body.result, scope, context)?;
                for binding in &body.bindings {
                    scope.visible.remove(&binding.value.id);
                }
                self.catalog.expect_type(
                    ty,
                    &body.result.value.ty,
                    &body.result.span,
                )
            }
            ValueKind::Compute(compute) => {
                for input in compute.inputs() {
                    self.value(input, scope, context)?;
                }
                let expected = compute_type(
                    &self.catalog,
                    compute,
                    |value| (&value.value.ty, &value.span),
                    &value.span,
                )?;
                self.catalog.expect_type(&expected, ty, &value.span)
            }
            ValueKind::Take(take) => {
                if matches!(context, Context::ReadOnly) {
                    return Err(Diagnostic::new(
                        "take requires a mutable context",
                        &value.span,
                    ));
                }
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
                    self.value(value, scope, Context::ReadOnly)?;
                    self.catalog.ordering_type(&value.value.ty, &value.span)?;
                }
                scope.leave_row(source.value.binding.as_ref());
                self.catalog
                    .expect_type(&take.result_type(), ty, &value.span)
            }
            ValueKind::Count(selection) | ValueKind::ExistsRows(selection) => {
                self.enter_source(&selection.source.value, scope)?;
                self.filter(&selection.filter, scope)?;
                scope.leave_row(selection.source.value.binding());
                self.catalog.expect_type(
                    &Type::Scalar(
                        if matches!(&value.value.kind, ValueKind::ExistsRows(_))
                        {
                            Scalar::Bool
                        } else {
                            Scalar::U64
                        },
                    ),
                    ty,
                    &value.span,
                )
            }
            ValueKind::Local(id) => {
                let binding = scope.visible.get(id).ok_or_else(|| {
                    Diagnostic::new(
                        format!(
                            "local ID {} is outside its binding scope",
                            id.0
                        ),
                        &value.span,
                    )
                })?;
                self.catalog
                    .expect_type(&binding.ty.value, ty, &value.span)
                    .map_err(|err| err.with_related(&binding.ty.span))
            }
            ValueKind::ReadField { base, field } => {
                self.value(base, scope, context)?;
                let (_, fields) =
                    self.catalog.field_owner(&base.value.ty, &field.span)?;
                let decl = find_field(fields, field)?;
                self.catalog
                    .expect_type(&decl.ty.value, ty, &value.span)
                    .map_err(|err| err.with_related(&decl.ty.span))
            }
            ValueKind::Literal(literal) => {
                if !literal.fits_type(ty) {
                    return Err(Diagnostic::new(
                        "literal does not fit its type",
                        &value.span,
                    ));
                }
                Ok(())
            }
            ValueKind::Construct { record, fields } => {
                let members =
                    self.catalog.record(record.value, &record.span)?;
                self.initializers(
                    members,
                    fields,
                    &record.span,
                    scope,
                    context,
                    true,
                )?;
                self.catalog.expect_type(
                    &Type::Named(record.value),
                    ty,
                    &value.span,
                )
            }
            ValueKind::MaybeOne { input, .. } => {
                let element = self.stream(input, scope, false)?;
                self.catalog.expect_type(
                    &Type::Optional(Box::new(element)),
                    ty,
                    &value.span,
                )
            }
            ValueKind::First(input) => {
                let element = self.stream(input, scope, true)?;
                self.catalog.expect_type(
                    &Type::Optional(Box::new(element)),
                    ty,
                    &value.span,
                )
            }
            ValueKind::Collect(stream) => {
                let element = self.stream(stream, scope, false)?;
                self.catalog.expect_type(
                    &Type::Seq(Box::new(element)),
                    ty,
                    &value.span,
                )
            }
            ValueKind::Insert(insert) => {
                if matches!(context, Context::ReadOnly) {
                    return Err(Diagnostic::new(
                        "insert requires a mutable context",
                        &value.span,
                    ));
                }
                self.insert(insert, scope)?;
                let reference = Type::Ref(insert.table.value);
                self.catalog.valid_type(&reference, &insert.table.span)?;
                self.catalog.expect_type(&reference, ty, &value.span)
            }
        }
    }

    fn stream(
        &self,
        stream: &Spanned<Stream>,
        scope: &mut Scope,
        selecting_first: bool,
    ) -> Result<Type, Diagnostic> {
        match &stream.value {
            Stream::Scan { table } => {
                if selecting_first {
                    return Err(Diagnostic::new(
                        "first requires an ordered projection",
                        &stream.span,
                    ));
                }
                self.catalog.table(table.value, &table.span)?;
                Ok(Type::Row(table.value))
            }
            Stream::Sequence(input) => {
                if selecting_first {
                    return Err(Diagnostic::new(
                        "first requires a projection",
                        &stream.span,
                    ));
                }
                self.value(input, scope, Context::ReadOnly)?;
                Ok(self
                    .catalog
                    .sequence_element(&input.value.ty, &input.span)?
                    .clone())
            }
            Stream::Project {
                input,
                binding,
                filter,
                first,
                order,
                value,
            } => {
                let element = self.stream(input, scope, false)?;
                if let Some(binding) = binding {
                    self.catalog.expect_type(
                        &element,
                        &binding.value.ty.value,
                        &binding.span,
                    )?;
                    scope.bind(binding)?;
                }
                self.filter(filter, scope)?;
                if selecting_first != first.is_some()
                    || (first.is_some() && !order.is_empty())
                {
                    return Err(Diagnostic::new(
                        "first requires a matching selector and no separate sort keys",
                        &stream.span,
                    ));
                }
                if let Some(first) = first {
                    first.check_source(matches!(
                        input.value,
                        Stream::Sequence(_)
                    ))?;
                }
                for key in first.iter().flat_map(First::keys).chain(order) {
                    self.value(&key.value.value, scope, Context::ReadOnly)?;
                    self.catalog.ordering_type(
                        &key.value.value.value.ty,
                        &key.value.value.span,
                    )?;
                }
                self.value(value, scope, Context::ReadOnly)?;
                if let Some(binding) = binding {
                    scope.visible.remove(&binding.value.id);
                }
                Ok(value.value.ty.clone())
            }
        }
    }

    fn insert(
        &self,
        insert: &Insert,
        scope: &mut Scope,
    ) -> Result<(), Diagnostic> {
        let fields =
            self.catalog.table(insert.table.value, &insert.table.span)?;
        self.initializers(
            fields,
            &insert.fields,
            &insert.table.span,
            scope,
            Context::ReadOnly,
            true,
        )
    }

    fn initializers(
        &self,
        fields: &[Spanned<Field>],
        inputs: &[Spanned<FieldValue>],
        span: &Span,
        scope: &mut Scope,
        context: Context,
        complete: bool,
    ) -> Result<(), Diagnostic> {
        if !complete && inputs.is_empty() {
            return Err(Diagnostic::new(
                "an update needs a field assignment",
                span,
            ));
        }
        let mut initialized = HashMap::new();
        for input in inputs {
            let field = &input.value.field;
            let decl = find_field(fields, field)?;
            if decl.identity {
                return Err(Diagnostic::new(
                    "cannot initialize a generated identity",
                    &field.span,
                )
                .with_related(&decl.name.span));
            }
            if let Some(previous) = initialized.insert(field.value, &field.span)
            {
                return Err(Diagnostic::new(
                    "duplicate field initializer",
                    &field.span,
                )
                .with_related(previous));
            }
            let value = &input.value.value;
            self.value(value, scope, context)?;
            self.catalog
                .expect_type(&decl.ty.value, &value.value.ty, &value.span)
                .map_err(|err| err.with_related(&decl.ty.span))?;
        }
        if let Some(field) = fields.iter().find(|field| {
            complete
                && !field.value.identity
                && !initialized.contains_key(&field.value.id)
        }) {
            return Err(Diagnostic::new(
                format!("missing initializer for {}", field.value.name.value),
                span,
            )
            .with_related(&field.value.name.span));
        }
        Ok(())
    }
}

impl Scope {
    fn leave_row(&mut self, binding: Option<&Spanned<Binding>>) {
        if let Some(binding) = binding {
            self.visible.remove(&binding.value.id);
        }
    }

    fn bind(&mut self, binding: &Spanned<Binding>) -> Result<(), Diagnostic> {
        if !self.used.insert(binding.value.id) {
            return Err(Diagnostic::new(
                "duplicate local ID in operation",
                &binding.span,
            ));
        }
        if let Some(previous) = self
            .visible
            .values()
            .find(|local| local.name.value == binding.value.name.value)
        {
            return Err(Diagnostic::new(
                "duplicate binding name",
                &binding.value.name.span,
            )
            .with_related(&previous.name.span));
        }
        self.visible.insert(binding.value.id, binding.value.clone());
        Ok(())
    }
}
