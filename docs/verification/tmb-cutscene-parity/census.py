"""Count raw records in primary SqPack entries, without extracting copyrighted assets."""
from collections import Counter
from mmap import ACCESS_READ, mmap
from pathlib import Path
import struct
import sys

sys.path.insert(0, str(Path(__file__).resolve().parents[3] / "tools"))
from avfx_index import _block, _locations


def word(raw, offset):
    return struct.unpack_from("<I", raw, offset)[0]


def count_tmlb(raw, scope, counts):
    if raw[:4] != b"TMLB" or raw[12:16] != b"TMDH":
        if scope == "CTTL" or raw[32:36] != b"TMDH":
            counts[scope, "skipped"] += 1
            return
        pos = 32
    else:
        pos = 12
    counts[scope, pos] += 1
    cameras = []
    curves = {}
    for _ in range(word(raw, 8)):
        tag, size = struct.unpack_from("<4sI", raw, pos)
        if size < 8 or pos + size > len(raw):
            raise ValueError("invalid entry size")
        if tag in (b"C002", b"C004", b"C006", b"C010", b"C011", b"C018",
                   b"C021", b"C043", b"C048", b"C049", b"C056", b"C117",
                   b"C177", b"C202", b"C215"):
            counts[scope, tag, size - 8] += 1
        if tag == b"C043" and size == 32:
            counts[scope, tag, "selector", word(raw, pos + 20)] += 1
        base = pos + 8
        if scope == "CTTL":
            if tag == b"TMFC":
                curves[word(raw, base) & 65535] = base
            if tag == b"C004":
                cameras.append(word(raw, base + 12))
            if tag == b"C048" and word(raw, base + 4) == 1:
                start = base + word(raw, base + 36)
                if raw.startswith(b"TEXT_", start):
                    counts["one_frame_text"] += 1
        pos += size

    required = {0xffff0974, *range(0xff010840, 0xff010846)}
    for ref in cameras:
        base = curves[ref]
        header = base + 4 + word(raw, base + 4)
        channels = set()
        for _ in range(word(raw, base + 8)):
            channels.add(word(raw, header + 4))
            keys = header + word(raw, header + 8)
            for i in range(word(raw, header + 12)):
                counts["camera_mode", word(raw, keys + 24 * i)] += 1
            header += 16
        counts["camera_root_channels", required <= channels] += 1


def scan(root):
    counts = Counter()
    for index in sorted(root.rglob("*.win32.index")):
        counts["indexes"] += 1
        for number, offsets in _locations(index, counts).items():
            with index.with_suffix(f".dat{number}").open("rb") as f, mmap(
                f.fileno(), 0, access=ACCESS_READ
            ) as data:
                for offset in sorted(offsets):
                    header, kind, size, _, _, blocks = struct.unpack_from("<6I", data, offset)
                    if kind != 2 or size < 4:
                        continue
                    magic = _block(data, offset, header, 0, 4)
                    if magic not in (b"TMLB", b"CUTB"):
                        continue
                    raw = b"".join(_block(data, offset, header, i) for i in range(blocks))
                    counts[magic] += 1
                    if magic == b"TMLB":
                        count_tmlb(raw, "standalone", counts)
                        continue
                    for i in range(12, 12 + 16 * word(raw, 8), 16):
                        if raw[i:i+4] == b"CTTL":
                            start = i + 8 + word(raw, i + 8)
                            count_tmlb(raw[start:start + word(raw, i + 12)], "CTTL", counts)
    for key, value in counts.most_common():
        print(key, value)


if __name__ == "__main__":
    scan(Path(sys.argv[1]))
