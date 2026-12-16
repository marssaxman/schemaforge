use kdl::{KdlDocument, KdlNode, KdlValue};

use crate::ir::ast::Spanned;
use crate::ir::kdl::{group, wrapper, Node};
use crate::ir::schema::kdl::read::{
    binding, declared_type, field, id, integer_literal, name, parameters,
    plain_type, read_call, read_compute, read_filter, read_if, read_just_one,
    read_let, read_rows, read_selector, read_take, read_unique, reference,
    result_type, table,
};
use crate::ir::schema::kdl::read::{
    read_bulk, read_expression_body, read_first, read_order, read_selection,
    read_update,
};
use crate::ir::schema::{DeclId, FieldId, Literal, LocalId, Take};
use crate::Error;

use super::super::types::*;
use super::super::verify;

/// Read a physical plan and verify it before code generation.
pub fn parse_kdl(source: &str) -> Result<PlanIr, Error> {
    let document: KdlDocument = source.parse()?;
    let [root] = document.nodes() else {
        return Err(Error::Parse("expected one plan IR node".into()));
    };
    let mut root = Node::named(root, "plan")?;
    let name = root.child(name)?;
    let declarations = root.children(declaration)?;
    let plan = PlanIr {
        name,
        declarations,
        span: root.finish(())?.span,
    };
    verify(&plan).map_err(Error::Plan)?;
    Ok(plan)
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
        "table" => DeclKind::Table(VectorLayout {
            slots: node.child(|raw| group(raw, "vector", field))?,
            unique: node.children(|raw| read_unique(raw, "slot", Slot))?,
        }),
        "proc" => DeclKind::Proc {
            transactional: node
                .optional("transaction", |raw| {
                    Node::named(raw, "transaction")?.plain(())
                })?
                .is_some(),
            parameters: node.child(parameters)?,
            result: node.optional("result", result_type)?,
            body: node.child(block)?,
        },
        "query" => DeclKind::Query {
            parameters: node.child(parameters)?,
            result: node.child(result_type)?,
            body: node.child(value)?,
        },
        _ => return Err(node.error("unknown plan declaration")),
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
        "append" => Statement::Append(append(&mut node)?),
        "bulk-insert" => {
            Statement::BulkInsert(read_bulk(&mut node, value, append)?)
        }
        "let" => Statement::Let(read_let(&mut node, value)?),
        "let-take" => Statement::LetTake(read_let(&mut node, take)?),
        "return-take" => Statement::ReturnTake(node.child(take)?),
        "let-insert" => Statement::LetInsert(read_let(&mut node, |raw| {
            let mut node = Node::named(raw, "append")?;
            let value = append(&mut node)?;
            node.finish(value)
        })?),
        "if" => Statement::If(read_if(&mut node, value, statement)?),
        "assert" => Statement::Assert(node.child(value)?),
        "call" => Statement::Call(read_call(&mut node, value)?),
        "update" => {
            Statement::Update(read_update(&mut node, value, slot_value)?)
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
        _ => return Err(node.error("unknown plan statement")),
    };
    node.finish(stmt)
}

fn take(raw: &KdlNode) -> Result<Spanned<Take<ValueOp>>, Error> {
    let mut node = Node::named(raw, "take")?;
    let take = read_take(&mut node, value)?;
    node.finish(take)
}

fn append(node: &mut Node) -> Result<Append, Error> {
    Ok(Append {
        table: node.child(table)?,
        inputs: node.children(slot_value)?,
    })
}

fn slot_value(raw: &KdlNode) -> Result<Spanned<SlotValue>, Error> {
    let mut node = Node::named(raw, "write")?;
    let slot = node.child(|raw| reference(raw, "slot", Slot))?;
    let value = node.child(value)?;
    node.finish(SlotValue { slot, value })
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
        "none" => ValueKind::Literal(Literal::None),
        "integer" => ValueKind::Literal(integer_literal(&mut node)?),
        "text" => ValueKind::Literal(Literal::Text(node.string()?.to_owned())),
        "bool" => ValueKind::Literal(Literal::Bool(
            node.argument(KdlValue::as_bool, "a boolean")?,
        )),
        "load-slot" => ValueKind::LoadSlot {
            slot: node.child(|raw| reference(raw, "slot", Slot))?,
            base: Box::new(node.child(value)?),
        },
        "load-ref-slot" => ValueKind::LoadRefSlot {
            slot: node.child(|raw| reference(raw, "slot", Slot))?,
            base: Box::new(node.child(value)?),
        },
        "read-field" => ValueKind::ReadField {
            field: node.child(|raw| reference(raw, "member", FieldId))?,
            base: Box::new(node.child(value)?),
        },
        "construct" => ValueKind::Construct {
            record: node.child(|raw| reference(raw, "record", DeclId))?,
            fields: node.children(field_value)?,
        },
        "vector-scan" => ValueKind::VectorScan {
            source: node.child(scan_source)?,
            projection: Box::new(node.child(projection)?),
        },
        "exists-rows" => {
            ValueKind::ExistsRows(read_selection(&mut node, value)?)
        }
        "count" => ValueKind::Count(read_selection(&mut node, value)?),
        _ => ValueKind::Compute(read_compute(&mut node, value)?),
    };
    node.finish(Value { ty, kind })
}

fn scan_source(raw: &KdlNode) -> Result<Spanned<ScanSource>, Error> {
    let mut node = Node::named(raw, "source")?;
    let source = if let Some(value) = node
        .optional("sequence-source", |raw| {
            wrapper(raw, "sequence-source", value)
        })? {
        ScanSource::Sequence(Box::new(value))
    } else {
        ScanSource::Table(node.child(table)?)
    };
    node.finish(source)
}

fn projection(raw: &KdlNode) -> Result<Spanned<Projection>, Error> {
    let mut node = Node::named(raw, "projection")?;
    let binding = node.optional("binding", binding)?;
    let filter = read_filter(&mut node, value)?;
    let maybe_one = node.optional("maybe-one", read_selector)?;
    let first = node.optional("first", |raw| read_first(raw, value))?;
    let order = read_order(&mut node, value)?;
    let value = node.child(value)?;
    node.finish(Projection {
        binding,
        filter,
        maybe_one,
        first,
        order,
        value,
    })
}
