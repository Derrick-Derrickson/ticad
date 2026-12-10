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
   - ticad stores each component's `UNIQUEID` and `SOURCE*` properties as hidden `altium:*` fields. Its other Altium properties (such as `CHANNELOFFSET` and the footprint description) and its 3D bodies are hidden `altium:*` fields too.
   - The footprint reference is the designator shown on the board. In a multi-channel design this is the channel designator (such as `R1_CH2`); the schematic designator stays in `altium:SOURCEDESIGNATOR`.
   - Differential pairs become ticad differential pairs.
   - ticad stores Altium layer names, board properties, untranslated rules, and the Altium properties of each net, differential pair and class (such as `UNIQUEID` and net colour) under `altium:*` board properties.
   - All of these survive saving and reopening in ticad's `.kicad_pcb` format.

3. **Lay out the board in ticad**
   - Place components, route tracks and vias, define pours and rules, and save normally in ticad.
   - Do not delete or rename the hidden `altium:*` identity fields if you want to preserve schematic links.
   - Moving, rotating and flipping a footprint keep its links, and its 3D bodies move with it. Swapping two components' places keeps them too.
   - Replacing a footprint from a library (a netlist update with footprint replacement) keeps the schematic link but drops the old footprint's 3D bodies.
   - A copied footprint carries its original's link. On export, only the first one keeps it; the copy is written as a new component and reported.
   - A footprint added in ticad has no schematic link. The export report lists it, and Altium's **Update PCB Document** proposes removing it unless you add the part to the schematic.

4. **Export back to Altium ASCII `.PcbDoc`**
   - Use **File > Export** or run `export.altium` in the command palette / tl:
     ```
     export.altium path/to/board_out.PcbDoc
     ```
   - ticad writes an Altium Designer ASCII `.PcbDoc` with the layer stack, board outline, components, pads, tracks, arcs, vias, polygons, net and component classes, differential pairs, design rules, 3D bodies, and the preserved `UNIQUEID` and `SOURCE*` properties. If the board had negative coordinates in ticad, the exporter translates all coordinates into Altium's positive workspace.

5. **Put the board back into the Altium project**
   - Close the project's `.PcbDoc` in Altium Designer.
   - Keep a copy of the old `.PcbDoc`, then replace it with the exported file under the same name. The project file (`.PrjPcb`) refers to the board by its file name, so it needs no change. Alternatively, add the exported file to the project and remove the old one from it.
   - Open the project and the board. Altium reads the ASCII file; save it from Altium to store it as a binary `.PcbDoc` again.
   - Run **Project > Component Links** to confirm that components remain linked to their schematic counterparts by `UNIQUEID` and `SOURCE*` properties without re-linking by designator.
   - Run **Design > Update PCB Document** from the schematic. Altium matches parts by their preserved identities and nets by name. For a board that came from this project, the Engineering Change Order lists no component or net to add, remove or rename. Changes made to the schematic since the board was imported appear as usual.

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
- **Texts.** Designator and comment texts come back. A component's comment becomes the footprint value in ticad.
- **Dimensions.** Linear dimensions come back. Altium redraws their lines, arrows and text itself.
- **Rules.** Design rules come back under their Altium names, including rules ticad cannot translate (written back verbatim). ticad adds no default rules to a board that came from Altium.

Some things are lost or changed. The export report lists each of them:

- **Internal planes.** ticad has no negative-plane model.
  - Internal planes are imported as signal copper and exported as Mid layers.
  - The plane net is not kept.
  - Split lines and voids drawn on a plane become copper on the Mid layer, and split-plane polygons are poured as ordinary polygons that can overlap. Altium's DRC reports both. Delete them, or rebuild the planes in Altium.
- **3D bodies.** Extruded 3D bodies come back as they were, and move, rotate and flip with their footprint.
  - ticad does not show them. It uses their height as the footprint height.
  - An ASCII `.PcbDoc` cannot carry embedded STEP models. Bodies that use one come back without the model; the export report names them. Run **Tools > Update From PCB Libraries** in Altium to place the models again.
  - A STEP model on a footprint flipped in ticad may need its orientation fixed in Altium.
- **Dimensions.** Altium needs each end of a dimension to sit on the end of a track or line.
  - A dimension whose ends are not on a track or line end is dropped.
  - Angular, radial, leader and centre-mark dimensions are dropped.
- **Component classes.** Component classes are stored on footprints. A class with no member on the board is dropped. Altium makes its own built-in classes again (such as "All Components").
- **Polygon pours.** ticad pours polygons with its own fill engine, so the poured regions differ from Altium's. Run **Repour All** in Altium if you need its exact fill.
  - Run `zone.fill_all` before `export.altium` so that the polygons are exported filled.
  - Altium keeps pours a clearance away from keep-outs, where ticad fills up to them. The exported pours are cut back by the clearance that the rules give the polygon.
  - Altium Fills and copper Regions are static copper that the pours keep clear of.
- **Text on copper.** ticad draws Altium texts in its own font. The pour's knock-out around a copper text can be slightly smaller than the text Altium draws, and Altium's DRC then reports a clearance violation.
- **Changed keep-outs.** A keep-out area from an Altium keep-out track or arc whose shape you change in ticad is no longer that track or arc.
  - On the board, it is written as a keep-out Region.
  - In a footprint, it is dropped.
- **UnpouredPolygon rule.** Altium adds this rule itself when it loads the board.
