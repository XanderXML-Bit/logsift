//! A signed and an unsigned decimal with a unit are the same message.

use assert_cmd::Command;
use serde_json::{Value, json};

const LEDGER: &str = concat!(
    r#"{"level":40,"time":"2026-02-17T00:00:13Z","msg":"render 3.25ms failed on sled7"}"#,
    "\n",
    r#"{"level":50,"time":"2026-02-17T00:00:03Z","msg":"render +3.25ms failed on sled7"}"#,
    "\n",
);

fn report(args: &[&str]) -> Value {
    let result = Command::new(assert_cmd::cargo::cargo_bin!("logsift"))
        .args(args)
        .args(["--format", "json"])
        .write_stdin(LEDGER)
        .assert()
        .success();
    serde_json::from_slice(&result.get_output().stdout).unwrap()
}

fn templates(rows: &Value) -> Value {
    rows.as_array()
        .unwrap()
        .iter()
        .map(|row| json!([row["template"], row["count"]]))
        .collect()
}

#[test]
fn summary_counts_signed_and_unsigned_decimals_together() {
    assert_eq!(
        templates(&report(&["summary"])["top_templates"]),
        json!([["render <n> failed on sled<n>", 2]])
    );
}

#[test]
fn bursts_counts_signed_and_unsigned_decimals_together() {
    let report = report(&["bursts", "--threshold", "1"]);
    assert_eq!(report["bursts"].as_array().unwrap().len(), 1);
    assert_eq!(
        templates(&report["bursts"][0]["top_templates"]),
        json!([["render <n> failed on sled<n>", 2]])
    );
}
