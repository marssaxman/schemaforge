//! Parser for Schemaforge source.

mod lex;

use crate::ir::ast::*;
use lex::{lex, Kind, Token};
use std::fmt;
use std::ops::Range;
use std::vec::IntoIter;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParseError {
    pub message: String,
    pub span: Range<usize>,
}

impl ParseError {
    fn new(message: impl Into<String>, span: Range<usize>) -> Self {
        Self {
            message: message.into(),
            span,
        }
    }
}

impl fmt::Display for ParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{} at byte {}..{}",
            self.message, self.span.start, self.span.end
        )
    }
}

impl std::error::Error for ParseError {}

pub fn format_parse_error(source: &str, error: &ParseError) -> String {
    super::diagnostic::format_spanned_error(
        "parse error",
        source,
        &error.message,
        &error.span,
    )
}

/// Parse a schema from its original source bytes.
pub fn parse_file(source: impl AsRef<[u8]>) -> Result<Document, ParseError> {
    let source = decode_utf8(source.as_ref())?;
    let tokens = lex(source)?;
    Parser {
        source,
        tokens: tokens.into_iter(),
        previous_end: 0,
    }
    .document()
}

pub(super) fn decode_utf8(source: &[u8]) -> Result<&str, ParseError> {
    std::str::from_utf8(source).map_err(|error| {
        let start = error.valid_up_to();
        match error.error_len() {
            Some(len) => ParseError::new("invalid UTF-8", start..start + len),
            None => ParseError::new(
                "incomplete UTF-8 sequence",
                start..source.len(),
            ),
        }
    })
}

struct Parser<'src> {
    source: &'src str,
    tokens: IntoIter<Token>,
    previous_end: usize,
}

impl Parser<'_> {
    fn document(mut self) -> Result<Document, ParseError> {
        let dialect_span = self.dialect_header()?;
        let start = self.position();
        let missing_schema = if self.peek().is_none() {
            "expected the schema declaration at end of input"
        } else {
            "expected the schema declaration after the dialect header"
        };
        self.expect(&Kind::Schema, missing_schema)?;
        let name = self.name("expected an identifier for the schema name")?;
        self.expect(
            &Kind::Semicolon,
            "expected a semicolon after the schema name",
        )?;

        let mut declarations = Vec::new();
        while self.peek().is_some() {
            declarations.push(self.declaration()?);
        }
        Ok(Document {
            dialect_span: Some(dialect_span),
            schema: self.spanned(start, Schema { name, declarations }),
        })
    }

    fn dialect_header(&mut self) -> Result<Range<usize>, ParseError> {
        let start = self.position();
        if !self.at(&Kind::Identifier) || self.text() != "dialect" {
            return Err(self.error("expected the dialect header"));
        }
        self.bump();
        let version =
            self.expect(&Kind::Integer, "expected an integer dialect version")?;
        let number = &self.source[version.span.clone()];
        if number != "1" {
            return Err(ParseError::new(
                format!("unsupported dialect {number}, supported dialect is 1"),
                version.span,
            ));
        }
        let terminator = self.expect(
            &Kind::Semicolon,
            "expected a semicolon after the dialect header",
        )?;
        Ok(start..terminator.span.end)
    }

    fn declaration(&mut self) -> Result<Decl, ParseError> {
        let start = self.position();
        let Some(token) = self.peek() else {
            return Err(self.error("expected a declaration"));
        };
        let kind = match token.kind {
            Kind::Type => self.type_declaration()?,
            Kind::Opaque => self.opaque_declaration()?,
            Kind::Table => self.table_declaration()?,
            Kind::Query => self.query_declaration()?,
            Kind::Proc => self.proc_declaration()?,
            Kind::Schema => {
                return Err(self.error("unexpected second schema declaration"))
            }
            _ => return Err(self.error("expected a declaration")),
        };
        Ok(self.spanned(start, kind))
    }

    fn type_declaration(&mut self) -> Result<DeclKind, ParseError> {
        self.bump();
        let name = self.name("expected a type name")?;
        self.expect(&Kind::Equals, "expected = after the type name")?;
        let ty = self.ty()?;
        if self.peek().is_none() {
            return Err(self.error("expected a semicolon after the type declaration at end of input"));
        }
        self.expect(
            &Kind::Semicolon,
            "expected a semicolon after the type declaration",
        )?;
        Ok(DeclKind::Type { name, ty })
    }

    fn opaque_declaration(&mut self) -> Result<DeclKind, ParseError> {
        self.bump();
        let name = self.name("expected an opaque type name")?;
        self.expect(
            &Kind::Semicolon,
            "expected a semicolon after the opaque declaration",
        )?;
        Ok(DeclKind::Opaque(name))
    }

    fn table_declaration(&mut self) -> Result<DeclKind, ParseError> {
        self.bump();
        let name = self.name("expected a table name")?;
        self.expect(
            &Kind::OpenBrace,
            "expected an opening brace after the table name",
        )?;
        let members = self.comma_list(
            &Kind::CloseBrace,
            "expected a comma or closing brace after the table member",
            Self::table_member,
        )?;
        if self.at(&Kind::Semicolon) {
            return Err(
                self.error("unexpected semicolon after the table declaration")
            );
        }
        Ok(DeclKind::Table { name, members })
    }

    fn table_member(&mut self) -> Result<TableMember, ParseError> {
        let start = self.position();
        let kind = if self.eat(&Kind::Identity) {
            TableMemberKind::Identity(self.name("expected an identity name")?)
        } else if self.eat(&Kind::Unique) {
            self.expect(
                &Kind::OpenParen,
                "expected an opening parenthesis after unique",
            )?;
            if self.at(&Kind::CloseParen) {
                return Err(self.error(
                    "expected at least one field name in a unique declaration",
                ));
            }
            TableMemberKind::Unique(self.comma_list(
                &Kind::CloseParen,
                "expected a comma or closing parenthesis after the unique field name",
                |parser| parser.name("expected a unique field name"),
            )?)
        } else {
            TableMemberKind::Field(self.typed_name()?.value)
        };
        Ok(self.spanned(start, kind))
    }

    fn query_declaration(&mut self) -> Result<DeclKind, ParseError> {
        self.bump();
        let name = self.name("expected a query name")?;
        let parameters = self.parameters()?;
        if self.at(&Kind::Minus) {
            return Err(self.error(
                "expected the contiguous -> token for the query result",
            ));
        }
        self.expect(&Kind::Arrow, "expected a query result beginning with ->")?;
        let result = self.ty()?;
        self.expect(
            &Kind::OpenBrace,
            "expected an opening brace for the query body",
        )?;
        let body = self.expression_body(
            &Kind::CloseBrace,
            "expected a result expression in the query body",
            "unexpected semicolon after the query result expression",
            "expected the closing brace after the query result expression",
        )?;
        Ok(DeclKind::Query {
            name,
            parameters,
            result,
            body,
        })
    }

    fn proc_declaration(&mut self) -> Result<DeclKind, ParseError> {
        self.bump();
        let name = self.name("expected a proc name")?;
        let parameters = self.parameters()?;
        let result = if self.eat(&Kind::Arrow) {
            if self.at(&Kind::Semicolon) {
                return Err(self.error("expected a result type after ->"));
            }
            Some(self.ty()?)
        } else {
            None
        };
        let body = self.block()?;
        Ok(DeclKind::Proc {
            name,
            parameters,
            result,
            body,
        })
    }

    fn parameters(&mut self) -> Result<Vec<TypedName>, ParseError> {
        self.expect(
            &Kind::OpenParen,
            "expected an opening parenthesis for parameters",
        )?;
        self.comma_list(
            &Kind::CloseParen,
            "expected a comma or closing parenthesis after the parameter",
            Self::typed_name,
        )
    }

    fn typed_name(&mut self) -> Result<TypedName, ParseError> {
        let start = self.position();
        let name = self.name("expected a name")?;
        self.expect(&Kind::Colon, "expected a colon after the name")?;
        let ty = self.ty()?;
        Ok(self.spanned(start, TypedNameData { name, ty }))
    }

    fn ty(&mut self) -> Result<Type, ParseError> {
        let start = self.position();
        let kind = match self.peek().map(|token| &token.kind) {
            Some(Kind::Identifier) => {
                TypeKind::Named(self.name("expected a type name")?)
            }
            Some(Kind::Ref) => {
                self.bump();
                self.expect(&Kind::Less, "expected < after ref")?;
                if matches!(
                    self.peek().map(|token| &token.kind),
                    Some(
                        Kind::Ref
                            | Kind::Optional
                            | Kind::Seq
                            | Kind::Enum
                            | Kind::OpenBrace
                    )
                ) {
                    return Err(self.error("expected a table identifier in ref, found a type constructor"));
                }
                let name = self.name("expected a table identifier in ref")?;
                self.type_close("expected > after the reference table")?;
                TypeKind::Ref(name)
            }
            Some(Kind::Optional) => {
                self.bump();
                TypeKind::Optional(Box::new(self.element_type(
                    "expected < after optional",
                    "expected a type argument in optional",
                    "expected > after the optional element type",
                )?))
            }
            Some(Kind::Seq) => {
                self.bump();
                TypeKind::Seq(Box::new(self.element_type(
                    "expected < after seq",
                    "expected a type argument in seq",
                    "expected > after the sequence element type",
                )?))
            }
            Some(Kind::Enum) => {
                self.bump();
                self.expect(
                    &Kind::OpenParen,
                    "expected an opening parenthesis after enum",
                )?;
                if self.at(&Kind::CloseParen) {
                    return Err(self.error("expected at least one enum member"));
                }
                TypeKind::Enum(self.comma_list(
                    &Kind::CloseParen,
                    "expected a comma or closing parenthesis after the enum member",
                    |parser| parser.name("expected an enum member"),
                )?)
            }
            Some(Kind::OpenBrace) => {
                self.bump();
                TypeKind::Record(self.comma_list(
                    &Kind::CloseBrace,
                    "expected a comma or closing brace after the record field",
                    Self::typed_name,
                )?)
            }
            _ => return Err(self.error("expected a type")),
        };
        Ok(self.spanned(start, kind))
    }

    fn element_type(
        &mut self,
        open: &str,
        missing: &str,
        close: &str,
    ) -> Result<Type, ParseError> {
        self.expect(&Kind::Less, open)?;
        if self.at(&Kind::Greater) {
            return Err(self.error(missing));
        }
        let ty = self.ty()?;
        self.type_close(close)?;
        Ok(ty)
    }

    fn type_close(&mut self, expected: &str) -> Result<(), ParseError> {
        if self.at(&Kind::GreaterEqual) {
            return Err(
                self.error("expected > to close the type, found the >= token")
            );
        }
        self.expect(&Kind::Greater, expected)?;
        Ok(())
    }

    fn block(&mut self) -> Result<Block, ParseError> {
        let start = self
            .expect(
                &Kind::OpenBrace,
                "expected an opening brace for the proc block",
            )?
            .span
            .start;
        let mut statements = Vec::new();
        while !self.eat(&Kind::CloseBrace) {
            if self.peek().is_none() {
                return Err(
                    self.error("expected a closing brace at end of input")
                );
            }
            statements.push(self.statement()?);
        }
        Ok(self.spanned(start, statements))
    }

    fn statement(&mut self) -> Result<Stmt, ParseError> {
        let start = self.position();
        let kind = match self.peek().map(|token| &token.kind) {
            Some(Kind::Let) => StmtKind::Let(self.let_binding()?.value),
            Some(Kind::Insert) => {
                let value = self.insert()?;
                self.expect(
                    &Kind::Semicolon,
                    "expected a semicolon after insert",
                )?;
                StmtKind::Insert(value)
            }
            Some(Kind::Return) => {
                self.bump();
                if self.eat(&Kind::Semicolon) {
                    StmtKind::Return(None)
                } else {
                    let value = self.expression()?;
                    self.expect(
                        &Kind::Semicolon,
                        "expected a semicolon after return",
                    )?;
                    StmtKind::Return(Some(value))
                }
            }
            _ => return Err(self.error("expected a statement")),
        };
        Ok(self.spanned(start, kind))
    }

    fn let_binding(&mut self) -> Result<LetBinding, ParseError> {
        let start = self.expect(&Kind::Let, "expected let")?.span.start;
        let name = self.name("expected a local binding name")?;
        let ty = if self.eat(&Kind::Colon) {
            if self.at(&Kind::Equals) {
                return Err(self.error(
                    "expected a type after the local annotation colon",
                ));
            }
            Some(self.ty()?)
        } else {
            None
        };
        self.expect(&Kind::Equals, "expected = after the local binding")?;
        let value = self.expression()?;
        self.expect(
            &Kind::Semicolon,
            "expected a semicolon after the local binding",
        )?;
        Ok(self.spanned(start, LetBindingData { name, ty, value }))
    }

    fn expression_body(
        &mut self,
        close: &Kind,
        empty: &str,
        extra_semicolon: &str,
        expected_close: &str,
    ) -> Result<ExpressionBody, ParseError> {
        let start = self.position();
        let mut bindings = Vec::new();
        while self.at(&Kind::Let) {
            bindings.push(self.let_binding()?);
        }
        if self.at(close) {
            let message = if bindings.is_empty() {
                empty
            } else {
                "expected a result expression after the local binding"
            };
            return Err(self.error(message));
        }
        let result = self.expression()?;
        let body = self.spanned(start, ExpressionBodyData { bindings, result });
        if self.at(&Kind::Semicolon) {
            return Err(self.error(extra_semicolon));
        }
        self.expect(close, expected_close)?;
        Ok(body)
    }

    fn expression(&mut self) -> Result<Expr, ParseError> {
        let start = self.position();
        if self.at(&Kind::Insert) {
            let insert = self.insert()?;
            return Ok(self.spanned(start, ExprKind::Insert(insert)));
        }
        if self.at(&Kind::From) {
            let pipeline = self.pipeline()?;
            return Ok(
                self.spanned(start, ExprKind::Pipeline(Box::new(pipeline)))
            );
        }
        self.postfix()
    }

    fn insert(&mut self) -> Result<Insert, ParseError> {
        self.expect(&Kind::Insert, "expected insert")?;
        let table = self.name("expected an insert destination table name")?;
        let value = Box::new(self.expression()?);
        Ok(Insert { table, value })
    }

    fn pipeline(&mut self) -> Result<Pipeline, ParseError> {
        let start = self.expect(&Kind::From, "expected from")?.span.start;
        let binding = if self.at(&Kind::Identifier)
            && self
                .tokens
                .as_slice()
                .get(1)
                .is_some_and(|token| token.kind == Kind::In)
        {
            let name = self.name("expected a row binding name")?;
            self.expect(&Kind::In, "expected in after the row binding")?;
            Some(name)
        } else {
            None
        };
        let source = self.postfix()?;
        let from = self.spanned(
            start,
            FromPipelineData {
                binding,
                source,
                selection: Selection::default(),
            },
        );
        let select = self.expect(
            &Kind::Select,
            "expected select after the pipeline source",
        )?;
        let value = self.expression()?;
        let terminal = self.spanned(
            select.span.start,
            TerminalKind::Select { mode: None, value },
        );
        Ok(Pipeline { from, terminal })
    }

    fn postfix(&mut self) -> Result<Expr, ParseError> {
        let start = self.position();
        let mut value = self.primary()?;
        loop {
            let kind = if self.eat(&Kind::Dot) {
                let name = self.name("expected a field name after .")?;
                ExprKind::Field {
                    base: Box::new(value),
                    name,
                }
            } else if self.eat(&Kind::OpenParen) {
                let arguments = self.comma_list(
                    &Kind::CloseParen,
                    "expected a comma or closing parenthesis after the call argument",
                    Self::expression,
                )?;
                ExprKind::Call {
                    callee: Box::new(value),
                    arguments,
                }
            } else if self.eat(&Kind::OpenBracket) {
                let index = Box::new(self.expression()?);
                self.expect(
                    &Kind::CloseBracket,
                    "expected a closing bracket after the index",
                )?;
                ExprKind::Index {
                    base: Box::new(value),
                    index,
                }
            } else {
                return Ok(value);
            };
            value = self.spanned(start, kind);
        }
    }

    fn primary(&mut self) -> Result<Expr, ParseError> {
        let token = self
            .bump()
            .ok_or_else(|| self.error("expected an expression"))?;
        let start = token.span.start;
        let kind = match token.kind {
            Kind::Identifier => ExprKind::Name(self.name_token(token.span)),
            Kind::Integer => {
                ExprKind::Integer(self.source[token.span].replace('_', ""))
            }
            Kind::Text(value) => ExprKind::Text(value),
            Kind::True => ExprKind::Bool(true),
            Kind::False => ExprKind::Bool(false),
            Kind::None => ExprKind::None,
            Kind::OpenBrace => ExprKind::Record(self.comma_list(
                &Kind::CloseBrace,
                "expected a comma or closing brace after the record field",
                Self::record_field,
            )?),
            Kind::OpenBracket => ExprKind::List(self.comma_list(
                &Kind::CloseBracket,
                "expected a comma or closing bracket after the list element",
                Self::expression,
            )?),
            Kind::OpenParen => {
                ExprKind::Group(Box::new(self.expression_body(
                    &Kind::CloseParen,
                    "expected a result expression inside the parentheses",
                    "unexpected semicolon after the grouped result expression",
                    "expected a closing parenthesis for the expression body",
                )?))
            }
            _ => {
                return Err(ParseError::new(
                    "expected an expression",
                    token.span,
                ))
            }
        };
        Ok(self.spanned(start, kind))
    }

    fn record_field(&mut self) -> Result<Assignment, ParseError> {
        let start = self.position();
        let field = self.name("expected a record field name")?;
        self.expect(&Kind::Equals, "expected = after the record field name")?;
        let value = self.expression()?;
        Ok(self.spanned(start, AssignmentData { field, value }))
    }

    fn comma_list<T>(
        &mut self,
        close: &Kind,
        separator: &str,
        mut item: impl FnMut(&mut Self) -> Result<T, ParseError>,
    ) -> Result<Vec<T>, ParseError> {
        let mut items = Vec::new();
        while !self.eat(close) {
            items.push(item(self)?);
            if self.eat(close) {
                break;
            }
            self.expect(&Kind::Comma, separator)?;
        }
        Ok(items)
    }

    fn name(&mut self, expected: &str) -> Result<Name, ParseError> {
        if self.at(&Kind::Identifier) {
            let token = self.expect(&Kind::Identifier, expected)?;
            return Ok(self.name_token(token.span));
        }
        let message = match self.peek().map(|token| &token.kind) {
            Some(Kind::Underscore) => {
                "reserved underscore where an identifier is required"
            }
            Some(Kind::Integer) => {
                return Err(self.error(format!("{expected}, found an integer")))
            }
            Some(_)
                if self
                    .text()
                    .starts_with(|ch: char| ch.is_ascii_alphabetic()) =>
            {
                "reserved keyword where an identifier is required"
            }
            _ => expected,
        };
        Err(self.error(message))
    }

    fn name_token(&self, span: Range<usize>) -> Name {
        Spanned {
            value: self.source[span.clone()].to_owned(),
            span: Some(span),
        }
    }

    fn peek(&self) -> Option<&Token> {
        self.tokens.as_slice().first()
    }

    fn text(&self) -> &str {
        self.peek()
            .map_or("", |token| &self.source[token.span.clone()])
    }

    fn position(&self) -> usize {
        self.peek()
            .map_or(self.source.len(), |token| token.span.start)
    }

    fn at(&self, kind: &Kind) -> bool {
        self.peek().is_some_and(|token| &token.kind == kind)
    }

    fn bump(&mut self) -> Option<Token> {
        let token = self.tokens.next()?;
        self.previous_end = token.span.end;
        Some(token)
    }

    fn eat(&mut self, kind: &Kind) -> bool {
        if self.at(kind) {
            self.bump();
            true
        } else {
            false
        }
    }

    fn expect(
        &mut self,
        kind: &Kind,
        message: &str,
    ) -> Result<Token, ParseError> {
        if self.at(kind) {
            return Ok(self.bump().expect("the current token was checked"));
        }
        Err(self.error(message))
    }

    fn error(&self, message: impl Into<String>) -> ParseError {
        let span = self.peek().map_or_else(
            || self.source.len()..self.source.len(),
            |token| token.span.clone(),
        );
        ParseError::new(message, span)
    }

    fn spanned<T>(&self, start: usize, value: T) -> Spanned<T> {
        Spanned {
            value,
            span: Some(start..self.previous_end),
        }
    }
}
