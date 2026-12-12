"""Check the retail wave bindings and material defaults, then print VS14/18."""
import argparse
import hashlib
from pathlib import Path
import struct
import subprocess


def inspect(blob, compiler):
    digest = hashlib.sha256(blob).hexdigest()
    if digest != "c70944a1a30d15c05e7ca63eb759399bf1634cc9cb924043102a76d33fa4b98b":
        raise ValueError(f"Unexpected bgprop.shpk SHA-256 {digest}")
    code, names = struct.unpack_from("<II", blob, 16)
    vertex, pixel = struct.unpack_from("<II", blob, 24)
    params, = struct.unpack_from("<H", blob, 36)
    cursor = 88
    waves = []
    programs = {}
    for i in range(vertex + pixel):
        offset, length, *counts = struct.unpack_from("<II4H", blob, cursor)
        cursor += 20
        bindings = {}
        for prefix, count in zip(("cb", "s", "u", "t"), counts):
            for _ in range(count):
                _, name, size, _, slot, _ = struct.unpack_from("<II4H", blob, cursor)
                cursor += 16
                bindings[prefix + str(slot)] = blob[names + name:names + name + size].decode()
        if i < vertex and bindings.get("t0") == "g_SamplerDynamicWave":
            waves.append(i)
            if i in (14, 18):
                start = code + offset + 8
                programs[i] = blob[start:code + offset + length]
                print(f"VS{i} {start=} bytes={len(programs[i])}", bindings)
    print("VS using DynamicWave", waves)
    defaults = {}
    for i in range(params):
        key, offset, size = struct.unpack_from("<IHH", blob, cursor + 8 * i)
        if offset in (340, 344) and size == 4:
            value, = struct.unpack_from("<f", blob, cursor + 8 * params + offset)
            defaults[offset] = (key, value)
            print(f"cb0 +{offset} {key:08x} {value}")
    assert defaults == {340: (0xD67F62C8, 1.0), 344: (0x12F6AB51, 3.0)}
    for i in (14, 18):
        assembly = subprocess.check_output(
            [compiler, "-x", "dxbc-tpf", "-b", "d3d-asm", "--formatting=+signatures", "-"],
            input=programs[i],
        ).decode()
        for token in ("COLOR1", "sample_l", "cb0[21].y", "cb0[21].z", "sincos"):
            assert token in assembly, (i, token)
        print(assembly)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("shpk", type=Path)
    parser.add_argument("--compiler", default="vkd3d-compiler")
    args = parser.parse_args()
    inspect(args.shpk.read_bytes(), args.compiler)
