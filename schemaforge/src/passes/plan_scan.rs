//! Plan vector storage, appends, and sequential scans for the reference backend.

use std::collections::HashMap;

use crate::ir::ast::Spanned;
use crate::ir::schema::{
    Block, Branch, BulkInsert, Call, DeclId, Diagnostic, ExpressionBody,
    FieldId, Let, OrderKey, Rows, Selection, Take, Type, Update,
};
use crate::ir::{logical, plan};

pub fn run(input: &logical::LogicalIr) -> Result<plan::PlanIr, Diagnostic> {
    logical::verify(input)?;

    let mut layouts = HashMap::new();
    for decl in &input.declarations {
        if let logical::DeclKind::Table(table) = &decl.value.kind {
            let slots = &table.fields;
            let unique = table
                .unique
                .iter()
                .map(|clause| {
                    let keys = clause
                        .value
                        .iter()
                        .map(|field| slot_in(slots, field))
                        .collect::<Result<_, _>>()?;
                    Ok(at(clause, keys))
                })
                .collect::<Result<_, Diagnostic>>()?;
            layouts.insert(
                decl.value.id,
                plan::VectorLayout {
                    slots: slots.clone(),
                    unique,
                },
            );
        }
    }
    let planner = Planner { layouts };
    let output = plan::PlanIr {
        name: input.name.clone(),
        span: input.span.clone(),
        declarations: input
            .declarations
            .iter()
            .map(|decl| planner.declaration(decl))
            .collect::<Result<_, _>>()?,
    };
    plan::verify(&output)?;
    Ok(output)
}

struct Planner {
    layouts: HashMap<DeclId, plan::VectorLayout>,
}

impl Planner {
    fn declaration(
        &self,
        input: &Spanned<logical::Declaration>,
    ) -> Result<Spanned<plan::Declaration>, Diagnostic> {
        let kind = match &input.value.kind {
            logical::DeclKind::Record(fields) => {
                plan::DeclKind::Record(fields.clone())
            }
            logical::DeclKind::Enum(members) => {
                plan::DeclKind::Enum(members.clone())
            }
            logical::DeclKind::Specialization(base) => {
                plan::DeclKind::Specialization(base.clone())
            }
            logical::DeclKind::Opaque => plan::DeclKind::Opaque,
            logical::DeclKind::Table(_) => {
                plan::DeclKind::Table(self.layouts[&input.value.id].clone())
            }
            logical::DeclKind::Proc {
                parameters,
                result,
                body,
            } => {
                let body = self.block(body)?;
                plan::DeclKind::Proc {
                    transactional: plan::requires_transaction(
                        &body.value,
                        |id| self.layouts[&id].transactional_append(),
                    ),
                    parameters: parameters.clone(),
                    result: result.clone(),
                    body,
                }
            }
            logical::DeclKind::Query {
                parameters,
                result,
                body,
            } => plan::DeclKind::Query {
                parameters: parameters.clone(),
                result: result.clone(),
                body: self.value(body)?,
            },
        };
        Ok(at(
            input,
            plan::Declaration {
                id: input.value.id,
                name: input.value.name.clone(),
                kind,
            },
        ))
    }

    fn block(
        &self,
        input: &Block<logical::Statement>,
    ) -> Result<Block<plan::Statement>, Diagnostic> {
        let statements = input
            .value
            .iter()
            .map(|stmt| self.statement(stmt))
            .collect::<Result<_, _>>()?;
        Ok(at(input, statements))
    }

    fn statement(
        &self,
        input: &Spanned<logical::Statement>,
    ) -> Result<Spanned<plan::Statement>, Diagnostic> {
        let stmt = match &input.value {
            logical::Statement::Let(binding) => {
                match &binding.value.value.kind {
                    logical::ValueKind::Insert(insert) => {
                        plan::Statement::LetInsert(Let {
                            id: binding.id,
                            name: binding.name.clone(),
                            annotation: binding.annotation.clone(),
                            value: at(&binding.value, self.append(insert)?),
                        })
                    }
                    logical::ValueKind::Take(take) => {
                        plan::Statement::LetTake(Let {
                            id: binding.id,
                            name: binding.name.clone(),
                            annotation: binding.annotation.clone(),
                            value: at(&binding.value, self.take(take)?),
                        })
                    }
                    _ => plan::Statement::Let(Let {
                        id: binding.id,
                        name: binding.name.clone(),
                        annotation: binding.annotation.clone(),
                        value: self.value(&binding.value)?,
                    }),
                }
            }
            logical::Statement::If(branch) => plan::Statement::If(Branch {
                condition: self.value(&branch.condition)?,
                then_block: self.block(&branch.then_block)?,
                else_block: branch
                    .else_block
                    .as_ref()
                    .map(|block| self.block(block))
                    .transpose()?,
            }),
            logical::Statement::Assert(condition) => {
                plan::Statement::Assert(self.value(condition)?)
            }
            logical::Statement::Call(call) => plan::Statement::Call(Call {
                procedure: call.procedure.clone(),
                arguments: call
                    .arguments
                    .iter()
                    .map(|value| self.value(value))
                    .collect::<Result<_, _>>()?,
            }),
            logical::Statement::Update(update) => {
                plan::Statement::Update(Update {
                    rows: self.rows(&update.rows)?,
                    order: update
                        .order
                        .iter()
                        .map(|key| self.order_key(key))
                        .collect::<Result<_, _>>()?,
                    limit: update
                        .limit
                        .as_ref()
                        .map(|limit| limit.try_map(|value| self.value(value)))
                        .transpose()?,
                    just_one: update.just_one.clone(),
                    fields: self.writes(
                        update.rows.source.value.table.value,
                        &update.fields,
                    )?,
                })
            }
            logical::Statement::Delete { rows, just_one } => {
                plan::Statement::Delete {
                    rows: self.rows(rows)?,
                    just_one: just_one.clone(),
                }
            }
            logical::Statement::Insert(insert) => {
                plan::Statement::Append(self.append(insert)?)
            }
            logical::Statement::BulkInsert(bulk) => {
                plan::Statement::BulkInsert(BulkInsert {
                    source: bulk.source.try_map(|value| self.value(value))?,
                    filter: self.filter(&bulk.filter)?,
                    insert: self.append(&bulk.insert)?,
                })
            }
            logical::Statement::Return(Some(value)) => {
                match &value.value.kind {
                    logical::ValueKind::Take(take) => {
                        plan::Statement::ReturnTake(at(value, self.take(take)?))
                    }
                    _ => plan::Statement::Return(Some(self.value(value)?)),
                }
            }
            logical::Statement::Return(None) => plan::Statement::Return(None),
        };
        Ok(at(input, stmt))
    }

    fn take(
        &self,
        take: &Take<logical::ValueOp>,
    ) -> Result<Take<plan::ValueOp>, Diagnostic> {
        Ok(Take {
            rows: self.rows(&take.rows)?,
            maybe_one: take.maybe_one.clone(),
            order: take
                .order
                .iter()
                .map(|key| self.order_key(key))
                .collect::<Result<_, Diagnostic>>()?,
        })
    }

    fn append(
        &self,
        insert: &logical::Insert,
    ) -> Result<plan::Append, Diagnostic> {
        Ok(plan::Append {
            table: insert.table.clone(),
            inputs: self.writes(insert.table.value, &insert.fields)?,
        })
    }

    fn value(
        &self,
        input: &logical::ValueOp,
    ) -> Result<plan::ValueOp, Diagnostic> {
        let kind = match &input.value.kind {
            logical::ValueKind::Local(id) => plan::ValueKind::Local(*id),
            logical::ValueKind::Body(body) => plan::ValueKind::Body(ExpressionBody {
                bindings: body.bindings.iter().map(|binding| {
                    let local = &binding.value;
                    Ok(at(binding, Let {
                        id: local.id,
                        name: local.name.clone(),
                        annotation: local.annotation.clone(),
                        value: self.value(&local.value)?,
                    }))
                }).collect::<Result<_, Diagnostic>>()?,
                result: Box::new(self.value(&body.result)?),
            }),
            logical::ValueKind::Literal(literal) => plan::ValueKind::Literal(literal.clone()),
            logical::ValueKind::ReadField { base, field } => {
                let base = Box::new(self.value(base)?);
                match base.value.ty {
                    Type::Row(table) => plan::ValueKind::LoadSlot { base, slot: self.slot(table, field)? },
                    Type::Ref(table) => plan::ValueKind::LoadRefSlot { base, slot: self.slot(table, field)? },
                    _ => plan::ValueKind::ReadField { base, field: field.clone() },
                }
            }
            logical::ValueKind::Construct { record, fields } => {
                let fields = fields.iter().map(|input| {
                    Ok(at(input, plan::FieldValue {
                        field: input.value.field.clone(),
                        value: self.value(&input.value.value)?,
                    }))
                }).collect::<Result<_, Diagnostic>>()?;
                plan::ValueKind::Construct { record: record.clone(), fields }
            }
            logical::ValueKind::Collect(stream) => self.scan(stream, None)?,
            logical::ValueKind::MaybeOne { input, selector } => self.scan(input, Some(selector.clone()))?,
            logical::ValueKind::First(stream) => self.scan(stream, None)?,
            logical::ValueKind::ExistsRows(selection) => plan::ValueKind::ExistsRows(self.selection(selection)?),
            logical::ValueKind::Count(selection) => plan::ValueKind::Count(self.selection(selection)?),
            logical::ValueKind::Compute(compute) => plan::ValueKind::Compute(compute.try_map(|value| self.value(value))?),
            logical::ValueKind::Take(_) => return Err(Diagnostic::new(
                "the vector scan planner requires take as a let initializer or return value", &input.span,
            )),
            logical::ValueKind::Insert(_) => return Err(Diagnostic::new(
                "the vector scan planner does not support value-producing inserts", &input.span,
            )),
        };
        Ok(at(
            input,
            plan::Value {
                ty: input.value.ty.clone(),
                kind,
            },
        ))
    }

    fn scan(
        &self,
        stream: &Spanned<logical::Stream>,
        maybe_one: Option<Spanned<()>>,
    ) -> Result<plan::ValueKind, Diagnostic> {
        let logical::Stream::Project {
            input,
            binding,
            filter,
            first,
            order,
            value,
        } = &stream.value
        else {
            return Err(Diagnostic::new(
                "the vector scan planner requires a projection",
                &stream.span,
            ));
        };
        let source = match &input.value {
            logical::Stream::Scan { table } => {
                plan::ScanSource::Table(table.clone())
            }
            logical::Stream::Sequence(value) => {
                plan::ScanSource::Sequence(Box::new(self.value(value)?))
            }
            _ => {
                return Err(Diagnostic::new(
                    "projection requires a table or sequence source",
                    &input.span,
                ))
            }
        };
        Ok(plan::ValueKind::VectorScan {
            source: at(input.as_ref(), source),
            projection: Box::new(at(
                stream,
                plan::Projection {
                    binding: binding.clone(),
                    filter: self.filter(filter)?,
                    maybe_one,
                    first: first
                        .as_ref()
                        .map(|first| {
                            first.try_map_keys(|key| self.order_key(key))
                        })
                        .transpose()?,
                    order: order
                        .iter()
                        .map(|key| self.order_key(key))
                        .collect::<Result<_, _>>()?,
                    value: self.value(value)?,
                },
            )),
        })
    }

    fn order_key(
        &self,
        key: &Spanned<OrderKey<logical::ValueOp>>,
    ) -> Result<Spanned<OrderKey<plan::ValueOp>>, Diagnostic> {
        Ok(at(
            key,
            OrderKey {
                value: Box::new(self.value(&key.value.value)?),
                descending: key.value.descending,
            },
        ))
    }

    fn rows(
        &self,
        rows: &Rows<logical::ValueOp>,
    ) -> Result<Rows<plan::ValueOp>, Diagnostic> {
        Ok(Rows {
            source: rows.source.clone(),
            filter: self.filter(&rows.filter)?,
        })
    }

    fn selection(
        &self,
        selection: &Selection<logical::ValueOp>,
    ) -> Result<Selection<plan::ValueOp>, Diagnostic> {
        let source = &selection.source;
        let planned = source.value.try_map(|value| self.value(value))?;
        Ok(Selection {
            source: Box::new(at(source, planned)),
            filter: self.filter(&selection.filter)?,
        })
    }

    fn filter(
        &self,
        input: &Option<Box<logical::ValueOp>>,
    ) -> Result<Option<Box<plan::ValueOp>>, Diagnostic> {
        input
            .as_ref()
            .map(|value| self.value(value).map(Box::new))
            .transpose()
    }

    fn writes(
        &self,
        table: DeclId,
        fields: &[Spanned<logical::FieldValue>],
    ) -> Result<Vec<Spanned<plan::SlotValue>>, Diagnostic> {
        fields
            .iter()
            .map(|assignment| {
                let slot = self.slot(table, &assignment.value.field)?;
                let value = self.value(&assignment.value.value)?;
                Ok(at(assignment, plan::SlotValue { slot, value }))
            })
            .collect()
    }

    fn slot(
        &self,
        table: DeclId,
        field: &Spanned<FieldId>,
    ) -> Result<Spanned<plan::Slot>, Diagnostic> {
        slot_in(&self.layouts[&table].slots, field)
    }
}

fn slot_in(
    fields: &[Spanned<crate::ir::schema::Field>],
    field: &Spanned<FieldId>,
) -> Result<Spanned<plan::Slot>, Diagnostic> {
    let index = fields
        .iter()
        .position(|item| item.value.id == field.value)
        .ok_or_else(|| {
            Diagnostic::new(
                "field has no slot in the table layout",
                &field.span,
            )
        })?;
    let index = u32::try_from(index).map_err(|_| {
        Diagnostic::new("table layout exceeds the slot range", &field.span)
    })?;
    Ok(at(field, plan::Slot(index)))
}

fn at<T, U>(input: &Spanned<T>, value: U) -> Spanned<U> {
    Spanned {
        value,
        span: input.span.clone(),
    }
}
