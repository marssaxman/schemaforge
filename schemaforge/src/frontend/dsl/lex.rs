use super::ParseError;
use logos::{Lexer, Logos};
use std::ops::Range;

#[derive(Debug, PartialEq, Logos)]
#[logos(skip r"[ \t\n]+|\r\n|//[^\n]*", error = LexProblem)]
pub(super) enum Kind {
    #[token("schema")]
    Schema,
    #[token("type")]
    Type,
    #[token("opaque")]
    Opaque,
    #[token("table")]
    Table,
    #[token("identity")]
    Identity,
    #[token("unique")]
    Unique,
    #[token("query")]
    Query,
    #[token("proc")]
    Proc,
    #[token("ref")]
    Ref,
    #[token("optional")]
    Optional,
    #[token("seq")]
    Seq,
    #[token("enum")]
    Enum,
    #[token("let")]
    Let,
    #[token("return")]
    Return,
    #[token("insert")]
    Insert,
    #[token("from")]
    From,
    #[token("in")]
    In,
    #[token("select")]
    Select,
    #[token("true")]
    True,
    #[token("false")]
    False,
    #[token("none")]
    None,

    #[token("assert")]
    Assert,
    #[token("if")]
    If,
    #[token("else")]
    Else,
    #[token("then")]
    Then,
    #[token("update")]
    Update,
    #[token("set")]
    Set,
    #[token("delete")]
    Delete,
    #[token("values")]
    Values,
    #[token("where")]
    Where,
    #[token("limit")]
    Limit,
    #[token("take")]
    Take,
    #[token("exists")]
    Exists,
    #[token("order")]
    Order,
    #[token("by")]
    By,
    #[token("asc")]
    Asc,
    #[token("desc")]
    Desc,
    #[token("maybe_one")]
    MaybeOne,
    #[token("just_one")]
    JustOne,
    #[token("at_least_one")]
    AtLeastOne,
    #[token("first")]
    First,
    #[token("last")]
    Last,
    #[token("or")]
    Or,
    #[token("and")]
    And,
    #[token("not")]
    Not,
    #[token("require")]
    Require,
    #[token("cast")]
    Cast,

    #[token("_", priority = 4)]
    Underscore,
    #[regex(r"[A-Za-z_][A-Za-z_0-9]*")]
    Identifier,
    #[regex(r"[0-9]+(_[0-9]+)*")]
    Integer,
    #[token("\"", lex_text)]
    Text(String),

    #[token(";")]
    Semicolon,
    #[token(":")]
    Colon,
    #[token(",")]
    Comma,
    #[token(".")]
    Dot,
    #[token("=")]
    Equals,
    #[token("->")]
    Arrow,
    #[token("<")]
    Less,
    #[token(">")]
    Greater,
    #[token(">=")]
    GreaterEqual,
    #[token("{")]
    OpenBrace,
    #[token("}")]
    CloseBrace,
    #[token("(")]
    OpenParen,
    #[token(")")]
    CloseParen,
    #[token("[")]
    OpenBracket,
    #[token("]")]
    CloseBracket,

    #[token("-")]
    Minus,
    #[token("+")]
    Plus,
    #[token("*")]
    Star,
    #[token("/")]
    Slash,
    #[token("%")]
    Percent,
    #[token("==")]
    EqualEqual,
    #[token("!=")]
    NotEqual,
    #[token("<=")]
    LessEqual,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) enum LexProblem {
    #[default]
    Unexpected,
    Spanned(ParseError),
}

impl From<ParseError> for LexProblem {
    fn from(error: ParseError) -> Self {
        Self::Spanned(error)
    }
}

pub(super) struct Token {
    pub kind: Kind,
    pub span: Range<usize>,
}

pub(super) fn lex(source: &str) -> Result<Vec<Token>, ParseError> {
    if source.starts_with('\u{feff}') {
        return Err(ParseError::new("leading UTF-8 BOM", 0..3));
    }

    let mut tokens: Vec<Token> = Vec::new();
    for (kind, span) in Kind::lexer(source).spanned() {
        let kind = match kind {
            Ok(kind) => kind,
            Err(LexProblem::Spanned(error)) => return Err(error),
            Err(LexProblem::Unexpected) => {
                let previous = tokens.last();
                return Err(unexpected_character(source, span.start, previous));
            }
        };
        if kind == Kind::Integer {
            let digits = &source[span.clone()];
            if digits.len() > 1 && digits.starts_with('0') {
                let message = if digits.contains('_') {
                    "leading zero in an integer literal after removing separators"
                } else {
                    "leading zero in an integer literal"
                };
                return Err(ParseError::new(message, span));
            }
        }
        tokens.push(Token { kind, span });
    }
    Ok(tokens)
}

fn unexpected_character(
    source: &str,
    start: usize,
    previous: Option<&Token>,
) -> ParseError {
    let ch = source[start..]
        .chars()
        .next()
        .expect("lexer error has a character");
    let message = match ch {
        '\r' => "lone CR between tokens",
        '\u{0b}' => "vertical tab between tokens",
        '\u{0c}' => "form feed between tokens",
        ch if ch.is_whitespace() => "non-ASCII whitespace between tokens",
        ch if !ch.is_ascii()
            && previous.is_some_and(|token| {
                token.kind == Kind::Identifier && token.span.end == start
            }) =>
        {
            "non-ASCII character in identifier"
        }
        _ => "unexpected character",
    };
    ParseError::new(message, start..start + ch.len_utf8())
}

fn lex_text(lexer: &mut Lexer<'_, Kind>) -> Result<String, LexProblem> {
    let quote = lexer.span();
    let mut chars = lexer.remainder().char_indices().peekable();
    let mut text = String::new();
    while let Some((offset, ch)) = chars.next() {
        let at = quote.end + offset;
        match ch {
            '"' => {
                lexer.bump(offset + 1);
                return Ok(text);
            }
            '\n' | '\r' => {
                return Err(string_line_break(lexer.source(), at).into());
            }
            '\\' => {
                let Some((offset, escaped)) = chars.next() else {
                    break;
                };
                let end = quote.end + offset + escaped.len_utf8();
                let decoded = match escaped {
                    '\\' | '"' => escaped,
                    'n' => '\n',
                    'r' => '\r',
                    't' => '\t',
                    '0' if matches!(chars.peek(), Some((_, '0'..='7'))) => {
                        return Err(ParseError::new(
                            "a digit from 0 to 7 follows the NUL escape",
                            at..end + 1,
                        )
                        .into());
                    }
                    '0' => '\0',
                    '\n' | '\r' => {
                        return Err(
                            string_line_break(lexer.source(), end - 1).into()
                        );
                    }
                    _ => {
                        return Err(ParseError::new(
                            "unknown string escape",
                            at..end,
                        )
                        .into());
                    }
                };
                text.push(decoded);
            }
            ch => text.push(ch),
        }
    }
    Err(ParseError::new(
        "unterminated string literal",
        quote.start..lexer.source().len(),
    )
    .into())
}

fn string_line_break(source: &str, start: usize) -> ParseError {
    let width = if source[start..].starts_with("\r\n") {
        2
    } else {
        1
    };
    ParseError::new("line break in a string literal", start..start + width)
}
