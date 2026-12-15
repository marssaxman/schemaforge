use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicUsize, Ordering};

#[test]
fn people_runs_in_a_generated_rust_store() {
    build_and_run_host("people", "people_demo", "schemaforge");
}

#[test]
fn people_ast_kdl_builds_a_working_rust_store() {
    build_and_run_host("people", "people_demo", "ast.kdl");
}

#[test]
fn cataclysm_swaps_two_occupied_squares() {
    build_and_run_host("cataclysm", "creature_tracker", "schemaforge");
}

#[test]
fn codespan_distinguishes_empty_and_missing_lines() {
    build_and_run_host("codespan", "source_lines", "schemaforge");
}

#[test]
fn cargo_preserves_neighbor_groups_and_declaration_reasons() {
    build_and_run_host("cargo", "resolved_dependencies", "schemaforge");
}

#[test]
fn vfs_coalesces_changes_and_rolls_back_replacement_and_take() {
    build_and_run_host("vfs", "virtual_files", "schemaforge");
}

#[test]
fn leveldb_pins_keep_replaced_entries_alive() {
    build_and_run_host("leveldb", "cache", "schemaforge");
}

#[test]
fn imgui_preserves_selection_order_across_display_changes() {
    build_and_run_host("imgui", "selection", "schemaforge");
}

#[test]
fn mpd_preserves_occurrence_identity_and_independent_queue_orders() {
    build_and_run_host("mpd", "music_queue", "schemaforge");
}

#[test]
fn libtorrent_counts_piece_memberships_and_rolls_back_failed_bulk_insert() {
    build_and_run_host("libtorrent", "piece_availability", "schemaforge");
}

#[test]
fn ninja_admits_and_reserves_jobs_in_priority_order() {
    build_and_run_host("ninja", "job_pools", "schemaforge");
}

#[test]
fn ripgrep_resolves_rule_precedence_eligibility_and_provenance() {
    build_and_run_host("ripgrep", "ignore_rules", "schemaforge");
}

#[test]
fn ordered_edits_observe_limits_and_pipeline_stage_failures() {
    build_and_run_host("ordered_edits", "ordered_edits", "schemaforge");
}

#[test]
fn sequence_selectors_preserve_order_and_pipeline_evaluation() {
    build_and_run_host(
        "sequence_selection",
        "sequence_selection",
        "schemaforge",
    );
}

#[test]
fn identity_removal_checks_and_rolls_back_incoming_references() {
    build_and_run_host("reference_edits", "reference_edits", "schemaforge");
}

fn build_and_run_host(scenario: &str, schema: &str, input_extension: &str) {
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/end-to-end")
        .join(scenario);
    let scratch = Scratch::new(scenario);
    let input = fixture.join(format!("{schema}.{input_extension}"));
    let build = Command::new(env!("CARGO_BIN_EXE_schemaforge-cli"))
        .current_dir(&scratch.0)
        .arg("build")
        .arg(&input)
        .output()
        .expect("run schemaforge-cli build");
    successful(&build, scenario, "build");

    let relative = String::from_utf8(build.stdout).expect("UTF-8 output path");
    let crate_dir = scratch.0.join(relative.trim_end_matches(['\n', '\r']));
    let tests = crate_dir.join("tests");
    fs::create_dir_all(&tests).expect("create generated crate test directory");
    fs::copy(fixture.join("host.rs"), tests.join("host.rs"))
        .expect("install host test");
    let source = format!("{schema}.schemaforge");
    fs::copy(fixture.join(&source), tests.join(&source))
        .expect("install schema source for host diagnostic checks");
    let host = Command::new(env!("CARGO"))
        .current_dir(&crate_dir)
        .env("CARGO_TARGET_DIR", scratch.0.join("cargo-target"))
        .args(["test", "--offline", "--test", "host"])
        .output()
        .expect("compile and run generated crate host test");
    successful(&host, scenario, "host test");
}

fn successful(output: &Output, scenario: &str, step: &str) {
    assert!(
        output.status.success(),
        "{scenario} {step} failed with {}\n{}\n{}",
        output.status,
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr),
    );
}

struct Scratch(PathBuf);

impl Scratch {
    fn new(scenario: &str) -> Self {
        static NEXT_DIR: AtomicUsize = AtomicUsize::new(0);
        loop {
            let serial = NEXT_DIR.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir().join(format!(
                "schemaforge-{scenario}-{}-{serial}",
                std::process::id()
            ));
            match fs::create_dir(&path) {
                Ok(()) => return Self(path),
                Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => {
                }
                Err(err) => {
                    panic!("create test directory {}: {err}", path.display())
                }
            }
        }
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
