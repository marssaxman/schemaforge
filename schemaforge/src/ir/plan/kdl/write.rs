use std::iter::once;

use kdl::{KdlDocument, KdlNode};

use crate::ir::ast::Spanned;
use crate::ir::kdl::{node, with_children, with_span};
use crate::ir::schema::kdl::write::{
    binding, compute_parts, field, id, name, result_type, table, type_node,
    write_call, write_filter, write_if, write_just_one, write_let,
    write_literal, write_rows, write_selector, write_take, write_unique,
};
use crate::ir::schema::kdl::write::{
    write_bulk_source, write_expression_body, write_first, write_order_key,
};
use crate::ir::schema::Take;

use super::super::types::*;

/// Write a physical plan as canonical KDL.
pub fn print_kdl(plan: &PlanIr) -> String {
    let root = node(
        "plan",
        once(name(&plan.name)).chain(plan.declarations.iter().map(declaration)),
    );
    let mut document = KdlDocument::new();
    document
        .nodes_mut()
        .push(with_span(root, plan.span.as_ref()));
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
        DeclKind::Table(layout) => {
            children.push(node("vector", layout.slots.iter().map(field)));
            children.extend(
                layout
                    .unique
                    .iter()
                    .map(|clause| write_unique(clause, "slot", |slot| slot.0)),
            );
            "table"
        }
        DeclKind::Proc {
            transactional,
            parameters,
            result,
            body,
        } => {
            if *transactional {
                children.push(KdlNode::new("transaction"));
            }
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
        Statement::Append(append) => node("append", append_children(append)),
        Statement::BulkInsert(bulk) => node(
            "bulk-insert",
            write_bulk_source(bulk, value).chain(append_children(&bulk.insert)),
        ),
        Statement::Let(binding) => write_let(binding, value),
        Statement::LetTake(binding) => {
            let mut result = write_let(binding, take);
            result.set_name("let-take");
            result
        }
        Statement::LetInsert(binding) => {
            let mut result = write_let(binding, |append| {
                with_span(
                    node("append", append_children(&append.value)),
                    append.span.as_ref(),
                )
            });
            result.set_name("let-insert");
            result
        }
        Statement::If(branch) => write_if(branch, value, statement),
        Statement::Assert(condition) => node("assert", [value(condition)]),
        Statement::Call(call) => write_call(call, value),
        Statement::Update {
            rows,
            just_one,
            inputs,
        } => node(
            "update",
            write_rows(rows, value)
                .chain(just_one.iter().map(write_just_one))
                .chain(inputs.iter().map(slot_value)),
        ),
        Statement::Delete { rows, just_one } => node(
            "delete",
            write_rows(rows, value).chain(just_one.iter().map(write_just_one)),
        ),
        Statement::ReturnTake(input) => node("return-take", [take(input)]),
        Statement::Return(result) => node("return", result.iter().map(value)),
    };
    with_span(statement, stmt.span.as_ref())
}

fn take(input: &Spanned<Take<ValueOp>>) -> KdlNode {
    with_span(
        node("take", write_take(&input.value, value)),
        input.span.as_ref(),
    )
}

fn append_children(append: &Append) -> impl Iterator<Item = KdlNode> + '_ {
    once(table(&append.table)).chain(append.inputs.iter().map(slot_value))
}

fn slot(value: &Spanned<Slot>) -> KdlNode {
    with_span(id("slot", value.value.0), value.span.as_ref())
}

fn slot_value(input: &Spanned<SlotValue>) -> KdlNode {
    with_span(
        node(
            "write",
            [slot(&input.value.slot), value(&input.value.value)],
        ),
        input.span.as_ref(),
    )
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
        ValueKind::Compute(compute) => {
            let (tag, operands) = compute_parts(compute, value);
            children.extend(operands);
            KdlNode::new(tag)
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
        ValueKind::LoadSlot {
            base,
            slot: address,
        } => {
            children.push(slot(address));
            children.push(value(base));
            KdlNode::new("load-slot")
        }
        ValueKind::LoadRefSlot {
            base,
            slot: address,
        } => {
            children.push(slot(address));
            children.push(value(base));
            KdlNode::new("load-ref-slot")
        }
        ValueKind::ReadField { base, field } => {
            children.push(with_span(
                id("member", field.value.0),
                field.span.as_ref(),
            ));
            children.push(value(base));
            KdlNode::new("read-field")
        }
        ValueKind::Construct { record, fields } => {
            children.push(with_span(
                id("record", record.value.0),
                record.span.as_ref(),
            ));
            children.extend(fields.iter().map(field_value));
            KdlNode::new("construct")
        }
        ValueKind::VectorScan {
            source,
            projection: body,
        } => {
            children.push(with_span(
                node(
                    "source",
                    [match &source.value {
                        ScanSource::Table(id) => table(id),
                        ScanSource::Sequence(input) => {
                            node("sequence-source", [value(input)])
                        }
                    }],
                ),
                source.span.as_ref(),
            ));
            children.push(projection(body));
            KdlNode::new("vector-scan")
        }
    };
    with_span(with_children(head, children), op.span.as_ref())
}

fn projection(body: &Spanned<Projection>) -> KdlNode {
    let children = body
        .value
        .binding
        .iter()
        .map(binding)
        .chain(write_filter(&body.value.filter, value))
        .chain(body.value.maybe_one.iter().map(write_selector))
        .chain(body.value.first.iter().map(|key| write_first(key, value)))
        .chain(
            body.value
                .order
                .iter()
                .map(|key| write_order_key(key, "order-key", value)),
        )
        .chain(once(value(&body.value.value)));
    with_span(node("projection", children), body.span.as_ref())
}
