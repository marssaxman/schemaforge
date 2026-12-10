mod read;
mod write;

pub use read::parse_kdl;
pub use write::print_kdl;

use super::{BinaryOp, Cardinality, SelectMode, SortDirection, UnaryOp};

const DIALECT: i64 = 1;

trait Token: Copy {
    fn spelling(self) -> &'static str;
    fn from_spelling(value: &str) -> Option<Self>;
}

macro_rules! tokens {
    ($kind:ident { $($variant:ident => $spelling:literal),+ $(,)? }) => {
        impl Token for $kind {
            fn spelling(self) -> &'static str {
                match self {
                    $(Self::$variant => $spelling,)+
                }
            }

            fn from_spelling(value: &str) -> Option<Self> {
                match value {
                    $($spelling => Some(Self::$variant),)+
                    _ => None,
                }
            }
        }
    };
}

tokens!(UnaryOp { Not => "not", Negate => "-", Require => "require" });
tokens!(BinaryOp {
    Or => "or",
    And => "and",
    Eq => "==",
    Ne => "!=",
    Lt => "<",
    Le => "<=",
    Gt => ">",
    Ge => ">=",
    In => "in",
    Add => "+",
    Subtract => "-",
    Multiply => "*",
    Divide => "/",
    Remainder => "%",
});
tokens!(SortDirection { Asc => "asc", Desc => "desc" });
tokens!(Cardinality {
    MaybeOne => "maybe_one",
    JustOne => "just_one",
    AtLeastOne => "at_least_one",
});

impl Token for SelectMode {
    fn spelling(self) -> &'static str {
        match self {
            Self::Cardinality(value) => value.spelling(),
            Self::First => "first",
            Self::Last => "last",
        }
    }

    fn from_spelling(value: &str) -> Option<Self> {
        match value {
            "first" => Some(Self::First),
            "last" => Some(Self::Last),
            _ => Cardinality::from_spelling(value).map(Self::Cardinality),
        }
    }
}
