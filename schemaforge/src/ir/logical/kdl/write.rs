use std::iter::once;

use kdl::{KdlDocument, KdlNode};

use crate::ir::ast::Spanned;
use crate::ir::kdl::{node, with_children, with_span};
use crate::ir::schema::kdl::write::{
    binding, compute_parts, field, id, name, result_type, table, type_node,
    write_call, write_filter, write_if, write_just_one, write_let,
    write_literal, write_rows, write_selector, write_table, write_take,
};
use crate::ir::schema::kdl::write::{
    write_bulk_source, write_expression_body, write_first, write_order_key,
};

use super::super::types::*;

/// Write logical IR as canonical KDL.
pub fn print_kdl(ir: &LogicalIr) -> String {
    let root = node(
        "logical",
        once(name(&ir.name)).chain(ir.declarations.iter().map(declaration)),
    );
    let mut document = KdlDocument::new();
    document.nodes_mut().push(with_span(root, ir.span.as_ref()));
    document.to_string()
}

fn declaration(decl: &Spanned<Declaration>) -> KdlNode {
    let mut children = vec![name(&decl.value.name)];
    let tag = match &decl.value.kind {
        DeclKind::Record(fields) => {
            children.extend(fields.iter().map(field));
            "record"
        }
        DeclKind::Enum(members) => {
            children.extend(members.iter().map(name));
            "enum"
        }
        DeclKind::Opaque => "opaque",
        DeclKind::Table(table) => {
            children.extend(write_table(table));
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
            children.push(value(body));
            "query"
        }
    };
    with_span(
        with_children(id(tag, decl.value.id.0), children),
        decl.span.as_ref(),
    )
}

fn statement(stmt: &Spanned<Statement>) -> KdlNode {
    let statement = match &stmt.value {
        Statement::Insert(insert) => node("insert", insert_children(insert)),
        Statement::BulkInsert(bulk) => node(
            "bulk-insert",
            write_bulk_source(bulk, value).chain(insert_children(&bulk.insert)),
        ),
        Statement::Let(binding) => write_let(binding, value),
        Statement::If(branch) => write_if(branch, value, statement),
        Statement::Assert(condition) => node("assert", [value(condition)]),
        Statement::Call(call) => write_call(call, value),
        Statement::Update {
            rows,
            just_one,
            fields,
        } => node(
            "update",
            write_rows(rows, value)
                .chain(just_one.iter().map(write_just_one))
                .chain(fields.iter().map(field_value)),
        ),
        Statement::Delete { rows, just_one } => node(
            "delete",
            write_rows(rows, value).chain(just_one.iter().map(write_just_one)),
        ),
        Statement::Return(result) => node("return", result.iter().map(value)),
    };
    with_span(statement, stmt.span.as_ref())
}

fn insert_children(insert: &Insert) -> impl Iterator<Item = KdlNode> + '_ {
    once(table(&insert.table)).chain(insert.fields.iter().map(field_value))
}

fn field_value(input: &Spanned<FieldValue>) -> KdlNode {
    let field = &input.value.field;
    with_span(
        node(
            "assign",
            [
                with_span(id("field", field.value.0), field.span.as_ref()),
                value(&input.value.value),
            ],
        ),
        input.span.as_ref(),
    )
}

fn value(op: &ValueOp) -> KdlNode {
    let mut children = vec![node("type", [type_node(&op.value.ty)])];
    let head = match &op.value.kind {
        ValueKind::Local(local) => id("local", local.0),
        ValueKind::Body(body) => {
            children.extend(write_expression_body(body, value));
            KdlNode::new("expression-body")
        }
        ValueKind::ReadField { base, field } => {
            children.push(with_span(
                id("member", field.value.0),
                field.span.as_ref(),
            ));
            children.push(value(base));
            KdlNode::new("read-field")
        }
        ValueKind::Compute(compute) => {
            let (tag, operands) = compute_parts(compute, value);
            children.extend(operands);
            KdlNode::new(tag)
        }
        ValueKind::Take(take) => {
            children.extend(write_take(take, value));
            KdlNode::new("take")
        }
        ValueKind::ExistsRows(rows) => {
            children.extend(write_rows(rows, value));
            KdlNode::new("exists-rows")
        }
        ValueKind::Count(rows) => {
            children.extend(write_rows(rows, value));
            KdlNode::new("count")
        }
        ValueKind::Literal(literal) => write_literal(literal),
        ValueKind::Construct { record, fields } => {
            children.push(with_span(
                id("record", record.value.0),
                record.span.as_ref(),
            ));
            children.extend(fields.iter().map(field_value));
            KdlNode::new("construct")
        }
        ValueKind::MaybeOne { selector, input } => {
            children.push(write_selector(selector));
            children.push(stream(input));
            KdlNode::new("select-maybe-one")
        }
        ValueKind::First(input) => {
            children.push(stream(input));
            KdlNode::new("select-first")
        }
        ValueKind::Collect(input) => {
            children.push(stream(input));
            KdlNode::new("collect")
        }
        ValueKind::Insert(insert) => {
            children.extend(insert_children(insert));
            KdlNode::new("insert")
        }
    };
    with_span(with_children(head, children), op.span.as_ref())
}

fn stream(op: &Spanned<Stream>) -> KdlNode {
    let stream = match &op.value {
        Stream::Scan { table: source } => node("scan", [table(source)]),
        Stream::Sequence(input) => node("sequence-source", [value(input)]),
        Stream::Project {
            input,
            binding: alias,
            filter,
            first,
            order,
            value: output,
        } => node(
            "project",
            once(stream(input))
                .chain(alias.iter().map(binding))
                .chain(write_filter(filter, value))
                .chain(first.iter().map(|key| write_first(key, value)))
                .chain(
                    order
                        .iter()
                        .map(|key| write_order_key(key, "order-key", value)),
                )
                .chain(once(value(output))),
        ),
    };
    with_span(stream, op.span.as_ref())
}
