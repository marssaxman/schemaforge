use schemaforge::frontend::{self, dsl};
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
