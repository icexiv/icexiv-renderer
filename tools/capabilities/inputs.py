"""Reduce versioned native traces and a DB VFS to portable evidence, read-only."""

import argparse
import gzip
import hashlib
import json
import re
import struct
import sys
from collections import Counter
from pathlib import Path

from files import publish

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
sys.path.insert(0, str(HERE.parent))
from material import declarations
from mesh import vertex_keys
from publish_item_assembly import evidence
from shader import declarations as shpk_declarations


def digest(path):
    with path.open("rb") as f:
        return hashlib.file_digest(f, "sha256").hexdigest()


def vfs_paths(folder, root):
    paths = {}

    def visit(key):
        raw = (folder / "index" / key[:2] / (key + ".json")).read_bytes()
        if hashlib.sha256(raw).hexdigest() != key:
            raise ValueError(f"VFS index digest {key}")
        node = json.loads(raw)
        if node["kind"] == "node":
            for child in node["children"]:
                visit(child)
        else:
            if paths.keys() & node["entries"].keys():
                raise ValueError("duplicate VFS path")
            paths.update(node["entries"])

    visit(root)
    return paths


def mesh_declarations(handle, header):
    if int.from_bytes(header[:4], "little") not in (0x01000005, 0x01000006):
        return []
    count = struct.unpack_from("<H", header, 12)[0]
    keys = {f"lod/{lod}" for lod in range(header[64])}
    keys.update(vertex_keys(handle.read(count * 136), count))
    return sorted(keys)


def collect(native, db):
    with gzip.open(ROOT / "docs/item-assembly.json.gz") as f:
        snapshot = json.load(f)
    rows = {r[0]: r for r in snapshot["rows"]}
    source = snapshot["source"]
    routes = db / "static/docs/item-routes.json.gz"
    if len(rows) != len(snapshot["rows"]) or digest(routes) != source["routesSha256"]:
        raise ValueError("snapshot identity")
    builder = db / "src/client/preview-scene-builder.js"
    if digest(builder) != source["recipeSha256"]["preview-scene-builder.js"]:
        raise ValueError("DB recipe source mismatch")
    declared_routes = sorted(set(re.findall(r"\bkind === '([A-Za-z]+)'", builder.read_text())))
    with gzip.open(routes) as f:
        recipes = json.load(f)["rows"]
    if len(recipes) != len(rows) or {r["id"] for r in recipes} != rows.keys():
        raise ValueError("route denominator")
    assets = db / "cdn/assets"
    if json.loads((assets / "manifest.json").read_text())["vfsRoot"] != source["vfsRoot"]:
        raise ValueError("wrong VFS")
    paths = vfs_paths(assets, source["vfsRoot"])
    info = {}

    def hit(key, sample, field):
        rec = info.setdefault(key, {})
        counter = rec.setdefault(field, [0, sample])
        counter[0] += 1

    headers = {}
    shpk_totals = Counter()
    for path, blob in sorted(paths.items()):
        ext = Path(path).suffix.lower() or "(none)"
        hit("extension/" + ext, path, "paths")
        if ext == ".shpk":
            hit("shader/" + Path(path).name, path, "paths")
        offset = {".mdl": 0, ".mtrl": 0, ".pap": 4, ".sklb": 4, ".tex": 4, ".atex": 4, ".shpk": 4}.get(ext)
        if offset is not None:
            with (assets / "blobs" / blob[:2] / blob).open("rb") as f:
                payload = f.read() if ext in (".mtrl", ".shpk") else f.read(68 if ext == ".mdl" else 8)
                mesh_keys = mesh_declarations(f, payload) if ext == ".mdl" else []
                h = payload[:8]
            value = struct.unpack_from("<I", h, offset)[0]
            keys = [f"header/{ext}/{value:#010x}", *mesh_keys]
            if ext in (".tex", ".atex"):
                keys.append(f"layout/{ext}/{struct.unpack_from('<I', h)[0] & 0x13C00000:#010x}")
            if ext == ".mdl":
                slot = re.search(r"_([a-z]{3})\.mdl$", path)
                group = "/".join(path.split("/")[:2])
                keys.append("model-root/" + group)
                if slot:
                    keys.append("part/" + group + "/" + slot[1])
            if ext == ".mtrl":
                keys.extend(declarations(payload))
            elif ext == ".shpk":
                declarations_in_file, counts = shpk_declarations(payload)
                keys.extend(f"{group}/{value}" for group, value in sorted(declarations_in_file))
                shpk_totals.update(counts)
            headers[path] = keys
            for key in keys:
                hit(key, path, "paths")
    for r in recipes:
        kind = (r["preview"] or {}).get("kind", "none")
        if rows[r["id"]][2] != kind:
            raise ValueError(f"route mismatch {r['id']}")
        if "slot" in r["input"]:
            hit("equip-slot/" + str(r["input"]["slot"]), f"#{r['id']} {r['name']} · {kind}", "items")
        hit("route/" + kind, f"#{r['id']} {r['name']}", "items")
    seen = set()
    with native.open() as f:
        if json.loads(next(f))["source"] != source:
            raise ValueError("native source")
        for line in f:
            r = json.loads(line)
            item = r["id"]
            if item in seen or evidence(r) != rows[item]:
                raise ValueError(f"native row {item}")
            seen.add(item)
            keys = set()
            for g in r.get("graph", []):
                keys.add("entity/" + g["kind"])
            for e in r.get("entities", []):
                for op, path, state, *_ in e["resources"]:
                    if op == "read" and state == "loaded":
                        keys.add("extension/" + (Path(path).suffix.lower() or "(none)"))
                        keys.update(headers.get(path, []))
                for s in e["steps"]:
                    keys.add("step/" + s["stage"])
                    for model in s.get("models", []):
                        for material in model["materials"]:
                            keys.add("shader/" + (material.get("shader") or "(none)"))
            for key in keys:
                hit(key, f"#{item} {r['name']} · {r['route']}", "native")
                routes_hit = info[key].setdefault("routes", {})
                routes_hit[r["route"]] = routes_hit.get(r["route"], 0) + 1
    if seen != rows.keys():
        raise ValueError("incomplete native inventory")
    return {
        "source": source,
        "nativeSha256Jsonl": digest(native),
        "vfsPaths": len(paths),
        "vfsShpkTotals": shpk_totals,
        "declaredRoutes": declared_routes,
        "entries": info,
    }


if __name__ == "__main__":
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("native", type=Path)
    p.add_argument("db", type=Path)
    p.add_argument("output", type=Path)
    a = p.parse_args()
    publish(
        a.output, json.dumps(collect(a.native, a.db), ensure_ascii=False, sort_keys=True, indent=2) + "\n"
    )
