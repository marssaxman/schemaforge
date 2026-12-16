use std::collections::{HashMap, HashSet};
use std::ops::Range;

use crate::ir::ast::{Name, Spanned};

use crate::ir::schema::catalog::{find_field, Catalog, DataKind, Entry};
use crate::ir::schema::*;

trait TypeSlot: ExpressionType {
    fn recorded(&self) -> Option<&Type>;
    fn field<'a>(
        owner: &Name,
        fields: &'a [Spanned<Field>],
        field: &Spanned<Self::Field>,
    ) -> Result<&'a Field, Diagnostic>;
}

impl TypeSlot for () {
    fn recorded(&self) -> Option<&Type> {
        None
    }

    fn field<'a>(
        owner: &Name,
        fields: &'a [Spanned<Field>],
        name: &Name,
    ) -> Result<&'a Field, Diagnostic> {
        fields
            .iter()
            .find(|field| field.value.name.value == name.value)
            .map(|field| &field.value)
            .ok_or_else(|| {
                Diagnostic::new(
                    format!("unknown field {} on {}", name.value, owner.value),
                    &name.span,
                )
                .with_related(&owner.span)
            })
    }
}

impl TypeSlot for Type {
    fn recorded(&self) -> Option<&Type> {
        Some(self)
    }

    fn field<'a>(
        _owner: &Name,
        fields: &'a [Spanned<Field>],
        field: &Spanned<FieldId>,
    ) -> Result<&'a Field, Diagnostic> {
        find_field(fields, field)
    }
}

pub fn check_types(schema: &SchemaIr<()>) -> Result<SchemaIr, Diagnostic> {
    Checker::new(schema)?.run()
}

pub(crate) fn verify_types(schema: &SchemaIr) -> Result<(), Diagnostic> {
    Checker::new(schema)?.run().map(drop)
}

struct Checker<'a, T: ExpressionType> {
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
                DeclKind::Enum(members) => DataKind::Enum(members),
                DeclKind::Specialization(base) => {
                    DataKind::Specialization(base)
                }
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
                DeclKind::Record(_)
                | DeclKind::Enum(_)
                | DeclKind::Specialization(_)
                | DeclKind::Opaque => {}
                DeclKind::Table(table) => {
                    self.catalog.check_unique(&table.fields, &table.unique)?
                }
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
            DeclKind::Enum(members) => DeclKind::Enum(members.clone()),
            DeclKind::Specialization(base) => {
                DeclKind::Specialization(base.clone())
            }
            DeclKind::Opaque => DeclKind::Opaque,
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
                let body = self.block(
                    body,
                    result.as_ref().map(|ty| &ty.value),
                    &mut locals,
                )?;
                if result.is_some() && !always_returns(&body) {
                    return Err(Diagnostic::new(
                        "a value-returning proc needs a return",
                        &body.span,
                    ));
                }
                DeclKind::Proc {
                    parameters: parameters.clone(),
                    result: result.clone(),
                    body,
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

    fn block(
        &self,
        body: &Block<Statement<T>>,
        result: Option<&Type>,
        locals: &mut Locals,
    ) -> Result<Block<Statement>, Diagnostic> {
        let statements = body
            .value
            .iter()
            .map(|stmt| self.statement(stmt, result, locals))
            .collect::<Result<Vec<_>, _>>()?;
        for statement in &statements {
            if let Statement::Let(binding) = &statement.value {
                locals.visible.remove(&binding.id);
            }
        }
        Ok(copy_span(body, statements))
    }

    fn statement(
        &self,
        stmt: &Spanned<Statement<T>>,
        result: Option<&Type>,
        locals: &mut Locals,
    ) -> Result<Spanned<Statement>, Diagnostic> {
        let value = match &stmt.value {
            Statement::Let(binding) => {
                Statement::Let(self.let_binding(binding, &stmt.span, locals)?)
            }
            Statement::If(branch) => Statement::If(Branch {
                condition: self.expression(
                    &branch.condition,
                    Some(&Type::Scalar(Scalar::Bool)),
                    locals,
                )?,
                then_block: self.block(&branch.then_block, result, locals)?,
                else_block: branch
                    .else_block
                    .as_ref()
                    .map(|block| self.block(block, result, locals))
                    .transpose()?,
            }),
            Statement::Assert(condition) => {
                Statement::Assert(self.expression(
                    condition,
                    Some(&Type::Scalar(Scalar::Bool)),
                    locals,
                )?)
            }
            Statement::Call(call) => {
                let parameters = self
                    .catalog
                    .procedure(&call.procedure, call.arguments.len())?;
                let arguments = call
                    .arguments
                    .iter()
                    .zip(parameters)
                    .map(|(value, param)| {
                        self.expression(
                            value,
                            Some(&param.value.ty.value),
                            locals,
                        )
                    })
                    .collect::<Result<_, _>>()?;
                Statement::Call(Call {
                    procedure: call.procedure.clone(),
                    arguments,
                })
            }
            Statement::Update(update) => {
                if update.fields.is_empty() {
                    return Err(Diagnostic::new(
                        "an update needs a field assignment",
                        &stmt.span,
                    ));
                }
                let source = &update.rows.source;
                let members = self.catalog.table(
                    source.value.table.value,
                    &source.value.table.span,
                )?;
                self.enter_row(&source.value, locals)?;
                let filter = self.filter(&update.rows.filter, locals)?;
                let order = update
                    .order
                    .iter()
                    .map(|key| self.order_key(key, locals))
                    .collect::<Result<_, _>>()?;
                let fields = self.assignments(
                    members,
                    &update.fields,
                    &source.span,
                    locals,
                    false,
                )?;
                self.leave_row(source, locals);
                let limit = update
                    .limit
                    .as_ref()
                    .map(|limit| {
                        let limit = limit.try_map(|value| {
                            let value = self.expression(value, None, locals)?;
                            self.catalog
                                .limit_type(&value.value.ty, &value.span)?;
                            Ok(value)
                        })?;
                        limit.verify(|_| Ok(()))?;
                        Ok(limit)
                    })
                    .transpose()?;
                Statement::Update(Update {
                    just_one: update.just_one.clone(),
                    order,
                    limit,
                    rows: Rows {
                        source: source.clone(),
                        filter,
                    },
                    fields,
                })
            }
            Statement::Delete { rows, just_one } => {
                self.enter_row(&rows.source.value, locals)?;
                let filter = self.filter(&rows.filter, locals)?;
                self.leave_row(&rows.source, locals);
                Statement::Delete {
                    rows: Rows {
                        source: rows.source.clone(),
                        filter,
                    },
                    just_one: just_one.clone(),
                }
            }
            Statement::Insert(insert) => {
                Statement::Insert(self.insert(insert, locals)?)
            }
            Statement::BulkInsert(bulk) => {
                let source = self.enter_source(&bulk.source, locals)?;
                let filter = self.filter(&bulk.filter, locals)?;
                let insert = self.insert(&bulk.insert, locals)?;
                locals.leave(source.binding());
                Statement::BulkInsert(BulkInsert {
                    source,
                    filter,
                    insert,
                })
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

    fn let_binding(
        &self,
        binding: &Let<Expr<T>>,
        span: &Span,
        locals: &mut Locals,
    ) -> Result<Let<Expr>, Diagnostic> {
        let expected = binding.annotation.as_ref().map(|ty| &ty.value);
        let value = self.expression(&binding.value, expected, locals)?;
        let ty = binding
            .annotation
            .clone()
            .unwrap_or_else(|| Spanned::new(value.value.ty.clone()));
        locals.enter(&Spanned {
            value: Binding {
                id: binding.id,
                name: binding.name.clone(),
                ty,
            },
            span: span.clone(),
        })?;
        Ok(Let {
            id: binding.id,
            name: binding.name.clone(),
            annotation: binding.annotation.clone(),
            value,
        })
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
                self.literal_type(
                    value,
                    expected,
                    expr.value.ty.recorded(),
                    &expr.span,
                )?,
                ExprKind::Literal(value.clone()),
            ),
            ExprKind::Body(body) => {
                let bindings = body
                    .bindings
                    .iter()
                    .map(|binding| {
                        let local = self.let_binding(
                            &binding.value,
                            &binding.span,
                            locals,
                        )?;
                        Ok(copy_span(binding, local))
                    })
                    .collect::<Result<Vec<_>, Diagnostic>>()?;
                let result = Box::new(self.expression(
                    &body.result,
                    expected,
                    locals,
                )?);
                for binding in &bindings {
                    locals.visible.remove(&binding.value.id);
                }
                (
                    result.value.ty.clone(),
                    ExprKind::Body(ExpressionBody { bindings, result }),
                )
            }
            ExprKind::Field { base, field } => {
                let base = self.expression(base, None, locals)?;
                let (owner, fields) =
                    self.catalog.field_owner(&base.value.ty, &field.span)?;
                let declaration = T::field(owner, fields, field)?;
                (
                    declaration.ty.value.clone(),
                    ExprKind::Field {
                        base: Box::new(base),
                        field: copy_span(field, declaration.id),
                    },
                )
            }
            ExprKind::Construct { record, fields } => {
                let members =
                    self.catalog.record(record.value, &record.span)?;
                let fields = self
                    .assignments(members, fields, &expr.span, locals, true)?;
                (
                    Type::Named(record.value),
                    ExprKind::Construct {
                        record: record.clone(),
                        fields,
                    },
                )
            }
            ExprKind::Compute(compute) => {
                let result_hint = expected.or(expr.value.ty.recorded());
                let compute = self.compute(compute, result_hint, locals)?;
                let ty = compute_type(
                    &self.catalog,
                    &compute,
                    |value| (&value.value.ty, &value.span),
                    result_hint,
                    &expr.span,
                )?;
                (ty, ExprKind::Compute(compute))
            }
            ExprKind::Select {
                source,
                filter,
                maybe_one,
                first,
                order,
                projection,
                terminal_span,
            } => {
                let input = self.enter_source(&source.value, locals)?;
                let filter = self.filter(filter, locals)?;
                if first.is_some() && (maybe_one.is_some() || !order.is_empty())
                {
                    return Err(Diagnostic::new(
                        "first cannot combine with maybe-one or separate sort keys",
                        &expr.span,
                    ));
                }
                if let Some(first) = first {
                    first.check_source(matches!(
                        input,
                        SelectSource::Sequence { .. }
                    ))?;
                }
                let first = first
                    .as_ref()
                    .map(|first| {
                        first.try_map_keys(|key| self.order_key(key, locals))
                    })
                    .transpose()?;
                let order = order
                    .iter()
                    .map(|key| self.order_key(key, locals))
                    .collect::<Result<_, _>>()?;
                let projection = self.expression(projection, None, locals)?;
                locals.leave(input.binding());
                let element = Box::new(projection.value.ty.clone());
                let ty = if maybe_one.is_some() || first.is_some() {
                    Type::Optional(element)
                } else {
                    Type::Seq(element)
                };
                (
                    ty,
                    ExprKind::Select {
                        source: Box::new(copy_span(source, input)),
                        filter,
                        maybe_one: maybe_one.clone(),
                        first,
                        order,
                        projection: Box::new(projection),
                        terminal_span: terminal_span.clone(),
                    },
                )
            }
            ExprKind::Take(take) => {
                let rows = &take.rows;
                let source = &rows.source;
                if source.value.binding.is_none() {
                    return Err(Diagnostic::new(
                        "take requires a row binding",
                        &source.span,
                    ));
                }
                self.enter_row(&source.value, locals)?;
                let filter = self.filter(&rows.filter, locals)?;
                let order = take
                    .order
                    .iter()
                    .map(|key| self.order_key(key, locals))
                    .collect::<Result<_, Diagnostic>>()?;
                self.leave_row(source, locals);
                let ty = take.result_type();
                (
                    ty,
                    ExprKind::Take(Take {
                        rows: Rows {
                            source: source.clone(),
                            filter,
                        },
                        maybe_one: take.maybe_one.clone(),
                        order,
                    }),
                )
            }
            ExprKind::Count(selection) | ExprKind::ExistsRows(selection) => {
                let source =
                    self.enter_source(&selection.source.value, locals)?;
                let filter = self.filter(&selection.filter, locals)?;
                locals.leave(source.binding());
                let selection = Selection {
                    source: Box::new(copy_span(&selection.source, source)),
                    filter,
                };
                if matches!(expr.value.kind, ExprKind::ExistsRows(_)) {
                    (
                        Type::Scalar(Scalar::Bool),
                        ExprKind::ExistsRows(selection),
                    )
                } else {
                    (Type::Scalar(Scalar::U64), ExprKind::Count(selection))
                }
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

    fn order_key(
        &self,
        key: &Spanned<OrderKey<Expr<T>>>,
        locals: &mut Locals,
    ) -> Result<Spanned<OrderKey<Expr>>, Diagnostic> {
        let value = self.expression(&key.value.value, None, locals)?;
        self.catalog.ordering_type(&value.value.ty, &value.span)?;
        Ok(copy_span(
            key,
            OrderKey {
                value: Box::new(value),
                descending: key.value.descending,
            },
        ))
    }

    fn enter_source(
        &self,
        source: &SelectSource<Expr<T>, T>,
        locals: &mut Locals,
    ) -> Result<SelectSource<Expr>, Diagnostic> {
        Ok(match source {
            SelectSource::Table(scan) => {
                self.enter_row(scan, locals)?;
                SelectSource::Table(scan.clone())
            }
            SelectSource::Sequence { value, binding } => {
                let value = Box::new(self.expression(value, None, locals)?);
                let binding =
                    self.enter_sequence(&value, binding.as_ref(), locals)?;
                SelectSource::Sequence { value, binding }
            }
        })
    }

    fn enter_sequence(
        &self,
        source: &Expr,
        binding: Option<&Spanned<Binding<T>>>,
        locals: &mut Locals,
    ) -> Result<Option<Spanned<Binding>>, Diagnostic> {
        let element = self
            .catalog
            .sequence_element(&source.value.ty, &source.span)?;
        binding
            .map(|binding| {
                let ty = &binding.value.ty;
                if let Some(recorded) = ty.value.recorded() {
                    self.catalog.expect_type(element, recorded, &ty.span)?;
                }
                let binding = copy_span(
                    binding,
                    Binding {
                        id: binding.value.id,
                        name: binding.value.name.clone(),
                        ty: copy_span(ty, element.clone()),
                    },
                );
                locals.enter(&binding)?;
                Ok(binding)
            })
            .transpose()
    }

    fn enter_row(
        &self,
        source: &Scan,
        locals: &mut Locals,
    ) -> Result<(), Diagnostic> {
        let table = &source.table;
        self.catalog.table(table.value, &table.span)?;
        if let Some(binding) = &source.binding {
            self.catalog.expect_type(
                &Type::Row(table.value),
                &binding.value.ty.value,
                &binding.span,
            )?;
            locals.enter(binding)?;
        }
        Ok(())
    }

    fn leave_row(&self, source: &Spanned<Scan>, locals: &mut Locals) {
        locals.leave(source.value.binding.as_ref());
    }

    fn filter(
        &self,
        filter: &Option<Box<Expr<T>>>,
        locals: &mut Locals,
    ) -> Result<Option<Box<Expr>>, Diagnostic> {
        filter
            .as_ref()
            .map(|expr| {
                self.expression(expr, Some(&Type::Scalar(Scalar::Bool)), locals)
                    .map(Box::new)
            })
            .transpose()
    }

    fn compute(
        &self,
        compute: &Compute<Expr<T>>,
        expected: Option<&Type>,
        locals: &mut Locals,
    ) -> Result<Compute<Expr>, Diagnostic> {
        let boolean = Type::Scalar(Scalar::Bool);
        Ok(match compute {
            Compute::Equal(a, b) => {
                let (a, b) = self.common_type(a, b, locals)?;
                Compute::Equal(Box::new(a), Box::new(b))
            }
            Compute::NotEqual(a, b) => {
                let (a, b) = self.common_type(a, b, locals)?;
                Compute::NotEqual(Box::new(a), Box::new(b))
            }
            Compute::In(value, sequence) => {
                let sequence = self.expression(sequence, None, locals)?;
                let element = self
                    .catalog
                    .sequence_element(&sequence.value.ty, &sequence.span)?;
                let value = self.expression(value, Some(element), locals)?;
                Compute::In(Box::new(value), Box::new(sequence))
            }
            Compute::Add(a, b) => {
                let (a, b) = self.common_type(a, b, locals)?;
                Compute::Add(Box::new(a), Box::new(b))
            }
            Compute::Not(value) => Compute::Not(Box::new(self.expression(
                value,
                Some(&boolean),
                locals,
            )?)),
            Compute::Some(value) => {
                let element = if let Some(ty) = expected {
                    self.catalog.optional_element(ty, &value.span)?
                } else {
                    None
                };
                Compute::Some(Box::new(
                    self.expression(value, element, locals)?,
                ))
            }
            Compute::Specialize { target, value } => {
                let base = self.catalog.specialization_base(target)?;
                Compute::Specialize {
                    target: target.clone(),
                    value: Box::new(self.expression(
                        value,
                        Some(base),
                        locals,
                    )?),
                }
            }
            Compute::EnumMember {
                enumeration,
                member,
            } => Compute::EnumMember {
                enumeration: enumeration.clone(),
                member: member.clone(),
            },
            Compute::Greater(a, b) => {
                let (a, b) = self.common_type(a, b, locals)?;
                Compute::Greater(Box::new(a), Box::new(b))
            }
            Compute::GreaterEqual(a, b) => {
                let (a, b) = self.common_type(a, b, locals)?;
                Compute::GreaterEqual(Box::new(a), Box::new(b))
            }
            Compute::Less(a, b) => {
                let (a, b) = self.common_type(a, b, locals)?;
                Compute::Less(Box::new(a), Box::new(b))
            }
            Compute::LessEqual(a, b) => {
                let (a, b) = self.common_type(a, b, locals)?;
                Compute::LessEqual(Box::new(a), Box::new(b))
            }
            Compute::Subtract(a, b) => {
                let (a, b) = self.common_type(a, b, locals)?;
                Compute::Subtract(Box::new(a), Box::new(b))
            }
            Compute::Or(a, b) => Compute::Or(
                Box::new(self.expression(a, Some(&boolean), locals)?),
                Box::new(self.expression(b, Some(&boolean), locals)?),
            ),
            Compute::And(a, b) => Compute::And(
                Box::new(self.expression(a, Some(&boolean), locals)?),
                Box::new(self.expression(b, Some(&boolean), locals)?),
            ),
            Compute::If(test, yes, no) => {
                let test = self.expression(test, Some(&boolean), locals)?;
                let (yes, no) = self.common_type(yes, no, locals)?;
                Compute::If(Box::new(test), Box::new(yes), Box::new(no))
            }
            Compute::Require(value) => Compute::Require(Box::new(
                self.expression(value, None, locals)?,
            )),
            Compute::Exists(value) => {
                Compute::Exists(Box::new(self.expression(value, None, locals)?))
            }
            Compute::CountSequence(value) => Compute::CountSequence(Box::new(
                self.expression(value, None, locals)?,
            )),
            Compute::QueryCall { query, arguments } => {
                let (parameters, _) =
                    self.catalog.query(query, arguments.len())?;
                let arguments = arguments
                    .iter()
                    .zip(parameters)
                    .map(|(value, param)| {
                        self.expression(
                            value,
                            Some(&param.value.ty.value),
                            locals,
                        )
                    })
                    .collect::<Result<_, _>>()?;
                Compute::QueryCall {
                    query: query.clone(),
                    arguments,
                }
            }
        })
    }

    fn common_type(
        &self,
        a: &Expr<T>,
        b: &Expr<T>,
        locals: &mut Locals,
    ) -> Result<(Expr, Expr), Diagnostic> {
        if prefer_right_type(a, b) {
            let b = self.expression(b, None, locals)?;
            let a = self.expression(a, Some(&b.value.ty), locals)?;
            Ok((a, b))
        } else {
            let a = self.expression(a, None, locals)?;
            let b = self.expression(b, Some(&a.value.ty), locals)?;
            Ok((a, b))
        }
    }

    fn literal_type(
        &self,
        literal: &Literal,
        expected: Option<&Type>,
        recorded: Option<&Type>,
        span: &Option<Range<usize>>,
    ) -> Result<Type, Diagnostic> {
        if matches!(literal, Literal::None) {
            if let Some(ty) = expected.or(recorded) {
                if self.catalog.optional_element(ty, span)?.is_some() {
                    return Ok(ty.clone());
                }
            }
            return Err(Diagnostic::new(
                "none requires a known optional type",
                span,
            ));
        }
        let scalar = match literal {
            Literal::Integer(_) | Literal::NegativeInteger(_) => {
                let scalar = match expected {
                    Some(Type::Scalar(scalar))
                        if scalar.integer_range().is_some() =>
                    {
                        *scalar
                    }
                    _ => Scalar::I64,
                };
                if !literal.fits_type(&Type::Scalar(scalar)) {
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
            Literal::None => unreachable!(),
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
                true,
            )?,
        })
    }

    fn assignments(
        &self,
        members: &[Spanned<Field>],
        assignments: &[Spanned<Assignment<T>>],
        span: &Option<Range<usize>>,
        locals: &mut Locals,
        complete: bool,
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
            complete
                && !field.value.identity
                && !seen.contains_key(&field.value.id)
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

fn always_returns(block: &Block<Statement>) -> bool {
    block.value.iter().any(|statement| match &statement.value {
        Statement::Return(_) => true,
        Statement::If(branch) => {
            always_returns(&branch.then_block)
                && branch.else_block.as_ref().is_some_and(always_returns)
        }
        _ => false,
    })
}

fn prefer_right_type<T: ExpressionType>(
    left: &Expr<T>,
    right: &Expr<T>,
) -> bool {
    use ExprKind::{Body, Compute as Op, Literal as Lit};
    match (&left.value.kind, &right.value.kind) {
        (Body(body), _) => prefer_right_type(&body.result, right),
        (_, Body(body)) => prefer_right_type(left, &body.result),
        (Op(Compute::Some(a)), Op(Compute::Some(b))) => prefer_right_type(a, b),
        (_, Lit(Literal::None)) => false,
        (Lit(Literal::None), _) => true,
        (Lit(_) | Op(Compute::Some(_)), Lit(_) | Op(Compute::Some(_))) => false,
        (Lit(_) | Op(Compute::Some(_)), _) => true,
        _ => false,
    }
}

impl Locals {
    fn leave(&mut self, binding: Option<&Spanned<Binding>>) {
        if let Some(binding) = binding {
            self.visible.remove(&binding.value.id);
        }
    }

    fn enter(&mut self, binding: &Spanned<Binding>) -> Result<(), Diagnostic> {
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

fn copy_span<T, U>(original: &Spanned<T>, value: U) -> Spanned<U> {
    Spanned {
        value,
        span: original.span.clone(),
    }
}

type Span = Option<Range<usize>>;

pub(crate) fn compute_type<'b, V: 'b>(
    catalog: &Catalog,
    compute: &'b Compute<V>,
    type_and_span: impl Fn(&'b V) -> (&'b Type, &'b Span),
    result_hint: Option<&Type>,
    span: &Span,
) -> Result<Type, Diagnostic> {
    let boolean = Type::Scalar(Scalar::Bool);
    let check = |expected: &Type, value: &'b V| {
        let (actual, span) = type_and_span(value);
        catalog.expect_type(expected, actual, span)
    };
    Ok(match compute {
        Compute::Equal(a, b) | Compute::NotEqual(a, b) => {
            let (ty, span) = type_and_span(a);
            catalog.equality_type(ty, span)?;
            check(ty, b)?;
            boolean
        }
        Compute::In(value, sequence) => {
            let (ty, span) = type_and_span(sequence);
            let element = catalog.sequence_element(ty, span)?;
            catalog.equality_type(element, span)?;
            check(element, value)?;
            boolean
        }
        Compute::Greater(a, b)
        | Compute::GreaterEqual(a, b)
        | Compute::Less(a, b)
        | Compute::LessEqual(a, b) => {
            let (ty, span) = type_and_span(a);
            catalog.ordering_type(ty, span)?;
            check(ty, b)?;
            boolean
        }
        Compute::Subtract(a, b) | Compute::Add(a, b) => {
            let (ty, span) = type_and_span(a);
            if !matches!(ty, Type::Scalar(scalar) if scalar.integer_range().is_some())
            {
                return Err(Diagnostic::new(
                    if matches!(compute, Compute::Add(..)) {
                        "addition requires integers"
                    } else {
                        "subtraction requires integers"
                    },
                    span,
                ));
            }
            check(ty, b)?;
            ty.clone()
        }
        Compute::Not(value) => {
            check(&boolean, value)?;
            boolean
        }
        Compute::Some(value) => {
            if let Some(ty) = result_hint {
                if let Some(element) = catalog.optional_element(ty, span)? {
                    check(element, value)?;
                    return Ok(ty.clone());
                }
            }
            Type::Optional(Box::new(type_and_span(value).0.clone()))
        }
        Compute::Specialize { target, value } => {
            check(catalog.specialization_base(target)?, value)?;
            Type::Named(target.value)
        }
        Compute::EnumMember {
            enumeration,
            member,
        } => catalog.enum_member(enumeration, member)?,
        Compute::Or(a, b) | Compute::And(a, b) => {
            check(&boolean, a)?;
            check(&boolean, b)?;
            boolean
        }
        Compute::If(test, yes, no) => {
            check(&boolean, test)?;
            let (ty, _) = type_and_span(yes);
            check(ty, no)?;
            ty.clone()
        }
        Compute::Require(value) => {
            let (ty, _) = type_and_span(value);
            let Some(element) = catalog.optional_element(ty, span)? else {
                return Err(Diagnostic::new(
                    "require expects an optional value",
                    span,
                ));
            };
            element.clone()
        }
        Compute::Exists(value) => {
            if !matches!(
                catalog.underlying_type(type_and_span(value).0, span)?,
                Type::Optional(_) | Type::Seq(_) | Type::Ref(_)
            ) {
                return Err(Diagnostic::new(
                    "exists expects an optional, sequence, or reference value",
                    span,
                ));
            }
            boolean
        }
        Compute::CountSequence(value) => {
            let (ty, span) = type_and_span(value);
            catalog.sequence_element(ty, span)?;
            Type::Scalar(Scalar::U64)
        }
        Compute::QueryCall { query, arguments } => {
            let (parameters, result) = catalog.query(query, arguments.len())?;
            for (argument, parameter) in arguments.iter().zip(parameters) {
                check(&parameter.value.ty.value, argument)?;
            }
            result.value.clone()
        }
    })
}
