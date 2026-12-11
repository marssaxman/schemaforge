use std::fmt;
use std::ops::Range;

use crate::ir::ast::{Name, Spanned};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct DeclId(pub u32);

/// A field ID is scoped to its record or table.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct FieldId(pub u32);

/// A local ID is scoped to its query or proc.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct LocalId(pub u32);

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Type {
    Scalar(Scalar),
    Named(DeclId),
    Row(DeclId),
    Ref(DeclId),
    Seq(Box<Type>),
    Optional(Box<Type>),
}

macro_rules! scalars {
    ($($kind:ident => $name:literal),+ $(,)?) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub enum Scalar { $($kind,)+ }

        impl Scalar {
            pub fn from_name(name: &str) -> Option<Self> {
                match name {
                    $($name => Some(Self::$kind),)+
                    _ => None,
                }
            }

            pub fn name(self) -> &'static str {
                match self {
                    $(Self::$kind => $name,)+
                }
            }
        }
    };
}

scalars! {
    Text => "text", Bool => "bool",
    I8 => "i8", I16 => "i16", I32 => "i32", I64 => "i64",
    U8 => "u8", U16 => "u16", U32 => "u32", U64 => "u64",
}

impl Scalar {
    pub(crate) fn max_unsigned_literal(self) -> Option<u64> {
        Some(match self {
            Self::I8 => i8::MAX as u64,
            Self::I16 => i16::MAX as u64,
            Self::I32 => i32::MAX as u64,
            Self::I64 => i64::MAX as u64,
            Self::U8 => u8::MAX.into(),
            Self::U16 => u16::MAX.into(),
            Self::U32 => u32::MAX.into(),
            Self::U64 => u64::MAX,
            Self::Text | Self::Bool => return None,
        })
    }
}

/// The bound form uses the same operation tree with empty expression type slots.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SchemaIr<T = Type> {
    pub name: Name,
    pub span: Option<Range<usize>>,
    pub declarations: Vec<Spanned<Declaration<T>>>,
}

impl<T> SchemaIr<T> {
    pub fn declaration(&self, id: DeclId) -> Option<&Spanned<Declaration<T>>> {
        self.declarations.iter().find(|decl| decl.value.id == id)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Declaration<T = Type> {
    pub id: DeclId,
    pub name: Name,
    pub kind: DeclKind<T>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DeclKind<T = Type> {
    Record(Vec<Spanned<Field>>),
    Table(Table),
    Proc {
        parameters: Vec<Spanned<Binding>>,
        result: Option<Spanned<Type>>,
        body: Spanned<Vec<Spanned<Statement<T>>>>,
    },
    Query {
        parameters: Vec<Spanned<Binding>>,
        result: Spanned<Type>,
        body: Expr<T>,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Field {
    pub id: FieldId,
    pub name: Name,
    pub ty: Spanned<Type>,
    pub identity: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Binding {
    pub id: LocalId,
    pub name: Name,
    pub ty: Spanned<Type>,
}

pub type Unique<K> = Spanned<Vec<Spanned<K>>>;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Table {
    pub fields: Vec<Spanned<Field>>,
    pub unique: Vec<Unique<FieldId>>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Let<V> {
    pub id: LocalId,
    pub name: Name,
    pub annotation: Option<Spanned<Type>>,
    pub value: V,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Rows<V> {
    pub source: Box<Spanned<Scan>>,
    pub filter: Option<Box<V>>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Compute<V> {
    Equal(Box<V>, Box<V>),
    Or(Box<V>, Box<V>),
    If(Box<V>, Box<V>, Box<V>),
    Require(Box<V>),
    QueryCall {
        query: Spanned<DeclId>,
        arguments: Vec<V>,
    },
}

impl<V> Compute<V> {
    pub(crate) fn try_map<U, E>(
        &self,
        mut map: impl FnMut(&V) -> Result<U, E>,
    ) -> Result<Compute<U>, E> {
        Ok(match self {
            Self::Equal(a, b) => {
                Compute::Equal(Box::new(map(a)?), Box::new(map(b)?))
            }
            Self::Or(a, b) => Compute::Or(Box::new(map(a)?), Box::new(map(b)?)),
            Self::If(a, b, c) => Compute::If(
                Box::new(map(a)?),
                Box::new(map(b)?),
                Box::new(map(c)?),
            ),
            Self::Require(value) => Compute::Require(Box::new(map(value)?)),
            Self::QueryCall { query, arguments } => Compute::QueryCall {
                query: query.clone(),
                arguments: arguments
                    .iter()
                    .map(map)
                    .collect::<Result<_, _>>()?,
            },
        })
    }

    pub(crate) fn inputs(&self) -> Vec<&V> {
        match self {
            Self::Equal(a, b) | Self::Or(a, b) => vec![a, b],
            Self::If(a, b, c) => vec![a, b, c],
            Self::Require(value) => vec![value],
            Self::QueryCall { arguments, .. } => arguments.iter().collect(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Statement<T = Type> {
    Let(Let<Expr<T>>),
    Insert(Insert<T>),
    Update {
        rows: Rows<Expr<T>>,
        fields: Vec<Spanned<Assignment<T>>>,
    },
    Return(Option<Expr<T>>),
}

pub type Expr<T = Type> = Spanned<Expression<T>>;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Expression<T = Type> {
    pub ty: T,
    pub kind: ExprKind<T>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ExprKind<T = Type> {
    Local(LocalId),
    Field {
        base: Box<Expr<T>>,
        field: Spanned<FieldId>,
    },
    Literal(Literal),
    Compute(Compute<Expr<T>>),
    Construct {
        record: Spanned<DeclId>,
        fields: Vec<Spanned<Assignment<T>>>,
    },
    Select {
        source: Box<Spanned<Scan>>,
        filter: Option<Box<Expr<T>>>,
        maybe_one: Option<Spanned<()>>,
        projection: Box<Expr<T>>,
        terminal_span: Option<Range<usize>>,
    },
    Count(Rows<Expr<T>>),
    Insert(Insert<T>),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Literal {
    Integer(u64),
    Text(String),
    Bool(bool),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Scan {
    pub table: Spanned<DeclId>,
    pub binding: Option<Spanned<Binding>>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Insert<T = Type> {
    pub table: Spanned<DeclId>,
    pub fields: Vec<Spanned<Assignment<T>>>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Assignment<T = Type> {
    pub field: Spanned<FieldId>,
    pub value: Expr<T>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Diagnostic {
    pub message: String,
    pub span: Option<Range<usize>>,
    pub related: Option<Range<usize>>,
}

impl Diagnostic {
    pub(crate) fn new(
        message: impl Into<String>,
        span: &Option<Range<usize>>,
    ) -> Self {
        Self {
            message: message.into(),
            span: span.clone(),
            related: None,
        }
    }

    pub(crate) fn with_related(mut self, span: &Option<Range<usize>>) -> Self {
        self.related = span.clone();
        self
    }
}

impl fmt::Display for Diagnostic {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)?;
        if let Some(span) = &self.span {
            write!(f, " at byte {}..{}", span.start, span.end)?;
        }
        if let Some(span) = &self.related {
            write!(
                f,
                " (related declaration at byte {}..{})",
                span.start, span.end
            )?;
        }
        Ok(())
    }
}

impl std::error::Error for Diagnostic {}
