# EasyEDA sample boards

`board_std.json` (standard edition) and `board_pro.epro` (professional edition project archive) were written for the `ticad-interop` tests. They hold no third-party design data and carry the repository's licence. Neither file was saved by EasyEDA.

KiCad 10.0.9 imports both (`kicad-cli pcb import`). `counts.json` holds, under `kicad`, the object counts of those imported boards, taken with `pcbnew`: tracks include copper arcs and exclude vias, zones include rule areas, and outline and texts are board drawings.

`differs` holds the counts where ticad does not follow KiCad:

- `tracks`, standard edition: a copper `ARC` is a track arc in ticad and a copper drawing in KiCad.
- `zones`: KiCad makes a zone of a solid region (standard edition, here on the silkscreen) and of the multi-layer fill that cuts a hole (professional edition, on `Edge.Cuts`). ticad makes a filled drawing of the first and an outline of the second.
- `outline`, professional edition: the same multi-layer fill.
