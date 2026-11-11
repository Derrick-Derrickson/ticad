# Libraries, footprints, 3D/mechanical data and data exchange

Survey basis: KiCad 10 source at `third_party/kicad` (paths relative to that directory); Altium Designer 24/25 documentation; Cadence OrCAD X (Presto) 24.1/25.1 and Allegro X 23.1/24.1/25.1 public pages. Most Cadence pages on cadence.com and community.cadence.com returned HTTP 403 when fetched. Cadence claims therefore rest on search-result text, Cadence resource pages and reseller (EMA) how-tos, and claims I could not confirm are marked "unknown". OrCAD X PCB Designer/Presto runs on the Allegro database and shares Allegro's Padstack Editor; where only the shared engine is documented, OrCAD X is marked "unknown" unless a source says the feature is there.

Common source shorthands, used in the Sources lines:
- KDOC = https://docs.kicad.org/10.0/en/pcbnew/pcbnew.html
- A-PAD = https://www.altium.com/documentation/altium-designer/pcb-pad-properties
- A-LIB = https://www.altium.com/documentation/altium-designer/pcb-libraries
- A-3D = https://www.altium.com/documentation/altium-designer/pcb/3d-view
- A-MCAD = https://www.altium.com/documentation/altium-designer/design-tools-interfacing/mechanical-data-import-export
- A-IF = https://www.altium.com/documentation/altium-designer/design-tools-interfacing
- O-3D = https://ema-eda.com/how-to-page/how-to-use-3d-functionality-in-orcad-x
- AX-231 = https://community.cadence.com/cadence_blogs_8/b/pcb/posts/whats-new-in-allegro-x-pcb-editor-in-release-231

## Footprint editor: pads

### Standard pad shapes
- Statement: The footprint editor shall provide circular, rectangular, oval (obround), rounded-rectangle (corner radius as ratio or absolute), chamfered-rectangle (selectable corners), trapezoidal and octagonal pad shapes.
- Detail: KiCad PAD_SHAPE: circle, rect, oval, trapezoid, roundrect, chamfered rect, custom. Altium: Round, Rectangular, Octagonal, Rounded Rectangle, Chamfered Rectangle, Donut, Custom. Allegro/OrCAD Padstack Editor: circle, square, oblong, rectangle, rounded/chamfered rectangle, octagon, donut, plus shape symbols.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: pcbnew/padstack.h; pcbnew/dialogs/dialog_pad_properties.cpp; A-PAD; https://community.cadence.com/cadence_blogs_8/b/pcb/posts/why-move-up-to-allegro-17-2-2016-new-padstack-editor-more-than-just-a-new-gui-reason-3-of-10

### Custom (primitive-based) pad shapes
- Statement: The footprint editor shall support custom pad shapes built from polygons, lines, arcs, circles and rectangles on top of an anchor pad, and shall let the user convert drawn graphics into a pad and break a custom pad back into graphics.
- Detail: KiCad: custom pads with primitives and an anchor shape, plus Explode Pad / Recombine Pad (`explodePad`, `recombinePad`); the zone-clearance mode can follow the outline or the convex hull. Altium: Custom Shape pads edited by vertex, or created from a Region. Allegro: shape symbols (.ssm) used as pad geometry.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: pcbnew/padstack.h (CUSTOM, CUSTOM_SHAPE_ZONE_MODE); pcbnew/tools/pcb_actions.cpp; A-PAD; https://community.cadence.com/cadence_technology_forums/pcb-design/f/pcb-design/5491/allegro-padstacks-defined-geometry-vs-flash

### Per-layer padstack definition
- Statement: The editor shall allow a pad's copper shape and size to differ per copper layer, in at least three modes: same on all layers, top/inner/bottom, and fully per-layer.
- Detail: KiCad PADSTACK modes: NORMAL, FRONT_INNER_BACK, CUSTOM. Altium: Simple, Top-Middle-Bottom, Full Stack. Allegro Padstack Editor: a Design Layers tab with a row per BEGIN/INTERNAL/END and per named layer.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: pcbnew/padstack.h; A-PAD; AX-231

### Anti-pad, thermal-relief and keepout geometry per layer
- Statement: The padstack shall carry, per copper layer, an optional anti-pad (plane clearance) shape and an optional thermal-relief shape, plus an optional per-layer route keepout, each of which overrides rule-derived defaults.
- Detail: Allegro: per-layer Regular Pad, Thermal Relief, Anti Pad and Keepout columns; thermal pads can be flash symbols (.fsm). KiCad derives anti-pads and thermals from clearance and zone rules, with per-pad overrides. Altium derives them from Power Plane rules plus pad/via templates.
- Found in: KiCad partial; Altium partial; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: https://community.cadence.com/cadence_blogs_8/b/pcb/posts/why-move-up-to-allegro-17-2-2016-new-padstack-editor-more-than-just-a-new-gui-reason-3-of-10; pcbnew/pad.h

### Per-pad thermal relief settings
- Statement: Each pad shall allow overrides of zone connection style (solid, thermal relief, none, inherited), thermal spoke width, thermal gap and spoke angle.
- Detail: KiCad pad properties Connection to Zones, Thermal relief spoke width/gap/angle. Altium sets these with Polygon Connect Style rules scoped to pads. Allegro uses thermal shapes per padstack, or dynamic thermals from shape parameters.
- Found in: KiCad yes; Altium partial; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: pcbnew/dialogs/dialog_pad_properties_base.h; https://www.altium.com/documentation/altium-designer/pcb-plane-rule-polygon-connect-style; AX-231

### Pad type: through-hole, SMD, edge connector, NPTH, aperture-only
- Statement: The editor shall distinguish plated through-hole, SMD, edge-connector, non-plated hole and aperture-only (no copper, e.g. paste or mask opening only) pad types.
- Detail: KiCad pad types PTH, SMD, Edge Connector, NPTH (mechanical), and SMD Aperture (no copper). Altium: Plated checkbox, single-layer pads on any layer. Allegro: Plated/Non-plated drill, plus SMD pads defined by having no drill.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: pcbnew/pad.h; A-PAD

### Drill and slot definition
- Statement: Pads shall support round drills and slotted holes with independent X/Y size, a hole offset from the pad centre, and plating state.
- Detail: KiCad drill shape circle/oblong plus Offset X/Y. Altium: Round, Rectangular and Slot holes, and Copper Offset from the hole centre. Allegro: circle, square, oval slot, rectangle slot, with drill tolerances and drill symbol figure/characters.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: pcbnew/padstack.h (DRILL_PROPS); A-PAD

### Drill symbol and tolerance data
- Statement: Each drilled pad and via shall carry drill tolerance (+/-) and drill-chart symbol attributes that feed the drill table and fabrication drawing.
- Detail: Allegro Padstack Editor Drill tab: drill tolerance, figure, characters, non-standard drill type (laser, plasma, punch, wet/dry etching). KiCad generates drill map symbols automatically. Altium assigns drill symbols in the Drill Table settings.
- Found in: KiCad partial; Altium partial; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: https://community.cadence.com/cadence_technology_forums/pcb-design/f/allegro-x-pcb-editor/57509/how-to-force-pcb-designer-to-update-existing-design-padstacks-with-newly-added-drill-tolerances; pcbnew/exporters/gendrill_writer_base.cpp

### Back-drill, counterbore and countersink in the padstack
- Statement: The padstack shall be able to define back-drilling (top, bottom or both, with diameter and stub/depth) and counterbore/countersink post-machining (diameter, depth, angle) from either side.
- Detail: KiCad 10 PADSTACK: BACKDRILL_MODE (none, bottom, top, both) and POST_MACHINING_PROPS (mode, size, depth, angle). Allegro 23.1: counterbore/countersink defined from the primary or secondary side (Secondary Drill tab), with backdrill setup options. Altium: counterbore/countersink pad holes, which CoDesigner passes to MCAD.
- Found in: KiCad yes; Altium yes; OrCAD X unknown; Allegro X yes
- Priority: should
- Sources: pcbnew/padstack.h; AX-231; https://www.altium.com/documentation/altium-codesigner/new

### Via protection (IPC-4761) properties
- Statement: Padstacks shall record, per side, tenting/covering, plugging, filling and capping so that via protection types (IPC-4761) can be specified and exported.
- Detail: KiCad 10 MASK_LAYER_PROPS has_covering/has_plugging, and DRILL_PROPS is_filled/is_capped. Altium: Tented, plus via types in Pad/Via templates (Fill/Cap). Allegro: via fill/plugging attributes. IPC-2581 can carry these to fabrication.
- Found in: KiCad yes; Altium yes; OrCAD X unknown; Allegro X unknown
- Priority: should
- Sources: pcbnew/padstack.h; https://www.altium.com/documentation/altium-designer/components-libraries/pad-via-templates-libraries

### Solder mask and paste per pad
- Statement: Each pad shall allow solder-mask expansion, paste expansion (absolute and ratio) and mask/paste on-off overrides per outer side, defaulting to board rules when unset.
- Detail: KiCad MASK_LAYER_PROPS (solder_mask_margin, solder_paste_margin, ratio, has_solder_mask, has_solder_paste). Altium: Solder/Paste Mask Expansion (Rule, Manual or Custom Shape, with offset). Allegro: SOLDERMASK/PASTEMASK layers in the padstack; OrCAD X 25.1 allows in-canvas mask edits from the Property panel.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: pcbnew/padstack.h; A-PAD; https://www.ema-eda.com/ema-resources/videos/in-design-pad-editing-in-orcad-x-25-1/

### Custom paste aperture patterns
- Statement: The footprint editor shall allow paste apertures independent of copper pads (e.g. window-pane paste on exposed thermal pads) and shall exclude those apertures from copper connectivity.
- Detail: KiCad: aperture pads or graphics on the paste layer. Altium: Custom Shape mask expansions, or regions on the paste layer. Allegro: paste shapes drawn in the symbol, with null paste in the padstack.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: pcbnew/pad.h; A-PAD; https://community.cadence.com/cadence_technology_forums/pcb-design/f/allegro-x-pcb-editor/43544/how-tomake-a-custom-pastemask-shape

### Pad fabrication property
- Statement: Pads shall carry a fabrication property chosen from at least none, BGA, fiducial (local/global), test point, heatsink, castellated, mechanical and press-fit, and the property shall be honoured by checks and outputs.
- Detail: KiCad PAD_PROP enum: NONE, BGA, FIDUCIAL_GLBL, FIDUCIAL_LOCAL, TESTPOINT, HEATSINK, CASTELLATED, MECHANICAL, PRESSFIT, mapped to Gerber X2 attributes. Altium: Testpoint (fabrication/assembly, top/bottom). A dedicated castellated or fiducial flag is not documented; fiducials are usually separate components. Allegro: testpoint property and fiducial symbols.
- Found in: KiCad yes; Altium partial; OrCAD X unknown; Allegro X partial
- Priority: must
- Sources: pcbnew/padstack.h (PAD_PROP); A-PAD

### Test point designation
- Statement: The editor shall let pads and vias be marked as fabrication and/or assembly test points on a given side, for use in test-point reports and IPC-D-356 export.
- Detail: Altium: Testpoint checkboxes per pad/via, plus the Testpoint Style and Usage rules. KiCad: the TESTPOINT pad property and IPC-D-356 export. Allegro: Testprep (Manufacture > Testprep).
- Found in: KiCad partial; Altium yes; OrCAD X unknown; Allegro X yes
- Priority: should
- Sources: pcbnew/exporters/export_d356.cpp; A-PAD

### Pad number, pin function and pin type
- Statement: Each pad shall have a pad number (alphanumeric, not necessarily unique), and shall be able to hold a pin function name and an electrical pin type taken from the netlist.
- Detail: KiCad PAD number, pin function and pin type (shown on the pad when zoomed in). Altium: Designator plus net from the ECO. Allegro: pin number, with pin name and pin use from the device file.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: pcbnew/pad.h

### Pad-to-die length and delay
- Statement: Pads shall carry an optional pad-to-die (package) length and/or delay that length matching includes.
- Detail: KiCad pad-to-die length and delay (`SetPadToDieLength`, `GetPadToDieDelay`). Altium: Pin Package Length in the footprint pad properties. Allegro: PIN_DELAY property on pins.
- Found in: KiCad yes; Altium yes; OrCAD X unknown; Allegro X yes
- Priority: should
- Sources: pcbnew/pad.h; A-PAD

### Net-tie and jumper pad groups
- Statement: The footprint shall be able to declare groups of pads that are deliberately shorted (net ties) and groups of pads that are internally connected jumpers, so that DRC and netlisting treat them correctly.
- Detail: KiCad: net-tie pad groups (CheckNetTiePadGroups), jumper pad groups, and "duplicate pad numbers are jumpers". Altium: Jumper ID (1-1000) on pads, and the Net Tie component type.
- Found in: KiCad yes; Altium yes; OrCAD X unknown; Allegro X partial
- Priority: should
- Sources: pcbnew/footprint.h (JumperPadGroups); pcbnew/footprint.cpp; A-PAD

### Pad numbering and renumbering tool
- Statement: The footprint editor shall provide an interactive renumbering tool that assigns pad numbers in click order (or by geometric sweep) from a start value, increment and optional prefix.
- Detail: KiCad: Renumber Pads (`enumeratePads`, dialog_enum_pads: first number, increment, prefix). Altium: no dedicated "Renumber Pads" command was found in the docs (Positional Re-Annotate covers free pads). Allegro: pin renumbering in the symbol editor (command name unverified).
- Found in: KiCad yes; Altium unknown; OrCAD X unknown; Allegro X unknown
- Priority: must
- Sources: pcbnew/dialogs/dialog_enum_pads.cpp; pcbnew/tools/pcb_actions.cpp

### Pad arrays
- Statement: The editor shall create linear (grid) and circular arrays of pads with automatic numbering schemes (numeric, alphabetic, BGA-style row/column, skipping I/O/Q/S/X/Z, etc.).
- Detail: KiCad Create Array dialog: grid and circular arrays, with numbering options including the BGA style. Altium: Paste Special > Paste Array. Allegro: Add Pin with rows/columns and pin-number increment.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: pcbnew/dialogs/dialog_create_array.cpp; A-LIB

### Tabular pad editing
- Statement: The footprint editor shall offer a spreadsheet view of all pads (number, position, size, shape, drill, type) for bulk inspection and editing.
- Detail: KiCad 10: Pad Table (`padTable`, dialog_fp_edit_pad_table). OrCAD X HotFix 003: spreadsheet-like pin-location editing in the Presto footprint editor. Altium: PCB List panel.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X unknown
- Priority: should
- Sources: pcbnew/dialogs/dialog_fp_edit_pad_table.cpp; https://resources.pcb.cadence.com/vidyard-all-players-12/orcad-x-feature-new-features-in-presto-footprint-editor

### Default pad properties and push to similar pads
- Statement: The editor shall let the user set default properties for new pads and copy one pad's properties to all similar pads in the footprint or board.
- Detail: KiCad: Default Pad Properties, plus Push Pad Properties to other pads (same shape/type filters). Altium: Find Similar Objects followed by Properties edit. Allegro: padstack replace (Tools > Padstack > Replace).
- Found in: KiCad yes; Altium yes; OrCAD X unknown; Allegro X yes
- Priority: should
- Sources: pcbnew/dialogs/dialog_push_pad_properties.cpp; pcbnew/tools/pcb_actions.cpp

### Unused-layer pad removal
- Statement: The editor shall be able to remove (or keep) the copper annulus of through-hole pads and vias on layers with no connection, per pad or globally.
- Detail: KiCad: Remove Unused Pads (dialog_unused_pad_layers) and UNCONNECTED_LAYER_MODE. Altium: Remove unused pad shapes. Allegro: Unused pad suppression (dynamic).
- Found in: KiCad yes; Altium yes; OrCAD X unknown; Allegro X yes
- Priority: should
- Sources: pcbnew/dialogs/dialog_unused_pad_layers.cpp; pcbnew/padstack.h

## Padstack and via libraries

### Standalone padstack editor
- Statement: The tool shall provide a dedicated padstack editor that creates, edits and previews named padstacks (pad and via) with full layer, drill, mask/paste and post-machining definition.
- Detail: Allegro X/OrCAD X Padstack Editor (.pad files) with Start, Drill, Secondary Drill, Drill Symbol, Drill Offset, Design Layers and Mask Layers tabs, plus a 2D/3D preview. Altium: the Pad/Via Template Editor. KiCad has no standalone padstack objects: padstacks live inside each pad or via.
- Found in: KiCad no; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: https://community.cadence.com/cadence_blogs_8/b/pcb/posts/why-move-up-to-allegro-17-2-2016-new-padstack-editor-more-than-just-a-new-gui-reason-3-of-10; https://www.altium.com/documentation/altium-designer/components-libraries/pad-via-templates-libraries

### Padstack/via template libraries
- Statement: The tool shall store reusable named pad and via definitions in libraries (project or global), shareable across footprints and boards.
- Detail: Altium: *.PvLib Pad Via Library and the Pad Via Library panel, with templates created from pads selected on a PCB. Allegro: padstack library directories on `padpath`. KiCad has none: via sizes are netclass/rule values only.
- Found in: KiCad no; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: https://www.altium.com/documentation/altium-designer/components-libraries/pad-via-templates-libraries

### Padstack library refresh into designs
- Statement: The tool shall update padstacks placed in a board from their library definitions on request, with options to keep local overrides, and shall report what changed.
- Detail: Allegro: Tools > Padstack > Refresh, and Place > Update Symbols with "Update symbol padstacks from library" and "Reset customizable drill data". Altium: templates linked to a library can be updated. KiCad: only by updating whole footprints.
- Found in: KiCad partial; Altium yes; OrCAD X unknown; Allegro X yes
- Priority: should
- Sources: https://community.cadence.com/cadence_technology_forums/pcb-design/f/allegro-x-pcb-editor/59071/allegro-design-17-4-after-revising-pad-stack-what-is-preventing-me-from-updating-the-pad-stack-in-the-design

### Parametric padstack sizing
- Statement: The padstack editor should support parametric definitions (e.g. mask = pad + expansion, anti-pad = drill + clearance) that recompute when the base size changes.
- Detail: OrCAD X Presto: parametric SMD padstacks. KiCad: rule-derived mask/paste and clearance values. Altium: Rule-based expansions.
- Found in: KiCad partial; Altium partial; OrCAD X yes; Allegro X unknown
- Priority: could
- Sources: https://resources.pcb.cadence.com/vidyard-all-players-12/orcad-x-feature-new-features-in-presto-footprint-editor

### Padstack search and preview when adding pins
- Statement: When adding a pin in the footprint editor, the user shall be able to search existing padstacks (library and in-design) with a preview.
- Detail: OrCAD X: "Add Pin using Search" in the floating toolbar, with padstack preview. Altium: template selection in the pad properties.
- Found in: KiCad no; Altium yes; OrCAD X yes; Allegro X unknown
- Priority: could
- Sources: https://resources.pcb.cadence.com/vidyard-all-players-12/orcad-x-feature-new-features-in-presto-footprint-editor

### Microvia and laser drill padstacks
- Statement: Via padstacks shall support blind, buried and microvia (laser) definitions with start/end layers, including slotted microvias where fabrication allows.
- Detail: KiCad: via types through, blind, buried, micro, with layer pairs. Allegro 23.1: oval/rectangular slots for microvia padstacks, and drilled holes/slots before plating. Altium: via templates with a layer span.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: pcbnew/pcb_track.h; AX-231

## Footprint editor: graphics, text, properties and checks

### Footprint layer semantics
- Statement: Footprints shall support drawing on copper, silkscreen, fabrication/assembly, courtyard, mask, paste, adhesive and user/mechanical layers, with top/bottom layer pairs that swap when the footprint is flipped.
- Detail: KiCad: F/B layer pairs (Silk, Fab, CrtYd, Mask, Paste, Adhesive) and User layers. Altium: component layer pairs typed Assembly, Courtyard, 3D Body, Designator, Value, Glue Points, Component Outline and so on, with unlimited mechanical layers. Allegro: classes/subclasses (PACKAGE GEOMETRY/ASSEMBLY_TOP, PLACE_BOUND_TOP, SILKSCREEN_TOP, DFA_BOUND_TOP).
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: include/layer_ids.h; https://www.altium.com/documentation/altium-designer/mechanical-layers

### Courtyard / place bound
- Statement: Footprints shall carry a courtyard (place bound) outline per side, used for overlap checks, with an option to generate one automatically when missing.
- Detail: KiCad: F/B.CrtYd, with DRC for missing, malformed and overlapping courtyards and an "allow missing courtyard" attribute. Allegro: PLACE_BOUND_TOP is auto-created since 17.2 ("Auto Create Place Bound"); DFA_BOUND is used for DFA. Altium: Courtyard layer type, used for collision checks when there is no 3D body.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: pcbnew/drc/drc_test_provider_courtyard_clearance.cpp; https://community.cadence.com/cadence_technology_forums/pcb-design/f/allegro-x-pcb-editor/58392/auto-placebound-of-footprints

### Component height on outlines
- Statement: Footprints shall carry a component height (min/max), optionally per outline region, for use in height-limit rules, IDF/IDX export and 3D placeholders.
- Detail: Allegro: PACKAGE_HEIGHT_MAX/MIN properties on place-bound shapes. Altium: 3D body Overall Height and Standoff. KiCad: no explicit height property; height comes from the 3D model only.
- Found in: KiCad no; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: https://community.cadence.com/cadence_technology_forums/pcb-design/f/allegro-x-pcb-editor/30988/how-to-extract-over-thousands-of-symbol-s-subclass-with-skill; https://altium.com/documentation/altium-designer/3d-bodies

### Graphic primitives in footprints
- Statement: The footprint editor shall provide lines, arcs, circles, rectangles, polygons, Bezier curves, filled shapes, dimensions, reference points and tables, with snapping and constraints identical to the board editor.
- Detail: KiCad uses the board editor's shape tools in the footprint editor (PCB_SHAPE incl. Bezier, PCB_TABLE, dimensions; `placePoint` in 10). Altium: the same primitives as the PCB editor. Presto: the footprint editor shares the layout UI.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: pcbnew/pcb_shape.h; pcbnew/tools/pcb_actions.cpp; https://resources.pcb.cadence.com/vidyard-all-players-12/orcad-x-feature-new-features-in-presto-footprint-editor

### Footprint copper zones and keepouts
- Statement: Footprints shall be able to contain copper zones and rule areas (keepouts) that move with the footprint and act on the board.
- Detail: KiCad: footprint zones and rule areas (keepout tracks/vias/pads/zones/footprints). Altium: polygons and keepout primitives in footprints. Allegro: ROUTE KEEPOUT/VIA KEEPOUT shapes in package symbols.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: pcbnew/zone.h; KDOC

### Text fields and variables
- Statement: Footprints shall have reference and value fields plus arbitrary user fields, each with independent layer, position, size, visibility and text variables (e.g. `${REFERENCE}`) that resolve on the board.
- Detail: KiCad: Reference, Value, Datasheet, Description and user fields, with text variables; text can sit on Fab layers (`${REFERENCE}` on F.Fab). Altium: designator/comment strings and special strings (.Designator) on any layer. Allegro: REFDES and other labels on ASSEMBLY/SILKSCREEN subclasses.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: pcbnew/footprint.h; pcbnew/pcb_field.h

### Text and font support
- Statement: Footprint and board text shall support a stroke font and system TrueType/OpenType fonts, with bold, italic, mirrored, knockout and keep-upright options.
- Detail: KiCad: stroke and outline (system) fonts, knockout, keep-upright. Altium: Stroke, TrueType and Barcode text. OrCAD X 25.1 added OpenType/TrueType on the canvas.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X unknown
- Priority: must
- Sources: common/font/; https://community.cadence.com/cadence_blogs_8/b/pcb/posts/cadence-orcad-x-and-allegro-x-25-1-is-now-available

### Barcode and QR code objects
- Statement: The editor shall place barcode and QR-code objects whose content may come from text variables.
- Detail: KiCad 10: `placeBarcode`, plus QR-code and USS-39 footprint wizards. Altium: Barcode text (Code 39/128). Allegro: unknown.
- Found in: KiCad yes; Altium yes; OrCAD X unknown; Allegro X unknown
- Priority: could
- Sources: pcbnew/tools/pcb_actions.cpp; scripting/plugins/qrcode_footprint_wizard.py

### Footprint attributes
- Statement: Footprints shall carry attributes for mount type (SMD, through-hole, other), exclude from position files, exclude from BOM, not-in-netlist (board-only), do-not-populate, allow-missing-courtyard and allow-solder-mask-bridges.
- Detail: KiCad FP_ flags: THROUGH_HOLE, SMD, EXCLUDE_FROM_POS_FILES, EXCLUDE_FROM_BOM, BOARD_ONLY, DNP, plus allow missing courtyard and allow soldermask bridges. Altium: Component Type (Standard, Mechanical, Graphical, Net Tie, Standard No BOM, Jumper). Allegro: symbol properties.
- Found in: KiCad yes; Altium yes; OrCAD X unknown; Allegro X partial
- Priority: must
- Sources: pcbnew/footprint.h

### Footprint description and keywords
- Statement: Footprints shall store a description, keywords and a datasheet/documentation link that are searchable in library browsers.
- Detail: KiCad: Description and Keywords, searched in the footprint chooser. Altium: Description, Height and Type in the footprint properties. Allegro: symbol text properties.
- Found in: KiCad yes; Altium yes; OrCAD X unknown; Allegro X partial
- Priority: must
- Sources: pcbnew/footprint.h; A-LIB

### Footprint-level clearance and connection overrides
- Statement: Footprints shall allow local overrides of copper clearance, mask/paste margins and zone connection that apply to all their pads unless a pad overrides them.
- Detail: KiCad footprint properties Clearance Overrides and Settings tab. Altium: rule scoping by component or footprint (InComponent). Allegro: constraint regions and properties.
- Found in: KiCad yes; Altium partial; OrCAD X unknown; Allegro X partial
- Priority: should
- Sources: pcbnew/dialogs/dialog_footprint_properties_fp_editor.cpp

### Footprint-private layers and component classes
- Statement: Footprints shall support private layers (graphics visible only in the footprint editor) and an optional component class used by rules.
- Detail: KiCad: Private Layers in the footprint properties, plus component classes (KiCad 9+) usable in custom rules. Altium: component classes on the board.
- Found in: KiCad yes; Altium partial; OrCAD X unknown; Allegro X unknown
- Priority: could
- Sources: pcbnew/footprint.h

### Footprint checker
- Statement: The footprint editor shall run a footprint check that reports at least: missing/malformed courtyard, overlapping or shorting pads, pad issues (drill larger than pad, missing mask/paste, SMD on inner layers), clipped silkscreen, invalid net-tie groups, and attribute inconsistencies, each with a jump-to-location marker.
- Detail: KiCad Footprint Checker (CheckFootprintAttributes, CheckPads, CheckShortingPads, CheckNetTies, CheckNetTiePadGroups, CheckClippedSilk; colocated or too-close holes). Altium: Reports > Component Rule Check (.ERR: duplicate primitives, missing pad designators, floating copper, unconnected/short circuits). Allegro: Database check / dbdoctor.
- Found in: KiCad yes; Altium yes; OrCAD X unknown; Allegro X partial
- Priority: must
- Sources: pcbnew/dialogs/dialog_footprint_checker.cpp; pcbnew/footprint.cpp; A-LIB

### Library-wide quality checks and reports
- Statement: The tool shall batch-check an entire footprint library against configurable library rules (e.g. silk-to-pad clearance, courtyard margins, naming) and produce a report.
- Detail: Altium: Component Rule Check run on the whole library, Library Report (HTML/Word) and Library List. KiCad: CLI `fp upgrade`/`fp export svg`, with checks run per footprint in the GUI; the KiCad Library Convention checker is an external script. Allegro Pulse: library checking.
- Found in: KiCad partial; Altium yes; OrCAD X unknown; Allegro X yes
- Priority: should
- Sources: kicad/cli/command_fp_upgrade.cpp; A-LIB; https://www.ema-eda.com/wp-content/uploads/2024/04/allegro-pulse-ds.pdf

### Footprint text and graphics cleanup
- Statement: The footprint editor shall provide a cleanup tool that merges collinear lines, removes duplicate items and converts line chains to polygons.
- Detail: KiCad: Cleanup Graphics (dialog_cleanup_graphics). Altium: Tools > Remove duplicate primitives (via Component Rule Check). Allegro: unknown.
- Found in: KiCad yes; Altium partial; OrCAD X unknown; Allegro X unknown
- Priority: could
- Sources: pcbnew/dialogs/dialog_cleanup_graphics.cpp

### Footprint repair
- Statement: The tool shall detect and repair corrupt or inconsistent footprint data (duplicate UUIDs, invalid layers) in boards and libraries.
- Detail: KiCad: Repair Footprint and Repair Board (`repairFootprint`, `repairBoard`). Allegro: DBDoctor. Altium: unknown.
- Found in: KiCad yes; Altium unknown; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: pcbnew/tools/pcb_actions.cpp; https://community.cadence.com/cadence_technology_forums/pcb-design/f/allegro-x-pcb-editor/58598/how-do-you-use-allegro_uprev-to-update-dra-padstacks-etc-i-need-to-update-my-library-and-using-dbdoctor-is-a-little-tedious

### Footprint anchor and origin tools
- Statement: The footprint editor shall let the user move the footprint anchor/origin to a chosen point (e.g. pad 1, centroid, pick-and-place centre) without moving the geometry.
- Detail: KiCad: Move Anchor / Set footprint anchor. Altium: Edit > Set Reference (Pin 1, Center, Location). Allegro: Setup > Change Drawing Origin.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: pcbnew/tools/footprint_editor_control.cpp; A-LIB

### Mechanical, format and non-electrical symbols
- Statement: The library shall support non-electrical footprints (mechanical parts, mounting holes, logos, drawing formats/title blocks, board outline templates) that need not appear in the netlist.
- Detail: Allegro: mechanical symbols (.bsm, which can hold the board outline and keepouts), format symbols (.osm) and shape/flash symbols. Altium: Mechanical/Graphical component types. KiCad: board-only footprints, drawing sheets and design blocks.
- Found in: KiCad partial; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: https://community.cadence.com/cadence_technology_forums/f/pcb-design/10684/place_bound_top-vs-dfa_bound_top-vs-package_keepout_top; pcbnew/footprint.h

## Footprint generators and wizards

### IPC-7351 land-pattern calculator
- Statement: The tool shall generate land patterns from package dimensions (body, lead span, terminal size with tolerances) using IPC-7351 formulas with selectable density level (most/nominal/least), including pads, courtyard, silkscreen, assembly outline and naming.
- Detail: Altium: IPC Compliant Footprint Wizard (IPC-7351, needs the IPC Footprint Generator extension). OrCAD X 24.1: File > New > Template Based Footprint, with IPC-A/B/C density, producing footprint, padstacks and 3D model. Allegro: ECAD-MCAD Library Creator (IPC-7351 with custom rules). KiCad's bundled Python wizards are not IPC-formula driven.
- Found in: KiCad no; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: A-LIB; https://www.ema-eda.com/how-to-page/how-to-create-pcb-footprints-from-a-template-in-orcad-x-presto; https://www.cadence.com/en_US/home/resources/datasheets/allegro-ecad-mcad-library-creator-ds.html

### Package-family generators
- Statement: The tool shall provide parametric generators for at least chip (R/C/L), SOT, SOIC/SSOP/TSSOP, QFP, QFN/DFN with exposed pad, BGA (full, perimeter, depopulated), PGA, DIP/SIP, pin headers/connectors and FPC connectors.
- Detail: KiCad Footprint Wizards: BGA, QFN, QFP, SDIP, ZIP, FPC, circular pad array, microMatch connectors. Altium Footprint Wizard: BGA, BQFP, CFP, chip, DIP, LCC, PGA, QUAD, SBGA, SOP, SPGA, edge connectors. OrCAD X: "hundreds" of package templates. Allegro Library Creator: package templates.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: scripting/plugins/*.py; pcbnew/footprint_wizard.cpp; A-LIB

### Batch footprint generation from tables
- Statement: The tool shall generate many footprints in one run from a table (CSV/spreadsheet) of package dimensions, writing them to a chosen library and producing a report.
- Detail: Altium: Tools > IPC Compliant Footprints Batch Generator (Excel/CSV templates, output to one library, one library per file or one per footprint, plus an HTML report). KiCad: no GUI batch, though scripting is possible.
- Found in: KiCad partial; Altium yes; OrCAD X unknown; Allegro X unknown
- Priority: could
- Sources: A-LIB

### Scriptable footprint wizard API
- Statement: The tool shall expose a documented plug-in API for user-written footprint generators that present parameters in a GUI and preview the result live.
- Detail: KiCad: Python FootprintWizardBase with parameter pages in the Footprint Wizard frame. Altium: script-based (DelphiScript). Allegro: SKILL.
- Found in: KiCad yes; Altium partial; OrCAD X unknown; Allegro X partial
- Priority: should
- Sources: scripting/plugins/FootprintWizardBase.py; pcbnew/footprint_wizard_frame.cpp

### Special-purpose generators (touch, antennas, logos)
- Statement: The tool should include generators for capacitive touch buttons/sliders/wheels and similar algorithmic copper patterns.
- Detail: KiCad wizards: mutualcap button, touch slider, scroll wheel. Others: unknown.
- Found in: KiCad yes; Altium unknown; OrCAD X unknown; Allegro X unknown
- Priority: could
- Sources: scripting/plugins/touch_slider_wizard.py; scripting/plugins/scrollwheel_wizard.py

### Footprint from 3D model
- Statement: The tool should be able to derive a footprint (pads, outlines, courtyard) from an imported STEP model of the part.
- Detail: Allegro ECAD-MCAD Library Creator: "Footprint creation using a STEP model". Others: no.
- Found in: KiCad no; Altium no; OrCAD X unknown; Allegro X yes
- Priority: could
- Sources: https://community.cadence.com/cadence_blogs_8/b/pcb/posts/boardsurfers-footprint-creation-using-a-step-model-in-library-creator

### Generated 3D model with footprint
- Statement: Land-pattern generators shall optionally produce a matching parametric 3D body (STEP or simple primitive) aligned to the footprint.
- Detail: Altium IPC wizard: generates STEP or extruded 3D bodies. OrCAD X template generator: footprint plus 3D model. Allegro Library Creator: exports .dra, padstacks and STEP. KiCad wizards generate no 3D model.
- Found in: KiCad no; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: A-LIB; https://www.ema-eda.com/ema-resources/videos/orcad-x-24-1-template-based-footprint-wizard

## Library management

### Global and project library tables
- Statement: The tool shall resolve footprint libraries through a global table and a per-project table, each entry having a nickname, URI/path (with environment-variable substitution), format, options, description and enabled/visible flags, with project entries taking precedence.
- Detail: KiCad: fp-lib-table (global/project), library nicknames, `${KICAD10_FOOTPRINT_DIR}` and `${KIPRJMOD}`, plugin type per row, enable/visible. Altium: Available File-based Libraries (Project, Installed, Search Path). Allegro: `psmpath`/`padpath` search paths in user preferences.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: common/libraries/library_table.cpp; pcbnew/dialogs/panel_fp_lib_table.cpp

### Library-qualified footprint identity
- Statement: Every placed footprint shall record the library identifier (library nickname and item name, and a revision for managed libraries) it came from.
- Detail: KiCad: LIB_ID "lib:footprint". Altium: footprint name plus library reference (or Workspace item revision). Allegro: symbol name resolved on psmpath.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: include/lib_id.h

### Library browser with preview
- Statement: The tool shall provide a library browser that lists libraries and footprints in a tree, with a live 2D footprint preview, 3D preview and the footprint's metadata.
- Detail: KiCad: Footprint Library Browser plus Footprint Chooser (2D and 3D preview). Altium: Components panel and PCB Library panel with a 3D preview. OrCAD X: Component Explorer.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X partial
- Priority: must
- Sources: pcbnew/fp_tree_model_adapter.cpp; pcbnew/footprint_preview_panel.cpp; https://ema-eda.com/how-to-page/how-to-use-unified-search-in-orcad-capture

### Search and filtering
- Statement: The library browser shall search names, descriptions and keywords with wildcard/regex and shall filter by library, pad count and the symbol's footprint filters.
- Detail: KiCad Footprint Chooser: keyword search plus filters by pin count, footprint filter patterns from the symbol, and library. Altium Components panel: parametric filters and a Lifecycle filter. OrCAD: Unified Search.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X unknown
- Priority: must
- Sources: pcbnew/fp_tree_model_adapter.cpp; https://www.altium.com/documentation/altium-designer/components-libraries/searching-manufacturer-parts

### Favourites and recently used
- Statement: The library browser shall keep pinned/favourite libraries and a recently used footprints list.
- Detail: KiCad: Pin library, plus "Recently Used" in the chooser tree. Altium: Favorites in the Components panel.
- Found in: KiCad yes; Altium yes; OrCAD X unknown; Allegro X unknown
- Priority: should
- Sources: common/lib_tree_model_adapter.cpp

### Library editing operations
- Statement: The library manager shall create, rename, copy, move, delete and save-as libraries and footprints, including cut/copy/paste of footprints between libraries.
- Detail: KiCad Footprint Editor library tree: New/Add/Save As Library, Cut/Copy/Paste/Duplicate/Delete footprint. Altium: PCB Library panel operations. Allegro: per-file .dra/.psm management.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: pcbnew/tools/footprint_editor_control.cpp

### Library from board (extract footprints)
- Statement: The tool shall export all footprints used on a board (or a selection) into a new or existing library.
- Detail: KiCad: Export Footprints to Library / Export Footprints to New Library (`exportFootprints`). Altium: Design > Make PCB Library, and Make Integrated Library. Allegro: File > Export > Libraries. OrCAD X 25.1: "Extract libraries directly from existing designs".
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: pcbnew/tools/pcb_actions.cpp; https://community.cadence.com/cadence_blogs_8/b/pcb/posts/cadence-orcad-x-and-allegro-x-25-1-is-now-available

### Edit board footprint in library editor
- Statement: The user shall be able to open a placed footprint in the footprint editor, edit it, and either save it to the library or write it back into the board only.
- Detail: KiCad: Edit Footprint (board copy) and Edit Library Footprint (`editLibFpInFpEditor`), with "Update footprint on board" or "Save to library". Altium: Tools > Update PCB with Current Footprint. Allegro: Edit Symbol from the board, then Place > Update Symbols.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: pcbnew/tools/pcb_actions.cpp; A-LIB

### Read foreign library formats in place
- Statement: The library table shall accept libraries in other tools' native formats (read-only at least) so that footprints can be browsed and placed without conversion.
- Detail: KiCad fp-lib-table plugin types: KiCad, Legacy, Altium (.PcbLib, including CircuitStudio/CircuitMaker), Eagle (.lbr), EasyEDA/EasyEDA Pro, gEDA. Altium: Library Importer converts to Workspace/file libraries rather than reading them in place.
- Found in: KiCad yes; Altium partial; OrCAD X unknown; Allegro X no
- Priority: should
- Sources: pcbnew/pcb_io/pcb_io_mgr.h; pcbnew/footprint_library_adapter.cpp

### Library format upgrade and migration
- Statement: The tool shall batch-upgrade libraries from older file-format versions and migrate libraries from other tools with a log of losses.
- Detail: KiCad CLI `kicad-cli fp upgrade`, and `pcb upgrade`. Altium: Library Importer / Library Migrator to Workspace. Allegro: `allegro_uprev`. OrCAD X: PADS Library translator.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: kicad/cli/command_fp_upgrade.cpp; https://www.altium.com/documentation/altium-designer/migrating-existing-libraries-to-connected-workspace

### Library documentation output
- Statement: The tool shall export footprint images (SVG/PDF) and library reports for documentation and review.
- Detail: KiCad CLI `fp export svg`. Altium: Library Report (HTML/Word) and per-footprint .CMP report.
- Found in: KiCad yes; Altium yes; OrCAD X unknown; Allegro X unknown
- Priority: could
- Sources: kicad/cli/command_fp_export_svg.cpp; A-LIB

### Command-line library access
- Statement: Library operations (upgrade, export, check) shall be scriptable from a command line and an API without the GUI.
- Detail: KiCad: kicad-cli fp commands plus the Python/IPC API. Allegro: SKILL and batch utilities. Altium: scripting inside the application only.
- Found in: KiCad yes; Altium partial; OrCAD X unknown; Allegro X yes
- Priority: should
- Sources: kicad/cli/command_fp.h

### Library change notification
- Statement: The library browser shall detect external changes to library files and reload them without restarting.
- Detail: KiCad: library tables are reloaded and `MAIL_RELOAD_LIB` is sent between frames. Altium: linked 3D models warn when the source file changes.
- Found in: KiCad yes; Altium yes; OrCAD X unknown; Allegro X unknown
- Priority: should
- Sources: include/mail_type.h

## Managed libraries, lifecycle and part data

### Managed (server or cloud) component libraries
- Statement: The tool shall support a managed library server in which footprints, 3D models and component definitions are stored as versioned items with check-out/check-in or publish semantics.
- Detail: Altium: Workspace libraries (Altium 365 / Enterprise Server), with items, revisions and Explorer panel. OrCAD X: OnCloud Workspaces (check-out locks, Publish creates a version). Allegro: Pulse/EDM library management. KiCad 10: remote providers and HTTP libraries (read access to remote part data), with no server-side versioning.
- Found in: KiCad partial; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: common/remote_provider_client.cpp; common/http_lib/; https://resources.pcb.cadence.com/blog/orcad-x-oncloud-workspaces; https://www.ema-eda.com/wp-content/uploads/2024/04/allegro-pulse-ds.pdf

### Database-backed libraries
- Statement: The tool shall be able to source component records (part number, parameters, footprint link, 3D link) from an external database or HTTP service via a documented, vendor-neutral connector.
- Detail: KiCad: database libraries (ODBC) and HTTP libraries (symbol side, linking to footprints). Altium: Database libraries (DbLib/SVNDbLib) and Custom Database Parts Provider. OrCAD: CIS database.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: common/http_lib/; https://www.altium.com/documentation/altium-designer/components-libraries/searching-manufacturer-parts

### Item revisions and history
- Statement: Managed library items shall have immutable revisions with history, and designs shall reference a specific revision.
- Detail: Altium: item revisions, with the Explorer panel showing history; designs reference revisions. OrCAD X OnCloud: version history and restore of components and projects. KiCad: no built-in revisions; users rely on Git.
- Found in: KiCad no; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: https://www.altium.com/documentation/altium-designer/managing-workspace-item-revision-lifecycle; https://resources.pcb.cadence.com/blog/orcad-x-oncloud-workspaces

### Lifecycle states
- Statement: Managed items shall carry configurable lifecycle states (e.g. new, in design, released, deprecated, obsolete), and the tool shall be able to block or warn about use of disallowed states in a design or release.
- Detail: Altium: lifecycle definitions with promote/rollback, a state may be blocked from use, and Component State Checking at release. Allegro EDM: Database Editor lifecycle states. OrCAD X: marketing mentions "Component lifecycle management".
- Found in: KiCad no; Altium yes; OrCAD X unknown; Allegro X yes
- Priority: should
- Sources: https://www.altium.com/documentation/altium-designer/managing-workspace-item-revision-lifecycle; https://newstaging.cadence.com/content/dam/cadence-www/global/en_US/documents/tools/pcb-design-analysis/allegro-edm-ds.pdf

### Where-used query
- Statement: The tool shall report where a footprint, padstack or 3D model is used: in which components, libraries and boards (with revisions).
- Detail: Altium: Where-used tab in the Explorer panel, plus Where Used in the Altium 365 web view. Allegro/OrCAD: unknown. KiCad: Footprint Associations shows the library link for placed parts only.
- Found in: KiCad partial; Altium yes; OrCAD X unknown; Allegro X unknown
- Priority: should
- Sources: https://www.altium.com/documentation/altium-designer/managing-workspace-item-revision-lifecycle; pcbnew/dialogs/dialog_footprint_associations.cpp

### Access control on shared libraries
- Statement: Shared libraries shall support per-user or per-role read/write permissions and edit locking.
- Detail: OrCAD X OnCloud: check-out lock with admin override, plus access control and data residency (24.1). Altium Workspace: sharing permissions.
- Found in: KiCad no; Altium yes; OrCAD X yes; Allegro X unknown
- Priority: could
- Sources: https://resources.pcb.cadence.com/blog/orcad-x-oncloud-workspaces

### Parametric component data
- Statement: Components shall carry arbitrary typed parameters (value, tolerance, rating, manufacturer, MPN, etc.) that can be shown in the board, filtered in the browser and exported in BOMs.
- Detail: KiCad: footprint fields mirrored from the symbol. Altium: component parameters and parametric search. OrCAD CIS: database parameters.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: pcbnew/footprint.h; https://www.altium.com/documentation/altium-designer/components-libraries/searching-manufacturer-parts

### Supplier data and part chooser (vendor-neutral)
- Statement: The tool shall offer a part-search panel backed by pluggable, user-configurable content providers that return parametrics, lifecycle, availability and downloadable footprints/3D models, without depending on any single supplier.
- Detail: Altium: Manufacturer Part Search panel (Altium Parts Provider or Custom Database Parts Provider; lifecycle, stock/price, Alternatives, Save to Workspace). OrCAD X: Unified Search, with several content providers and Live BOM (cloud). KiCad 10: remote provider client with a configurable `api_base_url` and parts endpoint template.
- Found in: KiCad partial; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: common/remote_provider_client.cpp; https://www.altium.com/documentation/altium-designer/components-libraries/searching-manufacturer-parts; https://ema-eda.com/how-to-page/how-to-use-unified-search-in-orcad-capture

### Alternate parts
- Statement: Components shall support alternate/approved manufacturer parts (part choices) sharing the same footprint.
- Detail: Altium: Part Choices. OrCAD CIS: alternate parts. KiCad: user fields only.
- Found in: KiCad partial; Altium yes; OrCAD X yes; Allegro X unknown
- Priority: could
- Sources: https://www.altium.com/documentation/altium-designer/components-libraries/searching-manufacturer-parts

### Import downloaded vendor library packages
- Statement: The tool shall import third-party downloaded library packages (footprint plus 3D model plus metadata) into a chosen library in one action.
- Detail: KiCad: Import Footprint (`importFootprint`), drag-and-drop footprint import (`ddImportFootprint`), and footprint import reconciliation (footprint_import_reconciler). Altium: Download as File Library / Save to Workspace. OrCAD: Place from content providers.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X unknown
- Priority: should
- Sources: pcbnew/footprint_import_reconciler.cpp; pcbnew/tools/pcb_actions.cpp

## Library-to-board synchronisation

### Update footprints from library
- Statement: The board editor shall update selected or all placed footprints from their current library versions, with options to keep or reset text positions/content/effects/layers, fabrication attributes, clearance overrides and 3D models, and to remove items no longer in the library footprint.
- Detail: KiCad: Update Footprints from Library (dialog_exchange_footprints: remove extra, reset text layers/effects/positions/content, reset fabrication attributes, clearance overrides, 3D models). Altium: Tools > Update From PCB Libraries (Accept Changes, Generate ECO). Allegro: Place > Update Symbols (ignore FIXED, update padstacks, reset drill data).
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: pcbnew/dialogs/dialog_exchange_footprints.cpp; https://www.altium.com/documentation/altium-designer/workspacemanager-dlg-pcblibupdateformupdate-from-pcb-libraries-ad

### Compare board footprint with library
- Statement: The tool shall compare a placed footprint against its library source and list each geometric or property difference within a tolerance before any update.
- Detail: KiCad: Compare Footprint with Library (`diffFootprint`, with highlight). Altium: Update From PCB Libraries, with a Match column, Difference Details and a Footprint Comparison Report (also an OutJob). Allegro: unknown.
- Found in: KiCad yes; Altium yes; OrCAD X unknown; Allegro X unknown
- Priority: must
- Sources: pcbnew/tools/board_inspection_tool.cpp; pcbnew/tools/pcb_actions.cpp

### Library-modified indication
- Statement: The board editor shall flag placed footprints that differ from their library source, e.g. in DRC or the properties panel.
- Detail: KiCad DRC: "Footprint doesn't match copy in library" (lib_footprint_mismatch) and "Footprint not found in libraries". Altium: Update From PCB Libraries match status.
- Found in: KiCad yes; Altium yes; OrCAD X unknown; Allegro X unknown
- Priority: should
- Sources: pcbnew/drc/drc_test_provider_library_parity.cpp

### Change footprint (swap to a different footprint)
- Statement: The board editor shall replace a footprint with a different library footprint for one part, parts with the same value, or parts with the same current footprint, preserving position, orientation, side, nets and selected field data.
- Detail: KiCad: Change Footprints (`changeFootprints`) with match by reference, value or library ID. Altium: change Footprint in the component properties, or through the ECO from the schematic. Allegro: Place > Replace symbol (unknown name).
- Found in: KiCad yes; Altium yes; OrCAD X unknown; Allegro X yes
- Priority: must
- Sources: pcbnew/dialogs/dialog_exchange_footprints.cpp

### Push footprint edits from board to library
- Statement: A footprint edited in the board shall be savable back to its library (or a new library item), with the other instances updatable afterwards.
- Detail: KiCad: Save to library from the board-footprint editor. Altium: Update PCB With Current/All Footprints. Allegro: Edit Symbol, save .dra, then Update Symbols.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: pcbnew/tools/footprint_editor_control.cpp; A-LIB

### Footprint associations report
- Statement: The tool shall report, for every placed footprint, its source library ID, its schematic symbol link and whether it matches the library.
- Detail: KiCad: Show Footprint Associations (`showFootprintAssociations`, dialog_footprint_associations) and export_footprint_associations. Altium: Component Links (Project > Component Links).
- Found in: KiCad yes; Altium yes; OrCAD X unknown; Allegro X unknown
- Priority: could
- Sources: pcbnew/dialogs/dialog_footprint_associations.cpp; pcbnew/exporters/export_footprint_associations.cpp

### Embedded library data in design
- Statement: The board file shall embed full copies of every footprint, padstack and (optionally) 3D model used, so that it opens, renders and fabricates without the original libraries.
- Detail: KiCad: footprints are embedded in .kicad_pcb, and KiCad 9+ can embed 3D models and fonts (embedded files). Altium: PcbDoc holds footprints, and 3D models can be embedded. Allegro: padstacks and symbols live in the .brd database.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: common/embedded_files.cpp; pcbnew/footprint.h

## 3D models and 3D viewer

### 3D model association
- Statement: Footprints shall reference one or more 3D models (STEP, STPZ, IGES, WRL/VRML, X3D at minimum) via library-relative or environment-variable paths, each with offset, rotation, scale, opacity and a visibility toggle.
- Detail: KiCad: 3D Models panel (multiple models; offset/rotation/scale/opacity; show), with plugins for oce (STEP/IGES/STPZ), vrml (WRL/X3D) and idf. Altium: Generic 3D bodies (STEP, Parasolid, SldPrt; linked or embedded). Allegro/OrCAD: STEP mapping with a `steppath` search.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: pcbnew/dialogs/panel_fp_properties_3d_model.cpp; plugins/3d/; https://altium.com/documentation/altium-designer/3d-bodies

### 3D model alignment UI
- Statement: The footprint editor shall show a live 3D preview while aligning a model, and shall offer aids such as align-face-to-board, snap to model vertices, and automatic top/bottom/XY/Z mapping.
- Detail: Altium: Tools > 3D Body Placement > Align Face With Board, and Add Snap Points From Vertices. OrCAD X/Allegro: 3D Mapper modes AUTO/MAN/TOP/BTM/XY/Z with offset and rotation, plus .map export/import. KiCad: numeric offset/rotation with a live preview, but no face-alignment aid.
- Found in: KiCad partial; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: pcbnew/dialogs/panel_fp_properties_3d_model.cpp; O-3D; https://community.cadence.com/cadence_technology_forums/pcb-design/f/allegro-x-pcb-editor/40864/step-files-not-updating-in-board-but-update-in-some-symbols

### Simple 3D primitive bodies
- Statement: When no model exists, the tool shall let the user define simple 3D bodies (extruded polygon with standoff and height, cylinder, sphere) in the footprint.
- Detail: Altium: Extruded, Cylinder and Sphere 3D bodies (Place > Extruded 3D Body). Allegro: place-bound height produces block placeholders. KiCad: no primitive 3D bodies.
- Found in: KiCad no; Altium yes; OrCAD X partial; Allegro X partial
- Priority: should
- Sources: https://altium.com/documentation/altium-designer/3d-bodies

### 3D model path migration
- Statement: The tool shall help repair missing 3D model paths, e.g. by remapping old library paths or environment variables in bulk.
- Detail: KiCad: Migrate 3D Models dialog (dialog_migrate_3d_models). Allegro: steppath and .map re-import.
- Found in: KiCad yes; Altium unknown; OrCAD X unknown; Allegro X partial
- Priority: should
- Sources: pcbnew/dialogs/dialog_migrate_3d_models.cpp

### Model embedding
- Statement: The user shall be able to embed 3D model data in the library footprint or board instead of linking it.
- Detail: KiCad 9+: embedded files for 3D models. Altium: embedded generic models.
- Found in: KiCad yes; Altium yes; OrCAD X unknown; Allegro X unknown
- Priority: should
- Sources: common/embedded_files.cpp; https://altium.com/documentation/altium-designer/3d-bodies

### Interactive 3D board viewer
- Statement: The tool shall render the board in 3D (board body, copper, mask, silk, paste, components) with orbit/pan/zoom, preset views, orthographic/perspective projection and 3D mouse support, updating as the design changes.
- Detail: KiCad 3D Viewer (OpenGL, with SpaceMouse/navlib support). Altium: 3D Layout Mode (key 3), orthographic/perspective. OrCAD X/Allegro: 3DX Canvas.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: 3d-viewer/3d_viewer/eda_3d_viewer_frame.cpp; 3d-viewer/3d_navlib/; A-3D; O-3D

### Realistic rendering and raytracing
- Statement: The 3D viewer shall offer a realistic material mode (board, mask, silk and finish colours from the stackup) and a high-quality raytraced or physically based render for presentation images.
- Detail: KiCad: realistic mode from stackup colours, plus a raytracing renderer with shadows, reflections, refractions, post-processing and SSAO. Altium: Realistic vs By Layer colours, and the PCB 3D Movie Editor. Raytracing: unknown in Altium, OrCAD and Allegro.
- Found in: KiCad yes; Altium partial; OrCAD X unknown; Allegro X unknown
- Priority: should
- Sources: 3d-viewer/3d_rendering/raytracing/; 3d-viewer/3d_rendering/post_shader_ssao.cpp; A-3D

### Layer and object visibility in 3D
- Statement: The 3D viewer shall toggle visibility of individual layers and object classes (THT/SMD/virtual components, DNP, models, zones, user layers) and save visibility presets.
- Detail: KiCad 3D Appearance manager with presets, and show/hide of THT, SMD, virtual and DNP models. Altium: View Configuration with layer transparency. OrCAD: 3D canvas filters.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: 3d-viewer/3d_viewer/; A-3D

### 3D cross-section view
- Statement: The 3D viewer shall provide an adjustable cutting plane (any axis, with offset, tilt and invert) to view the board and components in section.
- Detail: Altium: View > Toggle Section View with a drag gizmo and Invert Cutout. OrCAD X/Allegro: "Enable Cutting plane" with Offset and Tilt (3DX Canvas). KiCad: none in the 3D viewer.
- Found in: KiCad no; Altium yes; OrCAD X partial; Allegro X yes
- Priority: should
- Sources: A-3D; https://community.cadence.com/cadence_technology_forums/pcb-design/f/allegro-x-pcb-editor/63057/3d-canvas-versus-3dx-canvas

### 3D measurement
- Statement: The 3D viewer shall measure distances between points, edges and faces of board and component geometry.
- Detail: Altium: Reports > Measure 3D Objects. OrCAD X: ALT+hover distance between components. KiCad: none in 3D.
- Found in: KiCad no; Altium yes; OrCAD X yes; Allegro X unknown
- Priority: should
- Sources: A-3D; O-3D

### Board thickness scaling and flex folding in 3D
- Statement: The 3D viewer should exaggerate board thickness for inspection and should show rigid-flex boards folded according to bend definitions.
- Detail: Altium: board thickness scaling 1x-100x, plus folded rigid-flex (and Export Folded Board in STEP). KiCad: none.
- Found in: KiCad no; Altium yes; OrCAD X unknown; Allegro X unknown
- Priority: could
- Sources: A-3D; A-MCAD

### 3D image and animation output
- Statement: The 3D viewer shall export rendered images (PNG/JPEG/clipboard) at a chosen resolution, both interactively and from the command line.
- Detail: KiCad: Export Image / Copy to clipboard, and `kicad-cli pcb render` (raytraced). Altium: File > Export > PCB 3D Print, plus PCB 3D Video (Movie Editor) and PDF3D. Allegro/OrCAD: 3D PDF export.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X unknown
- Priority: should
- Sources: kicad/cli/command_pcb_render.cpp; A-3D

### 3D component clearance (collision) check
- Statement: DRC shall check component-to-component clearance using actual 3D model geometry (horizontal and vertical), falling back to courtyard/bounding outlines when no model exists.
- Detail: Altium: Component Clearance rule (Vertical Clearance Mode Infinite/Specified, "Check clearance by component boundary", show actual violation distances). OrCAD X/Allegro: 3DX Canvas Collision Detection (Calculate) and the 3D Constraint Manager. KiCad: courtyard-based only, not 3D.
- Found in: KiCad partial; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: https://www.altium.com/documentation/altium-designer/pcb-placement-rule-component-clearance; O-3D; pcbnew/drc/drc_test_provider_courtyard_clearance.cpp

### Height-limit regions
- Statement: The tool shall check component heights against height-restricted board regions (keep-in/keep-out with maximum height), per side.
- Detail: Altium: Height rule (Placement) scoped to regions. Allegro: PACKAGE_HEIGHT_MAX on place-bound shapes checked against package keepouts with height. KiCad: no height rule.
- Found in: KiCad no; Altium yes; OrCAD X unknown; Allegro X yes
- Priority: should
- Sources: https://www.altium.com/documentation/altium-designer/pcb-placement-rule-height; https://community.cadence.com/cadence_technology_forums/f/pcb-design/10684/place_bound_top-vs-dfa_bound_top-vs-package_keepout_top

### Enclosure and mechanical model import
- Statement: The tool shall import STEP models of enclosures and mechanical parts into the board's 3D scene, positioned relative to the board, and include them in 3D collision checks.
- Detail: Altium: enclosure STEP imported as a 3D body, with board shape definable from the MCAD board shape. OrCAD X: enclosure STEP added under the "Mechanical" category in the 3D canvas. Allegro: unknown (a forum post says enclosure checks were not supported in older 3DX). KiCad: no.
- Found in: KiCad no; Altium yes; OrCAD X yes; Allegro X unknown
- Priority: should
- Sources: A-MCAD; O-3D

## 3D export and MCAD collaboration

### STEP board assembly export
- Statement: The tool shall export the board and components as a STEP assembly (AP214/AP242), with options to include copper, mask and silkscreen, include or exclude DNP/virtual/unmodelled parts, substitute models, set origin (absolute, grid, drill/place origin, board centre), and fuse or keep separate shapes.
- Detail: KiCad: Export STEP (dialog_export_step and `kicad-cli pcb export step`), with copper, silkscreen and solder-mask options, board-only, no-DNP, user/grid/drill origin, and fuse shapes. Altium: File > Export > STEP 3D (AP214; Folded Board, Skip Free/Hidden 3D Bodies, Export As Single Part, pad hole options). Allegro: File > Export > STEP (24.1 uses Spatial InterOp 3D). OrCAD X: File > 3D Export.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: pcbnew/exporters/step/exporter_step.cpp; kicad/cli/command_pcb_export_3d.cpp; A-MCAD

### Other 3D exchange formats
- Statement: The tool shall export the 3D board in at least one mesh/visualisation format (VRML, glTF/GLB, STL, PLY) and one B-rep alternative (BREP, Parasolid, XAO or IGES).
- Detail: KiCad 10 3D export formats: STEP, STPZ, BREP, XAO, GLB, PLY, STL, U3D, PDF (3D), plus VRML (dialog_export_vrml). Altium: Parasolid (can include copper), VRML and PDF3D; native glTF not found. OrCAD X: STEP, IGES, ACIS and 3D PDF (per a Cadence FAQ snippet).
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X partial
- Priority: should
- Sources: kicad/cli/command_pcb_export_3d.cpp; pcbnew/exporters/exporter_vrml.cpp; A-MCAD

### 3D PDF export
- Statement: The tool should export an interactive 3D PDF of the board.
- Detail: KiCad 10: PDF/U3D 3D export. Altium: PDF3D (extension). OrCAD X: 3D PDF.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X unknown
- Priority: could
- Sources: pcbnew/exporters/u3d/; A-MCAD

### Per-footprint 3D export
- Statement: The tool should export a single footprint's 3D model (with generated pads/body) as STEP for MCAD library use.
- Detail: OrCAD X/Allegro: `3d_model_export` per footprint. Allegro Library Creator: STEP output. KiCad: none, beyond exporting a board containing one part.
- Found in: KiCad no; Altium unknown; OrCAD X yes; Allegro X yes
- Priority: could
- Sources: https://community.cadence.com/cadence_technology_forums/orcadx/f/orcad-x-presto-pcb/63108/how-to-export-the-3d-model-step-file-for-individual-footprints-from-the-pcb-board

### IDF export and import
- Statement: The tool shall export IDF 3.0 board (.emn) and library (.emp) files (outline, cutouts, holes, keepouts, component placements and heights), and shall import IDF board files to update outline and placement.
- Detail: KiCad: Export IDF (export_idf.cpp, IDFv3) only, with no board import. Altium: File > Import/Export > IDF Board (up to v3.0). Allegro: File > Export/Import > IDF (2.0/3.0). OrCAD X: IDF export listed.
- Found in: KiCad partial; Altium yes; OrCAD X partial; Allegro X yes
- Priority: should
- Sources: pcbnew/exporters/export_idf.cpp; A-MCAD; https://community.cadence.com/cadence_technology_forums/pcb-design/f/allegro-x-pcb-editor/57937/understanding-mechanical-data-exchange-formats

### IDX (ProSTEP EDMD) incremental exchange
- Statement: The tool shall exchange data with MCAD using IDX/EDMD: export a baseline, then send and receive incremental change proposals (outline, holes, keepouts, component moves) that the user accepts or rejects item by item, with a transaction history.
- Detail: Allegro: IDX 1.2/2.0 baseline and incremental import/export, rebaseline, accept/reject per change, transaction history. OrCAD X: ECO > IDX Import ("IDX In", Use as Baseline, IDX Flow Manager). Altium: MCAD IDX Exchange panel (Export Baseline, Import Baseline; extension plus subscription). KiCad: none.
- Found in: KiCad no; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: https://resources.pcb.cadence.com/i/1180284/7; https://www.ema-eda.com/how-to-page/how-to-import-a-board-outline-from-an-idx-file-with-orcad-x-presto/; A-MCAD

### Direct MCAD round-trip collaboration
- Statement: The tool could provide a push/pull collaboration channel with MCAD tools through a documented exchange (not a proprietary single-vendor bridge) that synchronises board shape, cutouts, components, holes, copper and rigid-flex bends.
- Detail: Altium MCAD CoDesigner: push/pull via Workspace with SOLIDWORKS, Inventor, Creo, NX and Fusion; syncs board shape, components, 3D copper, countersinks, cavities, rigid-flex and component links. Cadence: IDX-based flows with SOLIDWORKS/Creo (EMA). KiCad: none.
- Found in: KiCad no; Altium yes; OrCAD X partial; Allegro X partial
- Priority: could
- Sources: https://www.altium.com/documentation/altium-codesigner/new; https://www.ema-eda.com/products/orcad/features/on-demand-ecad-mcad-collaboration/

### Board outline exchange via 2D formats
- Statement: The tool shall import a board outline, cutouts and mechanical features from DXF (and optionally DWG/SVG), with unit, scale, origin and layer mapping, and shall export the outline and other layers as DXF.
- Detail: KiCad: Import Graphics (DXF/SVG) onto Edge.Cuts or any layer, and DXF plot/`pcb export dxf`. Altium: File > Import > DXF/DWG (layer mapping, donuts to pads) and DXF/DWG export. OrCAD X: ECO > DXF Import ("DXF In", layer mapping to Board Geometry/Design_Outline). Allegro: File > Import/Export > DXF (.cnv mapping).
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: pcbnew/import_gfx/dialog_import_graphics.cpp; kicad/cli/command_pcb_export_dxf.cpp; https://www.ema-eda.com/how-to-page/how-to-create-a-board-outline-from-a-dxf-in-orcad-x-presto/

### Board outline from 3D/MCAD model
- Statement: The tool should derive or update the board outline from an imported MCAD board model or STEP face.
- Detail: Altium: board shape from MCAD board shape (Design > Board Shape > Define from 3D body). OrCAD X: IDX outline import. KiCad: none.
- Found in: KiCad no; Altium yes; OrCAD X yes; Allegro X yes
- Priority: could
- Sources: A-MCAD; https://www.ema-eda.com/how-to-page/how-to-import-a-board-outline-from-an-idx-file-with-orcad-x-presto/

### Component placement exchange with MCAD
- Statement: The tool shall export and import component placement (reference, position, rotation, side) as a CSV/text file so placements fixed in MCAD can be applied to the board.
- Detail: KiCad: position file export (place_file_exporter), with import via the API/scripts only. OrCAD X: ECO > Import Placement and Manufacturing > Export Placement. Altium: Pick and Place export, and placement through IDF/IDX import.
- Found in: KiCad partial; Altium partial; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: pcbnew/exporters/place_file_exporter.cpp; https://resources.pcb.cadence.com/orcad-x-presto-user-guide/09-placing-components-and-circuits-in-orcad-x-presto

### Mechanical ownership locking
- Statement: Objects received from MCAD (outline, mounting holes, connectors) shall be lockable and flagged as mechanically owned so electrical edits do not move them unintentionally.
- Detail: Allegro: FIXED property plus IDX ownership. Altium: locked objects and CoDesigner component links. KiCad: locked items.
- Found in: KiCad partial; Altium yes; OrCAD X unknown; Allegro X yes
- Priority: could
- Sources: include/board_item.h; https://resources.pcb.cadence.com/i/1180284/7

## Netlist, ECO and schematic interface

### Forward annotation with change preview
- Statement: The board editor shall import a netlist (from the integrated schematic tool or a file) and show a list of proposed changes (add/remove/replace footprints, change values, fields, nets, net classes) that the user reviews before applying.
- Detail: KiCad: Update PCB from Schematic (dialog_update_pcb) with dry-run messages, and Import Netlist. Altium: Engineering Change Order dialog (Validate Changes, Execute Changes). OrCAD X: PCB > Update Layout from Capture. Allegro: File > Import > Logic.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: pcbnew/dialogs/dialog_update_pcb.cpp; pcbnew/netlist_reader/board_netlist_updater.cpp; https://www.altium.com/documentation/altium-designer/differences-panel

### Selective ECO options
- Statement: The netlist update shall offer options to match footprints by reference or by persistent ID, update or keep footprints, delete extra footprints, override locks, update/remove fields, transfer groups and apply reuse-block layouts, and shall let the user exclude individual changes.
- Detail: KiCad dialog_update_pcb options: Relink footprints, Transfer groups, Apply design block layouts, Update footprints, Delete extra footprints, Override locks, Update fields, Remove extra fields. Altium: per-line enable checkboxes in the ECO dialog, and the Comparator settings (Generate Change Orders or Ignore Differences).
- Found in: KiCad yes; Altium yes; OrCAD X unknown; Allegro X partial
- Priority: must
- Sources: pcbnew/dialogs/dialog_update_pcb_base.h; https://www.altium.com/documentation/altium-designer/differences-panel

### Netlist file formats
- Statement: The board editor shall import a documented native netlist format and common third-party netlist formats (e.g. generic keyword/ASCII and Telesis/Allegro third-party formats).
- Detail: KiCad: KiCad S-expression and legacy netlists (kicad_netlist_reader, legacy_netlist_reader). Allegro: Import Logic (Cadence and third-party netlists). Altium: netlist import via a blank project.
- Found in: KiCad yes; Altium partial; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: pcbnew/netlist_reader/netlist_reader.cpp

### Persistent symbol-to-footprint link
- Statement: Each footprint shall store a persistent link (unique ID path) to its schematic symbol so that re-annotation of references does not break the association.
- Detail: KiCad: footprint path (KIID path) with relink by reference when needed (MAIL_PCB_UPDATE_LINKS). Altium: Unique IDs (Component Links). Allegro: unknown.
- Found in: KiCad yes; Altium yes; OrCAD X unknown; Allegro X unknown
- Priority: must
- Sources: pcbnew/footprint.h; include/mail_type.h

### Back annotation
- Statement: The board editor shall send board-side changes (reference re-annotation, footprint assignment, values, fields, net changes) back to the schematic as a reviewable change list.
- Detail: KiCad: Update Schematic from PCB (MAIL_SCH_UPDATE; references, values, footprints, nets). Altium: Design > Update Schematics. OrCAD X: PCB > Update Schematic (menu path unverified). Allegro: back-annotation to System Capture (File > Import > Layout) or a Capture swap file.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: include/mail_type.h; https://community.cadence.com/cadence_blogs_8/b/pcb/posts/customer-support-recommended-pin-swapping-in-allegro-design-entry-cis-and-pcb-editor-flow

### Board re-annotation
- Statement: The board editor shall re-annotate reference designators geometrically (by side, direction, grid, start number) and back-annotate the result.
- Detail: KiCad: Geographical Reannotate (dialog_board_reannotate). Altium: Tools > Re-Annotate (Positional). Allegro: Logic > Auto Rename Refdes.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: pcbnew/dialogs/dialog_board_reannotate.cpp

### Pin and gate swap with back annotation
- Statement: The board editor shall support swapping equivalent pins and equivalent gates (as defined by swap groups from the netlist/library), update the copper nets, and back-annotate the swaps.
- Detail: KiCad: Swap Pad Nets and Swap Gate Nets (`swapPadNets`, `swapGateNets`), back-annotated through Update Schematic. Altium: Configure Pin Swapping (pin, pair and part groups), with back-annotation by swapping symbol pins or net labels. Allegro: Place > Swap > Pins/Functions, then back-annotate.
- Found in: KiCad yes; Altium yes; OrCAD X unknown; Allegro X yes
- Priority: should
- Sources: pcbnew/tools/pcb_actions.cpp; https://www.altium.com/documentation/altium-designer/swapping-pins-pairs-parts

### Cross-probing with the integrated schematic tool
- Statement: Selecting a component, pin or net in the board shall highlight and select it in the schematic and vice versa, with options for cross-select, zoom-to and net highlight.
- Detail: KiCad: Kiway MAIL_CROSS_PROBE and MAIL_SELECTION (selection sync). Altium: Tools > Cross Probe (Continuous / Jump To) and Cross Select Mode. OrCAD X: layout-to-schematic cross-select with Capture.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: include/mail_type.h; https://www.altium.com/documentation/altium-designer/cross-probing-selecting-schematics-pcb

### Documented external cross-probing interface
- Statement: The board editor shall expose a documented, local inter-process interface (e.g. socket or API) through which an external schematic tool can send and receive cross-probe and selection messages for components, pins and nets.
- Detail: KiCad: eda_dde socket on port 4242 (PCB) / 4243 (schematic), with messages "$PART:", "$PIN:", "$NET:", plus the KiCad IPC API (protobuf). Altium: DXP API (internal). Allegro: SKILL/IPC with Capture (proprietary).
- Found in: KiCad yes; Altium partial; OrCAD X partial; Allegro X partial
- Priority: must
- Sources: common/eda_dde.cpp; include/eda_dde.h

### Netlist export from board
- Statement: The board editor shall export the board's current connectivity as a netlist for comparison with the schematic.
- Detail: KiCad: MAIL_PCB_GET_NETLIST, IPC-D-356 and GenCAD exports. Altium: Design > Netlist > Create Netlist From Connected Copper. Allegro: Export Netlist.
- Found in: KiCad yes; Altium yes; OrCAD X unknown; Allegro X yes
- Priority: should
- Sources: include/mail_type.h; pcbnew/exporters/export_d356.cpp

## Import and export of other tools' data

### Board import from other PCB tools
- Statement: The tool shall import complete boards (stackup, outline, footprints, pads, tracks, vias, zones, rules where possible, text) from at least Altium, Allegro, PADS, Eagle and EasyEDA files on disk, reporting what could not be translated.
- Detail: KiCad 10 PCB_FILE_T: Altium Designer/CircuitStudio/CircuitMaker/SolidWorks PCB, Allegro (.brd binary, new in 10) and Fabmaster ASCII, CADSTAR archive, Eagle, EasyEDA (Std/Pro), gEDA, P-CAD, PADS, Legacy KiCad. Altium Import Wizard: Allegro (needs Allegro installed), OrCAD, PADS, Xpedition, Eagle, KiCad, CADSTAR, CR-5000, P-CAD. OrCAD X: Import Altium PCB, Eagle, PADS. Allegro: CAD Translators (Altium ASCII, PADS, Eagle2Allegro); no KiCad or CADSTAR.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: pcbnew/pcb_io/pcb_io_mgr.h; pcbnew/pcb_io/*; A-IF; https://ema-eda.com/how-to-page/how-to-import-an-altium-pcb-file-in-orcad-x-presto

### Layer mapping on import
- Statement: Importers shall present a layer-mapping dialog, auto-matching foreign layers to native layers and letting the user remap or drop them.
- Detail: KiCad: Imported Layers dialog (dialog_imported_layers, plugin_common_layer_mapping). Altium: Import Wizard layer mapping. Allegro: .cnv mapping for DXF.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: pcbnew/dialogs/dialog_imported_layers_base.h; pcbnew/pcb_io/common/plugin_common_layer_mapping.h

### Rule translation on import
- Statement: Importers shall translate design rules and net classes from the source format where expressible, and list the rules that were not translated.
- Detail: KiCad: altium_rule_transformer converts Altium rules to custom DRC rules. Allegro: Altium rules not imported. Altium Import Wizard: imports rules from supported tools.
- Found in: KiCad partial; Altium yes; OrCAD X unknown; Allegro X no
- Priority: should
- Sources: pcbnew/pcb_io/altium/altium_rule_transformer.cpp

### Library import from other tools
- Statement: The tool shall import footprint libraries from other tools' library files (e.g. Altium PcbLib/IntLib, Eagle lbr, PADS libraries, Allegro symbols) into native libraries.
- Detail: KiCad: Altium .PcbLib, Eagle .lbr, EasyEDA and gEDA via the library table, plus Import Footprint. Altium: Import Wizard / Library Importer. OrCAD X: PADS Library translator. Allegro: unknown.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X unknown
- Priority: must
- Sources: pcbnew/pcb_io/pcb_io_mgr.h; A-IF

### Import of project settings from another board
- Statement: The tool shall import board setup (stackup, rules, net classes, layer names, text/graphics defaults) from another native board.
- Detail: KiCad: Board Setup > Import Settings from another board (dialog_import_settings). Altium: rule import/export (.RUL) and stackup templates. Allegro: technology files (.tcf) import/export.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: pcbnew/dialogs/dialog_import_settings.cpp

### Export to other PCB tools
- Statement: The tool could export the board in a format readable by other PCB tools (e.g. a neutral ASCII interchange or another tool's ASCII format).
- Detail: Altium: exports Specctra, P-CAD ASCII PCB, Protel PCB 2.8 ASCII, CircuitMaker/CircuitStudio. KiCad: neutral formats only (Specctra DSN, GenCAD, IPC-2581, ODB++). Allegro: IPC-2581 and Specctra.
- Found in: KiCad partial; Altium yes; OrCAD X unknown; Allegro X partial
- Priority: could
- Sources: A-IF; pcbnew/exporters/export_gencad.cpp

### SPECCTRA DSN/SES exchange
- Statement: The tool shall export the board as a Specctra DSN design and import a Specctra SES session to support external autorouters.
- Detail: KiCad: Export Specctra DSN and Import Specctra Session (specctra_import_export). Altium: Specctra .dsn export. Allegro: PCB Router translator (.dsn/.ses).
- Found in: KiCad yes; Altium partial; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: pcbnew/specctra_import_export/; pcbnew/tools/pcb_actions.cpp

### Neutral manufacturing/CAD data exchange
- Statement: The tool shall export IPC-2581, ODB++, GenCAD, IPC-D-356 and HyperLynx for downstream CAM, test and analysis tools.
- Detail: KiCad: IPC-2581, ODB++, GenCAD, IPC-D-356, HyperLynx (.hyp). Altium: IPC-2581, ODB++, HyperLynx, Ansys EDB, Simbeor. Allegro: IPC-2581 (Rev A/B), ODB++ via the Valor ODB++ Inside add-on, Cadence SI formats.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: pcbnew/exporters/; kicad/cli/command_pcb_export_ipc2581.cpp; kicad/cli/command_pcb_export_odb.cpp; A-IF

### Import of manufacturing data back to a board
- Statement: The tool could reconstruct a board from Gerber/drill, ODB++ or IPC-2581 data (with copper converted to tracks, pads and regions) for reverse engineering.
- Detail: Altium: CAM Editor imports Gerber, ODB++, IPC-D-356 and NC drill, with conversion to a PCB document (KB). Allegro: IPC-2581 stackup import via Cross-Section Editor; board import "for viewing only". KiCad: GerbView can export Gerber layers to a PCB.
- Found in: KiCad partial; Altium yes; OrCAD X unknown; Allegro X partial
- Priority: could
- Sources: gerbview/export_to_pcbnew.cpp; https://www.altium.com/documentation/altium-designer/cam-editor-imports-exports; https://community.cadence.com/cadence_blogs_8/b/pcb/posts/exchanging-stackup-using-ipc2581

### Stackup exchange
- Statement: The tool shall import and export the layer stackup in a neutral format (e.g. IPC-2581 stackup) for fabricator and SI-tool exchange.
- Detail: Allegro Cross-Section Editor: Import/Export IPC-2581 stackup. Altium: Layer Stack Manager import/export. KiCad: stackup in IPC-2581/ODB++ export, and import from another board.
- Found in: KiCad partial; Altium yes; OrCAD X unknown; Allegro X yes
- Priority: should
- Sources: https://community.cadence.com/cadence_blogs_8/b/pcb/posts/exchanging-stackup-using-ipc2581

### Graphics import (DXF/SVG)
- Statement: The board and footprint editors shall import DXF and SVG graphics onto a chosen layer with scale, units, line width, origin/interactive placement and grouping, optionally converting closed shapes to filled polygons.
- Detail: KiCad: Import Graphics (DXF, SVG; placement, layer, scale, group, fix discontinuities), with drag-and-drop import (`ddImportGraphics`). Altium: DXF/DWG import and SVG via Place > Graphics. OrCAD X/Allegro: DXF In.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: pcbnew/import_gfx/graphics_importer_pcbnew.cpp; https://www.altium.com/documentation/altium-designer/design-tools-interfacing/autocad-dxf-import-export

### Image to footprint or logo conversion
- Statement: The tool shall convert a raster image (PNG/JPEG/BMP) into vectorised polygons on a chosen layer (silk, copper, mask, user) at a given size/DPI with threshold and invert options, outputting a footprint or placing directly.
- Detail: KiCad: Image Converter (bitmap2component, potrace vectorisation; outputs footprint, symbol, PostScript, drawing sheet). Altium: Place > Graphics, Import Image (JPG/BMP/PNG/SVG; Inverted Levels, Union, DPI). Allegro: File > Import > Logo (monochrome BMP to lines). OrCAD X: unknown.
- Found in: KiCad yes; Altium yes; OrCAD X unknown; Allegro X partial
- Priority: should
- Sources: bitmap2component/bitmap2component.h; https://www.altium.com/documentation/altium-designer/pcb-dlg-importimagepropertiesformimport-image-ad; https://community.cadence.com/cadence_technology_forums/pcb-design/f/allegro-x-pcb-editor/64968/idea-for-improvement-with-file-import-logo-feature

### Bitmap image objects
- Statement: The board and footprint editors could place reference bitmap images (e.g. for tracing mechanical drawings) on a non-fabricated layer.
- Detail: KiCad: reference images (PCB_REFERENCE_IMAGE). Altium: image import. Others: unknown.
- Found in: KiCad yes; Altium yes; OrCAD X unknown; Allegro X unknown
- Priority: could
- Sources: pcbnew/pcb_reference_image.h

### Command-line import and export
- Statement: All import and export translators shall be runnable from a command-line interface with options equivalent to the dialogs.
- Detail: KiCad: `kicad-cli pcb import` and `pcb export` (step, glb, vrml, dxf, gencad, ipc2581, ipcd356, odb, svg, pdf, pos, drill). Allegro: batch translators and SKILL. Altium: OutJobs (GUI-driven, with a scripting API).
- Found in: KiCad yes; Altium partial; OrCAD X unknown; Allegro X yes
- Priority: should
- Sources: kicad/cli/command_pcb_import.cpp; kicad/cli/command_pcb_export_3d.cpp

## Design reuse

### Design-block libraries
- Statement: The tool shall store reusable board fragments (components with relative placement, routing, zones, graphics and rule areas, optionally with linked schematic) in browsable libraries with preview, description and keywords.
- Detail: KiCad 10: Design Blocks panel (`showDesignBlockPanel`) and design block libraries (design_block_io), with PCB layout stored with schematic. Altium: Design Reuse panel (Reuse Blocks, Snippets, Device/Managed Sheets). Allegro: reuse modules (.mdd) and the Pulse Module Manager. OrCAD X: Place Replicate modules (.mdd).
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: common/design_block_io.cpp; pcbnew/pcb_design_block_utils.cpp; https://www.altium.com/documentation/altium-designer/design-reuse

### Apply block layout to netlist-matched parts
- Statement: When a reuse block's circuit already exists in the netlist, the tool shall apply the stored layout to the matching footprints (matching by hierarchy/ID) and remap nets.
- Detail: KiCad: Apply Design Block Layout (`applyDesignBlockLayout`), plus "Apply design block layouts" in Update PCB. Altium: Reuse Blocks placed through the ECO. Allegro/OrCAD: Place Replicate Apply (.mdd) to matched circuits, with `module_instance_no_rename`.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: pcbnew/tools/pcb_actions.cpp; pcbnew/dialogs/dialog_update_pcb_base.h; https://community.cadence.com/cadence_blogs_8/b/pcb/posts/what-s-good-about-allegro-placement-replication-fine-tuning-look-to-spb16-3-and-see

### Save selection as reuse block and keep linked
- Statement: The user shall save a selection from a board as a new or updated reuse block, and placed instances shall keep a link to the block so later block changes can be propagated.
- Detail: KiCad: Save to Linked Design Block / Place Linked Design Block. Altium: Reuse Block revisions in the Workspace. Allegro: Pulse Module Manager updates modules in layout.
- Found in: KiCad yes; Altium yes; OrCAD X unknown; Allegro X yes
- Priority: should
- Sources: pcbnew/tools/pcb_actions.cpp; https://community.cadence.com/cadence_technology_forums/pcb-design/f/allegro-x-pulse-edm/59762/updating-modules-in-layout-with-pulse-module-manager

### Stackup-tolerant reuse
- Statement: Reuse blocks shall be placeable into boards with a different layer count by mapping layers by name or function, reporting unmappable content.
- Detail: Allegro: REUSE across different layer counts if layer names match. KiCad: blocks are stored as board files, with layer mapping on paste (unknown).
- Found in: KiCad unknown; Altium unknown; OrCAD X unknown; Allegro X yes
- Priority: could
- Sources: https://community.cadence.com/cadence_technology_forums/pcb-design/f/allegro-x-pcb-editor/51126/reuse-module-with-different-stackup

### Snippets (graphics-only reuse)
- Statement: The tool shall store and paste unconnected board snippets (graphics, cutouts, mechanical patterns, net-less copper) from a library.
- Detail: Altium: Snippets (local and Workspace). KiCad: design blocks without a schematic. Allegro: mechanical symbols.
- Found in: KiCad yes; Altium yes; OrCAD X unknown; Allegro X partial
- Priority: should
- Sources: https://www.altium.com/documentation/altium-designer/design-reuse; common/design_block.cpp
