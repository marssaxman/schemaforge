use crate::ir::schema::*;

#[derive(Clone, Copy)]
enum Context {
    ReadOnly,
    Mutable,
}

pub fn check_effects(schema: &SchemaIr) -> Result<(), Diagnostic> {
    for decl in &schema.declarations {
        match &decl.value.kind {
            DeclKind::Query { body, .. } => {
                expression(body, Context::ReadOnly)?
            }
            DeclKind::Proc { body, .. } => block(body)?,
            DeclKind::Record(_)
            | DeclKind::Enum(_)
            | DeclKind::Specialization(_)
            | DeclKind::Table(_)
            | DeclKind::Opaque => (),
        }
    }
    Ok(())
}

fn block(body: &Block<Statement>) -> Result<(), Diagnostic> {
    for stmt in &body.value {
        match &stmt.value {
            Statement::If(branch) => {
                expression(&branch.condition, Context::Mutable)?;
                block(&branch.then_block)?;
                if let Some(otherwise) = &branch.else_block {
                    block(otherwise)?;
                }
            }
            Statement::Assert(condition) => {
                expression(condition, Context::Mutable)?
            }
            Statement::Call(call) => {
                for argument in &call.arguments {
                    expression(argument, Context::Mutable)?;
                }
            }
            Statement::Let(local) => {
                expression(&local.value, Context::Mutable)?
            }
            Statement::Update(update) => {
                if let Some(filter) = &update.rows.filter {
                    expression(filter, Context::ReadOnly)?;
                }
                for key in &update.order {
                    expression(&key.value.value, Context::ReadOnly)?;
                }
                if let Some(Limit::Value(value)) = &update.limit {
                    expression(value, Context::ReadOnly)?;
                }
                fields(&update.fields, Context::ReadOnly)?;
            }
            Statement::Delete { rows, .. } => {
                if let Some(filter) = &rows.filter {
                    expression(filter, Context::ReadOnly)?;
                }
            }
            Statement::Insert(insert) => {
                fields(&insert.fields, Context::ReadOnly)?
            }
            Statement::BulkInsert(bulk) => {
                if let SelectSource::Sequence { value, .. } = &bulk.source {
                    expression(value, Context::ReadOnly)?;
                }
                if let Some(filter) = &bulk.filter {
                    expression(filter, Context::ReadOnly)?;
                }
                fields(&bulk.insert.fields, Context::ReadOnly)?;
            }
            Statement::Return(Some(value)) => {
                expression(value, Context::Mutable)?
            }
            Statement::Return(None) => (),
        }
    }
    Ok(())
}

fn fields(
    assignments: &[crate::ir::ast::Spanned<Assignment>],
    context: Context,
) -> Result<(), Diagnostic> {
    for assignment in assignments {
        expression(&assignment.value.value, context)?;
    }
    Ok(())
}

fn expression(expr: &Expr, context: Context) -> Result<(), Diagnostic> {
    match &expr.value.kind {
        ExprKind::Local(_) | ExprKind::Literal(_) => Ok(()),
        ExprKind::Body(body) => {
            for binding in &body.bindings {
                expression(&binding.value.value, context)?;
            }
            expression(&body.result, context)
        }
        ExprKind::Field { base, .. } => expression(base, context),
        ExprKind::Construct {
            fields: assignments,
            ..
        } => fields(assignments, context),
        ExprKind::Compute(compute) => {
            for input in compute.inputs() {
                expression(input, context)?;
            }
            Ok(())
        }
        ExprKind::Count(selection) | ExprKind::ExistsRows(selection) => {
            if let SelectSource::Sequence { value, .. } =
                &selection.source.value
            {
                expression(value, Context::ReadOnly)?;
            }
            if let Some(filter) = &selection.filter {
                expression(filter, Context::ReadOnly)?;
            }
            Ok(())
        }
        ExprKind::Select {
            source,
            filter,
            first,
            order,
            projection,
            ..
        } => {
            if let SelectSource::Sequence { value, .. } = &source.value {
                expression(value, Context::ReadOnly)?;
            }
            if let Some(filter) = filter {
                expression(filter, Context::ReadOnly)?;
            }
            for key in first.iter().flat_map(First::keys).chain(order) {
                expression(&key.value.value, Context::ReadOnly)?;
            }
            expression(projection, Context::ReadOnly)
        }
        ExprKind::Take(take) => {
            if matches!(context, Context::ReadOnly) {
                return Err(Diagnostic::new(
                    "take requires a mutable context",
                    &expr.span,
                ));
            }
            if let Some(filter) = &take.rows.filter {
                expression(filter, Context::ReadOnly)?;
            }
            for key in &take.order {
                expression(&key.value.value, Context::ReadOnly)?;
            }
            Ok(())
        }
        ExprKind::Insert(insert) => {
            if matches!(context, Context::ReadOnly) {
                return Err(Diagnostic::new(
                    "insert requires a mutable context",
                    &expr.span,
                ));
            }
            fields(&insert.fields, Context::ReadOnly)
        }
    }
}
