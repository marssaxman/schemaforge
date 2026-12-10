use std::ops::Range;

/// An AST value and its optional half-open byte range in the source file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Spanned<T> {
    pub value: T,
    pub span: Option<Range<usize>>,
}

impl<T> Spanned<T> {
    pub fn new(value: T) -> Self {
        Self { value, span: None }
    }
}

pub type Name = Spanned<String>;
pub type Decl = Spanned<DeclKind>;
pub type TableMember = Spanned<TableMemberKind>;
pub type TypedName = Spanned<TypedNameData>;
pub type Type = Spanned<TypeKind>;
pub type Block = Spanned<Vec<Stmt>>;
pub type Stmt = Spanned<StmtKind>;
pub type LetBinding = Spanned<LetBindingData>;
pub type Assignment = Spanned<AssignmentData>;
pub type Record = Spanned<Vec<Assignment>>;
pub type Expr = Spanned<ExprKind>;
pub type ExpressionBody = Spanned<ExpressionBodyData>;
pub type FromPipeline = Spanned<FromPipelineData>;
pub type Terminal = Spanned<TerminalKind>;
pub type OrderBy = Spanned<Vec<SortKey>>;
pub type SortKey = Spanned<SortKeyData>;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Document {
    pub dialect_span: Option<Range<usize>>,
    pub schema: Spanned<Schema>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Schema {
    pub name: Name,
    pub declarations: Vec<Decl>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DeclKind {
    Type {
        name: Name,
        ty: Type,
    },
    Opaque(Name),
    Table {
        name: Name,
        members: Vec<TableMember>,
    },
    Query {
        name: Name,
        parameters: Vec<TypedName>,
        result: Type,
        body: ExpressionBody,
    },
    Proc {
        name: Name,
        parameters: Vec<TypedName>,
        result: Option<Type>,
        body: Block,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TableMemberKind {
    Field(TypedNameData),
    Identity(Name),
    Unique(Vec<Name>),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TypedNameData {
    pub name: Name,
    pub ty: Type,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TypeKind {
    Named(Name),
    Ref(Name),
    Optional(Box<Type>),
    Seq(Box<Type>),
    Enum(Vec<Name>),
    Record(Vec<TypedName>),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StmtKind {
    Let(LetBindingData),
    Return(Option<Expr>),
    Assert(Expr),
    If {
        condition: Expr,
        then_block: Block,
        else_block: Option<Block>,
    },
    Call {
        name: Name,
        arguments: Vec<Expr>,
    },
    Insert(Insert),
    BulkInsert {
        table: Name,
        from: Box<FromPipeline>,
        record: Record,
    },
    Update {
        cardinality: Option<Spanned<Cardinality>>,
        target: Spanned<EditTarget>,
        selection: Selection,
        assignments: Vec<Assignment>,
    },
    Delete {
        cardinality: Option<Spanned<Cardinality>>,
        target: Spanned<EditTarget>,
        selection: Selection,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LetBindingData {
    pub name: Name,
    pub ty: Option<Type>,
    pub value: Expr,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Insert {
    pub table: Name,
    pub value: Box<Expr>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EditTarget {
    pub binding: Option<Name>,
    pub table: Name,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AssignmentData {
    pub field: Name,
    pub value: Expr,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExpressionBodyData {
    pub bindings: Vec<LetBinding>,
    pub result: Expr,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ExprKind {
    Name(Name),
    /// Unsigned decimal digits with separators removed. Bounds are checked during resolution.
    Integer(String),
    /// Decoded UTF-8 text, including any NUL bytes from source escapes.
    Text(String),
    Bool(bool),
    None,
    Group(Box<ExpressionBody>),
    Record(Vec<Assignment>),
    List(Vec<Expr>),
    Cast {
        ty: Type,
        operand: Box<Expr>,
    },
    Field {
        base: Box<Expr>,
        name: Name,
    },
    Call {
        callee: Box<Expr>,
        arguments: Vec<Expr>,
    },
    Index {
        base: Box<Expr>,
        index: Box<Expr>,
    },
    Unary {
        operator: Spanned<UnaryOp>,
        operand: Box<Expr>,
    },
    Binary {
        operator: Spanned<BinaryOp>,
        left: Box<Expr>,
        right: Box<Expr>,
    },
    If {
        condition: Box<Expr>,
        then_expr: Box<Expr>,
        else_expr: Box<Expr>,
    },
    Exists(Box<Expr>),
    Insert(Insert),
    Pipeline(Box<Pipeline>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UnaryOp {
    Not,
    Negate,
    Require,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BinaryOp {
    Or,
    And,
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
    In,
    Add,
    Subtract,
    Multiply,
    Divide,
    Remainder,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pipeline {
    pub from: FromPipeline,
    pub terminal: Terminal,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FromPipelineData {
    pub binding: Option<Name>,
    pub source: Expr,
    pub selection: Selection,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Selection {
    pub filter: Option<Box<Expr>>,
    pub order_by: Option<OrderBy>,
    pub limit: Option<Box<Expr>>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SortKeyData {
    pub value: Expr,
    pub direction: Option<Spanned<SortDirection>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SortDirection {
    Asc,
    Desc,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TerminalKind {
    Select {
        mode: Option<Spanned<SelectMode>>,
        value: Expr,
    },
    Take {
        cardinality: Option<Spanned<Cardinality>>,
        name: Name,
    },
    Insert {
        table: Name,
        record: Record,
    },
    Exists,
    Count,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SelectMode {
    Cardinality(Cardinality),
    First,
    Last,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cardinality {
    MaybeOne,
    JustOne,
    AtLeastOne,
}
