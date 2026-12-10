"""Stream retail resources for the Rust corpus tests. No path dictionary required."""
from collections import Counter
import mmap
from pathlib import Path
import struct
import sys
import zlib

sys.path.insert(0, str(Path(__file__).resolve().parents[3] / "tools"))
from avfx_index import _block, _locations


def scan(root, dest):
    counts = Counter()
    indexes = sorted(root.rglob("*.win32.index"))
    if not indexes:
        raise ValueError("missing SqPack indexes")
    dest.mkdir(parents=True, exist_ok=True)
    list_hash = ~zlib.crc32(b"list.pcb") & 0xffffffff
    with (dest / "corpus").open("wb") as output:
        for index in indexes:
            locations = _locations(index, counts)
            background = index.name[:2] in ("01", "02")
            for number, offsets in locations.items():
                with index.with_suffix(f".dat{number}").open("rb") as handle, mmap.mmap(
                    handle.fileno(), 0, access=mmap.ACCESS_READ
                ) as data:
                    for offset, key in sorted(offsets.items()):
                        head, kind, size, _, _, blocks = struct.unpack_from("<6I", data, offset)
                        if kind != 2 or size < 4:
                            continue
                        pre = _block(data, offset, head, 0, min(24, size))
                        if pre[:4] == b"TMLB":
                            tag = b"TMLB"
                        elif pre[:4] in (b"die\0", b"eid\0"):
                            tag = b"EID "
                        elif background and key & 0xffffffff == list_hash and len(pre) >= 4 and (
                            struct.unpack_from("<I", pre)[0]+1)*32 == size:
                            tag = b"LIST"
                        elif background and size >= 64 and len(pre) == 24:
                            marker, version, nodes, faces, zero, flags = struct.unpack("<6I", pre)
                            if (marker or zero or version not in (0, 1, 4)
                                or nodes+1 > (size-16)//48 or faces > (size-64)//6
                                or (version == 0 and not (nodes or faces))
                                or flags not in (0, 1)):
                                continue
                            tag = b"PCB "
                        else:
                            continue
                        raw = b"".join(_block(data, offset, head, i) for i in range(blocks))
                        if len(raw) != size:
                            raise ValueError((index, number, offset))
                        output.write(struct.pack("<4sQI", tag, key, size))
                        output.write(raw)
                        counts[tag.decode().strip()] += 1
    print(len(indexes), counts)


if __name__ == "__main__":
    scan(Path(sys.argv[1]), Path(sys.argv[2]))
