use super::expressions::binary_operator;
use super::{Kind, ParseError, Parser};
use crate::ir::ast::*;

impl Parser<'_> {
    pub(super) fn pipeline(&mut self) -> Result<Pipeline, ParseError> {
        let from = self.parse_from_pipeline()?;
        self.finish_pipeline(from)
    }

    pub(super) fn parse_from_pipeline(
        &mut self,
    ) -> Result<FromPipeline, ParseError> {
        let start = self.expect(&Kind::From, "expected from")?.span.start;
        let binding = self.row_binding()?;
        if self.at(&Kind::From) {
            return Err(self.error(
                "a nested pipeline used as a source needs parentheses",
            ));
        }
        if !self.starts_postfix() {
            let message = if binding.is_some() {
                "expected a source expression after the row binding"
            } else {
                "expected a source expression after from"
            };
            return Err(self.error(message));
        }
        let source = self.postfix()?;
        if let Some(token) = self.peek() {
            if token.kind == Kind::In {
                return Err(self.error(
                    "expected a pipeline clause or terminal after the source",
                ));
            }
            if binary_operator(&token.kind).is_some() {
                return Err(
                    self.error("an infix source expression needs parentheses")
                );
            }
        }
        let selection = self.selection()?;
        Ok(self.spanned(
            start,
            FromPipelineData {
                binding,
                source,
                selection,
            },
        ))
    }

    pub(super) fn finish_pipeline(
        &mut self,
        from: FromPipeline,
    ) -> Result<Pipeline, ParseError> {
        let start = self.position();
        let kind = match self.peek().map(|token| &token.kind) {
            Some(Kind::Select) => {
                self.bump();
                let mode = self.select_mode();
                if self.has_select_mode() {
                    return Err(self.error("select accepts one modifier"));
                }
                let value = self.required_expression(
                    "expected an expression after select",
                )?;
                TerminalKind::Select { mode, value }
            }
            Some(Kind::Take) => {
                self.bump();
                let cardinality = self.cardinality();
                if self.has_select_mode() {
                    return Err(self.error(
                        "take accepts a cardinality qualifier or the row alias",
                    ));
                }
                let missing_alias = if cardinality.is_some() {
                    "expected a row alias after the take qualifier"
                } else {
                    "expected a row alias after take"
                };
                let name = self.name(missing_alias)?;
                if self.at(&Kind::Dot)
                    || self.at(&Kind::OpenBracket)
                    || self.at(&Kind::OpenParen)
                {
                    return Err(self
                        .error("the take terminal ends after its row alias"));
                }
                TerminalKind::Take { cardinality, name }
            }
            Some(Kind::Insert) => {
                self.bump();
                if self.has_select_mode() {
                    return Err(
                        self.error("expected an insert destination table name")
                    );
                }
                let table =
                    self.name("expected an insert destination table name")?;
                if self.at(&Kind::OpenParen) {
                    return Err(self.error(
                        "the pipeline insert terminal requires a direct record",
                    ));
                }
                let record = self.direct_record(
                    "expected a direct record after the insert destination",
                )?;
                TerminalKind::Insert { table, record }
            }
            Some(Kind::Exists) => {
                self.bump();
                self.check_nullary_terminal("exists")?;
                TerminalKind::Exists
            }
            Some(Kind::Identifier) if self.text() == "count" => {
                self.bump();
                self.check_nullary_terminal("count")?;
                TerminalKind::Count
            }
            Some(Kind::Values) => {
                return Err(self
                    .error("values belongs to the bulk insert statement form"))
            }
            _ => return Err(self.error("expected a pipeline terminal")),
        };
        Ok(Pipeline {
            from,
            terminal: self.spanned(start, kind),
        })
    }

    fn check_nullary_terminal(&self, terminal: &str) -> Result<(), ParseError> {
        if self.has_select_mode() {
            return Err(self.error(format!("{terminal} accepts no modifier")));
        }
        // An outer pipeline can follow an inner terminal with its own
        // terminal. In particular, contextual "count" is an identifier.
        if self.starts_postfix()
            && !self.at(&Kind::OpenBrace)
            && !(self.at(&Kind::Identifier) && self.text() == "count")
        {
            return Err(self.error(format!("{terminal} accepts no projection")));
        }
        Ok(())
    }

    pub(super) fn direct_record(
        &mut self,
        message: &str,
    ) -> Result<Record, ParseError> {
        let start = self.expect(&Kind::OpenBrace, message)?.span.start;
        let fields = self.record_fields()?;
        Ok(self.spanned(start, fields))
    }

    pub(super) fn row_binding(&mut self) -> Result<Option<Name>, ParseError> {
        if self.at(&Kind::Identifier)
            && self
                .tokens
                .as_slice()
                .get(1)
                .is_some_and(|token| token.kind == Kind::In)
        {
            let name = self.name("expected a row binding name")?;
            self.expect(&Kind::In, "expected in after the row binding")?;
            Ok(Some(name))
        } else {
            Ok(None)
        }
    }

    pub(super) fn selection(&mut self) -> Result<Selection, ParseError> {
        let filter = if self.eat(&Kind::Where) {
            Some(Box::new(
                self.required_expression("expected an expression after where")?,
            ))
        } else {
            None
        };
        let order_by = if self.at(&Kind::Order) {
            Some(self.order_by()?)
        } else {
            None
        };
        let limit = if self.eat(&Kind::Limit) {
            Some(Box::new(
                self.required_expression("expected an expression after limit")?,
            ))
        } else {
            None
        };

        let invalid = match self.peek().map(|token| &token.kind) {
            Some(Kind::Where) if filter.is_some() => {
                "a pipeline accepts one where clause"
            }
            Some(Kind::Where) => match (order_by.is_some(), limit.is_some()) {
                (true, true) => "where must precede order by and limit",
                (true, false) => "where must precede order by",
                (false, true) => "where must precede limit",
                (false, false) => unreachable!("where was checked"),
            },
            Some(Kind::Order) if order_by.is_some() => {
                "a pipeline accepts one order by clause"
            }
            Some(Kind::Order) => "order by must precede limit",
            Some(Kind::Limit) => "a pipeline accepts one limit clause",
            _ => {
                return Ok(Selection {
                    filter,
                    order_by,
                    limit,
                })
            }
        };
        Err(self.error(invalid))
    }

    fn order_by(&mut self) -> Result<OrderBy, ParseError> {
        let start = self.expect(&Kind::Order, "expected order")?.span.start;
        self.expect(&Kind::By, "expected by after order")?;
        let first = self.sort_key("expected a sort key after order by")?;
        if self.at(&Kind::Comma) && first.value.direction.is_none() {
            return Err(
                self.error("every key in a multi-key order needs a direction")
            );
        }
        let mut keys = vec![first];
        while self.eat(&Kind::Comma) {
            let key = self.sort_key("expected a sort key after the comma")?;
            if key.value.direction.is_none() {
                let message = if self.at(&Kind::Comma) {
                    "expected a direction before the next key"
                } else if keys.len() == 1 {
                    "expected asc or desc after the second sort key"
                } else {
                    "expected asc or desc after the sort key"
                };
                return Err(self.error(message));
            }
            keys.push(key);
        }
        Ok(self.spanned(start, keys))
    }

    fn sort_key(&mut self, missing: &str) -> Result<SortKey, ParseError> {
        let start = self.position();
        let value = self.required_expression(missing)?;
        let direction = if self.at(&Kind::Asc) || self.at(&Kind::Desc) {
            let token = self.bump().expect("sort direction was checked");
            let direction = if token.kind == Kind::Asc {
                SortDirection::Asc
            } else {
                SortDirection::Desc
            };
            if self.at(&Kind::Asc) || self.at(&Kind::Desc) {
                return Err(self.error(
                    "expected a clause or terminal after the sort direction",
                ));
            }
            Some(self.spanned(token.span.start, direction))
        } else {
            None
        };
        Ok(self.spanned(start, SortKeyData { value, direction }))
    }

    fn select_mode(&mut self) -> Option<Spanned<SelectMode>> {
        let start = self.position();
        let mode = if self.eat(&Kind::First) {
            SelectMode::First
        } else if self.eat(&Kind::Last) {
            SelectMode::Last
        } else {
            SelectMode::Cardinality(self.cardinality()?.value)
        };
        Some(self.spanned(start, mode))
    }

    pub(super) fn has_cardinality(&self) -> bool {
        self.peek()
            .is_some_and(|token| cardinality(&token.kind).is_some())
    }

    pub(super) fn has_select_mode(&self) -> bool {
        self.at(&Kind::First) || self.at(&Kind::Last) || self.has_cardinality()
    }

    pub(super) fn cardinality(&mut self) -> Option<Spanned<Cardinality>> {
        let start = self.position();
        let value = cardinality(&self.peek()?.kind)?;
        self.bump();
        Some(self.spanned(start, value))
    }
}

fn cardinality(kind: &Kind) -> Option<Cardinality> {
    Some(match kind {
        Kind::MaybeOne => Cardinality::MaybeOne,
        Kind::JustOne => Cardinality::JustOne,
        Kind::AtLeastOne => Cardinality::AtLeastOne,
        _ => return None,
    })
}
