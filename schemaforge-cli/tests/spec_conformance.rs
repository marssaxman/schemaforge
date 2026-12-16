use std::ops::Range;
use std::path::Path;

use schemaforge::frontend::parse_ast_for_path;
use schemaforge::ir::schema::Diagnostic;
use schemaforge::passes::resolve_schema;

#[path = "support/generated_store.rs"]
mod generated_store_support;

const REGISTRY_SOURCE: &str = include_str!(
    "fixtures/conformance/file_registry/file_registry.schemaforge"
);

#[test]
fn file_registry_runs_through_the_public_build() {
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/conformance/file_registry");
    generated_store_support::build_and_run_host(
        &fixture,
        "file_registry",
        "schemaforge",
    );
}

#[test]
fn count_and_exists_run_through_the_public_build() {
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/conformance/count_and_exists");
    generated_store_support::build_and_run_host(
        &fixture,
        "count_and_exists",
        "schemaforge",
    );
}

#[test]
fn optional_unique_keys_run_through_the_public_build() {
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/conformance/optional_unique_keys");
    generated_store_support::build_and_run_host(
        &fixture,
        "optional_unique_keys",
        "schemaforge",
    );
}

#[test]
fn named_optionals_run_through_the_public_build() {
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/conformance/named_optionals");
    generated_store_support::build_and_run_host(
        &fixture,
        "named_optionals",
        "schemaforge",
    );
}

#[test]
fn sequence_terminal_sources_are_read_only() {
    let take = "from entry in Entry take entry";
    let source = format!(
        "dialect 1; schema read_only; table Entry {{ score: u64 }}\n\
         proc remove_and_count() -> u64 {{ return from ({take}) count; }}"
    );
    assert_eq!(
        validation_error(&source),
        Diagnostic {
            message: "take requires a mutable context".into(),
            span: Some(span_after(&source, "from (", take)),
            related: None,
        }
    );
}

#[test]
fn file_registry_rejects_a_missing_payload_initializer() {
    let source = REGISTRY_SOURCE.replacen(", state = state", "", 1);
    assert_eq!(
        validation_error(&source),
        Diagnostic {
            message: "missing initializer for state".into(),
            span: Some(span_after(&source, "insert ", "File")),
            related: Some(span_after(&source, "\n  ", "state")),
        }
    );
}

#[test]
fn file_registry_rejects_payload_equality() {
    let source = format!(
        "{REGISTRY_SOURCE}\nquery same_state(left: Payload, right: Payload) -> bool {{ left == right }}\n"
    );
    assert_eq!(
        validation_error(&source),
        Diagnostic {
            message: "opaque values do not support equality".into(),
            span: Some(span_after(&source, "{ ", "left")),
            related: None,
        }
    );
}

fn validation_error(source: &str) -> Diagnostic {
    let ast = parse_ast_for_path(Path::new("conformance.schemaforge"), source)
        .expect("parse conformance source");
    resolve_schema::run(&ast).expect_err("reject schema at validation")
}

fn span_after(source: &str, prefix: &str, token: &str) -> Range<usize> {
    let start =
        source.find(&format!("{prefix}{token}")).unwrap() + prefix.len();
    start..start + token.len()
}
