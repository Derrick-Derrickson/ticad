# IDF files written by KiCad

The IDF exporter of KiCad 10.0.9 wrote these `.emn` files. `tests/idf.rs` compares the export of
ticad with them. `sample.emn` is from the sample board in that test. The other files are from the
KiCad demo boards in `corpus/boards`.

## How the files were made

`kicad-cli` and the `pcbnew` module do not offer the IDF exporter. A one-off script, which is not
in this repository, called the exporter of the PCB editor (`PCB_EDIT_FRAME::Export_IDF3`) in
`_pcbnew.so`. It ran in the `kicad/kicad:10.0` container image (KiCad 10.0.9, x86-64 Linux). The
export was in millimetres, with the drill and placement origin of the board as the reference point.

KiCad places only footprints that have an IDF 3D model. Before the export, the script added one
model to every footprint with a unique reference, because IDF cannot hold two components with one
reference.

A second run on the same six boards gave the same files, apart from the header line with the date.
