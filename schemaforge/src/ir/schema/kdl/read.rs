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
            body: node.child(expression)?,
        },
        _ => return Err(node.error("unknown schema IR declaration")),
    };
    node.finish(Declaration {
        id,
        name: decl_name,
        kind,
    })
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
        "opaque" => Type::Opaque(DeclId(id(node)?)),
        "row" => Type::Row(DeclId(id(node)?)),
        "ref" => Type::Ref(DeclId(id(node)?)),
        "seq" => Type::Seq(Box::new(node.child(plain_type)?)),
        "optional" => Type::Optional(Box::new(node.child(plain_type)?)),
        _ => return Err(node.error("unknown schema IR type")),
    })
}

pub(in crate::ir) fn plain_type(raw: &KdlNode) -> Result<Type, Error> {
    let mut node = Node::new(raw)?;
    let ty = read_type(&mut node)?;
    node.plain(ty)
}

pub(in crate::ir) fn declared_type(
    raw: &KdlNode,
) -> Result<Spanned<Type>, Error> {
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
        "let" => Statement::Let(read_let(&mut node, expression)?),
        "if" => Statement::If(read_if(&mut node, expression, statement)?),
        "assert" => Statement::Assert(node.child(expression)?),
        "call" => Statement::Call(read_call(&mut node, expression)?),
        "update" => {
            Statement::Update(read_update(&mut node, expression, assignment)?)
        }
        "delete" => Statement::Delete {
            rows: read_rows(&mut node, expression)?,
            just_one: node.optional("just-one", read_just_one)?,
        },
        "insert" => Statement::Insert(insert(&mut node)?),
        "bulk-insert" => {
            Statement::BulkInsert(read_bulk(&mut node, expression, insert)?)
        }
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
        "expression-body" => {
            ExprKind::Body(read_expression_body(&mut node, expression)?)
        }
        "field" => ExprKind::Field {
            field: node.child(|raw| reference(raw, "member", FieldId))?,
            base: Box::new(node.child(expression)?),
        },
        "none" => ExprKind::Literal(Literal::None),
        "integer" => ExprKind::Literal(integer_literal(&mut node)?),
        "text" => ExprKind::Literal(Literal::Text(node.string()?.to_owned())),
        "bool" => ExprKind::Literal(Literal::Bool(
            node.argument(KdlValue::as_bool, "a boolean")?,
        )),
        "construct" => ExprKind::Construct {
            record: node.child(|raw| reference(raw, "record", DeclId))?,
            fields: node.children(assignment)?,
        },
        "select" => {
            let source =
                Box::new(node.child(|raw| select_source(raw, expression))?);
            let filter = read_filter(&mut node, expression)?;
            let maybe_one = node.optional("maybe-one", read_selector)?;
            let first =
                node.optional("first", |raw| read_first(raw, expression))?;
            let order = read_order(&mut node, expression)?;
            let projection = node.child(projection)?;
            ExprKind::Select {
                source,
                filter,
                maybe_one,
                first,
                order,
                projection: Box::new(projection.value),
                terminal_span: projection.span,
            }
        }
        "insert" => ExprKind::Insert(insert(&mut node)?),
        "take" => ExprKind::Take(read_take(&mut node, expression)?),
        "exists-rows" => {
            ExprKind::ExistsRows(read_selection(&mut node, expression)?)
        }
        "count" => ExprKind::Count(read_selection(&mut node, expression)?),
        _ => ExprKind::Compute(read_compute(&mut node, expression)?),
    };
    node.finish(Expression { ty, kind })
}

fn scan(raw: &KdlNode) -> Result<Spanned<Scan>, Error> {
    let mut node = Node::named(raw, "from")?;
    let scan = read_scan(&mut node)?;
    node.finish(scan)
}

fn read_scan(node: &mut Node) -> Result<Scan, Error> {
    let table = node.child(table)?;
    let binding = node.optional("binding", binding)?;
    Ok(Scan { table, binding })
}

fn select_source<V>(
    raw: &KdlNode,
    read: impl FnOnce(&KdlNode) -> Result<V, Error>,
) -> Result<Spanned<SelectSource<V>>, Error> {
    let mut node = Node::named(raw, "from")?;
    if let Some(value) = node.optional("sequence-source", |raw| {
        wrapper(raw, "sequence-source", read)
    })? {
        let binding = node.optional("binding", binding)?;
        node.finish(SelectSource::Sequence {
            value: Box::new(value),
            binding,
        })
    } else {
        let source = read_scan(&mut node)?;
        node.finish(SelectSource::Table(source))
    }
}

fn projection(raw: &KdlNode) -> Result<Spanned<Expr>, Error> {
    let mut node = Node::named(raw, "projection")?;
    let value = node.child(expression)?;
    node.finish(value)
}

pub(in crate::ir) fn read_table(node: &mut Node) -> Result<Table, Error> {
    let mut table = Table {
        fields: Vec::new(),
        unique: Vec::new(),
    };
    while node.has_children() {
        if let Some(unique) =
            node.optional("unique", |raw| read_unique(raw, "field", FieldId))?
        {
            table.unique.push(unique);
        } else {
            table.fields.push(node.child(field)?);
        }
    }
    Ok(table)
}

pub(in crate::ir) fn read_unique<K>(
    raw: &KdlNode,
    tag: &str,
    key: impl Fn(u32) -> K,
) -> Result<Unique<K>, Error> {
    let mut node = Node::named(raw, "unique")?;
    let keys = node.children(|raw| reference(raw, tag, &key))?;
    node.finish(keys)
}

pub(in crate::ir) fn read_let<V>(
    node: &mut Node,
    read: impl FnOnce(&KdlNode) -> Result<V, Error>,
) -> Result<Let<V>, Error> {
    Ok(Let {
        id: LocalId(id(node)?),
        name: node.child(name)?,
        annotation: node.optional("annotation", |raw| {
            wrapper(raw, "annotation", declared_type)
        })?,
        value: node.child(read)?,
    })
}

pub(in crate::ir) fn read_expression_body<V>(
    node: &mut Node,
    read: impl Fn(&KdlNode) -> Result<V, Error>,
) -> Result<ExpressionBody<V>, Error> {
    let bindings = node.child(|raw| {
        let mut bindings = Node::named(raw, "bindings")?;
        let values = bindings.children(|raw| {
            let mut binding = Node::named(raw, "let")?;
            let value = read_let(&mut binding, &read)?;
            binding.finish(value)
        })?;
        Ok(bindings.finish(values)?.value)
    })?;
    let result = Box::new(node.child(read)?);
    Ok(ExpressionBody { bindings, result })
}

pub(in crate::ir) fn read_filter<V>(
    node: &mut Node,
    read: impl FnOnce(&KdlNode) -> Result<V, Error>,
) -> Result<Option<Box<V>>, Error> {
    node.optional("where", |raw| wrapper(raw, "where", read))
        .map(|value| value.map(Box::new))
}

pub(in crate::ir) fn read_first<V>(
    raw: &KdlNode,
    read: impl Fn(&KdlNode) -> Result<V, Error>,
) -> Result<First<V>, Error> {
    let mut node = Node::named(raw, "first")?;
    let descending = match node.string()? {
        "front" => {
            return Ok(First::InSequence(node.finish(SequenceEnd::Front)?))
        }
        "back" => {
            return Ok(First::InSequence(node.finish(SequenceEnd::Back)?))
        }
        "keys" => {
            let keys = read_order(&mut node, read)?;
            if keys.len() < 2 {
                return Err(node.error("expected at least two order keys"));
            }
            return Ok(First::ByKeys(node.finish(keys)?.value));
        }
        "asc" => false,
        "desc" => true,
        _ => return Err(node.error("expected front, back, keys, asc or desc")),
    };
    let value = Box::new(node.child(read)?);
    Ok(First::ByKeys(vec![
        node.finish(OrderKey { value, descending })?
    ]))
}

pub(in crate::ir) fn read_order<V>(
    node: &mut Node,
    read: impl Fn(&KdlNode) -> Result<V, Error>,
) -> Result<Vec<Spanned<OrderKey<V>>>, Error> {
    let mut keys = Vec::new();
    while let Some(key) = node
        .optional("order-key", |raw| read_order_key(raw, "order-key", &read))?
    {
        keys.push(key);
    }
    Ok(keys)
}

fn read_order_key<V>(
    raw: &KdlNode,
    tag: &str,
    read: impl FnOnce(&KdlNode) -> Result<V, Error>,
) -> Result<Spanned<OrderKey<V>>, Error> {
    let mut node = Node::named(raw, tag)?;
    let descending = match node.string()? {
        "asc" => false,
        "desc" => true,
        _ => return Err(node.error("expected asc or desc")),
    };
    let value = Box::new(node.child(read)?);
    node.finish(OrderKey { value, descending })
}

pub(in crate::ir) fn read_take<V>(
    node: &mut Node,
    read: impl Fn(&KdlNode) -> Result<V, Error>,
) -> Result<Take<V>, Error> {
    Ok(Take {
        rows: read_rows(node, &read)?,
        maybe_one: node.optional("maybe-one", read_selector)?,
        order: node.children(|raw| read_order_key(raw, "order-key", &read))?,
    })
}

pub(in crate::ir) fn read_update<V, W>(
    node: &mut Node,
    read: impl Fn(&KdlNode) -> Result<V, Error>,
    read_field: impl FnMut(&KdlNode) -> Result<Spanned<W>, Error>,
) -> Result<Update<V, W>, Error> {
    Ok(Update {
        rows: read_rows(node, &read)?,
        just_one: node.optional("just-one", read_just_one)?,
        order: read_order(node, &read)?,
        limit: node.optional("limit", |raw| {
            let mut node = Node::named(raw, "limit")?;
            if node.has_children() {
                let value = node.child(&read)?;
                node.finish(())?;
                Ok(Limit::Value(Box::new(value)))
            } else {
                let value = integer_literal(&mut node)?
                    .integer_value()
                    .expect("decoded integer literal");
                Ok(Limit::Literal(node.finish(value)?))
            }
        })?,
        fields: node.children(read_field)?,
    })
}

pub(in crate::ir) fn read_if<V, S>(
    node: &mut Node,
    value: impl FnOnce(&KdlNode) -> Result<V, Error>,
    statement: impl Fn(&KdlNode) -> Result<Spanned<S>, Error>,
) -> Result<Branch<V, S>, Error> {
    let block = |raw: &KdlNode, tag| {
        let mut node = Node::named(raw, tag)?;
        let statements = node.children(&statement)?;
        node.finish(statements)
    };
    Ok(Branch {
        condition: node.child(value)?,
        then_block: node.child(|raw| block(raw, "then"))?,
        else_block: node.optional("else", |raw| block(raw, "else"))?,
    })
}

pub(in crate::ir) fn read_call<V>(
    node: &mut Node,
    read: impl Fn(&KdlNode) -> Result<V, Error>,
) -> Result<Call<V>, Error> {
    Ok(Call {
        procedure: node.child(|raw| reference(raw, "proc", DeclId))?,
        arguments: node.children(read)?,
    })
}

pub(in crate::ir) fn read_bulk<V, I>(
    node: &mut Node,
    read_value: impl Fn(&KdlNode) -> Result<V, Error>,
    read_insert: impl FnOnce(&mut Node) -> Result<I, Error>,
) -> Result<BulkInsert<V, I>, Error> {
    let source = if let Some(from) = node.optional("from", scan)? {
        SelectSource::Table(from.value)
    } else {
        let value = node.child(|raw| wrapper(raw, "source", &read_value))?;
        let binding = node.optional("binding", binding)?;
        SelectSource::Sequence {
            value: Box::new(value),
            binding,
        }
    };
    Ok(BulkInsert {
        source,
        filter: read_filter(node, read_value)?,
        insert: read_insert(node)?,
    })
}

pub(in crate::ir) fn read_rows<V>(
    node: &mut Node,
    read: impl FnOnce(&KdlNode) -> Result<V, Error>,
) -> Result<Rows<V>, Error> {
    Ok(Rows {
        source: Box::new(node.child(scan)?),
        filter: read_filter(node, read)?,
    })
}

pub(in crate::ir) fn read_selection<V>(
    node: &mut Node,
    read: impl Fn(&KdlNode) -> Result<V, Error>,
) -> Result<Selection<V>, Error> {
    Ok(Selection {
        source: Box::new(node.child(|raw| select_source(raw, &read))?),
        filter: read_filter(node, read)?,
    })
}

pub(in crate::ir) fn read_just_one(
    raw: &KdlNode,
) -> Result<Spanned<()>, Error> {
    Node::named(raw, "just-one")?.finish(())
}

pub(in crate::ir) fn read_selector(
    raw: &KdlNode,
) -> Result<Spanned<()>, Error> {
    Node::named(raw, "maybe-one")?.finish(())
}

pub(in crate::ir) fn read_compute<V>(
    node: &mut Node,
    read: impl Fn(&KdlNode) -> Result<V, Error>,
) -> Result<Compute<V>, Error> {
    Ok(match node.tag {
        "equal" => Compute::Equal(
            Box::new(node.child(&read)?),
            Box::new(node.child(&read)?),
        ),
        "not-equal" => Compute::NotEqual(
            Box::new(node.child(&read)?),
            Box::new(node.child(&read)?),
        ),
        "add" => Compute::Add(
            Box::new(node.child(&read)?),
            Box::new(node.child(&read)?),
        ),
        "not" => Compute::Not(Box::new(node.child(read)?)),
        "some" => Compute::Some(Box::new(node.child(read)?)),
        "specialize" => Compute::Specialize {
            target: node.child(|raw| reference(raw, "target", DeclId))?,
            value: Box::new(node.child(read)?),
        },
        "enum-member" => Compute::EnumMember {
            enumeration: node.child(|raw| reference(raw, "enum", DeclId))?,
            member: node.child(name)?,
        },
        "greater" => Compute::Greater(
            Box::new(node.child(&read)?),
            Box::new(node.child(&read)?),
        ),
        "greater-equal" => Compute::GreaterEqual(
            Box::new(node.child(&read)?),
            Box::new(node.child(&read)?),
        ),
        "less" => Compute::Less(
            Box::new(node.child(&read)?),
            Box::new(node.child(&read)?),
        ),
        "in" => Compute::In(
            Box::new(node.child(&read)?),
            Box::new(node.child(&read)?),
        ),
        "less-equal" => Compute::LessEqual(
            Box::new(node.child(&read)?),
            Box::new(node.child(&read)?),
        ),
        "subtract" => Compute::Subtract(
            Box::new(node.child(&read)?),
            Box::new(node.child(&read)?),
        ),
        "or" => Compute::Or(
            Box::new(node.child(&read)?),
            Box::new(node.child(&read)?),
        ),
        "and" => Compute::And(
            Box::new(node.child(&read)?),
            Box::new(node.child(&read)?),
        ),
        "if" => Compute::If(
            Box::new(node.child(&read)?),
            Box::new(node.child(&read)?),
            Box::new(node.child(&read)?),
        ),
        "require" => Compute::Require(Box::new(node.child(read)?)),
        "exists" => Compute::Exists(Box::new(node.child(read)?)),
        "count-sequence" => Compute::CountSequence(Box::new(node.child(read)?)),
        "query-call" => Compute::QueryCall {
            query: node.child(|raw| reference(raw, "query", DeclId))?,
            arguments: node.children(read)?,
        },
        _ => return Err(node.error("unknown value operation")),
    })
}

pub(in crate::ir) fn integer_literal(
    node: &mut Node,
) -> Result<Literal, Error> {
    node.string()?
        .parse()
        .ok()
        .and_then(Literal::from_integer)
        .ok_or_else(|| node.error("invalid integer literal"))
}
