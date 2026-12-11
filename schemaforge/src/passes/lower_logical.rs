//! Lower checked schema operations into logical values and streams.

use crate::ir::ast::Spanned;
use crate::ir::{logical as ir, schema};

pub fn run(
    input: &schema::SchemaIr,
) -> Result<ir::LogicalIr, schema::Diagnostic> {
    let output = ir::LogicalIr {
        name: input.name.clone(),
        span: input.span.clone(),
        declarations: input.declarations.iter().map(declaration).collect(),
    };
    ir::verify(&output)?;
    Ok(output)
}

fn declaration(
    input: &Spanned<schema::Declaration>,
) -> Spanned<ir::Declaration> {
    let kind = match &input.value.kind {
        schema::DeclKind::Record(fields) => {
            ir::DeclKind::Record(fields.clone())
        }
        schema::DeclKind::Opaque => ir::DeclKind::Opaque,
        schema::DeclKind::Table(fields) => ir::DeclKind::Table(fields.clone()),
        schema::DeclKind::Proc {
            parameters,
            result,
            body,
        } => ir::DeclKind::Proc {
            parameters: parameters.clone(),
            result: result.clone(),
            body: with_span(body, body.value.iter().map(statement).collect()),
        },
        schema::DeclKind::Query {
            parameters,
            result,
            body,
        } => ir::DeclKind::Query {
            parameters: parameters.clone(),
            result: result.clone(),
            body: value(body),
        },
    };
    with_span(
        input,
        ir::Declaration {
            id: input.value.id,
            name: input.value.name.clone(),
            kind,
        },
    )
}

fn statement(input: &Spanned<schema::Statement>) -> Spanned<ir::Statement> {
    let statement = match &input.value {
        schema::Statement::Let(binding) => {
            ir::Statement::Let(let_binding(binding))
        }
        schema::Statement::Update { rows, fields } => ir::Statement::Update {
            rows: lower_rows(rows),
            fields: fields.iter().map(field_value).collect(),
        },
        schema::Statement::Delete(rows) => {
            ir::Statement::Delete(lower_rows(rows))
        }
        schema::Statement::Insert(input) => {
            ir::Statement::Insert(insert(input))
        }
        schema::Statement::BulkInsert(bulk) => {
            ir::Statement::BulkInsert(schema::BulkInsert {
                source: value(&bulk.source),
                binding: bulk.binding.clone(),
                insert: insert(&bulk.insert),
            })
        }
        schema::Statement::Return(input) => {
            ir::Statement::Return(input.as_ref().map(value))
        }
    };
    with_span(input, statement)
}

fn value(input: &schema::Expr) -> ir::ValueOp {
    let kind = match &input.value.kind {
        schema::ExprKind::Local(id) => ir::ValueKind::Local(*id),
        schema::ExprKind::Body(body) => {
            ir::ValueKind::Body(schema::ExpressionBody {
                bindings: body
                    .bindings
                    .iter()
                    .map(|binding| {
                        with_span(binding, let_binding(&binding.value))
                    })
                    .collect(),
                result: Box::new(value(&body.result)),
            })
        }
        schema::ExprKind::Literal(literal) => {
            ir::ValueKind::Literal(literal.clone())
        }
        schema::ExprKind::Field { base, field } => ir::ValueKind::ReadField {
            base: Box::new(value(base)),
            field: field.clone(),
        },
        schema::ExprKind::Construct { record, fields } => {
            ir::ValueKind::Construct {
                record: record.clone(),
                fields: fields.iter().map(field_value).collect(),
            }
        }
        schema::ExprKind::Count(rows) => ir::ValueKind::Count(lower_rows(rows)),
        schema::ExprKind::Compute(compute) => ir::ValueKind::Compute(
            compute
                .try_map(|arg| Ok::<_, std::convert::Infallible>(value(arg)))
                .unwrap(),
        ),
        schema::ExprKind::Select {
            source,
            filter,
            maybe_one,
            first,
            projection,
            terminal_span,
        } => {
            let scan = with_span(
                source,
                ir::Stream::Scan {
                    table: source.value.table.clone(),
                },
            );
            let project = Spanned {
                value: ir::Stream::Project {
                    input: Box::new(scan),
                    binding: source.value.binding.clone(),
                    filter: filter.as_ref().map(|item| Box::new(value(item))),
                    first: first.as_ref().map(|key| {
                        with_span(
                            key,
                            schema::OrderKey {
                                value: Box::new(value(&key.value.value)),
                                descending: key.value.descending,
                            },
                        )
                    }),
                    value: Box::new(value(projection)),
                },
                span: terminal_span.clone(),
            };
            if let Some(selector) = maybe_one {
                ir::ValueKind::MaybeOne {
                    input: Box::new(project),
                    selector: selector.clone(),
                }
            } else if first.is_some() {
                ir::ValueKind::First(Box::new(project))
            } else {
                ir::ValueKind::Collect(Box::new(project))
            }
        }
        schema::ExprKind::Insert(input) => ir::ValueKind::Insert(insert(input)),
    };
    with_span(
        input,
        ir::Value {
            ty: input.value.ty.clone(),
            kind,
        },
    )
}

fn lower_rows(rows: &schema::Rows<schema::Expr>) -> schema::Rows<ir::ValueOp> {
    schema::Rows {
        source: rows.source.clone(),
        filter: rows.filter.as_ref().map(|filter| Box::new(value(filter))),
    }
}

fn let_binding(
    binding: &schema::Let<schema::Expr>,
) -> schema::Let<ir::ValueOp> {
    schema::Let {
        id: binding.id,
        name: binding.name.clone(),
        annotation: binding.annotation.clone(),
        value: value(&binding.value),
    }
}

fn insert(input: &schema::Insert) -> ir::Insert {
    ir::Insert {
        table: input.table.clone(),
        fields: input.fields.iter().map(field_value).collect(),
    }
}

fn field_value(input: &Spanned<schema::Assignment>) -> Spanned<ir::FieldValue> {
    with_span(
        input,
        ir::FieldValue {
            field: input.value.field.clone(),
            value: value(&input.value.value),
        },
    )
}

fn with_span<T, U>(input: &Spanned<T>, value: U) -> Spanned<U> {
    Spanned {
        value,
        span: input.span.clone(),
    }
}
