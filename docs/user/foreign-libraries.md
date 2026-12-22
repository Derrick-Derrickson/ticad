# Reading PADS and Allegro Libraries in Place

ticad reads PADS and Allegro footprint libraries directly from the library table, with no conversion step. Both readers are read-only: saving to or deleting from such a library is refused, and the file is never written. What a footprint cannot hold is listed in a loss log for that footprint (item, where it appeared in the file, and why).

## PADS decal libraries

Add a library table entry of type `pads` whose URI is a PADS ASCII decal library (the `.d` file written by PADS Layout, which starts with `*PADS-LIBRARY-PCB-DECALS-V9*`). Each decal is listed and loads as a footprint with its pads, outlines, circles, arcs, text and reference and value labels.

What is read, in the layout of the `*PARTDECAL*` records of the PADS ASCII format:

- **Units.** Each decal names its unit: `I` (mils), `M` (millimetres), `D` (decimils) or `B` (PADS basic units, 38100 to the mil). If the first line of the file contains the word `BASIC` (as in `*PADS-LIBRARY-PCB-DECALS-V9* BASIC`), every length in the file is in basic units whatever the decal says, as in the design files PADS writes with `-BASIC`. The decal origin is the point (0, 0) of the decal's own coordinates; it is not subtracted.
- **Pads.** The terminals give the pin positions, and the pad stack `PAD n` (or the default `PAD 0`) gives the pad: level -2 is the top copper, -1 the inner layers and 0 the bottom copper. Round (`R`), square (`S`), annular (`A`), oval finger (`OF`) and rectangular finger (`RF`, `RC`) shapes are read; a finger is `length` by `size`, turned by its orientation and shifted along its length by its offset. A pad whose stack has copper on the bottom only is a bottom pad. The thermal and anti-pad shapes of plane layers, and the mask and paste levels, are not read (mask and paste openings follow the copper).
- **Holes.** The drill and its plating (`P` plated, `N` not) are on the pad stack line (or the `PAD` line). A drilled pad is through-hole, plated or not; a stack with a drill and no copper size is a hole with a pad as large as the hole. A slotted drill is read as an oval hole.
- **Outlines.** `OPEN`, `CLOSED`, `CIRCLE` (given by the ends of a diameter) and copper pieces are read. An arc line gives the start point, the begin angle and the sweep (both in tenths of a degree, negative is clockwise) and the box of its circle. Levels 0, 1 and 26 are the top silkscreen, 27 the bottom silkscreen, 21 and 22 the assembly layers, 25 and 28 the mask, 29 and 30 the paste, and 18 to 20 the user drawing layers.
- **Labels and text.** The label `Ref.Des.` is the reference and `Part Type` the value (position, height, line width, rotation and justification are kept); other labels are not read. Free text is read onto the layer of its level.

Anything a footprint cannot hold (keep-out pieces, copper cut-outs, an unknown pad shape, a chamfered corner, a piece on a level with no counterpart, other labels) is dropped or drawn in a simpler form, and the loss log of the footprint says which, with the line of the file.

Binary PADS decal libraries are not read: export the library as ASCII from PADS Layout first.

## Allegro package symbols

Add a library table entry of type `allegro` whose URI is a file or a directory.

Allegro stores package symbols in binary `.dra` drawings and `.psm` package symbols, and only Allegro can decode them. **ticad reads the ASCII export of a symbol, not the binary files.** The binary files are still listed, so you can see what a directory holds, but each is marked "needs export": its entry status carries a message, and loading it gives the same message. To make a symbol readable, open it in Allegro, run the `extracta` tool with a view of the symbol's pins and graphics to write it as ASCII, and add the exported file to the library table. Allegro padstack (`.pad`) and board (`.brd`) files in a directory are not symbols and are left out of the list.

The export is the bang-delimited extract form: a line `A!COLUMN!COLUMN!...!` names the columns and each `S!value!value!...!` line after it is a row. The columns read are listed at the top of `crates/ticad-interop/src/lib_allegro.rs`: pins (`SYM_NAME`, `PIN_NUMBER`, `PIN_X`, `PIN_Y`, pad shape and size, drill) and graphics (`CLASS`, `SUBCLASS`, `GRAPHIC_DATA_NAME`, `GRAPHIC_DATA_1` to `GRAPHIC_DATA_10`), with `DRAWING_UNITS` giving the unit (mils when absent). The column layouts follow Cadence's description of the extract views; no extract file written by Allegro itself was available when the reader was written, so the order of the arc columns (`xs ys xe ye xc yc radius direction width`) and of the other graphics is as documented rather than checked against a real file. Silkscreen, assembly, place-bound (courtyard), mask, paste and etch subclasses map to the matching footprint layers; shapes and other graphics are dropped and logged.
