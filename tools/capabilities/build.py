"""Join declarations, source dispatch and observations. Run offline with Python 3.11+."""

import argparse
import csv
import gzip
import hashlib
import json
from collections import Counter

from effects import pack_rows
from files import publish
from formats import schemas
from hierarchy import groups
from model_cube import apply_model_cube
from record import INPUTS, PACK, STUDY, read
from schema import HERE, ROOT, locked_revision
from surfaces import implementation_rows, native_issues

from assets import asset_rows

OUTPUT = ROOT / "docs/renderer-capabilities.json.gz"


def build(include_study=True):
    inputs = json.loads(read(INPUTS))
    pack = json.loads(read(PACK))
    study = json.loads(read(STUDY)) if include_study else None
    schema = json.loads(read("tools/capabilities/schema.json"))
    snapshot = ROOT / "docs/item-assembly.json.gz"
    snapshot_bytes = snapshot.read_bytes()
    snapshot_hash = hashlib.sha256(snapshot_bytes).hexdigest()
    doc = json.loads(gzip.decompress(snapshot_bytes))
    items = {r[0]: r for r in doc["rows"]}
    if len(items) != len(doc["rows"]) or len(items) != doc["source"]["items"]:
        raise ValueError("duplicate or missing assembly IDs")
    if sum(v for k, v in pack["stats"].items() if k.startswith("entryKind.")) != pack["stats"]["locations"]:
        raise ValueError("SqPack container denominator")
    if inputs["source"] != doc["source"] or pack["version"] != doc["source"]["gameVersion"]:
        raise ValueError("incompatible versions")
    if (study and study["snapshot"] != snapshot_hash) or schema["revision"] != locked_revision():
        raise ValueError("refresh the corresponding input or use its version")
    rows = []
    with (HERE / "reviews.tsv").open() as f:
        for r in csv.DictReader(f, delimiter="\t"):
            if not (ROOT / r["source"]).is_file():
                raise ValueError(r["source"])
            key = r["id"].replace("avfx-union", "avfx union")
            if not study:
                r.update(status="未知", level="无逐项观测", condition="此版本待复核适用条件。", proof="")
            elif key in study["groups"]:
                ids = study["groups"][key]
                r.update(
                    ids=ids,
                    routes=dict(Counter(items[i][2] for i in ids)),
                    source=r["source"] + " · " + STUDY,
                )
                r["proof"] += f" 涉及 {len(ids)} 个不同物品 ID。"
            r["id"] = "review/" + r["id"]
            rows.append(r)
    for collection in [
        schemas(schema, inputs["entries"], study),
        pack_rows(pack, schema, inputs),
        asset_rows(inputs, items, pack, include_study),
        implementation_rows(),
        native_issues(items),
    ]:
        rows.extend(sorted(collection, key=lambda r: r["id"]))
    cube = apply_model_cube(rows, doc["source"]) if study else None
    parameter_names = {
        r["id"].split("/")[-1]: name for r in rows if r["id"].startswith("assets/mtrl-constant/")
        and (name := r["title"].strip().partition(" ")[2])
    }
    for r in rows:
        if r["id"].startswith("pack/shpk-parameter/") and r["title"] in parameter_names:
            r["title"] += " " + parameter_names[r["title"]]
            r["source"] += " · src/assets/loaders/material.rs"
        r["groups"] = groups(r, inputs["entries"])
    ids = [r["id"] for r in rows]
    id_set = set(ids)
    if len(id_set) != len(ids):
        raise ValueError(f"duplicate rows: {[k for k, v in Counter(ids).items() if v > 1]}")
    if {r["status"] for r in rows} - {"完整", "部分", "缺失", "未知"}:
        raise ValueError("unknown implementation status")
    if any(
        not r.get(f)
        for r in rows
        for f in ["id", "stage", "path", "status", "condition", "source", "next", "level"]
    ):
        raise ValueError("incomplete capability row")
    # Reconcile each counted unit once in its own denominator.
    for family, denominator, unit in [
        ("extension", inputs["vfsPaths"], "paths"),
        ("route", len(items), "items"),
        ("header/.mdl", inputs["entries"]["extension/.mdl"]["paths"][0], "paths"),
        ("layout/.tex", inputs["entries"]["extension/.tex"]["paths"][0], "paths"),
    ]:
        total = sum(v[unit][0] for k, v in inputs["entries"].items() if k.startswith(family + "/"))
        if total != denominator:
            raise ValueError(f"{family}: {total} != {denominator}")
    all_pack = pack["declarations"]
    for k in all_pack:
        target = (
            "assets/shader/" + k.split("/", 1)[1]
            if k.startswith("mtrl-package/")
            else ("assets/" + k if k.startswith(("mtrl-", "vertex/", "lod/")) else "pack/" + k)
        )
        if target not in id_set:
            raise ValueError("missing original declaration: " + target)
    for k, obs in inputs["entries"].items():
        group, val = k.split("/", 1)
        if group == "entity":
            included = (
                any(r["path"] == "EntityAssetSpec" and r["title"].lower() == val for r in rows)
                or "assets/" + k in id_set
            )
        elif group == "mtrl-package":
            included = "assets/shader/" + val in id_set
        elif group.startswith("shpk-"):
            included = "pack/" + k in id_set
        else:
            included = "assets/" + k in id_set
        if not included:
            raise ValueError("missing native/VFS category: " + k)
        if "native" in obs and sum(obs["routes"].values()) != obs["native"][0]:
            raise ValueError("invalid native route count: " + k)
    return {
        "version": 1,
        "source": inputs["source"],
        "provenance": {
            **({"modelCube": cube} if cube else {}),
            "formatRevision": schema["revision"],
            "nativeJsonlSha256": inputs["nativeSha256Jsonl"],
            "assemblySnapshotSha256": snapshot_hash,
            "studyFilesSha256": study["files"] if study else {},
        },
        "vfsPaths": inputs["vfsPaths"],
        "vfsShpkTotals": inputs["vfsShpkTotals"],
        "pack": pack["stats"],
        "indexes": pack["indexes"],
        "items": dict(Counter(r[3] for r in items.values())),
        "stages": dict(Counter(r["stage"] for r in rows)),
        "statuses": dict(Counter(r["status"] for r in rows)),
        "rows": rows,
    }


if __name__ == "__main__":
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("--check", action="store_true", help="fail on stale published inventory")
    p.add_argument(
        "--without-study", action="store_true", help="reset reviewed observations for a new baseline"
    )
    p.add_argument("--query", help="substring of row or evidence (JSON Lines)")
    p.add_argument("--stage")
    p.add_argument("--path")
    p.add_argument("--status")
    a = p.parse_args()
    d = build(include_study=not a.without_study)
    if any([a.query, a.stage, a.path, a.status]):
        for r in d["rows"]:
            if all(not getattr(a, k) or getattr(a, k) == r[k] for k in ("stage", "path", "status")):
                line = json.dumps(r, ensure_ascii=False)
                if not a.query or a.query.casefold() in line.casefold():
                    print(line)
    else:
        raw = json.dumps(d, ensure_ascii=False, sort_keys=True, separators=(",", ":")).encode()
        if a.check:
            if gzip.decompress(OUTPUT.read_bytes()) != raw:
                raise SystemExit("stale snapshot; run build.py")
        else:
            publish(OUTPUT, gzip.compress(raw, compresslevel=9, mtime=0))
        print(len(d["rows"]), d["statuses"], d["stages"])
