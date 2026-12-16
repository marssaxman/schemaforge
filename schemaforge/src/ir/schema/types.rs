use std::fmt;
use std::ops::{Range, RangeInclusive};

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
    Opaque(DeclId),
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
    pub(crate) fn integer_range(self) -> Option<RangeInclusive<i128>> {
        Some(match self {
            Self::I8 => i8::MIN.into()..=i8::MAX.into(),
            Self::I16 => i16::MIN.into()..=i16::MAX.into(),
            Self::I32 => i32::MIN.into()..=i32::MAX.into(),
            Self::I64 => i64::MIN.into()..=i64::MAX.into(),
            Self::U8 => 0..=u8::MAX.into(),
            Self::U16 => 0..=u16::MAX.into(),
            Self::U32 => 0..=u32::MAX.into(),
            Self::U64 => 0..=u64::MAX.into(),
            Self::Text | Self::Bool => return None,
        })
    }
}

/// Binding records field names. Type checking resolves them to field IDs.
pub trait ExpressionType {
    type Field: Clone + std::fmt::Debug + PartialEq + Eq;
}

impl ExpressionType for () {
    type Field = String;
}

impl ExpressionType for Type {
    type Field = FieldId;
}

/// The bound form uses the same operation tree with empty expression type slots.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SchemaIr<T: ExpressionType = Type> {
    pub name: Name,
    pub span: Option<Range<usize>>,
    pub declarations: Vec<Spanned<Declaration<T>>>,
}

impl<T: ExpressionType> SchemaIr<T> {
    pub fn declaration(&self, id: DeclId) -> Option<&Spanned<Declaration<T>>> {
        self.declarations.iter().find(|decl| decl.value.id == id)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Declaration<T: ExpressionType = Type> {
    pub id: DeclId,
    pub name: Name,
    pub kind: DeclKind<T>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DeclKind<T: ExpressionType = Type> {
    Record(Vec<Spanned<Field>>),
    Enum(Vec<Name>),
    /// A distinct named type with its immediate defining type.
    Specialization(Spanned<Type>),
    Opaque,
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
pub struct Binding<T = Type> {
    pub id: LocalId,
    pub name: Name,
    pub ty: Spanned<T>,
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
pub struct ExpressionBody<V> {
    pub bindings: Vec<Spanned<Let<V>>>,
    pub result: Box<V>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Rows<V> {
    pub source: Box<Spanned<Scan>>,
    pub filter: Option<Box<V>>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Selection<V, T = Type> {
    pub source: Box<Spanned<SelectSource<V, T>>>,
    pub filter: Option<Box<V>>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OrderKey<V> {
    pub value: Box<V>,
    pub descending: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum First<V> {
    ByKeys(Vec<Spanned<OrderKey<V>>>),
    InSequence(Spanned<SequenceEnd>),
}

impl<V> First<V> {
    pub(crate) fn keys(&self) -> &[Spanned<OrderKey<V>>] {
        match self {
            Self::ByKeys(keys) => keys,
            Self::InSequence(_) => &[],
        }
    }

    pub(crate) fn try_map_keys<U, E>(
        &self,
        map: impl FnMut(&Spanned<OrderKey<V>>) -> Result<Spanned<OrderKey<U>>, E>,
    ) -> Result<First<U>, E> {
        Ok(match self {
            Self::ByKeys(keys) => {
                First::ByKeys(keys.iter().map(map).collect::<Result<_, E>>()?)
            }
            Self::InSequence(end) => First::InSequence(end.clone()),
        })
    }

    pub(crate) fn check_source(
        &self,
        sequence: bool,
    ) -> Result<(), Diagnostic> {
        match self {
            Self::ByKeys(keys) if keys.is_empty() => Err(Diagnostic::new(
                "ordered selection requires a sort key",
                &None,
            )),
            Self::InSequence(end) if !sequence => Err(Diagnostic::new(
                "selection in sequence order requires a sequence source",
                &end.span,
            )),
            _ => Ok(()),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SequenceEnd {
    Front,
    Back,
}

pub type Block<S> = Spanned<Vec<Spanned<S>>>;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Branch<V, S> {
    pub condition: V,
    pub then_block: Block<S>,
    pub else_block: Option<Block<S>>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Call<V> {
    pub procedure: Spanned<DeclId>,
    pub arguments: Vec<V>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Take<V> {
    pub rows: Rows<V>,
    pub maybe_one: Option<Spanned<()>>,
    pub order: Vec<Spanned<OrderKey<V>>>,
}

impl<V> Take<V> {
    pub(crate) fn result_type(&self) -> Type {
        let row = Box::new(Type::Row(self.rows.source.value.table.value));
        if self.maybe_one.is_some() {
            Type::Optional(row)
        } else {
            Type::Seq(row)
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Update<V, W> {
    pub rows: Rows<V>,
    pub order: Vec<Spanned<OrderKey<V>>>,
    pub limit: Option<Limit<V>>,
    pub just_one: Option<Spanned<()>>,
    pub fields: Vec<Spanned<W>>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Limit<V> {
    Literal(Spanned<i128>),
    Value(Box<V>),
}

impl<V> Limit<V> {
    pub(crate) fn try_map<U, E>(
        &self,
        map: impl FnOnce(&V) -> Result<U, E>,
    ) -> Result<Limit<U>, E> {
        Ok(match self {
            Self::Literal(value) => Limit::Literal(value.clone()),
            Self::Value(value) => Limit::Value(Box::new(map(value)?)),
        })
    }

    pub(crate) fn verify(
        &self,
        check_value: impl FnOnce(&V) -> Result<(), Diagnostic>,
    ) -> Result<(), Diagnostic> {
        match self {
            Self::Literal(value) => {
                Literal::from_integer(value.value).ok_or_else(|| {
                    Diagnostic::new(
                        "integer literal exceeds u64 magnitude",
                        &value.span,
                    )
                })?;
                Ok(())
            }
            Self::Value(value) => check_value(value),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BulkInsert<V, I, T = Type> {
    pub source: SelectSource<V, T>,
    pub filter: Option<Box<V>>,
    pub insert: I,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SelectSource<V, T = Type> {
    Table(Scan),
    Sequence {
        value: Box<V>,
        binding: Option<Spanned<Binding<T>>>,
    },
}

impl<V> SelectSource<V> {
    pub(crate) fn binding(&self) -> Option<&Spanned<Binding>> {
        match self {
            Self::Table(scan) => scan.binding.as_ref(),
            Self::Sequence { binding, .. } => binding.as_ref(),
        }
    }

    pub(crate) fn try_map<U, E>(
        &self,
        map: impl FnOnce(&V) -> Result<U, E>,
    ) -> Result<SelectSource<U>, E> {
        Ok(match self {
            Self::Table(scan) => SelectSource::Table(scan.clone()),
            Self::Sequence { value, binding } => SelectSource::Sequence {
                value: Box::new(map(value)?),
                binding: binding.clone(),
            },
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Compute<V> {
    Equal(Box<V>, Box<V>),
    NotEqual(Box<V>, Box<V>),
    In(Box<V>, Box<V>),
    Add(Box<V>, Box<V>),
    Not(Box<V>),
    Some(Box<V>),
    Specialize {
        target: Spanned<DeclId>,
        value: Box<V>,
    },
    EnumMember {
        enumeration: Spanned<DeclId>,
        member: Name,
    },
    Greater(Box<V>, Box<V>),
    GreaterEqual(Box<V>, Box<V>),
    Less(Box<V>, Box<V>),
    LessEqual(Box<V>, Box<V>),
    Subtract(Box<V>, Box<V>),
    Or(Box<V>, Box<V>),
    And(Box<V>, Box<V>),
    If(Box<V>, Box<V>, Box<V>),
    Exists(Box<V>),
    CountSequence(Box<V>),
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
            Self::NotEqual(a, b) => {
                Compute::NotEqual(Box::new(map(a)?), Box::new(map(b)?))
            }
            Self::In(a, b) => Compute::In(Box::new(map(a)?), Box::new(map(b)?)),
            Self::Add(a, b) => {
                Compute::Add(Box::new(map(a)?), Box::new(map(b)?))
            }
            Self::Not(value) => Compute::Not(Box::new(map(value)?)),
            Self::Some(value) => Compute::Some(Box::new(map(value)?)),
            Self::Specialize { target, value } => Compute::Specialize {
                target: target.clone(),
                value: Box::new(map(value)?),
            },
            Self::EnumMember {
                enumeration,
                member,
            } => Compute::EnumMember {
                enumeration: enumeration.clone(),
                member: member.clone(),
            },
            Self::Greater(a, b) => {
                Compute::Greater(Box::new(map(a)?), Box::new(map(b)?))
            }
            Self::GreaterEqual(a, b) => {
                Compute::GreaterEqual(Box::new(map(a)?), Box::new(map(b)?))
            }
            Self::Less(a, b) => {
                Compute::Less(Box::new(map(a)?), Box::new(map(b)?))
            }
            Self::LessEqual(a, b) => {
                Compute::LessEqual(Box::new(map(a)?), Box::new(map(b)?))
            }
            Self::Subtract(a, b) => {
                Compute::Subtract(Box::new(map(a)?), Box::new(map(b)?))
            }
            Self::Or(a, b) => Compute::Or(Box::new(map(a)?), Box::new(map(b)?)),
            Self::And(a, b) => {
                Compute::And(Box::new(map(a)?), Box::new(map(b)?))
            }
            Self::If(a, b, c) => Compute::If(
                Box::new(map(a)?),
                Box::new(map(b)?),
                Box::new(map(c)?),
            ),
            Self::Require(value) => Compute::Require(Box::new(map(value)?)),
            Self::Exists(value) => Compute::Exists(Box::new(map(value)?)),
            Self::CountSequence(value) => {
                Compute::CountSequence(Box::new(map(value)?))
            }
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
            Self::Equal(a, b)
            | Self::NotEqual(a, b)
            | Self::In(a, b)
            | Self::Add(a, b)
            | Self::Greater(a, b)
            | Self::GreaterEqual(a, b)
            | Self::Less(a, b)
            | Self::LessEqual(a, b)
            | Self::Subtract(a, b)
            | Self::And(a, b)
            | Self::Or(a, b) => vec![a, b],
            Self::If(a, b, c) => vec![a, b, c],
            Self::Require(value)
            | Self::Exists(value)
            | Self::CountSequence(value)
            | Self::Not(value)
            | Self::Some(value)
            | Self::Specialize { value, .. } => vec![value],
            Self::EnumMember { .. } => vec![],
            Self::QueryCall { arguments, .. } => arguments.iter().collect(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Statement<T: ExpressionType = Type> {
    Let(Let<Expr<T>>),
    If(Branch<Expr<T>, Self>),
    Assert(Expr<T>),
    Call(Call<Expr<T>>),
    Insert(Insert<T>),
    BulkInsert(BulkInsert<Expr<T>, Insert<T>, T>),
    Update(Update<Expr<T>, Assignment<T>>),
    Delete {
        rows: Rows<Expr<T>>,
        just_one: Option<Spanned<()>>,
    },
    Return(Option<Expr<T>>),
}

pub type Expr<T = Type> = Spanned<Expression<T>>;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Expression<T: ExpressionType = Type> {
    pub ty: T,
    pub kind: ExprKind<T>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ExprKind<T: ExpressionType = Type> {
    Local(LocalId),
    Body(ExpressionBody<Expr<T>>),
    Field {
        base: Box<Expr<T>>,
        field: Spanned<T::Field>,
    },
    Literal(Literal),
    Compute(Compute<Expr<T>>),
    Construct {
        record: Spanned<DeclId>,
        fields: Vec<Spanned<Assignment<T>>>,
    },
    Select {
        source: Box<Spanned<SelectSource<Expr<T>, T>>>,
        filter: Option<Box<Expr<T>>>,
        maybe_one: Option<Spanned<()>>,
        first: Option<First<Expr<T>>>,
        order: Vec<Spanned<OrderKey<Expr<T>>>>,
        projection: Box<Expr<T>>,
        terminal_span: Option<Range<usize>>,
    },
    Count(Selection<Expr<T>, T>),
    ExistsRows(Selection<Expr<T>, T>),
    Take(Take<Expr<T>>),
    Insert(Insert<T>),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Literal {
    Integer(u64),
    NegativeInteger(u64),
    Text(String),
    Bool(bool),
    None,
}

impl Literal {
    pub(crate) fn from_integer(value: i128) -> Option<Self> {
        let magnitude = u64::try_from(value.unsigned_abs()).ok()?;
        Some(if value < 0 {
            Self::NegativeInteger(magnitude)
        } else {
            Self::Integer(magnitude)
        })
    }

    pub(crate) fn integer_value(&self) -> Option<i128> {
        match self {
            Self::Integer(magnitude) => Some(i128::from(*magnitude)),
            Self::NegativeInteger(magnitude) => Some(-i128::from(*magnitude)),
            Self::Text(_) | Self::Bool(_) | Self::None => None,
        }
    }

    pub(crate) fn fits_type(&self, ty: &Type) -> bool {
        match (self, ty) {
            (Self::None, Type::Optional(_))
            | (Self::Bool(_), Type::Scalar(Scalar::Bool))
            | (Self::Text(_), Type::Scalar(Scalar::Text)) => true,
            (_, Type::Scalar(scalar)) => self
                .integer_value()
                .zip(scalar.integer_range())
                .is_some_and(|(value, range)| range.contains(&value)),
            _ => false,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Scan {
    pub table: Spanned<DeclId>,
    pub binding: Option<Spanned<Binding>>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Insert<T: ExpressionType = Type> {
    pub table: Spanned<DeclId>,
    pub fields: Vec<Spanned<Assignment<T>>>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Assignment<T: ExpressionType = Type> {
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
