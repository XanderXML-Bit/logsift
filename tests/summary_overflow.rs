use assert_cmd::Command;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::fmt::Write;

// Pin the limit in the README, not the accumulator's constant.
const NAMED_LIMIT: usize = 10_000;
const OTHER: &str = "<other>";

type Record = (String, bool);

fn ledger(group_count: usize) -> Vec<Record> {
    let mut records = Vec::new();
    for group in 0..group_count {
        let repeats = match group {
            0 => 2,
            NAMED_LIMIT => 4,
            _ => 1,
        };
        for repeat in 0..repeats {
            records.push((format!("group-{group:05}"), (group + repeat) % 2 != 0));
        }
    }
    // A previously seen group returns after the last new group.
    records.push(("group-00001".into(), false));
    records
}

fn summarize(ledger: &[Record], case: &str) -> BTreeMap<String, u64> {
    let mut input = String::new();
    let mut warnings = 0;
    for (group, warn) in ledger {
        warnings += usize::from(*warn);
        writeln!(
            input,
            "{}",
            json!({"component": group, "level": if *warn { 40 } else { 30 },
                   "msg": "worker ready", "time": "2026-01-01T00:00:00Z"})
        )
        .unwrap();
    }
    let mut command = Command::new(assert_cmd::cargo::cargo_bin!("logsift"));
    let output = command
        .args([
            "summary",
            "--group-by",
            "component",
            "--format",
            "json",
            "-",
        ])
        .write_stdin(input)
        .assert()
        .success()
        .stderr("");
    let report: Value = serde_json::from_slice(&output.get_output().stdout).expect(case);
    assert_eq!(
        report["total_records"],
        ledger.len(),
        "{case}: total records"
    );
    assert_eq!(report["unparsed_lines"], 0, "{case}: unparsed lines");
    assert_eq!(
        report["levels"],
        json!({"trace": 0, "debug": 0, "info": ledger.len() - warnings,
               "warn": warnings, "error": 0, "fatal": 0}),
        "{case}: level counts"
    );
    serde_json::from_value(report["groups"].clone()).expect(case)
}

#[test]
fn summary_accounts_for_groups_at_the_named_limit() {
    let overflow = ledger(NAMED_LIMIT + 1);
    // The small control includes the groups at both ends of the overflow input.
    let control = overflow
        .iter()
        .filter(|(group, _)| {
            matches!(
                group.as_str(),
                "group-00000" | "group-00001" | "group-10000"
            )
        })
        .cloned()
        .collect();
    for (case, mut records) in [
        ("small control", control),
        ("below limit", ledger(NAMED_LIMIT - 1)),
        ("at limit", ledger(NAMED_LIMIT)),
        ("above limit", overflow),
    ] {
        let mut expected = BTreeMap::new();
        for (group, _) in &records {
            *expected.entry(group.clone()).or_insert(0) += 1;
        }
        for order in ["forward", "reverse"] {
            let case = format!("{case}, {order}");
            let mut observed = summarize(&records, &case);
            let other = observed.remove(OTHER);
            assert_eq!(
                observed.len(),
                expected.len().min(NAMED_LIMIT),
                "{case}: named groups"
            );

            // The README does not say which names survive. Count all omitted records.
            let folded: u64 = expected
                .iter()
                .filter(|(group, _)| !observed.contains_key(*group))
                .map(|(_, count)| count)
                .sum();
            assert_eq!(
                other,
                (folded > 0).then_some(folded),
                "{case}: {OTHER} count"
            );
            for (group, count) in observed {
                assert_eq!(
                    Some(&count),
                    expected.get(group.as_str()),
                    "{case}: count for {group}"
                );
            }
            records.reverse();
        }
    }
}

#[test]
fn summary_conserves_counts_with_a_literal_other_group() {
    for groups in [2, NAMED_LIMIT + 1] {
        let mut records = ledger(groups);
        records.extend([(OTHER.into(), false), (OTHER.into(), true)]);
        let case = format!("literal {OTHER} after {groups} ordinary groups");
        let observed = summarize(&records, &case);
        // The schema gives the literal name and the rollup the same key.
        // Check conservation without requiring a particular split.
        assert_eq!(
            observed.values().sum::<u64>(),
            records.len() as u64,
            "{case}: group sum"
        );
    }
}
