#!/usr/bin/env python3
"""Unit tests for the semantic capability catalog builder and anti-false-green validator."""

from __future__ import annotations

import json
import tempfile
import unittest
from pathlib import Path

import build


def sample_meta() -> dict:
    return {
        "schemaVersion": 3,
        "title": "Test",
        "subtitle": "Sub",
        "baseline": {"gameVersion": "test"},
        "statuses": [],
        "parityLevels": [],
        "verificationLevels": list(build.VALID_VERIFICATIONS),
    }


def valid_item(**overrides: object) -> dict:
    base: dict = {
        "id": "i1",
        "name": "Item 1",
        "status": "supported",
        "parity": "runtime-only",
        "summary": "Done",
        "details": "Details",
        "verification": ["源码核对"],
        "code": ["icexiv-data/src/lib.rs"],
    }
    base.update(overrides)
    return base


def write_catalog(root: Path, module: dict) -> Path:
    cat = root / "catalog"
    cat.mkdir()
    (cat / "meta.json").write_text(json.dumps(sample_meta()), encoding="utf-8")
    (cat / "01-mod.json").write_text(json.dumps(module), encoding="utf-8")
    return cat


def single_item_module(item: dict) -> dict:
    return {
        "id": "m1",
        "name": "Mod 1",
        "summary": "Summary",
        "groups": [{"id": "g1", "name": "Group 1", "items": [item]}],
    }


class BuildValidationTests(unittest.TestCase):
    def test_real_catalog_builds_and_passes_all_checks(self) -> None:
        payload = build.build_payload()
        counts = payload["counts"]
        self.assertGreaterEqual(counts["total"], 133)
        self.assertLessEqual(counts["total"], 180)
        self.assertEqual(
            counts["total"],
            counts["supported"]
            + counts["partial"]
            + counts["missing"]
            + counts["investigate"],
        )
        self.assertEqual(
            counts["total"],
            sum(mod["counts"]["total"] for mod in payload["modules"]),
        )
        # Verify parity rollups match totals globally and per module.
        pc = payload["parityCounts"]
        sp = payload["supportedParityCounts"]
        self.assertEqual(pc["total"], counts["total"])
        self.assertEqual(
            pc["total"],
            pc["assembly-verified"] + pc["visual-verified"] + pc["runtime-only"],
        )
        self.assertEqual(sp["total"], counts["supported"])
        self.assertEqual(
            sp["total"],
            sp["assembly-verified"] + sp["visual-verified"] + sp["runtime-only"],
        )
        self.assertGreater(sp["assembly-verified"], 20)
        self.assertGreater(sp["visual-verified"], 20)
        self.assertGreater(sp["runtime-only"], 0)
        for mod in payload["modules"]:
            self.assertEqual(mod["parityCounts"]["total"], mod["counts"]["total"])
            self.assertEqual(
                mod["supportedParityCounts"]["total"], mod["counts"]["supported"]
            )

        # Ensure character / characterlegacy split exists and #10 / #11 are recorded as fixed.
        by_id = {
            item["id"]: item
            for mod in payload["modules"]
            for grp in mod["groups"]
            for item in grp["items"]
        }
        self.assertIn("material.shpk.character", by_id)
        self.assertIn("material.shpk.characterlegacy", by_id)
        self.assertEqual(by_id["material.shpk.character"]["parity"], "assembly-verified")
        self.assertEqual(
            by_id["material.shpk.characterlegacy"]["parity"], "assembly-verified"
        )
        issue_ids = {
            issue["id"]: issue["status"]
            for item in by_id.values()
            for issue in item.get("knownIssues", [])
        }
        self.assertEqual(issue_ids.get("icexiv-db#10"), "fixed")
        self.assertEqual(issue_ids.get("icexiv-db#11"), "fixed")

    def test_partial_without_gap_fails(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            cat = write_catalog(
                Path(tmp),
                single_item_module(valid_item(status="partial")),
            )
            with self.assertRaisesRegex(
                build.ValidationError, "requires a plain-language 'gap'"
            ):
                build.build_payload(cat, check_paths=False)

    def test_missing_or_invalid_parity_fails(self) -> None:
        item = valid_item()
        del item["parity"]
        with tempfile.TemporaryDirectory() as tmp:
            cat = write_catalog(Path(tmp), single_item_module(item))
            with self.assertRaisesRegex(build.ValidationError, "missing or invalid 'parity'"):
                build.build_payload(cat, check_paths=False)

        with tempfile.TemporaryDirectory() as tmp:
            cat = write_catalog(
                Path(tmp),
                single_item_module(valid_item(parity="trust-me")),
            )
            with self.assertRaisesRegex(build.ValidationError, "missing or invalid 'parity'"):
                build.build_payload(cat, check_paths=False)

    def test_duplicate_ids_fail(self) -> None:
        item = valid_item(id="dup")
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

    def test_rule_a_open_known_issue_blocks_supported(self) -> None:
        item = valid_item(
            status="supported",
            knownIssues=[
                {
                    "id": "icexiv-db#99",
                    "summary": "Unfixed shading defect",
                    "status": "open",
                }
            ],
        )
        with tempfile.TemporaryDirectory() as tmp:
            cat = write_catalog(Path(tmp), single_item_module(item))
            with self.assertRaisesRegex(
                build.ValidationError, "cannot mark status 'supported' with open knownIssue"
            ):
                build.build_payload(cat, check_paths=False)

        # Same open issue on a 'partial' item is allowed.
        partial_item = valid_item(
            status="partial",
            gap="Known shading defect tracked in #99",
            knownIssues=item["knownIssues"],
        )
        with tempfile.TemporaryDirectory() as tmp:
            cat = write_catalog(Path(tmp), single_item_module(partial_item))
            payload = build.build_payload(cat, check_paths=False)
            self.assertEqual(payload["counts"]["partial"], 1)

    def test_rule_b_non_pass_contract_blocks_supported(self) -> None:
        for bad_status in ("gap", "unverified"):
            item = valid_item(
                status="supported",
                contracts=[{"name": "Must match DXBC", "status": bad_status}],
            )
            with tempfile.TemporaryDirectory() as tmp:
                cat = write_catalog(Path(tmp), single_item_module(item))
                with self.assertRaisesRegex(
                    build.ValidationError,
                    f"cannot mark status 'supported' while contract .* has status '{bad_status}'",
                ):
                    build.build_payload(cat, check_paths=False)

        # Gap contract on a 'partial' item is allowed.
        partial_item = valid_item(
            status="partial",
            gap="Missing planar reflection",
            contracts=[
                {"name": "Refraction works", "status": "pass"},
                {"name": "Planar reflection", "status": "gap"},
            ],
        )
        with tempfile.TemporaryDirectory() as tmp:
            cat = write_catalog(Path(tmp), single_item_module(partial_item))
            payload = build.build_payload(cat, check_paths=False)
            self.assertEqual(payload["counts"]["partial"], 1)

    def test_rule_c_dangling_test_anchor_fails(self) -> None:
        item_bad_fn = valid_item(tests=["this_test_function_definitely_does_not_exist_12345"])
        with tempfile.TemporaryDirectory() as tmp:
            cat = write_catalog(Path(tmp), single_item_module(item_bad_fn))
            with self.assertRaisesRegex(
                build.ValidationError, "test function anchor not found"
            ):
                build.build_payload(cat, repo_root=build.ROOT, check_paths=True)

        item_bad_contract_test = valid_item(
            contracts=[
                {
                    "name": "Fake contract",
                    "status": "pass",
                    "test": "scripts/does-not-exist-check.mjs",
                }
            ]
        )
        with tempfile.TemporaryDirectory() as tmp:
            cat = write_catalog(Path(tmp), single_item_module(item_bad_contract_test))
            with self.assertRaisesRegex(
                build.ValidationError, "test script/file anchor does not exist"
            ):
                build.build_payload(cat, repo_root=build.ROOT, check_paths=True)

    def test_rule_d_nonexistent_code_or_doc_path_fails(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            cat = write_catalog(
                Path(tmp),
                single_item_module(
                    valid_item(code=["src/definitely/does_not_exist.rs"])
                ),
            )
            with self.assertRaisesRegex(
                build.ValidationError, "local code path does not exist"
            ):
                build.build_payload(cat, repo_root=build.ROOT, check_paths=True)

        with tempfile.TemporaryDirectory() as tmp:
            cat = write_catalog(
                Path(tmp),
                single_item_module(valid_item(doc="../verification/does-not-exist/")),
            )
            with self.assertRaisesRegex(
                build.ValidationError, "doc link target does not exist"
            ):
                build.build_payload(cat, repo_root=build.ROOT, check_paths=True)

    def test_rollup_aggregation_math_includes_parity(self) -> None:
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
                                valid_item(
                                    id="a",
                                    name="A",
                                    status="supported",
                                    parity="assembly-verified",
                                ),
                                valid_item(
                                    id="b",
                                    name="B",
                                    status="supported",
                                    parity="runtime-only",
                                ),
                                valid_item(
                                    id="c",
                                    name="C",
                                    status="missing",
                                    parity="runtime-only",
                                    gap="Missing C",
                                ),
                            ],
                        }
                    ],
                },
            )
            payload = build.build_payload(cat, check_paths=False)
            self.assertEqual(payload["counts"]["total"], 3)
            self.assertEqual(payload["counts"]["supported"], 2)
            self.assertEqual(payload["counts"]["missing"], 1)
            self.assertEqual(payload["counts"]["supportedRate"], 66.7)
            self.assertEqual(payload["parityCounts"]["assembly-verified"], 1)
            self.assertEqual(payload["parityCounts"]["runtime-only"], 2)
            self.assertEqual(payload["supportedParityCounts"]["assembly-verified"], 1)
            self.assertEqual(payload["supportedParityCounts"]["runtime-only"], 1)
            self.assertEqual(payload["supportedParityCounts"]["total"], 2)


if __name__ == "__main__":
    unittest.main()
