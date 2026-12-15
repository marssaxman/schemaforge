use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::thread;

use schemaforge::frontend::parse_ast_for_path;
use schemaforge::ir::{ast, logical, plan, schema};

#[test]
fn people_compiler_passes_match_goldens() {
    assert_pass_chain(&fixture("people").join("people_demo.schemaforge"));
}

#[test]
fn cataclysm_edit_round_trips_through_the_public_passes() {
    let mut parsed =
        round_trip(&fixture("cataclysm").join("creature_tracker.schemaforge"));
    let swap = parsed
        .declarations
        .iter_mut()
        .find(|decl| decl.value.name.value == "swap")
        .unwrap();
    let plan::DeclKind::Proc { transactional, .. } = &mut swap.value.kind
    else {
        panic!("expected the swap proc");
    };
    assert!(*transactional);
    *transactional = false;
    let error = plan::parse_kdl(&plan::print_kdl(&parsed)).unwrap_err();
    assert!(error
        .to_string()
        .contains("editing proc requires a transaction"));
}

#[test]
fn codespan_lookup_round_trips_through_the_public_passes() {
    let physical =
        round_trip(&fixture("codespan").join("source_lines.schemaforge"));
    let serialized = plan::print_kdl(&physical);
    let invalid = serialized.replacen("load-ref-slot", "load-slot", 1);
    assert_ne!(invalid, serialized);
    let error = plan::parse_kdl(&invalid).unwrap_err();
    assert!(error.to_string().contains("slot load requires a table row"));
}

#[test]
fn cargo_round_trips_through_the_public_passes() {
    round_trip(&fixture("cargo").join("resolved_dependencies.schemaforge"));
}

#[test]
fn vfs_round_trips_through_the_public_passes() {
    let mut physical =
        round_trip(&fixture("vfs").join("virtual_files.schemaforge"));
    let drain = physical
        .declarations
        .iter_mut()
        .find(|decl| decl.value.name.value == "drain_checked")
        .unwrap();
    let plan::DeclKind::Proc { transactional, .. } = &mut drain.value.kind
    else {
        panic!("expected the drain proc");
    };
    assert!(*transactional);
    *transactional = false;
    let error = plan::parse_kdl(&plan::print_kdl(&physical)).unwrap_err();
    assert!(error
        .to_string()
        .contains("editing proc requires a transaction"));
}

#[test]
fn leveldb_round_trips_through_the_public_passes() {
    round_trip(&fixture("leveldb").join("cache.schemaforge"));
}

#[test]
fn imgui_round_trips_through_the_public_passes() {
    round_trip(&fixture("imgui").join("selection.schemaforge"));
}

#[test]
fn mpd_round_trips_through_the_public_passes() {
    round_trip(&fixture("mpd").join("music_queue.schemaforge"));
}

#[test]
fn libtorrent_round_trips_through_the_public_passes() {
    round_trip(&fixture("libtorrent").join("piece_availability.schemaforge"));
}

#[test]
fn ninja_round_trips_through_the_public_passes() {
    round_trip(&fixture("ninja").join("job_pools.schemaforge"));
}

#[test]
fn ripgrep_round_trips_through_the_public_passes() {
    round_trip(&fixture("ripgrep").join("ignore_rules.schemaforge"));
}

#[test]
fn ordered_edits_round_trip_through_the_public_passes() {
    round_trip(&fixture("ordered_edits").join("ordered_edits.schemaforge"));
}

#[test]
fn sequence_selection_round_trips_through_the_public_passes() {
    round_trip(
        &fixture("sequence_selection").join("sequence_selection.schemaforge"),
    );
}

fn round_trip(path: &Path) -> plan::PlanIr {
    let ast =
        parse_ast_for_path(path, read(path)).expect("parse fixture source");
    let schema = pass_stdout("resolve-schema", &ast::print_kdl(&ast));
    let parsed = schema::parse_kdl(&schema).expect("decode fixture schema IR");
    assert_eq!(schema::print_kdl(&parsed), schema);
    let logical = pass_stdout("lower-logical", &schema);
    let parsed =
        logical::parse_kdl(&logical).expect("decode fixture logical IR");
    assert_eq!(logical::print_kdl(&parsed), logical);
    let physical = pass_stdout("plan-scan", &logical);
    let parsed =
        plan::parse_kdl(&physical).expect("decode fixture physical plan");
    assert_eq!(plan::print_kdl(&parsed), physical);
    parsed
}

fn assert_pass_chain(source: &Path) {
    let mut input = read(&source.with_extension("ast.kdl"));
    for (pass, extension) in [
        ("resolve-schema", "ir.kdl"),
        ("lower-logical", "logical.kdl"),
        ("plan-scan", "plan.kdl"),
    ] {
        let path = source.with_extension(extension);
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
    let path = fixture("people").join("people_demo.schemaforge");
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
