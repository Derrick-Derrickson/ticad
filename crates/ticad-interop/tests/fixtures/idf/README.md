# IDF files written by KiCad

The IDF exporter of KiCad 10.0.9 wrote these `.emn` files. `tests/idf.rs` compares the export of
ticad with them. `sample.emn` is from the sample board in that test. The other files are from the
KiCad demo boards in `corpus/boards`.

To write them again, run this command in a KiCad build that is not stripped, such as the
`kicad/kicad:10.0` container image:

    python3 scripts/kicad_idf_export.py crates/ticad-interop/tests/fixtures/idf BOARD.kicad_pcb ...
