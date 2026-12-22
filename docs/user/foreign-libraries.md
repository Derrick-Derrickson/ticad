# Reading PADS and Allegro Libraries in Place

ticad reads PADS and Allegro footprint libraries directly from the library table, with no conversion step. Both readers are read-only: saving to or deleting from such a library is refused, and the file is never written. What a footprint cannot hold is listed in a loss log for that footprint (item, where it appeared in the file, and why).

## PADS decal libraries

Add a library table entry of type `pads` whose URI is a PADS ASCII decal library (the `.d` file written by PADS Layout, which starts with `*PADS-LIBRARY-PCB-DECALS-V9*`). Each decal is listed and loads as a footprint with its pads, outlines, circles, text and reference and value labels. Units (mils, millimetres, decimils, basic units) are converted, the decal origin becomes the footprint origin, and pad rotations and oval and rectangular fingers are kept.

Binary PADS decal libraries are not read: export the library as ASCII from PADS Layout first.

## Allegro package symbols

Add a library table entry of type `allegro` whose URI is a file or a directory.

Allegro stores package symbols in binary `.dra` drawings and `.psm` package symbols, and only Allegro can decode them. **ticad reads the ASCII export of a symbol, not the binary files.** The binary files are still listed, so you can see what a directory holds, but each is marked "needs export": its entry status carries a message, and loading it gives the same message. To make a symbol readable, open it in Allegro, run the `extracta` tool with a view of the symbol's pins and graphics to write it as ASCII, and add the exported file to the library table.

The export is the bang-delimited extract form: a line `A!COLUMN!COLUMN!...!` names the columns and each `S!value!value!...!` line after it is a row. The columns read are listed at the top of `crates/ticad-interop/src/lib_allegro.rs`: pins (`SYM_NAME`, `PIN_NUMBER`, `PIN_X`, `PIN_Y`, pad shape and size, drill) and graphics (`CLASS`, `SUBCLASS`, `GRAPHIC_DATA_NAME`, `GRAPHIC_DATA_1` to `GRAPHIC_DATA_10`), with `DRAWING_UNITS` giving the unit (mils when absent). Silkscreen, assembly, place-bound (courtyard), mask, paste and etch subclasses map to the matching footprint layers; shapes and other graphics are dropped and logged.
