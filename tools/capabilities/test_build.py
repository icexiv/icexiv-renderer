#!/usr/bin/env python3
"""Unit tests for the semantic capability catalog builder and validator."""

from __future__ import annotations

import json
import tempfile
import unittest
from pathlib import Path

import build


def sample_meta() -> dict:
    return {
        "schemaVersion": 2,
        "title": "Test",
        "subtitle": "Sub",
        "baseline": {"gameVersion": "test"},
        "statuses": [],
        "verificationLevels": list(build.VALID_VERIFICATIONS),
    }


def write_catalog(root: Path, module: dict) -> Path:
    cat = root / "catalog"
    cat.mkdir()
    (cat / "meta.json").write_text(json.dumps(sample_meta()), encoding="utf-8")
    (cat / "01-mod.json").write_text(json.dumps(module), encoding="utf-8")
    return cat


class BuildValidationTests(unittest.TestCase):
    def test_real_catalog_builds_and_passes_all_checks(self) -> None:
        payload = build.build_payload()
        counts = payload["counts"]
        self.assertGreaterEqual(counts["total"], 80)
        self.assertLessEqual(counts["total"], 180)
        self.assertEqual(
            counts["total"],
            counts["supported"]
            + counts["partial"]
            + counts["missing"]
            + counts["investigate"],
        )
        # Ensure real counts sum accurately from modules.
        self.assertEqual(
            counts["total"],
            sum(mod["counts"]["total"] for mod in payload["modules"]),
        )
        self.assertGreater(counts["supported"], 50)
        self.assertGreater(counts["partial"], 10)
        self.assertEqual(
            counts["missing"],
            sum(
                item["status"] == "missing"
                for module in payload["modules"]
                for group in module["groups"]
                for item in group["items"]
            ),
        )
        self.assertGreater(counts["investigate"], 0)

    def test_partial_without_gap_fails(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            cat = write_catalog(
                Path(tmp),
                {
                    "id": "m1",
                    "name": "Mod 1",
                    "summary": "Summary",
                    "groups": [
                        {
                            "id": "g1",
                            "name": "Group 1",
                            "items": [
                                {
                                    "id": "i1",
                                    "name": "Item 1",
                                    "status": "partial",
                                    "summary": "Half done",
                                    "details": "Details",
                                    "verification": ["源码核对"],
                                    "code": ["icexiv-data/src/lib.rs"],
                                }
                            ],
                        }
                    ],
                },
            )
            with self.assertRaisesRegex(build.ValidationError, "requires a plain-language 'gap'"):
                build.build_payload(cat, check_paths=False)

    def test_duplicate_ids_fail(self) -> None:
        item = {
            "id": "dup",
            "name": "Item",
            "status": "supported",
            "summary": "Done",
            "details": "Details",
            "verification": ["源码核对"],
            "code": ["icexiv-data/src/lib.rs"],
        }
        with tempfile.TemporaryDirectory() as tmp:
            cat = write_catalog(
                Path(tmp),
                {
                    "id": "m1",
                    "name": "Mod 1",
                    "summary": "Summary",
                    "groups": [{"id": "g1", "name": "Group 1", "items": [item, item]}],
                },
            )
            with self.assertRaisesRegex(build.ValidationError, "duplicate id"):
                build.build_payload(cat, check_paths=False)

    def test_nonexistent_local_code_path_fails(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            cat = write_catalog(
                Path(tmp),
                {
                    "id": "m1",
                    "name": "Mod 1",
                    "summary": "Summary",
                    "groups": [
                        {
                            "id": "g1",
                            "name": "Group 1",
                            "items": [
                                {
                                    "id": "i1",
                                    "name": "Item 1",
                                    "status": "supported",
                                    "summary": "Done",
                                    "details": "Details",
                                    "verification": ["源码核对"],
                                    "code": ["src/definitely/does_not_exist.rs"],
                                }
                            ],
                        }
                    ],
                },
            )
            with self.assertRaisesRegex(build.ValidationError, "local code path does not exist"):
                build.build_payload(cat, repo_root=build.ROOT, check_paths=True)

    def test_rollup_aggregation_math(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            cat = write_catalog(
                Path(tmp),
                {
                    "id": "m1",
                    "name": "Mod 1",
                    "summary": "Summary",
                    "groups": [
                        {
                            "id": "g1",
                            "name": "Group 1",
                            "items": [
                                {
                                    "id": "a",
                                    "name": "A",
                                    "status": "supported",
                                    "summary": "A",
                                    "details": "A",
                                    "verification": ["单元测试"],
                                    "code": ["icexiv-data/src/lib.rs"],
                                },
                                {
                                    "id": "b",
                                    "name": "B",
                                    "status": "missing",
                                    "summary": "B",
                                    "gap": "Missing B",
                                    "details": "B",
                                    "verification": ["源码核对"],
                                    "code": ["icexiv-data/src/lib.rs"],
                                },
                            ],
                        }
                    ],
                },
            )
            payload = build.build_payload(cat, check_paths=False)
            self.assertEqual(payload["counts"]["total"], 2)
            self.assertEqual(payload["counts"]["supported"], 1)
            self.assertEqual(payload["counts"]["missing"], 1)
            self.assertEqual(payload["counts"]["supportedRate"], 50.0)


if __name__ == "__main__":
    unittest.main()
