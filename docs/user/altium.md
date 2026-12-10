# Working with Altium Designer Boards

ticad can import an Altium Designer `.PcbDoc` (binary or ASCII) or an Altium CircuitStudio `.CSPcbDoc`, let you lay out and save the board in ticad's native `.kicad_pcb` format, and export an Altium Designer ASCII `.PcbDoc` that opens in Altium Designer 20 or later with schematic component links intact.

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
   - ticad writes an Altium Designer ASCII `.PcbDoc` with the layer stack, board outline, components, pads, tracks, arcs, vias, polygons, net and component classes, differential pairs, design rules, 3D bodies, and the preserved `UNIQUEID` and `SOURCE*` properties. If a board made in ticad has negative coordinates, the exporter translates all coordinates into Altium's positive workspace. A board imported from Altium keeps its coordinates.

5. **Put the board back into the Altium project**
   - Close the project's `.PcbDoc` in Altium Designer.
   - Keep a copy of the old `.PcbDoc`, then replace it with the exported file under the same name. The project file (`.PrjPcb`) refers to the board by its file name, so it needs no change. Alternatively, add the exported file to the project and remove the old one from it.
   - Open the project and the board. Altium reads the ASCII file; save it from Altium to store it as a binary `.PcbDoc` again.
   - Run **Project > Component Links** to confirm that components remain linked to their schematic counterparts by `UNIQUEID` and `SOURCE*` properties without re-linking by designator. If Altium says it failed to match some components by unique identifier, check that it names the same components for the original board; those were not linked before the round trip either.
   - Run **Design > Update PCB Document** from the schematic. Altium matches parts by their preserved identities and nets by name. For a board that came from this project, the Engineering Change Order lists no component or net to add, remove or rename. Changes made to the schematic since the board was imported appear as usual, and so do the differences that Altium already reports for the original board, such as component parameter updates or a component that was not linked.

## What Comes Back and What Does Not

Most of an Altium board comes back as it was:

- **Outline and origin.** The board shape and origin are written back exactly as drawn in Altium, arc edges included.
- **Layers.** The copper layers keep their Altium names. Primitives stay on the mechanical or drill layer they came from, mechanical layers 17 to 32 included. Mechanical layer names ("Top Assembly", "Board Shape") become the names of the layers they map to and go back with them; a name used twice gets the layer number added. Exported mechanical layers are switched on, and those without a name are named after the ticad layer, for example "F.Fab".
- **Copper.** Tracks, arcs, vias and pads come back one for one. Pads drawn on an overlay, paste, solder mask or other non-copper layer stay on that layer. Each side of a via stays tented or open. ticad has one solder mask expansion for all vias, so the open vias get back the most common expansion of the source board (for example 0.03 mm from the hole edge), and the import report says how many vias had another. A pad with its own solder mask or paste expansion keeps it.
- **Fills and regions.**
  - Altium Fills come back as Fills, rotation included.
  - Free and component Regions come back as Regions, arc edges included.
  - A polygon cut-out Region is imported as a rule area that keeps copper pours out, on its copper layer or on all copper layers, and a component's goes to its footprint. It comes back as a polygon cut-out, and so does any rule area that keeps out only pours. ticad has no pours on other layers, so a cut-out on an overlay or mechanical layer is dropped and the import report says so.
- **Polygons.** Polygons come back with their pour settings.
  - Altium's own pour is imported with each polygon. While you do not change the polygon or refill it, it goes back to Altium exactly as Altium poured it.
- **Keep-outs.**
  - A keep-out track or arc on a copper layer is imported as a keep-out area of the same shape, with the same restrictions, and comes back as the same track or arc.
  - Tracks and arcs on the Keep-Out layer are imported on the Margin layer and come back as keep-outs on the Keep-Out layer.
- **Internal planes.** Internal planes come back as internal planes, with their nets, pull-back distances and split planes.
  - In ticad, each internal plane is a power layer in its place in the stack.
  - Each split plane is a zone of its net. A split drawn inside another split takes its area from it.
  - Split lines, voids and the board-edge pull-back tracks drawn on a plane are copper keep-outs in ticad. They come back as the same tracks, arcs and fills on the plane.
  - The plane zones follow the board's **PlaneClearance** and **PlaneConnect** rules.
- **Texts.** Designator and comment texts come back. A component's comment becomes the footprint value in ticad.
- **Dimensions.** Linear and radial dimensions come back. A radial dimension still names its arc, and its leader ends where it did. Altium redraws their lines, arrows and text itself.
- **Unions.** Altium unions (primitives that move and select as one, such as a tuned meander, a drill table or imported graphics) come back as unions with the same members.
  - Each union becomes a ticad group named after the union, so its members move and select together. An Altium length tuning becomes a ticad tuning pattern instead (see below).
  - Edits keep the unions valid. A deleted item leaves its union, a union with nothing left is dropped, and a copied item joins no union. An item you add to a union's group joins the union.
  - Tuning patterns made in ticad, or in KiCad, are exported as unions too.
- **Length tunings.** A binary `.PcbDoc` keeps the settings of each interactive length tuning. ticad reads them into a tuning pattern of the tuned net, with the meander's tracks as its members: the base line, target length, gap, maximum and minimum amplitude, miter size, corner style and one-sided setting.
  - The tolerance is read as the allowed shortfall: the target becomes the maximum length and the target minus the tolerance the minimum.
  - Differential-pair tunings and tunings with arc or rounded corners are not decoded, because no test board has them. They stay plain unions.
  - The complete Altium settings of each tuning and drill table are kept in a hidden `altium:smart_union.*` board property.
- **Differential pairs.** Altium's differential pairs are imported as ticad differential pairs and come back. Pairs that ticad infers from net names are not written.
- **Rules.** Design rules come back under their Altium names, including rules ticad cannot translate (written back verbatim). ticad adds no default rules to a board that came from Altium. A board-wide minimum set to zero, such as a 0 mil solder mask sliver, comes back at zero, so Altium does not add its own default in its place.
  - ticad translates rule scopes that combine queries with `and`, `or`, `not` and brackets, as well as `InComponent` and `HasFootprint`, so its own DRC and pour fills use those rules. `InPolygon` is translated only on boards without static copper regions or fills, because ticad treats those as zones just like pours. Names that contain quotes or the wildcards `*` and `?` are not translated. A translated rule goes back with its scopes exactly as they were written, unless you change its condition in ticad. Scopes that use other queries, such as rooms, pin counts or package types, are not translated: those rules are written back verbatim, and ticad's DRC skips them.
  - A Clearance rule's per-object clearances (for example track to track, or anything to a hole) come back with it while its gap is unchanged. ticad's own DRC checks only the rule's gap, so it can report gaps that Altium allows.

Some things are lost or changed. The export report lists each of them:

- **Internal planes.**
  - The split-plane zones are imported unfilled, so the planes connect nothing until you fill them. Run `zone.fill_all` after `import.board` to check connections in ticad.
  - Text on a plane is copper text in ticad, where Altium cuts it out of the plane.
  - A plane with a net but no split plane gets no zone in ticad, so it connects nothing there. The export keeps its net. To connect it in ticad, draw a zone of the net on the plane.
  - Only power layers imported from Altium planes are exported as planes. Other power layers, such as those of a KiCad board, are positive copper, so they are exported as Mid layers.
  - A plane with tracks or copper graphics on it is exported as a Mid layer, because Altium planes cannot carry them.
  - Zones on a plane cannot have their own clearance or connection settings in Altium. They take the board's PlaneClearance and PlaneConnect rules. The export report lists zones whose settings differ from what the import gave them.
  - A keep-out on a plane is exported as a void when it keeps copper pour out. Other keep-outs stay keep-outs.
- **3D bodies.** Extruded 3D bodies come back as they were, and move, rotate and flip with their footprint.
  - ticad does not show them. It uses their height as the footprint height.
  - An ASCII `.PcbDoc` cannot carry embedded STEP models. Bodies that use one come back without the model; the export report names them. Run **Tools > Update From PCB Libraries** in Altium to place the models again.
  - A STEP model on a footprint flipped in ticad may need its orientation fixed in Altium.
- **Dimensions.** Altium needs each end of a linear dimension to sit on the end of a track or line, and a radius dimension to sit on an arc.
  - A linear dimension whose ends are not on a track or line end is dropped.
  - A radius dimension whose centre and radius are not those of an arc is dropped.
  - Angular, diameter, ordinate, leader and centre-mark dimensions are dropped.
- **Component classes.** Component classes are stored on footprints. A class with no member on the board is dropped. Altium makes its own built-in classes again (such as "All Components").
- **Polygon pours.** A polygon that ticad refills is poured by ticad's own fill engine, so its poured regions differ from Altium's. Run **Repour All** in Altium if you need Altium's exact fill.
  - After changing the board near a pour, run `zone.fill_stale` before `export.altium` to refill only the pours that changed. `zone.fill_all` refills every pour, including those that still have Altium's own pour.
  - Altium keeps pours a clearance away from keep-outs, where ticad fills up to them. Pours that ticad filled are cut back by the clearance that the rules give the polygon.
  - Altium Fills and copper Regions are static copper that the pours keep clear of.
- **Text on copper.** ticad draws Altium texts in its own font, which is narrower than Altium's. Pours that ticad filled are cut back from the box of each copper text in Altium's font, so they keep clear of the text but leave a little more space around it than Altium would.
- **Changed keep-outs.** A keep-out area from an Altium keep-out track or arc whose shape you change in ticad is no longer that track or arc.
  - On the board, it is written as a keep-out Region.
  - In a footprint, it is dropped.
- **Length-tuning settings.** An ASCII `.PcbDoc` cannot carry them, so in Altium a meander comes back as an ordinary union of tracks. Its union is intact, so to change it, re-run **Interactive Length Tuning** on it in Altium. A drill table likewise comes back as a union of lines and texts.
- **UnpouredPolygon rule.** Altium adds this rule itself when it loads the board.
