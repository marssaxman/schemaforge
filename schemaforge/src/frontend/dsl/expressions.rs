use super::{Kind, ParseError, Parser};
use crate::ir::ast::*;

impl Parser<'_> {
    pub(super) fn expression(&mut self) -> Result<Expr, ParseError> {
        let start = self.position();
        let kind = match self.peek().map(|token| &token.kind) {
            Some(Kind::Insert) => {
                self.bump();
                let table =
                    self.name("expected an insert destination table name")?;
                let insert = self.insert_operand(table)?;
                ExprKind::Insert(insert)
            }
            Some(Kind::From) => ExprKind::Pipeline(Box::new(self.pipeline()?)),
            Some(Kind::If) => self.conditional()?,
            Some(Kind::Exists) => {
                self.bump();
                ExprKind::Exists(Box::new(self.required_expression(
                    "expected an expression after exists",
                )?))
            }
            _ => return self.binary(1),
        };
        Ok(self.spanned(start, kind))
    }

    pub(super) fn insert_operand(
        &mut self,
        table: Name,
    ) -> Result<Insert, ParseError> {
        let value =
            Box::new(self.required_expression("expected an insert operand")?);
        Ok(Insert { table, value })
    }

    fn conditional(&mut self) -> Result<ExprKind, ParseError> {
        self.bump();
        let condition = Box::new(self.expression()?);
        let then_message = if self.at(&Kind::OpenBrace) {
            "expected then after the if expression test"
        } else {
            "expected then after the conditional test"
        };
        self.expect(&Kind::Then, then_message)?;
        let then_expr = Box::new(
            self.required_expression("expected an expression after then")?,
        );
        self.expect(
            &Kind::Else,
            "expected else after the conditional's then expression",
        )?;
        let else_expr = Box::new(
            self.required_expression("expected an expression after else")?,
        );
        Ok(ExprKind::If {
            condition,
            then_expr,
            else_expr,
        })
    }

    fn binary(&mut self, minimum: u8) -> Result<Expr, ParseError> {
        let start = self.position();
        let mut left = self.unary()?;
        let mut comparison = None;
        while let Some(op) =
            self.peek().and_then(|token| binary_operator(&token.kind))
        {
            let precedence = precedence(op);
            if precedence < minimum {
                break;
            }
            if precedence == COMPARISON {
                if let Some(previous) = comparison {
                    let message = match (previous, op) {
                        (BinaryOp::In, BinaryOp::In) => "membership operators cannot be chained",
                        (BinaryOp::In, _) => "membership and comparison operators cannot be chained",
                        (_, BinaryOp::In) => "comparison and membership operators cannot be chained",
                        _ => "comparison operators cannot be chained",
                    };
                    return Err(self.error(message));
                }
                comparison = Some(op);
            }
            let token = self.bump().expect("binary operator was checked");
            if let Some(operand) = self.ungrouped_operand() {
                let context = match precedence {
                    COMPARISON => "a comparison",
                    4 | 5 => "an arithmetic",
                    _ => "a Boolean",
                };
                return Err(self.error(format!(
                    "{operand} used as {context} operand needs parentheses"
                )));
            }
            if op == BinaryOp::Gt && self.at(&Kind::Equals) {
                return Err(
                    self.error("expected the right operand of >, found =")
                );
            }
            let right = self.binary(precedence + 1)?;
            left = self.spanned(
                start,
                ExprKind::Binary {
                    operator: Spanned {
                        value: op,
                        span: Some(token.span),
                    },
                    left: Box::new(left),
                    right: Box::new(right),
                },
            );
        }
        Ok(left)
    }

    fn unary(&mut self) -> Result<Expr, ParseError> {
        let op = match self.peek().map(|token| &token.kind) {
            Some(Kind::Not) => UnaryOp::Not,
            Some(Kind::Minus) => UnaryOp::Negate,
            Some(Kind::Require) => UnaryOp::Require,
            _ => return self.postfix(),
        };
        let token = self.bump().expect("unary operator was checked");
        if let Some(operand) = self.ungrouped_operand() {
            let context = match op {
                UnaryOp::Not => "a not",
                UnaryOp::Negate => "a unary minus",
                UnaryOp::Require => "a require",
            };
            return Err(self.error(format!(
                "{operand} used as {context} operand needs parentheses"
            )));
        }
        let operand = Box::new(self.unary()?);
        Ok(self.spanned(
            token.span.start,
            ExprKind::Unary {
                operator: Spanned {
                    value: op,
                    span: Some(token.span),
                },
                operand,
            },
        ))
    }

    fn ungrouped_operand(&self) -> Option<&'static str> {
        Some(match self.peek()?.kind {
            Kind::If => "a conditional",
            Kind::From => "a pipeline",
            Kind::Exists => "prefix exists",
            Kind::Insert => "an insert",
            _ => return None,
        })
    }

    pub(super) fn required_expression(
        &mut self,
        message: &str,
    ) -> Result<Expr, ParseError> {
        if !self.starts_expression() {
            return Err(self.error(message));
        }
        self.expression()
    }

    pub(super) fn starts_expression(&self) -> bool {
        self.starts_postfix()
            || matches!(
                self.peek().map(|token| &token.kind),
                Some(
                    Kind::From
                        | Kind::Insert
                        | Kind::If
                        | Kind::Exists
                        | Kind::Not
                        | Kind::Require
                        | Kind::Minus
                ),
            )
    }

    pub(super) fn starts_postfix(&self) -> bool {
        matches!(
            self.peek().map(|token| &token.kind),
            Some(
                Kind::Identifier
                    | Kind::Integer
                    | Kind::Text(_)
                    | Kind::True
                    | Kind::False
                    | Kind::None
                    | Kind::OpenBrace
                    | Kind::OpenBracket
                    | Kind::OpenParen
                    | Kind::Cast
            ),
        )
    }

    pub(super) fn arguments(&mut self) -> Result<Vec<Expr>, ParseError> {
        self.comma_list(
            &Kind::CloseParen,
            "a call argument or closing parenthesis",
            "expected a comma or closing parenthesis after the call argument",
            Self::expression,
        )
    }

    pub(super) fn record_fields(
        &mut self,
    ) -> Result<Vec<Assignment>, ParseError> {
        self.comma_list(
            &Kind::CloseBrace,
            "a record field or closing brace",
            "expected a comma or closing brace after the record field",
            Self::record_field,
        )
    }
    pub(super) fn postfix(&mut self) -> Result<Expr, ParseError> {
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
                let arguments = self.arguments()?;
                ExprKind::Call {
                    callee: Box::new(value),
                    arguments,
                }
            } else if self.eat(&Kind::OpenBracket) {
                let index =
                    Box::new(self.required_expression(
                        "expected a subscript expression",
                    )?);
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
                if self.position() == token.span.end {
                    if self.at(&Kind::Identifier) && self.text() != "count" {
                        return Err(self.error("unexpected identifier after the integer expression"));
                    }
                    if self.at(&Kind::Underscore) {
                        return Err(self.error("unexpected reserved underscore after the integer expression"));
                    }
                }
                ExprKind::Integer(self.source[token.span].replace('_', ""))
            }
            Kind::Text(value) => ExprKind::Text(value),
            Kind::True => ExprKind::Bool(true),
            Kind::False => ExprKind::Bool(false),
            Kind::None => ExprKind::None,
            Kind::OpenBrace => ExprKind::Record(self.record_fields()?),
            Kind::OpenBracket => ExprKind::List(self.comma_list(
                &Kind::CloseBracket,
                "a list element or closing bracket",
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
            Kind::Cast => {
                self.expect(
                    &Kind::Less,
                    "expected < before the cast destination type",
                )?;
                let ty = self.ty()?;
                self.type_close("expected > after the cast destination type")?;
                self.expect(
                    &Kind::OpenParen,
                    "expected an opening parenthesis for the cast operand",
                )?;
                let operand = Box::new(
                    self.required_expression("expected a cast operand")?,
                );
                self.expect(
                    &Kind::CloseParen,
                    "expected a closing parenthesis after the cast operand",
                )?;
                ExprKind::Cast { ty, operand }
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
        let value =
            self.required_expression("expected a record field value after =")?;
        Ok(self.spanned(start, AssignmentData { field, value }))
    }
}

const COMPARISON: u8 = 3;

fn precedence(op: BinaryOp) -> u8 {
    match op {
        BinaryOp::Or => 1,
        BinaryOp::And => 2,
        BinaryOp::Eq
        | BinaryOp::Ne
        | BinaryOp::Lt
        | BinaryOp::Le
        | BinaryOp::Gt
        | BinaryOp::Ge
        | BinaryOp::In => COMPARISON,
        BinaryOp::Add | BinaryOp::Subtract => 4,
        BinaryOp::Multiply | BinaryOp::Divide | BinaryOp::Remainder => 5,
    }
}

pub(super) fn binary_operator(kind: &Kind) -> Option<BinaryOp> {
    Some(match kind {
        Kind::Or => BinaryOp::Or,
        Kind::And => BinaryOp::And,
        Kind::EqualEqual => BinaryOp::Eq,
        Kind::NotEqual => BinaryOp::Ne,
        Kind::Less => BinaryOp::Lt,
        Kind::LessEqual => BinaryOp::Le,
        Kind::Greater => BinaryOp::Gt,
        Kind::GreaterEqual => BinaryOp::Ge,
        Kind::In => BinaryOp::In,
        Kind::Plus => BinaryOp::Add,
        Kind::Minus => BinaryOp::Subtract,
        Kind::Star => BinaryOp::Multiply,
        Kind::Slash => BinaryOp::Divide,
        Kind::Percent => BinaryOp::Remainder,
        _ => return None,
    })
}
