use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::thread;

use schemaforge::frontend::parse_ast_for_path;
use schemaforge::ir::ast;

#[test]
fn people_compiler_passes_match_goldens() {
    assert_pass_chain(&fixture("people"));
}

fn assert_pass_chain(fixture: &Path) {
    let mut input = read(&fixture.join("schema.ast.kdl"));
    for (pass, golden) in [
        ("resolve-schema", "schema.ir.kdl"),
        ("lower-logical", "schema.logical.kdl"),
        ("plan-scan", "schema.plan.kdl"),
    ] {
        let path = fixture.join(golden);
        let output = pass_stdout(pass, &input);
        assert_eq!(
            output,
            read(&path),
            "{pass} differs from {}",
            path.display()
        );
        input = output;
    }
}

#[test]
fn people_pass_chain_preserves_spans_in_output_and_diagnostics() {
    let path = fixture("people").join("schema.schemaforge");
    let source = read(&path);
    let ast = parse_ast_for_path(&path, &source).expect("parse People source");
    let schema = pass_stdout("resolve-schema", &ast::print_kdl(&ast));
    let logical = pass_stdout("lower-logical", &schema);
    let plan = pass_stdout("plan-scan", &logical);

    let target = span_after(&source, "from person in ", "people");
    let record = span_after(&source, "type ", "PersonSummary");
    let scan_table = format!("table 1 span=\"{target}\"");
    assert!(plan.contains(&scan_table), "plan lost the scan target span");

    let invalid =
        logical.replacen(&scan_table, &format!("table 0 span=\"{target}\""), 1);
    assert_ne!(invalid, logical, "could not find the logical scan target");

    let output = run_pass("plan-scan", &invalid);
    assert_eq!(output.status.code(), Some(1));
    assert!(output.stdout.is_empty());
    assert_eq!(
        String::from_utf8_lossy(&output.stderr),
        format!("error: logical IR error: PersonSummary is not a table at byte {target} (related declaration at byte {record})\n"),
    );
}

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/end-to-end")
        .join(name)
}

fn read(path: &Path) -> String {
    fs::read_to_string(path)
        .unwrap_or_else(|err| panic!("read {}: {err}", path.display()))
}

fn span_after(source: &str, prefix: &str, name: &str) -> String {
    let start = source
        .find(&format!("{prefix}{name}"))
        .expect("source span")
        + prefix.len();
    format!("{start}..{}", start + name.len())
}

fn pass_stdout(pass: &str, input: &str) -> String {
    let output = run_pass(pass, input);
    assert!(
        output.status.success(),
        "{pass} failed with {}\n{}",
        output.status,
        String::from_utf8_lossy(&output.stderr),
    );
    String::from_utf8(output.stdout)
        .unwrap_or_else(|err| panic!("{pass} produced invalid UTF-8: {err}"))
}

fn run_pass(pass: &str, input: &str) -> Output {
    let mut child = Command::new(env!("CARGO_BIN_EXE_schemaforge-cli"))
        .args(["run-pass", pass, "--in", "-", "--out", "-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap_or_else(|err| panic!("start {pass}: {err}"));
    let mut stdin = child.stdin.take().expect("piped stdin");
    thread::scope(|scope| {
        let writer = scope.spawn(move || stdin.write_all(input.as_bytes()));
        let output = child
            .wait_with_output()
            .unwrap_or_else(|err| panic!("wait for {pass}: {err}"));
        let written = writer.join().expect("stdin writer");
        if output.status.success() {
            written
                .unwrap_or_else(|err| panic!("write input to {pass}: {err}"));
        }
        output
    })
}
