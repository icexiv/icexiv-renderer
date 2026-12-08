"""Census of declarations, independent of renderer dispatch and playback."""

import argparse
import json
import mmap
import struct
import sys
import zlib
from collections import Counter
from pathlib import Path

from files import publish

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from avfx_index import _block, _locations
from material import declarations as mtrl_declarations
from mesh import packed_mesh
from shader import declarations as shpk_declarations


def blocks(buf):
    pos = 0
    while pos < len(buf):
        tag, size = struct.unpack_from("<4sI", buf, pos)
        end = pos + 8 + size
        if ((end + 3) & ~3) > len(buf):
            raise ValueError("AVFX block size")
        yield tag[::-1].strip(b"\0").decode("ascii"), buf[pos + 8 : end]
        pos = (end + 3) & ~3


def avfx_keys(buf):
    ((tag, root),) = blocks(buf)
    if tag != "AVFX":
        raise ValueError(tag)
    types = {"Emit": "EVT", "Ptcl": "PrVT", "Bind": "BnVr", "Efct": "EfVT"}
    for group, node in blocks(root):
        yield "root", group
        if group not in (*types, "Schd", "TmLn"):
            continue
        found = False
        for key, value in blocks(node):
            yield "field." + group, key
            if key in {"RMT", "RBDT", "DOTy", "RoOT", "CCOT"} and len(value) == 4:
                yield "selector." + group + "." + key, str(int.from_bytes(value, "little", signed=True))
            if group == "Emit" and key in ("ItEm", "ItPr"):
                for subkey, payload in blocks(value):
                    yield "field.Emit." + key, subkey
                    if subkey == "PICd" and len(payload) == 4:
                        yield (
                            "selector.Emit." + key + ".PICd",
                            str(int.from_bytes(payload, "little", signed=True)),
                        )
            if key == types.get(group):
                if found:
                    raise ValueError("duplicate discriminator")
                found = True
                yield "type." + group, str(int.from_bytes(value, "little"))
        if group in types and not found:
            yield "type." + group, "absent"


def tmb_keys(buf):
    pos = 0
    while pos < len(buf):
        tag, size, count = struct.unpack_from("<4sII", buf, pos)
        end = pos + size
        if tag != b"TMLB" or size < 12 or end > len(buf):
            raise ValueError("TMLB envelope")
        at = pos + 12
        for _ in range(count):
            key, length = struct.unpack_from("<4sI", buf, at)
            if length < 8 or at + length > end:
                raise ValueError("TMLB entry")
            yield "opcode", key.decode("ascii")
            at += length
        pos = (end + 3) & ~3


def census(folder):
    counts = Counter()
    first = {}
    stats = Counter()
    failures = {}
    indexes = sorted(folder.rglob("*.win32.index"))
    if not indexes:
        raise ValueError("no SqPack indexes")
    for path in indexes:
        for dat, locations in sorted(_locations(path, stats).items()):
            with (
                path.with_suffix(f".dat{dat}").open("rb") as handle,
                mmap.mmap(handle.fileno(), 0, access=mmap.ACCESS_READ) as data,
            ):
                for offset, key in sorted(locations.items()):
                    stats["locations"] += 1
                    header, kind, size, _, _, n = struct.unpack_from("<6I", data, offset)
                    stats[f"entryKind.{kind}"] += 1
                    witness = f"{path.relative_to(folder)}:{key:016x}:dat{dat}@{offset}"
                    if kind in (3, 4):
                        try:
                            if kind == 3:
                                identifiers = packed_mesh(data, offset, header)
                            else:
                                (prefix_size,) = struct.unpack_from("<I", data, offset + 24)
                                if prefix_size < 80 or prefix_size > size:
                                    raise ValueError("type-4 TEX prefix size")
                                attrs, fmt = struct.unpack_from("<II", data, offset + header)
                                identifiers = {
                                    f"tex-format/{fmt:#010x}",
                                    f"tex-layout/{attrs & 0x13C00000:#010x}",
                                }
                        except (ValueError, struct.error, zlib.error) as error:
                            failures[witness] = str(error)
                            identifiers = {f"unparsed.type{kind}/{error}"}
                        for ident in identifiers:
                            counts[ident] += 1
                            first.setdefault(ident, witness)
                        continue
                    if kind != 2 or size < 4:
                        continue
                    prefix = b""
                    for i in range(n):
                        prefix += _block(data, offset, header, i, 4 - len(prefix))
                        if len(prefix) == 4:
                            break
                    is_mtrl = prefix == struct.pack("<I", 0x01030000)
                    if prefix not in (b"XFVA", b"TMLB", b"ShPk") and not is_mtrl:
                        continue
                    raw = b"".join(_block(data, offset, header, i) for i in range(n))
                    if len(raw) != size:
                        raise ValueError("resource length")
                    format_name = "MTRL-candidate" if is_mtrl else prefix.decode()
                    stats[format_name] += 1
                    keys = avfx_keys if prefix == b"XFVA" else tmb_keys
                    try:
                        if is_mtrl:
                            observed = {tuple(k.split("/", 1)) for k in mtrl_declarations(raw)}
                        elif prefix == b"ShPk":
                            observed, program_counts = shpk_declarations(raw)
                            stats.update(program_counts)
                        else:
                            observed = set(keys(memoryview(raw)))
                    except (ValueError, struct.error) as error:
                        failures[witness] = str(error)
                        observed = {("unparsed." + format_name, str(error))}
                    for family, value in observed:
                        ident = family + "/" + value
                        counts[ident] += 1
                        first.setdefault(ident, witness)
    return {
        "version": (folder.parent / "ffxivgame.ver").read_text().strip(),
        "indexes": len(indexes),
        "stats": stats,
        "failures": failures,
        "declarations": {k: [v, first[k]] for k, v in sorted(counts.items())},
    }


if __name__ == "__main__":
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("sqpack", type=Path)
    p.add_argument("output", type=Path)
    a = p.parse_args()
    publish(a.output, json.dumps(census(a.sqpack), ensure_ascii=False, sort_keys=True, indent=2) + "\n")
