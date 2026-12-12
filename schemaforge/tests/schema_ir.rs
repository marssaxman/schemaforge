use std::ops::Range;
use std::path::Path;

use schemaforge::frontend::parse_ast_for_path;
use schemaforge::ir::{ast, schema};
use schemaforge::passes::resolve_schema::{
    bind, check_effects, check_types, collect,
};
use schemaforge::registry::find_pass;

const PEOPLE: &str = include_str!(
    "../../schemaforge-cli/tests/fixtures/end-to-end/people/people_demo.schemaforge"
);
const PEOPLE_AST: &str = include_str!(
    "../../schemaforge-cli/tests/fixtures/end-to-end/people/people_demo.ast.kdl"
);
const PEOPLE_IR: &str = include_str!(
    "../../schemaforge-cli/tests/fixtures/end-to-end/people/people_demo.ir.kdl"
);

fn parse(source: &str) -> ast::Document {
    parse_ast_for_path(Path::new("test.schemaforge"), source).unwrap()
}

fn at(source: &str, text: &str) -> Range<usize> {
    after(source, "", text)
}

fn after(source: &str, prefix: &str, text: &str) -> Range<usize> {
    let start = source.find(&format!("{prefix}{text}")).unwrap() + prefix.len();
    start..start + text.len()
}

#[test]
fn people_schema_pass_matches_the_golden() {
    let pass = find_pass("resolve-schema").unwrap();
    assert_eq!((pass.run)(PEOPLE_AST).unwrap(), PEOPLE_IR);

    let schema = schema::parse_kdl(PEOPLE_IR).unwrap();
    schema::verify(&schema).unwrap();
    assert_eq!(schema::print_kdl(&schema), PEOPLE_IR);
}

#[test]
fn people_source_retains_declaration_and_use_spans() {
    let ast = parse(PEOPLE);
    let declarations = collect(&ast).unwrap();
    let bound = bind(&declarations).unwrap();
    let typed = check_types(&bound).unwrap();
    check_effects(&typed).unwrap();

    let table = typed.declaration(schema::DeclId(1)).unwrap();
    assert_eq!(
        table.value.name.span,
        Some(after(PEOPLE, "table ", "people"))
    );

    let query = typed.declaration(schema::DeclId(3)).unwrap();
    let schema::DeclKind::Query { body, .. } = &query.value.kind else {
        panic!("expected the People query");
    };
    let schema::ExprKind::Select {
        source, projection, ..
    } = &body.value.kind
    else {
        panic!("expected a select");
    };
    let schema::SelectSource::Table(scan) = &source.value else {
        panic!("expected a table source");
    };
    assert_eq!(
        scan.binding.as_ref().unwrap().value.name.span,
        Some(after(PEOPLE, "from ", "person"))
    );

    let schema::ExprKind::Construct { fields, record } = &projection.value.kind
    else {
        panic!("expected a record constructor");
    };
    assert_eq!(record.value, schema::DeclId(0));
    let schema::ExprKind::Field { field, base } =
        &fields[1].value.value.value.kind
    else {
        panic!("expected a field access");
    };
    assert_eq!(field.value, schema::FieldId(0));
    let access = at(PEOPLE, "person.id");
    assert_eq!(field.span, Some(after(PEOPLE, "person.", "id")));
    assert_eq!(base.span, Some(access.start..access.start + "person".len()));
    assert_eq!(
        schema::parse_kdl(&schema::print_kdl(&typed)).unwrap(),
        typed
    );
}

#[test]
fn collection_rejects_duplicate_declarations() {
    let source = PEOPLE.replace("query list_names_and_ids", "query people");
    let ast = parse(&source);
    let err = collect(&ast).err().expect("duplicate declaration");
    assert_eq!(err.span, Some(after(&source, "query ", "people")));
    assert_eq!(err.related, Some(after(&source, "table ", "people")));
}

#[test]
fn schema_resolution_reports_unknown_fields_on_the_field_token() {
    for (old, new) in [
        ("person.id", "person.missing"),
        ("age = age", "missing = age"),
    ] {
        let source = PEOPLE.replace(old, new);
        let ast = parse(&source);
        let err = schemaforge::passes::resolve_schema::run(&ast).unwrap_err();
        assert_eq!(err.message, "unknown field missing on people");
        assert_eq!(err.span, Some(at(&source, "missing")));
        assert_eq!(err.related, Some(after(&source, "table ", "people")));
    }
}

#[test]
fn expression_body_bindings_are_visible_only_in_source_order_and_scope() {
    let header = "dialect 1; schema test;";
    let source = format!(
        "{header} query result() -> u8 {{ let x: u8 = (let y = 100; 1); let y = x; y }}"
    );
    let typed =
        schemaforge::passes::resolve_schema::run(&parse(&source)).unwrap();
    assert_eq!(
        schema::parse_kdl(&schema::print_kdl(&typed)).unwrap(),
        typed
    );

    for body in ["let x = y; let y = 1; x", "let x = (let y = 1; y); y"] {
        let source = format!("{header} query result() -> i64 {{ {body} }}");
        let err = schemaforge::passes::resolve_schema::run(&parse(&source))
            .unwrap_err();
        assert_eq!(err.message, "unknown value y");
    }
}

#[test]
fn type_checker_checks_assignments_and_projections() {
    for (old, target, value, message) in [
        ("id = id", "id = ", "name", "expected type i64, found text"),
        (
            "name = person.name",
            "name = ",
            "person.age",
            "expected type text, found i64",
        ),
    ] {
        let source = PEOPLE.replace(old, &format!("{target}{value}"));
        let ast = parse(&source);
        let bound = bind(&collect(&ast).unwrap()).unwrap();
        let err = check_types(&bound).unwrap_err();
        assert_eq!(err.message, message);
        assert_eq!(err.span, Some(after(&source, target, value)));
    }

    let source = PEOPLE.replace(", age = age", "");
    let ast = parse(&source);
    let bound = bind(&collect(&ast).unwrap()).unwrap();
    let err = check_types(&bound).unwrap_err();
    assert_eq!(err.message, "missing initializer for age");
    assert_eq!(err.span, Some(after(&source, "insert ", "people")));
    let field = at(&source, "age: i64");
    assert_eq!(err.related, Some(field.start..field.start + "age".len()));
}

#[test]
fn opaque_values_do_not_support_equality() {
    for declaration in [
        "query compare(a: Payload, b: Payload) -> bool { a == b }",
        "table Entry { stored: Wrapped, unique (stored) }",
    ] {
        let source = format!(
            "dialect 1; schema test; opaque Payload; type Wrapped = {{ data: Payload }}; {declaration}"
        );
        let ast = parse(&source);
        let bound = bind(&collect(&ast).unwrap()).unwrap();
        let error = check_types(&bound).unwrap_err();
        assert_eq!(error.message, "opaque values do not support equality");
    }
}

#[test]
fn effect_checker_rejects_a_well_typed_mutation_in_a_query() {
    let source = r#"dialect 1;
schema test;
table Entry { identity id, label: text }
query add() -> ref<Entry> { insert Entry { label = "hello" } }
"#;
    let ast = parse(source);
    let bound = bind(&collect(&ast).unwrap()).unwrap();
    let typed = check_types(&bound).unwrap();
    let err = check_effects(&typed).unwrap_err();
    assert_eq!(err.message, "insert requires a mutable context");
    assert_eq!(
        err.span,
        Some(at(source, r#"insert Entry { label = "hello" }"#))
    );
    assert!(schema::parse_kdl(&schema::print_kdl(&typed)).is_err());

    let nested = source.replace(
        r#"insert Entry { label = "hello" }"#,
        r#"let entry = (let inserted = insert Entry { label = "hello" }; inserted); entry"#,
    );
    let err =
        schemaforge::passes::resolve_schema::run(&parse(&nested)).unwrap_err();
    assert_eq!(err.message, "insert requires a mutable context");
    assert_eq!(
        err.span,
        Some(at(&nested, r#"insert Entry { label = "hello" }"#))
    );

    let source = source.replace("query add() -> ref<Entry> { insert Entry { label = \"hello\" } }",
        "proc add() -> ref<Entry> { return insert Entry { label = \"hello\" }; }");
    let ast = parse(&source);
    let typed = check_types(&bind(&collect(&ast).unwrap()).unwrap()).unwrap();
    check_effects(&typed).unwrap();
    assert_eq!(
        schema::parse_kdl(&schema::print_kdl(&typed)).unwrap(),
        typed
    );
}

#[test]
fn schema_ir_verifier_checks_ids_and_expression_annotations() {
    let wrong_table = PEOPLE_IR.replace("table 1\n", "table 99\n");
    assert!(schema::parse_kdl(&wrong_table)
        .unwrap_err()
        .to_string()
        .contains("unknown declaration ID 99"));

    let wrong_local = PEOPLE_IR.replacen("local 0", "local 99", 1);
    assert!(schema::parse_kdl(&wrong_local)
        .unwrap_err()
        .to_string()
        .contains("local ID is outside its binding scope"));

    let wrong_type = PEOPLE_IR.replace(
        "type {\n                            scalar \"i64\"",
        "type {\n                            scalar \"u64\"",
    );
    assert!(schema::parse_kdl(&wrong_type)
        .unwrap_err()
        .to_string()
        .contains("expected type i64, found u64"));

    let renumbered = PEOPLE_IR
        .replace("table 1", "table 99")
        .replace("row 1", "row 99");
    let schema = schema::parse_kdl(&renumbered).unwrap();
    assert!(schema.declaration(schema::DeclId(99)).is_some());
    assert_eq!(schema::print_kdl(&schema), renumbered);
}
