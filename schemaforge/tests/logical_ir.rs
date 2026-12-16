use std::path::Path;

use schemaforge::frontend::parse_ast_for_path;
use schemaforge::ir::{logical, plan, schema};
use schemaforge::passes::{lower_logical, resolve_schema};
use schemaforge::registry::find_pass;
use schemaforge::Error;

const PEOPLE: &str = include_str!(
    "../../schemaforge-cli/tests/fixtures/end-to-end/people/people_demo.schemaforge"
);
const SCHEMA: &str = include_str!(
    "../../schemaforge-cli/tests/fixtures/end-to-end/people/people_demo.ir.kdl"
);
const LOGICAL: &str = include_str!(
    "../../schemaforge-cli/tests/fixtures/end-to-end/people/people_demo.logical.kdl"
);
const DECLARATIONS_AND_VALUES: &str = include_str!(
    "../testdata/passes/lower-logical/declarations-and-values.schema.kdl"
);
const PREDICATES_AND_COUNT: &str = include_str!(
    "../testdata/passes/lower-logical/predicates-and-count.schema.kdl"
);

fn assert_logical_fixture(input: &str, expected: &str) {
    let pass = find_pass("lower-logical").unwrap();
    let output = (pass.run)(input).unwrap();
    assert_eq!(
        logical::parse_kdl(&output).unwrap(),
        logical::parse_kdl(expected).unwrap()
    );
}

#[test]
fn lowers_declarations_and_values_from_schema_kdl() {
    assert_logical_fixture(
        DECLARATIONS_AND_VALUES,
        include_str!(
            "../testdata/passes/lower-logical/declarations-and-values.logical.kdl"
        ),
    );
}

#[test]
fn lowers_predicates_and_count_from_schema_kdl() {
    assert_logical_fixture(
        PREDICATES_AND_COUNT,
        include_str!(
            "../testdata/passes/lower-logical/predicates-and-count.logical.kdl"
        ),
    );
}

#[test]
fn sequence_terminals_keep_their_source_and_filter_through_kdl() {
    let lower = find_pass("lower-logical").unwrap();
    let planner = find_pass("plan-scan").unwrap();
    for (terminal, result) in [("count", "u64"), ("exists-rows", "bool")] {
        let input = format!(
            r#"schema {{
    name "sequence_terminal"
    query 9 {{
        name "matching"
        parameters {{
            binding 4 {{ name "flags"; seq {{ scalar "bool"; }}; }}
        }}
        result {{ scalar "{result}"; }}
        {terminal} span="20..45" {{
            type {{ scalar "{result}"; }}
            from span="20..33" {{
                sequence-source {{
                    local 4 span="28..33" {{ type {{ seq {{ scalar "bool"; }}; }}; }}
                }}
                binding 7 span="25..26" {{ name "f"; scalar "bool"; }}
            }}
            where {{ local 7 span="40..41" {{ type {{ scalar "bool"; }}; }}; }}
        }}
    }}
}}
"#
        );
        let schema = schema::parse_kdl(&input).unwrap();
        let canonical = schema::print_kdl(&schema);
        assert_eq!(schema::parse_kdl(&canonical).unwrap(), schema);

        let lowered = (lower.run)(&canonical).unwrap();
        let expected =
            logical::parse_kdl(&input.replacen("schema {", "logical {", 1))
                .unwrap();
        assert_eq!(lowered, logical::print_kdl(&expected));

        let planned = (planner.run)(&lowered).unwrap();
        let expected =
            plan::parse_kdl(&input.replacen("schema {", "plan {", 1)).unwrap();
        assert_eq!(planned, plan::print_kdl(&expected));
    }
}

#[test]
fn rejects_invalid_values_at_the_schema_kdl_boundary() {
    let pass = find_pass("lower-logical").unwrap();
    for (original, malformed, message, span, related) in [
        (
            r#"query 62 span="475..481""#,
            r#"query 999 span="475..481""#,
            "unknown declaration ID 999",
            475..481,
            None,
        ),
        (
            r#"query 62 span="475..481""#,
            r#"query 21 span="475..481""#,
            "expected a query",
            475..481,
            Some(53..58),
        ),
        (
            r#"member 4 span="488..493""#,
            r#"member 999 span="488..493""#,
            "unknown field ID 999",
            488..493,
            None,
        ),
        (
            r#"local 27 span="519..524" { type { scalar "i16"; }; }"#,
            r#"local 27 span="519..524" { type { scalar "u16"; }; }"#,
            "expected type i16, found u16",
            519..524,
            None,
        ),
        (
            r#"local 38 span="630..636""#,
            r#"local 61 span="630..636""#,
            "local ID is outside its binding scope",
            630..636,
            None,
        ),
        (
            r#"name "value" span="544..549""#,
            r#"name "delta" span="544..549""#,
            "duplicate binding name",
            544..549,
            Some(462..467),
        ),
    ] {
        let input = DECLARATIONS_AND_VALUES.replacen(original, malformed, 1);
        let error = (pass.run)(&input).unwrap_err();
        let Error::Schema(diagnostic) = error else {
            panic!("expected a schema diagnostic for {malformed}, got {error}");
        };
        assert_eq!(
            diagnostic,
            schema::Diagnostic {
                message: message.into(),
                span: Some(span),
                related,
            },
            "for {malformed}"
        );
    }
}

#[test]
fn permits_reusing_a_binding_name_after_its_scope_ends() {
    let pass = find_pass("lower-logical").unwrap();
    // The inner `value` leaves scope before the outer `let` binds its result.
    let input = DECLARATIONS_AND_VALUES.replacen(
        r#"name "amount" span="507..513""#,
        r#"name "value" span="507..512""#,
        1,
    );
    (pass.run)(&input).unwrap();
}

fn lower(source: &str) -> logical::LogicalIr {
    let ast =
        parse_ast_for_path(Path::new("schema.schemaforge"), source).unwrap();
    let schema = resolve_schema::run(&ast).unwrap();
    lower_logical::run(&schema).unwrap()
}

#[test]
fn people_logical_pass_matches_the_golden() {
    let pass = find_pass("lower-logical").unwrap();
    assert_eq!((pass.run)(SCHEMA).unwrap(), LOGICAL);
    let ir = logical::parse_kdl(LOGICAL).unwrap();
    logical::verify(&ir).unwrap();
    assert_eq!(logical::print_kdl(&ir), LOGICAL);
}

#[test]
fn source_spans_survive_lowering_and_serialization() {
    let ir = lower(PEOPLE);
    let logical::DeclKind::Query { body, .. } = &ir.declarations[3].value.kind
    else {
        panic!("expected People query");
    };
    let logical::ValueKind::Collect(project) = &body.value.kind else {
        panic!("expected a collection");
    };
    let logical::Stream::Project { input, value, .. } = &project.value else {
        panic!("expected a projection");
    };
    let logical::Stream::Scan { table } = &input.value else {
        panic!("expected a scan");
    };
    let logical::ValueKind::Construct { fields, .. } = &value.value.kind else {
        panic!("expected record construction");
    };
    let logical::ValueKind::ReadField { field, .. } =
        &fields[0].value.value.value.kind
    else {
        panic!("expected a field read");
    };

    let text =
        |span: &Option<std::ops::Range<usize>>| &PEOPLE[span.clone().unwrap()];
    assert_eq!(text(&table.span), "people");
    assert_eq!(text(&input.span), "from person in people");
    assert!(text(&project.span).starts_with("select PersonSummary"));
    assert_eq!(text(&field.span), "name");
    assert_eq!(logical::parse_kdl(&logical::print_kdl(&ir)).unwrap(), ir);
}

#[test]
fn insert_statements_and_inputs_keep_source_order() {
    let source = PEOPLE.replace(
        "insert people { id = id, name = name, age = age };",
        "insert people { age = id, name = name, id = age };\n  \
         insert people { id = id, age = age, name = name };",
    );
    let ir = lower(&source);
    let logical::DeclKind::Proc { body, .. } = &ir.declarations[2].value.kind
    else {
        panic!("expected People procedure");
    };
    let inserts: Vec<_> = body
        .value
        .iter()
        .map(|stmt| {
            let logical::Statement::Insert(insert) = &stmt.value else {
                panic!("expected insert");
            };
            insert
                .fields
                .iter()
                .map(|field| {
                    let logical::ValueKind::Local(local) =
                        field.value.value.value.kind
                    else {
                        panic!("expected local input");
                    };
                    (field.value.field.value.0, local.0)
                })
                .collect::<Vec<_>>()
        })
        .collect();
    assert_eq!(
        inserts,
        [vec![(2, 0), (1, 1), (0, 2)], vec![(0, 0), (2, 2), (1, 1)]]
    );
    assert_eq!(logical::parse_kdl(&logical::print_kdl(&ir)).unwrap(), ir);
}

#[test]
fn verifier_checks_scan_targets_and_keeps_both_diagnostic_spans() {
    let mut ir = lower(PEOPLE);
    let record_span = ir.declarations[0].value.name.span.clone();
    let logical::DeclKind::Query { body, .. } =
        &mut ir.declarations[3].value.kind
    else {
        panic!("expected People query");
    };
    let logical::ValueKind::Collect(project) = &mut body.value.kind else {
        panic!("expected a collection");
    };
    let logical::Stream::Project { input, .. } = &mut project.value else {
        panic!("expected a projection");
    };
    let logical::Stream::Scan { table } = &mut input.value else {
        panic!("expected a scan");
    };
    let table_span = table.span.clone();
    table.value = schema::DeclId(0);

    let Err(Error::Logical(err)) = logical::parse_kdl(&logical::print_kdl(&ir))
    else {
        panic!("expected a logical verifier error");
    };
    assert_eq!(err.message, "PersonSummary is not a table");
    assert_eq!(err.span, table_span);
    assert_eq!(err.related, record_span);
}

#[test]
fn verifier_checks_query_result_types() {
    let ir = LOGICAL.replacen(
        "result {\n            seq {\n                named 0\n            }",
        "result {\n            named 0",
        1,
    );
    let Err(Error::Logical(err)) = logical::parse_kdl(&ir) else {
        panic!("expected a logical verifier error");
    };
    assert_eq!(
        err.message,
        "expected type PersonSummary, found seq<PersonSummary>"
    );
}

#[test]
fn verifier_accepts_consistent_id_renaming() {
    let renamed = LOGICAL
        .replace("table 1", "table 99")
        .replace("row 1", "row 99");
    let ir = logical::parse_kdl(&renamed).unwrap();
    assert_eq!(logical::print_kdl(&ir), renamed);
}
