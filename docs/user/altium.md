# Working with Altium Designer Boards

ticad can import an Altium Designer `.PcbDoc` (binary or ASCII), let you lay out and save the board in ticad's native `.kicad_pcb` format, and export an Altium Designer ASCII `.PcbDoc` that opens in Altium Designer 20 or later with schematic component links intact.

## Round-Trip Workflow

1. **Create and populate the `.PcbDoc` in Altium Designer**
   - In Altium Designer, create an empty `.PcbDoc` in your project and run **Design > Update PCB Document** from your schematic.
   - Save the `.PcbDoc` (binary or PCB ASCII File). Altium writes each component's `UNIQUEID` and `SOURCE*` properties into the board file.

2. **Import the board into ticad**
   - Use **File > Import** or run `import.board` in the command palette / tl:
     ```
     import.board path/to/board.PcbDoc
     ```
   - Optional parameters:
     - `format`: set to `altium` (or omit to auto-detect from the file content).
     - `map`: comma-separated layer mapping overrides (`FOREIGN=NATIVE`, or `FOREIGN=-` to drop a layer).
   - Review the returned translation report for any untranslated rules or approximated items.
   - ticad stores each component's `UNIQUEID` and `SOURCE*` properties as hidden `altium:*` fields, and stores Altium layer names, board properties, and untranslated rules under `altium:*` board properties. These survive saving and reopening in ticad's `.kicad_pcb` format.

3. **Lay out the board in ticad**
   - Place components, route tracks and vias, define pours and rules, and save normally in ticad.
   - Do not delete or rename the hidden `altium:*` identity fields if you want to preserve schematic links.

4. **Export back to Altium ASCII `.PcbDoc`**
   - Use **File > Export** or run `export.altium` in the command palette / tl:
     ```
     export.altium path/to/board_out.PcbDoc
     ```
   - ticad writes an Altium Designer ASCII `.PcbDoc` with the layer stack, board outline, components, pads, tracks, arcs, vias, polygons, net classes, design rules, and the preserved `UNIQUEID` and `SOURCE*` properties. If the board had negative coordinates in ticad, the exporter translates all coordinates into Altium's positive workspace.

5. **Open in Altium Designer and verify component links**
   - Open the exported `.PcbDoc` in Altium Designer 20 or later.
   - Run **Project > Component Links** to confirm that components remain linked to their schematic counterparts by `UNIQUEID` and `SOURCE*` properties without re-linking by designator.
   - If you run **Design > Update PCB Document** or **Update Schematics**, Altium matches parts by their preserved identities.

## What Comes Back and What Does Not

Most of an Altium board comes back as it was:

- **Outline and origin.** The board shape and origin are written back exactly as drawn in Altium.
- **Layers.** The copper layers keep their Altium names. Primitives stay on the mechanical or drill layer they came from.
- **Copper.** Tracks, arcs, vias and pads come back one for one.
- **Fills and regions.**
  - Altium Fills come back as Fills, rotation included.
  - Free and component Regions come back as Regions, arc edges included.
- **Polygons.** Polygons come back with their pour settings.
- **Texts.** Designator and comment texts come back. A component's comment becomes the footprint value in ticad.
- **Dimensions.** Linear dimensions come back. Altium redraws their lines, arrows and text itself.
- **Rules.** Design rules come back under their Altium names, including rules ticad cannot translate (written back verbatim). ticad adds no default rules to a board that came from Altium.

Some things are lost or changed. The export report lists each of them:

- **Internal planes.** ticad has no negative-plane model.
  - Internal planes are imported as signal copper and exported as Mid layers.
  - The plane net and the plane's split lines and voids are not kept.
- **3D bodies.** Only component heights are kept, so Altium shows no 3D bodies.
- **Dimensions.** Altium needs each end of a dimension to sit on the end of a track or line.
  - A dimension whose ends are not on a track or line end is dropped.
  - Angular, radial, leader and centre-mark dimensions are dropped.
- **Component classes.** Component classes are stored on footprints. A class whose members are not on the board, such as a class made by the schematic, is dropped.
- **Polygon pours.** ticad pours polygons with its own fill engine, so the poured regions differ from Altium's. Run **Repour All** in Altium if you need its exact fill.
  - Run `zone.fill_all` before `export.altium` so that the polygons are exported filled.
- **UnpouredPolygon rule.** Altium adds this rule itself when it loads the board.
