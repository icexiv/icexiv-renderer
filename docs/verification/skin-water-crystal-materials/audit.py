"""Inventory retail SM5 resource bindings and disassemble selected material programs."""
import argparse
from collections import Counter
import hashlib
import mmap
from pathlib import Path
import re
import struct
import subprocess
import sys
import zlib

sys.path.insert(0, str(Path(__file__).resolve().parents[3] / "tools"))
from avfx_index import _block, _locations

SAMPLES = {
    "water": {("PS", 2)},
    "river": {("PS", 10)},
    "skin": {("VS", 0), ("PS", 0), ("PS", 14), ("PS", 191)},
    "crystal": {("VS", 5), ("PS", 3)},
}


def game_hash(s):
    return ~zlib.crc32(s.encode()) & 0xFFFFFFFF


def package(index, name, entries):
    key = (game_hash("shader/sm5/shpk") << 32) | game_hash(name + ".shpk")
    for num, rows in entries.items():
        for pos, asset_key in rows.items():
            if asset_key == key:
                with index.with_suffix(f".dat{num}").open("rb") as f, mmap.mmap(f.fileno(), 0, access=mmap.ACCESS_READ) as data:
                    header, kind, size, _, _, blocks = struct.unpack_from("<6I", data, pos)
                    assert kind == 2
                    blob = b"".join(_block(data, pos, header, i) for i in range(blocks))
                    assert len(blob) == size
                    return blob
    raise KeyError(name)


def programs(blob):
    code, names, vs, ps = struct.unpack_from("<4I", blob, 16)
    at = 88
    for stage, count in (("VS", vs), ("PS", ps)):
        for i in range(count):
            offset, size, *tables = struct.unpack_from("<II4H", blob, at)
            at += 20
            bindings = {}
            for prefix, n in zip(("cb", "s", "u", "t"), tables):
                for _ in range(n):
                    _, key, length, _, slot, _ = struct.unpack_from("<II4H", blob, at)
                    bindings[prefix + str(slot)] = blob[names + key:names + key + length].decode()
                    at += 16
            start = code + offset + (8 if stage == "VS" else 0)
            program = blob[start:code + offset + size]
            assert program[:4] == b"DXBC"
            yield stage, i, start, program, bindings


def decal_samples(program, bindings, compiler):
    texture = next((slot for slot, name in bindings.items()
                    if slot.startswith("t") and name == "g_SamplerDecal"), None)
    if texture is None:
        return []
    assembly = subprocess.check_output([compiler, "-x", "dxbc-tpf", "-b", "d3d-asm"], input=program).decode()
    # The resource swizzle and the destination write mask together select the read channels.
    operands = re.compile(r"^sample[^ ]* r\d+\.([xyzw]+), ([^,]+), " + texture + r"\.([xyzw]+),", re.M)
    reads = []
    for write_mask, uv, swizzle in operands.findall(assembly):
        channels = "".join(swizzle["xyzw".index(component)] for component in write_mask)
        reads.append((channels, "input UV" if uv.startswith("v") else "computed UV"))
    if not reads:
        raise ValueError(f"unrecognized decal sample for {texture}")
    return reads


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("game", type=Path)
    parser.add_argument("output", type=Path)
    parser.add_argument("--compiler", default="vkd3d-compiler")
    args = parser.parse_args()
    index = args.game / "sqpack/ffxiv/050000.win32.index"
    entries = _locations(index, Counter())
    args.output.mkdir(parents=True, exist_ok=True)
    for name, selected in SAMPLES.items():
        blob = package(index, name, entries)
        counts = Counter()
        decal_reads = Counter()
        print(name, hashlib.sha256(blob).hexdigest())
        for stage, i, offset, program, bindings in programs(blob):
            if stage == "PS":
                counts["PS"] += 1
                counts.update(set(bindings.values()))
                if name == "skin":
                    decal_reads.update(decal_samples(program, bindings, args.compiler))
            if (stage, i) in selected:
                path = args.output / f"{name}-{stage}{i}.asm"
                subprocess.run([args.compiler, "-x", "dxbc-tpf", "-b", "d3d-asm",
                                "--formatting=+signatures", "-o", str(path), "-"], input=program, check=True)
                print(f"  {stage}{i} offset {offset} bytes {len(program)}", bindings)
        if decal_reads:
            print("  decal channels and coordinate sources", dict(decal_reads))
        print("  PS", counts["PS"], {k: n for k, n in sorted(counts.items())
              if any(x in k for x in ("Caustics", "Wrinkle", "Decal", "EnvMap"))})


if __name__ == "__main__":
    main()
