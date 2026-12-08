"""Print exact DXBC signatures, sampler bindings and matched river passes for the retail fixtures."""
import argparse
from pathlib import Path
import hashlib
import struct
import subprocess

PACKAGES = {
    "bg": "9617282ff8a947ceecd11846a73fc1d5ec7782cf19fe22ec363cc6d3195375be",
    "river": "f63dedda2e8d02f93403ee0ddfb6197c856528a2bea13c190f04eb279b3f3f25",
    "terrain": "9963ae8c63d1668800946b7d372d6cc0159683f832aeefabffacf949d12795b8",
}


def inputs(dxbc):
    count, = struct.unpack_from("<I", dxbc, 28)
    for at, in struct.iter_unpack("<I", dxbc[32:32 + 4 * count]):
        if dxbc[at:at + 4] == b"ISGN":
            start = at + 8
            entries, offset = struct.unpack_from("<II", dxbc, start)
            for i in range(entries):
                name, index, _, _, register, mask, used = struct.unpack_from(
                    "<5I2B", dxbc, start + offset + 24 * i)
                end = dxbc.index(0, start + name)
                yield dxbc[start + name:end], index, register, mask, used
            return
    raise ValueError("missing ISGN")


def inspect(name, blob, compiler):
    assert hashlib.sha256(blob).hexdigest() == PACKAGES[name]
    u32 = lambda at: struct.unpack_from("<I", blob, at)[0]
    u16 = lambda at: struct.unpack_from("<H", blob, at)[0]
    code, names = struct.unpack_from("<II", blob, 16)
    at = 88
    matches = []
    for stage, count in zip(("VS", "PS", "HS", "DS", "GS"),
                            [u32(p) for p in (24, 28, 72, 76, 80)], strict=True):
        for i in range(count):
            offset, size, *tables = struct.unpack_from("<II4H", blob, at)
            at += 20
            bindings = {}
            for group, n in zip(("cb", "s", "u", "t"), tables, strict=True):
                for _ in range(n):
                    _, key, length, _, slot, _ = struct.unpack_from("<II4H", blob, at)
                    bindings[group + str(slot)] = blob[names + key:names + key + length].decode()
                    at += 16
            start = code + offset + (8 if stage == "VS" else 0)
            dxbc = blob[start:code + offset + size]
            if stage == "VS":
                index = 2 if name == "river" else 5
                matches.extend((i, reg, mask, used) for semantic, idx, reg, mask, used in inputs(dxbc)
                               if semantic == b"TEXCOORD" and idx == index)
            selected = ((name == "river" and (stage, i) in {("VS", 1), ("PS", 6)})
                        or (name == "terrain" and stage == "VS" and i == 11))
            if selected:
                print(name, stage, i, "DXBC offset/length", start, len(dxbc), "bindings", bindings)
                if compiler:
                    asm = subprocess.check_output(
                        [compiler, "-x", "dxbc-tpf", "-b", "d3d-asm", "--formatting=+signatures", "-"],
                        input=dxbc)
                    print(asm.decode())
    print(name, "VS index / input register / declared mask / read mask", matches)
    if name != "river":
        return
    at += 8 * u16(36) + u32(32) * u16(38) + 16 * sum(u16(p) for p in (40, 44, 46, 48))
    selected_keys = []
    for count in struct.unpack_from("<3I", blob, 52):
        for _ in range(count):
            key, default = struct.unpack_from("<II", blob, at)
            selected_keys.append(0x26E40878 if key == 0xE041892A else default)
            at += 8
    selected_keys.extend(struct.unpack_from("<2I", blob, at))
    at += 8
    for i in range(u32(64)):
        selector, count = struct.unpack_from("<II", blob, at)
        at += 32
        keys = struct.unpack_from(f"<{len(selected_keys)}I", blob, at)
        at += 4 * len(keys)
        if list(keys) == selected_keys:
            print("river node", i, hex(selector), "pass id / VS / PS",
                  [(hex(u32(p)), u32(p + 4), u32(p + 8)) for p in range(at, at + 24 * count, 24)])
        at += 24 * count


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("directory", type=Path, help="directory containing bg.shpk, river.shpk and terrain.shpk")
    parser.add_argument("--compiler", help="vkd3d-compiler path for full original assembly")
    args = parser.parse_args()
    for package in PACKAGES:
        inspect(package, (args.directory / (package + ".shpk")).read_bytes(), args.compiler)
