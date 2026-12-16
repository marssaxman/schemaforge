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
        DeclKind::Enum(members) => {
            children.extend(members.iter().map(name));
            "enum"
        }
        DeclKind::Specialization(base) => {
            children.push(declared_type(base));
            "specialization"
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
        Type::Named(declaration) => id("named", declaration.0),
        Type::Opaque(opaque) => id("opaque", opaque.0),
        Type::Row(table) => id("row", table.0),
        Type::Ref(table) => id("ref", table.0),
        Type::Seq(element) => node("seq", [type_node(element)]),
        Type::Optional(inner) => node("optional", [type_node(inner)]),
    }
}

pub(in crate::ir) fn declared_type(value: &Spanned<Type>) -> KdlNode {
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
        Statement::Let(binding) => write_let(binding, expression),
        Statement::If(branch) => write_if(branch, expression, statement),
        Statement::Assert(condition) => node("assert", [expression(condition)]),
        Statement::Call(call) => write_call(call, expression),
        Statement::Update(update) => {
            write_update(update, expression, assignment)
        }
        Statement::Delete { rows, just_one } => node(
            "delete",
            write_rows(rows, expression)
                .chain(just_one.iter().map(write_just_one)),
        ),
        Statement::Insert(insert) => node("insert", insert_children(insert)),
        Statement::BulkInsert(bulk) => node(
            "bulk-insert",
            write_bulk_source(bulk, expression)
                .chain(insert_children(&bulk.insert)),
        ),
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
        ExprKind::Body(body) => {
            children.extend(write_expression_body(body, expression));
            KdlNode::new("expression-body")
        }
        ExprKind::Field { base, field } => {
            children.push(with_span(
                id("member", field.value.0),
                field.span.as_ref(),
            ));
            children.push(expression(base));
            KdlNode::new("field")
        }
        ExprKind::Literal(literal) => write_literal(literal),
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
            filter,
            maybe_one,
            first,
            order,
            projection,
            terminal_span,
        } => {
            children.push(write_select_source(source, expression));
            children.extend(write_filter(filter, expression));
            children.extend(maybe_one.iter().map(write_selector));
            children
                .extend(first.iter().map(|key| write_first(key, expression)));
            children.extend(
                order
                    .iter()
                    .map(|key| write_order_key(key, "order-key", expression)),
            );
            children.push(with_span(
                node("projection", [expression(projection)]),
                terminal_span.as_ref(),
            ));
            KdlNode::new("select")
        }
        ExprKind::Take(take) => {
            children.extend(write_take(take, expression));
            KdlNode::new("take")
        }
        ExprKind::ExistsRows(selection) => {
            children.extend(write_selection(selection, expression));
            KdlNode::new("exists-rows")
        }
        ExprKind::Count(selection) => {
            children.extend(write_selection(selection, expression));
            KdlNode::new("count")
        }
        ExprKind::Compute(compute) => {
            let (tag, operands) = compute_parts(compute, expression);
            children.extend(operands);
            KdlNode::new(tag)
        }
        ExprKind::Insert(insert) => {
            children.extend(insert_children(insert));
            KdlNode::new("insert")
        }
    };
    with_span(with_children(head, children), value.span.as_ref())
}

fn scan(value: &Spanned<Scan>) -> KdlNode {
    write_scan(&value.value, value.span.as_ref())
}

fn write_scan(scan: &Scan, span: Option<&std::ops::Range<usize>>) -> KdlNode {
    with_span(
        node(
            "from",
            once(table(&scan.table)).chain(scan.binding.iter().map(binding)),
        ),
        span,
    )
}

fn write_select_source<V>(
    source: &Spanned<SelectSource<V>>,
    write: impl FnOnce(&V) -> KdlNode,
) -> KdlNode {
    let span = source.span.as_ref();
    match &source.value {
        SelectSource::Table(scan) => write_scan(scan, span),
        SelectSource::Sequence {
            value,
            binding: alias,
        } => with_span(
            node(
                "from",
                once(node("sequence-source", [write(value)]))
                    .chain(alias.iter().map(binding)),
            ),
            span,
        ),
    }
}

pub(in crate::ir) fn write_table(
    table: &Table,
) -> impl Iterator<Item = KdlNode> + '_ {
    table.fields.iter().map(field).chain(
        table
            .unique
            .iter()
            .map(|clause| write_unique(clause, "field", |id| id.0)),
    )
}

pub(in crate::ir) fn write_unique<K>(
    clause: &Unique<K>,
    tag: &str,
    key: impl Fn(&K) -> u32,
) -> KdlNode {
    let keys = clause
        .value
        .iter()
        .map(|part| with_span(id(tag, key(&part.value)), part.span.as_ref()));
    with_span(node("unique", keys), clause.span.as_ref())
}

pub(in crate::ir) fn write_let<V>(
    binding: &Let<V>,
    write: impl FnOnce(&V) -> KdlNode,
) -> KdlNode {
    let annotation = binding
        .annotation
        .iter()
        .map(|ty| node("annotation", [declared_type(ty)]));
    with_children(
        id("let", binding.id.0),
        once(name(&binding.name))
            .chain(annotation)
            .chain(once(write(&binding.value))),
    )
}

pub(in crate::ir) fn write_expression_body<V>(
    body: &ExpressionBody<V>,
    write: impl Fn(&V) -> KdlNode,
) -> [KdlNode; 2] {
    let bindings = body.bindings.iter().map(|binding| {
        with_span(write_let(&binding.value, &write), binding.span.as_ref())
    });
    [node("bindings", bindings), write(&body.result)]
}

pub(in crate::ir) fn write_filter<'a, V>(
    filter: &'a Option<Box<V>>,
    write: impl Fn(&V) -> KdlNode + 'a,
) -> impl Iterator<Item = KdlNode> + 'a {
    filter
        .iter()
        .map(move |value| node("where", [write(value)]))
}

pub(in crate::ir) fn write_rows<'a, V>(
    rows: &'a Rows<V>,
    write: impl Fn(&V) -> KdlNode + 'a,
) -> impl Iterator<Item = KdlNode> + 'a {
    once(scan(&rows.source)).chain(write_filter(&rows.filter, write))
}

pub(in crate::ir) fn write_selection<'a, V>(
    selection: &'a Selection<V>,
    write: impl Fn(&V) -> KdlNode + 'a,
) -> impl Iterator<Item = KdlNode> + 'a {
    once(write_select_source(&selection.source, &write))
        .chain(write_filter(&selection.filter, write))
}

pub(in crate::ir) fn write_just_one(selector: &Spanned<()>) -> KdlNode {
    with_span(KdlNode::new("just-one"), selector.span.as_ref())
}

pub(in crate::ir) fn write_selector(selector: &Spanned<()>) -> KdlNode {
    with_span(KdlNode::new("maybe-one"), selector.span.as_ref())
}

pub(in crate::ir) fn write_first<V>(
    first: &First<V>,
    write: impl Fn(&V) -> KdlNode,
) -> KdlNode {
    match first {
        First::ByKeys(keys) => match keys.as_slice() {
            [key] => write_order_key(key, "first", write),
            _ => with_children(
                atom("first", "keys"),
                keys.iter()
                    .map(|key| write_order_key(key, "order-key", &write)),
            ),
        },
        First::InSequence(end) => {
            let direction = match end.value {
                SequenceEnd::Front => "front",
                SequenceEnd::Back => "back",
            };
            with_span(atom("first", direction), end.span.as_ref())
        }
    }
}

pub(in crate::ir) fn write_update<V, W>(
    update: &Update<V, W>,
    write: impl Fn(&V) -> KdlNode,
    write_field: impl FnMut(&Spanned<W>) -> KdlNode,
) -> KdlNode {
    node(
        "update",
        write_rows(&update.rows, &write)
            .chain(update.just_one.iter().map(write_just_one))
            .chain(
                update
                    .order
                    .iter()
                    .map(|key| write_order_key(key, "order-key", &write)),
            )
            .chain(update.limit.iter().map(|limit| match limit {
                Limit::Literal(value) => with_span(
                    atom("limit", value.value.to_string()),
                    value.span.as_ref(),
                ),
                Limit::Value(value) => node("limit", [write(value)]),
            }))
            .chain(update.fields.iter().map(write_field)),
    )
}

pub(in crate::ir) fn write_order_key<V>(
    key: &Spanned<OrderKey<V>>,
    tag: &str,
    write: impl FnOnce(&V) -> KdlNode,
) -> KdlNode {
    let direction = if key.value.descending { "desc" } else { "asc" };
    with_span(
        with_children(atom(tag, direction), [write(&key.value.value)]),
        key.span.as_ref(),
    )
}

pub(in crate::ir) fn write_take<V>(
    take: &Take<V>,
    write: impl Fn(&V) -> KdlNode,
) -> Vec<KdlNode> {
    write_rows(&take.rows, &write)
        .chain(take.maybe_one.iter().map(write_selector))
        .chain(
            take.order
                .iter()
                .map(|key| write_order_key(key, "order-key", &write)),
        )
        .collect()
}

pub(in crate::ir) fn write_if<V, S>(
    branch: &Branch<V, S>,
    value: impl FnOnce(&V) -> KdlNode,
    statement: impl Fn(&Spanned<S>) -> KdlNode,
) -> KdlNode {
    let block = |tag, body: &Block<S>| {
        with_span(
            node(tag, body.value.iter().map(&statement)),
            body.span.as_ref(),
        )
    };
    node(
        "if",
        [value(&branch.condition), block("then", &branch.then_block)]
            .into_iter()
            .chain(branch.else_block.iter().map(|body| block("else", body))),
    )
}

pub(in crate::ir) fn write_call<V>(
    call: &Call<V>,
    value: impl Fn(&V) -> KdlNode,
) -> KdlNode {
    let proc = with_span(
        id("proc", call.procedure.value.0),
        call.procedure.span.as_ref(),
    );
    node("call", once(proc).chain(call.arguments.iter().map(value)))
}

pub(in crate::ir) fn write_bulk_source<'a, V, I>(
    bulk: &'a BulkInsert<V, I>,
    write: impl Fn(&V) -> KdlNode + 'a,
) -> impl Iterator<Item = KdlNode> + 'a {
    let (source, alias) = match &bulk.source {
        SelectSource::Table(scan) => (write_scan(scan, None), None),
        SelectSource::Sequence { value, binding } => {
            (node("source", [write(value)]), binding.as_ref())
        }
    };
    once(source)
        .chain(alias.map(binding))
        .chain(write_filter(&bulk.filter, write))
}

pub(in crate::ir) fn compute_parts<V>(
    compute: &Compute<V>,
    write: impl Fn(&V) -> KdlNode,
) -> (&'static str, Vec<KdlNode>) {
    let tag = match compute {
        Compute::Equal(..) => "equal",
        Compute::NotEqual(..) => "not-equal",
        Compute::Add(..) => "add",
        Compute::Not(..) => "not",
        Compute::Some(..) => "some",
        Compute::Specialize { .. } => "specialize",
        Compute::EnumMember { .. } => "enum-member",
        Compute::Greater(..) => "greater",
        Compute::GreaterEqual(..) => "greater-equal",
        Compute::Less(..) => "less",
        Compute::In(..) => "in",
        Compute::LessEqual(..) => "less-equal",
        Compute::Subtract(..) => "subtract",
        Compute::Or(..) => "or",
        Compute::And(..) => "and",
        Compute::If(..) => "if",
        Compute::Require(..) => "require",
        Compute::Exists(..) => "exists",
        Compute::CountSequence(..) => "count-sequence",
        Compute::QueryCall { .. } => "query-call",
    };
    let mut children = Vec::new();
    if let Compute::Specialize { target, .. } = compute {
        children.push(with_span(
            id("target", target.value.0),
            target.span.as_ref(),
        ));
    }
    if let Compute::QueryCall { query, .. } = compute {
        children
            .push(with_span(id("query", query.value.0), query.span.as_ref()));
    }
    if let Compute::EnumMember {
        enumeration,
        member,
    } = compute
    {
        children.push(with_span(
            id("enum", enumeration.value.0),
            enumeration.span.as_ref(),
        ));
        children.push(name(member));
    }
    children.extend(compute.inputs().into_iter().map(write));
    (tag, children)
}

pub(in crate::ir) fn write_literal(literal: &Literal) -> KdlNode {
    match literal {
        Literal::Integer(number) => atom("integer", number.to_string()),
        Literal::NegativeInteger(magnitude) => {
            atom("integer", format!("-{magnitude}"))
        }
        Literal::Text(text) => atom("text", text.as_str()),
        Literal::Bool(value) => atom("bool", *value),
        Literal::None => KdlNode::new("none"),
    }
}
