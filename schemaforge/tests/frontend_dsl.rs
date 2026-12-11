use schemaforge::frontend::prototype::{
    format_parse_error, lex, parse_file, TokenKind,
};
use schemaforge::frontend::{self, dsl};
use schemaforge::ir::ast::prototype::{
    AstField, AstParam, AstProc, AstQuery, AstSchema, AstTable,
};
use schemaforge::ir::ast::{
    DeclKind, ExprKind, Spanned, StmtKind, TerminalKind,
};
use schemaforge::Error;
use std::path::Path;

const PEOPLE: &str = include_str!(
    "../../schemaforge-cli/tests/fixtures/end-to-end/people/people_demo.schemaforge"
);

#[test]
fn people_parser_records_spans_for_declarations_and_pipeline_nodes() {
    let tree = frontend::parse_ast_for_path(
        Path::new("people_demo.schemaforge"),
        PEOPLE,
    )
    .expect("parse People through the source frontend");
    let [summary, table, insert, listing] =
        tree.schema.value.declarations.as_slice()
    else {
        panic!("expected four People declarations");
    };
    assert_eq!(tree.dialect_span, Some(0..10));
    assert_eq!(source_at(&tree.schema.value.name), "people_demo");
    assert_eq!(
        source_at(summary),
        "type PersonSummary = { name: text, id: i64 };"
    );
    assert_eq!(
        source_at(table),
        "table people {\n  id: i64,\n  name: text,\n  age: i64,\n}"
    );

    let DeclKind::Proc { body, .. } = &insert.value else {
        panic!("expected an insert proc");
    };
    let [statement] = body.value.as_slice() else {
        panic!("expected one proc statement");
    };
    let StmtKind::Insert(insert) = &statement.value else {
        panic!("expected an insert");
    };
    assert_eq!(
        source_at(statement),
        "insert people { id = id, name = name, age = age };"
    );
    assert_eq!(
        source_at(&insert.value),
        "{ id = id, name = name, age = age }"
    );

    let DeclKind::Query { body, .. } = &listing.value else {
        panic!("expected a query");
    };
    let ExprKind::Pipeline(pipeline) = &body.value.result.value else {
        panic!("expected a pipeline result");
    };
    assert_eq!(
        source_at(body),
        concat!(
            "from person in people\n",
            "  select PersonSummary({ name = person.name, id = person.id })",
        )
    );
    assert_eq!(source_at(&pipeline.from), "from person in people");
    assert_eq!(
        source_at(pipeline.from.value.binding.as_ref().unwrap()),
        "person"
    );

    let TerminalKind::Select { value, .. } = &pipeline.terminal.value else {
        panic!("expected a select terminal");
    };
    assert_eq!(
        source_at(value),
        "PersonSummary({ name = person.name, id = person.id })"
    );
    let ExprKind::Call { arguments, .. } = &value.value else {
        panic!("expected a constructor call");
    };
    let ExprKind::Record(fields) = &arguments[0].value else {
        panic!("expected a record argument");
    };
    assert_eq!(source_at(&fields[1].value.value), "person.id");
    assert_eq!(
        fields[1].value.value.span.as_ref().unwrap().start,
        PEOPLE.rfind("person.id").unwrap()
    );
}

#[test]
fn malformed_people_query_highlights_the_token_after_the_dot() {
    let start = PEOPLE.rfind("person.id").unwrap() + "person.".len();
    let mut malformed = PEOPLE.to_owned();
    malformed.replace_range(start..start + 2, ")");

    let error =
        frontend::parse_ast_for_path(Path::new("schema.sf"), &malformed)
            .expect_err("expected a malformed projection");
    let Error::SourceParse(error) = error else {
        panic!("expected a structured source diagnostic");
    };
    assert_eq!(error.span, start..start + 1);
    assert_eq!(error.message, "expected a field name after .");
    let rendered = dsl::format_parse_error(&malformed, &error);
    assert!(rendered.contains("parse error at 18:"));
    assert!(rendered.contains("id = person.)"));
}

fn source_at<T>(node: &Spanned<T>) -> &'static str {
    &PEOPLE[node.span.clone().expect("AST node has a source span")]
}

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
