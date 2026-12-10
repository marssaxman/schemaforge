use std::ops::Range;

use schemaforge::ir::ast::*;

#[test]
fn kdl_round_trips_a_document_without_source_spans() {
    let ast = Document {
        dialect_span: None,
        schema: Spanned::new(Schema {
            name: name("demo"),
            declarations: Vec::new(),
        }),
    };
    assert_eq!(
        round_trip(&ast),
        "document {\n    dialect 1\n    schema {\n        name \"demo\"\n    }\n}\n"
    );
}

#[test]
fn kdl_preserves_declaration_and_table_member_order() {
    let ast = document(vec![
        Spanned::new(DeclKind::Table {
            name: name("Zoo"),
            members: vec![
                Spanned::new(TableMemberKind::Field(TypedNameData {
                    name: name("label"),
                    ty: named_type("text"),
                })),
                Spanned::new(TableMemberKind::Identity(name("id"))),
                Spanned::new(TableMemberKind::Unique(vec![
                    name("label"),
                    name("label"),
                ])),
            ],
        }),
        Spanned::new(DeclKind::Opaque(name("Handle"))),
        Spanned::new(DeclKind::Type {
            name: name("Animal"),
            ty: Spanned::new(TypeKind::Enum(vec![name("Zebra"), name("Ant")])),
        }),
    ]);
    let expected = r#"document {
    dialect 1 span="0..10"
    schema {
        name "demo" span="18..22"
        table {
            name "Zoo"
            field {
                name "label"
                named-type {
                    name "text"
                }
            }
            identity {
                name "id"
            }
            unique {
                name "label"
                name "label"
            }
        }
        opaque {
            name "Handle"
        }
        type {
            name "Animal"
            enum-type {
                name "Zebra"
                name "Ant"
            }
        }
    }
}
"#;
    assert_eq!(round_trip(&ast), expected);
}

#[test]
fn kdl_preserves_calls_nested_terminals_and_insert_grouping() {
    let inner = pipeline(
        from("jobs", Some("j"), Selection::default()),
        TerminalKind::Select {
            mode: None,
            value: ident("j"),
        },
    );
    let people = from(
        "people",
        Some("p"),
        Selection {
            filter: Some(Box::new(Spanned::new(ExprKind::Exists(Box::new(
                inner,
            ))))),
            ..Selection::default()
        },
    );
    let outer = pipeline(
        people,
        TerminalKind::Select {
            mode: Some(at(SelectMode::First, 81..86)),
            value: field(ident("p"), "id"),
        },
    );
    let call = Spanned::new(ExprKind::Call {
        callee: Box::new(ident("combine")),
        arguments: vec![outer, Spanned::new(ExprKind::Text("blue".into()))],
    });
    let record = at(
        ExprKind::Record(vec![assign("name", ident("input"))]),
        14..30,
    );
    let inserts = Spanned::new(DeclKind::Proc {
        name: name("insert_both"),
        parameters: vec![typed("input", named_type("text"))],
        result: None,
        body: Spanned::new(vec![
            Spanned::new(StmtKind::Insert(Insert {
                table: name("T"),
                value: Box::new(record.clone()),
            })),
            Spanned::new(StmtKind::Insert(Insert {
                table: name("T"),
                value: Box::new(Spanned::new(ExprKind::Group(Box::new(body(
                    record,
                ))))),
            })),
        ]),
    });
    let text = round_trip(&document(vec![
        query("find", named_type("text"), call),
        inserts,
    ]));
    assert_eq!(text.matches("select {").count(), 2);
    assert_eq!(text.matches("insert {").count(), 2);
    assert_eq!(text.matches("group {").count(), 1);
    assert!(text.contains("mode \"first\" span=\"81..86\""));
}

#[test]
fn kdl_round_trips_edits_blocks_and_composite_types() {
    let target = |binding: Option<&str>| {
        Spanned::new(EditTarget {
            binding: binding.map(name),
            table: name("T"),
        })
    };
    let row = Spanned::new(vec![assign("value", ident("item"))]);
    let taken = pipeline(
        from("T", Some("t"), Selection::default()),
        TerminalKind::Take {
            cardinality: Some(Spanned::new(Cardinality::JustOne)),
            name: name("t"),
        },
    );
    let ref_type = Spanned::new(TypeKind::Ref(name("T")));
    let details = Spanned::new(DeclKind::Type {
        name: name("Details"),
        ty: Spanned::new(TypeKind::Record(vec![typed(
            "entries",
            Spanned::new(TypeKind::Optional(Box::new(Spanned::new(
                TypeKind::Seq(Box::new(ref_type.clone())),
            )))),
        )])),
    });
    let group = Spanned::new(ExprKind::Group(Box::new(Spanned::new(
        ExpressionBodyData {
            bindings: vec![Spanned::new(LetBindingData {
                name: name("counted"),
                ty: Some(named_type("u64")),
                value: pipeline(
                    from("T", None, Selection::default()),
                    TerminalKind::Count,
                ),
            })],
            result: ident("counted"),
        },
    ))));
    let statements = vec![
        Spanned::new(StmtKind::Let(LetBindingData {
            name: name("taken"),
            ty: None,
            value: taken,
        })),
        Spanned::new(StmtKind::If {
            condition: pipeline(
                from("T", None, Selection::default()),
                TerminalKind::Exists,
            ),
            then_block: Spanned::new(vec![Spanned::new(
                StmtKind::BulkInsert {
                    table: name("T"),
                    from: Box::new(from(
                        "incoming",
                        Some("item"),
                        Selection::default(),
                    )),
                    record: row.clone(),
                },
            )]),
            else_block: Some(Spanned::new(vec![Spanned::new(
                StmtKind::Assert(Spanned::new(ExprKind::Bool(false))),
            )])),
        }),
        Spanned::new(StmtKind::Update {
            cardinality: Some(Spanned::new(Cardinality::AtLeastOne)),
            target: target(Some("t")),
            selection: Selection {
                filter: Some(Box::new(field(ident("t"), "ready"))),
                order_by: Some(Spanned::new(vec![
                    sort_key(
                        field(ident("t"), "priority"),
                        Some(SortDirection::Desc),
                    ),
                    sort_key(field(ident("t"), "id"), Some(SortDirection::Asc)),
                ])),
                limit: Some(Box::new(integer("2"))),
            },
            assignments: vec![
                assign("value", group),
                assign("ready", ident("flag")),
            ],
        }),
        Spanned::new(StmtKind::Delete {
            cardinality: None,
            target: target(None),
            selection: Selection::default(),
        }),
        Spanned::new(StmtKind::Call {
            name: name("notify"),
            arguments: Vec::new(),
        }),
        Spanned::new(StmtKind::Return(Some(Spanned::new(ExprKind::Insert(
            Insert {
                table: name("T"),
                value: Box::new(ident("taken")),
            },
        ))))),
    ];
    let update = Spanned::new(DeclKind::Proc {
        name: name("edit"),
        parameters: Vec::new(),
        result: Some(ref_type),
        body: Spanned::new(statements),
    });
    let bare_return = Spanned::new(DeclKind::Proc {
        name: name("done"),
        parameters: Vec::new(),
        result: None,
        body: Spanned::new(vec![Spanned::new(StmtKind::Return(None))]),
    });
    let pipeline_insert = pipeline(
        from(
            "xs",
            Some("item"),
            Selection {
                order_by: Some(Spanned::new(vec![sort_key(
                    ident("item"),
                    None,
                )])),
                ..Selection::default()
            },
        ),
        TerminalKind::Insert {
            table: name("T"),
            record: row,
        },
    );
    round_trip(&document(vec![
        details,
        update,
        bare_return,
        query("parse_only", named_type("unresolved"), pipeline_insert),
    ]));
}

#[test]
fn kdl_round_trips_operators_and_literal_values_without_type_checks() {
    let binary_ops = [
        BinaryOp::Or,
        BinaryOp::And,
        BinaryOp::Eq,
        BinaryOp::Ne,
        BinaryOp::Lt,
        BinaryOp::Le,
        BinaryOp::Gt,
        BinaryOp::Ge,
        BinaryOp::In,
        BinaryOp::Add,
        BinaryOp::Subtract,
        BinaryOp::Multiply,
        BinaryOp::Divide,
        BinaryOp::Remainder,
    ];
    let mut values: Vec<_> = binary_ops
        .into_iter()
        .map(|operator| {
            Spanned::new(ExprKind::Binary {
                operator: at(operator, 28..30),
                left: Box::new(integer("18446744073709551615")),
                right: Box::new(integer("18446744073709551616")),
            })
        })
        .collect();
    values.extend(
        [UnaryOp::Not, UnaryOp::Negate, UnaryOp::Require]
            .into_iter()
            .map(|operator| {
                Spanned::new(ExprKind::Unary {
                    operator: Spanned::new(operator),
                    operand: Box::new(Spanned::new(ExprKind::None)),
                })
            }),
    );
    values.push(Spanned::new(ExprKind::If {
        condition: Box::new(Spanned::new(ExprKind::Bool(true))),
        then_expr: Box::new(Spanned::new(ExprKind::Cast {
            ty: named_type("u8"),
            operand: Box::new(Spanned::new(ExprKind::Index {
                base: Box::new(ident("values")),
                index: Box::new(integer("0")),
            })),
        })),
        else_expr: Box::new(at(
            ExprKind::Text("é\0\n\r\t\\\"\u{2028}".into()),
            100..118,
        )),
    }));
    for mode in [
        SelectMode::Last,
        SelectMode::Cardinality(Cardinality::MaybeOne),
    ] {
        values.push(pipeline(
            from("T", Some("t"), Selection::default()),
            TerminalKind::Select {
                mode: Some(Spanned::new(mode)),
                value: ident("t"),
            },
        ));
    }
    let ast = document(vec![query(
        "parse_only",
        named_type("unresolved"),
        Spanned::new(ExprKind::List(values)),
    )]);
    let text = round_trip(&ast);
    assert!(text.contains(r#"text "é\u{0}\n\r\t\\\"\u{2028}" span="100..118""#));
    assert!(!text.contains('\0'));
}

#[test]
fn kdl_rejects_malformed_tree_nodes() {
    for (tree, message) in [
        (
            r#"dialect 2; schema { name "demo"; }"#,
            "unsupported dialect 2",
        ),
        (
            r#"dialect 1 span="10..2"; schema { name "demo"; }"#,
            "invalid byte span",
        ),
        (
            r#"dialect 1 span="0..10" span="0..10"; schema { name "demo"; }"#,
            "unexpected property",
        ),
        (
            r#"dialect 1; schema { name "demo" surprise=true; }"#,
            "unexpected property",
        ),
        (
            r#"dialect 1; schema { name "demo"; opaque { name "H"; name "extra"; }; }"#,
            "unexpected child",
        ),
        (
            r#"dialect 1; schema { name "demo"; query { name "q"; parameters; body { none; }; }; }"#,
            "expected \"result\"",
        ),
    ] {
        let error =
            parse_kdl(&format!("document {{ {tree}; }}\n")).unwrap_err();
        assert!(error.to_string().contains(message), "{tree}: {error}");
    }
}

fn document(declarations: Vec<Decl>) -> Document {
    Document {
        dialect_span: Some(0..10),
        schema: Spanned::new(Schema {
            name: at("demo".into(), 18..22),
            declarations,
        }),
    }
}

fn round_trip(ast: &Document) -> String {
    let text = print_kdl(ast);
    let decoded = parse_kdl(&text).expect("read canonical AST");
    assert_eq!(&decoded, ast);
    assert_eq!(print_kdl(&decoded), text);
    text
}

fn at<T>(value: T, span: Range<usize>) -> Spanned<T> {
    Spanned {
        value,
        span: Some(span),
    }
}

fn name(text: &str) -> Name {
    Spanned::new(text.into())
}

fn named_type(text: &str) -> Type {
    Spanned::new(TypeKind::Named(name(text)))
}

fn typed(text: &str, ty: Type) -> TypedName {
    Spanned::new(TypedNameData {
        name: name(text),
        ty,
    })
}

fn ident(text: &str) -> Expr {
    Spanned::new(ExprKind::Name(name(text)))
}

fn integer(digits: &str) -> Expr {
    Spanned::new(ExprKind::Integer(digits.into()))
}

fn field(base: Expr, label: &str) -> Expr {
    Spanned::new(ExprKind::Field {
        base: Box::new(base),
        name: name(label),
    })
}

fn assign(field: &str, value: Expr) -> Assignment {
    Spanned::new(AssignmentData {
        field: name(field),
        value,
    })
}

fn body(result: Expr) -> ExpressionBody {
    Spanned::new(ExpressionBodyData {
        bindings: Vec::new(),
        result,
    })
}

fn query(label: &str, result: Type, expr: Expr) -> Decl {
    Spanned::new(DeclKind::Query {
        name: name(label),
        parameters: Vec::new(),
        result,
        body: body(expr),
    })
}

fn from(
    source: &str,
    binding: Option<&str>,
    selection: Selection,
) -> FromPipeline {
    Spanned::new(FromPipelineData {
        binding: binding.map(name),
        source: ident(source),
        selection,
    })
}

fn pipeline(from: FromPipeline, terminal: TerminalKind) -> Expr {
    Spanned::new(ExprKind::Pipeline(Box::new(Pipeline {
        from,
        terminal: Spanned::new(terminal),
    })))
}

fn sort_key(value: Expr, direction: Option<SortDirection>) -> SortKey {
    Spanned::new(SortKeyData {
        value,
        direction: direction.map(Spanned::new),
    })
}
