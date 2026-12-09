"""Inventory standalone TMLB envelopes in all Win32 SqPack primary indexes."""
from collections import Counter
import hashlib
import json
import mmap
from pathlib import Path
import struct
import sys

sys.path.insert(0, str(Path(__file__).resolve().parents[3] / "tools"))
from avfx_index import _block, _locations

TAGS = "C018 C021 C056 C057 C058 C059 C083 C084 C104 C178 C194 C215".split()


def record_curves(raw, entries, stats):
    by_id = {struct.unpack_from("<H", payload)[0]: (pos, payload)
             for tag, pos, payload in entries if tag == "TMFC"}
    for tag, _, payload in entries:
        if tag not in stats:
            continue
        stat = stats[tag]
        stat["records"] += 1
        curve_id, = struct.unpack_from("<I", payload, 12)
        if curve_id not in by_id:
            stat["missing"] += 1
            continue
        pos, curve = by_id[curve_id]
        relative, channels = struct.unpack_from("<II", curve, 4)
        stat["channels"][channels] += 1
        if channels != 1:
            continue
        header = pos + 8 + relative + 4
        offset, count = struct.unpack_from("<II", raw, header + 8)
        keys = [struct.unpack_from("<I5f", raw, header + offset + i * 24) for i in range(count)]
        stat["modes"].update(k[0] for k in keys)
        stat["endpoints"][f"{keys[0][3]:g} to {keys[-1][3]:g}"] += 1


def scan(root):
    counts = Counter()
    all_tags = set()
    commands = {}
    for tag in TAGS:
        commands[tag] = dict(files=0, records=0, payload_sizes=set(),
                             fields={}, companions=Counter(), sample=None)
    curves = {tag: dict(records=0, missing=0, channels=Counter(), modes=Counter(),
                        endpoints=Counter()) for tag in ("C117", "C177", "C178")}
    extended = []
    for index in sorted(root.rglob("*.win32.index")):
        counts["indexes"] += 1
        for number, offsets in _locations(index, counts).items():
            with index.with_suffix(f".dat{number}").open("rb") as handle, mmap.mmap(
                handle.fileno(), 0, access=mmap.ACCESS_READ
            ) as data:
                for offset, key in sorted(offsets.items()):
                    header, kind, size, _, _, blocks = struct.unpack_from("<6I", data, offset)
                    if kind != 2 or size < 4:
                        continue
                    if _block(data, offset, header, 0, 4) != b"TMLB":
                        continue
                    raw = b"".join(_block(data, offset, header, i) for i in range(blocks))
                    magic, declared, n = struct.unpack_from("<4sII", raw)
                    if declared != len(raw) or size != declared:
                        raise ValueError((index, offset, magic, declared, size))
                    counts["standalone_tmlb"] += 1
                    wide = raw[12:16] != b"TMDH" and raw[32:36] == b"TMDH"
                    counts["extended_envelopes" if wide else "standard_envelopes"] += 1
                    pos = 32 if wide else 12
                    tags = set()
                    rows = []
                    entries = []
                    for _ in range(n):
                        tag, length = struct.unpack_from("<4sI", raw, pos)
                        if length < 8 or pos + length > size:
                            raise ValueError((index, offset, pos, length))
                        tag = tag.decode("ascii")
                        tags.add(tag)
                        if tag in curves or tag == "TMFC":
                            entries.append((tag, pos, raw[pos+8:pos+length]))
                        if tag in commands:
                            rows.append((tag, raw[pos+8:pos+length]))
                        pos += length
                    all_tags.update(tags)
                    counts["with_tmtr"] += int("TMTR" in tags)
                    tags = {tag for tag in tags if tag.startswith("C")}
                    if wide:
                        extended.append(dict(key=f"{key:016x}", index=str(index.relative_to(root)),
                                             tags=sorted(tags), payloads=[(t,p.hex()) for t,p in rows]))
                        continue
                    record_curves(raw, entries, curves)
                    for tag in tags.intersection(TAGS):
                        commands[tag]["files"] += 1
                        commands[tag]["companions"].update(tags - {tag})
                    for tag, payload in rows:
                        row = commands[tag]
                        row["records"] += 1
                        row["payload_sizes"].add(len(payload))
                        for at in range(4,len(payload),4):
                            value, = struct.unpack_from("<I", payload, at)
                            row["fields"].setdefault(str(at), set()).add(value)
                        if row["sample"] is None:
                            row["sample"] = dict(index=str(index.relative_to(root)), dat=number,
                                                 offset=offset, key=f"{key:016x}", payload=payload.hex(),
                                                 sha256=hashlib.sha256(raw).hexdigest())
    counts["distinct_tags"] = len(all_tags)
    return dict(version=(root.parent/"ffxivgame.ver").read_text().strip(),
                counts=counts, extended=extended, commands=commands, curves=curves)


if __name__ == "__main__":
    print(json.dumps(scan(Path(sys.argv[1])), default=sorted, indent=2, sort_keys=True))
