"""Build and query a local SQLite inventory of AVFX resources and playback evidence."""
import argparse
from collections import Counter
import hashlib
import json
import os
from pathlib import Path
import sqlite3
import struct
import subprocess
import sys
import tempfile
import zlib

from avfx_index import iter_avfx

ROOT = Path(__file__).resolve().parents[1]
DEFAULT_DB = ROOT / "target" / "avfx-audit.sqlite"
FAMILIES = {
    "emitter": "emitter_types",
    "particle": "particle_types",
    "binder": "binder_types",
    "effector": "effector_types",
}
SCHEMA = """
CREATE TABLE metadata (key TEXT PRIMARY KEY, value TEXT NOT NULL);
CREATE TABLE asset (
    id INTEGER PRIMARY KEY, pack TEXT NOT NULL, path_hash TEXT NOT NULL, dat INTEGER NOT NULL,
    offset INTEGER NOT NULL, sha256 TEXT NOT NULL, ticks INTEGER NOT NULL, quads INTEGER NOT NULL,
    meshes INTEGER NOT NULL, nonfinite_packets INTEGER NOT NULL, first_fallback TEXT,
    parse_error TEXT, data_view_error TEXT, audit_error TEXT, definitions TEXT NOT NULL, UNIQUE(pack,dat,offset)
);
CREATE INDEX asset_path ON asset(path_hash);
CREATE TABLE observation (
    asset_id INTEGER NOT NULL REFERENCES asset(id), layer TEXT NOT NULL,
    detail TEXT NOT NULL, n INTEGER NOT NULL, PRIMARY KEY(asset_id,layer,detail)
) WITHOUT ROWID;
CREATE INDEX observed_detail ON observation(layer,detail,asset_id);
"""


def source_metadata():
    sources = [ROOT / "Cargo.lock", ROOT / "crates/avfx/Cargo.toml", Path(__file__).resolve(),
               ROOT / "tools/avfx_index.py", ROOT / "crates/avfx/examples/audit_avfx.rs"]
    sources.extend(sorted((ROOT / "crates/avfx/src").rglob("*.rs")))
    digest = hashlib.sha256()
    for p in sources:
        digest.update(p.relative_to(ROOT).as_posix().encode() + b"\0")
        digest.update(hashlib.sha256(p.read_bytes()).digest())
    revision = subprocess.run(["git", "-C", str(ROOT), "rev-parse", "HEAD"],
                              capture_output=True, text=True, check=True).stdout.strip()
    return {"renderer_revision": revision, "audit_source_sha256": digest.hexdigest(),
            "profile": "fixed-host-30hz-1s", "samples_requested": 31}


def build_probe():
    command = ["cargo", "build", "--locked", "--release", "-p", "icexiv-avfx",
               "--example", "audit_avfx", "--message-format=json-render-diagnostics"]
    output = subprocess.check_output(command, cwd=ROOT, text=True)
    for line in reversed(output.splitlines()):
        message = json.loads(line)
        if message.get("target", {}).get("name") == "audit_avfx" and message.get("executable"):
            return message["executable"]
    raise RuntimeError("cargo did not report the audit_avfx executable")


def record(db, row_id, location, raw, result):
    if result["id"] != row_id:
        raise ValueError(f"expected AVFX record {row_id}, received {result['id']}")
    index, key, dat, offset = location
    db.execute("INSERT INTO asset VALUES (?,?,?,?,?,?,?,?,?,?,?,?,?,?,?)",
               (row_id, index, f"{key:016x}", dat, offset, hashlib.sha256(raw).hexdigest(),
                result["ticks_completed"], result["quads"], result["meshes"],
                result["nonfinite_packets"], result["first_fallback"], result["parse_error"],
                result["data_view_error"], result["audit_error"],
                json.dumps({k: result[v] for k, v in FAMILIES.items()}, separators=(",", ":"))))
    observations = {family: Counter(map(str, result[field])) for family, field in FAMILIES.items()}
    observations["renderer_warning"] = Counter(result["warnings"])
    observations["unknown_root"] = result["unknown_root_blocks"]
    observations["data_view_gap"] = Counter(result["data_view_gaps"])
    db.executemany("INSERT INTO observation VALUES (?,?,?,?)",
                   ((row_id, layer, detail, count) for layer, values in observations.items()
                    for detail, count in values.items()))


def scan(args):
    sqpack = args.sqpack.resolve()
    if not sqpack.is_dir() or not any(sqpack.glob("*/*.win32.index")):
        raise ValueError(f"no Win32 SqPack index files in {sqpack}")
    dest = args.db.resolve()
    dest.parent.mkdir(parents=True, exist_ok=True)
    meta = source_metadata()
    binary = build_probe()
    binary_digest = hashlib.sha256(Path(binary).read_bytes()).hexdigest()
    stats = {}
    # Publish only a complete scan. An interrupted rescan leaves the old inventory usable.
    with tempfile.TemporaryDirectory(prefix=".avfx-audit-", dir=dest.parent) as tmp:
        pending = Path(tmp) / "inventory.sqlite"
        db = sqlite3.connect(pending)
        try:
            db.executescript(SCHEMA)
            with subprocess.Popen([binary], stdin=subprocess.PIPE, stdout=subprocess.PIPE) as probe:
                try:
                    for row_id, (index, key, dat, offset, raw) in enumerate(iter_avfx(sqpack, stats)):
                        probe.stdin.write(struct.pack("<QI", row_id, len(raw)))
                        probe.stdin.write(raw)
                        probe.stdin.flush()
                        line = probe.stdout.readline()
                        if not line:
                            raise RuntimeError(f"probe stopped at {index} {key:016x}")
                        record(db, row_id, (index, key, dat, offset), raw, json.loads(line))
                    probe.stdin.close()
                    if probe.wait() != 0:
                        raise RuntimeError(f"probe exited with status {probe.returncode}")
                finally:
                    if probe.poll() is None:
                        probe.kill()
            if source_metadata() != meta:
                raise RuntimeError("audit sources changed during the scan; rescan to publish a consistent inventory")
            meta["probe_binary_sha256"] = binary_digest
            db.executemany("INSERT INTO metadata VALUES (?,?)",
                           ((name, json.dumps(value, ensure_ascii=False))
                            for name, value in (stats | meta).items()))
            db.commit()
        finally:
            db.close()
        os.replace(pending, dest)
    print(dest)


def logical_key(path):
    path = path.strip().replace("\\", "/").lower()
    if "/" not in path:
        if path.startswith("0x"):
            path = path[2:]
        if len(path) != 16 or any(c not in "0123456789abcdef" for c in path):
            raise ValueError("supply a 16-digit SqPack path hash or a logical AVFX path")
        return path
    directory, name = path.rsplit("/", 1)
    return "".join(f"{(~zlib.crc32(part.encode())) & 0xffffffff:08x}" for part in (directory, name))


def lookup(db, args):
    matches = []
    for row in db.execute("SELECT * FROM asset WHERE path_hash=? ORDER BY pack,dat,offset",
                          (logical_key(args.resource),)):
        item = dict(row)
        item["definitions"] = json.loads(item["definitions"])
        item["observations"] = {}
        for layer, detail, n in db.execute(
                "SELECT layer,detail,n FROM observation WHERE asset_id=? ORDER BY layer,detail", (row["id"],)):
            item["observations"].setdefault(layer, {})[detail] = n
        matches.append(item)
    return matches


def report(db, args):
    if args.command == "lookup":
        return lookup(db, args)
    if args.command == "summary":
        info = {k: json.loads(v) for k, v in db.execute("SELECT key,value FROM metadata")}
        counts = db.execute("""SELECT count(*) AS assets,
            count(*) FILTER (WHERE parse_error IS NULL) AS renderer_parsed,
            count(*) FILTER (WHERE data_view_error IS NOT NULL) AS data_view_errors,
            count(*) FILTER (WHERE audit_error IS NOT NULL) AS audit_errors,
            count(*) FILTER (WHERE first_fallback IS NOT NULL) AS playback_fallbacks,
            count(*) FILTER (WHERE ticks=31 AND first_fallback IS NULL AND parse_error IS NULL AND audit_error IS NULL) AS completed,
            count(*) FILTER (WHERE ticks=31 AND quads+meshes>0 AND first_fallback IS NULL AND parse_error IS NULL AND audit_error IS NULL) AS completed_with_geometry,
            count(*) FILTER (WHERE nonfinite_packets>0) AS assets_with_nonfinite_packets FROM asset""").fetchone()
        layers = db.execute("SELECT layer,count(DISTINCT asset_id) AS assets,count(DISTINCT detail) AS distinct_values "
                            "FROM observation GROUP BY layer ORDER BY layer")
        return {"metadata": info, "counts": dict(counts), "observations": [dict(r) for r in layers]}
    if args.layer in ("fallback", "parse_error", "data_view_error", "audit_error"):
        column = "first_fallback" if args.layer == "fallback" else args.layer
        source = f"(SELECT id AS asset_id,{column} AS detail FROM asset WHERE {column} IS NOT NULL)"
        params = []
    else:
        source = "(SELECT asset_id,detail FROM observation WHERE layer=?)"
        params = [args.layer]
    if args.contains is not None:
        condition = "WHERE instr(lower(detail),lower(?))>0"
        params.append(args.contains)
    else:
        condition = ""
    if args.files:
        query = (f"SELECT DISTINCT a.pack,a.path_hash,a.dat,a.offset FROM {source} s "
                 f"JOIN asset a ON a.id=s.asset_id {condition} ORDER BY a.pack,a.dat,a.offset")
    else:
        query = (f"SELECT detail,count(DISTINCT asset_id) AS files FROM {source} {condition} "
                 "GROUP BY detail ORDER BY files DESC,detail")
    if args.limit is not None:
        query += " LIMIT ?"
        params.append(args.limit)
    return [dict(row) for row in db.execute(query, params)]


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--db", type=Path, default=DEFAULT_DB)
    commands = parser.add_subparsers(dest="command", required=True)
    generate = commands.add_parser("scan", help="scan a game/sqpack directory and replace the inventory on success")
    generate.add_argument("sqpack", type=Path)
    commands.add_parser("summary")
    lookup_cmd = commands.add_parser("lookup", help="find all physical records with this logical-path hash")
    lookup_cmd.add_argument("resource")
    find = commands.add_parser("find", help="list observed values or the files containing them")
    find.add_argument("layer", choices=[*FAMILIES, "fallback", "parse_error", "data_view_error",
                                       "renderer_warning", "data_view_gap", "unknown_root", "audit_error"])
    find.add_argument("--contains")
    find.add_argument("--files", action="store_true")
    find.add_argument("--limit", type=int)
    args = parser.parse_args()
    if getattr(args, "limit", None) is not None and args.limit < 0:
        parser.error("--limit must be nonnegative")
    if args.command == "scan":
        scan(args)
        return
    db = sqlite3.connect(args.db.resolve().as_uri() + "?mode=ro", uri=True)
    try:
        db.row_factory = sqlite3.Row
        print(json.dumps(report(db, args), ensure_ascii=False, indent=2))
    finally:
        db.close()


if __name__ == "__main__":
    try:
        main()
    except (OSError, ValueError, RuntimeError, sqlite3.Error, subprocess.SubprocessError) as error:
        sys.exit(str(error))
