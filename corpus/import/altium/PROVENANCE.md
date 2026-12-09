# Altium Designer test boards

Read-only fixtures for the Altium PcbDoc reader and writer (REQ_LIB_190, REQ_LIB_191; tasks
T4.082, T4.220-T4.222). Tests must copy them to a temporary directory before use.

## Sources

The binary `<name>.PcbDoc` files, and the eDP schematic and project files, are copied unchanged
from KiCad's QA data, `qa/data/pcbnew/plugins/altium/`, at KiCad 10.0.8 (commit
e432beac2668303194ba2040274f9e5efe773fc0). They are distributed with KiCad under the GNU GPL
version 3 or later.

| Directory | KiCad QA source |
|---|---|
| `openrex/` | `issue25362/OpenRex_V1I1_PCB_reduced.PcbDoc` |
| `issue24847/` | `issue24847/PCB1.PcbDoc` |
| `issue13750/` | `issue13750/altium2kicad_region_soldermask_expansion.PcbDoc` |
| `edp_adapter/` | `eDP_adapter_dvt1_source/eDP_adapter_dvt1.PcbDoc`, `eDP_adapter_dvt1.PrjPcb`, `it6251_core.SchDoc`, `power.SchDoc` |

## Files made with Altium Designer

Each directory also holds files produced by Altium Designer 20.0.2.26, driven by script:

- `<name>.altium-ascii.PcbDoc`: the binary board opened in Altium and saved with
  File > Save As > "PCB ASCII File". This is the format ticad writes.
- `altium-check-binary.json` and `altium-check-ascii.json`: what Altium reports after opening
  the binary and the ASCII file. That is the object counts (`count.*` for all objects, `free.*`
  for objects outside components), the layer stack, the board outline, and the number of
  violations from a design rule check run with the board's own rules (`drc.violations`).

Known differences between the binary and ASCII versions, which are Altium's own and not errors:

- Every ASCII file holds one more region than its binary original (`count.regions`).
- Violations stored in the binary file are not saved in ASCII (`count.violations`).
- DRC results match: issue24847 2 and 2, edp_adapter 3 and 3, the others 0.

The KiCad QA board `issue24654/PCB1.PcbDoc` is not included: its rule scopes cannot be stored
in ASCII, so Altium rewrites them on save and its DRC count changes from 144 to more than 500.
