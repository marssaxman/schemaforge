use crate::ir::ast::prototype::{
    AstField, AstParam, AstProc, AstQuery, AstSchema, AstTable,
};
use logos::Logos;
use std::fmt;
use std::ops::Range;
use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Logos)]
#[logos(skip r"[ \t\r\f]+|//[^\n]*")]
pub enum TokenKind {
    #[token("\n")]
    Newline,

    #[token(":")]
    Colon,
    #[token("{")]
    LBrace,
    #[token("}")]
    RBrace,
    #[token("(")]
    LParen,
    #[token(")")]
    RParen,
    #[token(",")]
    Comma,

    #[token("schema")]
    KwSchema,
    #[token("table")]
    KwTable,
    #[token("proc")]
    KwProc,
    #[token("query")]
    KwQuery,
    #[token("into")]
    KwInto,
    #[token("from")]
    KwFrom,
    #[token("project")]
    KwProject,

    #[regex(r#""([^"\\]|\\.)*""#)]
    String,

    #[regex(r"[A-Za-z_][A-Za-z0-9_]*")]
    Ident,
}

impl TokenKind {
    fn describe(self) -> &'static str {
        match self {
            TokenKind::Newline => "newline",
            TokenKind::Colon => "':'",
            TokenKind::LBrace => "'{'",
            TokenKind::RBrace => "'}'",
            TokenKind::LParen => "'('",
            TokenKind::RParen => "')'",
            TokenKind::Comma => "','",
            TokenKind::KwSchema => "'schema'",
            TokenKind::KwTable => "'table'",
            TokenKind::KwProc => "'proc'",
            TokenKind::KwQuery => "'query'",
            TokenKind::KwInto => "'into'",
            TokenKind::KwFrom => "'from'",
            TokenKind::KwProject => "'project'",
            TokenKind::String => "string literal",
            TokenKind::Ident => "identifier",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Token {
    pub kind: TokenKind,
    pub span: Range<usize>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LexError {
    pub message: String,
    pub span: Range<usize>,
}

impl fmt::Display for LexError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{} at byte {}..{}",
            self.message, self.span.start, self.span.end
        )
    }
}

impl std::error::Error for LexError {}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParseError {
    pub message: String,
    pub span: Range<usize>,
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

pub fn lex(source: &str) -> Result<Vec<Token>, LexError> {
    let mut lexer = TokenKind::lexer(source);
    let mut tokens = Vec::new();

    while let Some(next) = lexer.next() {
        match next {
            Ok(kind) => tokens.push(Token {
                kind,
                span: lexer.span(),
            }),
            Err(_) => {
                let mut span = lexer.span();
                if span.is_empty() && span.start < source.len() {
                    span.end = span.start + 1;
                }
                return Err(LexError {
                    message: "unexpected character".to_string(),
                    span,
                });
            }
        }
    }

    Ok(tokens)
}

pub fn parse_file(source: &str) -> Result<AstSchema, ParseError> {
    parse_dsl(source)
}

pub fn parse_dsl(source: &str) -> Result<AstSchema, ParseError> {
    let tokens = lex(source).map_err(ParseError::from)?;
    let mut parser = Parser::new(tokens, Arc::<str>::from(source));
    parser.parse_document()
}

pub fn format_lex_error(source: &str, err: &LexError) -> String {
    format_spanned_error("lex error", source, &err.message, &err.span)
}

pub fn format_parse_error(source: &str, err: &ParseError) -> String {
    format_spanned_error("parse error", source, &err.message, &err.span)
}

pub fn format_spanned_error(
    kind: &str,
    source: &str,
    message: &str,
    span: &Range<usize>,
) -> String {
    let len = source.len();
    let start = span.start.min(len);
    let end = span.end.min(len).max(start);

    let (line_no, line_start) = line_start_for_offset(source, start);
    let line_end = source[line_start..]
        .find('\n')
        .map(|rel| line_start + rel)
        .unwrap_or(len);
    let line_text = &source[line_start..line_end];

    let col = start.saturating_sub(line_start) + 1;
    let caret_col = start.saturating_sub(line_start);

    let mut caret_width = if end > start { end - start } else { 1 };
    if start < line_end {
        caret_width = caret_width.min(line_end - start).max(1);
    } else {
        caret_width = 1;
    }

    format!(
        "{kind} at {line_no}:{col}: {message}\n{line_no:>4} | {line_text}\n     | {spaces}{carets}",
        spaces = " ".repeat(caret_col),
        carets = "^".repeat(caret_width),
    )
}

fn line_start_for_offset(source: &str, offset: usize) -> (usize, usize) {
    let mut line_no = 1;
    let mut line_start = 0;

    for (idx, b) in source.bytes().enumerate() {
        if idx >= offset {
            break;
        }
        if b == b'\n' {
            line_no += 1;
            line_start = idx + 1;
        }
    }

    (line_no, line_start)
}

impl From<LexError> for ParseError {
    fn from(value: LexError) -> Self {
        ParseError {
            message: value.message,
            span: value.span,
        }
    }
}

pub struct Parser {
    tokens: Vec<Token>,
    i: usize,
    source: Arc<str>,
}

impl Parser {
    pub fn new(tokens: Vec<Token>, source: Arc<str>) -> Self {
        Self {
            tokens,
            i: 0,
            source,
        }
    }

    pub fn peek_kind(&self) -> Option<TokenKind> {
        self.tokens.get(self.i).map(|token| token.kind)
    }

    fn peek(&self) -> Option<&Token> {
        self.tokens.get(self.i)
    }

    pub fn bump(&mut self) -> Option<Token> {
        let token = self.tokens.get(self.i).cloned()?;
        self.i += 1;
        Some(token)
    }

    pub fn eat(&mut self, kind: TokenKind) -> Option<Token> {
        if self.peek_kind() == Some(kind) {
            return self.bump();
        }
        None
    }

    pub fn expect(&mut self, kind: TokenKind) -> Result<Token, ParseError> {
        if self.peek_kind() == Some(kind) {
            return self.bump().ok_or_else(|| ParseError {
                message: format!("expected {}", kind.describe()),
                span: self.eof_span(),
            });
        }

        match self.peek() {
            Some(token) => Err(ParseError {
                message: format!(
                    "expected {}, found {}",
                    kind.describe(),
                    token.kind.describe()
                ),
                span: token.span.clone(),
            }),
            None => Err(ParseError {
                message: format!(
                    "expected {}, found end of input",
                    kind.describe()
                ),
                span: self.eof_span(),
            }),
        }
    }

    pub fn eat_newlines(&mut self) {
        while self.eat(TokenKind::Newline).is_some() {}
    }

    pub fn expect_ident(&mut self) -> Result<String, ParseError> {
        let token = self.expect(TokenKind::Ident)?;
        Ok(self.slice(&token.span).to_string())
    }

    pub fn expect_newline(&mut self) -> Result<Token, ParseError> {
        self.expect(TokenKind::Newline)
    }

    fn parse_document(&mut self) -> Result<AstSchema, ParseError> {
        let mut schema_name = None;
        let mut tables = Vec::new();
        let mut procs = Vec::new();
        let mut queries = Vec::new();

        self.eat_newlines();

        while self.peek_kind().is_some() {
            match self.peek_kind().unwrap_or(TokenKind::Newline) {
                TokenKind::KwSchema => {
                    let keyword = self.expect(TokenKind::KwSchema)?;
                    let name = self.expect_name()?;
                    if schema_name.replace(name).is_some() {
                        return Err(ParseError {
                            message: "duplicate schema declaration".to_string(),
                            span: keyword.span,
                        });
                    }
                    self.expect_stmt_terminator_or_eof("schema declaration")?;
                }
                TokenKind::KwTable => {
                    tables.push(self.parse_table_decl()?);
                    self.expect_stmt_terminator_or_eof("table declaration")?;
                }
                TokenKind::KwProc => {
                    procs.push(self.parse_proc_decl()?);
                    self.expect_stmt_terminator_or_eof("proc declaration")?;
                }
                TokenKind::KwQuery => {
                    queries.push(self.parse_query_decl()?);
                    self.expect_stmt_terminator_or_eof("query declaration")?;
                }
                TokenKind::Newline => {
                    self.eat_newlines();
                }
                other => {
                    return Err(ParseError {
                        message: format!(
                            "expected top-level declaration ('schema', 'table', 'proc', or 'query'), found {}",
                            other.describe()
                        ),
                        span: self.peek().map(|t| t.span.clone()).unwrap_or_else(
                            || self.eof_span(),
                        ),
                    });
                }
            }

            self.eat_newlines();
        }

        Ok(AstSchema {
            schema_name,
            tables,
            procs,
            queries,
        })
    }

    fn parse_table_decl(&mut self) -> Result<AstTable, ParseError> {
        self.expect(TokenKind::KwTable)?;
        let name = self.expect_name()?;
        let open = self.expect(TokenKind::LBrace)?;
        self.consume_optional_linebreak_after_block_start();

        let mut fields = Vec::new();
        loop {
            if self.eat(TokenKind::RBrace).is_some() {
                break;
            }
            if self.peek_kind().is_none() {
                return Err(self.unclosed_delimiter(
                    "table block",
                    "}",
                    &open.span,
                ));
            }

            fields.push(self.parse_field_line()?);
            self.consume_line_terminator_or_block_end(
                TokenKind::RBrace,
                "table field",
            )?;
        }

        Ok(AstTable { name, fields })
    }

    fn parse_field_line(&mut self) -> Result<AstField, ParseError> {
        let name = self.expect_name()?;
        self.expect(TokenKind::Colon)?;
        let ty = self.expect_name()?;
        Ok(AstField { name, ty })
    }

    fn parse_proc_decl(&mut self) -> Result<AstProc, ParseError> {
        self.expect(TokenKind::KwProc)?;
        let name = self.expect_name()?;
        self.expect(TokenKind::KwInto)?;
        let table = self.expect_name()?;
        let open = self.expect(TokenKind::LParen)?;
        self.consume_optional_linebreak_after_block_start();

        let mut params = Vec::new();
        loop {
            if self.eat(TokenKind::RParen).is_some() {
                break;
            }
            if self.peek_kind().is_none() {
                return Err(self.unclosed_delimiter(
                    "proc parameter block",
                    ")",
                    &open.span,
                ));
            }

            let name = self.expect_name()?;
            self.expect(TokenKind::Colon)?;
            let ty = self.expect_name()?;
            params.push(AstParam { name, ty });
            self.consume_line_terminator_or_block_end(
                TokenKind::RParen,
                "proc parameter",
            )?;
        }

        Ok(AstProc {
            name,
            table,
            params,
        })
    }

    fn parse_query_decl(&mut self) -> Result<AstQuery, ParseError> {
        self.expect(TokenKind::KwQuery)?;
        let name = self.expect_name()?;
        self.expect(TokenKind::KwFrom)?;
        let table = self.expect_name()?;
        let open = self.expect(TokenKind::LBrace)?;
        self.consume_optional_linebreak_after_block_start();

        if self.peek_kind().is_none() {
            return Err(self.unclosed_delimiter(
                "query block",
                "}",
                &open.span,
            ));
        }

        let projection = if self.eat(TokenKind::RBrace).is_some() {
            Vec::new()
        } else {
            let projection = self.parse_query_statement(&name)?;
            self.consume_line_terminator_or_block_end(
                TokenKind::RBrace,
                "query statement",
            )?;

            self.eat_newlines();
            if self.peek_kind() != Some(TokenKind::RBrace) {
                let token = self.peek().cloned().ok_or_else(|| {
                    self.unclosed_delimiter("query block", "}", &open.span)
                })?;
                return Err(ParseError {
                    message: format!(
                        "expected '}}' after query body, found {}",
                        token.kind.describe()
                    ),
                    span: token.span,
                });
            }
            projection
        };

        self.expect(TokenKind::RBrace)?;

        Ok(AstQuery {
            name,
            table,
            projection,
        })
    }

    fn parse_query_statement(
        &mut self,
        query_name: &str,
    ) -> Result<Vec<String>, ParseError> {
        match self.peek_kind() {
            Some(TokenKind::KwProject) => {
                self.bump();
                let mut columns = Vec::new();

                loop {
                    if is_name_token(self.peek_kind()) {
                        columns.push(self.expect_name()?);
                        let _ = self.eat(TokenKind::Comma);
                        continue;
                    }
                    break;
                }

                if columns.is_empty() {
                    return Err(ParseError {
                        message: format!(
                            "query '{}' project statement requires at least one column",
                            query_name
                        ),
                        span: self.peek().map(|t| t.span.clone()).unwrap_or_else(
                            || self.eof_span(),
                        ),
                    });
                }

                Ok(columns)
            }
            Some(token_kind) => Err(ParseError {
                message: format!(
                    "expected 'project' in query '{}', found {}",
                    query_name,
                    token_kind.describe()
                ),
                span: self
                    .peek()
                    .map(|t| t.span.clone())
                    .unwrap_or_else(|| self.eof_span()),
            }),
            None => Err(ParseError {
                message: format!(
                    "expected 'project' in query '{}' before end of input",
                    query_name
                ),
                span: self.eof_span(),
            }),
        }
    }

    fn consume_optional_linebreak_after_block_start(&mut self) {
        if self.eat(TokenKind::Newline).is_some() {
            self.eat_newlines();
        }
    }

    fn consume_line_terminator_or_block_end(
        &mut self,
        close: TokenKind,
        context: &str,
    ) -> Result<(), ParseError> {
        let _ = self.eat(TokenKind::Comma);
        if self.peek_kind() == Some(close) {
            return Ok(());
        }
        if self.peek_kind().is_none() {
            return Ok(());
        }
        self.expect_newline().map(|_| ()).map_err(|mut err| {
            err.message = format!(
                "expected newline or {} after {}, {}",
                close.describe(),
                context,
                err.message
            );
            err
        })?;
        self.eat_newlines();
        Ok(())
    }

    fn expect_stmt_terminator_or_eof(
        &mut self,
        context: &str,
    ) -> Result<(), ParseError> {
        match self.peek_kind() {
            None => Ok(()),
            Some(TokenKind::Newline) => {
                self.eat_newlines();
                Ok(())
            }
            Some(kind) => Err(ParseError {
                message: format!(
                    "expected newline after {}, found {}",
                    context,
                    kind.describe()
                ),
                span: self
                    .peek()
                    .map(|t| t.span.clone())
                    .unwrap_or_else(|| self.eof_span()),
            }),
        }
    }

    fn expect_name(&mut self) -> Result<String, ParseError> {
        match self.peek_kind() {
            Some(TokenKind::Ident) => self.expect_ident(),
            Some(TokenKind::String) => {
                let token = self.bump().ok_or_else(|| ParseError {
                    message: "expected string literal".to_string(),
                    span: self.eof_span(),
                })?;
                self.parse_string_token(&token)
            }
            Some(other) => Err(ParseError {
                message: format!(
                    "expected identifier or string literal, found {}",
                    other.describe()
                ),
                span: self
                    .peek()
                    .map(|t| t.span.clone())
                    .unwrap_or_else(|| self.eof_span()),
            }),
            None => Err(ParseError {
                message:
                    "expected identifier or string literal, found end of input"
                        .to_string(),
                span: self.eof_span(),
            }),
        }
    }

    fn parse_string_token(&self, token: &Token) -> Result<String, ParseError> {
        let raw = self.slice(&token.span);
        unescape_string_literal(raw).map_err(|message| ParseError {
            message,
            span: token.span.clone(),
        })
    }

    fn slice(&self, span: &Range<usize>) -> &str {
        &self.source[span.clone()]
    }

    fn eof_span(&self) -> Range<usize> {
        let len = self.source.len();
        len..len
    }

    fn unclosed_delimiter(
        &self,
        context: &str,
        expected: &str,
        _open_span: &Range<usize>,
    ) -> ParseError {
        ParseError {
            message: format!(
                "expected '{}' to close {} before end of input",
                expected, context
            ),
            span: self.eof_span(),
        }
    }
}

fn is_name_token(kind: Option<TokenKind>) -> bool {
    matches!(kind, Some(TokenKind::Ident) | Some(TokenKind::String))
}

fn unescape_string_literal(raw: &str) -> Result<String, String> {
    if raw.len() < 2 || !raw.starts_with('"') || !raw.ends_with('"') {
        return Err("invalid string literal".to_string());
    }

    let inner = &raw[1..raw.len() - 1];
    let mut out = String::with_capacity(inner.len());
    let mut chars = inner.chars();

    while let Some(ch) = chars.next() {
        if ch != '\\' {
            out.push(ch);
            continue;
        }

        let esc = chars
            .next()
            .ok_or_else(|| "unterminated escape sequence".to_string())?;
        match esc {
            '"' => out.push('"'),
            '\\' => out.push('\\'),
            'n' => out.push('\n'),
            'r' => out.push('\r'),
            't' => out.push('\t'),
            other => {
                return Err(format!(
                    "unsupported escape sequence '\\{}'",
                    other
                ));
            }
        }
    }

    Ok(out)
}
