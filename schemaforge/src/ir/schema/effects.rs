use super::types::*;

#[derive(Clone, Copy)]
enum Context {
    ReadOnly,
    Mutable,
}

pub(crate) fn check_effects(schema: &SchemaIr) -> Result<(), Diagnostic> {
    for decl in &schema.declarations {
        match &decl.value.kind {
            DeclKind::Query { body, .. } => {
                expression(body, Context::ReadOnly)?
            }
            DeclKind::Proc { body, .. } => {
                for stmt in &body.value {
                    match &stmt.value {
                        Statement::Insert(insert) => {
                            fields(&insert.fields, Context::ReadOnly)?
                        }
                        Statement::Return(Some(value)) => {
                            expression(value, Context::Mutable)?
                        }
                        Statement::Return(None) => (),
                    }
                }
            }
            DeclKind::Record(_) | DeclKind::Table(_) => (),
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
        ExprKind::Field { base, .. } => expression(base, context),
        ExprKind::Construct {
            fields: assignments,
            ..
        } => fields(assignments, context),
        ExprKind::Select { projection, .. } => {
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
