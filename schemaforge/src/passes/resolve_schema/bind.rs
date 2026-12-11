use std::collections::HashMap;
use std::ops::Range;

use crate::ir::ast::{self, Name, Spanned};
use crate::ir::schema::*;

use super::collect::{declaration_name, predeclared, Declarations, Symbol};

pub fn bind(
    declarations: &Declarations<'_>,
) -> Result<SchemaIr<()>, Diagnostic> {
    let schema = &declarations.input.schema;
    let binder = Binder { declarations };
    Ok(SchemaIr {
        name: schema.value.name.clone(),
        span: schema.span.clone(),
        declarations: schema
            .value
            .declarations
            .iter()
            .map(|decl| binder.declaration(decl))
            .collect::<Result<_, _>>()?,
    })
}

#[derive(Default)]
struct Scope {
    locals: Vec<Local>,
    next_id: u32,
}

struct Local {
    id: LocalId,
    name: Name,
    ty: Option<Spanned<Type>>,
}

struct Binder<'a, 'src> {
    declarations: &'a Declarations<'src>,
}

impl Binder<'_, '_> {
    fn declaration(
        &self,
        decl: &ast::Decl,
    ) -> Result<Spanned<Declaration<()>>, Diagnostic> {
        let name = declaration_name(decl);
        let id = self.symbol(name)?.id;
        let kind = match &decl.value {
            ast::DeclKind::Type { ty, .. } => {
                DeclKind::Record(self.record_type(ty)?)
            }
            ast::DeclKind::Table { members, .. } => DeclKind::Table(Table {
                fields: self.table_fields(id, members)?,
                unique: members
                    .iter()
                    .filter_map(|member| {
                        let ast::TableMemberKind::Unique(names) = &member.value
                        else {
                            return None;
                        };
                        Some(
                            names
                                .iter()
                                .map(|name| {
                                    self.field(
                                        self.symbol(declaration_name(decl))?,
                                        name,
                                    )
                                })
                                .collect::<Result<Vec<_>, _>>()
                                .map(|fields| with_span(member, fields)),
                        )
                    })
                    .collect::<Result<_, _>>()?,
            }),
            ast::DeclKind::Proc {
                parameters,
                result,
                body,
                ..
            } => {
                let (parameters, mut scope) = self.parameters(parameters)?;
                let result =
                    result.as_ref().map(|ty| self.ty(ty)).transpose()?;
                let statements = body
                    .value
                    .iter()
                    .map(|stmt| self.statement(stmt, &mut scope))
                    .collect::<Result<_, _>>()?;
                DeclKind::Proc {
                    parameters,
                    result,
                    body: with_span(body, statements),
                }
            }
            ast::DeclKind::Query {
                parameters,
                result,
                body,
                ..
            } => {
                let (parameters, mut scope) = self.parameters(parameters)?;
                let result = self.ty(result)?;
                if !body.value.bindings.is_empty() {
                    return Err(unsupported("local let bindings", &body.span));
                }
                let value = self.expression(&body.value.result, &mut scope)?;
                DeclKind::Query {
                    parameters,
                    result,
                    body: value,
                }
            }
            ast::DeclKind::Opaque(_) => DeclKind::Opaque,
        };
        Ok(with_span(
            decl,
            Declaration {
                id,
                name: name.clone(),
                kind,
            },
        ))
    }

    fn record_type(
        &self,
        ty: &ast::Type,
    ) -> Result<Vec<Spanned<Field>>, Diagnostic> {
        let ast::TypeKind::Record(fields) = &ty.value else {
            return Err(unsupported(
                "type definitions other than records",
                &ty.span,
            ));
        };
        let mut names = HashMap::new();
        fields
            .iter()
            .enumerate()
            .map(|(index, field)| {
                self.data_field(index, &mut names, &field.value, &field.span)
            })
            .collect()
    }

    fn table_fields(
        &self,
        table: DeclId,
        members: &[ast::TableMember],
    ) -> Result<Vec<Spanned<Field>>, Diagnostic> {
        let mut names = HashMap::new();
        let mut identity: Option<&Name> = None;
        members
            .iter()
            .enumerate()
            .filter(|(_, member)| {
                !matches!(member.value, ast::TableMemberKind::Unique(_))
            })
            .map(|(index, member)| match &member.value {
                ast::TableMemberKind::Field(field) => {
                    self.data_field(index, &mut names, field, &member.span)
                }
                ast::TableMemberKind::Identity(name) => {
                    unique_field(&mut names, name)?;
                    if let Some(previous) = identity.replace(name) {
                        return Err(Diagnostic::new(
                            "a table can have only one identity",
                            &name.span,
                        )
                        .with_related(&previous.span));
                    }
                    Ok(with_span(
                        member,
                        Field {
                            id: field_id(index),
                            name: name.clone(),
                            ty: with_span(name, Type::Ref(table)),
                            identity: true,
                        },
                    ))
                }
                ast::TableMemberKind::Unique(_) => {
                    unreachable!("constraints are collected separately")
                }
            })
            .collect()
    }

    fn data_field<'a>(
        &self,
        index: usize,
        names: &mut HashMap<&'a str, &'a Name>,
        field: &'a ast::TypedNameData,
        span: &Option<std::ops::Range<usize>>,
    ) -> Result<Spanned<Field>, Diagnostic> {
        unique_field(names, &field.name)?;
        Ok(Spanned {
            span: span.clone(),
            value: Field {
                id: field_id(index),
                name: field.name.clone(),
                ty: self.ty(&field.ty)?,
                identity: false,
            },
        })
    }

    fn ty(&self, ty: &ast::Type) -> Result<Spanned<Type>, Diagnostic> {
        let value = match &ty.value {
            ast::TypeKind::Named(name) => {
                if let Some(scalar) = Scalar::from_name(&name.value) {
                    Type::Scalar(scalar)
                } else {
                    let symbol = self.symbol(name)?;
                    match &symbol.decl.value {
                        ast::DeclKind::Type { .. } => Type::Named(symbol.id),
                        ast::DeclKind::Opaque(_) => Type::Opaque(symbol.id),
                        ast::DeclKind::Table { .. } => Type::Row(symbol.id),
                        _ => {
                            return Err(Diagnostic::new(
                                format!(
                                    "{} does not name a supported type",
                                    name.value
                                ),
                                &name.span,
                            ))
                        }
                    }
                }
            }
            ast::TypeKind::Ref(name) => Type::Ref(self.table(name)?.id),
            ast::TypeKind::Optional(inner) => {
                Type::Optional(Box::new(self.ty(inner)?.value))
            }
            ast::TypeKind::Seq(element) => {
                Type::Seq(Box::new(self.ty(element)?.value))
            }
            _ => return Err(unsupported("this type expression", &ty.span)),
        };
        Ok(with_span(ty, value))
    }

    fn parameters(
        &self,
        parameters: &[ast::TypedName],
    ) -> Result<(Vec<Spanned<Binding>>, Scope), Diagnostic> {
        let mut scope = Scope::default();
        let parameters = parameters
            .iter()
            .map(|param| {
                let name = &param.value.name;
                let ty = self.ty(&param.value.ty)?;
                let id = self.bind_local(&mut scope, name, Some(ty.clone()))?;
                Ok(with_span(
                    param,
                    Binding {
                        id,
                        name: name.clone(),
                        ty,
                    },
                ))
            })
            .collect::<Result<_, Diagnostic>>()?;
        Ok((parameters, scope))
    }

    fn statement(
        &self,
        stmt: &ast::Stmt,
        scope: &mut Scope,
    ) -> Result<Spanned<Statement<()>>, Diagnostic> {
        let value = match &stmt.value {
            ast::StmtKind::Let(local) => {
                let annotation =
                    local.ty.as_ref().map(|ty| self.ty(ty)).transpose()?;
                let value = self.expression(&local.value, scope)?;
                let id =
                    self.bind_local(scope, &local.name, annotation.clone())?;
                Statement::Let(Let {
                    id,
                    name: local.name.clone(),
                    annotation,
                    value,
                })
            }
            ast::StmtKind::Update {
                cardinality: None,
                target,
                selection,
                assignments,
            } => {
                let table = self.table(&target.value.table)?;
                let outer = scope.locals.len();
                let rows = self.rows(
                    target,
                    &target.value.table,
                    target.value.binding.as_ref(),
                    selection,
                    scope,
                    false,
                )?;
                let fields = self.assignments(table, assignments, scope)?;
                scope.locals.truncate(outer);
                Statement::Update { rows, fields }
            }
            ast::StmtKind::Delete {
                cardinality: None,
                target,
                selection,
            } => {
                let outer = scope.locals.len();
                let rows = self.rows(
                    target,
                    &target.value.table,
                    target.value.binding.as_ref(),
                    selection,
                    scope,
                    false,
                )?;
                scope.locals.truncate(outer);
                Statement::Delete(rows)
            }
            ast::StmtKind::Insert(insert) => {
                Statement::Insert(self.insert(insert, scope)?)
            }
            ast::StmtKind::BulkInsert {
                table: table_name,
                from,
                record,
            } => {
                let table = self.table(table_name)?;
                let from = &from.value;
                if from.selection != ast::Selection::default() {
                    return Err(unsupported(
                        "bulk insert selection modifiers",
                        &stmt.span,
                    ));
                }
                let source = self.expression(&from.source, scope)?;
                let outer = scope.locals.len();
                let binding = from.binding.as_ref().map(|name| {
                    let ast::ExprKind::Name(source_name) = &from.source.value else {
                        return Err(unsupported("bulk insert aliases on non-local sources", &from.source.span));
                    };
                    let local = self.local(scope, source_name)?;
                    let Some(Type::Seq(element)) = local.ty.as_ref().map(|ty| &ty.value) else {
                        return Err(Diagnostic::new("expected a sequence with a declared element type", &from.source.span));
                    };
                    let ty = Spanned::new(*element.clone());
                    let id = self.bind_local(scope, name, Some(ty.clone()))?;
                    Ok(with_span(name, Binding { id, name: name.clone(), ty }))
                }).transpose()?;
                let insert = Insert {
                    table: with_span(table_name, table.id),
                    fields: self.assignments(table, &record.value, scope)?,
                };
                scope.locals.truncate(outer);
                Statement::BulkInsert(BulkInsert {
                    source,
                    binding,
                    insert,
                })
            }
            ast::StmtKind::Return(value) => Statement::Return(
                value
                    .as_ref()
                    .map(|value| self.expression(value, scope))
                    .transpose()?,
            ),
            _ => return Err(unsupported("this statement", &stmt.span)),
        };
        Ok(with_span(stmt, value))
    }

    fn expression(
        &self,
        expr: &ast::Expr,
        scope: &mut Scope,
    ) -> Result<Expr<()>, Diagnostic> {
        let kind = match &expr.value {
            ast::ExprKind::Name(name) => {
                ExprKind::Local(self.local(scope, name)?.id)
            }
            ast::ExprKind::Integer(value) => {
                let value = value.parse().map_err(|_| {
                    Diagnostic::new("integer literal exceeds u64", &expr.span)
                })?;
                ExprKind::Literal(Literal::Integer(value))
            }
            ast::ExprKind::Text(value) => {
                ExprKind::Literal(Literal::Text(value.clone()))
            }
            ast::ExprKind::Bool(value) => {
                ExprKind::Literal(Literal::Bool(*value))
            }
            ast::ExprKind::Field { base, name } => {
                let ast::ExprKind::Name(local) = &base.value else {
                    return Err(unsupported(
                        "field access on this expression",
                        &base.span,
                    ));
                };
                let binding = self.local(scope, local)?;
                let Some(ty) = &binding.ty else {
                    return Err(unsupported(
                        "field access on an inferred local",
                        &name.span,
                    ));
                };
                let (Type::Named(owner) | Type::Row(owner)) = &ty.value else {
                    return Err(Diagnostic::new(
                        "field access requires a record or row value",
                        &name.span,
                    ));
                };
                let symbol = self.symbol_for(*owner);
                let field = self.field(symbol, name)?;
                let base = with_span(
                    base,
                    Expression {
                        ty: (),
                        kind: ExprKind::Local(binding.id),
                    },
                );
                ExprKind::Field {
                    base: Box::new(base),
                    field,
                }
            }
            ast::ExprKind::Unary { operator, operand }
                if operator.value == ast::UnaryOp::Require =>
            {
                ExprKind::Compute(Compute::Require(Box::new(
                    self.expression(operand, scope)?,
                )))
            }
            ast::ExprKind::Exists(value) => ExprKind::Compute(Compute::Exists(
                Box::new(self.expression(value, scope)?),
            )),
            ast::ExprKind::Binary {
                operator,
                left,
                right,
            } => {
                let left = self.expression(left, scope)?;
                let right = self.expression(right, scope)?;
                if let (ExprKind::Literal(a), ExprKind::Literal(b)) =
                    (&left.value.kind, &right.value.kind)
                {
                    if let Some(literal) =
                        fold_binary_literals(operator.value, a, b, &expr.span)?
                    {
                        return Ok(with_span(
                            expr,
                            Expression {
                                ty: (),
                                kind: ExprKind::Literal(literal),
                            },
                        ));
                    }
                }
                let left = Box::new(left);
                let right = Box::new(right);
                ExprKind::Compute(match operator.value {
                    ast::BinaryOp::Eq => Compute::Equal(left, right),
                    ast::BinaryOp::Gt => Compute::Greater(left, right),
                    ast::BinaryOp::Le => Compute::LessEqual(left, right),
                    ast::BinaryOp::Subtract => Compute::Subtract(left, right),
                    ast::BinaryOp::Or => Compute::Or(left, right),
                    ast::BinaryOp::And => Compute::And(left, right),
                    _ => {
                        return Err(unsupported(
                            "this binary operator",
                            &operator.span,
                        ))
                    }
                })
            }
            ast::ExprKind::If {
                condition,
                then_expr,
                else_expr,
            } => ExprKind::Compute(Compute::If(
                Box::new(self.expression(condition, scope)?),
                Box::new(self.expression(then_expr, scope)?),
                Box::new(self.expression(else_expr, scope)?),
            )),
            ast::ExprKind::Call { callee, arguments } => {
                let ast::ExprKind::Name(name) = &callee.value else {
                    return Err(unsupported("this call target", &callee.span));
                };
                let symbol = self.symbol(name)?;
                if matches!(symbol.decl.value, ast::DeclKind::Query { .. }) {
                    let arguments = arguments
                        .iter()
                        .map(|arg| self.expression(arg, scope))
                        .collect::<Result<_, _>>()?;
                    return Ok(with_span(
                        expr,
                        Expression {
                            ty: (),
                            kind: ExprKind::Compute(Compute::QueryCall {
                                query: with_span(name, symbol.id),
                                arguments,
                            }),
                        },
                    ));
                }
                if !matches!(&symbol.decl.value, ast::DeclKind::Type { ty, .. } if matches!(ty.value, ast::TypeKind::Record(_)))
                {
                    return Err(unsupported(
                        "calls other than named record constructors",
                        &callee.span,
                    ));
                }
                let [argument] = arguments.as_slice() else {
                    return Err(Diagnostic::new(
                        "a record constructor takes one argument",
                        &expr.span,
                    ));
                };
                let ast::ExprKind::Record(fields) = &argument.value else {
                    return Err(unsupported(
                        "a constructor argument other than a field initializer",
                        &argument.span,
                    ));
                };
                ExprKind::Construct {
                    record: with_span(name, symbol.id),
                    fields: self.assignments(symbol, fields, scope)?,
                }
            }
            ast::ExprKind::Insert(insert) => {
                ExprKind::Insert(self.insert(insert, scope)?)
            }
            ast::ExprKind::Pipeline(pipeline) => {
                self.select(pipeline, scope)?
            }
            _ => return Err(unsupported("this expression", &expr.span)),
        };
        Ok(with_span(expr, Expression { ty: (), kind }))
    }

    fn select(
        &self,
        pipeline: &ast::Pipeline,
        scope: &mut Scope,
    ) -> Result<ExprKind<()>, Diagnostic> {
        let from = &pipeline.from.value;
        let ast::ExprKind::Name(table) = &from.source.value else {
            return Err(unsupported(
                "a pipeline source other than a bare table",
                &from.source.span,
            ));
        };
        let outer = scope.locals.len();
        let uses_first = matches!(&pipeline.terminal.value, ast::TerminalKind::Select { mode: Some(mode), .. } if mode.value == ast::SelectMode::First);
        let rows = self.rows(
            &pipeline.from,
            table,
            from.binding.as_ref(),
            &from.selection,
            scope,
            uses_first,
        )?;
        let kind = match &pipeline.terminal.value {
            ast::TerminalKind::Select { mode, value } => {
                let mut first = None;
                let maybe_one = match mode {
                    None => None,
                    Some(mode) if mode.value == ast::SelectMode::First => {
                        let Some([key]) = from
                            .selection
                            .order_by
                            .as_ref()
                            .map(|order| order.value.as_slice())
                        else {
                            return Err(unsupported(
                                "first without exactly one sort key",
                                &mode.span,
                            ));
                        };
                        let descending =
                            key.value.direction.as_ref().is_some_and(
                                |direction| {
                                    direction.value == ast::SortDirection::Desc
                                },
                            );
                        first = Some(with_span(
                            key,
                            OrderKey {
                                value: Box::new(
                                    self.expression(&key.value.value, scope)?,
                                ),
                                descending,
                            },
                        ));
                        None
                    }
                    Some(mode)
                        if mode.value
                            == ast::SelectMode::Cardinality(
                                ast::Cardinality::MaybeOne,
                            ) =>
                    {
                        Some(with_span(mode, ()))
                    }
                    Some(mode) => {
                        return Err(unsupported(
                            "this select modifier",
                            &mode.span,
                        ))
                    }
                };
                ExprKind::Select {
                    source: rows.source,
                    filter: rows.filter,
                    maybe_one,
                    first,
                    projection: Box::new(self.expression(value, scope)?),
                    terminal_span: pipeline.terminal.span.clone(),
                }
            }
            ast::TerminalKind::Count => ExprKind::Count(rows),
            _ => {
                return Err(unsupported(
                    "this pipeline terminal",
                    &pipeline.terminal.span,
                ))
            }
        };
        scope.locals.truncate(outer);
        Ok(kind)
    }

    fn rows<T>(
        &self,
        span: &Spanned<T>,
        table: &Name,
        alias: Option<&Name>,
        selection: &ast::Selection,
        scope: &mut Scope,
        allow_order: bool,
    ) -> Result<Rows<Expr<()>>, Diagnostic> {
        if (selection.order_by.is_some() && !allow_order)
            || selection.limit.is_some()
        {
            return Err(unsupported("order by and limit", &span.span));
        }
        let table = with_span(table, self.table(table)?.id);
        let binding = alias
            .map(|name| {
                let ty = Spanned::new(Type::Row(table.value));
                let id = self.bind_local(scope, name, Some(ty.clone()))?;
                Ok::<_, Diagnostic>(with_span(
                    name,
                    Binding {
                        id,
                        name: name.clone(),
                        ty,
                    },
                ))
            })
            .transpose()?;
        let filter = selection
            .filter
            .as_ref()
            .map(|value| self.expression(value, scope).map(Box::new))
            .transpose()?;
        Ok(Rows {
            source: Box::new(with_span(span, Scan { table, binding })),
            filter,
        })
    }

    fn insert(
        &self,
        insert: &ast::Insert,
        scope: &mut Scope,
    ) -> Result<Insert<()>, Diagnostic> {
        let table = self.table(&insert.table)?;
        let ast::ExprKind::Record(fields) = &insert.value.value else {
            return Err(unsupported(
                "an insert operand other than a direct field initializer",
                &insert.value.span,
            ));
        };
        Ok(Insert {
            table: with_span(&insert.table, table.id),
            fields: self.assignments(table, fields, scope)?,
        })
    }

    fn assignments(
        &self,
        owner: &Symbol<'_>,
        fields: &[ast::Assignment],
        scope: &mut Scope,
    ) -> Result<Vec<Spanned<Assignment<()>>>, Diagnostic> {
        fields
            .iter()
            .map(|assignment| {
                let field = self.field(owner, &assignment.value.field)?;
                let value = self.expression(&assignment.value.value, scope)?;
                Ok(with_span(assignment, Assignment { field, value }))
            })
            .collect()
    }

    fn field(
        &self,
        owner: &Symbol<'_>,
        name: &Name,
    ) -> Result<Spanned<FieldId>, Diagnostic> {
        let index = match &owner.decl.value {
            ast::DeclKind::Table { members, .. } => {
                members.iter().position(|member| match &member.value {
                    ast::TableMemberKind::Field(field) => {
                        field.name.value == name.value
                    }
                    ast::TableMemberKind::Identity(label) => {
                        label.value == name.value
                    }
                    ast::TableMemberKind::Unique(_) => false,
                })
            }
            ast::DeclKind::Type { ty, .. } => {
                let ast::TypeKind::Record(fields) = &ty.value else {
                    return Err(unsupported(
                        "type definitions other than records",
                        &ty.span,
                    ));
                };
                fields
                    .iter()
                    .position(|field| field.value.name.value == name.value)
            }
            _ => None,
        };
        index
            .map(|index| with_span(name, field_id(index)))
            .ok_or_else(|| {
                Diagnostic::new(
                    format!(
                        "unknown field {} on {}",
                        name.value, owner.name.value
                    ),
                    &name.span,
                )
                .with_related(&owner.name.span)
            })
    }

    fn bind_local(
        &self,
        scope: &mut Scope,
        name: &Name,
        ty: Option<Spanned<Type>>,
    ) -> Result<LocalId, Diagnostic> {
        if predeclared(&name.value) {
            return Err(Diagnostic::new(
                format!(
                    "binding {} conflicts with a built-in name",
                    name.value
                ),
                &name.span,
            ));
        }
        if let Some(symbol) = self.declarations.symbols.get(name.value.as_str())
        {
            return Err(Diagnostic::new(
                format!("binding {} conflicts with a declaration", name.value),
                &name.span,
            )
            .with_related(&symbol.name.span));
        }
        if let Some(previous) = scope
            .locals
            .iter()
            .find(|local| local.name.value == name.value)
        {
            return Err(Diagnostic::new(
                format!("duplicate binding {}", name.value),
                &name.span,
            )
            .with_related(&previous.name.span));
        }
        let id = LocalId(scope.next_id);
        scope.next_id += 1;
        scope.locals.push(Local {
            id,
            name: name.clone(),
            ty,
        });
        Ok(id)
    }

    fn local<'a>(
        &self,
        scope: &'a Scope,
        name: &Name,
    ) -> Result<&'a Local, Diagnostic> {
        scope
            .locals
            .iter()
            .find(|local| local.name.value == name.value)
            .ok_or_else(|| {
                Diagnostic::new(
                    format!("unknown value {}", name.value),
                    &name.span,
                )
            })
    }

    fn table(&self, name: &Name) -> Result<&Symbol<'_>, Diagnostic> {
        let declaration = self.symbol(name)?;
        if !matches!(declaration.decl.value, ast::DeclKind::Table { .. }) {
            return Err(Diagnostic::new(
                format!("{} does not name a table", name.value),
                &name.span,
            )
            .with_related(&declaration.name.span));
        }
        Ok(declaration)
    }

    fn symbol(&self, name: &Name) -> Result<&Symbol<'_>, Diagnostic> {
        self.declarations
            .symbols
            .get(name.value.as_str())
            .ok_or_else(|| {
                Diagnostic::new(
                    format!("unknown declaration {}", name.value),
                    &name.span,
                )
            })
    }

    fn symbol_for(&self, id: DeclId) -> &Symbol<'_> {
        let decl =
            &self.declarations.input.schema.value.declarations[id.0 as usize];
        &self.declarations.symbols[declaration_name(decl).value.as_str()]
    }
}

fn unique_field<'a>(
    names: &mut HashMap<&'a str, &'a Name>,
    name: &'a Name,
) -> Result<(), Diagnostic> {
    if let Some(previous) = names.insert(&name.value, name) {
        return Err(Diagnostic::new(
            format!("duplicate field {}", name.value),
            &name.span,
        )
        .with_related(&previous.span));
    }
    Ok(())
}

fn field_id(index: usize) -> FieldId {
    FieldId(u32::try_from(index).expect("field index fits u32"))
}

fn fold_binary_literals(
    operator: ast::BinaryOp,
    left: &Literal,
    right: &Literal,
    span: &Option<Range<usize>>,
) -> Result<Option<Literal>, Diagnostic> {
    if let (ast::BinaryOp::And, Literal::Bool(a), Literal::Bool(b)) =
        (operator, left, right)
    {
        return Ok(Some(Literal::Bool(*a && *b)));
    }
    if let (operator, Literal::Text(a), Literal::Text(b)) =
        (operator, left, right)
    {
        return Ok(match operator {
            ast::BinaryOp::Gt => Some(Literal::Bool(a > b)),
            ast::BinaryOp::Le => Some(Literal::Bool(a <= b)),
            _ => None,
        });
    }
    let Some((a, b)) = left.integer_value().zip(right.integer_value()) else {
        return Ok(None);
    };
    match operator {
        ast::BinaryOp::Gt => Ok(Some(Literal::Bool(a > b))),
        ast::BinaryOp::Le => Ok(Some(Literal::Bool(a <= b))),
        ast::BinaryOp::Subtract => {
            Literal::from_integer(a - b).map(Some).ok_or_else(|| {
                Diagnostic::new(
                    "integer literal subtraction exceeds u64 magnitude",
                    span,
                )
            })
        }
        _ => Ok(None),
    }
}

fn with_span<T, U>(original: &Spanned<T>, value: U) -> Spanned<U> {
    Spanned {
        span: original.span.clone(),
        value,
    }
}

fn unsupported(
    what: &str,
    span: &Option<std::ops::Range<usize>>,
) -> Diagnostic {
    Diagnostic::new(
        format!("schema resolution does not support {what} yet"),
        span,
    )
}
