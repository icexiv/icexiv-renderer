#!/usr/bin/env python3
"""Build and validate the semantic capability coverage data for icexiv-renderer."""

from __future__ import annotations

import argparse
import json
import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
CATALOG_DIR = Path(__file__).resolve().parent / "catalog"
DEFAULT_OUTPUT = ROOT / "docs" / "capabilities-data.json"
DOCS_CAPABILITIES_DIR = ROOT / "docs" / "capabilities"

VALID_STATUSES = ("supported", "partial", "missing", "investigate")
VALID_PARITIES = ("assembly-verified", "visual-verified", "runtime-only")
VALID_CONTRACT_STATUSES = ("pass", "gap", "unverified")
VALID_ISSUE_STATUSES = ("open", "fixed")
VALID_VERIFICATIONS = ("源码核对", "单元测试", "CPU 装配", "GPU 渲染", "实机对照")
LOCAL_CODE_PREFIXES = (
    "src/",
    "crates/",
    "shaders/",
    "web/",
    "tools/",
    "docs/",
    "examples/",
    "scripts/",
    "tests/",
)
TEST_SEARCH_DIRS = ("src", "crates", "tests", "scripts", "tools")
TEST_SCRIPT_SUFFIXES = (".rs", ".py", ".mjs", ".js", ".sh")

_RUST_FN_RE = re.compile(r"\bfn\s+([A-Za-z_][A-Za-z0-9_]*)\b")
_PY_DEF_RE = re.compile(r"\bdef\s+([A-Za-z_][A-Za-z0-9_]*)\b")
_JS_FN_RE = re.compile(r"\bfunction\s+([A-Za-z_][A-Za-z0-9_]*)\b")


class ValidationError(ValueError):
    """Raised when the capability catalog violates schema or integrity rules."""


def empty_counts() -> dict[str, int]:
    return {status: 0 for status in VALID_STATUSES} | {"total": 0}


def empty_parity_counts() -> dict[str, int]:
    return {parity: 0 for parity in VALID_PARITIES} | {"total": 0}


def add_counts(target: dict[str, int], source: dict[str, int]) -> None:
    for key in (*VALID_STATUSES, "total"):
        target[key] += source[key]


def add_parity_counts(target: dict[str, int], source: dict[str, int]) -> None:
    for key in (*VALID_PARITIES, "total"):
        target[key] += source[key]


def with_rate(counts: dict[str, int]) -> dict[str, int | float]:
    total = counts["total"]
    rate = round((counts["supported"] / total) * 100, 1) if total else 0.0
    return {**counts, "supportedRate": rate}


def build_test_symbol_index(repo_root: Path) -> set[str]:
    """Scan real source/test/script files for function definitions to verify test anchors."""
    symbols: set[str] = set()
    catalog_dir = (repo_root / "tools" / "capabilities" / "catalog").resolve()
    for rel_dir in TEST_SEARCH_DIRS:
        base = repo_root / rel_dir
        if not base.exists():
            continue
        for path in base.rglob("*"):
            if not path.is_file():
                continue
            if path.suffix not in (".rs", ".py", ".mjs", ".js"):
                continue
            if catalog_dir in path.resolve().parents:
                continue
            try:
                text = path.read_text(encoding="utf-8", errors="ignore")
            except OSError:
                continue
            if path.suffix == ".rs":
                symbols.update(_RUST_FN_RE.findall(text))
            elif path.suffix == ".py":
                symbols.update(_PY_DEF_RE.findall(text))
            else:
                symbols.update(_JS_FN_RE.findall(text))
    return symbols


def validate_code_path(path_str: str, repo_root: Path, item_id: str) -> None:
    if not isinstance(path_str, str) or not path_str.strip():
        raise ValidationError(f"{item_id}: code path must be a non-empty string")
    if path_str.startswith(LOCAL_CODE_PREFIXES):
        full = repo_root / path_str.rstrip("/")
        if not full.exists():
            raise ValidationError(
                f"{item_id}: local code path does not exist: {path_str}"
            )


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
        raise ValidationError(
            f"{item_id}: doc link target does not exist: {doc_link}"
        )


def validate_test_anchor(
    anchor: str,
    repo_root: Path,
    symbol_index: set[str],
    item_id: str,
) -> None:
    if not isinstance(anchor, str) or not anchor.strip():
        raise ValidationError(f"{item_id}: test anchor must be a non-empty string")
    clean = anchor.strip()
    if "/" in clean or clean.endswith(TEST_SCRIPT_SUFFIXES):
        full = repo_root / clean
        if not full.is_file():
            raise ValidationError(
                f"{item_id}: test script/file anchor does not exist: {clean}"
            )
    elif clean not in symbol_index:
        raise ValidationError(
            f"{item_id}: test function anchor not found in repository source: {clean}"
        )


def validate_contracts(
    raw_contracts: object,
    status: str,
    repo_root: Path,
    symbol_index: set[str] | None,
    check_paths: bool,
    item_id: str,
) -> list[dict] | None:
    if raw_contracts is None:
        return None
    if not isinstance(raw_contracts, list):
        raise ValidationError(f"{item_id}: 'contracts' must be a list")
    normalized: list[dict] = []
    for idx, entry in enumerate(raw_contracts):
        if not isinstance(entry, dict):
            raise ValidationError(f"{item_id}: contracts[{idx}] must be an object")
        c_name = entry.get("name")
        if not isinstance(c_name, str) or not c_name.strip():
            raise ValidationError(
                f"{item_id}: contracts[{idx}] missing non-empty 'name'"
            )
        c_status = entry.get("status")
        if c_status not in VALID_CONTRACT_STATUSES:
            raise ValidationError(
                f"{item_id}: contracts[{idx}] invalid status '{c_status}'"
            )
        # Rule B: any non-pass contract blocks 'supported' (green).
        if status == "supported" and c_status != "pass":
            raise ValidationError(
                f"{item_id}: cannot mark status 'supported' while contract "
                f"'{c_name.strip()}' has status '{c_status}'"
            )
        c_out: dict = {
            "name": c_name.strip(),
            "status": c_status,
        }
        c_test = entry.get("test")
        if c_test is not None:
            if not isinstance(c_test, str) or not c_test.strip():
                raise ValidationError(
                    f"{item_id}: contracts[{idx}].test must be a non-empty string"
                )
            if check_paths and symbol_index is not None:
                validate_test_anchor(c_test, repo_root, symbol_index, item_id)
            c_out["test"] = c_test.strip()
        normalized.append(c_out)
    return normalized or None


def validate_tests(
    raw_tests: object,
    repo_root: Path,
    symbol_index: set[str] | None,
    check_paths: bool,
    item_id: str,
) -> list[str] | None:
    if raw_tests is None:
        return None
    if not isinstance(raw_tests, list):
        raise ValidationError(f"{item_id}: 'tests' must be a list")
    normalized: list[str] = []
    for idx, anchor in enumerate(raw_tests):
        if not isinstance(anchor, str) or not anchor.strip():
            raise ValidationError(
                f"{item_id}: tests[{idx}] must be a non-empty string"
            )
        if check_paths and symbol_index is not None:
            validate_test_anchor(anchor, repo_root, symbol_index, item_id)
        normalized.append(anchor.strip())
    return normalized or None


def validate_known_issues(
    raw_issues: object,
    status: str,
    item_id: str,
) -> list[dict] | None:
    if raw_issues is None:
        return None
    if not isinstance(raw_issues, list):
        raise ValidationError(f"{item_id}: 'knownIssues' must be a list")
    normalized: list[dict] = []
    for idx, entry in enumerate(raw_issues):
        if not isinstance(entry, dict):
            raise ValidationError(f"{item_id}: knownIssues[{idx}] must be an object")
        issue_id = entry.get("id")
        if not isinstance(issue_id, str) or not issue_id.strip():
            raise ValidationError(
                f"{item_id}: knownIssues[{idx}] missing non-empty 'id'"
            )
        issue_summary = entry.get("summary")
        if not isinstance(issue_summary, str) or not issue_summary.strip():
            raise ValidationError(
                f"{item_id}: knownIssues[{idx}] missing non-empty 'summary'"
            )
        issue_status = entry.get("status")
        if issue_status not in VALID_ISSUE_STATUSES:
            raise ValidationError(
                f"{item_id}: knownIssues[{idx}] invalid status '{issue_status}'"
            )
        # Rule A: any open known issue blocks 'supported' (green).
        if status == "supported" and issue_status == "open":
            raise ValidationError(
                f"{item_id}: cannot mark status 'supported' with open knownIssue '{issue_id.strip()}'"
            )
        out: dict = {
            "id": issue_id.strip(),
            "summary": issue_summary.strip(),
            "status": issue_status,
        }
        url = entry.get("url")
        if url is not None:
            if not isinstance(url, str) or not url.strip().startswith(
                ("http://", "https://")
            ):
                raise ValidationError(
                    f"{item_id}: knownIssues[{idx}].url must be an http(s) URL"
                )
            out["url"] = url.strip()
        normalized.append(out)
    return normalized or None


def validate_item(
    raw: dict,
    seen_ids: set[str],
    repo_root: Path,
    check_paths: bool,
    symbol_index: set[str] | None = None,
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

    parity = raw.get("parity")
    if parity not in VALID_PARITIES:
        raise ValidationError(
            f"{item_id}: missing or invalid 'parity' '{parity}' "
            f"(expected one of {', '.join(VALID_PARITIES)})"
        )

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
        raise ValidationError(
            f"{item_id}: optional 'coverage' must be a non-empty string"
        )

    doc = raw.get("doc")
    if doc is not None and check_paths:
        validate_doc_link(doc, repo_root, item_id)

    contracts = validate_contracts(
        raw.get("contracts"), status, repo_root, symbol_index, check_paths, item_id
    )
    tests = validate_tests(
        raw.get("tests"), repo_root, symbol_index, check_paths, item_id
    )
    known_issues = validate_known_issues(raw.get("knownIssues"), status, item_id)

    normalized: dict = {
        "id": item_id,
        "name": name.strip(),
        "status": status,
        "parity": parity,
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
    if contracts:
        normalized["contracts"] = contracts
    if tests:
        normalized["tests"] = tests
    if known_issues:
        normalized["knownIssues"] = known_issues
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

    symbol_index = build_test_symbol_index(repo_root) if check_paths else None

    seen_ids: set[str] = set()
    total_counts = empty_counts()
    total_parity = empty_parity_counts()
    total_supported_parity = empty_parity_counts()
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
        mod_parity = empty_parity_counts()
        mod_supported_parity = empty_parity_counts()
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
            grp_parity = empty_parity_counts()
            grp_supported_parity = empty_parity_counts()
            items: list[dict] = []
            for raw_item in raw_items:
                item = validate_item(
                    raw_item, seen_ids, repo_root, check_paths, symbol_index
                )
                grp_counts[item["status"]] += 1
                grp_counts["total"] += 1
                grp_parity[item["parity"]] += 1
                grp_parity["total"] += 1
                if item["status"] == "supported":
                    grp_supported_parity[item["parity"]] += 1
                    grp_supported_parity["total"] += 1
                items.append(item)

            add_counts(mod_counts, grp_counts)
            add_parity_counts(mod_parity, grp_parity)
            add_parity_counts(mod_supported_parity, grp_supported_parity)
            groups.append(
                {
                    "id": grp_id,
                    "name": grp_name.strip(),
                    "counts": with_rate(grp_counts),
                    "parityCounts": grp_parity,
                    "supportedParityCounts": grp_supported_parity,
                    "items": items,
                }
            )

        add_counts(total_counts, mod_counts)
        add_parity_counts(total_parity, mod_parity)
        add_parity_counts(total_supported_parity, mod_supported_parity)
        modules.append(
            {
                "id": mod_id,
                "name": mod_name.strip(),
                "summary": mod_summary.strip(),
                "counts": with_rate(mod_counts),
                "parityCounts": mod_parity,
                "supportedParityCounts": mod_supported_parity,
                "groups": groups,
            }
        )

    payload: dict = {
        "schemaVersion": meta["schemaVersion"],
        "title": meta["title"],
        "subtitle": meta["subtitle"],
        "baseline": meta["baseline"],
        "statuses": meta["statuses"],
        "verificationLevels": meta["verificationLevels"],
        "counts": with_rate(total_counts),
        "parityCounts": total_parity,
        "supportedParityCounts": total_supported_parity,
        "modules": modules,
    }
    if "parityLevels" in meta:
        payload["parityLevels"] = meta["parityLevels"]
    return payload


def serialize(payload: dict) -> str:
    return json.dumps(payload, ensure_ascii=False, indent=2) + "\n"


def print_summary(payload: dict) -> None:
    c = payload["counts"]
    sp = payload["supportedParityCounts"]
    print(
        f"Total: {c['total']} | 完整 {c['supported']} ({c['supportedRate']}%) | "
        f"部分 {c['partial']} | 待实现 {c['missing']} | 待调研 {c['investigate']}"
    )
    print(
        f"绿项防虚绿核对: 汇编核对 {sp['assembly-verified']} | "
        f"视觉实证 {sp['visual-verified']} | 仅运行时(待核查) {sp['runtime-only']}"
    )
    print("-" * 96)
    for mod in payload["modules"]:
        mc = mod["counts"]
        msp = mod["supportedParityCounts"]
        print(
            f"{mod['name']:<22} {mc['supported']:>2}/{mc['total']:<2} ({mc['supportedRate']:>5.1f}%)  "
            f"绿:{mc['supported']:<2} 橙:{mc['partial']:<2} 红:{mc['missing']:<2} 灰:{mc['investigate']:<2}  "
            f"| 绿深度 汇编:{msp['assembly-verified']:<2} 视觉:{msp['visual-verified']:<2} 仅运行:{msp['runtime-only']:<2}"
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
