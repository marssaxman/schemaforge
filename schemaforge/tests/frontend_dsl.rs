use schemaforge::frontend::dsl::{
    format_parse_error, lex, parse_file, TokenKind,
};
use schemaforge::ir::ast::prototype::{
    AstField, AstParam, AstProc, AstQuery, AstSchema, AstTable,
};

#[test]
fn lexes_and_parses_schema_decl() {
    let src = "schema people_demo\n";

    let tokens = lex(src).expect("lex schema decl");
    let kinds = tokens.iter().map(|token| token.kind).collect::<Vec<_>>();
    assert_eq!(
        kinds,
        vec![TokenKind::KwSchema, TokenKind::Ident, TokenKind::Newline]
    );

    let ast = parse_file(src).expect("parse schema decl");
    assert_eq!(
        ast,
        AstSchema {
            schema_name: Some("people_demo".to_string()),
            tables: Vec::new(),
            procs: Vec::new(),
            queries: Vec::new(),
        }
    );
}

#[test]
fn parses_example_file_into_existing_ast_nodes() {
    let src = r#"schema people_demo

table people {
  id: i64
  name: text
  age: i64
}

proc insert_person into people (
  id: i64
  name: text
  age: i64
)

query list_names_and_ids from people {
  project name id
}
"#;

    let ast = parse_file(src).expect("parse example");

    assert_eq!(
        ast,
        AstSchema {
            schema_name: Some("people_demo".to_string()),
            tables: vec![AstTable {
                name: "people".to_string(),
                fields: vec![
                    AstField {
                        name: "id".to_string(),
                        ty: "i64".to_string(),
                    },
                    AstField {
                        name: "name".to_string(),
                        ty: "text".to_string(),
                    },
                    AstField {
                        name: "age".to_string(),
                        ty: "i64".to_string(),
                    },
                ],
            }],
            procs: vec![AstProc {
                name: "insert_person".to_string(),
                table: "people".to_string(),
                params: vec![
                    AstParam {
                        name: "id".to_string(),
                        ty: "i64".to_string(),
                    },
                    AstParam {
                        name: "name".to_string(),
                        ty: "text".to_string(),
                    },
                    AstParam {
                        name: "age".to_string(),
                        ty: "i64".to_string(),
                    },
                ],
            }],
            queries: vec![AstQuery {
                name: "list_names_and_ids".to_string(),
                table: "people".to_string(),
                projection: vec!["name".to_string(), "id".to_string()],
            }],
        }
    );
}

#[test]
fn missing_closing_brace_produces_parse_error_with_span() {
    let src = "table people {\n  id: i64\n";

    let err = parse_file(src).expect_err("should fail");
    assert!(err.message.contains("close table block"));
    assert_eq!(err.span.start, src.len());
    assert_eq!(err.span.end, src.len());

    let rendered = format_parse_error(src, &err);
    assert!(rendered.contains("parse error at 3:1"));
    assert!(rendered.contains("expected '}'"));
}
