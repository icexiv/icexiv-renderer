"""Stream length-prefixed PHYB records from the CN character index, including unnamed assets."""
import mmap
import os
from pathlib import Path
import struct
import sys
import zlib


def scan(index):
    data = index.read_bytes()
    offset, length = struct.unpack_from("<II", data, 1032)
    rows = struct.iter_unpack("<IIII", data[offset:offset + length])
    locations = sorted((a >> 1 & 7, (a & ~15) * 8) for _, _, a, _ in rows if not a & 1)
    packs = {}
    for part, start in locations:
        if part not in packs:
            with index.with_suffix(f".dat{part}").open("rb") as f:
                packs[part] = mmap.mmap(f.fileno(), 0, access=mmap.ACCESS_READ)
        pack = packs[part]
        header, kind, size, _, _, count = struct.unpack_from("<6I", pack, start)
        if kind != 2 or size < 12:
            continue
        raw = bytearray()
        for i in range(count):
            block = start + header + struct.unpack_from("<I", pack, start + 24 + i * 8)[0]
            compressed, plain = struct.unpack_from("<II", pack, block + 8)
            pos = block + 16
            raw.extend(pack[pos:pos + plain] if compressed == 32000
                       else zlib.decompress(pack[pos:pos + compressed], -15))
            if not i and not (raw[:4] == b"\1\0\0\1" and raw[8:12] == b"\x10\0\0\0"
                              or raw[:12] == struct.pack("<III", 0, 12, 12)):
                break
        else:
            assert len(raw) == size
            sys.stdout.buffer.write(struct.pack("<I", size) + raw)


for path in Path(os.environ["XIV_GAME_DIR"], "sqpack").glob("*/04*.win32.index"):
    scan(path)
