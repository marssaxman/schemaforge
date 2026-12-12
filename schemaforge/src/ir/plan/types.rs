use std::ops::Range;

use crate::ir::ast::{Name, Spanned};
use crate::ir::schema::{
    Binding, Branch, BulkInsert, Call, Compute, DeclId, ExpressionBody, Field,
    FieldId, Let, Literal, LocalId, OrderKey, Rows, Take, Type, Unique,
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlanIr {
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
    Table(VectorLayout),
    Proc {
        transactional: bool,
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

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Slot(pub u32);

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VectorLayout {
    /// Physical slot order. Each field retains its logical ID and type.
    pub slots: Vec<Spanned<Field>>,
    pub unique: Vec<Unique<Slot>>,
}

impl VectorLayout {
    pub(crate) fn transactional_append(&self) -> bool {
        !self.unique.is_empty()
            || self.slots.iter().any(|field| field.value.identity)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Statement {
    Let(Let<ValueOp>),
    If(Branch<ValueOp, Self>),
    Assert(ValueOp),
    Call(Call<ValueOp>),
    LetInsert(Let<Spanned<Append>>),
    LetTake(Let<Spanned<Take<ValueOp>>>),
    ReturnTake(Spanned<Take<ValueOp>>),
    Update {
        rows: Rows<ValueOp>,
        just_one: Option<Spanned<()>>,
        inputs: Vec<Spanned<SlotValue>>,
    },
    Delete {
        rows: Rows<ValueOp>,
        just_one: Option<Spanned<()>>,
    },
    Append(Append),
    BulkInsert(BulkInsert<ValueOp, Append>),
    Return(Option<ValueOp>),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Append {
    pub table: Spanned<DeclId>,
    pub inputs: Vec<Spanned<SlotValue>>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SlotValue {
    pub slot: Spanned<Slot>,
    pub value: ValueOp,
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
    Literal(Literal),
    Compute(Compute<ValueOp>),
    Count(Rows<ValueOp>),
    ExistsRows(Rows<ValueOp>),
    LoadSlot {
        base: Box<ValueOp>,
        slot: Spanned<Slot>,
    },
    LoadRefSlot {
        base: Box<ValueOp>,
        slot: Spanned<Slot>,
    },
    ReadField {
        base: Box<ValueOp>,
        field: Spanned<FieldId>,
    },
    Construct {
        record: Spanned<DeclId>,
        fields: Vec<Spanned<FieldValue>>,
    },
    VectorScan {
        source: Spanned<ScanSource>,
        projection: Box<Spanned<Projection>>,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ScanSource {
    Table(Spanned<DeclId>),
    Sequence(Box<ValueOp>),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Projection {
    pub binding: Option<Spanned<Binding>>,
    pub filter: Option<Box<ValueOp>>,
    pub maybe_one: Option<Spanned<()>>,
    pub first: Option<Spanned<OrderKey<ValueOp>>>,
    pub order: Vec<Spanned<OrderKey<ValueOp>>>,
    pub value: ValueOp,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FieldValue {
    pub field: Spanned<FieldId>,
    pub value: ValueOp,
}

/// A single append to an identity-free, unconstrained table can validate its
/// inputs before its only write. Other editing procs use a candidate store.
pub(crate) fn requires_transaction(
    statements: &[Spanned<Statement>],
    transactional_append: impl Fn(DeclId) -> bool,
) -> bool {
    if let [statement] = statements {
        if let Statement::Append(append) = &statement.value {
            return transactional_append(append.table.value);
        }
    }
    statements.iter().any(|stmt| edits(&stmt.value))
}

fn edits(statement: &Statement) -> bool {
    match statement {
        Statement::If(branch) => branch
            .then_block
            .value
            .iter()
            .chain(branch.else_block.iter().flat_map(|block| &block.value))
            .any(|stmt| edits(&stmt.value)),
        Statement::Call(_)
        | Statement::LetTake(_)
        | Statement::ReturnTake(_)
        | Statement::Append(_)
        | Statement::LetInsert(_)
        | Statement::BulkInsert(_)
        | Statement::Update { .. }
        | Statement::Delete { .. } => true,
        _ => false,
    }
}
