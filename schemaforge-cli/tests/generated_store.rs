use std::path::Path;

#[path = "support/generated_store.rs"]
mod generated_store_support;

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
    generated_store_support::build_and_run_host(
        &fixture,
        schema,
        input_extension,
    );
}
