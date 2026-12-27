# PADS Layout test boards

Read-only fixtures for the PADS ASCII board importer (REQ_LIB_169, task T4.080). Tests must copy
them to a temporary directory before use.

## Sources

Each `.asc` file and its `LICENSE` are copied unchanged from KiCad's QA data,
`qa/data/pcbnew/plugins/pads/<name>/`, at KiCad 10.0.8 (commit
e432beac2668303194ba2040274f9e5efe773fc0). Each board keeps the licence of its directory.

| Directory | KiCad QA source | Header | Units of the design | Licence |
|---|---|---|---|---|
| `claysight_mk1/` | `ClaySight_MK1/` | V10.0, BASIC | mils | MIT |
| `lcore_2/` | `LCORE_2/` | V2005.0, BASIC | metric | CERN-OHL-W-2.0 |
| `lcore_4/` | `LCORE_4/` | V9.0, BASIC | metric | CERN-OHL-W-2.0 |
| `mais_fc/` | `MAIS_FC/` | V5.0, BASIC | metric | CERN-OHL-W-2.0 |
| `mc4_plus_cshape/` | `MC4_PLUS_CSHAPE/` | V9.5, MILS | mils | CERN-OHL-W-2.0 |

## Reference figures

The counts in each `reference.json` come from KiCad 10.0.9, whose PADS importer is independent of
ticad's: `pcbnew.PCB_IO_MGR.Load` in the `kicad/kicad:10.0` image, then the footprints, pads,
tracks (arcs included), vias, zones, rule areas, nets, `Edge.Cuts` shapes and texts of the board.
KiCad was also used to compare the position of every pad, track end and via.

Where KiCad's count differs from what the file holds, the figure is the file's:

| Board | Figure | KiCad | Reference | Why |
|---|---|---|---|---|
| claysight_mk1 | outline_items | 6 | 14 | the board item has 8 `BRDCIR` cut-outs, which KiCad leaves out |
| lcore_2, lcore_4 | pads | 74 | 73 | one pad stack has no copper and no hole; the import report lists the pin |
| lcore_2 | zones, keepouts | 2, 0 | 4, 2 | two `POUROUT` and two `KEEPOUT` items in the file |
| lcore_4 | zones, keepouts | 1, 0 | 4, 2 | the same |
| lcore_2, lcore_4 | outline_items | 27 | 14 | KiCad adds 13 segments under 11 um between an arc end and the next corner |
| mais_fc | outline_items | 0 | 4 | the `BOARD` item is one closed rectangle, which KiCad does not read |
| mais_fc | texts | 13 | 15 | two dimension texts, which KiCad keeps inside dimension objects |
| mc4_plus_cshape | netted_pads | 1234 | 1236 | `*ROUTE*` names pins 6.1 and 8.1; KiCad leaves them without a net |
| mc4_plus_cshape | zones | 36 | 34 | 25 `POUROUT` and 9 `KEEPOUT` items; KiCad also makes zones of two `COPPER` shapes |
| mc4_plus_cshape | outline_items | 37 | 26 | KiCad adds 11 segments under 11 um at arc ends |
