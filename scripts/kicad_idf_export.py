#!/usr/bin/env python3
"""Write KiCad's own IDF export of boards, for the comparison in crates/ticad-interop/tests/idf.rs.

Usage: python3 scripts/kicad_idf_export.py OUT_DIR BOARD.kicad_pcb ...

`kicad-cli` and the `pcbnew` module do not offer the IDF exporter. This script calls
`PCB_EDIT_FRAME::Export_IDF3` in `_pcbnew.so` directly. It reads the address of the function from
the symbol table, so it needs a KiCad build that is not stripped, such as the `kicad/kicad:10.0`
container image. It was written for KiCad 10.0.9 on x86-64 Linux, and the object layouts that it
assumes can change in another version.

KiCad places only footprints that have an IDF 3D model. The script adds the same model to every
footprint whose reference is unique, because IDF cannot hold two components with one reference.
"""

import collections
import ctypes
import os
import struct
import sys
import tempfile

import pcbnew
import wx

# PCB_EDIT_FRAME::Export_IDF3(BOARD*, wxString const&, bool, double, double, bool, bool)
EXPORT = b"_ZN14PCB_EDIT_FRAME11Export_IDF3EP5BOARDRK8wxStringbddbb"
# The offsets of KIWAY_HOLDER in PCB_EDIT_FRAME and of KIWAY::Prj in the KIWAY vtable.
HOLDER, PRJ_SLOT = 0x570, 0xE0
MODEL = """.ELECTRICAL
"PKG" "PART" MM 1.5
0 -1 -1 0
0 3 -1 0
0 3 1 0
0 -1 2 0
0 -1 -1 0
.END_ELECTRICAL
"""


def symbol(path, name):
    """Return the value of the symbol `name` in the ELF file `path`."""
    with open(path, "rb") as f:
        data = f.read()
    shoff = struct.unpack_from("<Q", data, 0x28)[0]
    size, count = struct.unpack_from("<HH", data, 0x3A)
    sections = [struct.unpack_from("<IIQQQQIIQQ", data, shoff + i * size) for i in range(count)]
    for s in sections:
        if s[1] != 2:  # SHT_SYMTAB
            continue
        names = sections[s[6]][4]
        for at in range(s[4], s[4] + s[5], 24):
            start, value = struct.unpack_from("<I4xQ", data, at)
            if data[names + start : names + start + len(name) + 1] == name + b"\0":
                return value
    sys.exit(f"{path} has no symbol for the IDF exporter: it needs a KiCad build that is not stripped")


def load_address(path):
    with open("/proc/self/maps") as f:
        for fields in (line.split() for line in f):
            if len(fields) > 5 and fields[5] == path and int(fields[2], 16) == 0:
                return int(fields[0].split("-")[0], 16)
    sys.exit(f"{path} is not loaded")


def start_kicad():
    """Create the application and program objects that the exporter reads its settings from."""
    app = wx.AppConsole()
    argv = (ctypes.c_wchar_p * 2)("kicad", None)
    ctypes.CDLL("libwx_baseu-3.2.so.0")._Z12wxEntryStartRiPPw(ctypes.byref(ctypes.c_int(1)), argv)
    common = ctypes.CDLL("libkicommon.so.10.0.9")
    program = ctypes.create_string_buffer(65536)
    common._ZN8PGM_BASEC1Ev(program)
    common._Z6SetPgmP8PGM_BASE(program)
    common._ZN8PGM_BASE7InitPgmEbbb(program, True, True, True)
    return app, argv, program


def export(function, board_path, out, model):
    board = pcbnew.LoadBoard(board_path)
    footprints = list(board.GetFootprints())
    uses = collections.Counter(f.GetReference() for f in footprints)
    for footprint in footprints:
        if uses[footprint.GetReference()] == 1:
            m = pcbnew.FP_3DMODEL()
            m.m_Filename = model
            m.m_Show = True
            footprint.Add3DModel(m)

    # The exporter uses its frame only for the project: a stand-in KIWAY returns it.
    project = int(board.GetProject())
    prj = ctypes.CFUNCTYPE(ctypes.c_void_p, ctypes.c_void_p)(lambda _: project)
    vtable = (ctypes.c_void_p * 64)()
    vtable[PRJ_SLOT // 8] = ctypes.cast(prj, ctypes.c_void_p)
    kiway = (ctypes.c_void_p * 16)(ctypes.addressof(vtable))
    frame = ctypes.create_string_buffer(65536)
    ctypes.c_void_p.from_buffer(frame, HOLDER).value = ctypes.addressof(kiway)

    # A wxString is a std::wstring (pointer, length, capacity) and an empty conversion cache.
    text = ctypes.create_unicode_buffer(out)
    name = (ctypes.c_size_t * 11)(ctypes.addressof(text), len(out), len(out))

    origin = board.GetDesignSettings().GetAuxOrigin()
    millimetres = False  # the `aUseThou` argument
    ok = function(
        ctypes.addressof(frame), int(board.this), ctypes.addressof(name), millimetres,
        origin.x / 1e6, origin.y / 1e6, True, True,
    )
    if not ok:
        sys.exit(f"KiCad could not export {board_path}")


def main():
    if len(sys.argv) < 3:
        sys.exit(__doc__)
    out_dir = os.path.abspath(sys.argv[1])
    keep = start_kicad()
    library = os.path.realpath(pcbnew._pcbnew.__file__)
    signature = ctypes.CFUNCTYPE(
        ctypes.c_bool, ctypes.c_void_p, ctypes.c_void_p, ctypes.c_void_p, ctypes.c_bool,
        ctypes.c_double, ctypes.c_double, ctypes.c_bool, ctypes.c_bool,
    )
    function = signature(load_address(library) + symbol(library, EXPORT))
    with tempfile.TemporaryDirectory() as tmp:
        model = os.path.join(tmp, "part.idf")
        with open(model, "w") as f:
            f.write(MODEL)
        for board in sys.argv[2:]:
            stem = os.path.splitext(os.path.basename(board))[0]
            export(function, os.path.abspath(board), os.path.join(tmp, stem + ".emn"), model)
            with open(os.path.join(tmp, stem + ".emn")) as f, open(os.path.join(out_dir, stem + ".emn"), "w") as g:
                g.write(f.read())
            print(f"wrote {stem}.emn")
    del keep
    sys.stdout.flush()
    os._exit(0)  # KiCad crashes while it frees the stand-in program object.


if __name__ == "__main__":
    main()
