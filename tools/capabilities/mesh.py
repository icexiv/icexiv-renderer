"""Read only the MDL declaration table, shared by logical VFS files and SqPack stack blocks."""

import struct
import zlib


def vertex_keys(table, count):
    if len(table) < count * 136:
        raise ValueError("short MDL declaration table")
    keys = set()
    for start in range(0, count * 136, 136):
        for stream, _, kind, usage, index in struct.iter_unpack("<5B3x", table[start : start + 136]):
            if stream == 255:
                break
            keys.add(f"vertex/{usage}.{index}/type-{kind}")
        else:
            raise ValueError("unterminated MDL declaration")
    return keys


def packed_mesh(data, offset, header):
    if header < 208:
        raise ValueError("short type-3 prefix")
    (version,) = struct.unpack_from("<I", data, offset + 20)
    lods = data[offset + 204]
    if not 1 <= lods <= 3:
        raise ValueError("invalid LOD count")
    keys = {f"mdl-version/{version:#010x}", *(f"lod/{i}" for i in range(lods))}
    if version not in (0x01000005, 0x01000006):
        return keys
    (count,) = struct.unpack_from("<H", data, offset + 200)
    (block,) = struct.unpack_from("<H", data, offset + 156)
    (length,) = struct.unpack_from("<H", data, offset + 178)
    at = offset + header + struct.unpack_from("<I", data, offset + 112)[0]
    table = bytearray()
    for i in range(block, block + length):
        if len(table) >= count * 136:
            break
        if 208 + 2 * (i + 1) > header:
            raise ValueError("model span index")
        (span,) = struct.unpack_from("<H", data, offset + 208 + 2 * i)
        size, _, stored, expanded = struct.unpack_from("<4I", data, at)
        size_on_disk = expanded if stored == 32000 else stored
        if size < 16 or size + size_on_disk > span:
            raise ValueError("model block size")
        payload = data[at + size : at + size + size_on_disk]
        decoded = payload if stored == 32000 else zlib.decompress(payload, -15)
        if len(decoded) != expanded:
            raise ValueError("model block length")
        table.extend(decoded)
        at += span
    return keys | vertex_keys(table, count)
