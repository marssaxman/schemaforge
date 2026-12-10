use kdl::{KdlDocument, KdlNode, KdlValue};

use crate::ir::ast::{Name, Spanned};
use crate::ir::kdl::{group, wrapper, Node};
use crate::Error;

use super::super::types::*;
use super::super::verify;

/// Read schema IR from KDL and verify its semantic invariants.
pub fn parse_kdl(source: &str) -> Result<SchemaIr, Error> {
    let document: KdlDocument = source.parse()?;
    let [root] = document.nodes() else {
        return Err(Error::Parse("expected one schema IR node".into()));
    };
    let mut root = Node::named(root, "schema")?;
    let name = root.child(name)?;
    let declarations = root.children(declaration)?;
    let schema = SchemaIr {
        name,
        declarations,
        span: root.finish(())?.span,
    };
    verify(&schema)?;
    Ok(schema)
}

pub(in crate::ir) fn id(node: &mut Node) -> Result<u32, Error> {
    let value = node.argument(KdlValue::as_i64, "an integer ID")?;
    value
        .try_into()
        .map_err(|_| node.error("ID must fit in an unsigned 32-bit integer"))
}

pub(in crate::ir) fn reference<T>(
    raw: &KdlNode,
    tag: &str,
    wrap: impl FnOnce(u32) -> T,
) -> Result<Spanned<T>, Error> {
    let mut node = Node::named(raw, tag)?;
    let value = id(&mut node)?;
    node.finish(wrap(value))
}

pub(in crate::ir) fn name(raw: &KdlNode) -> Result<Name, Error> {
    let mut node = Node::named(raw, "name")?;
    let value = node.string()?.to_owned();
    node.finish(value)
}

fn declaration(raw: &KdlNode) -> Result<Spanned<Declaration>, Error> {
    let mut node = Node::new(raw)?;
    let id = DeclId(id(&mut node)?);
    let name = node.child(name)?;
    let kind = match node.tag {
        "record" => DeclKind::Record(node.children(field)?),
        "table" => DeclKind::Table(node.children(field)?),
        "proc" => DeclKind::Proc {
            parameters: node.child(parameters)?,
            result: node.optional("result", result_type)?,
            body: node.child(block)?,
        },
        "query" => DeclKind::Query {
            parameters: node.child(parameters)?,
            result: node.child(result_type)?,
            body: node.child(expression)?,
        },
        _ => return Err(node.error("unknown schema IR declaration")),
    };
    node.finish(Declaration { id, name, kind })
}

fn read_type(node: &mut Node) -> Result<Type, Error> {
    Ok(match node.tag {
        "scalar" => {
            let value = node.string()?;
            Type::Scalar(Scalar::from_name(value).ok_or_else(|| {
                node.error(format!("unknown scalar {value:?}"))
            })?)
        }
        "named" => Type::Named(DeclId(id(node)?)),
        "row" => Type::Row(DeclId(id(node)?)),
        "ref" => Type::Ref(DeclId(id(node)?)),
        "seq" => Type::Seq(Box::new(node.child(plain_type)?)),
        _ => return Err(node.error("unknown schema IR type")),
    })
}

pub(in crate::ir) fn plain_type(raw: &KdlNode) -> Result<Type, Error> {
    let mut node = Node::new(raw)?;
    let ty = read_type(&mut node)?;
    node.plain(ty)
}

fn declared_type(raw: &KdlNode) -> Result<Spanned<Type>, Error> {
    let mut node = Node::new(raw)?;
    let ty = read_type(&mut node)?;
    node.finish(ty)
}

pub(in crate::ir) fn result_type(
    raw: &KdlNode,
) -> Result<Spanned<Type>, Error> {
    wrapper(raw, "result", declared_type)
}

pub(in crate::ir) fn field(raw: &KdlNode) -> Result<Spanned<Field>, Error> {
    let mut node = Node::new(raw)?;
    let identity = match node.tag {
        "field" => false,
        "identity" => true,
        _ => return Err(node.error("expected a field or identity")),
    };
    let id = FieldId(id(&mut node)?);
    let name = node.child(name)?;
    let ty = node.child(declared_type)?;
    node.finish(Field {
        id,
        name,
        ty,
        identity,
    })
}

pub(in crate::ir) fn binding(raw: &KdlNode) -> Result<Spanned<Binding>, Error> {
    let mut node = Node::named(raw, "binding")?;
    let id = LocalId(id(&mut node)?);
    let name = node.child(name)?;
    let ty = node.child(declared_type)?;
    node.finish(Binding { id, name, ty })
}

pub(in crate::ir) fn parameters(
    raw: &KdlNode,
) -> Result<Vec<Spanned<Binding>>, Error> {
    group(raw, "parameters", binding)
}

fn block(raw: &KdlNode) -> Result<Spanned<Vec<Spanned<Statement>>>, Error> {
    let mut node = Node::named(raw, "block")?;
    let statements = node.children(statement)?;
    node.finish(statements)
}

fn statement(raw: &KdlNode) -> Result<Spanned<Statement>, Error> {
    let mut node = Node::new(raw)?;
    let value = match node.tag {
        "insert" => Statement::Insert(insert(&mut node)?),
        "return" => {
            let result = if node.has_children() {
                Some(node.child(expression)?)
            } else {
                None
            };
            Statement::Return(result)
        }
        _ => return Err(node.error("unknown schema IR statement")),
    };
    node.finish(value)
}

pub(in crate::ir) fn table(raw: &KdlNode) -> Result<Spanned<DeclId>, Error> {
    reference(raw, "table", DeclId)
}

fn insert(node: &mut Node) -> Result<Insert, Error> {
    Ok(Insert {
        table: node.child(table)?,
        fields: node.children(assignment)?,
    })
}

fn assignment(raw: &KdlNode) -> Result<Spanned<Assignment>, Error> {
    let mut node = Node::named(raw, "assign")?;
    let field = node.child(|raw| reference(raw, "field", FieldId))?;
    let value = node.child(expression)?;
    node.finish(Assignment { field, value })
}

fn expression(raw: &KdlNode) -> Result<Expr, Error> {
    let mut node = Node::new(raw)?;
    let ty = node.child(|raw| wrapper(raw, "type", plain_type))?;
    let kind = match node.tag {
        "local" => ExprKind::Local(LocalId(id(&mut node)?)),
        "field" => ExprKind::Field {
            field: node.child(|raw| reference(raw, "member", FieldId))?,
            base: Box::new(node.child(expression)?),
        },
        "integer" => {
            let value = node
                .string()?
                .parse()
                .map_err(|_| node.error("invalid unsigned integer literal"))?;
            ExprKind::Literal(Literal::Integer(value))
        }
        "text" => ExprKind::Literal(Literal::Text(node.string()?.to_owned())),
        "bool" => ExprKind::Literal(Literal::Bool(
            node.argument(KdlValue::as_bool, "a boolean")?,
        )),
        "construct" => ExprKind::Construct {
            record: node.child(|raw| reference(raw, "record", DeclId))?,
            fields: node.children(assignment)?,
        },
        "select" => {
            let source = node.child(scan)?;
            let projection = node.child(projection)?;
            ExprKind::Select {
                source,
                projection: Box::new(projection.value),
                terminal_span: projection.span,
            }
        }
        "insert" => ExprKind::Insert(insert(&mut node)?),
        _ => return Err(node.error("unknown schema IR expression")),
    };
    node.finish(Expression { ty, kind })
}

fn scan(raw: &KdlNode) -> Result<Spanned<Scan>, Error> {
    let mut node = Node::named(raw, "from")?;
    let table = node.child(table)?;
    let binding = node.optional("binding", binding)?;
    node.finish(Scan { table, binding })
}

fn projection(raw: &KdlNode) -> Result<Spanned<Expr>, Error> {
    let mut node = Node::named(raw, "projection")?;
    let value = node.child(expression)?;
    node.finish(value)
}
