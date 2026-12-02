"""Compare the guide outputs with an independent incident receipt."""

import json
from pathlib import Path


def check(label: str, expected: object, observed: object) -> None:
    if expected != observed:
        raise SystemExit(f"{label}: expected {expected!r}, got {observed!r}")
    print(f"{label}: {observed!r}")


def check_export(name: str, expected: bytes) -> None:
    observed = Path(f"{name}.raw").read_bytes()
    for offset, (want, got) in enumerate(zip(expected, observed)):
        if want != got:
            raise SystemExit(
                f"{name}.raw: byte {offset} expected 0x{want:02x}, got 0x{got:02x} "
                f"(expected {len(expected)}, got {len(observed)} bytes)"
            )
    check(f"{name}.raw byte count", len(expected), len(observed))


summary = json.loads(Path("summary.json").read_bytes())
check("record counts", (7, 0), (summary["total_records"], summary["unparsed_lines"]))
check("groups", {"queue": 6, "relay": 1}, summary["groups"])
check(
    "summary time range",
    ("2026-02-03T10:03:59Z", "2026-02-03T10:05:00Z"),
    (summary["first_timestamp"], summary["last_timestamp"]),
)
check(
    "busiest minute",
    {"start": "2026-02-03T10:04:00Z", "count": 4},
    summary["busiest_warn_minute"],
)
bursts = json.loads(Path("windows.json").read_bytes())["bursts"]
check(
    "warning windows",
    [("2026-02-03T10:04:00Z", "2026-02-03T10:05:00Z", 4)],
    [(window["start"], window["end"], window["count"]) for window in bursts],
)

# Write the expected records in path order. The second record has no newline.
expired = (
    b'{"time":"2026-02-03T10:04:45Z","level":50,"component":"queue",'
    b'"msg":"delivery expired"}\n'
)
unterminated = (
    b' {"time":"2026-02-03T10:04:30Z","level":40,"component":"queue",'
    b'"msg":"queue stalled"}'
)
archived = (
    b'{"time":"2026-02-03T10:04:00Z","level":40,"component":"queue",'
    b'"msg":"queue stalled"}\n'
)
expected_export = expired + unterminated + archived
for name in ("window", "forward", "reversed", "incomplete"):
    check_export(name, expected_export)
check_export("plain", expired + unterminated)
for name, status in (
    ("window", 0),
    ("forward", 0),
    ("reversed", 0),
    ("plain", 2),
    ("incomplete", 1),
):
    check(f"{name} status", status, int(Path(f"{name}.status").read_text()))

diagnostic = Path("incomplete.err").read_bytes()
if b"read unreadable.gz" not in diagnostic or b"decode gzip" not in diagnostic:
    raise SystemExit("Expected a gzip read error. Check incomplete.err.")
print("Gzip read error names unreadable.gz.")
