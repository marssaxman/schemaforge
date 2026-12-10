use std::collections::{HashMap, HashSet};
use std::ops::Range;

use crate::ir::ast::Spanned;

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
    Checker { schema }.run()
}

pub(super) fn verify_types(schema: &SchemaIr) -> Result<(), Diagnostic> {
    Checker { schema }.run().map(drop)
}

struct Checker<'a, T> {
    schema: &'a SchemaIr<T>,
}

#[derive(Default)]
struct Locals {
    visible: HashMap<LocalId, Binding>,
    used: HashSet<LocalId>,
}

impl<T: TypeSlot> Checker<'_, T> {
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
        let mut ids = HashSet::new();
        let mut names = HashSet::new();
        for decl in &self.schema.declarations {
            let decl = &decl.value;
            if !ids.insert(decl.id) || !names.insert(&decl.name.value) {
                return Err(Diagnostic::new(
                    "duplicate declaration ID or name",
                    &decl.name.span,
                ));
            }

            match &decl.kind {
                DeclKind::Record(fields) | DeclKind::Table(fields) => {
                    let table = matches!(decl.kind, DeclKind::Table(_));
                    let mut fields_seen = HashSet::new();
                    let mut names_seen = HashSet::new();
                    let mut identity_seen = false;
                    for field in fields {
                        let field = &field.value;
                        if !fields_seen.insert(field.id)
                            || !names_seen.insert(&field.name.value)
                        {
                            return Err(Diagnostic::new(
                                "duplicate field ID or name",
                                &field.name.span,
                            ));
                        }
                        if field.identity {
                            if !table
                                || identity_seen
                                || field.ty.value != Type::Ref(decl.id)
                            {
                                return Err(Diagnostic::new(
                                    "invalid identity field",
                                    &field.name.span,
                                ));
                            }
                            identity_seen = true;
                        }
                        self.valid_type(&field.ty.value, &field.ty.span)?;
                    }
                }
                DeclKind::Proc {
                    parameters, result, ..
                } => {
                    self.valid_parameters(parameters)?;
                    if let Some(result) = result {
                        self.valid_type(&result.value, &result.span)?;
                    }
                }
                DeclKind::Query {
                    parameters, result, ..
                } => {
                    self.valid_parameters(parameters)?;
                    self.valid_type(&result.value, &result.span)?;
                }
            }
        }
        let mut visited = HashSet::new();
        let mut active = HashSet::new();
        for decl in &self.schema.declarations {
            self.check_containment(
                decl.value.id,
                &decl.value.name.span,
                &mut visited,
                &mut active,
            )?;
        }
        Ok(())
    }

    fn valid_parameters(
        &self,
        parameters: &[Spanned<Binding>],
    ) -> Result<(), Diagnostic> {
        for parameter in parameters {
            self.valid_type(
                &parameter.value.ty.value,
                &parameter.value.ty.span,
            )?;
        }
        Ok(())
    }

    fn valid_type(
        &self,
        ty: &Type,
        span: &Option<Range<usize>>,
    ) -> Result<(), Diagnostic> {
        match ty {
            Type::Scalar(_) => (),
            Type::Named(id) => {
                self.record(*id, span)?;
            }
            Type::Row(id) => {
                self.table(*id, span)?;
            }
            Type::Ref(id) => {
                let fields = self.table(*id, span)?;
                if !fields.iter().any(|field| field.value.identity) {
                    return Err(Diagnostic::new(
                        "reference target requires a table identity",
                        span,
                    ));
                }
            }
            Type::Seq(element) => self.valid_type(element, span)?,
        }
        Ok(())
    }

    fn check_containment(
        &self,
        id: DeclId,
        span: &Option<Range<usize>>,
        visited: &mut HashSet<DeclId>,
        active: &mut HashSet<DeclId>,
    ) -> Result<(), Diagnostic> {
        if visited.contains(&id) {
            return Ok(());
        }
        if !active.insert(id) {
            return Err(Diagnostic::new("cyclic value type definition", span));
        }
        if let DeclKind::Table(fields) | DeclKind::Record(fields) =
            &self.declaration(id, span)?.kind
        {
            for field in fields {
                let mut ty = &field.value.ty.value;
                while let Type::Seq(element) = ty {
                    ty = element;
                }
                if let Type::Named(next) | Type::Row(next) = ty {
                    self.check_containment(
                        *next,
                        &field.value.ty.span,
                        visited,
                        active,
                    )?;
                }
            }
        }
        active.remove(&id);
        visited.insert(id);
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
                    Type::Named(id) => self.record(id, &base.span)?,
                    Type::Row(id) => self.table(id, &base.span)?,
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
                let members = self.record(record.value, &record.span)?;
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
                self.table(source.value.table.value, &source.value.table.span)?;
                if let Some(binding) = &source.value.binding {
                    self.expect_type(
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
                self.valid_type(&ty, &insert.table.span)?;
                (ty, ExprKind::Insert(self.insert(insert, locals)?))
            }
        };
        if let Some(expected) = expected {
            self.expect_type(expected, &ty, &expr.span)?;
        }
        if let Some(recorded) = expr.value.ty.recorded() {
            self.expect_type(&ty, recorded, &expr.span)?;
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
        let members = self.table(insert.table.value, &insert.table.span)?;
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

    fn declaration(
        &self,
        id: DeclId,
        span: &Option<Range<usize>>,
    ) -> Result<&Declaration<T>, Diagnostic> {
        self.schema
            .declaration(id)
            .map(|decl| &decl.value)
            .ok_or_else(|| {
                Diagnostic::new(
                    format!("unknown declaration ID {}", id.0),
                    span,
                )
            })
    }

    fn table(
        &self,
        id: DeclId,
        span: &Option<Range<usize>>,
    ) -> Result<&[Spanned<Field>], Diagnostic> {
        let decl = self.declaration(id, span)?;
        match &decl.kind {
            DeclKind::Table(fields) => Ok(fields),
            _ => Err(Diagnostic::new(
                format!("{} is not a table", decl.name.value),
                span,
            )),
        }
    }

    fn record(
        &self,
        id: DeclId,
        span: &Option<Range<usize>>,
    ) -> Result<&[Spanned<Field>], Diagnostic> {
        let decl = self.declaration(id, span)?;
        match &decl.kind {
            DeclKind::Record(fields) => Ok(fields),
            _ => Err(Diagnostic::new(
                format!("{} is not a record type", decl.name.value),
                span,
            )),
        }
    }

    fn expect_type(
        &self,
        expected: &Type,
        actual: &Type,
        span: &Option<Range<usize>>,
    ) -> Result<(), Diagnostic> {
        if expected == actual {
            return Ok(());
        }
        Err(Diagnostic::new(
            format!(
                "expected type {}, found {}",
                self.type_name(expected),
                self.type_name(actual)
            ),
            span,
        ))
    }

    fn type_name(&self, ty: &Type) -> String {
        let name = |id| {
            self.schema.declaration(id).map_or_else(
                || format!("#{}", id.0),
                |decl| decl.value.name.value.clone(),
            )
        };
        match ty {
            Type::Scalar(scalar) => scalar.name().into(),
            Type::Named(id) | Type::Row(id) => name(*id),
            Type::Ref(id) => format!("ref<{}>", name(*id)),
            Type::Seq(inner) => format!("seq<{}>", self.type_name(inner)),
        }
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

fn find_field<'a>(
    fields: &'a [Spanned<Field>],
    field: &Spanned<FieldId>,
) -> Result<&'a Field, Diagnostic> {
    fields
        .iter()
        .find(|decl| decl.value.id == field.value)
        .map(|decl| &decl.value)
        .ok_or_else(|| {
            Diagnostic::new(
                format!("unknown field ID {}", field.value.0),
                &field.span,
            )
        })
}

fn copy_span<T, U>(original: &Spanned<T>, value: U) -> Spanned<U> {
    Spanned {
        value,
        span: original.span.clone(),
    }
}
