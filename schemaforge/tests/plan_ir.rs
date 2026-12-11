use std::path::Path;

use schemaforge::frontend::parse_ast_for_path;
use schemaforge::ir::{logical, plan, schema};
use schemaforge::passes::{lower_logical, plan_scan, resolve_schema};
use schemaforge::registry::find_pass;
use schemaforge::Error;

const PEOPLE: &str = include_str!(
    "../../schemaforge-cli/tests/fixtures/end-to-end/people/people_demo.schemaforge"
);
const LOGICAL: &str = include_str!(
    "../../schemaforge-cli/tests/fixtures/end-to-end/people/people_demo.logical.kdl"
);
const PLAN: &str = include_str!(
    "../../schemaforge-cli/tests/fixtures/end-to-end/people/people_demo.plan.kdl"
);

fn from_source(source: &str) -> plan::PlanIr {
    let ast =
        parse_ast_for_path(Path::new("schema.schemaforge"), source).unwrap();
    let schema = resolve_schema::run(&ast).unwrap();
    let logical = lower_logical::run(&schema).unwrap();
    plan_scan::run(&logical).unwrap()
}

fn verify_error(kdl: &str) -> schema::Diagnostic {
    let Err(Error::Plan(err)) = plan::parse_kdl(kdl) else {
        panic!("expected a physical plan verifier error");
    };
    err
}

#[test]
fn people_scan_plan_pass_matches_the_golden() {
    let pass = find_pass("plan-scan").unwrap();
    assert_eq!((pass.run)(LOGICAL).unwrap(), PLAN);
    let plan = plan::parse_kdl(PLAN).unwrap();
    plan::verify(&plan).unwrap();
    assert_eq!(plan::print_kdl(&plan), PLAN);
}

#[test]
fn writes_keep_input_order_and_reads_use_the_layout_slots() {
    let source = PEOPLE
        .replace(
            "  id: i64,\n  name: text,\n  age: i64,",
            "  age: i64,\n  id: i64,\n  name: text,",
        )
        .replace(
            "id = id, name = name, age = age",
            "name = name, age = age, id = id",
        );
    let plan = from_source(&source);
    let plan::DeclKind::Table(layout) = &plan.declarations[1].value.kind else {
        panic!("expected a vector layout");
    };
    let names: Vec<_> = layout
        .slots
        .iter()
        .map(|field| field.value.name.value.as_str())
        .collect();
    assert_eq!(names, ["age", "id", "name"]);

    let plan::DeclKind::Proc { body, .. } = &plan.declarations[2].value.kind
    else {
        panic!("expected the People proc");
    };
    let plan::Statement::Append(append) = &body.value[0].value else {
        panic!("expected an append");
    };
    let writes: Vec<_> = append
        .inputs
        .iter()
        .map(|write| {
            let plan::ValueKind::Local(local) = write.value.value.value.kind
            else {
                panic!("expected a parameter input");
            };
            (write.value.slot.value.0, local.0)
        })
        .collect();
    assert_eq!(writes, [(2, 1), (0, 2), (1, 0)]);

    let plan::DeclKind::Query { body, .. } = &plan.declarations[3].value.kind
    else {
        panic!("expected the People query");
    };
    let plan::ValueKind::VectorScan { projection, .. } = &body.value.kind
    else {
        panic!("expected a vector scan");
    };
    let plan::ValueKind::Construct { fields, .. } =
        &projection.value.value.value.kind
    else {
        panic!("expected a record construction");
    };
    let reads: Vec<_> = fields
        .iter()
        .map(|input| {
            let plan::ValueKind::LoadSlot { slot, .. } =
                &input.value.value.value.kind
            else {
                panic!("expected a slot read");
            };
            (input.value.field.value.0, slot.value.0)
        })
        .collect();
    assert_eq!(reads, [(0, 2), (1, 1)]);
}

#[test]
fn changing_logical_ids_does_not_change_slot_addresses() {
    // This table's ID field is used by the append and the query. The record
    // also has a field 0, in a different namespace.
    let input = LOGICAL
        .replace(
            "name \"people\"\n        field 0",
            "name \"people\"\n        field 34",
        )
        .replace(
            "field 0\n                    local 0",
            "field 34\n                    local 0",
        )
        .replace("member 0", "member 34");
    let logical = logical::parse_kdl(&input).unwrap();
    let plan = plan_scan::run(&logical).unwrap();
    assert_eq!(
        plan::print_kdl(&plan),
        PLAN.replace(
            "vector {\n            field 0",
            "vector {\n            field 34"
        ),
    );
}

#[test]
fn plan_verifier_checks_append_destinations() {
    let bad_slot = PLAN.replacen("slot 1", "slot 99", 1);
    assert_eq!(verify_error(&bad_slot).message, "unknown layout slot 99");

    let repeated = PLAN.replacen("slot 1", "slot 0", 1);
    assert_eq!(verify_error(&repeated).message, "duplicate append slot");

    let wrong_type = PLAN.replacen("slot 0", "slot 1", 1);
    assert_eq!(
        verify_error(&wrong_type).message,
        "expected type text, found i64"
    );
}

#[test]
fn delete_followed_by_fallible_arithmetic_requires_a_transaction() {
    let source = r#"dialect 1;
schema test;
table Entry { value: u64 }
proc remove_and_decrement(value: u64) -> u64 {
  delete entry in Entry where entry.value == value;
  return value - 1;
}
"#;
    let mut ir = from_source(source);
    let plan::DeclKind::Proc { transactional, .. } =
        &mut ir.declarations[1].value.kind
    else {
        panic!("expected a proc");
    };
    assert!(*transactional);
    *transactional = false;
    assert_eq!(
        verify_error(&plan::print_kdl(&ir)).message,
        "editing proc requires a transaction"
    );
}

#[test]
fn subtraction_folds_before_adapting_to_the_result_type() {
    let source = r#"dialect 1;
schema test;
query signed_min() -> i8 { 0 - 128 }
"#;
    let ir = from_source(source);
    let plan::DeclKind::Query { body, .. } = &ir.declarations[0].value.kind
    else {
        panic!("expected a query");
    };
    assert_eq!(
        body.value.kind,
        plan::ValueKind::Literal(schema::Literal::NegativeInteger(128))
    );
    assert_eq!(plan::parse_kdl(&plan::print_kdl(&ir)).unwrap(), ir);
}

#[test]
fn plan_verifier_checks_slot_loads_and_the_query_result() {
    let bad_slot = PLAN.replace(
        "                            slot 1",
        "                            slot 99",
    );
    assert_eq!(verify_error(&bad_slot).message, "unknown layout slot 99");
    let wrong_type = PLAN.replace(
        "                            slot 1",
        "                            slot 0",
    );
    assert_eq!(
        verify_error(&wrong_type).message,
        "expected type i64, found text"
    );

    let bad_result = PLAN.replacen(
        "result {\n            seq {\n                named 0\n            }",
        "result {\n            named 0",
        1,
    );
    assert_eq!(
        verify_error(&bad_result).message,
        "expected type PersonSummary, found seq<PersonSummary>"
    );
}

#[test]
fn physical_addresses_retain_source_spans() {
    let mut ir = from_source(PEOPLE);
    assert_eq!(plan::parse_kdl(&plan::print_kdl(&ir)).unwrap(), ir);
    let plan::DeclKind::Proc { body, .. } = &mut ir.declarations[2].value.kind
    else {
        panic!("expected the People proc");
    };
    let plan::Statement::Append(append) = &mut body.value[0].value else {
        panic!("expected an append");
    };
    let slot = &mut append.inputs[1].value.slot;
    let span = slot.span.clone().unwrap();
    assert_eq!(&PEOPLE[span.clone()], "name");
    slot.value = plan::Slot(99);
    let err = verify_error(&plan::print_kdl(&ir));
    assert_eq!(err.message, "unknown layout slot 99");
    assert_eq!(err.span, Some(span));
}
