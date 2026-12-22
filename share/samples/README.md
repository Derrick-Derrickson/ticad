# ticad sample designs

| Sample | Shows |
|---|---|
| `blinker` | a small two-layer board with ground pours |
| `diffpair` | four layers, ground and power planes, two differential pairs in a net class |
| `variants` | assembly variants and an output job (`ticad.toml`: BOM and placement; `fab.export` adds Gerber and drill files) |

`samples.list` lists them and `samples.open NAME [DIR]` copies one to `DIR/NAME` (by default `ticad/samples/NAME` in your documents folder) and opens the copy. An existing copy is opened as it is.

## Licence and provenance

Every file in this folder was made for ticad and is released under ticad's licence, GPL-3.0-or-later (see `LICENSE` at the top of the repository). No file is copied or derived from a third-party board or footprint library: the netlists and footprints were written for these samples, and the boards are the output of the `build.tl` script beside them. The circuits are illustrations and have not been manufactured.

## Rebuilding

Each sample's inputs are its `build.tl`, netlist, `fp-lib-table`, `Samples.pretty`, `sample.toml` and, where present, `ticad.toml`. Copy those into an empty folder and run, in that folder:

```sh
ticad new seed.kicad_pcb
ticad exec seed.kicad_pcb build.tl
```

A hand rebuild gets new random UUIDs. The shipped boards are built with a fixed UUID sequence, which the test `samples_rebuild_from_scripts_identically` repeats. After changing a script or ticad's output, write fresh copies with the command below and copy the files over the ones here:

```sh
TICAD_SAMPLES_OUT=/tmp/samples cargo test --release -p ticad-project --test samples samples_rebuild
```
