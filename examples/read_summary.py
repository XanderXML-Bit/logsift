"""Read group counts from a saved logsift summary JSON file."""

import argparse
import json
import sys
from pathlib import Path
from typing import TypedDict

GROUP_LIMIT = 10_000
OTHER = "<other>"
OVERFLOW_FIELDS = {"literal_other", "other_names"}


class GroupCounts(TypedDict):
    group_contract: str
    total_records: int
    literal_other_range: tuple[int, int]
    overflow_records_range: tuple[int, int]


def count(value: object, field: str) -> int:
    if type(value) is not int or not 0 <= value < 2**64:
        raise ValueError(f"{field} must be an unsigned 64-bit integer")
    return value


def group_counts(report: object) -> GroupCounts:
    if not isinstance(report, dict):
        raise TypeError("summary must be a JSON object")
    legacy = "group_contract" not in report
    if not legacy and report["group_contract"] != "split-v2":
        raise ValueError("unsupported group_contract (expected split-v2 or no tag)")

    total = count(report.get("total_records"), "total_records")
    groups = report.get("groups")
    if not isinstance(groups, dict):
        raise TypeError("groups must be a JSON object")
    group_limit = GROUP_LIMIT + (legacy and OTHER in groups)
    if len(groups) > group_limit:
        raise ValueError(f"groups exceeds the {group_limit}-key limit")
    named_total = sum(
        count(value, f"groups[{name!r}]") for name, value in groups.items()
    )
    marker = count(groups.get(OTHER, 0), 'groups["<other>"]')

    late_literal = folded = 0
    if legacy:
        accounted = named_total
        if len(groups) > GROUP_LIMIT:
            literal_range, overflow_range = (0, marker), (marker, marker)
        elif len(groups) == GROUP_LIMIT and marker:
            literal_range, overflow_range = (1, marker), (0, marker - 1)
        else:
            literal_range, overflow_range = (marker, marker), (0, 0)
    else:
        overflow = report.get("group_overflow")
        if not isinstance(overflow, dict):
            raise ValueError("group_overflow must be a JSON object")
        late_literal = count(
            overflow.get("literal_other"), "group_overflow.literal_other"
        )
        other_names = count(overflow.get("other_names"), "group_overflow.other_names")
        if unknown := sorted(set(overflow) - OVERFLOW_FIELDS):
            raise ValueError(f"group_overflow has unknown fields {unknown}")
        folded = late_literal + other_names
        literal = marker + late_literal
        accounted = named_total + folded
        literal_range, overflow_range = (literal, literal), (folded, folded)

    if accounted != total:
        raise ValueError(
            f"group accounting: expected {total}, got {accounted} "
            f"(delta {accounted - total:+d})"
        )
    if folded and len(groups) != GROUP_LIMIT:
        raise ValueError(
            f"group_overflow is positive with {len(groups)} retained groups "
            f"(expected {GROUP_LIMIT})"
        )
    if late_literal and OTHER in groups:
        raise ValueError(
            "group_overflow.literal_other is positive while groups retains <other>"
        )
    return {
        "group_contract": "v1" if legacy else "split-v2",
        "total_records": accounted,
        "literal_other_range": literal_range,
        "overflow_records_range": overflow_range,
    }


def unique_fields(pairs: list[tuple[str, object]]) -> dict[str, object]:
    fields: dict[str, object] = {}
    for name, value in pairs:
        if name in fields:
            raise ValueError(f"duplicate JSON field {name!r}")
        fields[name] = value
    return fields


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("summary", type=Path, help="saved summary JSON file")
    args = parser.parse_args()
    try:
        with args.summary.open(encoding="utf-8") as source:
            report = json.load(source, object_pairs_hook=unique_fields)
        counts = group_counts(report)
    except (OSError, ValueError, TypeError, RecursionError) as error:
        parser.exit(1, f"Cannot read summary: {error}. Check the saved JSON report.\n")
    sys.stdout.write(json.dumps(counts) + "\n")


if __name__ == "__main__":
    main()
