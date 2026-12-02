use assert_cmd::Command;
use serde_json::Value;
use std::{collections::BTreeMap, fs};

const LEDGER: &str = "tests/fixtures/filter-ledger.ndjson";

fn check_filter(extra: &[&str], expected_ids: &[&str]) {
    // Use the ID only to retrieve original bytes. The caller supplies membership and order.
    let ledger = fs::read(LEDGER).unwrap();
    let mut rows = BTreeMap::new();
    for line in ledger.split_inclusive(|byte| *byte == b'\n') {
        let record: Value = serde_json::from_slice(line).unwrap();
        let id = record["id"].as_str().unwrap();
        assert!(rows.insert(id.to_owned(), line).is_none(), "duplicate {id}");
    }
    let expected = expected_ids
        .iter()
        .map(|id| rows[*id])
        .collect::<Vec<_>>()
        .concat();
    Command::new(assert_cmd::cargo::cargo_bin!("logsift"))
        .args([
            "filter",
            "--field",
            "region=east",
            "--field",
            "attempt=2",
            "--group-by",
            "lane",
            "--group",
            "fast",
            "--level",
            "warn",
            "--since",
            "2026-01-02T12:00:00Z",
            "--until",
            "2026-01-02T12:01:00Z",
            "--grep",
            "retry",
        ])
        .args(extra)
        .arg(LEDGER)
        .assert()
        .code(0)
        .stdout(expected);
}

#[test]
fn intersecting_filters_preserve_matching_lines_in_input_order() {
    check_filter(&[], &["U0", "S0", "M0", "O0"]);
}

#[test]
fn insensitive_grep_adds_only_the_mixed_case_message() {
    check_filter(&["-i"], &["U0", "C0", "S0", "M0", "O0"]);
}

#[test]
fn conflicting_values_for_one_field_emit_nothing() {
    check_filter(&["--field", "region=west"], &[]);
}
