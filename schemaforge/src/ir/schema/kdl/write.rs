use std::iter::once;

use kdl::{KdlDocument, KdlNode};

use crate::ir::ast::{Name, Spanned};
use crate::ir::kdl::{atom, node, with_children, with_span};

use super::super::types::*;

/// Write resolved schema IR as canonical KDL.
pub fn print_kdl(schema: &SchemaIr) -> String {
    let root = node(
        "schema",
        once(name(&schema.name))
            .chain(schema.declarations.iter().map(declaration)),
    );
    let mut document = KdlDocument::new();
    document
        .nodes_mut()
        .push(with_span(root, schema.span.as_ref()));
    document.to_string()
}

fn declaration(value: &Spanned<Declaration>) -> KdlNode {
    let decl = &value.value;
    let mut children = vec![name(&decl.name)];
    let tag = match &decl.kind {
        DeclKind::Record(fields) => {
            children.extend(fields.iter().map(field));
            "record"
        }
        DeclKind::Table(fields) => {
            children.extend(fields.iter().map(field));
            "table"
        }
        DeclKind::Proc {
            parameters,
            result,
            body,
        } => {
            children.push(node("parameters", parameters.iter().map(binding)));
            children.extend(result.iter().map(result_type));
            children.push(with_span(
                node("block", body.value.iter().map(statement)),
                body.span.as_ref(),
            ));
            "proc"
        }
        DeclKind::Query {
            parameters,
            result,
            body,
        } => {
            children.push(node("parameters", parameters.iter().map(binding)));
            children.push(result_type(result));
            children.push(expression(body));
            "query"
        }
    };
    with_span(
        with_children(id(tag, decl.id.0), children),
        value.span.as_ref(),
    )
}

pub(in crate::ir) fn id(tag: &str, value: u32) -> KdlNode {
    atom(tag, i64::from(value))
}

pub(in crate::ir) fn name(value: &Name) -> KdlNode {
    with_span(atom("name", value.value.as_str()), value.span.as_ref())
}

pub(in crate::ir) fn type_node(ty: &Type) -> KdlNode {
    match ty {
        Type::Scalar(scalar) => atom("scalar", scalar.name()),
        Type::Named(record) => id("named", record.0),
        Type::Row(table) => id("row", table.0),
        Type::Ref(table) => id("ref", table.0),
        Type::Seq(element) => node("seq", [type_node(element)]),
    }
}

fn declared_type(value: &Spanned<Type>) -> KdlNode {
    with_span(type_node(&value.value), value.span.as_ref())
}

pub(in crate::ir) fn result_type(value: &Spanned<Type>) -> KdlNode {
    node("result", [declared_type(value)])
}

pub(in crate::ir) fn field(value: &Spanned<Field>) -> KdlNode {
    let field = &value.value;
    let tag = if field.identity { "identity" } else { "field" };
    with_span(
        with_children(
            id(tag, field.id.0),
            [name(&field.name), declared_type(&field.ty)],
        ),
        value.span.as_ref(),
    )
}

pub(in crate::ir) fn binding(value: &Spanned<Binding>) -> KdlNode {
    let binding = &value.value;
    with_span(
        with_children(
            id("binding", binding.id.0),
            [name(&binding.name), declared_type(&binding.ty)],
        ),
        value.span.as_ref(),
    )
}

fn statement(value: &Spanned<Statement>) -> KdlNode {
    let statement = match &value.value {
        Statement::Insert(insert) => node("insert", insert_children(insert)),
        Statement::Return(result) => {
            node("return", result.iter().map(expression))
        }
    };
    with_span(statement, value.span.as_ref())
}

fn insert_children(insert: &Insert) -> impl Iterator<Item = KdlNode> + '_ {
    once(table(&insert.table)).chain(insert.fields.iter().map(assignment))
}

pub(in crate::ir) fn table(value: &Spanned<DeclId>) -> KdlNode {
    with_span(id("table", value.value.0), value.span.as_ref())
}

fn assignment(value: &Spanned<Assignment>) -> KdlNode {
    let field = &value.value.field;
    with_span(
        node(
            "assign",
            [
                with_span(id("field", field.value.0), field.span.as_ref()),
                expression(&value.value.value),
            ],
        ),
        value.span.as_ref(),
    )
}

fn expression(value: &Expr) -> KdlNode {
    let mut children = vec![node("type", [type_node(&value.value.ty)])];
    let head = match &value.value.kind {
        ExprKind::Local(local) => id("local", local.0),
        ExprKind::Field { base, field } => {
            children.push(with_span(
                id("member", field.value.0),
                field.span.as_ref(),
            ));
            children.push(expression(base));
            KdlNode::new("field")
        }
        ExprKind::Literal(literal) => match literal {
            Literal::Integer(number) => atom("integer", number.to_string()),
            Literal::Text(text) => atom("text", text.as_str()),
            Literal::Bool(value) => atom("bool", *value),
        },
        ExprKind::Construct { record, fields } => {
            children.push(with_span(
                id("record", record.value.0),
                record.span.as_ref(),
            ));
            children.extend(fields.iter().map(assignment));
            KdlNode::new("construct")
        }
        ExprKind::Select {
            source,
            projection,
            terminal_span,
        } => {
            children.push(scan(source));
            children.push(with_span(
                node("projection", [expression(projection)]),
                terminal_span.as_ref(),
            ));
            KdlNode::new("select")
        }
        ExprKind::Insert(insert) => {
            children.extend(insert_children(insert));
            KdlNode::new("insert")
        }
    };
    with_span(with_children(head, children), value.span.as_ref())
}

fn scan(value: &Spanned<Scan>) -> KdlNode {
    let scan = &value.value;
    with_span(
        node(
            "from",
            once(table(&scan.table)).chain(scan.binding.iter().map(binding)),
        ),
        value.span.as_ref(),
    )
}
