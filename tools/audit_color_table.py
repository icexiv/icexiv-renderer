"""Read-only SqPack material census and SHPK pixel shader resource audit."""
import argparse
from collections import Counter, defaultdict
import mmap
from pathlib import Path
import struct
import subprocess
import zlib

from scan_ambient import block, indexed_locations, word


def payloads(game, packages):
    for pack in sorted((game / "sqpack").glob("*/*.index2")):
        entries = defaultdict(list)
        for packed, crc in indexed_locations(pack).items():
            entries[(packed >> 1) & 7].append(((packed & ~15) * 8, crc))
        for dat, items in entries.items():
            with pack.with_suffix(f".dat{dat}").open("rb") as handle, mmap.mmap(
                handle.fileno(), 0, access=mmap.ACCESS_READ
            ) as data:
                for at, crc in sorted(items):
                    header, kind, size = struct.unpack_from("<III", data, at)
                    if kind != 2 or size < 16:
                        continue
                    start = at + header
                    tag = block(data, start + word(data, at + 24), True)
                    if tag != b"\x00\x00\x03\x01" and crc not in packages:
                        continue
                    body = b"".join(
                        block(data, start + word(data, at + 24 + 8 * i))
                        for i in range(word(data, at + 20))
                    )
                    if len(body) != size:
                        raise ValueError(f"short resource {pack}:{at}")
                    yield crc, body


def audit_shader(data, name, compiler, output):
    # Win32 DX11 SHPK 0x0e01, 20-byte shader records, 16-byte parameter records.
    assert word(data, 4) == 0x0E01
    blobs, strings, vs, ps = struct.unpack_from("<4I", data, 16)
    pos = 88
    counts = Counter()
    for shader in range(-vs, ps):
        offset, length, cb, samplers, uav, textures = struct.unpack_from("<II4H", data, pos)
        pos += 20
        resources = pos + 16 * cb
        pos += 16 * (cb + samplers + uav + textures)
        if shader < 0:
            continue
        start = blobs + offset
        asm = subprocess.run(
            [compiler, "-x", "dxbc-tpf", "-b", "d3d-asm"],
            input=data[start:start + length], stdout=subprocess.PIPE, check=True,
        ).stdout.decode()
        counts[asm.count("dcl_resource_texture"), asm.count("dcl_sampler ")] += 1
        if shader in (1, 8):
            bindings = []
            for entry in range(resources, pos, 16):
                key, size, slot = struct.unpack_from("<IHxxH", data, entry + 4)
                label = data[strings + key:strings + key + size].decode()
                prefix = "s" if entry < resources + samplers * 16 else "t"
                bindings.append(f"{prefix}{slot}={label}")
            print(name, shader, *bindings)
            if output:
                (output / f"{name}-{shader}.asm").write_text(asm)
    print(name, ps, "PS, peaks", max(t for t, _ in counts), max(s for _, s in counts))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("game", type=Path)
    parser.add_argument("--compiler", default="vkd3d-compiler")
    parser.add_argument("--output", type=Path)
    args = parser.parse_args()
    if args.output:
        args.output.mkdir(parents=True, exist_ok=True)
    packages = {
        zlib.crc32(f"shader/sm5/shpk/{name}.shpk".encode()) ^ 0xFFFFFFFF: name
        for name in ("character", "characterlegacy")
    }
    states, sizes = Counter(), Counter()
    for crc, data in payloads(args.game, packages):
        if crc in packages:
            audit_shader(data, packages[crc], args.compiler, args.output)
            continue
        if b".shpk" not in data:
            continue
        dataset, strings = struct.unpack_from("<HH", data, 6)
        pos = 16 + 4 * sum(data[12:15]) + strings + data[15] + dataset
        keys, constants, samplers = struct.unpack_from("<3H", data, pos + 2)
        sizes[dataset] += 1
        for i in range(samplers):
            states[word(data, pos + 16 + 8 * (keys + constants) + 12 * i)] += 1
    print("MTRL", sum(sizes.values()), sizes)
    print("samplers", sum(states.values()), [(hex(k), n) for k, n in states.most_common()])


if __name__ == "__main__":
    main()
