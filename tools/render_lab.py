#!/usr/bin/env python3
"""Build and serve the local render-lab index.

The lab is a browser gallery for checking many item previews with the same Web
SDK used by the site. It reads manifests and content-addressed objects from an
export containing ``game-assets/models``; the renderer repository itself contains no game data.

Typical use from the renderer checkout::

    nix develop
    just build             # SDK + effects WASM
    ICEXIV_DB=/path/to/export just lab    # build the index and serve the gallery

The lab page fetches both ``pkg/`` and ``game-assets/models/``; serve their
common parent (``just lab`` does this with miniserve).
"""

from __future__ import annotations

import argparse
import hashlib
import json
import os
import re
import time
from http.server import SimpleHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

HERE = Path(__file__).resolve().parent
RENDERER = HERE.parent
DEFAULT_DB = Path(os.environ.get("ICEXIV_DB") or RENDERER.parent / "icexiv-db")
LAB = RENDERER / "web/lab"
RACES = [
    (1, "人族"),
    (2, "精灵族"),
    (3, "拉拉菲尔族"),
    (4, "猫魅族"),
    (5, "鲁加族"),
    (6, "敖龙族"),
    (7, "硌狮族"),
]


def find_names(db: Path) -> dict[str, str]:
    names: dict[str, str] = {}
    exported = db / "inputs/game-export/items.json"
    if exported.is_file():
        for row in json.loads(exported.read_bytes()):
            if row.get("id") and row.get("name"):
                names[str(row["id"])] = row["name"]
    audit = db / "audit/render-check/model-audit.json"
    if audit.is_file():
        data = json.loads(audit.read_bytes())
        for item, row in data.get("items", {}).items():
            if row.get("name"):
                names[str(item)] = row["name"]
    return names


def supports_tryon(manifest: dict) -> bool:
    """Whether the lab's try-on route has a model/equipment target."""
    parts = manifest.get("parts") or []
    kind = manifest.get("kind")
    if kind == "barding":
        return any(
            re.search(r"chara/demihuman/d0001/obj/equipment/e\d{4}/model/", part.get("model", ""))
            for part in parts
        )
    if kind in ("armor", "accessory"):
        return any(
            re.search(
                r"chara/(?:equipment|accessory)/[ea]\d{4}/model/c\d{4}[ea]\d{4}_"
                r"(?:met|top|glv|dwn|sho|ear|nek|wrs|rir|ril)\.mdl$",
                part.get("model", ""),
            )
            for part in parts
        )
    if kind in ("weapon", "heldProp"):
        return any(
            re.search(r"chara/weapon/w\d{4}/obj/body/b\d{4}/model/", part.get("model", ""))
            for part in parts
        )
    return False


def visual_key(manifest: dict) -> str:
    """Items that render the same share one lab entry.

    Model path alone is not enough: IMC variants, dyes/materials, resident
    effects and the animation record all change the preview. Keep those in the
    key so deduplication never hides a distinct render.
    """
    parts = manifest.get("parts") or []
    signature = (
        manifest.get("kind"),
        tuple(
            (
                part.get("model"),
                tuple(sorted((part.get("materials") or {}).items())),
                json.dumps(part.get("effect") or part.get("standalonePreview") or {},
                           ensure_ascii=False, sort_keys=True),
            )
            for part in parts
        ),
        manifest.get("defaultPart"),
        json.dumps(manifest.get("animation") or {}, ensure_ascii=False, sort_keys=True),
    )
    return hashlib.sha256(
        json.dumps(signature, ensure_ascii=False, sort_keys=True).encode()
    ).hexdigest()


def build_index(
    db: Path,
    output: Path,
    effects_only: bool,
    data_root_url: str | None = None,
    keep_duplicates: bool = False,
) -> dict:
    models = db / "game-assets/models"
    manifests = models / "manifests"
    if not manifests.is_dir():
        raise SystemExit(f"missing manifests: {manifests}")
    names = find_names(db)
    groups: dict[str, dict] = {}
    source_items = 0
    source_effects = 0
    for path in sorted(manifests.glob("*.json")):
        item = path.stem
        if not item.isdecimal():
            continue
        try:
            manifest = json.loads(path.read_bytes())
        except (OSError, ValueError) as error:
            print(f"skip {path.name}: {error}")
            continue
        parts = manifest.get("parts") or []
        effect = any(part.get("effect") for part in parts)
        if effects_only and not effect:
            continue
        source_items += 1
        source_effects += int(effect)
        digest = f"item:{item}" if keep_duplicates else visual_key(manifest)
        group = groups.get(digest)
        if group is None:
            group = groups[digest] = {
                "id": item,
                "name": names.get(item, item),
                "kind": manifest.get("kind") or "other",
                "effect": effect,
                "animation": bool(manifest.get("animation")) or any(
                    (part.get("effect") or part.get("standalonePreview") or {}).get("animation")
                    for part in parts
                ),
                "parts": len(parts),
                "tryon": supports_tryon(manifest),
                "ids": [],
                "names": [],
            }
        group["ids"].append(item)
        group["names"].append(names.get(item, item))
    items = []
    for group in groups.values():
        group["copies"] = len(group["ids"])
        items.append(group)
    items.sort(key=lambda entry: int(entry["id"]))
    actors = sorted(
        path.stem
        for path in (models / "actions/actors").glob("*.json")
        if path.stem != "chocobo"
    )
    if data_root_url is None:
        try:
            data_root = os.path.relpath(models, LAB).replace(os.sep, "/")
        except ValueError:
            data_root = models.as_uri()
        data_root_url = data_root + "/"
    index = {
        "version": 1,
        "dataRoot": data_root_url,
        "generatedAt": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime()),
        "races": [{"id": race, "label": label} for race, label in RACES],
        "actors": actors,
        "sourceItems": source_items,
        "sourceEffects": source_effects,
        "deduplicated": not keep_duplicates,
        "items": items,
    }
    output.parent.mkdir(parents=True, exist_ok=True)
    tmp = output.with_suffix(".tmp")
    tmp.write_text(json.dumps(index, ensure_ascii=False, separators=(",", ":")) + "\n")
    tmp.replace(output)
    print(
        f"Wrote {output} with {len(items)} model groups / {source_items} items "
        f"({source_effects} with effects) from {models}",
        flush=True,
    )
    return index


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--db", type=Path, default=DEFAULT_DB, help="directory containing exported game-assets/models manifests and objects")
    parser.add_argument("--out", type=Path, default=LAB / "index.json")
    parser.add_argument("--effects-only", action="store_true", help="index only item effects")
    parser.add_argument(
        "--keep-duplicates",
        action="store_true",
        help="do not merge visually identical model/item variants",
    )
    parser.add_argument(
        "--data-root",
        help="URL path written into index.json (relative to the lab page or absolute)",
    )
    args = parser.parse_args()

    db = args.db.resolve()
    build_index(
        db,
        args.out.resolve(),
        args.effects_only,
        args.data_root,
        args.keep_duplicates,
    )
    if not (RENDERER / "pkg/icexiv-viewport.js").is_file():
        raise SystemExit("missing pkg/icexiv-viewport.js: run `just build` first")


if __name__ == "__main__":
    main()
