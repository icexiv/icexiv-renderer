"""Stream standard SqPack sound and timeline records into the Rust audit."""
import sys
import mmap
import struct
from collections import defaultdict
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[3] / "tools"))
from scan_ambient import indexed_locations, block, word

selected = {int(arg, 16) for arg in sys.argv[2:]}
root = Path(sys.argv[1]) / 'sqpack'
packs = sorted(root.glob('*/*.index2'))
assert packs and set(packs) == {p.with_suffix('.index2') for p in root.glob('*/*.index')}
for pack in packs:
    locations = indexed_locations(pack)
    assert locations.keys() == indexed_locations(pack.with_suffix('.index')).keys()
    entries = defaultdict(dict)
    for packed, path_hash in locations.items():
        if selected and path_hash not in selected:
            continue
        entries[(packed >> 1) & 7][(packed & ~15) * 8] = path_hash
    for dat, offsets in entries.items():
        with pack.with_suffix(f'.dat{dat}').open('rb') as handle, mmap.mmap(handle.fileno(), 0, access=mmap.ACCESS_READ) as data:
            for at, h in sorted(offsets.items()):
                header, kind, length = struct.unpack_from('<III', data, at)
                if kind != 2 or length < 12:
                    continue
                body = at + header
                if block(data, body + word(data, at + 24), True) not in (b'SEDB', b'TMLB'):
                    continue
                content = b''.join(block(data, body + word(data, at + 24 + 8*i))
                                   for i in range(word(data, at + 20)))
                assert len(content) == length
                if content.startswith((b'SEDBSSCF', b'TMLB')):
                    sys.stdout.buffer.write(struct.pack('<II', h, length) + content)
