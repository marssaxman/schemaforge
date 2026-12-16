use kdl::{KdlDocument, KdlNode, KdlValue};

use crate::ir::ast::Spanned;
use crate::ir::kdl::{wrapper, Node};
use crate::ir::schema::kdl::read::{
    binding, declared_type, field, id, integer_literal, name, parameters,
    plain_type, read_call, read_compute, read_filter, read_if, read_just_one,
    read_let, read_rows, read_selector, read_table, read_take, reference,
    result_type, table,
};
use crate::ir::schema::kdl::read::{
    read_bulk, read_expression_body, read_first, read_order, read_selection,
    read_update,
};
use crate::ir::schema::{DeclId, FieldId, Literal, LocalId};
use crate::Error;

use super::super::types::*;
use super::super::verify;

/// Read logical IR from KDL and verify it before handing it to a planner.
pub fn parse_kdl(source: &str) -> Result<LogicalIr, Error> {
    let document: KdlDocument = source.parse()?;
    let [root] = document.nodes() else {
        return Err(Error::Parse("expected one logical IR node".into()));
    };
    let mut root = Node::named(root, "logical")?;
    let name = root.child(name)?;
    let declarations = root.children(declaration)?;
    let ir = LogicalIr {
        name,
        declarations,
        span: root.finish(())?.span,
    };
    verify(&ir).map_err(Error::Logical)?;
    Ok(ir)
}

fn declaration(raw: &KdlNode) -> Result<Spanned<Declaration>, Error> {
    let mut node = Node::new(raw)?;
    let id = DeclId(id(&mut node)?);
    let decl_name = node.child(name)?;
    let kind = match node.tag {
        "record" => DeclKind::Record(node.children(field)?),
        "enum" => DeclKind::Enum(node.children(name)?),
        "specialization" => {
            DeclKind::Specialization(node.child(declared_type)?)
        }
        "opaque" => DeclKind::Opaque,
        "table" => DeclKind::Table(read_table(&mut node)?),
        "proc" => DeclKind::Proc {
            parameters: node.child(parameters)?,
            result: node.optional("result", result_type)?,
            body: node.child(block)?,
        },
        "query" => DeclKind::Query {
            parameters: node.child(parameters)?,
            result: node.child(result_type)?,
            body: node.child(value)?,
        },
        _ => return Err(node.error("unknown logical declaration")),
    };
    node.finish(Declaration {
        id,
        name: decl_name,
        kind,
    })
}

fn block(raw: &KdlNode) -> Result<Spanned<Vec<Spanned<Statement>>>, Error> {
    let mut node = Node::named(raw, "block")?;
    let statements = node.children(statement)?;
    node.finish(statements)
}

fn statement(raw: &KdlNode) -> Result<Spanned<Statement>, Error> {
    let mut node = Node::new(raw)?;
    let stmt = match node.tag {
        "insert" => Statement::Insert(insert(&mut node)?),
        "bulk-insert" => {
            Statement::BulkInsert(read_bulk(&mut node, value, insert)?)
        }
        "let" => Statement::Let(read_let(&mut node, value)?),
        "if" => Statement::If(read_if(&mut node, value, statement)?),
        "assert" => Statement::Assert(node.child(value)?),
        "call" => Statement::Call(read_call(&mut node, value)?),
        "update" => {
            Statement::Update(read_update(&mut node, value, field_value)?)
        }
        "delete" => Statement::Delete {
            rows: read_rows(&mut node, value)?,
            just_one: node.optional("just-one", read_just_one)?,
        },
        "return" => {
            let result = if node.has_children() {
                Some(node.child(value)?)
            } else {
                None
            };
            Statement::Return(result)
        }
        _ => return Err(node.error("unknown logical statement")),
    };
    node.finish(stmt)
}

fn insert(node: &mut Node) -> Result<Insert, Error> {
    Ok(Insert {
        table: node.child(table)?,
        fields: node.children(field_value)?,
    })
}

fn field_value(raw: &KdlNode) -> Result<Spanned<FieldValue>, Error> {
    let mut node = Node::named(raw, "assign")?;
    let field = node.child(|raw| reference(raw, "field", FieldId))?;
    let value = node.child(value)?;
    node.finish(FieldValue { field, value })
}

fn value(raw: &KdlNode) -> Result<ValueOp, Error> {
    let mut node = Node::new(raw)?;
    let ty = node.child(|raw| wrapper(raw, "type", plain_type))?;
    let kind = match node.tag {
        "local" => ValueKind::Local(LocalId(id(&mut node)?)),
        "expression-body" => {
            ValueKind::Body(read_expression_body(&mut node, value)?)
        }
        "read-field" => ValueKind::ReadField {
            field: node.child(|raw| reference(raw, "member", FieldId))?,
            base: Box::new(node.child(value)?),
        },
        "none" => ValueKind::Literal(Literal::None),
        "integer" => ValueKind::Literal(integer_literal(&mut node)?),
        "text" => ValueKind::Literal(Literal::Text(node.string()?.to_owned())),
        "bool" => ValueKind::Literal(Literal::Bool(
            node.argument(KdlValue::as_bool, "a boolean")?,
        )),
        "construct" => ValueKind::Construct {
            record: node.child(|raw| reference(raw, "record", DeclId))?,
            fields: node.children(field_value)?,
        },
        "select-maybe-one" => ValueKind::MaybeOne {
            selector: node.child(read_selector)?,
            input: Box::new(node.child(stream)?),
        },
        "collect" => ValueKind::Collect(Box::new(node.child(stream)?)),
        "select-first" => ValueKind::First(Box::new(node.child(stream)?)),
        "insert" => ValueKind::Insert(insert(&mut node)?),
        "take" => ValueKind::Take(read_take(&mut node, value)?),
        "exists-rows" => {
            ValueKind::ExistsRows(read_selection(&mut node, value)?)
        }
        "count" => ValueKind::Count(read_selection(&mut node, value)?),
        _ => ValueKind::Compute(read_compute(&mut node, value)?),
    };
    node.finish(Value { ty, kind })
}

fn stream(raw: &KdlNode) -> Result<Spanned<Stream>, Error> {
    let mut node = Node::new(raw)?;
    let stream = match node.tag {
        "scan" => Stream::Scan {
            table: node.child(table)?,
        },
        "sequence-source" => Stream::Sequence(Box::new(node.child(value)?)),
        "project" => Stream::Project {
            input: Box::new(node.child(stream)?),
            binding: node.optional("binding", binding)?,
            filter: read_filter(&mut node, value)?,
            first: node.optional("first", |raw| read_first(raw, value))?,
            order: read_order(&mut node, value)?,
            value: Box::new(node.child(value)?),
        },
        _ => return Err(node.error("unknown logical stream")),
    };
    node.finish(stream)
}
