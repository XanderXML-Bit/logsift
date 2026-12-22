# logsift

[![CI](https://github.com/XanderXML-Bit/logsift/actions/workflows/ci.yml/badge.svg)](https://github.com/XanderXML-Bit/logsift/actions/workflows/ci.yml)

`logsift` triages line-delimited bunyan JSON logs. It summarizes severity,
groups, and templates. It filters raw matching records. It also finds dense
warning and error windows.

## Start quickly

From a checkout with Rust 1.85 or later, summarize the bundled synthetic log.
`--top 1` shows only the most frequent template.

```sh
cargo build --locked --release
./target/release/logsift summary --top 1 tests/fixtures/app.log
```

```text
Records: 14  Unparsed: 2
Time range: 2026-01-15T00:00:00Z .. 2026-01-15T00:02:00Z

Levels
  trace        0
  debug        1
  info         1
  warn         1
  error       10
  fatal        1

Groups
  api                             3
  jobs                           11

Top templates
     10 error job <n> failed on sled<n>
        first: 2026-01-15T00:01:01Z  last: 2026-01-15T00:01:10Z
        example: job 100 failed on sled7

Busiest warn-or-above minute
  2026-01-15T00:01:00Z  10
```

With `logsift` on your `PATH`, these are the three commands:

```sh
logsift summary production.log.gz
logsift filter --level error --since 15m --group jobs production.log
logsift bursts --window 5m --threshold 20 logs/
```

## Why it exists

Bunyan-format JSON is a common structured log format for Rust services, for
example those built on `slog-bunyan`. During an incident, an operator often
has a large log file and three questions to answer:

- What is failing?
- Since when?
- Which component is involved?

`logsift` answers them in one streaming pass. It runs in bounded memory and
needs no index, daemon, or network access.

It is built to be safe on hostile input. Log content is treated as untrusted:

- Text reports escape terminal control sequences.
- Every accumulator has a documented cap.
- Oversized lines are skipped without buffering them.
- Directory walks do not follow symlinks.
- The template normalizer runs in linear time.

`--fail-on LEVEL` makes it usable as a CI or deploy gate.

## Install

Install the locked dependency set from the repository.

```sh
cargo install --locked --git https://github.com/XanderXML-Bit/logsift
```

Run a local checkout with the cached dependency set.

```sh
cargo run --offline --locked -- --help
```

Rust 1.85 or later is supported.

## Choose input sources

Supply files, readable named streams, directories, or `-` for standard input.
With no paths, logsift reads standard input. Directory walks use sorted entries
and skip symbolic links. An explicit directory symlink is rejected. An explicit
non-directory symlink can be read.

Logsift detects gzip from its first two bytes. It replays those bytes before
reading records. It reads every member in a concatenated gzip stream. A
truncated gzip stream exits with status 1.

## Use commands

### `summary`

`summary` reports usable records, unparsed lines, time range, levels, groups,
templates, and the busiest warning-or-above minute. `--group-by FIELD` defaults
to `component` and falls back to `name`. `--top N` defaults to 10.

### Read archived group counts

The [saved-summary reader](examples/read_summary.py) needs Python 3.10 or later
and no third-party packages. It reads saved summary JSON, not log lines or text
reports. Run this example from the repository root in a scratch checkout.

```sh
printf '%s\n' '{"total_records":3,"groups":{"<other>":2,"api":1}}' > saved-summary.json
python3 examples/read_summary.py saved-summary.json
```

```json
{"group_contract": "v1", "total_records": 3, "literal_other_range": [2, 2], "overflow_records_range": [0, 0]}
```

The reader treats an absent `group_contract` as legacy (`v1`). Each range gives
inclusive lower and upper bounds. Equal endpoints give an exact count.
In `v1`, a missing `<other>` key means both counts are zero. With fewer than
10,000 keys, `<other>` counts only records whose group name is literally
`<other>`. At 10,000 keys, the row can combine literal and overflow records.
Their counts add up to the row count, but the report cannot tell you the split.
At 10,001 keys, the row counts only overflow. The report cannot tell you how
many of those records had the literal name.

### Generate a split summary

Use `logsift summary --group-contract split-v2` to separate literal `<other>`
records from other overflow records. Check `logsift summary --help` if your
binary does not recognize the flag. Without the flag, `summary` emits legacy
output. Keep sending legacy reports to readers that only sum `groups`.

`split-v2` keeps the first 10,000 distinct group names. `groups` contains only
retained names. `group_overflow.literal_other` counts unretained records named
`<other>`. `group_overflow.other_names` counts unretained records with any other
name. Both fields appear even when zero.

1. Put the newly built `logsift` on your `PATH`.
2. Run the following commands from the repository root in a scratch checkout.

   ```sh
   printf '%s\n' '{"level":30,"msg":"ready","component":"<other>"}' > split-demo.log
   logsift summary --group-contract split-v2 --format json --top 0 split-demo.log > split-demo.json
   python3 examples/read_summary.py split-demo.json
   logsift summary --group-contract split-v2 --format text --top 0 split-demo.log
   ```

3. Check these fields in `split-demo.json`.

   ```json
   {
     "group_contract": "split-v2",
     "total_records": 1,
     "groups": {"<other>": 1},
     "group_overflow": {"literal_other": 0, "other_names": 0}
   }
   ```

4. Compare the reader output with this expected result.

   ```json
   {"group_contract": "split-v2", "total_records": 1, "literal_other_range": [1, 1], "overflow_records_range": [0, 0]}
   ```

5. Check that the text output identifies `split-v2` and separates overflow
   records from the named `Groups` rows.

   ```text
   Overflow records
     literal <other>: 0
     other group names: 0
   ```

For `split-v2`, add both overflow counts to the sum of `groups` to get
`total_records`. For the exact literal count, add `group_overflow.literal_other`
to the retained `<other>` count, or zero if that key is absent. Do not add this
literal count to the total again. The reader rejects unknown tags, invalid
counts, and totals that do not match the group counts. It exits with status 1
on rejection. Use JSON for scripts and text for inspection.

Run the reader tests without building `logsift`.

```sh
python3 -B -m unittest discover -s examples -p 'test_read_summary.py' -v
```

### `filter`

`filter` prints the original bytes for records that satisfy every filter. Use
`--level`, inclusive `--since` or `--until`, `--group`, repeatable `--field`,
and `--grep`. Add `-i` for case-insensitive matching.

Time bounds accept RFC 3339 timestamps or `30s`, `15m`, `2h`, and `1d` values.
They cannot exceed `36500d`. A record without a valid timestamp does not match
a time filter.

For a worked incident across a rotated log, see the
[rotated-log guide](docs/rotated-incident.md).

`filter` rejects `--format json`. Re-serializing would change its raw-byte
contract. It does not add a newline between records. Therefore, an unterminated
matching record immediately joins the next matching record, including across
file boundaries. This behavior preserves the input bytes exactly.

This is the actual output of the following command.

```sh
cargo run --offline --locked -- filter --group jobs --grep 'job 105' tests/fixtures/app.log
```

```json
{"v":0,"level":50,"name":"worker","hostname":"demo","pid":202,"time":"2026-01-15T00:01:06Z","msg":"job 105 failed on sled7","component":"jobs","job":"105"}
```

### `bursts`

`bursts` finds fixed UTC-epoch-aligned windows at or above `--level`. The
default level is `warn`. The default window is `1m`. The default threshold is
10. Each result includes its three most frequent templates.

This is the actual output of the following command.

```sh
cargo run --offline --locked -- bursts --threshold 10 tests/fixtures/app.log
```

```text
2026-01-15T00:01:00Z .. 2026-01-15T00:02:00Z  count: 10
     10 job <n> failed on sled<n>
```

## Read output and status

`summary` and `bursts` accept `--format json`. They emit one pretty JSON
document and a final newline. Legacy summary objects contain `total_records`,
`unparsed_lines`, `first_timestamp`, `last_timestamp`, `levels`, `groups`,
`top_templates`, and `busiest_warn_minute`. Burst output wraps results in
`{ "bursts": [...] }`.

A template object contains `template`, `count`, `highest_level`, `first_seen`,
`last_seen`, and `example`. Time values are RFC 3339 strings or `null`. All
displayed timestamps use UTC.

Text reports escape control characters in groups, templates, and examples.
`filter` keeps raw bytes unchanged.

Logsift exits with status 0 on success. It exits with status 1 for argument,
input, output, timestamp-range, or resource-limit errors. It exits with status
2 when `--fail-on LEVEL` observes an eligible record at or above that level.

A downstream broken pipe stops `filter` immediately. It exits 0 after a broken
pipe unless it already observed a `--fail-on` match. It exits 2 in that case.

For `bursts`, eligibility requires a valid timestamp and a level at or above
`--level`. `--fail-on` applies to those eligible records. `--threshold` only
controls whether a window renders.

## Understand limits and templates

Logsift accepts at most 1 MiB per raw line, including the final newline.
`summary` counts longer lines as unparsed. Other commands skip those lines.
The reader discards excess bytes until the next newline without buffering them.

`summary` retains 10,000 named groups. In legacy output, it counts overflow
under `<other>`, which can share a row with the literal group of that name.
`summary` retains 10,000 named templates and an `<other>` template. It stores
at most 100,000 warning minutes. Template text and examples retain at most
512 bytes each. Group names retain at most 512 bytes.

`bursts` retains at most 100,000 windows. Each window retains 10,000 named
templates and an `<other>` template. All windows together retain at most
100,000 template entries. Logsift returns a clear resource-limit error instead
of silently dropping a new window or template entry.

Templates replace UUIDs, valid IPv4 or IPv6 addresses, hexadecimal values, and
numbers in that order. IPv4 ports are included. Bracketed IPv6 ports are also
included. Clock values and MAC addresses are not treated as IP addresses.

Numbers include signs, decimals, unit suffixes, and compound units. For example,
`1h30m` and `1920x1080` both become `<n>`. Digits inside identifiers are
normalized while their word remains. For example, `sled7` becomes `sled<n>`.
A sign does not change the template, so `3.25ms` and `+3.25ms` both become `<n>`.

Bare hexadecimal tokens need at least eight ASCII hex characters. They also
need at least one letter and one digit. Therefore, `a1b2c3d4` becomes `<hex>`,
while `10000000` becomes `<n>`.

Malformed JSON, non-object JSON, and objects without numeric `level` or string
`msg` are unparsed for `summary`. Other commands ignore them. Unknown numeric
levels map down to the closest bunyan level. Invalid timestamps do not reject
an otherwise valid record.

## Find your way around the code

- `input.rs` streams plain or gzip data and discards lines over 1 MiB.
- `lib.rs` parses each line as a bunyan record, using `level.rs` for severity
  and `time.rs` for timestamps.
- `normalize.rs` turns messages into templates.
- `report.rs` builds summary and burst reports and caps what they retain.
- `main.rs` handles arguments, writes reports, and streams `filter` matches.

## Run the checks

```sh
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
```

## License

MIT, copyright 2026 Xander M. Lopez. See [the license](LICENSE).
