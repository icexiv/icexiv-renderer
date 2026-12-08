"""Extract the six retail TMLBs and their common C002 dependency for GPU verification."""
from collections import Counter
import mmap
from pathlib import Path
import struct
import sys
import zlib

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from avfx_index import _block, _locations


def extract(sqpack, destination):
    end = "chara/action/battle/ability_end.tmb"
    directory, leaf = end.rsplit("/", 1)
    crc = lambda value: ~zlib.crc32(value.encode()) & 0xffffffff
    names = {
        0x171788b69cf3c089: "C094.tmb",
        0xd6226f99b7539106: "C093.tmb",
        0x18ac9a022a17f9e6: "C117.tmb",
        0x2781cbb88a33b8b6: "C177.tmb",
        0xa311b5f754134ff9: "C202.tmb",
        0x3ba49a0cfde389a7: "C031.tmb",
        crc(directory) << 32 | crc(leaf): end,
    }
    for index in sorted((sqpack / "ffxiv").glob("04*.win32.index")):
        for number, entries in _locations(index, Counter()).items():
            hits = [(offset, key) for offset, key in entries.items() if key in names]
            if not hits:
                continue
            with index.with_suffix(f".dat{number}").open("rb") as file, mmap.mmap(
                file.fileno(), 0, access=mmap.ACCESS_READ
            ) as data:
                for offset, key in hits:
                    header, kind, size, _, _, blocks = struct.unpack_from("<6I", data, offset)
                    if kind != 2 or size > 16 << 20:
                        raise ValueError(f"unexpected resource at {key:016x}")
                    raw = b"".join(_block(data, offset, header, i) for i in range(blocks))
                    if raw[:4] != b"TMLB" or len(raw) != size:
                        raise ValueError(f"incomplete TMLB at {key:016x}")
                    path = destination / names.pop(key)
                    path.parent.mkdir(parents=True, exist_ok=True)
                    path.write_bytes(raw)
    if names:
        raise ValueError(f"missing samples: {list(names.values())}")


if __name__ == "__main__":
    if len(sys.argv) != 3:
        sys.exit("usage: extract-visual-samples.py GAME/sqpack OUTPUT_DIRECTORY")
    extract(Path(sys.argv[1]), Path(sys.argv[2]))
