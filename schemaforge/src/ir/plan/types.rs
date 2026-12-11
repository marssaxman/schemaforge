use std::ops::Range;

use crate::ir::ast::{Name, Spanned};
use crate::ir::schema::{
    Binding, Compute, DeclId, Field, FieldId, Let, Literal, LocalId, Rows,
    Type, Unique,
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

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Statement {
    Let(Let<ValueOp>),
    Update {
        rows: Rows<ValueOp>,
        inputs: Vec<Spanned<SlotValue>>,
    },
    Delete(Rows<ValueOp>),
    Append(Append),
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
    Literal(Literal),
    Compute(Compute<ValueOp>),
    Count(Rows<ValueOp>),
    LoadSlot {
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
pub struct ScanSource {
    pub table: Spanned<DeclId>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Projection {
    pub binding: Option<Spanned<Binding>>,
    pub filter: Option<Box<ValueOp>>,
    pub maybe_one: Option<Spanned<()>>,
    pub value: ValueOp,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FieldValue {
    pub field: Spanned<FieldId>,
    pub value: ValueOp,
}

/// A single unconstrained append evaluates all inputs before its only write.
/// Other editing procs need an isolated candidate store until they succeed.
pub(crate) fn requires_transaction(
    statements: &[Spanned<Statement>],
    constrained: impl Fn(DeclId) -> bool,
) -> bool {
    if let [statement] = statements {
        if let Statement::Append(append) = &statement.value {
            return constrained(append.table.value);
        }
    }
    statements.iter().any(|stmt| {
        matches!(
            stmt.value,
            Statement::Append(_)
                | Statement::Update { .. }
                | Statement::Delete(_)
        )
    })
}
