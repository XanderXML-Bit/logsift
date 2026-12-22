use assert_cmd::Command;
use flate2::{Compression, write::GzEncoder};
use logsift::input::MAX_LINE_BYTES;
use predicates::prelude::*;
use std::{
    fs,
    io::{BufRead, BufReader, Write},
    path::PathBuf,
    process::{Child, Command as ProcessCommand, ExitStatus, Stdio},
    thread,
    time::Duration,
};
use tempfile::tempdir;

fn fixture() -> &'static str {
    "tests/fixtures/app.log"
}

fn binary() -> PathBuf {
    assert_cmd::cargo::cargo_bin!("logsift").into()
}

fn command() -> Command {
    Command::new(binary())
}

fn gzip_member(bytes: &[u8]) -> Vec<u8> {
    let mut encoder = GzEncoder::new(Vec::new(), Compression::default());
    encoder.write_all(bytes).unwrap();
    encoder.finish().unwrap()
}

#[test]
fn summary_reports_counts_and_json_schema() {
    let mut command = command();
    command.args(["summary", "--format", "json", fixture()]);
    command.assert().success().stdout(
        predicate::str::contains("\"total_records\": 14")
            .and(predicate::str::contains("\"unparsed_lines\": 2"))
            .and(predicate::str::contains("\"top_templates\"")),
    );
}

fn split_summary(format: &str, input: impl Into<Vec<u8>>) -> Vec<u8> {
    command()
        .args([
            "summary",
            "--group-contract",
            "split-v2",
            "--format",
            format,
        ])
        .write_stdin(input)
        .assert()
        .success()
        .get_output()
        .stdout
        .clone()
}

#[test]
fn split_summary_partitions_both_arrival_orders() {
    let numbered = (0..9_998).map(|n| format!("g{n:04}")).collect::<Vec<_>>();
    let names = ["<other>", "<other>", "~<other>"]
        .into_iter()
        .chain(numbered.iter().map(String::as_str))
        .chain(["x", "x", "y"]);
    let forward = names.collect::<Vec<_>>();
    for (mut names, reversed) in [
        (forward.clone(), false),
        (forward.into_iter().rev().collect(), true),
    ] {
        names.push("g0000");
        let input: String = names
            .iter()
            .map(|name| {
                format!(
                    "{}\n",
                    serde_json::json!({"level": 30, "msg": "same", "component": name})
                )
            })
            .collect();
        let output = split_summary("json", input);
        let report: serde_json::Value = serde_json::from_slice(&output).unwrap();
        let groups = report["groups"].as_object().unwrap();
        assert_eq!(report["group_contract"], "split-v2");
        assert_eq!(report["total_records"], 10_005);
        assert_eq!(groups.len(), 10_000);
        assert_eq!(groups["g0000"], 2);
        for group in &numbered[1..] {
            assert_eq!(groups[group], 1, "{group}");
        }
        let (literal_other, other_names) = if reversed {
            assert!(!groups.contains_key("<other>"));
            assert!(!groups.contains_key("~<other>"));
            assert_eq!(groups["x"], 2);
            assert_eq!(groups["y"], 1);
            (2, 1)
        } else {
            assert_eq!(groups["<other>"], 2);
            assert_eq!(groups["~<other>"], 1);
            assert!(!groups.contains_key("x"));
            assert!(!groups.contains_key("y"));
            (0, 3)
        };
        assert_eq!(
            report["group_overflow"],
            serde_json::json!({"literal_other": literal_other, "other_names": other_names})
        );
        assert_eq!(
            groups.values().map(|n| n.as_u64().unwrap()).sum::<u64>() + literal_other + other_names,
            report["total_records"].as_u64().unwrap()
        );
    }
}

#[test]
fn split_summary_emits_both_zero_counters_for_empty_input() {
    let output = split_summary("json", "");
    let report: serde_json::Value = serde_json::from_slice(&output).unwrap();
    assert_eq!(report["group_contract"], "split-v2");
    assert_eq!(report["total_records"], 0);
    assert_eq!(report["groups"], serde_json::json!({}));
    assert_eq!(
        report["group_overflow"],
        serde_json::json!({"literal_other": 0, "other_names": 0})
    );
    assert!(output.starts_with(b"{\n  "));
    assert!(output.ends_with(b"\n}\n"));
}

#[test]
fn split_summary_preserves_fallback_truncation_and_text_escaping() {
    let prefix = format!("{}é", "a".repeat(508));
    let input = format!(
        "{{\"level\":30,\"msg\":\"same\",\"component\":\"{prefix}012\"}}\n\
         {{\"level\":30,\"msg\":\"same\",\"name\":\"{prefix}345\"}}\n\
         {{\"level\":30,\"msg\":\"same\",\"name\":\"<other>\"}}\n\
         {{\"level\":30,\"msg\":\"same\",\"name\":\"a\\u001bb\"}}\n\
         malformed\n"
    );
    let short = format!("{}…", "a".repeat(508));
    let report: serde_json::Value =
        serde_json::from_slice(&split_summary("json", input.clone())).unwrap();
    assert_eq!(report["total_records"], 4);
    assert_eq!(report["unparsed_lines"], 1);
    assert_eq!(
        report["groups"],
        serde_json::json!({(short.clone()): 2, "<other>": 1, "a\u{1b}b": 1})
    );
    let text = String::from_utf8(split_summary("text", input)).unwrap();
    assert!(text.starts_with("Group contract: split-v2\n"));
    assert!(text.contains(&format!(
        "\nGroups\n  {:<24} {:>8}\n  {:<24} {:>8}\n  {short} {:>8}\n\nOverflow records\n  literal <other>: 0\n  other group names: 0\n\nTop templates\n",
        "<other>", 1, "a\\u{1b}b", 1, 2
    )));
}

#[test]
fn filter_preserves_original_line_bytes() {
    let expected = fs::read_to_string(fixture())
        .unwrap()
        .lines()
        .find(|line| line.contains("job 105"))
        .unwrap()
        .to_owned()
        + "\n";
    let mut command = command();
    command.args(["filter", "--field", "job=105", fixture()]);
    command.assert().success().stdout(expected);
}

#[test]
fn filter_concatenates_unterminated_raw_records_across_files() {
    let directory = tempdir().unwrap();
    let first = directory.path().join("a.log");
    let second = directory.path().join("b.log");
    let first_bytes = br#"{"level":50,"msg":"first"}"#;
    let second_bytes = b"{\"level\":50,\"msg\":\"second\"}\n";
    fs::write(&first, first_bytes).unwrap();
    fs::write(&second, second_bytes).unwrap();

    let mut command = command();
    command.args([
        "filter",
        "--level",
        "error",
        first.to_str().unwrap(),
        second.to_str().unwrap(),
    ]);
    let expected = [first_bytes.as_slice(), second_bytes.as_slice()].concat();
    command.assert().success().stdout(expected);
}

#[test]
fn finds_burst_and_returns_fail_status() {
    let mut burst = command();
    burst.args(["bursts", "--threshold", "10", fixture()]);
    burst
        .assert()
        .success()
        .stdout(predicate::str::contains("count: 10"));

    let mut filter = command();
    filter.args([
        "filter",
        "--level",
        "error",
        "--fail-on",
        "error",
        fixture(),
    ]);
    filter.assert().code(2);

    let mut summary = command();
    summary.args(["summary", "--fail-on", "error", fixture()]);
    summary.assert().code(2);
}

#[test]
fn bursts_fail_on_eligible_records_even_below_the_render_threshold() {
    let directory = tempdir().unwrap();
    let log = directory.path().join("one-error.log");
    fs::write(
        &log,
        b"{\"level\":50,\"msg\":\"x\",\"time\":\"2026-01-01T00:00:00Z\"}\n",
    )
    .unwrap();
    let mut command = command();
    command.args([
        "bursts",
        "--threshold",
        "2",
        "--fail-on",
        "error",
        log.to_str().unwrap(),
    ]);
    command
        .assert()
        .code(2)
        .stdout(predicate::str::contains("No bursts found."));
}

#[test]
fn reads_multi_member_gzip_from_file_and_stdin() {
    let directory = tempdir().unwrap();
    let compressed = directory.path().join("not-an-extension");
    let first = b"{\"level\":30,\"msg\":\"first\"}\n";
    let second = b"{\"level\":50,\"msg\":\"second\"}\n";
    let bytes = [gzip_member(first), gzip_member(second)].concat();
    fs::write(&compressed, &bytes).unwrap();

    let mut summary = command();
    summary.args(["summary", "--format", "json", compressed.to_str().unwrap()]);
    summary
        .assert()
        .success()
        .stdout(predicate::str::contains("\"total_records\": 2"));

    let mut filter = command();
    filter.args(["filter", compressed.to_str().unwrap()]);
    filter
        .assert()
        .success()
        .stdout([first.as_slice(), second.as_slice()].concat());

    let mut child = ProcessCommand::new(binary())
        .args(["summary", "--format", "json", "-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    stdin.write_all(&bytes).unwrap();
    drop(stdin);
    let output = child.wait_with_output().unwrap();
    assert!(output.status.success());
    assert!(
        String::from_utf8(output.stdout)
            .unwrap()
            .contains("\"total_records\": 2")
    );
}

#[test]
fn streamed_input_summary_preserves_records_across_boundaries() {
    let directory = tempdir().unwrap();
    let plain = directory.path().join("plain.log");
    let compressed = directory.path().join("members.gz");
    let rotations = directory.path().join("rotations");
    fs::create_dir(&rotations).unwrap();

    let first = r#"{"level":30,"msg":"first"}"#;
    let warning = r#"{"level":40,"msg":"recovered"}"#;
    let last = r#"{"level":50,"msg":"last"}"#;
    let rest = format!("not JSON\n{warning}\n{last}");
    let stream = format!("{first}\n{rest}");
    fs::write(&plain, &stream).unwrap();

    // A gzip member can end inside a JSON key without ending the line.
    let split = stream.find(warning).unwrap() + 4;
    let (left, right) = stream.as_bytes().split_at(split);
    let members = [gzip_member(left), gzip_member(right)].concat();
    fs::write(&compressed, members).unwrap();

    // File EOF ends the first record in place of the plain stream's newline.
    fs::write(rotations.join("01.log.gz"), gzip_member(first.as_bytes())).unwrap();
    fs::write(rotations.join("02.log"), &rest).unwrap();

    let expected = serde_json::json!({
        "total_records": 3, "unparsed_lines": 1,
        "levels": {"trace": 0, "debug": 0, "info": 1, "warn": 1, "error": 1, "fatal": 0},
        "groups": {"<unknown>": 3}, "top_templates": [],
        "first_timestamp": null, "last_timestamp": null, "busiest_warn_minute": null
    });
    for path in [plain, compressed, rotations] {
        let result = command()
            .args(["summary", "--format", "json", "--top", "0"])
            .arg(&path)
            .assert()
            .code(0)
            .stderr("");
        let stdout = &result.get_output().stdout;
        let actual: serde_json::Value = serde_json::from_slice(stdout).unwrap();
        assert_eq!(actual, expected, "{}", path.display());
    }
}

#[test]
fn streamed_input_summary_rejects_a_truncated_second_member() {
    let directory = tempdir().unwrap();
    let mut second = gzip_member(b"{\"level\":40,\"msg\":\"second\"}\n");
    second.pop().unwrap(); // Remove one byte from the gzip trailer.
    let first = gzip_member(b"{\"level\":30,\"msg\":\"first\"}\n");
    fs::write(directory.path().join("broken.gz"), [first, second].concat()).unwrap();
    command()
        .current_dir(directory.path())
        .args(["summary", "broken.gz"])
        .assert()
        .code(1)
        .stdout("")
        .stderr(predicate::str::starts_with(
            "logsift: read broken.gz: decode gzip: ",
        ));
}

#[test]
fn streamed_input_filter_stops_before_a_corrupt_rotation() {
    let directory = tempdir().unwrap();
    fs::write(directory.path().join("later.gz"), [0x1f, 0x8b]).unwrap();
    let record = b"{\"level\":30,\"msg\":\"first\"}\n";
    let args = ["filter", "-", "later.gz"];
    // An open pipe reaches the later file after emitting the first record.
    command()
        .current_dir(directory.path())
        .args(args)
        .write_stdin(record.as_slice())
        .assert()
        .code(1)
        .stdout(record.as_slice())
        .stderr(predicate::str::starts_with(
            "logsift: read later.gz: decode gzip: ",
        ));

    // Give the child a stdout that already refuses writes. Closing a pipe's reader
    // is not enough: a process that another test is spawning can still hold it.
    #[cfg(unix)]
    {
        use std::{net::Shutdown, os::fd::OwnedFd, os::unix::net::UnixStream};

        let (_reader, writer) = UnixStream::pair().unwrap();
        writer.shutdown(Shutdown::Write).unwrap();
        let mut child = ProcessCommand::new(binary())
            .current_dir(directory.path())
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::from(OwnedFd::from(writer)))
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        child.stdin.take().unwrap().write_all(record).unwrap();
        let output = child.wait_with_output().unwrap();
        assert_eq!(output.status.code(), Some(0), "{output:?}");
        assert!(output.stderr.is_empty(), "{output:?}");
    }
}

#[test]
fn json_output_is_newline_terminated() {
    let mut command = command();
    command.args(["bursts", "--format", "json", "--threshold", "10", fixture()]);
    let output = command.output().unwrap();
    assert!(output.status.success());
    assert!(output.stdout.ends_with(b"\n"));
    let text = String::from_utf8(output.stdout).unwrap();
    assert!(text.contains("\"bursts\""));
    assert!(text.contains("\"top_templates\""));
}

#[test]
fn rejects_json_filter_format_and_survives_bad_lines() {
    let mut filter = command();
    filter.args(["filter", "--format", "json", fixture()]);
    filter
        .assert()
        .code(1)
        .stderr(predicate::str::contains("not supported"));

    let mut summary = command();
    summary.args(["summary", fixture()]);
    summary
        .assert()
        .success()
        .stdout(predicate::str::contains("Unparsed: 2"));
}

#[test]
fn rejects_unicode_and_excessive_cli_durations_without_panicking() {
    for arguments in [
        vec!["filter", "--since", "5µ", fixture()],
        vec!["filter", "--since", "9999999d", fixture()],
        vec!["bursts", "--window", "100000000d", fixture()],
    ] {
        let mut command = command();
        command.args(arguments);
        command
            .assert()
            .code(1)
            .stderr(predicate::str::contains("panicked at").not());
    }
}

#[test]
fn counts_oversized_lines_as_unparsed_and_continues() {
    let directory = tempdir().unwrap();
    let log = directory.path().join("oversized.log");
    let mut bytes = b"{\"level\":30,\"msg\":\"before\"}\n".to_vec();
    bytes.extend(std::iter::repeat_n(b'x', MAX_LINE_BYTES + 1));
    bytes.extend_from_slice(b"\n{\"level\":30,\"msg\":\"after\"}\n");
    fs::write(&log, bytes).unwrap();

    let mut command = command();
    command.args(["summary", "--format", "json", log.to_str().unwrap()]);
    command.assert().success().stdout(
        predicate::str::contains("\"total_records\": 2")
            .and(predicate::str::contains("\"unparsed_lines\": 1")),
    );
}

#[test]
fn escapes_untrusted_control_characters_in_text_reports() {
    let directory = tempdir().unwrap();
    let log = directory.path().join("controls.log");
    fs::write(
        &log,
        b"{\"level\":50,\"component\":\"\\u001b[2Jgroup\",\"msg\":\"x\\nforged \\u001b[2J\",\"time\":\"2026-01-01T00:00:00Z\"}\n",
    )
    .unwrap();

    let mut summary = command();
    summary.args(["summary", log.to_str().unwrap()]);
    let summary = summary.output().unwrap();
    assert!(summary.status.success());
    let summary = String::from_utf8(summary.stdout).unwrap();
    assert!(!summary.contains('\u{1b}'));
    assert!(summary.contains("\\u{1b}"));
    assert!(summary.contains("x\\nforged"));

    let mut bursts = command();
    bursts.args(["bursts", "--threshold", "1", log.to_str().unwrap()]);
    let bursts = bursts.output().unwrap();
    assert!(bursts.status.success());
    let bursts = String::from_utf8(bursts.stdout).unwrap();
    assert!(!bursts.contains('\u{1b}'));
    assert!(bursts.contains("\\u{1b}"));
}

#[cfg(unix)]
#[test]
fn directory_walk_skips_symbolic_link_loops() {
    use std::os::unix::fs::symlink;

    let directory = tempdir().unwrap();
    let logs = directory.path().join("logs");
    fs::create_dir(&logs).unwrap();
    fs::write(logs.join("one.log"), b"{\"level\":30,\"msg\":\"x\"}\n").unwrap();
    symlink(".", logs.join("self")).unwrap();

    let mut command = command();
    command.args([
        "summary",
        "--format",
        "json",
        logs.to_str().unwrap(),
        logs.join("one.log").to_str().unwrap(),
    ]);
    command
        .assert()
        .success()
        .stdout(predicate::str::contains("\"total_records\": 1"));
}

#[cfg(unix)]
#[test]
fn reads_an_explicit_named_pipe_without_seeking() {
    let directory = tempdir().unwrap();
    let pipe = directory.path().join("logs.pipe");
    let status = ProcessCommand::new("mkfifo").arg(&pipe).status().unwrap();
    assert!(status.success());

    let child = ProcessCommand::new(binary())
        .args(["summary", "--format", "json", pipe.to_str().unwrap()])
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let pipe_writer = pipe.clone();
    let writer = thread::spawn(move || {
        let mut pipe = fs::OpenOptions::new()
            .write(true)
            .open(pipe_writer)
            .unwrap();
        pipe.write_all(b"{\"level\":30,\"msg\":\"stream\"}\n")
            .unwrap();
    });
    let output = child.wait_with_output().unwrap();
    writer.join().unwrap();
    assert!(output.status.success());
    assert!(
        String::from_utf8(output.stdout)
            .unwrap()
            .contains("\"total_records\": 1")
    );
}

fn output_pipe_status(fail_on: bool) -> ExitStatus {
    let mut process = ProcessCommand::new(binary());
    process.args(["filter", "--level", "error"]);
    if fail_on {
        process.args(["--fail-on", "error"]);
    }
    let mut child = process
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    let mut stdout = BufReader::new(child.stdout.take().unwrap());
    let record = b"{\"level\":50,\"msg\":\"x\"}\n";
    stdin.write_all(record).unwrap();
    stdin.flush().unwrap();
    let mut first_line = Vec::new();
    stdout.read_until(b'\n', &mut first_line).unwrap();
    assert_eq!(first_line, record);
    drop(stdout);
    thread::sleep(Duration::from_millis(50));

    stdin.write_all(record).unwrap();
    stdin.flush().unwrap();
    wait_promptly(&mut child)
}

fn wait_promptly(child: &mut Child) -> ExitStatus {
    for _ in 0..100 {
        if let Some(status) = child.try_wait().unwrap() {
            return status;
        }
        thread::sleep(Duration::from_millis(20));
    }
    let _ = child.kill();
    let _ = child.wait();
    panic!("logsift kept reading after its output pipe closed");
}

#[test]
fn stops_reading_promptly_when_the_output_pipe_closes() {
    assert!(output_pipe_status(false).success());
}

#[test]
fn fail_on_takes_precedence_over_a_later_broken_pipe() {
    assert_eq!(output_pipe_status(true).code(), Some(2));
}
