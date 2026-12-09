"""Profile authored AVFX combinations by definition, independent of host admission."""
from collections import Counter
from contextlib import ExitStack
from pathlib import Path
import argparse
import json
import struct
import sys

sys.path.insert(0, str(Path(__file__).resolve().parents[3] / "tools"))
from avfx_index import iter_avfx


def blocks(data):
    offset = 0
    while offset + 8 <= len(data):
        tag, size = struct.unpack_from("<4sI", data, offset)
        offset += 8
        yield tag[::-1].strip(b"\0").decode("ascii"), data[offset:offset + size]
        offset += (size + 3) & ~3


def number(fields, key, default=0):
    return int.from_bytes(fields[key], "little", signed=True) if key in fields else default


def survey(rows, probe=None, shards=(), groups=None):
    counts = Counter()
    samples = {}
    for archive, key, dat, offset, raw in rows:
        counts["documents"] += 1
        roots = list(blocks(raw[8:]))
        particles = [dict(blocks(b)) for t, b in roots if t == "Ptcl"]
        cohorts = set()
        selected = False
        def record(label, index):
            nonlocal selected
            selected |= label not in samples or label.startswith(("ModelSkin", "Point named bone", "collision preadvance", "PrLk end"))
            cohorts.add(label.split(" Data")[0].split(" connection")[0])
            counts[label] += 1
            samples.setdefault(label, [archive, dat, offset, f"{key:016x}", index])
        for i, p in enumerate(particles):
            kind = number(p, "PrVT", -1)
            if number(p, "Coll", -1) in (0, 1, 2):
                cohorts.add("collision")
            if kind in (0, 9):
                record(f"particle {kind}", i)
            if kind == 14 and number(dict(blocks(p.get("Data", b""))), "FrsT") & 3 == 3:
                record(f"ModelSkin FrsT=3 RBDT={number(p, 'RBDT')}", i)
        for i, b in enumerate(b for t, b in roots if t == "Bind"):
            fields = dict(blocks(b))
            kind = number(fields, "BnVr")
            data = dict(blocks(fields.get("Data", b"")))
            props = [dict(blocks(fields[t])) for t in ("PrpS", "PrpG") if t in fields]
            if kind == 0:
                cohorts.add("Point")
                for p in props:
                    name = p.get("Name", b"").split(b"\0")[0]
                    if number(p, "BPTP") == 3 and number(p, "BPID", -1) & 255 == 0 and name not in (b"", b"null"):
                        record(f"Point named bone {name.decode()}", i)
            if kind in (1, 4):
                record(f"linear {kind} Data {','.join(sorted(data))}", i)
            if kind == 3:
                connections = [dict(blocks(p.get("Pos", b""))) for p in props]
                modes = [(number(p,'ACT'),number(p,'ACTR')) for p in connections]
                main = dict(blocks(data.get("Dst", b"")))
                rand = dict(blocks(data.get("DstR", b"")))
                record(f"Camera connection {modes} Dst keys={number(main, 'KeyC')} DstR keys={number(rand, 'KeyC')} RanT={number(rand, 'RanT')}", i)
        for i, b in enumerate(b for t, b in roots if t == "Efct"):
            kind = number(dict(blocks(b)), "EfVT")
            if kind in (1, 6, 9):
                record(f"effector {kind}", i)
        for i, b in enumerate(b for t, b in roots if t == "Emit"):
            for t, item in blocks(b):
                if t not in ("ItPr", "ItEm"):
                    continue
                fields = dict(blocks(item))
                if not number(fields, "bEnb", 1):
                    continue
                if number(fields, "PrLk", -1) >= 0:
                    cohorts.add("PrLk")
                if number(fields, "PrLk", -1) >= 0 and number(fields, "CrTm") == 2:
                    record("PrLk end", i)
                target = number(fields, "TgtB", -1)
                if t == "ItPr" and 0 <= target < len(particles) and number(particles[target], "Coll", -1) in (0,1,2) and number(fields,"StFr") > 0 and number(fields,"bStN"):
                    record("collision preadvance", i)
        if shards:
            shard = shards[(counts["documents"] - 1) % len(shards)]
            shard.write(struct.pack("<QI", key, len(raw)))
            shard.write(raw)
            print(key, ",".join(sorted(cohorts)), sep="\t", file=groups)
        if selected and probe is not None:
            probe.write(struct.pack("<QI", key, len(raw)))
            probe.write(raw)
    return {"counts": counts, "first_examples": samples}


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("game", type=Path)
    parser.add_argument("--probe-records", type=argparse.FileType("wb"))
    parser.add_argument("--audit-dir", type=Path, help="write eight record streams and document cohorts")
    args = parser.parse_args()
    with ExitStack() as handles:
        shards, groups = [], None
        if args.audit_dir:
            args.audit_dir.mkdir(parents=True, exist_ok=True)
            shards = [handles.enter_context((args.audit_dir / f"records-{i}").open("wb")) for i in range(8)]
            groups = handles.enter_context((args.audit_dir / "cohorts.tsv").open("w"))
        print(json.dumps(survey(iter_avfx(args.game / "sqpack"), args.probe_records, shards, groups), indent=2, sort_keys=True))
