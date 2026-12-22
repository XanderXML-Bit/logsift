use assert_cmd::Command;
use logsift::{
    Record,
    level::Level,
    report::{Bursts, Summary},
};
use serde_json::{Value, json};

const LEDGER: &str = include_str!("fixtures/report-ledger.ndjson");
const ORDERED: [usize; 9] = [0, 1, 2, 3, 4, 5, 6, 7, 8];
const REVERSED: [usize; 9] = [8, 7, 6, 5, 4, 3, 2, 1, 0];
const SHUFFLED: [usize; 9] = [6, 3, 7, 0, 8, 2, 1, 5, 4];

fn input(order: &[usize]) -> String {
    let lines: Vec<_> = LEDGER.lines().collect();
    order.iter().map(|&i| format!("{}\n", lines[i])).collect()
}

fn report(args: &[&str], ledger: &str) -> Value {
    let result = Command::new(assert_cmd::cargo::cargo_bin!("logsift"))
        .args(args)
        .args(["--format", "json"])
        .write_stdin(ledger)
        .assert()
        .success()
        .stderr("");
    serde_json::from_slice(&result.get_output().stdout).unwrap()
}

fn utc(clock: &str) -> String {
    format!("2026-01-15T12:{clock}Z")
}

// Row membership and UTC extrema come from the ledger, not from logsift.
fn template(
    order: &[usize],
    name: &str,
    rows: &[usize],
    high: &str,
    first: &str,
    last: &str,
) -> Value {
    let id = *order.iter().find(|i| rows.contains(i)).unwrap();
    let example: Value = serde_json::from_str(LEDGER.lines().nth(id).unwrap()).unwrap();
    json!({"template": format!("{name} <n>"), "count": rows.len(), "highest_level": high,
           "first_seen": utc(first), "last_seen": utc(last), "example": example["msg"]})
}

fn window(start: &str, end: &str, count: u64, templates: &[Value]) -> Value {
    json!({"start": utc(start), "end": utc(end), "count": count, "top_templates": templates})
}

#[test]
fn reports_match_the_same_ledger_in_three_orders() {
    for order in [ORDERED, REVERSED, SHUFFLED] {
        let ledger = input(&order);
        let summary = report(&["summary"], &ledger);
        let t = |name, rows: &[usize], high, first, last| {
            template(&order, name, rows, high, first, last)
        };
        assert_eq!(
            summary,
            json!({
                "total_records": 9, "unparsed_lines": 0,
                "first_timestamp": utc("00:04"), "last_timestamp": utc("02:01"),
                "levels": {"trace":0,"debug":0,"info":1,"warn":3,"error":3,"fatal":2},
                "groups": {"api":5,"queue":4},
                "busiest_warn_minute": {"start":utc("00:00"),"count":3},
                "top_templates": [t("job", &[0,2,3,5,8], "fatal", "00:04", "01:03"),
                                  t("alarm", &[6,7], "error", "01:09", "02:01"),
                                  t("retry", &[1,4], "fatal", "00:08", "01:00")]
            }),
            "summary order: {order:?}"
        );
        let windows = [
            window(
                "00:00",
                "01:00",
                3,
                &[
                    t("job", &[2, 3], "error", "00:08", "00:59"),
                    t("retry", &[1], "warn", "00:08", "00:08"),
                ],
            ),
            window(
                "01:00",
                "02:00",
                3,
                &[
                    t("alarm", &[6], "warn", "01:09", "01:09"),
                    t("job", &[5], "error", "01:03", "01:03"),
                    t("retry", &[4], "fatal", "01:00", "01:00"),
                ],
            ),
            window(
                "02:00",
                "03:00",
                1,
                &[t("alarm", &[7], "error", "02:01", "02:01")],
            ),
        ];
        for (threshold, expected) in [("1", &windows[..]), ("3", &windows[..2])] {
            let actual = report(&["bursts", "--threshold", threshold], &ledger);
            assert_eq!(
                actual,
                json!({"bursts": expected}),
                "threshold {threshold}, order {order:?}"
            );
        }
    }
}

#[test]
fn crossing_the_boundary_breaks_the_tie() {
    let shifted = LEDGER.replacen("12:00:59Z", "12:01:00Z", 1);
    let summary = report(&["summary"], &shifted);
    assert_eq!(summary["total_records"], 9);
    assert_eq!(
        summary["busiest_warn_minute"],
        json!({"start":utc("01:00"),"count":4})
    );
    let bursts = report(&["bursts", "--threshold", "1"], &shifted);
    let counts: Vec<_> = bursts["bursts"]
        .as_array()
        .unwrap()
        .iter()
        .map(|w| (w["start"].clone(), w["count"].clone()))
        .collect();
    assert_eq!(
        json!(counts),
        json!([[utc("00:00"), 2], [utc("01:00"), 4], [utc("02:00"), 1]])
    );
}

// The CLI fixes the cap at 10,000. Use the report API to exercise admission with nine rows.
#[test]
fn cap_keeps_the_first_named_template_per_bucket() {
    for (order, named, count, first_window_named) in [
        (ORDERED, "job <n>", 5, "retry <n>"),
        (REVERSED, "job <n>", 5, "job <n>"),
        (SHUFFLED, "alarm <n>", 2, "job <n>"),
    ] {
        let mut summary = Summary::new("component".into(), 1).unwrap();
        let mut bursts = Bursts::new(Level::Warn, 60, 1).unwrap();
        for line in input(&order).lines() {
            let row = Record::parse(line.as_bytes().to_vec()).unwrap();
            summary.add(&row).unwrap();
            bursts.add(&row).unwrap();
        }
        let summary = summary.finish(2).unwrap();
        let counts = |items: &[logsift::report::TemplateReport], name: &str| {
            items.iter().find(|t| t.template == name).unwrap().count
        };
        assert_eq!(summary.top_templates.len(), 2);
        assert_eq!(counts(&summary.top_templates, named), count);
        assert_eq!(counts(&summary.top_templates, "<other>"), 9 - count);
        let windows = bursts.finish(1).unwrap();
        let first = &windows[0].top_templates;
        let kept = if first_window_named == "job <n>" {
            2
        } else {
            1
        };
        assert_eq!(counts(first, first_window_named), kept);
        assert_eq!(counts(first, "<other>"), 3 - kept);
        assert_eq!(windows[2].top_templates[0].template, "alarm <n>");
    }
}
