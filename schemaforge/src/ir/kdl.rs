use std::fmt::Write;
use std::ops::Range;

use kdl::{KdlDocument, KdlEntry, KdlNode, KdlValue};

use super::ast::Spanned;
use crate::Error;

pub(super) fn wrapper<T>(
    raw: &KdlNode,
    tag: &str,
    read: impl FnOnce(&KdlNode) -> Result<T, Error>,
) -> Result<T, Error> {
    let mut node = Node::named(raw, tag)?;
    let value = node.child(read)?;
    node.plain(value)
}

pub(super) fn group<T>(
    raw: &KdlNode,
    tag: &str,
    read: impl FnMut(&KdlNode) -> Result<T, Error>,
) -> Result<Vec<T>, Error> {
    let mut node = Node::named(raw, tag)?;
    let values = node.children(read)?;
    node.plain(values)
}

pub(super) struct Node<'a> {
    pub(super) tag: &'a str,
    argument: Option<&'a KdlValue>,
    children: &'a [KdlNode],
    span: Option<Range<usize>>,
}

impl<'a> Node<'a> {
    pub(super) fn new(raw: &'a KdlNode) -> Result<Self, Error> {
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

    pub(super) fn named(
        raw: &'a KdlNode,
        expected: &str,
    ) -> Result<Self, Error> {
        let node = Self::new(raw)?;
        if node.tag != expected {
            return Err(node.error(format!("expected {expected:?}")));
        }
        Ok(node)
    }

    pub(super) fn error(&self, message: impl std::fmt::Display) -> Error {
        Error::Parse(format!("KDL node {:?}: {message}", self.tag))
    }

    pub(super) fn argument<T>(
        &mut self,
        convert: impl FnOnce(&'a KdlValue) -> Option<T>,
        expected: &str,
    ) -> Result<T, Error> {
        self.argument
            .take()
            .and_then(convert)
            .ok_or_else(|| self.error(format!("expected {expected} argument")))
    }

    pub(super) fn string(&mut self) -> Result<&'a str, Error> {
        self.argument(KdlValue::as_string, "a string")
    }

    pub(super) fn has_children(&self) -> bool {
        !self.children.is_empty()
    }

    pub(super) fn child<T>(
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

    pub(super) fn optional<T>(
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

    pub(super) fn children<T>(
        &mut self,
        read: impl FnMut(&KdlNode) -> Result<T, Error>,
    ) -> Result<Vec<T>, Error> {
        std::mem::take(&mut self.children)
            .iter()
            .map(read)
            .collect()
    }

    pub(super) fn finish<T>(self, value: T) -> Result<Spanned<T>, Error> {
        self.check_consumed()?;
        Ok(Spanned {
            value,
            span: self.span,
        })
    }

    pub(super) fn plain<T>(self, value: T) -> Result<T, Error> {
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

pub(super) fn with_span(
    mut node: KdlNode,
    span: Option<&Range<usize>>,
) -> KdlNode {
    if let Some(span) = span {
        node.push(KdlEntry::new_prop(
            "span",
            format!("{}..{}", span.start, span.end),
        ));
    }
    node
}

pub(super) fn node(
    tag: &str,
    children: impl IntoIterator<Item = KdlNode>,
) -> KdlNode {
    with_children(KdlNode::new(tag), children)
}

pub(super) fn with_children(
    mut node: KdlNode,
    children: impl IntoIterator<Item = KdlNode>,
) -> KdlNode {
    let mut document = KdlDocument::new();
    document.nodes_mut().extend(children);
    if !document.nodes().is_empty() {
        node.set_children(document);
    }
    node
}

pub(super) fn atom(tag: &str, value: impl Into<KdlValue>) -> KdlNode {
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
