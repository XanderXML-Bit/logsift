use assert_cmd::Command;
use serde_json::{Value, json};

// Signed seconds from 1970-01-01T00:00:00Z, regardless of the written offset.
const LEDGER: [&str; 11] = [
    // -10.125 (UTC 23:59:49.875)
    r#"{"time":"1970-01-01T00:59:49.875+01:00","level":40,"msg":"socket timeout"}"#,
    // -10.000 (UTC 23:59:50)
    r#"{"time":"1969-12-31T23:59:50Z","level":50,"msg":"write failed"}"#,
    // -0.251 (UTC 23:59:59.749)
    r#"{"time":"1969-12-31T23:59:59.749Z","level":40,"msg":"queue backed up"}"#,
    // -0.250 (UTC 23:59:59.750), lower bound in two spellings.
    r#"{ "time": "1970-01-01T00:59:59.750+01:00", "level":40, "msg":"retry queued" }"#,
    r#"{"time":"1969-12-31T23:59:59.75Z","level":50,"msg":"checksum mismatch"}"#,
    // 0.000 (UTC 00:00:00), included by the filter but too quiet for the reports' buckets.
    r#"{"time":"1970-01-01T00:00:00Z","level":30,"msg":"worker started"}"#,
    // +0.250 (UTC 00:00:00.250), upper bound in two spellings.
    r#"{ "msg":"slow read","level":40,"time":"1969-12-31T19:00:00.250-05:00" }"#,
    r#"{"time":"1970-01-01T00:00:00.25Z","level":40,"msg":"pool depleted"}"#,
    // +0.251 (UTC 00:00:00.251)
    r#"{"time":"1970-01-01T00:00:00.251Z","level":50,"msg":"request failed"}"#,
    // +10.125 (UTC 00:00:10.125)
    r#"{"time":"1969-12-31T19:00:10.125-05:00","level":60,"msg":"worker halted"}"#,
    // No instant. This is still a valid log record.
    r#"{"time":"not-a-timestamp","level":50,"msg":"clock unavailable"}"#,
];

const ORDERS: [(&str, [usize; 11]); 2] = [
    ("shuffled", [7, 10, 3, 8, 5, 0, 6, 2, 9, 4, 1]),
    ("reversed", [1, 4, 9, 2, 6, 0, 5, 8, 3, 10, 7]),
];

fn lines(rows: &[usize]) -> Vec<u8> {
    rows.iter()
        .flat_map(|&row| LEDGER[row].bytes().chain(*b"\n"))
        .collect()
}

fn run(args: &[&str], input: Vec<u8>) -> Vec<u8> {
    Command::new(assert_cmd::cargo::cargo_bin!("logsift"))
        .args(args)
        .arg("-")
        .write_stdin(input)
        .assert()
        .code(0)
        .stderr("")
        .get_output()
        .stdout
        .clone()
}

#[test]
fn filter_preserves_both_inclusive_bounds_in_input_order() {
    for ((name, order), matches) in ORDERS.into_iter().zip([[7, 3, 5, 6, 4], [4, 6, 5, 3, 7]]) {
        let output = run(
            &[
                "filter",
                "--since",
                "1969-12-31T23:59:59.75Z",
                "--until",
                "1970-01-01T00:00:00.25Z",
            ],
            lines(&order),
        );
        assert_eq!(
            std::str::from_utf8(&output).unwrap(),
            std::str::from_utf8(&lines(&matches)).unwrap(),
            "{name}: raw filter matches"
        );
    }
}

#[test]
fn summary_uses_utc_extrema_and_warn_minute() {
    for (name, order) in ORDERS {
        let output = run(
            &["summary", "--format", "json", "--top", "0"],
            lines(&order),
        );
        let summary: Value = serde_json::from_slice(&output).unwrap();
        assert_eq!(summary["total_records"], 11, "{name}: record count");
        assert_eq!(summary["unparsed_lines"], 0, "{name}: unparsed lines");
        assert_eq!(
            (&summary["first_timestamp"], &summary["last_timestamp"]),
            (
                &json!("1969-12-31T23:59:49.875Z"),
                &json!("1970-01-01T00:00:10.125Z"),
            ),
            "{name}: UTC range"
        );
        // Five warnings or above arrive before midnight and four after it.
        assert_eq!(
            summary["busiest_warn_minute"],
            json!({"start": "1969-12-31T23:59:00Z", "count": 5}),
            "{name}: busiest warning minute"
        );
    }
}

#[test]
fn bursts_use_fixed_windows_on_both_sides_of_epoch() {
    for (name, order) in ORDERS {
        let output = run(
            &[
                "bursts",
                "--format",
                "json",
                "--window",
                "10s",
                "--threshold",
                "1",
            ],
            lines(&order),
        );
        let report: Value = serde_json::from_slice(&output).unwrap();
        let windows: Vec<_> = report["bursts"]
            .as_array()
            .unwrap()
            .iter()
            .map(|window| json!([window["start"], window["end"], window["count"]]))
            .collect();
        // The row labels give four half-open windows: rows 0, 1-4, 6-8, and 9.
        assert_eq!(
            windows,
            [
                json!(["1969-12-31T23:59:40Z", "1969-12-31T23:59:50Z", 1]),
                json!(["1969-12-31T23:59:50Z", "1970-01-01T00:00:00Z", 4]),
                json!(["1970-01-01T00:00:00Z", "1970-01-01T00:00:10Z", 3]),
                json!(["1970-01-01T00:00:10Z", "1970-01-01T00:00:20Z", 1]),
            ],
            "{name}: fixed UTC windows"
        );
    }
}
