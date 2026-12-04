"""Read AVFX resources from the primary Win32 indexes of a local game installation."""

from collections.abc import Iterator
import mmap
from pathlib import Path
import struct
import zlib


_INDEX_ROW = struct.Struct("<QII")
_ENTRY_HEADER = struct.Struct("<6I")
_BLOCK_ROW = struct.Struct("<IHH")
_BLOCK_HEADER = struct.Struct("<4I")
_MAGIC = b"XFVA"


def _locations(path: Path, stats: dict) -> dict[int, dict[int, int]]:
    data = path.read_bytes()
    if data[:8] != b"SqPack\0\0":
        raise ValueError(f"{path}: missing SqPack signature")
    header, = struct.unpack_from("<I", data, 12)
    start, size = struct.unpack_from("<II", data, header + 8)
    if start + size > len(data) or size % _INDEX_ROW.size:
        raise ValueError(f"{path}: invalid primary index table")
    files: dict[int, dict[int, int]] = {}
    for key, packed, _ in _INDEX_ROW.iter_unpack(memoryview(data)[start:start + size]):
        stats["index_records"] += 1
        if packed & 1:
            stats["synonym_records"] += 1
            raise ValueError(f"{path}: primary synonym {key:016x} needs name-table resolution")
        number = (packed >> 1) & 7
        offset = (packed >> 4) * 128
        offsets = files.setdefault(number, {})
        if offset in offsets:
            stats["duplicate_locations"] += 1
        else:
            offsets[offset] = key
    return files


def _block(data: mmap.mmap, entry: int, header_size: int, index: int, limit: int | None = None) -> bytes:
    relative, span, expected = _BLOCK_ROW.unpack_from(data, entry + _ENTRY_HEADER.size + index * _BLOCK_ROW.size)
    offset = entry + header_size + relative
    size, _, stored, expanded = _BLOCK_HEADER.unpack_from(data, offset)
    count = expanded if stored == 32_000 else stored
    if size < _BLOCK_HEADER.size or size + count > span or offset + size + count > len(data) or expanded != expected:
        raise ValueError(f"invalid standard block {index}")
    start = offset + size
    if stored == 32_000:
        return data[start:start + (count if limit is None else min(count, limit))]
    inflater = zlib.decompressobj(-zlib.MAX_WBITS)
    whole = limit is None or limit >= expanded
    decoded = inflater.decompress(data[start:start + count], expanded + 1 if whole else limit)
    if whole:
        if len(decoded) != expanded or not inflater.eof or inflater.unused_data or inflater.unconsumed_tail:
            raise ValueError(f"invalid DEFLATE stream in standard block {index}")
    elif len(decoded) != limit:
        raise ValueError(f"incomplete standard block {index}")
    return decoded


def _avfx(data: mmap.mmap, entry: int, stats: dict) -> bytes | None:
    header_size, kind, raw_size, _, _, blocks = _ENTRY_HEADER.unpack_from(data, entry)
    if kind != 2:
        return None
    stats["standard_entries"] += 1
    if raw_size < len(_MAGIC):
        return None
    if not blocks or header_size < _ENTRY_HEADER.size + blocks * _BLOCK_ROW.size or entry + header_size > len(data):
        raise ValueError("invalid standard entry header")
    prefix = b""
    for i in range(blocks):
        prefix += _block(data, entry, header_size, i, len(_MAGIC) - len(prefix))
        if not _MAGIC.startswith(prefix):
            return None
        if prefix == _MAGIC:
            break
    else:
        raise ValueError("standard entry shorter than its declared size")
    result = b"".join(_block(data, entry, header_size, i) for i in range(blocks))
    if len(result) != raw_size:
        raise ValueError("expanded AVFX size differs from its standard entry")
    return result


def iter_avfx(sqpack: Path, stats: dict | None = None) -> Iterator[tuple[str, int, int, int, bytes]]:
    """Yield (relative index, first hash key, DAT number, byte offset, AVFX bytes).

    Each physical location is visited once per primary index. Index2 lists the
    same DATs under another key space. A flagged primary synonym stops the scan
    explicitly so a future collision table cannot produce a false complete run.
    Optional stats are populated as the iterator advances. Only exhaustion sets
    completed=True. Non-AVFX standard entries are identified by their prefix.
    """
    sqpack = Path(sqpack)
    indexes = sorted(sqpack.rglob("*.win32.index"))
    if not indexes:
        raise ValueError(f"{sqpack}: no primary Win32 indexes")
    version = sqpack.parent / "ffxivgame.ver"
    if stats is None:
        stats = {}
    stats.update(
        game_version=version.read_text().strip() if version.is_file() else None,
        completed=False, indexes=0, index_records=0, synonym_records=0,
        duplicate_locations=0, unique_locations=0, standard_entries=0,
        avfx_files=0, avfx_bytes=0,
    )
    for path in indexes:
        relative = path.relative_to(sqpack).as_posix()
        files = _locations(path, stats)
        for number, offsets in sorted(files.items()):
            dat = path.with_suffix(f".dat{number}")
            with dat.open("rb") as handle, mmap.mmap(handle.fileno(), 0, access=mmap.ACCESS_READ) as data:
                for offset, key in sorted(offsets.items()):
                    stats["unique_locations"] += 1
                    try:
                        raw = _avfx(data, offset, stats)
                    except (ValueError, struct.error, zlib.error) as error:
                        raise ValueError(f"{dat} at {offset:#x}, key {key:016x}: {error}") from error
                    if raw is not None:
                        stats["avfx_files"] += 1
                        stats["avfx_bytes"] += len(raw)
                        yield relative, key, number, offset, raw
        stats["indexes"] += 1
    stats["completed"] = True
