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
- **Copper.** Tracks, arcs, vias and pads come back one for one. Pads drawn on an overlay or other non-copper layer stay on that layer.
- **Fills and regions.**
  - Altium Fills come back as Fills, rotation included.
  - Free and component Regions come back as Regions, arc edges included.
- **Polygons.** Polygons come back with their pour settings.
- **Keep-outs.**
  - A keep-out track or arc on a copper layer is imported as a keep-out area of the same shape, with the same restrictions, and comes back as the same track or arc.
  - Tracks and arcs on the Keep-Out layer are imported on the Margin layer and come back as keep-outs on the Keep-Out layer.
- **Internal planes.** Internal planes come back as internal planes, with their nets, pull-back distances and split planes.
  - In ticad, each internal plane is a power layer in its place in the stack.
  - Each split plane is a zone of its net. A split drawn inside another split takes its area from it.
  - Split lines, voids and the board-edge pull-back tracks drawn on a plane are copper keep-outs in ticad. They come back as the same tracks, arcs and fills on the plane.
  - The plane zones follow the board's **PlaneClearance** and **PlaneConnect** rules.
- **Texts.** Designator and comment texts come back. A component's comment becomes the footprint value in ticad.
- **Dimensions.** Linear dimensions come back. Altium redraws their lines, arrows and text itself.
- **Rules.** Design rules come back under their Altium names, including rules ticad cannot translate (written back verbatim). ticad adds no default rules to a board that came from Altium.

Some things are lost or changed. The export report lists each of them:

- **Internal planes.**
  - The split-plane zones are imported unfilled, so the planes connect nothing until you fill them. Run `zone.fill_all` after `import.board` to check connections in ticad.
  - Text on a plane is copper text in ticad, where Altium cuts it out of the plane.
  - A plane with a net but no split plane gets no zone in ticad, so it connects nothing there. The export keeps its net. To connect it in ticad, draw a zone of the net on the plane.
  - Only power layers imported from Altium planes are exported as planes. Other power layers, such as those of a KiCad board, are positive copper, so they are exported as Mid layers.
  - A plane with tracks or copper graphics on it is exported as a Mid layer, because Altium planes cannot carry them.
  - Zones on a plane cannot have their own clearance or connection settings in Altium. They take the board's PlaneClearance and PlaneConnect rules. The export report lists zones whose settings differ from what the import gave them.
  - A keep-out on a plane is exported as a void when it keeps copper pour out. Other keep-outs stay keep-outs.
- **3D bodies.** Only component heights are kept, so Altium shows no 3D bodies.
- **Dimensions.** Altium needs each end of a dimension to sit on the end of a track or line.
  - A dimension whose ends are not on a track or line end is dropped.
  - Angular, radial, leader and centre-mark dimensions are dropped.
- **Component classes.** Component classes are stored on footprints. A class whose members are not on the board, such as a class made by the schematic, is dropped.
- **Polygon pours.** ticad pours polygons with its own fill engine, so the poured regions differ from Altium's. Run **Repour All** in Altium if you need its exact fill.
  - Run `zone.fill_all` before `export.altium` so that the polygons are exported filled.
  - Altium keeps pours a clearance away from keep-outs, where ticad fills up to them. The exported pours are cut back by the clearance that the rules give the polygon.
  - Altium Fills and copper Regions are static copper that the pours keep clear of.
- **Text on copper.** ticad draws Altium texts in its own font. The pour's knock-out around a copper text can be slightly smaller than the text Altium draws, and Altium's DRC then reports a clearance violation.
- **Changed keep-outs.** A keep-out area from an Altium keep-out track or arc whose shape you change in ticad is no longer that track or arc.
  - On the board, it is written as a keep-out Region.
  - In a footprint, it is dropped.
- **UnpouredPolygon rule.** Altium adds this rule itself when it loads the board.
