"""SHPK metadata census using the layouts in the locked icexiv-data/src/shpk.rs."""

import argparse
import struct
import subprocess
from pathlib import Path


def declarations(raw):
    version, platform, length, code, names = struct.unpack_from("<I4sIII", raw, 4)
    if length != len(raw):
        raise ValueError("SHPK declared size")
    keys = {("shpk-version", f"{version:#06x}.{platform.decode('ascii')}")}
    if version not in (0x0D01, 0x0E01) or platform != b"DX11":
        return keys, {}
    at = 88 if version == 0x0E01 else 84
    if not at <= code <= names <= length:
        raise ValueError("SHPK region bounds")
    stats = {}

    def take(size):
        nonlocal at
        start = at
        at += size
        if at > code:
            raise ValueError("SHPK metadata extent")
        return start

    stages = ("Vertex", "Pixel", "Hull", "Domain", "Geometry")
    programs = (*struct.unpack_from("<2I", raw, 24), *struct.unpack_from("<3I", raw, 72))
    for stage, count in zip(stages, programs, strict=True):
        stats["shpk.program." + stage] = count
        if count:
            keys.add(("shpk-stage", stage))
        for _ in range(count):
            entry = take(20)
            offset, size, *tables = struct.unpack_from("<2I4H", raw, entry)
            if offset + size > names - code:
                raise ValueError("SHPK program extent")
            take(16 * sum(tables))
    material_size, parameters, defaults = struct.unpack_from("<IHH", raw, 32)
    for _ in range(parameters):
        ident, offset, size = struct.unpack_from("<IHH", raw, take(8))
        if offset + size > material_size:
            raise ValueError("SHPK parameter extent")
        keys.add(("shpk-parameter", f"{ident:#010x}"))
    if defaults not in (0, 1):
        raise ValueError("SHPK default flag")
    take(material_size * defaults)
    for kind, field in (("Constant", 40), ("Sampler", 44), ("Texture", 46), ("UnorderedAccess", 48)):
        for _ in range(struct.unpack_from("<H", raw, field)[0]):
            ident, offset, size = struct.unpack_from("<IIH", raw, take(16))
            start = names + offset
            end = start + size
            if end >= length or raw[end] or b"\0" in raw[start:end]:
                raise ValueError("SHPK resource name")
            keys.add(("shpk-resource." + kind, f"{ident:#010x} {raw[start:end].decode()}"))
    groups = []
    for group, count in zip(
        ("System", "Scene", "Material"), struct.unpack_from("<3I", raw, 52), strict=True
    ):
        for _ in range(count):
            ident, default = struct.unpack_from("<II", raw, take(8))
            groups.append((group, ident))
            keys.add(("shpk-default." + group, f"{ident:#010x}={default:#010x}"))
    for ordinal in (1, 2):
        groups.append(("SubView", ordinal))
        default = struct.unpack_from("<I", raw, take(4))[0]
        keys.add(("shpk-default.SubView", f"{ordinal:#010x}={default:#010x}"))
    nodes, aliases = struct.unpack_from("<2I", raw, 64)
    stats.update({"shpk.nodes": nodes, "shpk.aliases": aliases, "shpk.passes": 0})
    for _ in range(nodes):
        header = take(32)
        passes = struct.unpack_from("<I", raw, header + 4)[0]
        for group, ident in groups:
            value = struct.unpack_from("<I", raw, take(4))[0]
            keys.add(("shpk-node-key." + group, f"{ident:#010x}={value:#010x}"))
        for _ in range(passes):
            ident, vs, ps = struct.unpack_from("<3I", raw, take(24))
            if (vs != 0xFFFFFFFF and vs >= programs[0]) or (ps != 0xFFFFFFFF and ps >= programs[1]):
                raise ValueError("SHPK pass shader index")
            keys.add(("shpk-pass", f"{ident:#010x}"))
        stats["shpk.passes"] += passes
    for _ in range(aliases):
        _, node = struct.unpack_from("<II", raw, take(8))
        if node >= nodes:
            raise ValueError("SHPK alias index")
    clusters = struct.unpack_from("<I", raw, 84)[0] if version == 0x0E01 else 0
    if (not clusters and at != code) or clusters * 4 > code - at:
        raise ValueError("SHPK metadata tail")
    return keys, stats


def verify(path, validator):
    """Compare the exposed package tables with the upstream Rust example's TSV."""
    keys, counts = declarations(path.read_bytes())
    observed = set()
    output = subprocess.check_output([validator, path], text=True)
    for line in output.splitlines():
        fields = line.split("\t")
        if fields[0] == "shpk":
            stages = ("Vertex", "Pixel", "Hull", "Domain", "Geometry")
            expected = [counts["shpk.program." + s] for s in stages]
            if list(map(int, fields[2].split(","))) != expected or (int(fields[5]), int(fields[6])) != (
                counts["shpk.nodes"],
                counts["shpk.aliases"],
            ):
                raise ValueError(f"{path}: program, node or alias count")
        elif fields[0] == "resource":
            name = bytes.fromhex(fields[4]).decode()
            observed.add(("shpk-resource." + fields[1], f"{int(fields[3]):#010x} {name}"))
        elif fields[0] == "parameter":
            observed.add(("shpk-parameter", f"{int(fields[2]):#010x}"))
        elif fields[0] == "default-key":
            observed.add(("shpk-default." + fields[1], f"{int(fields[3]):#010x}={int(fields[4]):#010x}"))
    compared = {
        key for key in keys if key[0].startswith(("shpk-resource.", "shpk-parameter", "shpk-default."))
    }
    if compared != observed or not output.startswith("shpk\t"):
        raise ValueError(f"{path}: reference validator disagrees on {compared ^ observed}")


if __name__ == "__main__":
    p = argparse.ArgumentParser(
        description="Cross-check package tables with icexiv-data's validate_materials"
    )
    p.add_argument("validator", type=Path)
    p.add_argument("files", nargs="+", type=Path)
    args = p.parse_args()
    for sample in args.files:
        verify(sample, args.validator.resolve())
    print(f"{len(args.files)} SHPK files matched")
