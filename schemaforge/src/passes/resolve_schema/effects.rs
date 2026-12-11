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
            DeclKind::Proc { body, .. } => {
                for stmt in &body.value {
                    match &stmt.value {
                        Statement::Let(local) => {
                            expression(&local.value, Context::Mutable)?
                        }
                        Statement::Update {
                            rows,
                            fields: assignments,
                        } => {
                            if let Some(filter) = &rows.filter {
                                expression(filter, Context::ReadOnly)?;
                            }
                            fields(assignments, Context::ReadOnly)?;
                        }
                        Statement::Delete(rows) => {
                            if let Some(filter) = &rows.filter {
                                expression(filter, Context::ReadOnly)?;
                            }
                        }
                        Statement::Insert(insert) => {
                            fields(&insert.fields, Context::ReadOnly)?
                        }
                        Statement::BulkInsert(bulk) => {
                            expression(&bulk.source, Context::ReadOnly)?;
                            fields(&bulk.insert.fields, Context::ReadOnly)?;
                        }
                        Statement::Return(Some(value)) => {
                            expression(value, Context::Mutable)?
                        }
                        Statement::Return(None) => (),
                    }
                }
            }
            DeclKind::Record(_) | DeclKind::Table(_) | DeclKind::Opaque => (),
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
        ExprKind::Count(rows) => {
            if let Some(filter) = &rows.filter {
                expression(filter, Context::ReadOnly)?;
            }
            Ok(())
        }
        ExprKind::Select {
            filter,
            first,
            projection,
            ..
        } => {
            if let Some(filter) = filter {
                expression(filter, Context::ReadOnly)?;
            }
            if let Some(key) = first {
                expression(&key.value.value, Context::ReadOnly)?;
            }
            expression(projection, Context::ReadOnly)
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
