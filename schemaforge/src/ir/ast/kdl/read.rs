use std::ops::Range;

use kdl::{KdlDocument, KdlNode, KdlValue};

use crate::Error;

use super::super::types::*;
use super::{Token, DIALECT};

/// Read a syntax tree from KDL.
pub fn parse_kdl(source: &str) -> Result<Document, Error> {
    let document: KdlDocument = source.parse()?;
    let [root] = document.nodes() else {
        return Err(Error::Parse("expected one AST document node".into()));
    };
    let mut root = Node::named(root, "document")?;
    let dialect_span = root.child(dialect_header)?;
    let schema = root.child(schema)?;
    root.plain(Document {
        dialect_span,
        schema,
    })
}

fn dialect_header(raw: &KdlNode) -> Result<Option<Range<usize>>, Error> {
    let mut node = Node::named(raw, "dialect")?;
    let version = node.argument(KdlValue::as_i64, "an integer")?;
    match version {
        DIALECT => node.finish(()).map(|header| header.span),
        _ => Err(node.error(format!(
            "unsupported dialect {version}; expected {DIALECT}"
        ))),
    }
}

fn schema(raw: &KdlNode) -> Result<Spanned<Schema>, Error> {
    let mut node = Node::named(raw, "schema")?;
    let name = node.child(name)?;
    let declarations = node.children(decl)?;
    node.finish(Schema { name, declarations })
}

fn decl(raw: &KdlNode) -> Result<Decl, Error> {
    let mut node = Node::new(raw)?;
    let value = match node.tag {
        "type" => DeclKind::Type {
            name: node.child(name)?,
            ty: node.child(ty_node)?,
        },
        "opaque" => DeclKind::Opaque(node.child(name)?),
        "table" => DeclKind::Table {
            name: node.child(name)?,
            members: node.children(table_member)?,
        },
        "query" => DeclKind::Query {
            name: node.child(name)?,
            parameters: node.child(parameters)?,
            result: node.child(result_type)?,
            body: node.child(expression_body)?,
        },
        "proc" => DeclKind::Proc {
            name: node.child(name)?,
            parameters: node.child(parameters)?,
            result: node.optional("result", result_type)?,
            body: node.child(block)?,
        },
        _ => return Err(node.error("expected a declaration")),
    };
    node.finish(value)
}

fn table_member(raw: &KdlNode) -> Result<TableMember, Error> {
    let mut node = Node::new(raw)?;
    let value = match node.tag {
        "field" => TableMemberKind::Field(typed_name(&mut node)?),
        "identity" => TableMemberKind::Identity(node.child(name)?),
        "unique" => TableMemberKind::Unique(node.children(name)?),
        _ => return Err(node.error("expected a table member")),
    };
    node.finish(value)
}

fn parameters(raw: &KdlNode) -> Result<Vec<TypedName>, Error> {
    group(raw, "parameters", |raw| {
        spanned_typed_name(raw, "parameter")
    })
}

fn spanned_typed_name(raw: &KdlNode, tag: &str) -> Result<TypedName, Error> {
    let mut node = Node::named(raw, tag)?;
    let value = typed_name(&mut node)?;
    node.finish(value)
}

fn typed_name(node: &mut Node<'_>) -> Result<TypedNameData, Error> {
    Ok(TypedNameData {
        name: node.child(name)?,
        ty: node.child(ty_node)?,
    })
}

fn result_type(raw: &KdlNode) -> Result<Type, Error> {
    wrapper(raw, "result", ty_node)
}

fn ty_node(raw: &KdlNode) -> Result<Type, Error> {
    let mut node = Node::new(raw)?;
    let value = match node.tag {
        "named-type" => TypeKind::Named(node.child(name)?),
        "ref-type" => TypeKind::Ref(node.child(name)?),
        "optional-type" => TypeKind::Optional(Box::new(node.child(ty_node)?)),
        "seq-type" => TypeKind::Seq(Box::new(node.child(ty_node)?)),
        "enum-type" => TypeKind::Enum(node.children(name)?),
        "record-type" => TypeKind::Record(
            node.children(|raw| spanned_typed_name(raw, "field"))?,
        ),
        _ => return Err(node.error("expected a type")),
    };
    node.finish(value)
}

fn block(raw: &KdlNode) -> Result<Block, Error> {
    let mut node = Node::named(raw, "block")?;
    let statements = node.children(stmt)?;
    node.finish(statements)
}

fn stmt(raw: &KdlNode) -> Result<Stmt, Error> {
    let mut node = Node::new(raw)?;
    let value = match node.tag {
        "let" => StmtKind::Let(let_binding_data(&mut node)?),
        "return" => {
            let value =
                node.has_children().then(|| node.child(expr)).transpose()?;
            StmtKind::Return(value)
        }
        "assert" => StmtKind::Assert(node.child(expr)?),
        "if" => StmtKind::If {
            condition: node.child(expr)?,
            then_block: node.child(block)?,
            else_block: node.optional("block", block)?,
        },
        "call" => StmtKind::Call {
            name: node.child(name)?,
            arguments: node.child(arguments)?,
        },
        "insert" => StmtKind::Insert(insert(&mut node)?),
        "bulk-insert" => StmtKind::BulkInsert {
            table: node.child(name)?,
            from: Box::new(node.child(from_pipeline)?),
            record: node.child(record)?,
        },
        "update" => StmtKind::Update {
            cardinality: read_cardinality(&mut node)?,
            target: node.child(edit_target)?,
            selection: selection(&mut node)?,
            assignments: node.child(|raw| group(raw, "set", assignment))?,
        },
        "delete" => StmtKind::Delete {
            cardinality: read_cardinality(&mut node)?,
            target: node.child(edit_target)?,
            selection: selection(&mut node)?,
        },
        _ => return Err(node.error("expected a statement")),
    };
    node.finish(value)
}

fn let_binding(raw: &KdlNode) -> Result<LetBinding, Error> {
    let mut node = Node::named(raw, "let")?;
    let value = let_binding_data(&mut node)?;
    node.finish(value)
}

fn let_binding_data(node: &mut Node<'_>) -> Result<LetBindingData, Error> {
    Ok(LetBindingData {
        name: node.child(name)?,
        ty: node.optional("annotation", |raw| {
            wrapper(raw, "annotation", ty_node)
        })?,
        value: node.child(expr)?,
    })
}

fn insert(node: &mut Node<'_>) -> Result<Insert, Error> {
    Ok(Insert {
        table: node.child(name)?,
        value: Box::new(node.child(expr)?),
    })
}

fn edit_target(raw: &KdlNode) -> Result<Spanned<EditTarget>, Error> {
    let mut node = Node::named(raw, "target")?;
    let binding = node.optional("binding", binding)?;
    let table = node.child(name)?;
    node.finish(EditTarget { binding, table })
}

fn assignment(raw: &KdlNode) -> Result<Assignment, Error> {
    let mut node = Node::named(raw, "assign")?;
    let field = node.child(name)?;
    let value = node.child(expr)?;
    node.finish(AssignmentData { field, value })
}

fn record(raw: &KdlNode) -> Result<Record, Error> {
    let mut node = Node::named(raw, "record")?;
    let fields = node.children(assignment)?;
    node.finish(fields)
}

fn expression_body(raw: &KdlNode) -> Result<ExpressionBody, Error> {
    let mut node = Node::named(raw, "body")?;
    let mut bindings = Vec::new();
    while let Some(binding) = node.optional("let", let_binding)? {
        bindings.push(binding);
    }
    let result = node.child(expr)?;
    node.finish(ExpressionBodyData { bindings, result })
}

fn expr(raw: &KdlNode) -> Result<Expr, Error> {
    let mut node = Node::new(raw)?;
    let value = match node.tag {
        "name-expr" => ExprKind::Name(node.child(name)?),
        "integer" => ExprKind::Integer(node.string()?.to_owned()),
        "text" => ExprKind::Text(node.string()?.to_owned()),
        "bool" => {
            ExprKind::Bool(node.argument(KdlValue::as_bool, "a boolean")?)
        }
        "none" => ExprKind::None,
        "group" => ExprKind::Group(Box::new(node.child(expression_body)?)),
        "record" => ExprKind::Record(node.children(assignment)?),
        "list" => ExprKind::List(node.children(expr)?),
        "cast" => ExprKind::Cast {
            ty: node.child(ty_node)?,
            operand: Box::new(node.child(expr)?),
        },
        "field" => ExprKind::Field {
            base: Box::new(node.child(expr)?),
            name: node.child(name)?,
        },
        "call" => ExprKind::Call {
            callee: Box::new(node.child(expr)?),
            arguments: node.child(arguments)?,
        },
        "index" => ExprKind::Index {
            base: Box::new(node.child(expr)?),
            index: Box::new(node.child(expr)?),
        },
        "unary" => ExprKind::Unary {
            operator: node.child(|raw| token(raw, "operator"))?,
            operand: Box::new(node.child(expr)?),
        },
        "binary" => ExprKind::Binary {
            operator: node.child(|raw| token(raw, "operator"))?,
            left: Box::new(node.child(expr)?),
            right: Box::new(node.child(expr)?),
        },
        "if" => ExprKind::If {
            condition: Box::new(node.child(expr)?),
            then_expr: Box::new(node.child(expr)?),
            else_expr: Box::new(node.child(expr)?),
        },
        "exists" => ExprKind::Exists(Box::new(node.child(expr)?)),
        "insert" => ExprKind::Insert(insert(&mut node)?),
        "pipeline" => ExprKind::Pipeline(Box::new(Pipeline {
            from: node.child(from_pipeline)?,
            terminal: node.child(terminal)?,
        })),
        _ => return Err(node.error("expected an expression")),
    };
    node.finish(value)
}

fn arguments(raw: &KdlNode) -> Result<Vec<Expr>, Error> {
    group(raw, "arguments", expr)
}

fn from_pipeline(raw: &KdlNode) -> Result<FromPipeline, Error> {
    let mut node = Node::named(raw, "from")?;
    let binding = node.optional("binding", binding)?;
    let source = node.child(|raw| wrapper(raw, "source", expr))?;
    let selection = selection(&mut node)?;
    node.finish(FromPipelineData {
        binding,
        source,
        selection,
    })
}

fn binding(raw: &KdlNode) -> Result<Name, Error> {
    wrapper(raw, "binding", name)
}

fn selection(node: &mut Node<'_>) -> Result<Selection, Error> {
    Ok(Selection {
        filter: node.optional("where", |raw| {
            wrapper(raw, "where", expr).map(Box::new)
        })?,
        order_by: node.optional("order-by", order_by)?,
        limit: node.optional("limit", |raw| {
            wrapper(raw, "limit", expr).map(Box::new)
        })?,
    })
}

fn order_by(raw: &KdlNode) -> Result<OrderBy, Error> {
    let mut node = Node::named(raw, "order-by")?;
    let keys = node.children(sort_key)?;
    node.finish(keys)
}

fn sort_key(raw: &KdlNode) -> Result<SortKey, Error> {
    let mut node = Node::named(raw, "key")?;
    let value = node.child(expr)?;
    let direction =
        node.optional("direction", |raw| token(raw, "direction"))?;
    node.finish(SortKeyData { value, direction })
}

fn terminal(raw: &KdlNode) -> Result<Terminal, Error> {
    let mut node = Node::new(raw)?;
    let value = match node.tag {
        "select" => TerminalKind::Select {
            mode: node.optional("mode", |raw| token(raw, "mode"))?,
            value: node.child(expr)?,
        },
        "take" => TerminalKind::Take {
            cardinality: read_cardinality(&mut node)?,
            name: node.child(name)?,
        },
        "insert" => TerminalKind::Insert {
            table: node.child(name)?,
            record: node.child(record)?,
        },
        "exists" => TerminalKind::Exists,
        "count" => TerminalKind::Count,
        _ => return Err(node.error("expected a pipeline terminal")),
    };
    node.finish(value)
}

fn read_cardinality(
    node: &mut Node<'_>,
) -> Result<Option<Spanned<Cardinality>>, Error> {
    node.optional("cardinality", |raw| token(raw, "cardinality"))
}

fn name(raw: &KdlNode) -> Result<Name, Error> {
    let mut node = Node::named(raw, "name")?;
    let value = node.string()?.to_owned();
    node.finish(value)
}

fn token<T: Token>(raw: &KdlNode, tag: &str) -> Result<Spanned<T>, Error> {
    let mut node = Node::named(raw, tag)?;
    let spelling = node.string()?;
    let value = T::from_spelling(spelling)
        .ok_or_else(|| node.error(format!("unknown token {spelling:?}")))?;
    node.finish(value)
}

fn wrapper<T>(
    raw: &KdlNode,
    tag: &str,
    read: impl FnOnce(&KdlNode) -> Result<T, Error>,
) -> Result<T, Error> {
    let mut node = Node::named(raw, tag)?;
    let value = node.child(read)?;
    node.plain(value)
}

fn group<T>(
    raw: &KdlNode,
    tag: &str,
    read: impl FnMut(&KdlNode) -> Result<T, Error>,
) -> Result<Vec<T>, Error> {
    let mut node = Node::named(raw, tag)?;
    let values = node.children(read)?;
    node.plain(values)
}

struct Node<'a> {
    tag: &'a str,
    argument: Option<&'a KdlValue>,
    children: &'a [KdlNode],
    span: Option<Range<usize>>,
}

impl<'a> Node<'a> {
    fn new(raw: &'a KdlNode) -> Result<Self, Error> {
        let mut node = Self {
            tag: raw.name().value(),
            argument: None,
            children: raw.children().map_or(&[], KdlDocument::nodes),
            span: None,
        };
        if raw.ty().is_some() {
            return Err(node.error("unexpected KDL type annotation"));
        }
        for entry in raw.entries() {
            if entry.ty().is_some() {
                return Err(
                    node.error("unexpected KDL type annotation on entry")
                );
            }
            match entry.name().map(|name| name.value()) {
                None if node.argument.is_none() => {
                    node.argument = Some(entry.value())
                }
                None => return Err(node.error("unexpected extra argument")),
                Some("span") if node.span.is_none() => {
                    let span = entry.value().as_string().and_then(byte_span);
                    node.span = Some(
                        span.ok_or_else(|| node.error("invalid byte span"))?,
                    );
                }
                Some(key) => {
                    return Err(
                        node.error(format!("unexpected property {key:?}"))
                    )
                }
            }
        }
        Ok(node)
    }

    fn named(raw: &'a KdlNode, expected: &str) -> Result<Self, Error> {
        let node = Self::new(raw)?;
        if node.tag != expected {
            return Err(node.error(format!("expected {expected:?}")));
        }
        Ok(node)
    }

    fn error(&self, message: impl std::fmt::Display) -> Error {
        Error::Parse(format!("AST node {:?}: {message}", self.tag))
    }

    fn argument<T>(
        &mut self,
        convert: impl FnOnce(&'a KdlValue) -> Option<T>,
        expected: &str,
    ) -> Result<T, Error> {
        self.argument
            .take()
            .and_then(convert)
            .ok_or_else(|| self.error(format!("expected {expected} argument")))
    }

    fn string(&mut self) -> Result<&'a str, Error> {
        self.argument(KdlValue::as_string, "a string")
    }

    fn has_children(&self) -> bool {
        !self.children.is_empty()
    }

    fn child<T>(
        &mut self,
        read: impl FnOnce(&KdlNode) -> Result<T, Error>,
    ) -> Result<T, Error> {
        let (child, rest) = self
            .children
            .split_first()
            .ok_or_else(|| self.error("missing child"))?;
        self.children = rest;
        read(child)
    }

    fn optional<T>(
        &mut self,
        tag: &str,
        read: impl FnOnce(&KdlNode) -> Result<T, Error>,
    ) -> Result<Option<T>, Error> {
        if self
            .children
            .first()
            .is_some_and(|node| node.name().value() == tag)
        {
            return self.child(read).map(Some);
        }
        Ok(None)
    }

    fn children<T>(
        &mut self,
        read: impl FnMut(&KdlNode) -> Result<T, Error>,
    ) -> Result<Vec<T>, Error> {
        std::mem::take(&mut self.children)
            .iter()
            .map(read)
            .collect()
    }

    fn finish<T>(self, value: T) -> Result<Spanned<T>, Error> {
        self.check_consumed()?;
        Ok(Spanned {
            value,
            span: self.span,
        })
    }

    fn plain<T>(self, value: T) -> Result<T, Error> {
        self.check_consumed()?;
        if self.span.is_some() {
            return Err(self.error("unexpected span on a structural node"));
        }
        Ok(value)
    }

    fn check_consumed(&self) -> Result<(), Error> {
        if self.argument.is_some() {
            return Err(self.error("unexpected argument"));
        }
        if let Some(child) = self.children.first() {
            return Err(self.error(format!(
                "unexpected child {:?}",
                child.name().value()
            )));
        }
        Ok(())
    }
}

fn byte_span(text: &str) -> Option<Range<usize>> {
    let (start, end) = text.split_once("..")?;
    let start = start.parse().ok()?;
    let end = end.parse().ok()?;
    (start <= end).then_some(start..end)
}
