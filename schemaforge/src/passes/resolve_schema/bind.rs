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
            ast::DeclKind::Type { ty, .. } => match &ty.value {
                ast::TypeKind::Enum(members) => DeclKind::Enum(members.clone()),
                ast::TypeKind::Record(fields) => {
                    DeclKind::Record(self.record_type(fields)?)
                }
                _ => DeclKind::Specialization(self.ty(ty)?),
            },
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
                let body = self.block(body, &mut scope)?;
                DeclKind::Proc {
                    parameters,
                    result,
                    body,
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
                let value = self.expression_body(body, &mut scope)?;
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
        fields: &[ast::TypedName],
    ) -> Result<Vec<Spanned<Field>>, Diagnostic> {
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
                let id = self.bind_local(&mut scope, name)?;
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

    fn block(
        &self,
        body: &ast::Block,
        scope: &mut Scope,
    ) -> Result<Block<Statement<()>>, Diagnostic> {
        let outer = scope.locals.len();
        let statements = body
            .value
            .iter()
            .map(|stmt| self.statement(stmt, scope))
            .collect::<Result<_, _>>()?;
        scope.locals.truncate(outer);
        Ok(with_span(body, statements))
    }

    fn statement(
        &self,
        stmt: &ast::Stmt,
        scope: &mut Scope,
    ) -> Result<Spanned<Statement<()>>, Diagnostic> {
        let value = match &stmt.value {
            ast::StmtKind::Let(local) => {
                Statement::Let(self.let_binding(local, scope)?)
            }
            ast::StmtKind::If {
                condition,
                then_block,
                else_block,
            } => Statement::If(Branch {
                condition: self.expression(condition, scope)?,
                then_block: self.block(then_block, scope)?,
                else_block: else_block
                    .as_ref()
                    .map(|block| self.block(block, scope))
                    .transpose()?,
            }),
            ast::StmtKind::Assert(condition) => {
                Statement::Assert(self.expression(condition, scope)?)
            }
            ast::StmtKind::Call { name, arguments } => Statement::Call(Call {
                procedure: with_span(name, self.symbol(name)?.id),
                arguments: arguments
                    .iter()
                    .map(|argument| self.expression(argument, scope))
                    .collect::<Result<_, _>>()?,
            }),
            ast::StmtKind::Update {
                cardinality,
                target,
                selection,
                assignments,
            } => {
                let table = self.table(&target.value.table)?;
                let limit = selection
                    .limit
                    .as_deref()
                    .map(|value| self.limit(value, scope))
                    .transpose()?;
                let outer = scope.locals.len();
                let source = self.scan(
                    &target.value.table,
                    target.value.binding.as_ref(),
                    scope,
                )?;
                let rows = Rows {
                    source: Box::new(with_span(target, source)),
                    filter: self.filter(selection, scope)?,
                };
                let order = selection
                    .order_by
                    .iter()
                    .flat_map(|keys| &keys.value)
                    .map(|key| self.order_key(key, scope))
                    .collect::<Result<_, _>>()?;
                let fields = self.assignments(table, assignments, scope)?;
                scope.locals.truncate(outer);
                let just_one = edit_selector(
                    cardinality.as_ref(),
                    ast::Cardinality::JustOne,
                )?;
                Statement::Update(Update {
                    rows,
                    order,
                    limit,
                    just_one,
                    fields,
                })
            }
            ast::StmtKind::Delete {
                cardinality,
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
                let just_one = edit_selector(
                    cardinality.as_ref(),
                    ast::Cardinality::JustOne,
                )?;
                Statement::Delete { rows, just_one }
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
                if from.selection.order_by.is_some()
                    || from.selection.limit.is_some()
                {
                    return Err(unsupported(
                        "bulk insert order by and limit",
                        &stmt.span,
                    ));
                }
                let outer = scope.locals.len();
                let source = self.select_source(from, scope)?;
                let filter = self.filter(&from.selection, scope)?;
                let insert = Insert {
                    table: with_span(table_name, table.id),
                    fields: self.assignments(table, &record.value, scope)?,
                };
                scope.locals.truncate(outer);
                Statement::BulkInsert(BulkInsert {
                    source,
                    filter,
                    insert,
                })
            }
            ast::StmtKind::Return(value) => Statement::Return(
                value
                    .as_ref()
                    .map(|value| self.expression(value, scope))
                    .transpose()?,
            ),
        };
        Ok(with_span(stmt, value))
    }

    fn let_binding(
        &self,
        local: &ast::LetBindingData,
        scope: &mut Scope,
    ) -> Result<Let<Expr<()>>, Diagnostic> {
        let annotation = local.ty.as_ref().map(|ty| self.ty(ty)).transpose()?;
        let value = self.expression(&local.value, scope)?;
        let id = self.bind_local(scope, &local.name)?;
        Ok(Let {
            id,
            name: local.name.clone(),
            annotation,
            value,
        })
    }

    fn expression_body(
        &self,
        body: &ast::ExpressionBody,
        scope: &mut Scope,
    ) -> Result<Expr<()>, Diagnostic> {
        if body.value.bindings.is_empty() {
            return self.expression(&body.value.result, scope);
        }
        let outer = scope.locals.len();
        let bindings = body
            .value
            .bindings
            .iter()
            .map(|binding| {
                Ok(with_span(binding, self.let_binding(&binding.value, scope)?))
            })
            .collect::<Result<_, Diagnostic>>()?;
        let result = Box::new(self.expression(&body.value.result, scope)?);
        scope.locals.truncate(outer);
        Ok(with_span(
            body,
            Expression {
                ty: (),
                kind: ExprKind::Body(ExpressionBody { bindings, result }),
            },
        ))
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
            ast::ExprKind::None => ExprKind::Literal(Literal::None),
            ast::ExprKind::Group(body) => {
                return self.expression_body(body, scope);
            }
            ast::ExprKind::Field { base, name } => {
                if let ast::ExprKind::Name(owner) = &base.value {
                    if let Some(symbol) =
                        self.declarations.symbols.get(owner.value.as_str())
                    {
                        if matches!(&symbol.decl.value, ast::DeclKind::Type { ty, .. } if matches!(ty.value, ast::TypeKind::Enum(_)))
                        {
                            return Ok(with_span(
                                expr,
                                Expression {
                                    ty: (),
                                    kind: ExprKind::Compute(
                                        Compute::EnumMember {
                                            enumeration: with_span(
                                                owner, symbol.id,
                                            ),
                                            member: name.clone(),
                                        },
                                    ),
                                },
                            ));
                        }
                    }
                }
                ExprKind::Field {
                    base: Box::new(self.expression(base, scope)?),
                    field: name.clone(),
                }
            }
            ast::ExprKind::Unary { operator, operand }
                if operator.value == ast::UnaryOp::Require =>
            {
                ExprKind::Compute(Compute::Require(Box::new(
                    self.expression(operand, scope)?,
                )))
            }
            ast::ExprKind::Unary { operator, operand }
                if operator.value == ast::UnaryOp::Not =>
            {
                let operand = self.expression(operand, scope)?;
                if let ExprKind::Literal(Literal::Bool(value)) =
                    operand.value.kind
                {
                    ExprKind::Literal(Literal::Bool(!value))
                } else {
                    ExprKind::Compute(Compute::Not(Box::new(operand)))
                }
            }
            ast::ExprKind::Exists(value) => {
                let value = self.expression(value, scope)?;
                if matches!(value.value.kind, ExprKind::Literal(Literal::None))
                {
                    ExprKind::Literal(Literal::Bool(false))
                } else {
                    ExprKind::Compute(Compute::Exists(Box::new(value)))
                }
            }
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
                    ast::BinaryOp::Ne => Compute::NotEqual(left, right),
                    ast::BinaryOp::In => Compute::In(left, right),
                    ast::BinaryOp::Add => Compute::Add(left, right),
                    ast::BinaryOp::Gt => Compute::Greater(left, right),
                    ast::BinaryOp::Ge => Compute::GreaterEqual(left, right),
                    ast::BinaryOp::Lt => Compute::Less(left, right),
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
                if matches!(name.value.as_str(), "some" | "count") {
                    let [argument] = arguments.as_slice() else {
                        return Err(Diagnostic::new(
                            format!("{} takes one argument", name.value),
                            &expr.span,
                        ));
                    };
                    let argument = Box::new(self.expression(argument, scope)?);
                    let compute = if name.value == "some" {
                        Compute::Some(argument)
                    } else {
                        Compute::CountSequence(argument)
                    };
                    return Ok(with_span(
                        expr,
                        Expression {
                            ty: (),
                            kind: ExprKind::Compute(compute),
                        },
                    ));
                }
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
                let ast::DeclKind::Type { ty, .. } = &symbol.decl.value else {
                    return Err(unsupported("this call target", &callee.span));
                };
                let [argument] = arguments.as_slice() else {
                    return Err(Diagnostic::new(
                        "a type constructor takes one argument",
                        &expr.span,
                    ));
                };
                match ty.value {
                    ast::TypeKind::Record(_) => {
                        let ast::ExprKind::Record(fields) = &argument.value
                        else {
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
                    ast::TypeKind::Enum(_) => {
                        return Err(unsupported(
                            "enum constructors",
                            &callee.span,
                        ));
                    }
                    _ => ExprKind::Compute(Compute::Specialize {
                        target: with_span(name, symbol.id),
                        value: Box::new(self.expression(argument, scope)?),
                    }),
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
        let outer = scope.locals.len();
        let kind = match &pipeline.terminal.value {
            ast::TerminalKind::Select { mode, value } => self.projection(
                &pipeline.from,
                &pipeline.terminal.span,
                mode.as_ref(),
                value,
                scope,
            )?,
            ast::TerminalKind::Count | ast::TerminalKind::Exists => {
                if from.selection.order_by.is_some()
                    || from.selection.limit.is_some()
                {
                    return Err(unsupported(
                        "order by and limit",
                        &pipeline.from.span,
                    ));
                }
                let source = self.select_source(from, scope)?;
                let selection = Selection {
                    source: Box::new(with_span(&pipeline.from, source)),
                    filter: self.filter(&from.selection, scope)?,
                };
                if matches!(pipeline.terminal.value, ast::TerminalKind::Count) {
                    ExprKind::Count(selection)
                } else {
                    ExprKind::ExistsRows(selection)
                }
            }
            ast::TerminalKind::Take { cardinality, name } => {
                let ast::ExprKind::Name(table) = &from.source.value else {
                    return Err(unsupported(
                        "a non-table source for this terminal",
                        &from.source.span,
                    ));
                };
                let rows = self.rows(
                    &pipeline.from,
                    table,
                    from.binding.as_ref(),
                    &from.selection,
                    scope,
                    true,
                )?;
                let maybe_one = edit_selector(
                    cardinality.as_ref(),
                    ast::Cardinality::MaybeOne,
                )?;
                if from
                    .binding
                    .as_ref()
                    .is_none_or(|binding| binding.value != name.value)
                {
                    return Err(Diagnostic::new(
                        "take requires its row binding as the operand",
                        &name.span,
                    ));
                }
                let order = from
                    .selection
                    .order_by
                    .iter()
                    .flat_map(|order| &order.value)
                    .map(|key| self.order_key(key, scope))
                    .collect::<Result<_, _>>()?;
                ExprKind::Take(Take {
                    rows,
                    maybe_one,
                    order,
                })
            }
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

    fn projection(
        &self,
        from: &ast::FromPipeline,
        terminal_span: &Option<Range<usize>>,
        mode: Option<&Spanned<ast::SelectMode>>,
        value: &ast::Expr,
        scope: &mut Scope,
    ) -> Result<ExprKind<()>, Diagnostic> {
        let selection = &from.value.selection;
        if let Some(limit) = &selection.limit {
            return Err(unsupported("limit", &limit.span));
        }
        let source = self.select_source(&from.value, scope)?;
        let filter = self.filter(selection, scope)?;
        let mut order = selection
            .order_by
            .iter()
            .flat_map(|keys| &keys.value)
            .map(|key| self.order_key(key, scope))
            .collect::<Result<Vec<_>, _>>()?;
        let mut first = None;
        let mut maybe_one = None;
        if let Some(mode) = mode {
            match mode.value {
                ast::SelectMode::First | ast::SelectMode::Last => {
                    let last = mode.value == ast::SelectMode::Last;
                    let sequence =
                        matches!(source, SelectSource::Sequence { .. });
                    first = Some(match order.len() {
                        0 if sequence => {
                            let end = if last {
                                SequenceEnd::Back
                            } else {
                                SequenceEnd::Front
                            };
                            First::InSequence(with_span(mode, end))
                        }
                        0 => return Err(Diagnostic::new(
                            "first or last requires order by on a table source",
                            &mode.span,
                        )),
                        _ => {
                            for key in &mut order {
                                key.value.descending ^= last;
                            }
                            First::ByKeys(std::mem::take(&mut order))
                        }
                    });
                }
                ast::SelectMode::Cardinality(ast::Cardinality::MaybeOne) => {
                    maybe_one = Some(with_span(mode, ()));
                }
                _ => {
                    return Err(unsupported("this select modifier", &mode.span))
                }
            }
        }
        Ok(ExprKind::Select {
            source: Box::new(with_span(from, source)),
            filter,
            maybe_one,
            first,
            order,
            projection: Box::new(self.expression(value, scope)?),
            terminal_span: terminal_span.clone(),
        })
    }

    fn select_source(
        &self,
        from: &ast::FromPipelineData,
        scope: &mut Scope,
    ) -> Result<SelectSource<Expr<()>, ()>, Diagnostic> {
        let alias = from.binding.as_ref();
        if let ast::ExprKind::Name(name) = &from.source.value {
            if self.declarations.symbols.contains_key(name.value.as_str()) {
                return self.scan(name, alias, scope).map(SelectSource::Table);
            }
        }
        let value = Box::new(self.expression(&from.source, scope)?);
        let binding = self.sequence_binding(alias, scope)?;
        Ok(SelectSource::Sequence { value, binding })
    }

    fn sequence_binding(
        &self,
        alias: Option<&Name>,
        scope: &mut Scope,
    ) -> Result<Option<Spanned<Binding<()>>>, Diagnostic> {
        alias
            .map(|name| {
                let id = self.bind_local(scope, name)?;
                Ok(with_span(
                    name,
                    Binding {
                        id,
                        name: name.clone(),
                        ty: Spanned::new(()),
                    },
                ))
            })
            .transpose()
    }

    fn limit(
        &self,
        value: &ast::Expr,
        scope: &mut Scope,
    ) -> Result<Limit<Expr<()>>, Diagnostic> {
        let mut count = value;
        while let ast::ExprKind::Group(body) = &count.value {
            if !body.value.bindings.is_empty() {
                break;
            }
            count = &body.value.result;
        }
        let (operand, sign) = match &count.value {
            ast::ExprKind::Unary { operator, operand }
                if operator.value == ast::UnaryOp::Negate =>
            {
                (operand.as_ref(), -1)
            }
            _ => (count, 1),
        };
        let ast::ExprKind::Integer(digits) = &operand.value else {
            return self
                .expression(value, scope)
                .map(|value| Limit::Value(Box::new(value)));
        };
        let magnitude = digits.parse::<u64>().map_err(|_| {
            Diagnostic::new("integer literal exceeds u64", &operand.span)
        })?;
        Ok(Limit::Literal(with_span(
            value,
            sign * i128::from(magnitude),
        )))
    }

    fn order_key(
        &self,
        key: &Spanned<ast::SortKeyData>,
        scope: &mut Scope,
    ) -> Result<Spanned<OrderKey<Expr<()>>>, Diagnostic> {
        let descending =
            key.value.direction.as_ref().is_some_and(|direction| {
                direction.value == ast::SortDirection::Desc
            });
        Ok(with_span(
            key,
            OrderKey {
                value: Box::new(self.expression(&key.value.value, scope)?),
                descending,
            },
        ))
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
        let source = self.scan(table, alias, scope)?;
        Ok(Rows {
            source: Box::new(with_span(span, source)),
            filter: self.filter(selection, scope)?,
        })
    }

    fn scan(
        &self,
        table: &Name,
        alias: Option<&Name>,
        scope: &mut Scope,
    ) -> Result<Scan, Diagnostic> {
        let table = with_span(table, self.table(table)?.id);
        let binding = alias
            .map(|name| {
                let id = self.bind_local(scope, name)?;
                let ty = Spanned::new(Type::Row(table.value));
                Ok(with_span(
                    name,
                    Binding {
                        id,
                        name: name.clone(),
                        ty,
                    },
                ))
            })
            .transpose()?;
        Ok(Scan { table, binding })
    }

    fn filter(
        &self,
        selection: &ast::Selection,
        scope: &mut Scope,
    ) -> Result<Option<Box<Expr<()>>>, Diagnostic> {
        selection
            .filter
            .as_ref()
            .map(|value| self.expression(value, scope).map(Box::new))
            .transpose()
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
                        "field lookup through this type definition",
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

fn edit_selector(
    selector: Option<&Spanned<ast::Cardinality>>,
    supported: ast::Cardinality,
) -> Result<Option<Spanned<()>>, Diagnostic> {
    selector
        .map(|selector| {
            if selector.value == supported {
                Ok(with_span(selector, ()))
            } else {
                Err(unsupported("this edit selector", &selector.span))
            }
        })
        .transpose()
}

fn fold_binary_literals(
    operator: ast::BinaryOp,
    left: &Literal,
    right: &Literal,
    span: &Option<Range<usize>>,
) -> Result<Option<Literal>, Diagnostic> {
    if matches!((left, right), (Literal::None, Literal::None)) {
        return Ok(match operator {
            ast::BinaryOp::Eq => Some(Literal::Bool(true)),
            ast::BinaryOp::Ne => Some(Literal::Bool(false)),
            _ => None,
        });
    }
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
            ast::BinaryOp::Ge => Some(Literal::Bool(a >= b)),
            ast::BinaryOp::Lt => Some(Literal::Bool(a < b)),
            ast::BinaryOp::Le => Some(Literal::Bool(a <= b)),
            _ => None,
        });
    }
    let Some((a, b)) = left.integer_value().zip(right.integer_value()) else {
        return Ok(None);
    };
    match operator {
        ast::BinaryOp::Gt => Ok(Some(Literal::Bool(a > b))),
        ast::BinaryOp::Ge => Ok(Some(Literal::Bool(a >= b))),
        ast::BinaryOp::Lt => Ok(Some(Literal::Bool(a < b))),
        ast::BinaryOp::Le => Ok(Some(Literal::Bool(a <= b))),
        ast::BinaryOp::Subtract | ast::BinaryOp::Add => {
            let result = if operator == ast::BinaryOp::Add {
                a + b
            } else {
                a - b
            };
            Literal::from_integer(result).map(Some).ok_or_else(|| {
                Diagnostic::new(
                    if operator == ast::BinaryOp::Add {
                        "integer literal addition exceeds u64 magnitude"
                    } else {
                        "integer literal subtraction exceeds u64 magnitude"
                    },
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
