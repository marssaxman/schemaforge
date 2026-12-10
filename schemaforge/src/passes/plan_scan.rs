//! Plan vector storage, appends, and sequential scans for the reference backend.

use std::collections::HashMap;

use crate::ir::ast::Spanned;
use crate::ir::schema::{DeclId, Diagnostic, FieldId, Type};
use crate::ir::{logical, plan};

pub fn run(input: &logical::LogicalIr) -> Result<plan::PlanIr, Diagnostic> {
    logical::verify(input)?;

    let layouts = input
        .declarations
        .iter()
        .filter_map(|decl| {
            let logical::DeclKind::Table(fields) = &decl.value.kind else {
                return None;
            };
            Some((
                decl.value.id,
                plan::VectorLayout {
                    slots: fields.clone(),
                },
            ))
        })
        .collect();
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
            logical::DeclKind::Table(_) => {
                plan::DeclKind::Table(self.layouts[&input.value.id].clone())
            }
            logical::DeclKind::Proc {
                parameters,
                result,
                body,
            } => {
                let statements = body
                    .value
                    .iter()
                    .map(|stmt| self.statement(stmt))
                    .collect::<Result<_, _>>()?;
                plan::DeclKind::Proc {
                    parameters: parameters.clone(),
                    result: result.clone(),
                    body: at(body, statements),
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

    fn statement(
        &self,
        input: &Spanned<logical::Statement>,
    ) -> Result<Spanned<plan::Statement>, Diagnostic> {
        let stmt = match &input.value {
            logical::Statement::Insert(insert) => {
                let inputs = insert
                    .fields
                    .iter()
                    .map(|assignment| {
                        let slot = self.slot(
                            insert.table.value,
                            &assignment.value.field,
                        )?;
                        let value = self.value(&assignment.value.value)?;
                        Ok(at(assignment, plan::SlotValue { slot, value }))
                    })
                    .collect::<Result<_, Diagnostic>>()?;
                plan::Statement::Append(plan::Append {
                    table: insert.table.clone(),
                    inputs,
                })
            }
            logical::Statement::Return(value) => plan::Statement::Return(
                value.as_ref().map(|value| self.value(value)).transpose()?,
            ),
        };
        Ok(at(input, stmt))
    }

    fn value(
        &self,
        input: &logical::ValueOp,
    ) -> Result<plan::ValueOp, Diagnostic> {
        let kind = match &input.value.kind {
            logical::ValueKind::Local(id) => plan::ValueKind::Local(*id),
            logical::ValueKind::Literal(literal) => plan::ValueKind::Literal(literal.clone()),
            logical::ValueKind::ReadField { base, field } => {
                let base = Box::new(self.value(base)?);
                match base.value.ty {
                    Type::Row(table) => plan::ValueKind::LoadSlot { base, slot: self.slot(table, field)? },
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
            logical::ValueKind::Collect(stream) => self.scan(stream)?,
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
    ) -> Result<plan::ValueKind, Diagnostic> {
        let logical::Stream::Project {
            input,
            binding,
            value,
        } = &stream.value
        else {
            return Err(Diagnostic::new(
                "the vector scan planner requires a projection",
                &stream.span,
            ));
        };
        let logical::Stream::Scan { table } = &input.value else {
            return Err(Diagnostic::new("the vector scan planner requires a table scan as projection input", &input.span));
        };
        Ok(plan::ValueKind::VectorScan {
            source: at(
                input.as_ref(),
                plan::ScanSource {
                    table: table.clone(),
                },
            ),
            projection: Box::new(at(
                stream,
                plan::Projection {
                    binding: binding.clone(),
                    value: self.value(value)?,
                },
            )),
        })
    }

    fn slot(
        &self,
        table: DeclId,
        field: &Spanned<FieldId>,
    ) -> Result<Spanned<plan::Slot>, Diagnostic> {
        let index = self
            .layouts
            .get(&table)
            .and_then(|layout| {
                layout
                    .slots
                    .iter()
                    .position(|item| item.value.id == field.value)
            })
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
}

fn at<T, U>(input: &Spanned<T>, value: U) -> Spanned<U> {
    Spanned {
        value,
        span: input.span.clone(),
    }
}
