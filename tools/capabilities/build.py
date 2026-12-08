#!/usr/bin/env python3
"""Build and validate the semantic capability coverage data for icexiv-renderer."""

from __future__ import annotations

import argparse
import json
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
CATALOG_DIR = Path(__file__).resolve().parent / "catalog"
DEFAULT_OUTPUT = ROOT / "docs" / "capabilities-data.json"
DOCS_CAPABILITIES_DIR = ROOT / "docs" / "capabilities"

VALID_STATUSES = ("supported", "partial", "missing", "investigate")
VALID_VERIFICATIONS = ("源码核对", "单元测试", "CPU 装配", "GPU 渲染", "实机对照")
LOCAL_CODE_PREFIXES = ("src/", "crates/", "shaders/", "web/", "tools/", "docs/")


class ValidationError(ValueError):
    """Raised when the capability catalog violates schema or integrity rules."""


def empty_counts() -> dict[str, int]:
    return {status: 0 for status in VALID_STATUSES} | {"total": 0}


def add_counts(target: dict[str, int], source: dict[str, int]) -> None:
    for key in (*VALID_STATUSES, "total"):
        target[key] += source[key]


def with_rate(counts: dict[str, int]) -> dict[str, int | float]:
    total = counts["total"]
    rate = round((counts["supported"] / total) * 100, 1) if total else 0.0
    return {**counts, "supportedRate": rate}


def validate_code_path(path_str: str, repo_root: Path, item_id: str) -> None:
    if not isinstance(path_str, str) or not path_str.strip():
        raise ValidationError(f"{item_id}: code path must be a non-empty string")
    if path_str.startswith(LOCAL_CODE_PREFIXES):
        full = repo_root / path_str.rstrip("/")
        if not full.exists():
            raise ValidationError(f"{item_id}: local code path does not exist: {path_str}")


def validate_doc_link(doc_link: str, repo_root: Path, item_id: str) -> None:
    if not isinstance(doc_link, str) or not doc_link.strip():
        raise ValidationError(f"{item_id}: doc link must be a non-empty string")
    if doc_link.startswith(("http://", "https://")):
        return
    # Links are authored relative to /capabilities/ (i.e. docs/capabilities/).
    rel = doc_link.split("#", 1)[0].rstrip("/")
    target = (repo_root / "docs" / "capabilities" / rel).resolve()
    candidates = [
        target.with_suffix(".md"),
        target / "README.md",
        target / "index.md",
        target,
    ]
    if not any(candidate.exists() for candidate in candidates):
        raise ValidationError(f"{item_id}: doc link target does not exist: {doc_link}")


def validate_item(
    raw: dict,
    seen_ids: set[str],
    repo_root: Path,
    check_paths: bool,
) -> dict:
    item_id = raw.get("id")
    if not isinstance(item_id, str) or not item_id.strip():
        raise ValidationError("capability item missing non-empty 'id'")
    if item_id in seen_ids:
        raise ValidationError(f"duplicate id: {item_id}")
    seen_ids.add(item_id)

    name = raw.get("name")
    if not isinstance(name, str) or not name.strip():
        raise ValidationError(f"{item_id}: missing non-empty 'name'")

    status = raw.get("status")
    if status not in VALID_STATUSES:
        raise ValidationError(f"{item_id}: invalid status '{status}'")

    summary = raw.get("summary")
    if not isinstance(summary, str) or not summary.strip():
        raise ValidationError(f"{item_id}: missing non-empty 'summary'")

    gap = raw.get("gap")
    if status in ("partial", "missing", "investigate"):
        if not isinstance(gap, str) or not gap.strip():
            raise ValidationError(
                f"{item_id}: status '{status}' requires a plain-language 'gap' description"
            )
    elif gap is not None and (not isinstance(gap, str) or not gap.strip()):
        raise ValidationError(f"{item_id}: optional 'gap' must be a non-empty string")

    details = raw.get("details")
    if not isinstance(details, str) or not details.strip():
        raise ValidationError(f"{item_id}: missing non-empty 'details'")

    verification = raw.get("verification")
    if not isinstance(verification, list) or not verification:
        raise ValidationError(f"{item_id}: 'verification' must be a non-empty list")
    for badge in verification:
        if badge not in VALID_VERIFICATIONS:
            raise ValidationError(f"{item_id}: invalid verification level '{badge}'")

    code = raw.get("code", [])
    if not isinstance(code, list) or not code:
        raise ValidationError(f"{item_id}: 'code' must be a non-empty list of paths")
    if check_paths:
        for code_path in code:
            validate_code_path(code_path, repo_root, item_id)

    coverage = raw.get("coverage")
    if coverage is not None and (not isinstance(coverage, str) or not coverage.strip()):
        raise ValidationError(f"{item_id}: optional 'coverage' must be a non-empty string")

    doc = raw.get("doc")
    if doc is not None and check_paths:
        validate_doc_link(doc, repo_root, item_id)

    normalized: dict = {
        "id": item_id,
        "name": name.strip(),
        "status": status,
        "summary": summary.strip(),
        "details": details.strip(),
        "verification": verification,
        "code": code,
    }
    if gap:
        normalized["gap"] = gap.strip()
    if coverage:
        normalized["coverage"] = coverage.strip()
    if doc:
        normalized["doc"] = doc.strip()
    return normalized


def build_payload(
    catalog_dir: Path = CATALOG_DIR,
    repo_root: Path = ROOT,
    check_paths: bool = True,
) -> dict:
    meta_path = catalog_dir / "meta.json"
    if not meta_path.exists():
        raise ValidationError(f"missing metadata file: {meta_path}")
    meta = json.loads(meta_path.read_text(encoding="utf-8"))

    module_files = sorted(
        p for p in catalog_dir.glob("*.json") if p.name != "meta.json"
    )
    if not module_files:
        raise ValidationError(f"no module catalog files found in {catalog_dir}")

    seen_ids: set[str] = set()
    total_counts = empty_counts()
    modules: list[dict] = []

    for mod_path in module_files:
        raw_mod = json.loads(mod_path.read_text(encoding="utf-8"))
        mod_id = raw_mod.get("id")
        if not isinstance(mod_id, str) or not mod_id.strip():
            raise ValidationError(f"{mod_path.name}: module missing 'id'")
        if mod_id in seen_ids:
            raise ValidationError(f"duplicate id: {mod_id}")
        seen_ids.add(mod_id)

        mod_name = raw_mod.get("name")
        mod_summary = raw_mod.get("summary")
        if not isinstance(mod_name, str) or not mod_name.strip():
            raise ValidationError(f"{mod_id}: missing module 'name'")
        if not isinstance(mod_summary, str) or not mod_summary.strip():
            raise ValidationError(f"{mod_id}: missing module 'summary'")

        raw_groups = raw_mod.get("groups")
        if not isinstance(raw_groups, list) or not raw_groups:
            raise ValidationError(f"{mod_id}: module must have at least one group")

        mod_counts = empty_counts()
        groups: list[dict] = []
        for raw_grp in raw_groups:
            grp_id = raw_grp.get("id")
            if not isinstance(grp_id, str) or not grp_id.strip():
                raise ValidationError(f"{mod_id}: group missing 'id'")
            if grp_id in seen_ids:
                raise ValidationError(f"duplicate id: {grp_id}")
            seen_ids.add(grp_id)

            grp_name = raw_grp.get("name")
            if not isinstance(grp_name, str) or not grp_name.strip():
                raise ValidationError(f"{grp_id}: missing group 'name'")

            raw_items = raw_grp.get("items")
            if not isinstance(raw_items, list) or not raw_items:
                raise ValidationError(f"{grp_id}: group must have at least one item")

            grp_counts = empty_counts()
            items: list[dict] = []
            for raw_item in raw_items:
                item = validate_item(raw_item, seen_ids, repo_root, check_paths)
                grp_counts[item["status"]] += 1
                grp_counts["total"] += 1
                items.append(item)

            add_counts(mod_counts, grp_counts)
            groups.append(
                {
                    "id": grp_id,
                    "name": grp_name.strip(),
                    "counts": with_rate(grp_counts),
                    "items": items,
                }
            )

        add_counts(total_counts, mod_counts)
        modules.append(
            {
                "id": mod_id,
                "name": mod_name.strip(),
                "summary": mod_summary.strip(),
                "counts": with_rate(mod_counts),
                "groups": groups,
            }
        )

    return {
        "schemaVersion": meta["schemaVersion"],
        "title": meta["title"],
        "subtitle": meta["subtitle"],
        "baseline": meta["baseline"],
        "statuses": meta["statuses"],
        "verificationLevels": meta["verificationLevels"],
        "counts": with_rate(total_counts),
        "modules": modules,
    }


def serialize(payload: dict) -> str:
    return json.dumps(payload, ensure_ascii=False, indent=2) + "\n"


def print_summary(payload: dict) -> None:
    c = payload["counts"]
    print(
        f"Total: {c['total']} | 完整 {c['supported']} ({c['supportedRate']}%) | "
        f"部分 {c['partial']} | 待实现 {c['missing']} | 待调研 {c['investigate']}"
    )
    print("-" * 76)
    for mod in payload["modules"]:
        mc = mod["counts"]
        print(
            f"{mod['name']:<22} {mc['supported']:>2}/{mc['total']:<2} ({mc['supportedRate']:>5.1f}%)  "
            f"绿:{mc['supported']:<2} 橙:{mc['partial']:<2} 红:{mc['missing']:<2} 灰:{mc['investigate']:<2}"
        )


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--output",
        type=Path,
        default=DEFAULT_OUTPUT,
        help="Destination JSON file (default: docs/capabilities-data.json)",
    )
    parser.add_argument(
        "--check",
        action="store_true",
        help="Validate catalog and verify output file matches without writing",
    )
    parser.add_argument(
        "--summary",
        action="store_true",
        help="Print module-by-module summary counts",
    )
    args = parser.parse_args(argv)

    payload = build_payload()
    rendered = serialize(payload)

    if args.check:
        if not args.output.exists():
            print(f"ERROR: output file missing: {args.output}", file=sys.stderr)
            return 1
        current = args.output.read_text(encoding="utf-8")
        if current != rendered:
            print(
                f"ERROR: {args.output} is out of date; run `python3 tools/capabilities/build.py`",
                file=sys.stderr,
            )
            return 1
        print(f"OK: {args.output} is valid and up to date.")
    else:
        args.output.parent.mkdir(parents=True, exist_ok=True)
        args.output.write_text(rendered, encoding="utf-8")
        print(f"Wrote {args.output} ({len(rendered.encode('utf-8')):,} bytes)")

    if args.summary or not args.check:
        print_summary(payload)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
