# Filter rotated incident logs

Use this guide to find a warning window across log rotations and export the original records with `logsift`.
In this fictional incident, a dispatch queue stalls as the service archives its previous log and starts a new one.
You have the current plain log and the previous gzip archive. You do not need network access.

## Prepare the incident files

Use a POSIX shell, Python 3.8 or later, and an existing `logsift` binary on your `PATH`.
Run the first block from the repository root. Run the remaining blocks in the same shell.

1. Create a disposable directory and copy the [example scripts](../examples/rotated-incident/) into it.

   ```sh
   work=$(mktemp -d ./rotated-incident.XXXXXX)
   cp examples/rotated-incident/*.py "$work/"
   cd "$work"
   ```

2. Generate the plain log and compressed rotation in `logs/`.

   ```sh
   python3 make-fixture.py
   ```

   The script also creates `unreadable.gz` outside `logs/` for the read error example.
   It contains only the two-byte gzip signature.

## Find the warning window

1. Read the summary to see which component contributes the most records.

   ```sh
   logsift summary --format json logs/ > summary.json && cat summary.json
   ```

   The summary reports seven records. The `queue` component contributes six, and `relay` contributes one.
   `busiest_warn_minute` starts at `2026-02-03T10:04:00Z` and contains four warnings or errors.

2. Confirm the start and end with a one-minute burst report.

   ```sh
   logsift bursts --format json --level warn --window 1m --threshold 4 logs/ > windows.json && cat windows.json
   ```

   One window meets the threshold. It starts at `2026-02-03T10:04:00Z` and ends before `2026-02-03T10:05:00Z`.
   That window includes one `relay` warning, which you exclude from the queue export.
   The `Z` suffix means the timestamps use Coordinated Universal Time (UTC).

## Export the queue records

1. Define a filter for the `queue` component at `warn` or higher.

   ```sh
   export_window() {
     logsift filter --group queue --level warn \
       --since 2026-02-03T10:04:00Z --until 2026-02-03T10:04:59.999999999Z "$@"
   }
   ```

   Both filter bounds are inclusive. Use the last nanosecond before `10:05:00Z` to exclude the next minute.

2. Export the matching bytes to `window.raw`.

   ```sh
   status=0
   export_window logs/ > window.raw || status=$?
   printf '%s\n' "$status" > window.status
   ```

   The expected status is `0`. Keep this export separate from the reports and status files.

3. Repeat the export with explicit paths in both orders.

   ```sh
   status=0
   export_window logs/dispatch.log logs/dispatch.log.1.gz > forward.raw || status=$?
   printf '%s\n' "$status" > forward.status
   status=0
   export_window logs/dispatch.log.1.gz logs/dispatch.log logs/dispatch.log.1.gz > reversed.raw || status=$?
   printf '%s\n' "$status" > reversed.status
   ```

   Both runs exit `0` and produce the same bytes as the directory export.
   Logsift sorts the expanded paths and removes repeated paths, including explicit ones.
   It reads `dispatch.log` before `dispatch.log.1.gz` regardless of argument order.
   Within each file, it preserves record order. It does not merge files by timestamp.

   | Export order | Source file | Timestamp (UTC) | Message |
   | --- | --- | --- | --- |
   | 1 | `dispatch.log` | `10:04:45` | `delivery expired` |
   | 2 | `dispatch.log` | `10:04:30` | `queue stalled` |
   | 3 | `dispatch.log.1.gz` | `10:04:00` | `queue stalled` |

4. Inspect the synthetic export as escaped bytes without changing the file.

   ```sh
   python3 -c 'from pathlib import Path; print(repr(Path("window.raw").read_bytes()))'
   ```

   The last record in `dispatch.log` has no newline. Its closing `}` touches the archive record's opening `{`.
   Logsift inserts no separator, so the combined export is not valid line-delimited JSON.
   Keep the raw file unchanged. If a downstream tool needs one record per line, create a separate derivative from the source files.

## Distinguish a match from a read error

1. Export from the plain file with `--fail-on error`.

   ```sh
   status=0
   export_window --fail-on error logs/dispatch.log > plain.raw || status=$?
   printf '%s\n' "$status" > plain.status
   ```

   Status `2` means a record passed the filters and met the `error` severity floor.
   The matching records still appear in `plain.raw`. Its last byte is `}`, not a newline.

2. Add the unreadable gzip file to the same filtered scan.

   ```sh
   status=0
   export_window --fail-on error logs/ unreadable.gz > incomplete.raw 2> incomplete.err || status=$?
   printf '%s\n' "$status" > incomplete.status
   ```

   Status `1` means the scan failed to read `unreadable.gz`, even though it already found an eligible error record.
   This run writes the three queue records before reaching the bad file. Do not treat that output as a complete scan.
   Read the diagnostic in `incomplete.err`. For a real read error, recover the missing input before running the export again.

## Verify the replay

Compare the reports, raw bytes, and saved statuses with the expected results.

```sh
python3 check-replay.py
```

The checker exits `0` when the outputs match. A byte mismatch reports the first differing offset or a byte count mismatch.
Leave the disposable directory when you finish. Delete it only if you no longer need its reports or exports.
