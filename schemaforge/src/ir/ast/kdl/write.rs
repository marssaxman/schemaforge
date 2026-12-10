use std::fmt::Write;
use std::ops::Range;

use kdl::{KdlDocument, KdlEntry, KdlNode, KdlValue};

use super::super::types::*;
use super::{Token, DIALECT};

/// Write the syntax tree as canonical KDL.
pub fn print_kdl(value: &Document) -> String {
    let schema = &value.schema.value;
    let mut children = vec![name(&schema.name)];
    children.extend(schema.declarations.iter().map(decl));
    let root = node(
        "document",
        [
            with_span(atom("dialect", DIALECT), value.dialect_span.as_ref()),
            spanned(node("schema", children), &value.schema),
        ],
    );
    let mut document = KdlDocument::new();
    document.nodes_mut().push(root);
    document.to_string()
}

fn decl(value: &Decl) -> KdlNode {
    let node = match &value.value {
        DeclKind::Type { name: label, ty } => {
            node("type", [name(label), ty_node(ty)])
        }
        DeclKind::Opaque(label) => node("opaque", [name(label)]),
        DeclKind::Table {
            name: label,
            members,
        } => node(
            "table",
            std::iter::once(name(label))
                .chain(members.iter().map(table_member)),
        ),
        DeclKind::Query {
            name: label,
            parameters,
            result,
            body,
        } => node(
            "query",
            [
                name(label),
                parameter_list(parameters),
                node("result", [ty_node(result)]),
                expression_body(body),
            ],
        ),
        DeclKind::Proc {
            name: label,
            parameters,
            result,
            body,
        } => {
            let mut children = vec![name(label), parameter_list(parameters)];
            children
                .extend(result.iter().map(|ty| node("result", [ty_node(ty)])));
            children.push(block(body));
            node("proc", children)
        }
    };
    spanned(node, value)
}

fn table_member(value: &TableMember) -> KdlNode {
    let node = match &value.value {
        TableMemberKind::Field(field) => typed_name("field", field),
        TableMemberKind::Identity(label) => node("identity", [name(label)]),
        TableMemberKind::Unique(labels) => {
            node("unique", labels.iter().map(name))
        }
    };
    spanned(node, value)
}

fn parameter_list(value: &[TypedName]) -> KdlNode {
    node(
        "parameters",
        value
            .iter()
            .map(|param| spanned(typed_name("parameter", &param.value), param)),
    )
}

fn typed_name(tag: &str, value: &TypedNameData) -> KdlNode {
    node(tag, [name(&value.name), ty_node(&value.ty)])
}

fn ty_node(value: &Type) -> KdlNode {
    let node = match &value.value {
        TypeKind::Named(label) => node("named-type", [name(label)]),
        TypeKind::Ref(label) => node("ref-type", [name(label)]),
        TypeKind::Optional(inner) => node("optional-type", [ty_node(inner)]),
        TypeKind::Seq(inner) => node("seq-type", [ty_node(inner)]),
        TypeKind::Enum(members) => node("enum-type", members.iter().map(name)),
        TypeKind::Record(fields) => node(
            "record-type",
            fields
                .iter()
                .map(|field| spanned(typed_name("field", &field.value), field)),
        ),
    };
    spanned(node, value)
}

fn block(value: &Block) -> KdlNode {
    spanned(node("block", value.value.iter().map(stmt)), value)
}

fn stmt(value: &Stmt) -> KdlNode {
    let node = match &value.value {
        StmtKind::Let(binding) => let_binding(binding),
        StmtKind::Return(result) => node("return", result.iter().map(expr)),
        StmtKind::Assert(test) => node("assert", [expr(test)]),
        StmtKind::If {
            condition,
            then_block,
            else_block,
        } => {
            let mut children = vec![expr(condition), block(then_block)];
            children.extend(else_block.iter().map(block));
            node("if", children)
        }
        StmtKind::Call {
            name: label,
            arguments,
        } => node("call", [name(label), argument_list(arguments)]),
        StmtKind::Insert(value) => insert(value),
        StmtKind::BulkInsert {
            table,
            from,
            record: fields,
        } => node(
            "bulk-insert",
            [name(table), from_pipeline(from), record(fields)],
        ),
        StmtKind::Update {
            cardinality,
            target,
            selection,
            assignments,
        } => {
            let mut children =
                edit_children(cardinality.as_ref(), target, selection);
            children.push(node("set", assignments.iter().map(assignment)));
            node("update", children)
        }
        StmtKind::Delete {
            cardinality,
            target,
            selection,
        } => node(
            "delete",
            edit_children(cardinality.as_ref(), target, selection),
        ),
    };
    spanned(node, value)
}

fn let_binding(value: &LetBindingData) -> KdlNode {
    let mut children = vec![name(&value.name)];
    children
        .extend(value.ty.iter().map(|ty| node("annotation", [ty_node(ty)])));
    children.push(expr(&value.value));
    node("let", children)
}

fn insert(value: &Insert) -> KdlNode {
    node("insert", [name(&value.table), expr(&value.value)])
}

fn edit_children(
    cardinality: Option<&Spanned<Cardinality>>,
    target: &Spanned<EditTarget>,
    selection: &Selection,
) -> Vec<KdlNode> {
    let mut children: Vec<_> = cardinality
        .map(|value| token("cardinality", value))
        .into_iter()
        .collect();
    let mut target_children: Vec<_> =
        target.value.binding.iter().map(binding).collect();
    target_children.push(name(&target.value.table));
    children.push(spanned(node("target", target_children), target));
    selection_children(&mut children, selection);
    children
}

fn assignment(value: &Assignment) -> KdlNode {
    spanned(
        node(
            "assign",
            [name(&value.value.field), expr(&value.value.value)],
        ),
        value,
    )
}

fn record(value: &Record) -> KdlNode {
    spanned(node("record", value.value.iter().map(assignment)), value)
}

fn expression_body(value: &ExpressionBody) -> KdlNode {
    let mut children: Vec<_> = value
        .value
        .bindings
        .iter()
        .map(|binding| spanned(let_binding(&binding.value), binding))
        .collect();
    children.push(expr(&value.value.result));
    spanned(node("body", children), value)
}

fn expr(value: &Expr) -> KdlNode {
    let node = match &value.value {
        ExprKind::Name(label) => node("name-expr", [name(label)]),
        ExprKind::Integer(digits) => atom("integer", digits.as_str()),
        ExprKind::Text(value) => atom("text", value.as_str()),
        ExprKind::Bool(value) => atom("bool", *value),
        ExprKind::None => node("none", []),
        ExprKind::Group(body) => node("group", [expression_body(body)]),
        ExprKind::Record(fields) => {
            node("record", fields.iter().map(assignment))
        }
        ExprKind::List(elements) => node("list", elements.iter().map(expr)),
        ExprKind::Cast { ty, operand } => {
            node("cast", [ty_node(ty), expr(operand)])
        }
        ExprKind::Field { base, name: label } => {
            node("field", [expr(base), name(label)])
        }
        ExprKind::Call { callee, arguments } => {
            node("call", [expr(callee), argument_list(arguments)])
        }
        ExprKind::Index { base, index } => {
            node("index", [expr(base), expr(index)])
        }
        ExprKind::Unary { operator, operand } => {
            node("unary", [token("operator", operator), expr(operand)])
        }
        ExprKind::Binary {
            operator,
            left,
            right,
        } => node(
            "binary",
            [token("operator", operator), expr(left), expr(right)],
        ),
        ExprKind::If {
            condition,
            then_expr,
            else_expr,
        } => node("if", [expr(condition), expr(then_expr), expr(else_expr)]),
        ExprKind::Exists(operand) => node("exists", [expr(operand)]),
        ExprKind::Insert(value) => insert(value),
        ExprKind::Pipeline(value) => node(
            "pipeline",
            [from_pipeline(&value.from), terminal(&value.terminal)],
        ),
    };
    spanned(node, value)
}

fn argument_list(value: &[Expr]) -> KdlNode {
    node("arguments", value.iter().map(expr))
}

fn from_pipeline(value: &FromPipeline) -> KdlNode {
    let mut children: Vec<_> =
        value.value.binding.iter().map(binding).collect();
    children.push(node("source", [expr(&value.value.source)]));
    selection_children(&mut children, &value.value.selection);
    spanned(node("from", children), value)
}

fn binding(value: &Name) -> KdlNode {
    node("binding", [name(value)])
}

fn selection_children(children: &mut Vec<KdlNode>, value: &Selection) {
    children.extend(
        value
            .filter
            .iter()
            .map(|expr_value| node("where", [expr(expr_value)])),
    );
    if let Some(order) = &value.order_by {
        children.push(spanned(
            node("order-by", order.value.iter().map(sort_key)),
            order,
        ));
    }
    children.extend(
        value
            .limit
            .iter()
            .map(|expr_value| node("limit", [expr(expr_value)])),
    );
}

fn sort_key(value: &SortKey) -> KdlNode {
    let mut children = vec![expr(&value.value.value)];
    children.extend(
        value
            .value
            .direction
            .iter()
            .map(|direction| token("direction", direction)),
    );
    spanned(node("key", children), value)
}

fn terminal(value: &Terminal) -> KdlNode {
    let node = match &value.value {
        TerminalKind::Select { mode, value } => {
            let mut children: Vec<_> =
                mode.iter().map(|mode| token("mode", mode)).collect();
            children.push(expr(value));
            node("select", children)
        }
        TerminalKind::Take {
            cardinality,
            name: label,
        } => {
            let mut children: Vec<_> = cardinality
                .iter()
                .map(|value| token("cardinality", value))
                .collect();
            children.push(name(label));
            node("take", children)
        }
        TerminalKind::Insert {
            table,
            record: fields,
        } => node("insert", [name(table), record(fields)]),
        TerminalKind::Exists => node("exists", []),
        TerminalKind::Count => node("count", []),
    };
    spanned(node, value)
}

fn name(value: &Name) -> KdlNode {
    spanned(atom("name", value.value.as_str()), value)
}

fn token<T: Token>(tag: &str, value: &Spanned<T>) -> KdlNode {
    spanned(atom(tag, value.value.spelling()), value)
}

fn spanned<T>(node: KdlNode, value: &Spanned<T>) -> KdlNode {
    with_span(node, value.span.as_ref())
}

fn with_span(mut node: KdlNode, span: Option<&Range<usize>>) -> KdlNode {
    if let Some(span) = span {
        node.push(KdlEntry::new_prop(
            "span",
            format!("{}..{}", span.start, span.end),
        ));
    }
    node
}

fn node(tag: &str, children: impl IntoIterator<Item = KdlNode>) -> KdlNode {
    let mut node = KdlNode::new(tag);
    let mut document = KdlDocument::new();
    document.nodes_mut().extend(children);
    if !document.nodes().is_empty() {
        node.set_children(document);
    }
    node
}

fn atom(tag: &str, value: impl Into<KdlValue>) -> KdlNode {
    let value = value.into();
    let mut entry = KdlEntry::new(value);
    if let Some(text) = entry.value().as_string() {
        if text.chars().any(needs_escape) {
            // KDL's default string writer leaves some control characters, including NUL, literal.
            let mut repr = String::new();
            for ch in entry.value().to_string().chars() {
                if needs_escape(ch) {
                    write!(repr, "\\u{{{:x}}}", u32::from(ch)).unwrap();
                } else {
                    repr.push(ch);
                }
            }
            entry.set_value_repr(repr);
        }
    }
    let mut node = KdlNode::new(tag);
    node.push(entry);
    node
}

fn needs_escape(ch: char) -> bool {
    ch.is_control() || matches!(ch, '\u{2028}' | '\u{2029}')
}
