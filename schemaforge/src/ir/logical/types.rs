use std::ops::Range;

use crate::ir::ast::{Name, Spanned};
use crate::ir::schema::{
    Binding, DeclId, Field, FieldId, Literal, LocalId, Type,
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LogicalIr {
    pub name: Name,
    pub span: Option<Range<usize>>,
    pub declarations: Vec<Spanned<Declaration>>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Declaration {
    pub id: DeclId,
    pub name: Name,
    pub kind: DeclKind,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DeclKind {
    Record(Vec<Spanned<Field>>),
    Table(Vec<Spanned<Field>>),
    Proc {
        parameters: Vec<Spanned<Binding>>,
        result: Option<Spanned<Type>>,
        body: Spanned<Vec<Spanned<Statement>>>,
    },
    Query {
        parameters: Vec<Spanned<Binding>>,
        result: Spanned<Type>,
        body: ValueOp,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Statement {
    Insert(Insert),
    Return(Option<ValueOp>),
}

pub type ValueOp = Spanned<Value>;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Value {
    pub ty: Type,
    pub kind: ValueKind,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ValueKind {
    Local(LocalId),
    ReadField {
        base: Box<ValueOp>,
        field: Spanned<FieldId>,
    },
    Literal(Literal),
    Construct {
        record: Spanned<DeclId>,
        fields: Vec<Spanned<FieldValue>>,
    },
    Collect(Box<Spanned<Stream>>),
    Insert(Insert),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Stream {
    Scan {
        table: Spanned<DeclId>,
    },
    Project {
        input: Box<Spanned<Stream>>,
        binding: Option<Spanned<Binding>>,
        value: ValueOp,
    },
}

/// Evaluate the inputs in order against the state at the start of the insert.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Insert {
    pub table: Spanned<DeclId>,
    pub fields: Vec<Spanned<FieldValue>>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FieldValue {
    pub field: Spanned<FieldId>,
    pub value: ValueOp,
}
