"""Replay the installed 2026.11.25 Win32 client's MDL threshold-cache loop and selectors.

Usage: python retail-selector.py ffxiv_dx11.exe native-100.jsonl
Requires Python's unicorn package. The three imported model-range values come from the MDL.
"""
import hashlib
import json
import math
import struct
import sys
from pathlib import Path
from unicorn import Uc, UC_ARCH_X86, UC_MODE_64
from unicorn.x86_const import (
    UC_X86_REG_RAX, UC_X86_REG_RBX, UC_X86_REG_RCX, UC_X86_REG_RDX,
    UC_X86_REG_R12, UC_X86_REG_RSP, UC_X86_REG_XMM1,
)

exe = Path(sys.argv[1]).read_bytes()
digest = hashlib.sha256(exe).hexdigest()
assert digest == "15a24e8e26491b0cd0cb210897b8cc3540b786cf9d982e4102f6681fefdb3fb4"
mdl = next(row for row in map(json.loads, Path(sys.argv[2]).read_text().splitlines()) if "mdl" in row)
ranges = mdl["modelRanges"]
uc = Uc(UC_ARCH_X86, UC_MODE_64)
pe = struct.unpack_from("<I", exe, 60)[0]
base = struct.unpack_from("<Q", exe, pe + 48)[0]
sections = pe + 24 + struct.unpack_from("<H", exe, pe + 20)[0]
for i in range(struct.unpack_from("<H", exe, pe + 6)[0]):
    off = sections + i * 40
    name = exe[off:off + 8].rstrip(b"\0")
    if name not in (b".text", b".rdata"):
        continue
    size, rva, raw_size, file_pos = struct.unpack_from("<4I", exe, off + 8)
    uc.mem_map(base + rva, (max(size, raw_size) + 4095) & ~4095)
    uc.mem_write(base + rva, exe[file_pos:file_pos + raw_size])

handle, records, table, floor_fn, stack, stop = (0x200000 + i * 4096 for i in range(6))
uc.mem_map(handle, 6 * 4096)
def write(addr, fmt, value):
    uc.mem_write(addr, struct.pack("<" + fmt, value))

write(handle, "Q", table)
write(table + 0x40, "Q", floor_fn)
write(handle + 0xe0, "Q", records)
write(handle + 0x298, "B", len(ranges))
for i, end in enumerate(ranges):
    write(records + i * 60 + 4, "f", end)
# Read the fixture's resident floor from a byte adjacent to its LOD count.
uc.mem_write(floor_fn, bytes.fromhex("0f b6 81 99 02 00 00 c3"))
uc.reg_write(UC_X86_REG_R12, handle)
uc.reg_write(UC_X86_REG_RBX, 0)
uc.emu_start(0x140322626, 0x140322677, count=100)
cached = struct.unpack("<2f", uc.mem_read(handle + 0x284, 8))

def select(squared_distance=None, request=0, floor=0):
    # Replace only the virtual read of the resident LOD floor. All requested
    # index clamping, comparisons, and iteration run in the retail code.
    write(handle + 0x299, "B", floor)
    write(stack + 0x800, "Q", stop)
    uc.reg_write(UC_X86_REG_RSP, stack + 0x800)
    uc.reg_write(UC_X86_REG_RCX, handle)
    uc.reg_write(UC_X86_REG_RDX, request)
    bits = struct.unpack("<I", struct.pack("<f", squared_distance or 0.0))[0]
    uc.reg_write(UC_X86_REG_XMM1, bits)
    uc.emu_start(0x14031e7b0 if squared_distance is None else 0x14031e750, stop, count=128)
    return uc.reg_read(UC_X86_REG_RAX) & 255

samples = []
for level, boundary in enumerate(cached[:len(ranges) - 1]):
    bits = struct.unpack("<I", struct.pack("<f", boundary))[0]
    for offset in [-1, 0, 1]:
        squared = struct.unpack("<f", struct.pack("<I", bits + offset))[0]
        result = select(squared)
        assert result == level + int(offset >= 0)
        samples.append(dict(squared=squared, distance=math.sqrt(squared), selected=result))
forced = [select(request=i) for i in [0, 1, 2, 255]]
assert forced == [min(i, len(ranges) - 1) for i in [0, 1, 2, 255]]
resident = select(0, floor=1)
assert resident == 1 and select(request=0, floor=1) == 1
print(json.dumps(dict(exeSha256=digest, mdl=mdl["mdl"], rawRanges=ranges, cached=cached,
                      samples=samples, forced=forced, residentFloor1=resident), indent=2))
