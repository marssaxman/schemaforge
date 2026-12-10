use std::collections::HashMap;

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
    locals: Vec<Spanned<Binding>>,
    next_id: u32,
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
            ast::DeclKind::Table { members, .. } => {
                DeclKind::Table(self.table_fields(id, members)?)
            }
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
            ast::DeclKind::Opaque(_) => {
                return Err(unsupported("opaque declarations", &decl.span))
            }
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
                    Err(unsupported("unique constraints", &member.span))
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
        for parameter in parameters {
            let ty = self.ty(&parameter.value.ty)?;
            self.bind_local(
                &mut scope,
                &parameter.value.name,
                ty,
                &parameter.span,
            )?;
        }
        Ok((scope.locals.clone(), scope))
    }

    fn statement(
        &self,
        stmt: &ast::Stmt,
        scope: &mut Scope,
    ) -> Result<Spanned<Statement<()>>, Diagnostic> {
        let value = match &stmt.value {
            ast::StmtKind::Insert(insert) => {
                Statement::Insert(self.insert(insert, scope)?)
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
                ExprKind::Local(self.local(scope, name)?.value.id)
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
                let (Type::Named(owner) | Type::Row(owner)) =
                    binding.value.ty.value
                else {
                    return Err(Diagnostic::new(
                        "field access requires a record or row value",
                        &name.span,
                    ));
                };
                let symbol = self.symbol_for(owner);
                let field = self.field(symbol, name)?;
                let base = with_span(
                    base,
                    Expression {
                        ty: (),
                        kind: ExprKind::Local(binding.value.id),
                    },
                );
                ExprKind::Field {
                    base: Box::new(base),
                    field,
                }
            }
            ast::ExprKind::Call { callee, arguments } => {
                let ast::ExprKind::Name(name) = &callee.value else {
                    return Err(unsupported("this call target", &callee.span));
                };
                let symbol = self.symbol(name)?;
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
        if from.selection != ast::Selection::default() {
            return Err(unsupported(
                "pipeline selection clauses",
                &pipeline.from.span,
            ));
        }
        let ast::ExprKind::Name(table) = &from.source.value else {
            return Err(unsupported(
                "a pipeline source other than a bare table",
                &from.source.span,
            ));
        };
        let table = with_span(table, self.table(table)?.id);
        let ast::TerminalKind::Select { mode: None, value } =
            &pipeline.terminal.value
        else {
            return Err(unsupported(
                "a pipeline terminal other than plain select",
                &pipeline.terminal.span,
            ));
        };

        let outer = scope.locals.len();
        let binding = from
            .binding
            .as_ref()
            .map(|name| {
                self.bind_local(
                    scope,
                    name,
                    Spanned::new(Type::Row(table.value)),
                    &name.span,
                )?;
                Ok::<_, Diagnostic>(
                    scope.locals.last().expect("alias was bound").clone(),
                )
            })
            .transpose()?;
        let projection = self.expression(value, scope);
        scope.locals.truncate(outer);
        Ok(ExprKind::Select {
            source: with_span(&pipeline.from, Scan { table, binding }),
            projection: Box::new(projection?),
            terminal_span: pipeline.terminal.span.clone(),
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
        ty: Spanned<Type>,
        span: &Option<std::ops::Range<usize>>,
    ) -> Result<(), Diagnostic> {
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
            .find(|local| local.value.name.value == name.value)
        {
            return Err(Diagnostic::new(
                format!("duplicate binding {}", name.value),
                &name.span,
            )
            .with_related(&previous.value.name.span));
        }
        let id = LocalId(scope.next_id);
        scope.next_id += 1;
        scope.locals.push(Spanned {
            span: span.clone(),
            value: Binding {
                id,
                name: name.clone(),
                ty,
            },
        });
        Ok(())
    }

    fn local<'a>(
        &self,
        scope: &'a Scope,
        name: &Name,
    ) -> Result<&'a Spanned<Binding>, Diagnostic> {
        scope
            .locals
            .iter()
            .find(|local| local.value.name.value == name.value)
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
