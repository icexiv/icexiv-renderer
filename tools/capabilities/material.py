"""Namespaced authored MTRL inputs. See icexiv-data/src/mtrl.rs::parse_with_string_budget."""

import struct


def declarations(raw):
    version, size, dataset, strings, shader, textures, uvs, colors, extra = struct.unpack_from(
        "<I4H4B", raw
    )
    if version != 0x01030000:
        return [f"mtrl-unknown-version/{version:#010x}"]
    if size != len(raw):
        raise ValueError("MTRL size")
    start = 16 + 4 * (textures + uvs + colors)
    end = raw.find(b"\0", start + shader, start + strings)
    if shader >= strings or end < 0:
        raise ValueError("invalid MTRL shader package name offset or terminator")
    name = raw[start + shader : end].decode()
    at = start + strings + extra + dataset
    values, keys, constants, samplers = struct.unpack_from("<4H", raw, at)
    at += 12
    result = {"mtrl-package/" + name}
    for kind, count, stride in [("key", keys, 8), ("constant", constants, 8), ("sampler", samplers, 12)]:
        for _ in range(count):
            ident = struct.unpack_from("<I", raw, at)[0]
            result.add(f"mtrl-{kind}/{ident:#010x}")
            if kind == "key":
                value = struct.unpack_from("<I", raw, at + 4)[0]
                result.add(f"mtrl-variant/{ident:#010x}={value:#010x}")
            at += stride
    if at + values != len(raw):
        raise ValueError("MTRL records")
    return sorted(result)
