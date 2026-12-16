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
        schema::DeclKind::Enum(members) => ir::DeclKind::Enum(members.clone()),
        schema::DeclKind::Specialization(base) => {
            ir::DeclKind::Specialization(base.clone())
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
            body: block(body),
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

fn block(
    input: &schema::Block<schema::Statement>,
) -> schema::Block<ir::Statement> {
    with_span(input, input.value.iter().map(statement).collect())
}

fn statement(input: &Spanned<schema::Statement>) -> Spanned<ir::Statement> {
    let statement = match &input.value {
        schema::Statement::Let(binding) => {
            ir::Statement::Let(let_binding(binding))
        }
        schema::Statement::If(branch) => ir::Statement::If(schema::Branch {
            condition: value(&branch.condition),
            then_block: block(&branch.then_block),
            else_block: branch.else_block.as_ref().map(block),
        }),
        schema::Statement::Assert(condition) => {
            ir::Statement::Assert(value(condition))
        }
        schema::Statement::Call(call) => ir::Statement::Call(schema::Call {
            procedure: call.procedure.clone(),
            arguments: call.arguments.iter().map(value).collect(),
        }),
        schema::Statement::Update(update) => {
            ir::Statement::Update(schema::Update {
                rows: lower_rows(&update.rows),
                order: update.order.iter().map(lower_order_key).collect(),
                limit: update.limit.as_ref().map(|limit| {
                    limit
                        .try_map(|input| {
                            Ok::<_, std::convert::Infallible>(value(input))
                        })
                        .unwrap()
                }),
                just_one: update.just_one.clone(),
                fields: update.fields.iter().map(field_value).collect(),
            })
        }
        schema::Statement::Delete { rows, just_one } => ir::Statement::Delete {
            rows: lower_rows(rows),
            just_one: just_one.clone(),
        },
        schema::Statement::Insert(input) => {
            ir::Statement::Insert(insert(input))
        }
        schema::Statement::BulkInsert(bulk) => {
            ir::Statement::BulkInsert(schema::BulkInsert {
                source: bulk
                    .source
                    .try_map(|input| {
                        Ok::<_, std::convert::Infallible>(value(input))
                    })
                    .unwrap(),
                filter: bulk
                    .filter
                    .as_ref()
                    .map(|filter| Box::new(value(filter))),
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
        schema::ExprKind::Take(take) => ir::ValueKind::Take(schema::Take {
            rows: lower_rows(&take.rows),
            maybe_one: take.maybe_one.clone(),
            order: take.order.iter().map(lower_order_key).collect(),
        }),
        schema::ExprKind::ExistsRows(selection) => {
            ir::ValueKind::ExistsRows(lower_selection(selection))
        }
        schema::ExprKind::Count(selection) => {
            ir::ValueKind::Count(lower_selection(selection))
        }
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
            order,
            projection,
            terminal_span,
        } => {
            let (input, binding) = match &source.value {
                schema::SelectSource::Table(scan) => (
                    ir::Stream::Scan {
                        table: scan.table.clone(),
                    },
                    scan.binding.clone(),
                ),
                schema::SelectSource::Sequence {
                    value: input,
                    binding,
                } => (
                    ir::Stream::Sequence(Box::new(value(input))),
                    binding.clone(),
                ),
            };
            let project = Spanned {
                value: ir::Stream::Project {
                    input: Box::new(with_span(source, input)),
                    binding,
                    filter: filter.as_ref().map(|item| Box::new(value(item))),
                    first: first.as_ref().map(|first| {
                        first
                            .try_map_keys(|key| {
                                Ok::<_, std::convert::Infallible>(
                                    lower_order_key(key),
                                )
                            })
                            .unwrap()
                    }),
                    order: order.iter().map(lower_order_key).collect(),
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

fn lower_order_key(
    key: &Spanned<schema::OrderKey<schema::Expr>>,
) -> Spanned<schema::OrderKey<ir::ValueOp>> {
    with_span(
        key,
        schema::OrderKey {
            value: Box::new(value(&key.value.value)),
            descending: key.value.descending,
        },
    )
}

fn lower_rows(rows: &schema::Rows<schema::Expr>) -> schema::Rows<ir::ValueOp> {
    schema::Rows {
        source: rows.source.clone(),
        filter: rows.filter.as_ref().map(|filter| Box::new(value(filter))),
    }
}

fn lower_selection(
    selection: &schema::Selection<schema::Expr>,
) -> schema::Selection<ir::ValueOp> {
    let source = &selection.source;
    let lowered = source
        .value
        .try_map(|input| Ok::<_, std::convert::Infallible>(value(input)))
        .unwrap();
    schema::Selection {
        source: Box::new(with_span(source, lowered)),
        filter: selection
            .filter
            .as_ref()
            .map(|filter| Box::new(value(filter))),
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
