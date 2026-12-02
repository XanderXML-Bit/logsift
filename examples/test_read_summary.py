import json
import subprocess
import sys
import tempfile
import unittest
from collections import Counter
from pathlib import Path

from read_summary import group_counts


def over_limit_names() -> list[str]:
    numbered = [f"g{index:04d}" for index in range(9998)]
    return ["<other>"] * 2 + ["~<other>"] * 3 + numbered + ["x"] * 4 + ["y"] * 3


def saved_summary(names: list[str], *, split: bool) -> dict[str, object]:
    # First occurrence selects retained names. Frequency gives their counts.
    frequencies = Counter(names)
    retained = dict(list(frequencies.items())[:10_000])
    folded = len(names) - sum(retained.values())
    late_literal = frequencies["<other>"] - retained.get("<other>", 0)
    report: dict[str, object] = {"groups": retained, "total_records": len(names)}
    if split:
        report.update(
            group_contract="split-v2",
            group_overflow={
                "literal_other": late_literal,
                "other_names": folded - late_literal,
            },
        )
    elif folded:
        retained["<other>"] = retained.get("<other>", 0) + folded
    return report


def run_reader(report: object) -> subprocess.CompletedProcess[str]:
    with tempfile.TemporaryDirectory() as directory:
        path = Path(directory) / "summary.json"
        path.write_text(json.dumps(report), encoding="utf-8")
        return subprocess.run(
            [
                sys.executable,
                str(Path(__file__).with_name("read_summary.py")),
                str(path),
            ],
            capture_output=True,
            text=True,
            check=False,
        )


class ReadSummaryTests(unittest.TestCase):
    def test_v1_forward_twins(self) -> None:
        forward = over_limit_names()
        all_literal = forward[:-7] + ["<other>"] * 7
        self.assertEqual(
            (forward.count("<other>"), all_literal.count("<other>")), (2, 9)
        )
        first = saved_summary(forward, split=False)
        twin = saved_summary(all_literal, split=False)
        self.assertEqual(
            json.dumps(first, sort_keys=True), json.dumps(twin, sort_keys=True)
        )
        for report in (first, twin):
            self.assertEqual(
                group_counts(report),
                {
                    "group_contract": "v1",
                    "total_records": 10010,
                    "literal_other_range": (1, 9),
                    "overflow_records_range": (0, 8),
                },
            )

    def test_v1_reverse_twins(self) -> None:
        reverse = over_limit_names()[::-1]
        no_literal = reverse[:-2] + ["z"] * 2
        self.assertEqual(
            (reverse.count("<other>"), no_literal.count("<other>")), (2, 0)
        )
        first = saved_summary(reverse, split=False)
        twin = saved_summary(no_literal, split=False)
        self.assertEqual(
            json.dumps(first, sort_keys=True), json.dumps(twin, sort_keys=True)
        )
        for report in (first, twin):
            counts = group_counts(report)
            self.assertEqual(counts["total_records"], 10010)
            self.assertEqual(counts["literal_other_range"], (0, 5))
            self.assertEqual(counts["overflow_records_range"], (5, 5))

    def test_split_arrival_orders(self) -> None:
        forward = over_limit_names()
        for names, late, other in ((forward, 0, 7), (forward[::-1], 2, 3)):
            with self.subTest(late_literal=late):
                report = saved_summary(names, split=True)
                self.assertEqual(
                    report["group_overflow"],
                    {"literal_other": late, "other_names": other},
                )
                self.assertEqual(
                    group_counts(report),
                    {
                        "group_contract": "split-v2",
                        "total_records": 10010,
                        "literal_other_range": (2, 2),
                        "overflow_records_range": (late + other, late + other),
                    },
                )

    def test_zero_and_below_limit(self) -> None:
        for split in (False, True):
            for names, literal in (([], 0), (["api"], 0), (["<other>"] * 2, 2)):
                with self.subTest(split=split, names=names):
                    counts = group_counts(saved_summary(names, split=split))
                    self.assertEqual(counts["total_records"], len(names))
                    self.assertEqual(counts["literal_other_range"], (literal, literal))
                    self.assertEqual(counts["overflow_records_range"], (0, 0))

    def test_unknown_contract(self) -> None:
        for tag in ("split-v3", "v1", None, 2):
            with (
                self.subTest(tag=tag),
                self.assertRaisesRegex(ValueError, "unsupported group_contract"),
            ):
                group_counts(dict(saved_summary([], split=False), group_contract=tag))

    def test_missing_or_wrong_count_types(self) -> None:
        for invalid in (True, -1, 0.0, "0", None, 2**64):
            for override, field in (
                ({"total_records": invalid}, "total_records"),
                ({"groups": {"api": invalid}}, r"groups\['api'\]"),
                (
                    {"group_overflow": {"literal_other": invalid, "other_names": 0}},
                    r"group_overflow\.literal_other",
                ),
                (
                    {"group_overflow": {"literal_other": 0, "other_names": invalid}},
                    r"group_overflow\.other_names",
                ),
            ):
                with (
                    self.subTest(invalid=invalid, field=field),
                    self.assertRaisesRegex(ValueError, field),
                ):
                    group_counts(dict(saved_summary([], split=True), **override))
        for overflow in ({"literal_other": 0}, {"other_names": 0}, None):
            with (
                self.subTest(overflow=overflow),
                self.assertRaisesRegex(ValueError, "group_overflow"),
            ):
                group_counts(
                    dict(saved_summary([], split=True), group_overflow=overflow)
                )

    def test_group_limit(self) -> None:
        report = dict(
            saved_summary(over_limit_names()[::-1], split=False),
            group_contract="split-v2",
            group_overflow={"literal_other": 0, "other_names": 0},
        )
        with self.assertRaisesRegex(ValueError, "10000-key limit"):
            group_counts(report)

    def test_double_count_fails_at_cli(self) -> None:
        report = saved_summary(over_limit_names(), split=True)
        groups = report["groups"]
        assert isinstance(groups, dict)
        groups["<other>"] = 9
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "double-count.json"
            path.write_text(json.dumps(report), encoding="utf-8")
            reply = subprocess.run(
                [
                    sys.executable,
                    str(Path(__file__).with_name("read_summary.py")),
                    str(path),
                ],
                capture_output=True,
                text=True,
                check=False,
            )
        self.assertEqual(reply.returncode, 1)
        self.assertEqual(reply.stdout, "")
        self.assertIn(
            "group accounting: expected 10010, got 10017 (delta +7)", reply.stderr
        )

    def test_duplicate_fields_fail_at_cli(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "duplicate.json"
            path.write_text(
                '{"total_records":2,"groups":{"api":1,"api":2}}', encoding="utf-8"
            )
            reply = subprocess.run(
                [
                    sys.executable,
                    str(Path(__file__).with_name("read_summary.py")),
                    str(path),
                ],
                capture_output=True,
                text=True,
                check=False,
            )
        self.assertEqual(reply.returncode, 1)
        self.assertEqual(reply.stdout, "")
        self.assertIn("duplicate JSON field 'api'", reply.stderr)

    def test_unknown_overflow_field_fails_at_cli(self) -> None:
        report = saved_summary(over_limit_names(), split=True)
        report["group_overflow"] = {"literal_other": 0, "other_names": 7, "note": 0}
        reply = run_reader(report)
        self.assertEqual(reply.returncode, 1)
        self.assertEqual(reply.stdout, "")
        self.assertIn("group_overflow has unknown fields ['note']", reply.stderr)

    def test_overflow_below_limit_fails_at_cli(self) -> None:
        report = {
            "group_contract": "split-v2",
            "groups": {"api": 2},
            "group_overflow": {"literal_other": 0, "other_names": 1},
            "total_records": 3,
        }
        reply = run_reader(report)
        self.assertEqual(reply.returncode, 1)
        self.assertEqual(reply.stdout, "")
        self.assertIn(
            "group_overflow is positive with 1 retained groups (expected 10000)",
            reply.stderr,
        )

    def test_late_literal_with_retained_other_fails_at_cli(self) -> None:
        # Moving two folded records into literal_other keeps the total balanced,
        # but <other> cannot be both retained and late.
        report = saved_summary(over_limit_names(), split=True)
        report["group_overflow"] = {"literal_other": 2, "other_names": 5}
        reply = run_reader(report)
        self.assertEqual(reply.returncode, 1)
        self.assertEqual(reply.stdout, "")
        self.assertIn(
            "group_overflow.literal_other is positive while groups retains <other>",
            reply.stderr,
        )


if __name__ == "__main__":
    unittest.main()
