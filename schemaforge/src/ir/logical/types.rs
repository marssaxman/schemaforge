use std::ops::Range;

use crate::ir::ast::{Name, Spanned};
use crate::ir::schema::{
    Binding, Branch, BulkInsert, Call, Compute, DeclId, ExpressionBody, Field,
    FieldId, Let, Literal, LocalId, OrderKey, Rows, Table, Take, Type,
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
    Enum(Vec<Name>),
    Opaque,
    Table(Table),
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
    Let(Let<ValueOp>),
    If(Branch<ValueOp, Self>),
    Assert(ValueOp),
    Call(Call<ValueOp>),
    Update {
        rows: Rows<ValueOp>,
        just_one: Option<Spanned<()>>,
        fields: Vec<Spanned<FieldValue>>,
    },
    Delete {
        rows: Rows<ValueOp>,
        just_one: Option<Spanned<()>>,
    },
    Insert(Insert),
    BulkInsert(BulkInsert<ValueOp, Insert>),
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
    Body(ExpressionBody<ValueOp>),
    ReadField {
        base: Box<ValueOp>,
        field: Spanned<FieldId>,
    },
    Literal(Literal),
    Compute(Compute<ValueOp>),
    Count(Rows<ValueOp>),
    ExistsRows(Rows<ValueOp>),
    Take(Take<ValueOp>),
    MaybeOne {
        input: Box<Spanned<Stream>>,
        selector: Spanned<()>,
    },
    First(Box<Spanned<Stream>>),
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
    Sequence(Box<ValueOp>),
    Project {
        input: Box<Spanned<Stream>>,
        binding: Option<Spanned<Binding>>,
        filter: Option<Box<ValueOp>>,
        first: Option<Spanned<OrderKey<ValueOp>>>,
        order: Vec<Spanned<OrderKey<ValueOp>>>,
        value: Box<ValueOp>,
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
