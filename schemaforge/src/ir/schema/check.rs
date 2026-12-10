use std::collections::{HashMap, HashSet};
use std::ops::Range;

use crate::ir::ast::Spanned;

use super::catalog::{find_field, Catalog, DataKind, Entry};
use super::types::*;

trait TypeSlot {
    fn recorded(&self) -> Option<&Type>;
}

impl TypeSlot for () {
    fn recorded(&self) -> Option<&Type> {
        None
    }
}

impl TypeSlot for Type {
    fn recorded(&self) -> Option<&Type> {
        Some(self)
    }
}

pub(crate) fn check_types(
    schema: &SchemaIr<()>,
) -> Result<SchemaIr, Diagnostic> {
    Checker::new(schema)?.run()
}

pub(super) fn verify_types(schema: &SchemaIr) -> Result<(), Diagnostic> {
    Checker::new(schema)?.run().map(drop)
}

struct Checker<'a, T> {
    schema: &'a SchemaIr<T>,
    catalog: Catalog<'a>,
}

#[derive(Default)]
struct Locals {
    visible: HashMap<LocalId, Binding>,
    used: HashSet<LocalId>,
}

impl<'a, T: TypeSlot> Checker<'a, T> {
    fn new(schema: &'a SchemaIr<T>) -> Result<Self, Diagnostic> {
        let catalog = Catalog::new(schema.declarations.iter().map(|decl| {
            let kind = match &decl.value.kind {
                DeclKind::Record(fields) => DataKind::Record(fields),
                DeclKind::Table(fields) => DataKind::Table(fields),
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
        Ok(Self { schema, catalog })
    }

    fn run(&self) -> Result<SchemaIr, Diagnostic> {
        self.check_declarations()?;
        Ok(SchemaIr {
            name: self.schema.name.clone(),
            span: self.schema.span.clone(),
            declarations: self
                .schema
                .declarations
                .iter()
                .map(|decl| self.operation(decl))
                .collect::<Result<_, _>>()?,
        })
    }

    fn check_declarations(&self) -> Result<(), Diagnostic> {
        for decl in &self.schema.declarations {
            match &decl.value.kind {
                DeclKind::Record(_) | DeclKind::Table(_) => {}
                DeclKind::Proc {
                    parameters, result, ..
                } => {
                    self.valid_parameters(parameters)?;
                    if let Some(result) = result {
                        self.catalog.valid_type(&result.value, &result.span)?;
                    }
                }
                DeclKind::Query {
                    parameters, result, ..
                } => {
                    self.valid_parameters(parameters)?;
                    self.catalog.valid_type(&result.value, &result.span)?;
                }
            }
        }
        Ok(())
    }

    fn valid_parameters(
        &self,
        parameters: &[Spanned<Binding>],
    ) -> Result<(), Diagnostic> {
        for parameter in parameters {
            self.catalog.valid_type(
                &parameter.value.ty.value,
                &parameter.value.ty.span,
            )?;
        }
        Ok(())
    }

    fn operation(
        &self,
        decl: &Spanned<Declaration<T>>,
    ) -> Result<Spanned<Declaration>, Diagnostic> {
        let kind = match &decl.value.kind {
            DeclKind::Record(fields) => DeclKind::Record(fields.clone()),
            DeclKind::Table(fields) => DeclKind::Table(fields.clone()),
            DeclKind::Proc {
                parameters,
                result,
                body,
            } => {
                let mut locals = Locals::default();
                for parameter in parameters {
                    locals.enter(parameter)?;
                }
                let statements = body
                    .value
                    .iter()
                    .map(|stmt| {
                        self.statement(
                            stmt,
                            result.as_ref().map(|ty| &ty.value),
                            &mut locals,
                        )
                    })
                    .collect::<Result<Vec<_>, _>>()?;
                // The supported block is straight-line. A return anywhere in
                // it is sufficient, and every statement is checked.
                if result.is_some()
                    && !statements
                        .iter()
                        .any(|stmt| matches!(stmt.value, Statement::Return(_)))
                {
                    return Err(Diagnostic::new(
                        "a value-returning proc needs a return",
                        &body.span,
                    ));
                }
                DeclKind::Proc {
                    parameters: parameters.clone(),
                    result: result.clone(),
                    body: copy_span(body, statements),
                }
            }
            DeclKind::Query {
                parameters,
                result,
                body,
            } => {
                let mut locals = Locals::default();
                for parameter in parameters {
                    locals.enter(parameter)?;
                }
                let body =
                    self.expression(body, Some(&result.value), &mut locals)?;
                DeclKind::Query {
                    parameters: parameters.clone(),
                    result: result.clone(),
                    body,
                }
            }
        };
        Ok(copy_span(
            decl,
            Declaration {
                id: decl.value.id,
                name: decl.value.name.clone(),
                kind,
            },
        ))
    }

    fn statement(
        &self,
        stmt: &Spanned<Statement<T>>,
        result: Option<&Type>,
        locals: &mut Locals,
    ) -> Result<Spanned<Statement>, Diagnostic> {
        let value = match &stmt.value {
            Statement::Insert(insert) => {
                Statement::Insert(self.insert(insert, locals)?)
            }
            Statement::Return(value) => match (value, result) {
                (Some(value), Some(result)) => Statement::Return(Some(
                    self.expression(value, Some(result), locals)?,
                )),
                (None, None) => Statement::Return(None),
                (Some(_), None) => {
                    return Err(Diagnostic::new(
                        "a resultless proc uses a bare return",
                        &stmt.span,
                    ))
                }
                (None, Some(_)) => {
                    return Err(Diagnostic::new(
                        "expected a return value",
                        &stmt.span,
                    ))
                }
            },
        };
        Ok(copy_span(stmt, value))
    }

    fn expression(
        &self,
        expr: &Expr<T>,
        expected: Option<&Type>,
        locals: &mut Locals,
    ) -> Result<Expr, Diagnostic> {
        let (ty, kind) = match &expr.value.kind {
            ExprKind::Local(id) => {
                let binding = locals.visible.get(id).ok_or_else(|| {
                    Diagnostic::new(
                        "local ID is outside its binding scope",
                        &expr.span,
                    )
                })?;
                (binding.ty.value.clone(), ExprKind::Local(*id))
            }
            ExprKind::Literal(value) => (
                self.literal_type(value, expected, &expr.span)?,
                ExprKind::Literal(value.clone()),
            ),
            ExprKind::Field { base, field } => {
                let base = self.expression(base, None, locals)?;
                let fields = match base.value.ty {
                    Type::Named(id) => self.catalog.record(id, &base.span)?,
                    Type::Row(id) => self.catalog.table(id, &base.span)?,
                    _ => {
                        return Err(Diagnostic::new(
                            "field access requires a record or row value",
                            &field.span,
                        ))
                    }
                };
                let declaration = find_field(fields, field)?;
                (
                    declaration.ty.value.clone(),
                    ExprKind::Field {
                        base: Box::new(base),
                        field: field.clone(),
                    },
                )
            }
            ExprKind::Construct { record, fields } => {
                let members =
                    self.catalog.record(record.value, &record.span)?;
                let fields =
                    self.assignments(members, fields, &expr.span, locals)?;
                (
                    Type::Named(record.value),
                    ExprKind::Construct {
                        record: record.clone(),
                        fields,
                    },
                )
            }
            ExprKind::Select {
                source,
                projection,
                terminal_span,
            } => {
                self.catalog.table(
                    source.value.table.value,
                    &source.value.table.span,
                )?;
                if let Some(binding) = &source.value.binding {
                    self.catalog.expect_type(
                        &Type::Row(source.value.table.value),
                        &binding.value.ty.value,
                        &binding.span,
                    )?;
                    locals.enter(binding)?;
                }
                let projection = self.expression(projection, None, locals)?;
                if let Some(binding) = &source.value.binding {
                    locals.visible.remove(&binding.value.id);
                }
                (
                    Type::Seq(Box::new(projection.value.ty.clone())),
                    ExprKind::Select {
                        source: source.clone(),
                        projection: Box::new(projection),
                        terminal_span: terminal_span.clone(),
                    },
                )
            }
            ExprKind::Insert(insert) => {
                let ty = Type::Ref(insert.table.value);
                self.catalog.valid_type(&ty, &insert.table.span)?;
                (ty, ExprKind::Insert(self.insert(insert, locals)?))
            }
        };
        if let Some(expected) = expected {
            self.catalog.expect_type(expected, &ty, &expr.span)?;
        }
        if let Some(recorded) = expr.value.ty.recorded() {
            self.catalog.expect_type(&ty, recorded, &expr.span)?;
        }
        Ok(copy_span(expr, Expression { ty, kind }))
    }

    fn literal_type(
        &self,
        literal: &Literal,
        expected: Option<&Type>,
        span: &Option<Range<usize>>,
    ) -> Result<Type, Diagnostic> {
        let scalar = match literal {
            Literal::Integer(value) => {
                let scalar = match expected {
                    Some(Type::Scalar(scalar))
                        if scalar.max_unsigned_literal().is_some() =>
                    {
                        *scalar
                    }
                    _ => Scalar::I64,
                };
                if scalar
                    .max_unsigned_literal()
                    .is_some_and(|max| *value > max)
                {
                    return Err(Diagnostic::new(
                        format!(
                            "integer literal does not fit {}",
                            scalar.name()
                        ),
                        span,
                    ));
                }
                scalar
            }
            Literal::Text(_) => Scalar::Text,
            Literal::Bool(_) => Scalar::Bool,
        };
        Ok(Type::Scalar(scalar))
    }

    fn insert(
        &self,
        insert: &Insert<T>,
        locals: &mut Locals,
    ) -> Result<Insert, Diagnostic> {
        let members =
            self.catalog.table(insert.table.value, &insert.table.span)?;
        Ok(Insert {
            table: insert.table.clone(),
            fields: self.assignments(
                members,
                &insert.fields,
                &insert.table.span,
                locals,
            )?,
        })
    }

    fn assignments(
        &self,
        members: &[Spanned<Field>],
        assignments: &[Spanned<Assignment<T>>],
        span: &Option<Range<usize>>,
        locals: &mut Locals,
    ) -> Result<Vec<Spanned<Assignment>>, Diagnostic> {
        let mut seen = HashMap::new();
        let mut fields = Vec::new();
        for assignment in assignments {
            let field = &assignment.value.field;
            let declaration = find_field(members, field)?;
            if declaration.identity {
                return Err(Diagnostic::new(
                    "an insert cannot supply a generated identity",
                    &field.span,
                ));
            }
            if let Some(previous) = seen.insert(field.value, &field.span) {
                return Err(Diagnostic::new(
                    format!(
                        "duplicate initializer for {}",
                        declaration.name.value
                    ),
                    &field.span,
                )
                .with_related(previous));
            }
            let value = self.expression(
                &assignment.value.value,
                Some(&declaration.ty.value),
                locals,
            )?;
            fields.push(copy_span(
                assignment,
                Assignment {
                    field: field.clone(),
                    value,
                },
            ));
        }
        if let Some(missing) = members.iter().find(|field| {
            !field.value.identity && !seen.contains_key(&field.value.id)
        }) {
            return Err(Diagnostic::new(
                format!("missing initializer for {}", missing.value.name.value),
                span,
            )
            .with_related(&missing.value.name.span));
        }
        Ok(fields)
    }
}

impl Locals {
    fn enter(&mut self, binding: &Spanned<Binding>) -> Result<(), Diagnostic> {
        if !self.used.insert(binding.value.id) {
            return Err(Diagnostic::new(
                "duplicate local ID in operation",
                &binding.span,
            ));
        }
        self.visible.insert(binding.value.id, binding.value.clone());
        Ok(())
    }
}

fn copy_span<T, U>(original: &Spanned<T>, value: U) -> Spanned<U> {
    Spanned {
        value,
        span: original.span.clone(),
    }
}
