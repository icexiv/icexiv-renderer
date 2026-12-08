"""Reduce item-18 records to reproducible, queryable evidence without asset bytes."""

import argparse
import gzip
import json
from collections import defaultdict
from pathlib import Path

from files import publish
from inputs import ROOT, digest, vfs_paths


def collect(folder, assets):
    files = {}

    def load(name):
        files[name] = digest(folder / name)
        return json.loads((folder / name).read_text())

    with gzip.open(ROOT / "docs/item-assembly.json.gz") as f:
        snapshot = json.load(f)
    if snapshot["source"] != load("summary.json")["source"]:
        raise ValueError("special investigation uses different inputs")
    rows = {r[0]: r for r in snapshot["rows"]}
    blobs = vfs_paths(assets, snapshot["source"]["vfsRoot"])
    mismatches = {}
    for i, entries in load("weapon-imc-mismatch.json").items():
        for _, subset, used, material, expected, found in entries:
            if found and material and blobs[expected] != blobs[used]:
                mismatches[int(i)] = [subset, used, expected]
    for i, entries in load("other-imc.json").items():
        for _, status, used, expected, subset in entries:
            if status == "diff":
                if blobs[expected] == blobs[used]:
                    raise ValueError(expected)
                mismatches[int(i)] = [subset, used, expected]
    batches = defaultdict(set)
    batch_items = set()
    name = "batchinputs.jsonl"
    files[name] = digest(folder / name)
    with (folder / name).open() as f:
        batch_source = json.loads(next(f))["source"]
        if batch_source["vfsRoot"] != snapshot["source"]["vfsRoot"]:
            raise ValueError("batch study VFS")
        for r in map(json.loads, f):
            if r["id"] not in rows or r["id"] in batch_items:
                raise ValueError(f"invalid batch item {r['id']}")
            batch_items.add(r["id"])
            for e in r["entities"]:
                for s in e["steps"]:
                    for model in s.get("models", []):
                        for _, flags in model["batchInputs"]:
                            for flag, enabled in flags.items():
                                if enabled:
                                    batches[flag].add(r["id"])
    ids = load("ids.json")
    supplement = load("supplement.json")
    groups = {
        **ids,
        **supplement["ids"],
        "imc-bytes": sorted(mismatches),
        "imc-silent": sorted(i for i in mismatches if not rows[i][6]),
        "eid-only": sorted(int(i) for i, v in load("eid-points.json").items() if v["onlyEid"]),
    }
    for key, values in groups.items():
        if len(set(values)) != len(values) or not set(values) <= rows.keys():
            raise ValueError(key)
    return {
        "snapshot": digest(ROOT / "docs/item-assembly.json.gz"),
        "groups": groups,
        "imcExamples": {i: mismatches[i] for i in (2146, 7846, 8212, 10132)},
        "batchSource": batch_source,
        "batchItems": sorted(batch_items),
        "batchFlags": {k: sorted(v) for k, v in batches.items()},
        "frames": load("pixels.json"),
        "files": files | {"report.md": digest(folder / "report.md")},
    }


if __name__ == "__main__":
    p = argparse.ArgumentParser(description=__doc__)
    for name in ("folder", "assets", "output"):
        p.add_argument(name, type=Path)
    a = p.parse_args()
    publish(
        a.output,
        json.dumps(collect(a.folder, a.assets), ensure_ascii=False, sort_keys=True, separators=(",", ":"))
        + "\n",
    )
