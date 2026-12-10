"""Census AMB payloads in every indexed standard SqPack resource (including synonyms)."""

import argparse
import csv
from collections import Counter, defaultdict
import json
import mmap
from pathlib import Path
import struct
import zlib


def word(data, at):
    return struct.unpack_from("<I", data, at)[0]


def block(data, at, prefix=False):
    header, _, compressed, raw = struct.unpack_from("<4I", data, at)
    start = at + header
    if compressed == 32000:
        return data[start:start + (min(4, raw) if prefix else raw)]
    payload = data[start:start + compressed]
    if prefix:
        return zlib.decompressobj(-15).decompress(payload, 4)
    return zlib.decompress(payload, -15)


def indexed_locations(path):
    data = path.read_bytes()
    base = word(data, 12)
    start, size = struct.unpack_from("<II", data, base + 8)
    fmt = "<II" if path.suffix == ".index2" else "<QI4x"
    locations = {}
    for path_hash, packed in struct.iter_unpack(fmt, data[start:start + size]):
        if not packed & 1:
            locations[packed] = path_hash
    start, size = struct.unpack_from("<II", data, base + 84)
    for at in range(start, start + size, 256):
        packed = word(data, at + 8)
        if packed:
            locations[packed] = word(data, at)
    return locations


def scan(game, output):
    packs = sorted((game / "sqpack").glob("*/*.index2"))
    primary = {p.with_suffix(".index2") for p in (game / "sqpack").glob("*/*.index")}
    if not packs or primary != set(packs):
        raise ValueError("missing paired SqPack indexes")
    counts = Counter()
    records = []
    for pack in packs:
        locations = indexed_locations(pack)
        if locations.keys() != indexed_locations(pack.with_suffix(".index")).keys():
            raise ValueError(f"index/index2 DAT location mismatch in {pack}")
        entries = defaultdict(dict)
        for packed, path_hash in locations.items():
            entries[(packed >> 1) & 7][(packed & ~15) * 8] = path_hash
        for dat, offsets in entries.items():
            path = pack.with_suffix(f".dat{dat}")
            with path.open("rb") as handle, mmap.mmap(handle.fileno(), 0, access=mmap.ACCESS_READ) as data:
                for at, h in sorted(offsets.items()):
                    counts["locations"] += 1
                    header, kind, length = struct.unpack_from("<III", data, at)
                    if kind != 2 or length < 4:
                        continue
                    counts["standard"] += 1
                    body = at + header
                    offsets_at = at + 24
                    if block(data, body + word(data, offsets_at), True) != b"AMB\0":
                        continue
                    content = b"".join(block(data, body + word(data, offsets_at + 8*i))
                                       for i in range(word(data, at + 20)))
                    if len(content) != length:
                        raise ValueError(f"short AMB at {path}:{at}")
                    name = f"{pack.parent.name}-{pack.stem}-{h:08x}-{dat}-{at}.amb"
                    if output:
                        (output / name).write_bytes(content)
                    records.append(dict(name=name, bytes=length, version=int.from_bytes(content[4:6], "big" if content[4] == 0 else "little"),
                                        tag=content[6], variant=content[7]))
    return dict(packs=len(packs), **counts, records=records)


def write_inventory(records, handle):
    writer = csv.writer(handle, lineterminator="\n")
    writer.writerow(["dat", "offset", "path_crc32", "bytes", "version", "variant"])
    for record in records:
        repo, pack, crc, dat, offset = record["name"].removesuffix(".amb").split("-")
        writer.writerow([f"{repo}/{pack}.dat{dat}", offset, crc, record["bytes"], record["version"], record["variant"]])


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("game", type=Path)
    parser.add_argument("--extract", type=Path)
    parser.add_argument("--inventory", type=Path, help="write the replayable DAT inventory")
    args = parser.parse_args()
    if args.extract:
        args.extract.mkdir(parents=True, exist_ok=True)
    result = scan(args.game, args.extract)
    if args.inventory:
        with args.inventory.open("w", newline="") as handle:
            write_inventory(result["records"], handle)
    print(json.dumps(result, indent=2))
