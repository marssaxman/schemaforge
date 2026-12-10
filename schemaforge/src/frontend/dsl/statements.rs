use super::{Kind, ParseError, Parser};
use crate::ir::ast::*;

impl Parser<'_> {
    pub(super) fn block(&mut self) -> Result<Block, ParseError> {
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

    pub(super) fn statement(&mut self) -> Result<Stmt, ParseError> {
        let start = self.position();
        let kind =
            match self.peek().map(|token| &token.kind) {
                Some(Kind::Let) => StmtKind::Let(self.let_binding()?.value),
                Some(Kind::Insert) => self.insert_statement()?,
                Some(Kind::Update | Kind::Delete) => self.edit_statement()?,
                Some(Kind::Identifier) => self.proc_call_statement()?,
                Some(Kind::If) => self.if_statement()?,
                Some(Kind::Assert) => {
                    self.bump();
                    let value = self.required_expression(
                        "expected an expression after assert",
                    )?;
                    self.expect(
                        &Kind::Semicolon,
                        "expected a semicolon after assert",
                    )?;
                    StmtKind::Assert(value)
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
                Some(Kind::From) => return Err(self.error(
                    "a pipeline expression cannot stand alone as a statement",
                )),
                Some(Kind::Integer) => {
                    return Err(self.error(
                        "expected a statement, found an integer expression",
                    ))
                }
                _ => return Err(self.error("expected a statement")),
            };
        Ok(self.spanned(start, kind))
    }

    fn if_statement(&mut self) -> Result<StmtKind, ParseError> {
        self.bump();
        let condition = self.expression()?;
        if !self.at(&Kind::OpenBrace) {
            return Err(
                self.error("expected a block after the statement if test")
            );
        }
        let then_block = self.block()?;
        let else_block = if self.eat(&Kind::Else) {
            if !self.at(&Kind::OpenBrace) {
                return Err(self.error("expected a block after else"));
            }
            Some(self.block()?)
        } else {
            None
        };
        if self.at(&Kind::Semicolon) {
            return Err(self.error("a statement if ends with its block"));
        }
        Ok(StmtKind::If {
            condition,
            then_block,
            else_block,
        })
    }

    fn proc_call_statement(&mut self) -> Result<StmtKind, ParseError> {
        let name = self.name("expected a proc name")?;
        self.expect(
            &Kind::OpenParen,
            "expected arguments after the proc name",
        )?;
        let arguments = self.arguments()?;
        if self.at(&Kind::Dot)
            || self.at(&Kind::OpenBracket)
            || self.at(&Kind::OpenParen)
        {
            return Err(
                self.error("a standalone proc call ends after its arguments")
            );
        }
        self.expect(
            &Kind::Semicolon,
            "expected a semicolon after the proc call",
        )?;
        Ok(StmtKind::Call { name, arguments })
    }

    fn insert_statement(&mut self) -> Result<StmtKind, ParseError> {
        self.bump();
        let table = self.name("expected an insert destination table name")?;
        let kind = if self.at(&Kind::From) {
            let start = self.position();
            let from = self.parse_from_pipeline()?;
            if self.eat(&Kind::Values) {
                let record =
                    self.direct_record("expected a record after values")?;
                StmtKind::BulkInsert {
                    table,
                    from: Box::new(from),
                    record,
                }
            } else {
                if self.at(&Kind::Semicolon) || self.at(&Kind::OpenBrace) {
                    return Err(self.error(
                        "expected values after the bulk insert source",
                    ));
                }
                let pipeline = self.finish_pipeline(from)?;
                let value = Box::new(
                    self.spanned(start, ExprKind::Pipeline(Box::new(pipeline))),
                );
                StmtKind::Insert(Insert { table, value })
            }
        } else {
            StmtKind::Insert(self.insert_operand(table)?)
        };
        self.expect(&Kind::Semicolon, "expected a semicolon after insert")?;
        Ok(kind)
    }

    fn edit_statement(&mut self) -> Result<StmtKind, ParseError> {
        let token = self.bump().expect("edit keyword was checked");
        let update = token.kind == Kind::Update;
        let verb = if update { "update" } else { "delete" };
        let cardinality = self.cardinality();
        if self.has_cardinality() {
            return Err(
                self.error(format!("{verb} accepts one cardinality qualifier"))
            );
        }
        if self.has_select_mode() {
            return Err(self.error(format!(
                "{verb} accepts only a cardinality qualifier before the target"
            )));
        }

        let start = self.position();
        let binding = self.row_binding()?;
        let table = self.name("expected an edit target table name")?;
        let target = self.spanned(start, EditTarget { binding, table });
        if self.has_cardinality() {
            return Err(self.error(format!(
                "the {verb} cardinality qualifier follows the verb"
            )));
        }
        let selection = self.selection()?;

        let kind = if update {
            self.expect(&Kind::Set, "expected set after the update selection")?;
            let assignments = self.update_assignments()?;
            if self.at(&Kind::Where)
                || self.at(&Kind::Order)
                || self.at(&Kind::Limit)
            {
                return Err(
                    self.error("selection clauses precede update assignments")
                );
            }
            StmtKind::Update {
                cardinality,
                target,
                selection,
                assignments,
            }
        } else {
            if self.at(&Kind::Set) {
                return Err(self.error("delete accepts no assignments"));
            }
            StmtKind::Delete {
                cardinality,
                target,
                selection,
            }
        };
        self.expect(
            &Kind::Semicolon,
            &format!("expected a semicolon after {verb}"),
        )?;
        Ok(kind)
    }

    fn update_assignments(&mut self) -> Result<Vec<Assignment>, ParseError> {
        if self.at(&Kind::Semicolon) {
            return Err(
                self.error("expected at least one field assignment after set")
            );
        }
        let mut assignments = Vec::new();
        loop {
            let start = self.position();
            let field = self.name("expected an assignment field")?;
            self.expect(
                &Kind::Equals,
                "expected = after the assignment field",
            )?;
            let value = self.expression()?;
            assignments
                .push(self.spanned(start, AssignmentData { field, value }));
            if !self.eat(&Kind::Comma) {
                return Ok(assignments);
            }
            if !self.at(&Kind::Identifier) {
                return Err(
                    self.error("expected another assignment after the comma")
                );
            }
        }
    }
}
