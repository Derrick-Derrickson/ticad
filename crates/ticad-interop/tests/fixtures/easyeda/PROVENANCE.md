# EasyEDA sample boards

`board_std.json` (standard edition) and `board_pro.epro` (professional edition project archive) were written for the `ticad-interop` tests. They hold no third-party design data and carry the repository's licence. Neither file was saved by EasyEDA.

KiCad 10.0.9 imports both (`kicad-cli pcb import`). `counts.json` holds, under `kicad`, the object counts of those imported boards, taken with `pcbnew`: tracks include copper arcs and exclude vias, zones include rule areas, and outline and texts are board drawings.

ticad's counts of both files equal these. To get them it follows KiCad in three places: a copper `ARC` of the standard edition is a drawing, not a track; a solid region of the standard edition is a zone, whatever its layer; and a fill of a professional edition board is a zone, the multi-layer fill that cuts a hole included (on `Edge.Cuts`).
