Libraries, 3D and data exchange
===============================

Survey basis: KiCad 10 source at 'third_party/kicad' (paths relative to that directory); Altium Designer 24/25 documentation; Cadence OrCAD X (Presto) 24.1/25.1 and Allegro X 23.1/24.1/25.1 public pages. Most Cadence pages on cadence.com and community.cadence.com returned HTTP 403 when fetched. Cadence claims therefore rest on search-result text, Cadence resource pages and reseller (EMA) how-tos, and claims I could not confirm are marked "unknown". OrCAD X PCB Designer/Presto runs on the Allegro database and shares Allegro's Padstack Editor; where only the shared engine is documented, OrCAD X is marked "unknown" unless a source says the feature is there.

Common source shorthands, used in the Sources lines:

- KDOC = https://docs.kicad.org/10.0/en/pcbnew/pcbnew.html
- A-PAD = https://www.altium.com/documentation/altium-designer/pcb-pad-properties
- A-LIB = https://www.altium.com/documentation/altium-designer/pcb-libraries
- A-3D = https://www.altium.com/documentation/altium-designer/pcb/3d-view
- A-MCAD = https://www.altium.com/documentation/altium-designer/design-tools-interfacing/mechanical-data-import-export
- A-IF = https://www.altium.com/documentation/altium-designer/design-tools-interfacing
- O-3D = https://ema-eda.com/how-to-page/how-to-use-3d-functionality-in-orcad-x
- AX-231 = https://community.cadence.com/cadence_blogs_8/b/pcb/posts/whats-new-in-allegro-x-pcb-editor-in-release-231

.. needtable::
   :filter: area == 'LIB'
   :columns: id, title, priority, kicad, altium, orcad, allegro
   :style: table
   :sort: id

Footprint editor: pads
----------------------

.. req:: Standard pad shapes
   :id: REQ_LIB_001
   :status: proposed
   :priority: must
   :area: LIB
   :subarea: Footprint editor: pads
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   The footprint editor shall provide circular, rectangular, oval (obround), rounded-rectangle (corner radius as ratio or absolute), chamfered-rectangle (selectable corners), trapezoidal and octagonal pad shapes.

   KiCad PAD_SHAPE: circle, rect, oval, trapezoid, roundrect, chamfered rect, custom. Altium: Round, Rectangular, Octagonal, Rounded Rectangle, Chamfered Rectangle, Donut, Custom. Allegro/OrCAD Padstack Editor: circle, square, oblong, rectangle, rounded/chamfered rectangle, octagon, donut, plus shape symbols.

   Sources:

   - pcbnew/padstack.h
   - pcbnew/dialogs/dialog_pad_properties.cpp
   - A-PAD
   - https://community.cadence.com/cadence_blogs_8/b/pcb/posts/why-move-up-to-allegro-17-2-2016-new-padstack-editor-more-than-just-a-new-gui-reason-3-of-10

.. req:: Custom (primitive-based) pad shapes
   :id: REQ_LIB_002
   :status: proposed
   :priority: must
   :area: LIB
   :subarea: Footprint editor: pads
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   The footprint editor shall support custom pad shapes built from polygons, lines, arcs, circles and rectangles on top of an anchor pad, and shall let the user convert drawn graphics into a pad and break a custom pad back into graphics.

   KiCad: custom pads with primitives and an anchor shape, plus Explode Pad / Recombine Pad ('explodePad', 'recombinePad'); the zone-clearance mode can follow the outline or the convex hull. Altium: Custom Shape pads edited by vertex, or created from a Region. Allegro: shape symbols (.ssm) used as pad geometry.

   Sources:

   - pcbnew/padstack.h (CUSTOM
   - CUSTOM_SHAPE_ZONE_MODE)
   - pcbnew/tools/pcb_actions.cpp
   - A-PAD
   - https://community.cadence.com/cadence_technology_forums/pcb-design/f/pcb-design/5491/allegro-padstacks-defined-geometry-vs-flash

.. req:: Per-layer padstack definition
   :id: REQ_LIB_003
   :status: proposed
   :priority: must
   :area: LIB
   :subarea: Footprint editor: pads
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   The editor shall allow a pad's copper shape and size to differ per copper layer, in at least three modes: same on all layers, top/inner/bottom, and fully per-layer.

   KiCad PADSTACK modes: NORMAL, FRONT_INNER_BACK, CUSTOM. Altium: Simple, Top-Middle-Bottom, Full Stack. Allegro Padstack Editor: a Design Layers tab with a row per BEGIN/INTERNAL/END and per named layer.

   Sources:

   - pcbnew/padstack.h
   - A-PAD
   - AX-231

.. req:: Anti-pad, thermal-relief and keepout geometry per layer
   :id: REQ_LIB_004
   :status: proposed
   :priority: should
   :area: LIB
   :subarea: Footprint editor: pads
   :kicad: partial
   :altium: partial
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   The padstack shall carry, per copper layer, an optional anti-pad (plane clearance) shape and an optional thermal-relief shape, plus an optional per-layer route keepout, each of which overrides rule-derived defaults.

   Allegro: per-layer Regular Pad, Thermal Relief, Anti Pad and Keepout columns; thermal pads can be flash symbols (.fsm). KiCad derives anti-pads and thermals from clearance and zone rules, with per-pad overrides. Altium derives them from Power Plane rules plus pad/via templates.

   Sources:

   - https://community.cadence.com/cadence_blogs_8/b/pcb/posts/why-move-up-to-allegro-17-2-2016-new-padstack-editor-more-than-just-a-new-gui-reason-3-of-10
   - pcbnew/pad.h

.. req:: Per-pad thermal relief settings
   :id: REQ_LIB_005
   :status: proposed
   :priority: must
   :area: LIB
   :subarea: Footprint editor: pads
   :kicad: yes
   :altium: partial
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   Each pad shall allow overrides of zone connection style (solid, thermal relief, none, inherited), thermal spoke width, thermal gap and spoke angle.

   KiCad pad properties Connection to Zones, Thermal relief spoke width/gap/angle. Altium sets these with Polygon Connect Style rules scoped to pads. Allegro uses thermal shapes per padstack, or dynamic thermals from shape parameters.

   Sources:

   - pcbnew/dialogs/dialog_pad_properties_base.h
   - https://www.altium.com/documentation/altium-designer/pcb-plane-rule-polygon-connect-style
   - AX-231

.. req:: Pad type: through-hole, SMD, edge connector, NPTH, aperture-only
   :id: REQ_LIB_006
   :status: proposed
   :priority: must
   :area: LIB
   :subarea: Footprint editor: pads
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   The editor shall distinguish plated through-hole, SMD, edge-connector, non-plated hole and aperture-only (no copper, e.g. paste or mask opening only) pad types.

   KiCad pad types PTH, SMD, Edge Connector, NPTH (mechanical), and SMD Aperture (no copper). Altium: Plated checkbox, single-layer pads on any layer. Allegro: Plated/Non-plated drill, plus SMD pads defined by having no drill.

   Sources:

   - pcbnew/pad.h
   - A-PAD

.. req:: Drill and slot definition
   :id: REQ_LIB_007
   :status: proposed
   :priority: must
   :area: LIB
   :subarea: Footprint editor: pads
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   Pads shall support round drills and slotted holes with independent X/Y size, a hole offset from the pad centre, and plating state.

   KiCad drill shape circle/oblong plus Offset X/Y. Altium: Round, Rectangular and Slot holes, and Copper Offset from the hole centre. Allegro: circle, square, oval slot, rectangle slot, with drill tolerances and drill symbol figure/characters.

   Sources:

   - pcbnew/padstack.h (DRILL_PROPS)
   - A-PAD

.. req:: Drill symbol and tolerance data
   :id: REQ_LIB_008
   :status: proposed
   :priority: should
   :area: LIB
   :subarea: Footprint editor: pads
   :kicad: partial
   :altium: partial
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   Each drilled pad and via shall carry drill tolerance (+/-) and drill-chart symbol attributes that feed the drill table and fabrication drawing.

   Allegro Padstack Editor Drill tab: drill tolerance, figure, characters, non-standard drill type (laser, plasma, punch, wet/dry etching). KiCad generates drill map symbols automatically. Altium assigns drill symbols in the Drill Table settings.

   Sources:

   - https://community.cadence.com/cadence_technology_forums/pcb-design/f/allegro-x-pcb-editor/57509/how-to-force-pcb-designer-to-update-existing-design-padstacks-with-newly-added-drill-tolerances
   - pcbnew/exporters/gendrill_writer_base.cpp

.. req:: Back-drill, counterbore and countersink in the padstack
   :id: REQ_LIB_009
   :status: proposed
   :priority: should
   :area: LIB
   :subarea: Footprint editor: pads
   :kicad: yes
   :altium: yes
   :orcad: unknown
   :allegro: yes
   :ticad: unassessed

   The padstack shall be able to define back-drilling (top, bottom or both, with diameter and stub/depth) and counterbore/countersink post-machining (diameter, depth, angle) from either side.

   KiCad 10 PADSTACK: BACKDRILL_MODE (none, bottom, top, both) and POST_MACHINING_PROPS (mode, size, depth, angle). Allegro 23.1: counterbore/countersink defined from the primary or secondary side (Secondary Drill tab), with backdrill setup options. Altium: counterbore/countersink pad holes, which CoDesigner passes to MCAD.

   Sources:

   - pcbnew/padstack.h
   - AX-231
   - https://www.altium.com/documentation/altium-codesigner/new

.. req:: Via protection (IPC-4761) properties
   :id: REQ_LIB_010
   :status: proposed
   :priority: should
   :area: LIB
   :subarea: Footprint editor: pads
   :kicad: yes
   :altium: yes
   :orcad: unknown
   :allegro: unknown
   :ticad: unassessed

   Padstacks shall record, per side, tenting/covering, plugging, filling and capping so that via protection types (IPC-4761) can be specified and exported.

   KiCad 10 MASK_LAYER_PROPS has_covering/has_plugging, and DRILL_PROPS is_filled/is_capped. Altium: Tented, plus via types in Pad/Via templates (Fill/Cap). Allegro: via fill/plugging attributes. IPC-2581 can carry these to fabrication.

   Sources:

   - pcbnew/padstack.h
   - https://www.altium.com/documentation/altium-designer/components-libraries/pad-via-templates-libraries

.. req:: Solder mask and paste per pad
   :id: REQ_LIB_011
   :status: proposed
   :priority: must
   :area: LIB
   :subarea: Footprint editor: pads
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   Each pad shall allow solder-mask expansion, paste expansion (absolute and ratio) and mask/paste on-off overrides per outer side, defaulting to board rules when unset.

   KiCad MASK_LAYER_PROPS (solder_mask_margin, solder_paste_margin, ratio, has_solder_mask, has_solder_paste). Altium: Solder/Paste Mask Expansion (Rule, Manual or Custom Shape, with offset). Allegro: SOLDERMASK/PASTEMASK layers in the padstack; OrCAD X 25.1 allows in-canvas mask edits from the Property panel.

   Sources:

   - pcbnew/padstack.h
   - A-PAD
   - https://www.ema-eda.com/ema-resources/videos/in-design-pad-editing-in-orcad-x-25-1/

.. req:: Custom paste aperture patterns
   :id: REQ_LIB_012
   :status: proposed
   :priority: must
   :area: LIB
   :subarea: Footprint editor: pads
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   The footprint editor shall allow paste apertures independent of copper pads (e.g. window-pane paste on exposed thermal pads) and shall exclude those apertures from copper connectivity.

   KiCad: aperture pads or graphics on the paste layer. Altium: Custom Shape mask expansions, or regions on the paste layer. Allegro: paste shapes drawn in the symbol, with null paste in the padstack.

   Sources:

   - pcbnew/pad.h
   - A-PAD
   - https://community.cadence.com/cadence_technology_forums/pcb-design/f/allegro-x-pcb-editor/43544/how-tomake-a-custom-pastemask-shape

.. req:: Pad fabrication property
   :id: REQ_LIB_013
   :status: proposed
   :priority: must
   :area: LIB
   :subarea: Footprint editor: pads
   :kicad: yes
   :altium: partial
   :orcad: unknown
   :allegro: partial
   :ticad: unassessed

   Pads shall carry a fabrication property chosen from at least none, BGA, fiducial (local/global), test point, heatsink, castellated, mechanical and press-fit, and the property shall be honoured by checks and outputs.

   KiCad PAD_PROP enum: NONE, BGA, FIDUCIAL_GLBL, FIDUCIAL_LOCAL, TESTPOINT, HEATSINK, CASTELLATED, MECHANICAL, PRESSFIT, mapped to Gerber X2 attributes. Altium: Testpoint (fabrication/assembly, top/bottom). A dedicated castellated or fiducial flag is not documented; fiducials are usually separate components. Allegro: testpoint property and fiducial symbols.

   Sources:

   - pcbnew/padstack.h (PAD_PROP)
   - A-PAD

.. req:: Test point designation
   :id: REQ_LIB_014
   :status: proposed
   :priority: should
   :area: LIB
   :subarea: Footprint editor: pads
   :kicad: partial
   :altium: yes
   :orcad: unknown
   :allegro: yes
   :ticad: unassessed

   The editor shall let pads and vias be marked as fabrication and/or assembly test points on a given side, for use in test-point reports and IPC-D-356 export.

   Altium: Testpoint checkboxes per pad/via, plus the Testpoint Style and Usage rules. KiCad: the TESTPOINT pad property and IPC-D-356 export. Allegro: Testprep (Manufacture > Testprep).

   Sources:

   - pcbnew/exporters/export_d356.cpp
   - A-PAD

.. req:: Pad number, pin function and pin type
   :id: REQ_LIB_015
   :status: proposed
   :priority: must
   :area: LIB
   :subarea: Footprint editor: pads
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   Each pad shall have a pad number (alphanumeric, not necessarily unique), and shall be able to hold a pin function name and an electrical pin type taken from the netlist.

   KiCad PAD number, pin function and pin type (shown on the pad when zoomed in). Altium: Designator plus net from the ECO. Allegro: pin number, with pin name and pin use from the device file.

   Sources:

   - pcbnew/pad.h

.. req:: Pad-to-die length and delay
   :id: REQ_LIB_016
   :status: proposed
   :priority: should
   :area: LIB
   :subarea: Footprint editor: pads
   :kicad: yes
   :altium: yes
   :orcad: unknown
   :allegro: yes
   :ticad: unassessed

   Pads shall carry an optional pad-to-die (package) length and/or delay that length matching includes.

   KiCad pad-to-die length and delay ('SetPadToDieLength', 'GetPadToDieDelay'). Altium: Pin Package Length in the footprint pad properties. Allegro: PIN_DELAY property on pins.

   Sources:

   - pcbnew/pad.h
   - A-PAD

.. req:: Net-tie and jumper pad groups
   :id: REQ_LIB_017
   :status: proposed
   :priority: should
   :area: LIB
   :subarea: Footprint editor: pads
   :kicad: yes
   :altium: yes
   :orcad: unknown
   :allegro: partial
   :ticad: unassessed

   The footprint shall be able to declare groups of pads that are deliberately shorted (net ties) and groups of pads that are internally connected jumpers, so that DRC and netlisting treat them correctly.

   KiCad: net-tie pad groups (CheckNetTiePadGroups), jumper pad groups, and "duplicate pad numbers are jumpers". Altium: Jumper ID (1-1000) on pads, and the Net Tie component type.

   Sources:

   - pcbnew/footprint.h (JumperPadGroups)
   - pcbnew/footprint.cpp
   - A-PAD

.. req:: Pad numbering and renumbering tool
   :id: REQ_LIB_018
   :status: proposed
   :priority: must
   :area: LIB
   :subarea: Footprint editor: pads
   :kicad: yes
   :altium: unknown
   :orcad: unknown
   :allegro: unknown
   :ticad: unassessed

   The footprint editor shall provide an interactive renumbering tool that assigns pad numbers in click order (or by geometric sweep) from a start value, increment and optional prefix.

   KiCad: Renumber Pads ('enumeratePads', dialog_enum_pads: first number, increment, prefix). Altium: no dedicated "Renumber Pads" command was found in the docs (Positional Re-Annotate covers free pads). Allegro: pin renumbering in the symbol editor (command name unverified).

   Sources:

   - pcbnew/dialogs/dialog_enum_pads.cpp
   - pcbnew/tools/pcb_actions.cpp

.. req:: Pad arrays
   :id: REQ_LIB_019
   :status: proposed
   :priority: must
   :area: LIB
   :subarea: Footprint editor: pads
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   The editor shall create linear (grid) and circular arrays of pads with automatic numbering schemes (numeric, alphabetic, BGA-style row/column, skipping I/O/Q/S/X/Z, etc.).

   KiCad Create Array dialog: grid and circular arrays, with numbering options including the BGA style. Altium: Paste Special > Paste Array. Allegro: Add Pin with rows/columns and pin-number increment.

   Sources:

   - pcbnew/dialogs/dialog_create_array.cpp
   - A-LIB

.. req:: Tabular pad editing
   :id: REQ_LIB_020
   :status: proposed
   :priority: should
   :area: LIB
   :subarea: Footprint editor: pads
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: unknown
   :ticad: unassessed

   The footprint editor shall offer a spreadsheet view of all pads (number, position, size, shape, drill, type) for bulk inspection and editing.

   KiCad 10: Pad Table ('padTable', dialog_fp_edit_pad_table). OrCAD X HotFix 003: spreadsheet-like pin-location editing in the Presto footprint editor. Altium: PCB List panel.

   Sources:

   - pcbnew/dialogs/dialog_fp_edit_pad_table.cpp
   - https://resources.pcb.cadence.com/vidyard-all-players-12/orcad-x-feature-new-features-in-presto-footprint-editor

.. req:: Default pad properties and push to similar pads
   :id: REQ_LIB_021
   :status: proposed
   :priority: should
   :area: LIB
   :subarea: Footprint editor: pads
   :kicad: yes
   :altium: yes
   :orcad: unknown
   :allegro: yes
   :ticad: unassessed

   The editor shall let the user set default properties for new pads and copy one pad's properties to all similar pads in the footprint or board.

   KiCad: Default Pad Properties, plus Push Pad Properties to other pads (same shape/type filters). Altium: Find Similar Objects followed by Properties edit. Allegro: padstack replace (Tools > Padstack > Replace).

   Sources:

   - pcbnew/dialogs/dialog_push_pad_properties.cpp
   - pcbnew/tools/pcb_actions.cpp

.. req:: Unused-layer pad removal
   :id: REQ_LIB_022
   :status: proposed
   :priority: should
   :area: LIB
   :subarea: Footprint editor: pads
   :kicad: yes
   :altium: yes
   :orcad: unknown
   :allegro: yes
   :ticad: unassessed

   Also covers BRD_113 (the same feature as surveyed in another area).

   The editor shall be able to remove (or keep) the copper annulus of through-hole pads and vias on layers with no connection, per pad or globally.

   KiCad: Remove Unused Pads (dialog_unused_pad_layers) and UNCONNECTED_LAYER_MODE. Altium: Remove unused pad shapes. Allegro: Unused pad suppression (dynamic).

   Sources:

   - pcbnew/dialogs/dialog_unused_pad_layers.cpp
   - pcbnew/padstack.h

Padstack and via libraries
--------------------------

.. req:: Standalone padstack editor
   :id: REQ_LIB_023
   :status: proposed
   :priority: should
   :area: LIB
   :subarea: Padstack and via libraries
   :kicad: no
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   The tool shall provide a dedicated padstack editor that creates, edits and previews named padstacks (pad and via) with full layer, drill, mask/paste and post-machining definition.

   Allegro X/OrCAD X Padstack Editor (.pad files) with Start, Drill, Secondary Drill, Drill Symbol, Drill Offset, Design Layers and Mask Layers tabs, plus a 2D/3D preview. Altium: the Pad/Via Template Editor. KiCad has no standalone padstack objects: padstacks live inside each pad or via.

   Sources:

   - https://community.cadence.com/cadence_blogs_8/b/pcb/posts/why-move-up-to-allegro-17-2-2016-new-padstack-editor-more-than-just-a-new-gui-reason-3-of-10
   - https://www.altium.com/documentation/altium-designer/components-libraries/pad-via-templates-libraries

.. req:: Padstack/via template libraries
   :id: REQ_LIB_024
   :status: proposed
   :priority: should
   :area: LIB
   :subarea: Padstack and via libraries
   :kicad: no
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   The tool shall store reusable named pad and via definitions in libraries (project or global), shareable across footprints and boards.

   Altium: \*.PvLib Pad Via Library and the Pad Via Library panel, with templates created from pads selected on a PCB. Allegro: padstack library directories on 'padpath'. KiCad has none: via sizes are netclass/rule values only.

   Sources:

   - https://www.altium.com/documentation/altium-designer/components-libraries/pad-via-templates-libraries

.. req:: Padstack library refresh into designs
   :id: REQ_LIB_025
   :status: proposed
   :priority: should
   :area: LIB
   :subarea: Padstack and via libraries
   :kicad: partial
   :altium: yes
   :orcad: unknown
   :allegro: yes
   :ticad: unassessed

   The tool shall update padstacks placed in a board from their library definitions on request, with options to keep local overrides, and shall report what changed.

   Allegro: Tools > Padstack > Refresh, and Place > Update Symbols with "Update symbol padstacks from library" and "Reset customizable drill data". Altium: templates linked to a library can be updated. KiCad: only by updating whole footprints.

   Sources:

   - https://community.cadence.com/cadence_technology_forums/pcb-design/f/allegro-x-pcb-editor/59071/allegro-design-17-4-after-revising-pad-stack-what-is-preventing-me-from-updating-the-pad-stack-in-the-design

.. req:: Parametric padstack sizing
   :id: REQ_LIB_026
   :status: proposed
   :priority: could
   :area: LIB
   :subarea: Padstack and via libraries
   :kicad: partial
   :altium: partial
   :orcad: yes
   :allegro: unknown
   :ticad: unassessed

   The padstack editor should support parametric definitions (e.g. mask = pad + expansion, anti-pad = drill + clearance) that recompute when the base size changes.

   OrCAD X Presto: parametric SMD padstacks. KiCad: rule-derived mask/paste and clearance values. Altium: Rule-based expansions.

   Sources:

   - https://resources.pcb.cadence.com/vidyard-all-players-12/orcad-x-feature-new-features-in-presto-footprint-editor

.. req:: Padstack search and preview when adding pins
   :id: REQ_LIB_027
   :status: proposed
   :priority: could
   :area: LIB
   :subarea: Padstack and via libraries
   :kicad: no
   :altium: yes
   :orcad: yes
   :allegro: unknown
   :ticad: unassessed

   When adding a pin in the footprint editor, the user shall be able to search existing padstacks (library and in-design) with a preview.

   OrCAD X: "Add Pin using Search" in the floating toolbar, with padstack preview. Altium: template selection in the pad properties.

   Sources:

   - https://resources.pcb.cadence.com/vidyard-all-players-12/orcad-x-feature-new-features-in-presto-footprint-editor

.. req:: Microvia and laser drill padstacks
   :id: REQ_LIB_028
   :status: proposed
   :priority: must
   :area: LIB
   :subarea: Padstack and via libraries
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   Via padstacks shall support blind, buried and microvia (laser) definitions with start/end layers, including slotted microvias where fabrication allows.

   KiCad: via types through, blind, buried, micro, with layer pairs. Allegro 23.1: oval/rectangular slots for microvia padstacks, and drilled holes/slots before plating. Altium: via templates with a layer span.

   Sources:

   - pcbnew/pcb_track.h
   - AX-231

Footprint editor: graphics, text, properties and checks
-------------------------------------------------------

.. req:: Footprint layer semantics
   :id: REQ_LIB_029
   :status: proposed
   :priority: must
   :area: LIB
   :subarea: Footprint editor: graphics, text, properties and checks
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   Footprints shall support drawing on copper, silkscreen, fabrication/assembly, courtyard, mask, paste, adhesive and user/mechanical layers, with top/bottom layer pairs that swap when the footprint is flipped.

   KiCad: F/B layer pairs (Silk, Fab, CrtYd, Mask, Paste, Adhesive) and User layers. Altium: component layer pairs typed Assembly, Courtyard, 3D Body, Designator, Value, Glue Points, Component Outline and so on, with unlimited mechanical layers. Allegro: classes/subclasses (PACKAGE GEOMETRY/ASSEMBLY_TOP, PLACE_BOUND_TOP, SILKSCREEN_TOP, DFA_BOUND_TOP).

   Sources:

   - include/layer_ids.h
   - https://www.altium.com/documentation/altium-designer/mechanical-layers

.. req:: Courtyard / place bound
   :id: REQ_LIB_030
   :status: proposed
   :priority: must
   :area: LIB
   :subarea: Footprint editor: graphics, text, properties and checks
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   Footprints shall carry a courtyard (place bound) outline per side, used for overlap checks, with an option to generate one automatically when missing.

   KiCad: F/B.CrtYd, with DRC for missing, malformed and overlapping courtyards and an "allow missing courtyard" attribute. Allegro: PLACE_BOUND_TOP is auto-created since 17.2 ("Auto Create Place Bound"); DFA_BOUND is used for DFA. Altium: Courtyard layer type, used for collision checks when there is no 3D body.

   Sources:

   - pcbnew/drc/drc_test_provider_courtyard_clearance.cpp
   - https://community.cadence.com/cadence_technology_forums/pcb-design/f/allegro-x-pcb-editor/58392/auto-placebound-of-footprints

.. req:: Component height on outlines
   :id: REQ_LIB_031
   :status: proposed
   :priority: should
   :area: LIB
   :subarea: Footprint editor: graphics, text, properties and checks
   :kicad: no
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   Footprints shall carry a component height (min/max), optionally per outline region, for use in height-limit rules, IDF/IDX export and 3D placeholders.

   Allegro: PACKAGE_HEIGHT_MAX/MIN properties on place-bound shapes. Altium: 3D body Overall Height and Standoff. KiCad: no explicit height property; height comes from the 3D model only.

   Sources:

   - https://community.cadence.com/cadence_technology_forums/pcb-design/f/allegro-x-pcb-editor/30988/how-to-extract-over-thousands-of-symbol-s-subclass-with-skill
   - https://altium.com/documentation/altium-designer/3d-bodies

.. req:: Graphic primitives in footprints
   :id: REQ_LIB_032
   :status: proposed
   :priority: must
   :area: LIB
   :subarea: Footprint editor: graphics, text, properties and checks
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   The footprint editor shall provide lines, arcs, circles, rectangles, polygons, Bezier curves, filled shapes, dimensions, reference points and tables, with snapping and constraints identical to the board editor.

   KiCad uses the board editor's shape tools in the footprint editor (PCB_SHAPE incl. Bezier, PCB_TABLE, dimensions; 'placePoint' in 10). Altium: the same primitives as the PCB editor. Presto: the footprint editor shares the layout UI.

   Sources:

   - pcbnew/pcb_shape.h
   - pcbnew/tools/pcb_actions.cpp
   - https://resources.pcb.cadence.com/vidyard-all-players-12/orcad-x-feature-new-features-in-presto-footprint-editor

.. req:: Footprint copper zones and keepouts
   :id: REQ_LIB_033
   :status: proposed
   :priority: must
   :area: LIB
   :subarea: Footprint editor: graphics, text, properties and checks
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   Footprints shall be able to contain copper zones and rule areas (keepouts) that move with the footprint and act on the board.

   KiCad: footprint zones and rule areas (keepout tracks/vias/pads/zones/footprints). Altium: polygons and keepout primitives in footprints. Allegro: ROUTE KEEPOUT/VIA KEEPOUT shapes in package symbols.

   Sources:

   - pcbnew/zone.h
   - KDOC

.. req:: Text fields and variables
   :id: REQ_LIB_034
   :status: proposed
   :priority: must
   :area: LIB
   :subarea: Footprint editor: graphics, text, properties and checks
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   Footprints shall have reference and value fields plus arbitrary user fields, each with independent layer, position, size, visibility and text variables (e.g. '${REFERENCE}') that resolve on the board.

   KiCad: Reference, Value, Datasheet, Description and user fields, with text variables; text can sit on Fab layers ('${REFERENCE}' on F.Fab). Altium: designator/comment strings and special strings (.Designator) on any layer. Allegro: REFDES and other labels on ASSEMBLY/SILKSCREEN subclasses.

   Sources:

   - pcbnew/footprint.h
   - pcbnew/pcb_field.h

.. req:: Text and font support
   :id: REQ_LIB_035
   :status: proposed
   :priority: must
   :area: LIB
   :subarea: Footprint editor: graphics, text, properties and checks
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: unknown
   :ticad: unassessed

   Footprint and board text shall support a stroke font and system TrueType/OpenType fonts, with bold, italic, mirrored, knockout and keep-upright options.

   KiCad: stroke and outline (system) fonts, knockout, keep-upright. Altium: Stroke, TrueType and Barcode text. OrCAD X 25.1 added OpenType/TrueType on the canvas.

   Sources:

   - common/font/
   - https://community.cadence.com/cadence_blogs_8/b/pcb/posts/cadence-orcad-x-and-allegro-x-25-1-is-now-available

.. req:: Barcode and QR code objects
   :id: REQ_LIB_036
   :status: proposed
   :priority: could
   :area: LIB
   :subarea: Footprint editor: graphics, text, properties and checks
   :kicad: yes
   :altium: yes
   :orcad: unknown
   :allegro: unknown
   :ticad: unassessed

   The editor shall place barcode and QR-code objects whose content may come from text variables.

   KiCad 10: 'placeBarcode', plus QR-code and USS-39 footprint wizards. Altium: Barcode text (Code 39/128). Allegro: unknown.

   Sources:

   - pcbnew/tools/pcb_actions.cpp
   - scripting/plugins/qrcode_footprint_wizard.py

.. req:: Footprint attributes
   :id: REQ_LIB_037
   :status: proposed
   :priority: must
   :area: LIB
   :subarea: Footprint editor: graphics, text, properties and checks
   :kicad: yes
   :altium: yes
   :orcad: unknown
   :allegro: partial
   :ticad: unassessed

   Footprints shall carry attributes for mount type (SMD, through-hole, other), exclude from position files, exclude from BOM, not-in-netlist (board-only), do-not-populate, allow-missing-courtyard and allow-solder-mask-bridges.

   KiCad FP\_ flags: THROUGH_HOLE, SMD, EXCLUDE_FROM_POS_FILES, EXCLUDE_FROM_BOM, BOARD_ONLY, DNP, plus allow missing courtyard and allow soldermask bridges. Altium: Component Type (Standard, Mechanical, Graphical, Net Tie, Standard No BOM, Jumper). Allegro: symbol properties.

   Sources:

   - pcbnew/footprint.h

.. req:: Footprint description and keywords
   :id: REQ_LIB_038
   :status: proposed
   :priority: must
   :area: LIB
   :subarea: Footprint editor: graphics, text, properties and checks
   :kicad: yes
   :altium: yes
   :orcad: unknown
   :allegro: partial
   :ticad: unassessed

   Footprints shall store a description, keywords and a datasheet/documentation link that are searchable in library browsers.

   KiCad: Description and Keywords, searched in the footprint chooser. Altium: Description, Height and Type in the footprint properties. Allegro: symbol text properties.

   Sources:

   - pcbnew/footprint.h
   - A-LIB

.. req:: Footprint-level clearance and connection overrides
   :id: REQ_LIB_039
   :status: proposed
   :priority: should
   :area: LIB
   :subarea: Footprint editor: graphics, text, properties and checks
   :kicad: yes
   :altium: partial
   :orcad: unknown
   :allegro: partial
   :ticad: unassessed

   Footprints shall allow local overrides of copper clearance, mask/paste margins and zone connection that apply to all their pads unless a pad overrides them.

   KiCad footprint properties Clearance Overrides and Settings tab. Altium: rule scoping by component or footprint (InComponent). Allegro: constraint regions and properties.

   Sources:

   - pcbnew/dialogs/dialog_footprint_properties_fp_editor.cpp

.. req:: Footprint-private layers and component classes
   :id: REQ_LIB_040
   :status: proposed
   :priority: could
   :area: LIB
   :subarea: Footprint editor: graphics, text, properties and checks
   :kicad: yes
   :altium: partial
   :orcad: unknown
   :allegro: unknown
   :ticad: unassessed

   Footprints shall support private layers (graphics visible only in the footprint editor) and an optional component class used by rules.

   KiCad: Private Layers in the footprint properties, plus component classes (KiCad 9+) usable in custom rules. Altium: component classes on the board.

   Sources:

   - pcbnew/footprint.h

.. req:: Footprint checker
   :id: REQ_LIB_041
   :status: proposed
   :priority: must
   :area: LIB
   :subarea: Footprint editor: graphics, text, properties and checks
   :kicad: yes
   :altium: yes
   :orcad: unknown
   :allegro: partial
   :ticad: unassessed

   The footprint editor shall run a footprint check that reports at least: missing/malformed courtyard, overlapping or shorting pads, pad issues (drill larger than pad, missing mask/paste, SMD on inner layers), clipped silkscreen, invalid net-tie groups, and attribute inconsistencies, each with a jump-to-location marker.

   KiCad Footprint Checker (CheckFootprintAttributes, CheckPads, CheckShortingPads, CheckNetTies, CheckNetTiePadGroups, CheckClippedSilk; colocated or too-close holes). Altium: Reports > Component Rule Check (.ERR: duplicate primitives, missing pad designators, floating copper, unconnected/short circuits). Allegro: Database check / dbdoctor.

   Sources:

   - pcbnew/dialogs/dialog_footprint_checker.cpp
   - pcbnew/footprint.cpp
   - A-LIB

.. req:: Library-wide quality checks and reports
   :id: REQ_LIB_042
   :status: proposed
   :priority: should
   :area: LIB
   :subarea: Footprint editor: graphics, text, properties and checks
   :kicad: partial
   :altium: yes
   :orcad: unknown
   :allegro: yes
   :ticad: unassessed

   The tool shall batch-check an entire footprint library against configurable library rules (e.g. silk-to-pad clearance, courtyard margins, naming) and produce a report.

   Altium: Component Rule Check run on the whole library, Library Report (HTML/Word) and Library List. KiCad: CLI 'fp upgrade'/'fp export svg', with checks run per footprint in the GUI; the KiCad Library Convention checker is an external script. Allegro Pulse: library checking.

   Sources:

   - kicad/cli/command_fp_upgrade.cpp
   - A-LIB
   - https://www.ema-eda.com/wp-content/uploads/2024/04/allegro-pulse-ds.pdf

.. req:: Footprint text and graphics cleanup
   :id: REQ_LIB_043
   :status: proposed
   :priority: could
   :area: LIB
   :subarea: Footprint editor: graphics, text, properties and checks
   :kicad: yes
   :altium: partial
   :orcad: unknown
   :allegro: unknown
   :ticad: unassessed

   The footprint editor shall provide a cleanup tool that merges collinear lines, removes duplicate items and converts line chains to polygons.

   KiCad: Cleanup Graphics (dialog_cleanup_graphics). Altium: Tools > Remove duplicate primitives (via Component Rule Check). Allegro: unknown.

   Sources:

   - pcbnew/dialogs/dialog_cleanup_graphics.cpp

.. req:: Footprint repair
   :id: REQ_LIB_044
   :status: proposed
   :priority: should
   :area: LIB
   :subarea: Footprint editor: graphics, text, properties and checks
   :kicad: yes
   :altium: unknown
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   The tool shall detect and repair corrupt or inconsistent footprint data (duplicate UUIDs, invalid layers) in boards and libraries.

   KiCad: Repair Footprint and Repair Board ('repairFootprint', 'repairBoard'). Allegro: DBDoctor. Altium: unknown.

   Sources:

   - pcbnew/tools/pcb_actions.cpp
   - https://community.cadence.com/cadence_technology_forums/pcb-design/f/allegro-x-pcb-editor/58598/how-do-you-use-allegro_uprev-to-update-dra-padstacks-etc-i-need-to-update-my-library-and-using-dbdoctor-is-a-little-tedious

.. req:: Footprint anchor and origin tools
   :id: REQ_LIB_045
   :status: proposed
   :priority: must
   :area: LIB
   :subarea: Footprint editor: graphics, text, properties and checks
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   The footprint editor shall let the user move the footprint anchor/origin to a chosen point (e.g. pad 1, centroid, pick-and-place centre) without moving the geometry.

   KiCad: Move Anchor / Set footprint anchor. Altium: Edit > Set Reference (Pin 1, Center, Location). Allegro: Setup > Change Drawing Origin.

   Sources:

   - pcbnew/tools/footprint_editor_control.cpp
   - A-LIB

.. req:: Mechanical, format and non-electrical symbols
   :id: REQ_LIB_046
   :status: proposed
   :priority: should
   :area: LIB
   :subarea: Footprint editor: graphics, text, properties and checks
   :kicad: partial
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   The library shall support non-electrical footprints (mechanical parts, mounting holes, logos, drawing formats/title blocks, board outline templates) that need not appear in the netlist.

   Allegro: mechanical symbols (.bsm, which can hold the board outline and keepouts), format symbols (.osm) and shape/flash symbols. Altium: Mechanical/Graphical component types. KiCad: board-only footprints, drawing sheets and design blocks.

   Sources:

   - https://community.cadence.com/cadence_technology_forums/f/pcb-design/10684/place_bound_top-vs-dfa_bound_top-vs-package_keepout_top
   - pcbnew/footprint.h

Footprint generators and wizards
--------------------------------

.. req:: IPC-7351 land-pattern calculator
   :id: REQ_LIB_047
   :status: proposed
   :priority: must
   :area: LIB
   :subarea: Footprint generators and wizards
   :kicad: no
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   The tool shall generate land patterns from package dimensions (body, lead span, terminal size with tolerances) using IPC-7351 formulas with selectable density level (most/nominal/least), including pads, courtyard, silkscreen, assembly outline and naming.

   Altium: IPC Compliant Footprint Wizard (IPC-7351, needs the IPC Footprint Generator extension). OrCAD X 24.1: File > New > Template Based Footprint, with IPC-A/B/C density, producing footprint, padstacks and 3D model. Allegro: ECAD-MCAD Library Creator (IPC-7351 with custom rules). KiCad's bundled Python wizards are not IPC-formula driven.

   Sources:

   - A-LIB
   - https://www.ema-eda.com/how-to-page/how-to-create-pcb-footprints-from-a-template-in-orcad-x-presto
   - https://www.cadence.com/en_US/home/resources/datasheets/allegro-ecad-mcad-library-creator-ds.html

.. req:: Package-family generators
   :id: REQ_LIB_048
   :status: proposed
   :priority: must
   :area: LIB
   :subarea: Footprint generators and wizards
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   The tool shall provide parametric generators for at least chip (R/C/L), SOT, SOIC/SSOP/TSSOP, QFP, QFN/DFN with exposed pad, BGA (full, perimeter, depopulated), PGA, DIP/SIP, pin headers/connectors and FPC connectors.

   KiCad Footprint Wizards: BGA, QFN, QFP, SDIP, ZIP, FPC, circular pad array, microMatch connectors. Altium Footprint Wizard: BGA, BQFP, CFP, chip, DIP, LCC, PGA, QUAD, SBGA, SOP, SPGA, edge connectors. OrCAD X: "hundreds" of package templates. Allegro Library Creator: package templates.

   Sources:

   - scripting/plugins/\*.py
   - pcbnew/footprint_wizard.cpp
   - A-LIB

.. req:: Batch footprint generation from tables
   :id: REQ_LIB_049
   :status: proposed
   :priority: could
   :area: LIB
   :subarea: Footprint generators and wizards
   :kicad: partial
   :altium: yes
   :orcad: unknown
   :allegro: unknown
   :ticad: unassessed

   The tool shall generate many footprints in one run from a table (CSV/spreadsheet) of package dimensions, writing them to a chosen library and producing a report.

   Altium: Tools > IPC Compliant Footprints Batch Generator (Excel/CSV templates, output to one library, one library per file or one per footprint, plus an HTML report). KiCad: no GUI batch, though scripting is possible.

   Sources:

   - A-LIB

.. req:: Scriptable footprint wizard API
   :id: REQ_LIB_050
   :status: proposed
   :priority: should
   :area: LIB
   :subarea: Footprint generators and wizards
   :kicad: yes
   :altium: partial
   :orcad: unknown
   :allegro: partial
   :ticad: unassessed

   The tool shall expose a documented plug-in API for user-written footprint generators that present parameters in a GUI and preview the result live.

   KiCad: Python FootprintWizardBase with parameter pages in the Footprint Wizard frame. Altium: script-based (DelphiScript). Allegro: SKILL.

   Sources:

   - scripting/plugins/FootprintWizardBase.py
   - pcbnew/footprint_wizard_frame.cpp

.. req:: Special-purpose generators (touch, antennas, logos)
   :id: REQ_LIB_051
   :status: proposed
   :priority: could
   :area: LIB
   :subarea: Footprint generators and wizards
   :kicad: yes
   :altium: unknown
   :orcad: unknown
   :allegro: unknown
   :ticad: unassessed

   The tool should include generators for capacitive touch buttons/sliders/wheels and similar algorithmic copper patterns.

   KiCad wizards: mutualcap button, touch slider, scroll wheel. Others: unknown.

   Sources:

   - scripting/plugins/touch_slider_wizard.py
   - scripting/plugins/scrollwheel_wizard.py

.. req:: Footprint from 3D model
   :id: REQ_LIB_052
   :status: proposed
   :priority: could
   :area: LIB
   :subarea: Footprint generators and wizards
   :kicad: no
   :altium: no
   :orcad: unknown
   :allegro: yes
   :ticad: unassessed

   The tool should be able to derive a footprint (pads, outlines, courtyard) from an imported STEP model of the part.

   Allegro ECAD-MCAD Library Creator: "Footprint creation using a STEP model". Others: no.

   Sources:

   - https://community.cadence.com/cadence_blogs_8/b/pcb/posts/boardsurfers-footprint-creation-using-a-step-model-in-library-creator

.. req:: Generated 3D model with footprint
   :id: REQ_LIB_053
   :status: proposed
   :priority: should
   :area: LIB
   :subarea: Footprint generators and wizards
   :kicad: no
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   Land-pattern generators shall optionally produce a matching parametric 3D body (STEP or simple primitive) aligned to the footprint.

   Altium IPC wizard: generates STEP or extruded 3D bodies. OrCAD X template generator: footprint plus 3D model. Allegro Library Creator: exports .dra, padstacks and STEP. KiCad wizards generate no 3D model.

   Sources:

   - A-LIB
   - https://www.ema-eda.com/ema-resources/videos/orcad-x-24-1-template-based-footprint-wizard

Library management
------------------

.. req:: Global and project library tables
   :id: REQ_LIB_054
   :status: proposed
   :priority: must
   :area: LIB
   :subarea: Library management
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   The tool shall resolve footprint libraries through a global table and a per-project table, each entry having a nickname, URI/path (with environment-variable substitution), format, options, description and enabled/visible flags, with project entries taking precedence.

   KiCad: fp-lib-table (global/project), library nicknames, '${KICAD10_FOOTPRINT_DIR}' and '${KIPRJMOD}', plugin type per row, enable/visible. Altium: Available File-based Libraries (Project, Installed, Search Path). Allegro: 'psmpath'/'padpath' search paths in user preferences.

   Sources:

   - common/libraries/library_table.cpp
   - pcbnew/dialogs/panel_fp_lib_table.cpp

.. req:: Library-qualified footprint identity
   :id: REQ_LIB_055
   :status: proposed
   :priority: must
   :area: LIB
   :subarea: Library management
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   Every placed footprint shall record the library identifier (library nickname and item name, and a revision for managed libraries) it came from.

   KiCad: LIB_ID "lib:footprint". Altium: footprint name plus library reference (or Workspace item revision). Allegro: symbol name resolved on psmpath.

   Sources:

   - include/lib_id.h

.. req:: Library browser with preview
   :id: REQ_LIB_056
   :status: proposed
   :priority: must
   :area: LIB
   :subarea: Library management
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: partial
   :ticad: unassessed

   The tool shall provide a library browser that lists libraries and footprints in a tree, with a live 2D footprint preview, 3D preview and the footprint's metadata.

   KiCad: Footprint Library Browser plus Footprint Chooser (2D and 3D preview). Altium: Components panel and PCB Library panel with a 3D preview. OrCAD X: Component Explorer.

   Sources:

   - pcbnew/fp_tree_model_adapter.cpp
   - pcbnew/footprint_preview_panel.cpp
   - https://ema-eda.com/how-to-page/how-to-use-unified-search-in-orcad-capture

.. req:: Search and filtering
   :id: REQ_LIB_057
   :status: proposed
   :priority: must
   :area: LIB
   :subarea: Library management
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: unknown
   :ticad: unassessed

   The library browser shall search names, descriptions and keywords with wildcard/regex and shall filter by library, pad count and the symbol's footprint filters.

   KiCad Footprint Chooser: keyword search plus filters by pin count, footprint filter patterns from the symbol, and library. Altium Components panel: parametric filters and a Lifecycle filter. OrCAD: Unified Search.

   Sources:

   - pcbnew/fp_tree_model_adapter.cpp
   - https://www.altium.com/documentation/altium-designer/components-libraries/searching-manufacturer-parts

.. req:: Favourites and recently used
   :id: REQ_LIB_058
   :status: proposed
   :priority: should
   :area: LIB
   :subarea: Library management
   :kicad: yes
   :altium: yes
   :orcad: unknown
   :allegro: unknown
   :ticad: unassessed

   The library browser shall keep pinned/favourite libraries and a recently used footprints list.

   KiCad: Pin library, plus "Recently Used" in the chooser tree. Altium: Favorites in the Components panel.

   Sources:

   - common/lib_tree_model_adapter.cpp

.. req:: Library editing operations
   :id: REQ_LIB_059
   :status: proposed
   :priority: must
   :area: LIB
   :subarea: Library management
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   The library manager shall create, rename, copy, move, delete and save-as libraries and footprints, including cut/copy/paste of footprints between libraries.

   KiCad Footprint Editor library tree: New/Add/Save As Library, Cut/Copy/Paste/Duplicate/Delete footprint. Altium: PCB Library panel operations. Allegro: per-file .dra/.psm management.

   Sources:

   - pcbnew/tools/footprint_editor_control.cpp

.. req:: Library from board (extract footprints)
   :id: REQ_LIB_060
   :status: proposed
   :priority: must
   :area: LIB
   :subarea: Library management
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   The tool shall export all footprints used on a board (or a selection) into a new or existing library.

   KiCad: Export Footprints to Library / Export Footprints to New Library ('exportFootprints'). Altium: Design > Make PCB Library, and Make Integrated Library. Allegro: File > Export > Libraries. OrCAD X 25.1: "Extract libraries directly from existing designs".

   Sources:

   - pcbnew/tools/pcb_actions.cpp
   - https://community.cadence.com/cadence_blogs_8/b/pcb/posts/cadence-orcad-x-and-allegro-x-25-1-is-now-available

.. req:: Edit board footprint in library editor
   :id: REQ_LIB_061
   :status: proposed
   :priority: must
   :area: LIB
   :subarea: Library management
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   The user shall be able to open a placed footprint in the footprint editor, edit it, and either save it to the library or write it back into the board only.

   KiCad: Edit Footprint (board copy) and Edit Library Footprint ('editLibFpInFpEditor'), with "Update footprint on board" or "Save to library". Altium: Tools > Update PCB with Current Footprint. Allegro: Edit Symbol from the board, then Place > Update Symbols.

   Sources:

   - pcbnew/tools/pcb_actions.cpp
   - A-LIB

.. req:: Read foreign library formats in place
   :id: REQ_LIB_062
   :status: proposed
   :priority: should
   :area: LIB
   :subarea: Library management
   :kicad: yes
   :altium: partial
   :orcad: unknown
   :allegro: no
   :ticad: unassessed

   The library table shall accept libraries in other tools' native formats (read-only at least) so that footprints can be browsed and placed without conversion.

   KiCad fp-lib-table plugin types: KiCad, Legacy, Altium (.PcbLib, including CircuitStudio/CircuitMaker), Eagle (.lbr), EasyEDA/EasyEDA Pro, gEDA. Altium: Library Importer converts to Workspace/file libraries rather than reading them in place.

   Sources:

   - pcbnew/pcb_io/pcb_io_mgr.h
   - pcbnew/footprint_library_adapter.cpp

.. req:: Library format upgrade and migration
   :id: REQ_LIB_063
   :status: proposed
   :priority: should
   :area: LIB
   :subarea: Library management
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   The tool shall batch-upgrade libraries from older file-format versions and migrate libraries from other tools with a log of losses.

   KiCad CLI 'kicad-cli fp upgrade', and 'pcb upgrade'. Altium: Library Importer / Library Migrator to Workspace. Allegro: 'allegro_uprev'. OrCAD X: PADS Library translator.

   Sources:

   - kicad/cli/command_fp_upgrade.cpp
   - https://www.altium.com/documentation/altium-designer/migrating-existing-libraries-to-connected-workspace

.. req:: Library documentation output
   :id: REQ_LIB_064
   :status: proposed
   :priority: could
   :area: LIB
   :subarea: Library management
   :kicad: yes
   :altium: yes
   :orcad: unknown
   :allegro: unknown
   :ticad: unassessed

   The tool shall export footprint images (SVG/PDF) and library reports for documentation and review.

   KiCad CLI 'fp export svg'. Altium: Library Report (HTML/Word) and per-footprint .CMP report.

   Sources:

   - kicad/cli/command_fp_export_svg.cpp
   - A-LIB

.. req:: Command-line library access
   :id: REQ_LIB_065
   :status: proposed
   :priority: should
   :area: LIB
   :subarea: Library management
   :kicad: yes
   :altium: partial
   :orcad: unknown
   :allegro: yes
   :ticad: unassessed

   Library operations (upgrade, export, check) shall be scriptable from a command line and an API without the GUI.

   KiCad: kicad-cli fp commands plus the Python/IPC API. Allegro: SKILL and batch utilities. Altium: scripting inside the application only.

   Sources:

   - kicad/cli/command_fp.h

.. req:: Library change notification
   :id: REQ_LIB_066
   :status: proposed
   :priority: should
   :area: LIB
   :subarea: Library management
   :kicad: yes
   :altium: yes
   :orcad: unknown
   :allegro: unknown
   :ticad: unassessed

   The library browser shall detect external changes to library files and reload them without restarting.

   KiCad: library tables are reloaded and 'MAIL_RELOAD_LIB' is sent between frames. Altium: linked 3D models warn when the source file changes.

   Sources:

   - include/mail_type.h

Managed libraries, lifecycle and part data
------------------------------------------

.. req:: Managed (server or cloud) component libraries
   :id: REQ_LIB_067
   :status: proposed
   :priority: should
   :area: LIB
   :subarea: Managed libraries, lifecycle and part data
   :kicad: partial
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   The tool shall support a managed library server in which footprints, 3D models and component definitions are stored as versioned items with check-out/check-in or publish semantics.

   Altium: Workspace libraries (Altium 365 / Enterprise Server), with items, revisions and Explorer panel. OrCAD X: OnCloud Workspaces (check-out locks, Publish creates a version). Allegro: Pulse/EDM library management. KiCad 10: remote providers and HTTP libraries (read access to remote part data), with no server-side versioning.

   Sources:

   - common/remote_provider_client.cpp
   - common/http_lib/
   - https://resources.pcb.cadence.com/blog/orcad-x-oncloud-workspaces
   - https://www.ema-eda.com/wp-content/uploads/2024/04/allegro-pulse-ds.pdf

.. req:: Database-backed libraries
   :id: REQ_LIB_068
   :status: proposed
   :priority: should
   :area: LIB
   :subarea: Managed libraries, lifecycle and part data
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   The tool shall be able to source component records (part number, parameters, footprint link, 3D link) from an external database or HTTP service via a documented, vendor-neutral connector.

   KiCad: database libraries (ODBC) and HTTP libraries (symbol side, linking to footprints). Altium: Database libraries (DbLib/SVNDbLib) and Custom Database Parts Provider. OrCAD: CIS database.

   Sources:

   - common/http_lib/
   - https://www.altium.com/documentation/altium-designer/components-libraries/searching-manufacturer-parts

.. req:: Item revisions and history
   :id: REQ_LIB_069
   :status: proposed
   :priority: should
   :area: LIB
   :subarea: Managed libraries, lifecycle and part data
   :kicad: no
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   Managed library items shall have immutable revisions with history, and designs shall reference a specific revision.

   Altium: item revisions, with the Explorer panel showing history; designs reference revisions. OrCAD X OnCloud: version history and restore of components and projects. KiCad: no built-in revisions; users rely on Git.

   Sources:

   - https://www.altium.com/documentation/altium-designer/managing-workspace-item-revision-lifecycle
   - https://resources.pcb.cadence.com/blog/orcad-x-oncloud-workspaces

.. req:: Lifecycle states
   :id: REQ_LIB_070
   :status: proposed
   :priority: should
   :area: LIB
   :subarea: Managed libraries, lifecycle and part data
   :kicad: no
   :altium: yes
   :orcad: unknown
   :allegro: yes
   :ticad: unassessed

   Managed items shall carry configurable lifecycle states (e.g. new, in design, released, deprecated, obsolete), and the tool shall be able to block or warn about use of disallowed states in a design or release.

   Altium: lifecycle definitions with promote/rollback, a state may be blocked from use, and Component State Checking at release. Allegro EDM: Database Editor lifecycle states. OrCAD X: marketing mentions "Component lifecycle management".

   Sources:

   - https://www.altium.com/documentation/altium-designer/managing-workspace-item-revision-lifecycle
   - https://newstaging.cadence.com/content/dam/cadence-www/global/en_US/documents/tools/pcb-design-analysis/allegro-edm-ds.pdf

.. req:: Where-used query
   :id: REQ_LIB_071
   :status: proposed
   :priority: should
   :area: LIB
   :subarea: Managed libraries, lifecycle and part data
   :kicad: partial
   :altium: yes
   :orcad: unknown
   :allegro: unknown
   :ticad: unassessed

   The tool shall report where a footprint, padstack or 3D model is used: in which components, libraries and boards (with revisions).

   Altium: Where-used tab in the Explorer panel, plus Where Used in the Altium 365 web view. Allegro/OrCAD: unknown. KiCad: Footprint Associations shows the library link for placed parts only.

   Sources:

   - https://www.altium.com/documentation/altium-designer/managing-workspace-item-revision-lifecycle
   - pcbnew/dialogs/dialog_footprint_associations.cpp

.. req:: Access control on shared libraries
   :id: REQ_LIB_072
   :status: proposed
   :priority: could
   :area: LIB
   :subarea: Managed libraries, lifecycle and part data
   :kicad: no
   :altium: yes
   :orcad: yes
   :allegro: unknown
   :ticad: unassessed

   Shared libraries shall support per-user or per-role read/write permissions and edit locking.

   OrCAD X OnCloud: check-out lock with admin override, plus access control and data residency (24.1). Altium Workspace: sharing permissions.

   Sources:

   - https://resources.pcb.cadence.com/blog/orcad-x-oncloud-workspaces

.. req:: Parametric component data
   :id: REQ_LIB_073
   :status: proposed
   :priority: must
   :area: LIB
   :subarea: Managed libraries, lifecycle and part data
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   Components shall carry arbitrary typed parameters (value, tolerance, rating, manufacturer, MPN, etc.) that can be shown in the board, filtered in the browser and exported in BOMs.

   KiCad: footprint fields mirrored from the symbol. Altium: component parameters and parametric search. OrCAD CIS: database parameters.

   Sources:

   - pcbnew/footprint.h
   - https://www.altium.com/documentation/altium-designer/components-libraries/searching-manufacturer-parts

.. req:: Supplier data and part chooser (vendor-neutral)
   :id: REQ_LIB_074
   :status: proposed
   :priority: should
   :area: LIB
   :subarea: Managed libraries, lifecycle and part data
   :kicad: partial
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   The tool shall offer a part-search panel backed by pluggable, user-configurable content providers that return parametrics, lifecycle, availability and downloadable footprints/3D models, without depending on any single supplier.

   Altium: Manufacturer Part Search panel (Altium Parts Provider or Custom Database Parts Provider; lifecycle, stock/price, Alternatives, Save to Workspace). OrCAD X: Unified Search, with several content providers and Live BOM (cloud). KiCad 10: remote provider client with a configurable 'api_base_url' and parts endpoint template.

   Sources:

   - common/remote_provider_client.cpp
   - https://www.altium.com/documentation/altium-designer/components-libraries/searching-manufacturer-parts
   - https://ema-eda.com/how-to-page/how-to-use-unified-search-in-orcad-capture

.. req:: Alternate parts
   :id: REQ_LIB_075
   :status: proposed
   :priority: could
   :area: LIB
   :subarea: Managed libraries, lifecycle and part data
   :kicad: partial
   :altium: yes
   :orcad: yes
   :allegro: unknown
   :ticad: unassessed

   Components shall support alternate/approved manufacturer parts (part choices) sharing the same footprint.

   Altium: Part Choices. OrCAD CIS: alternate parts. KiCad: user fields only.

   Sources:

   - https://www.altium.com/documentation/altium-designer/components-libraries/searching-manufacturer-parts

.. req:: Import downloaded vendor library packages
   :id: REQ_LIB_076
   :status: proposed
   :priority: should
   :area: LIB
   :subarea: Managed libraries, lifecycle and part data
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: unknown
   :ticad: unassessed

   The tool shall import third-party downloaded library packages (footprint plus 3D model plus metadata) into a chosen library in one action.

   KiCad: Import Footprint ('importFootprint'), drag-and-drop footprint import ('ddImportFootprint'), and footprint import reconciliation (footprint_import_reconciler). Altium: Download as File Library / Save to Workspace. OrCAD: Place from content providers.

   Sources:

   - pcbnew/footprint_import_reconciler.cpp
   - pcbnew/tools/pcb_actions.cpp

Library-to-board synchronisation
--------------------------------

.. req:: Update footprints from library
   :id: REQ_LIB_077
   :status: proposed
   :priority: must
   :area: LIB
   :subarea: Library-to-board synchronisation
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   The board editor shall update selected or all placed footprints from their current library versions, with options to keep or reset text positions/content/effects/layers, fabrication attributes, clearance overrides and 3D models, and to remove items no longer in the library footprint.

   KiCad: Update Footprints from Library (dialog_exchange_footprints: remove extra, reset text layers/effects/positions/content, reset fabrication attributes, clearance overrides, 3D models). Altium: Tools > Update From PCB Libraries (Accept Changes, Generate ECO). Allegro: Place > Update Symbols (ignore FIXED, update padstacks, reset drill data).

   Sources:

   - pcbnew/dialogs/dialog_exchange_footprints.cpp
   - https://www.altium.com/documentation/altium-designer/workspacemanager-dlg-pcblibupdateformupdate-from-pcb-libraries-ad

.. req:: Compare board footprint with library
   :id: REQ_LIB_078
   :status: proposed
   :priority: must
   :area: LIB
   :subarea: Library-to-board synchronisation
   :kicad: yes
   :altium: yes
   :orcad: unknown
   :allegro: unknown
   :ticad: unassessed

   The tool shall compare a placed footprint against its library source and list each geometric or property difference within a tolerance before any update.

   KiCad: Compare Footprint with Library ('diffFootprint', with highlight). Altium: Update From PCB Libraries, with a Match column, Difference Details and a Footprint Comparison Report (also an OutJob). Allegro: unknown.

   Sources:

   - pcbnew/tools/board_inspection_tool.cpp
   - pcbnew/tools/pcb_actions.cpp

.. req:: Library-modified indication
   :id: REQ_LIB_079
   :status: proposed
   :priority: should
   :area: LIB
   :subarea: Library-to-board synchronisation
   :kicad: yes
   :altium: yes
   :orcad: unknown
   :allegro: unknown
   :ticad: unassessed

   The board editor shall flag placed footprints that differ from their library source, e.g. in DRC or the properties panel.

   KiCad DRC: "Footprint doesn't match copy in library" (lib_footprint_mismatch) and "Footprint not found in libraries". Altium: Update From PCB Libraries match status.

   Sources:

   - pcbnew/drc/drc_test_provider_library_parity.cpp

.. req:: Change footprint (swap to a different footprint)
   :id: REQ_LIB_080
   :status: proposed
   :priority: must
   :area: LIB
   :subarea: Library-to-board synchronisation
   :kicad: yes
   :altium: yes
   :orcad: unknown
   :allegro: yes
   :ticad: unassessed

   The board editor shall replace a footprint with a different library footprint for one part, parts with the same value, or parts with the same current footprint, preserving position, orientation, side, nets and selected field data.

   KiCad: Change Footprints ('changeFootprints') with match by reference, value or library ID. Altium: change Footprint in the component properties, or through the ECO from the schematic. Allegro: Place > Replace symbol (unknown name).

   Sources:

   - pcbnew/dialogs/dialog_exchange_footprints.cpp

.. req:: Push footprint edits from board to library
   :id: REQ_LIB_081
   :status: proposed
   :priority: must
   :area: LIB
   :subarea: Library-to-board synchronisation
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   A footprint edited in the board shall be savable back to its library (or a new library item), with the other instances updatable afterwards.

   KiCad: Save to library from the board-footprint editor. Altium: Update PCB With Current/All Footprints. Allegro: Edit Symbol, save .dra, then Update Symbols.

   Sources:

   - pcbnew/tools/footprint_editor_control.cpp
   - A-LIB

.. req:: Footprint associations report
   :id: REQ_LIB_082
   :status: proposed
   :priority: could
   :area: LIB
   :subarea: Library-to-board synchronisation
   :kicad: yes
   :altium: yes
   :orcad: unknown
   :allegro: unknown
   :ticad: unassessed

   The tool shall report, for every placed footprint, its source library ID, its schematic symbol link and whether it matches the library.

   KiCad: Show Footprint Associations ('showFootprintAssociations', dialog_footprint_associations) and export_footprint_associations. Altium: Component Links (Project > Component Links).

   Sources:

   - pcbnew/dialogs/dialog_footprint_associations.cpp
   - pcbnew/exporters/export_footprint_associations.cpp

.. req:: Embedded library data in design
   :id: REQ_LIB_083
   :status: proposed
   :priority: must
   :area: LIB
   :subarea: Library-to-board synchronisation
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   The board file shall embed full copies of every footprint, padstack and (optionally) 3D model used, so that it opens, renders and fabricates without the original libraries.

   KiCad: footprints are embedded in .kicad_pcb, and KiCad 9+ can embed 3D models and fonts (embedded files). Altium: PcbDoc holds footprints, and 3D models can be embedded. Allegro: padstacks and symbols live in the .brd database.

   Sources:

   - common/embedded_files.cpp
   - pcbnew/footprint.h

3D models and 3D viewer
-----------------------

.. req:: 3D model association
   :id: REQ_LIB_084
   :status: proposed
   :priority: must
   :area: LIB
   :subarea: 3D models and 3D viewer
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   Footprints shall reference one or more 3D models (STEP, STPZ, IGES, WRL/VRML, X3D at minimum) via library-relative or environment-variable paths, each with offset, rotation, scale, opacity and a visibility toggle.

   KiCad: 3D Models panel (multiple models; offset/rotation/scale/opacity; show), with plugins for oce (STEP/IGES/STPZ), vrml (WRL/X3D) and idf. Altium: Generic 3D bodies (STEP, Parasolid, SldPrt; linked or embedded). Allegro/OrCAD: STEP mapping with a 'steppath' search.

   Sources:

   - pcbnew/dialogs/panel_fp_properties_3d_model.cpp
   - plugins/3d/
   - https://altium.com/documentation/altium-designer/3d-bodies

.. req:: 3D model alignment UI
   :id: REQ_LIB_085
   :status: proposed
   :priority: should
   :area: LIB
   :subarea: 3D models and 3D viewer
   :kicad: partial
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   The footprint editor shall show a live 3D preview while aligning a model, and shall offer aids such as align-face-to-board, snap to model vertices, and automatic top/bottom/XY/Z mapping.

   Altium: Tools > 3D Body Placement > Align Face With Board, and Add Snap Points From Vertices. OrCAD X/Allegro: 3D Mapper modes AUTO/MAN/TOP/BTM/XY/Z with offset and rotation, plus .map export/import. KiCad: numeric offset/rotation with a live preview, but no face-alignment aid.

   Sources:

   - pcbnew/dialogs/panel_fp_properties_3d_model.cpp
   - O-3D
   - https://community.cadence.com/cadence_technology_forums/pcb-design/f/allegro-x-pcb-editor/40864/step-files-not-updating-in-board-but-update-in-some-symbols

.. req:: Simple 3D primitive bodies
   :id: REQ_LIB_086
   :status: proposed
   :priority: should
   :area: LIB
   :subarea: 3D models and 3D viewer
   :kicad: no
   :altium: yes
   :orcad: partial
   :allegro: partial
   :ticad: unassessed

   When no model exists, the tool shall let the user define simple 3D bodies (extruded polygon with standoff and height, cylinder, sphere) in the footprint.

   Altium: Extruded, Cylinder and Sphere 3D bodies (Place > Extruded 3D Body). Allegro: place-bound height produces block placeholders. KiCad: no primitive 3D bodies.

   Sources:

   - https://altium.com/documentation/altium-designer/3d-bodies

.. req:: 3D model path migration
   :id: REQ_LIB_087
   :status: proposed
   :priority: should
   :area: LIB
   :subarea: 3D models and 3D viewer
   :kicad: yes
   :altium: unknown
   :orcad: unknown
   :allegro: partial
   :ticad: unassessed

   The tool shall help repair missing 3D model paths, e.g. by remapping old library paths or environment variables in bulk.

   KiCad: Migrate 3D Models dialog (dialog_migrate_3d_models). Allegro: steppath and .map re-import.

   Sources:

   - pcbnew/dialogs/dialog_migrate_3d_models.cpp

.. req:: Model embedding
   :id: REQ_LIB_088
   :status: proposed
   :priority: should
   :area: LIB
   :subarea: 3D models and 3D viewer
   :kicad: yes
   :altium: yes
   :orcad: unknown
   :allegro: unknown
   :ticad: unassessed

   The user shall be able to embed 3D model data in the library footprint or board instead of linking it.

   KiCad 9+: embedded files for 3D models. Altium: embedded generic models.

   Sources:

   - common/embedded_files.cpp
   - https://altium.com/documentation/altium-designer/3d-bodies

.. req:: Interactive 3D board viewer
   :id: REQ_LIB_089
   :status: proposed
   :priority: must
   :area: LIB
   :subarea: 3D models and 3D viewer
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   The tool shall render the board in 3D (board body, copper, mask, silk, paste, components) with orbit/pan/zoom, preset views, orthographic/perspective projection and 3D mouse support, updating as the design changes.

   KiCad 3D Viewer (OpenGL, with SpaceMouse/navlib support). Altium: 3D Layout Mode (key 3), orthographic/perspective. OrCAD X/Allegro: 3DX Canvas.

   Sources:

   - 3d-viewer/3d_viewer/eda_3d_viewer_frame.cpp
   - 3d-viewer/3d_navlib/
   - A-3D
   - O-3D

.. req:: Realistic rendering and raytracing
   :id: REQ_LIB_090
   :status: proposed
   :priority: should
   :area: LIB
   :subarea: 3D models and 3D viewer
   :kicad: yes
   :altium: partial
   :orcad: unknown
   :allegro: unknown
   :ticad: unassessed

   The 3D viewer shall offer a realistic material mode (board, mask, silk and finish colours from the stackup) and a high-quality raytraced or physically based render for presentation images.

   KiCad: realistic mode from stackup colours, plus a raytracing renderer with shadows, reflections, refractions, post-processing and SSAO. Altium: Realistic vs By Layer colours, and the PCB 3D Movie Editor. Raytracing: unknown in Altium, OrCAD and Allegro.

   Sources:

   - 3d-viewer/3d_rendering/raytracing/
   - 3d-viewer/3d_rendering/post_shader_ssao.cpp
   - A-3D

.. req:: Layer and object visibility in 3D
   :id: REQ_LIB_091
   :status: proposed
   :priority: must
   :area: LIB
   :subarea: 3D models and 3D viewer
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   The 3D viewer shall toggle visibility of individual layers and object classes (THT/SMD/virtual components, DNP, models, zones, user layers) and save visibility presets.

   KiCad 3D Appearance manager with presets, and show/hide of THT, SMD, virtual and DNP models. Altium: View Configuration with layer transparency. OrCAD: 3D canvas filters.

   Sources:

   - 3d-viewer/3d_viewer/
   - A-3D

.. req:: 3D cross-section view
   :id: REQ_LIB_092
   :status: proposed
   :priority: should
   :area: LIB
   :subarea: 3D models and 3D viewer
   :kicad: no
   :altium: yes
   :orcad: partial
   :allegro: yes
   :ticad: unassessed

   The 3D viewer shall provide an adjustable cutting plane (any axis, with offset, tilt and invert) to view the board and components in section.

   Altium: View > Toggle Section View with a drag gizmo and Invert Cutout. OrCAD X/Allegro: "Enable Cutting plane" with Offset and Tilt (3DX Canvas). KiCad: none in the 3D viewer.

   Sources:

   - A-3D
   - https://community.cadence.com/cadence_technology_forums/pcb-design/f/allegro-x-pcb-editor/63057/3d-canvas-versus-3dx-canvas

.. req:: 3D measurement
   :id: REQ_LIB_093
   :status: proposed
   :priority: should
   :area: LIB
   :subarea: 3D models and 3D viewer
   :kicad: no
   :altium: yes
   :orcad: yes
   :allegro: unknown
   :ticad: unassessed

   The 3D viewer shall measure distances between points, edges and faces of board and component geometry.

   Altium: Reports > Measure 3D Objects. OrCAD X: ALT+hover distance between components. KiCad: none in 3D.

   Sources:

   - A-3D
   - O-3D

.. req:: Board thickness scaling and flex folding in 3D
   :id: REQ_LIB_094
   :status: proposed
   :priority: could
   :area: LIB
   :subarea: 3D models and 3D viewer
   :kicad: no
   :altium: yes
   :orcad: unknown
   :allegro: unknown
   :ticad: unassessed

   The 3D viewer should exaggerate board thickness for inspection and should show rigid-flex boards folded according to bend definitions.

   Altium: board thickness scaling 1x-100x, plus folded rigid-flex (and Export Folded Board in STEP). KiCad: none.

   Sources:

   - A-3D
   - A-MCAD

.. req:: 3D image and animation output
   :id: REQ_LIB_095
   :status: proposed
   :priority: should
   :area: LIB
   :subarea: 3D models and 3D viewer
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: unknown
   :ticad: unassessed

   The 3D viewer shall export rendered images (PNG/JPEG/clipboard) at a chosen resolution, both interactively and from the command line.

   KiCad: Export Image / Copy to clipboard, and 'kicad-cli pcb render' (raytraced). Altium: File > Export > PCB 3D Print, plus PCB 3D Video (Movie Editor) and PDF3D. Allegro/OrCAD: 3D PDF export.

   Sources:

   - kicad/cli/command_pcb_render.cpp
   - A-3D

.. req:: 3D component clearance (collision) check
   :id: REQ_LIB_096
   :status: proposed
   :priority: should
   :area: LIB
   :subarea: 3D models and 3D viewer
   :kicad: partial
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   DRC shall check component-to-component clearance using actual 3D model geometry (horizontal and vertical), falling back to courtyard/bounding outlines when no model exists.

   Altium: Component Clearance rule (Vertical Clearance Mode Infinite/Specified, "Check clearance by component boundary", show actual violation distances). OrCAD X/Allegro: 3DX Canvas Collision Detection (Calculate) and the 3D Constraint Manager. KiCad: courtyard-based only, not 3D.

   Sources:

   - https://www.altium.com/documentation/altium-designer/pcb-placement-rule-component-clearance
   - O-3D
   - pcbnew/drc/drc_test_provider_courtyard_clearance.cpp

.. req:: Height-limit regions
   :id: REQ_LIB_097
   :status: proposed
   :priority: should
   :area: LIB
   :subarea: 3D models and 3D viewer
   :kicad: no
   :altium: yes
   :orcad: unknown
   :allegro: yes
   :ticad: unassessed

   The tool shall check component heights against height-restricted board regions (keep-in/keep-out with maximum height), per side.

   Altium: Height rule (Placement) scoped to regions. Allegro: PACKAGE_HEIGHT_MAX on place-bound shapes checked against package keepouts with height. KiCad: no height rule.

   Sources:

   - https://www.altium.com/documentation/altium-designer/pcb-placement-rule-height
   - https://community.cadence.com/cadence_technology_forums/f/pcb-design/10684/place_bound_top-vs-dfa_bound_top-vs-package_keepout_top

.. req:: Enclosure and mechanical model import
   :id: REQ_LIB_098
   :status: proposed
   :priority: should
   :area: LIB
   :subarea: 3D models and 3D viewer
   :kicad: no
   :altium: yes
   :orcad: yes
   :allegro: unknown
   :ticad: unassessed

   The tool shall import STEP models of enclosures and mechanical parts into the board's 3D scene, positioned relative to the board, and include them in 3D collision checks.

   Altium: enclosure STEP imported as a 3D body, with board shape definable from the MCAD board shape. OrCAD X: enclosure STEP added under the "Mechanical" category in the 3D canvas. Allegro: unknown (a forum post says enclosure checks were not supported in older 3DX). KiCad: no.

   Sources:

   - A-MCAD
   - O-3D

3D export and MCAD collaboration
--------------------------------

.. req:: STEP board assembly export
   :id: REQ_LIB_099
   :status: proposed
   :priority: must
   :area: LIB
   :subarea: 3D export and MCAD collaboration
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   The tool shall export the board and components as a STEP assembly (AP214/AP242), with options to include copper, mask and silkscreen, include or exclude DNP/virtual/unmodelled parts, substitute models, set origin (absolute, grid, drill/place origin, board centre), and fuse or keep separate shapes.

   KiCad: Export STEP (dialog_export_step and 'kicad-cli pcb export step'), with copper, silkscreen and solder-mask options, board-only, no-DNP, user/grid/drill origin, and fuse shapes. Altium: File > Export > STEP 3D (AP214; Folded Board, Skip Free/Hidden 3D Bodies, Export As Single Part, pad hole options). Allegro: File > Export > STEP (24.1 uses Spatial InterOp 3D). OrCAD X: File > 3D Export.

   Sources:

   - pcbnew/exporters/step/exporter_step.cpp
   - kicad/cli/command_pcb_export_3d.cpp
   - A-MCAD

.. req:: Other 3D exchange formats
   :id: REQ_LIB_100
   :status: proposed
   :priority: should
   :area: LIB
   :subarea: 3D export and MCAD collaboration
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: partial
   :ticad: unassessed

   The tool shall export the 3D board in at least one mesh/visualisation format (VRML, glTF/GLB, STL, PLY) and one B-rep alternative (BREP, Parasolid, XAO or IGES).

   KiCad 10 3D export formats: STEP, STPZ, BREP, XAO, GLB, PLY, STL, U3D, PDF (3D), plus VRML (dialog_export_vrml). Altium: Parasolid (can include copper), VRML and PDF3D; native glTF not found. OrCAD X: STEP, IGES, ACIS and 3D PDF (per a Cadence FAQ snippet).

   Sources:

   - kicad/cli/command_pcb_export_3d.cpp
   - pcbnew/exporters/exporter_vrml.cpp
   - A-MCAD

.. req:: Per-footprint 3D export
   :id: REQ_LIB_102
   :status: proposed
   :priority: could
   :area: LIB
   :subarea: 3D export and MCAD collaboration
   :kicad: no
   :altium: unknown
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   The tool should export a single footprint's 3D model (with generated pads/body) as STEP for MCAD library use.

   OrCAD X/Allegro: '3d_model_export' per footprint. Allegro Library Creator: STEP output. KiCad: none, beyond exporting a board containing one part.

   Sources:

   - https://community.cadence.com/cadence_technology_forums/orcadx/f/orcad-x-presto-pcb/63108/how-to-export-the-3d-model-step-file-for-individual-footprints-from-the-pcb-board

.. req:: IDF export and import
   :id: REQ_LIB_103
   :status: proposed
   :priority: should
   :area: LIB
   :subarea: 3D export and MCAD collaboration
   :kicad: partial
   :altium: yes
   :orcad: partial
   :allegro: yes
   :ticad: unassessed

   The tool shall export IDF 3.0 board (.emn) and library (.emp) files (outline, cutouts, holes, keepouts, component placements and heights), and shall import IDF board files to update outline and placement.

   KiCad: Export IDF (export_idf.cpp, IDFv3) only, with no board import. Altium: File > Import/Export > IDF Board (up to v3.0). Allegro: File > Export/Import > IDF (2.0/3.0). OrCAD X: IDF export listed.

   Sources:

   - pcbnew/exporters/export_idf.cpp
   - A-MCAD
   - https://community.cadence.com/cadence_technology_forums/pcb-design/f/allegro-x-pcb-editor/57937/understanding-mechanical-data-exchange-formats

.. req:: IDX (ProSTEP EDMD) incremental exchange
   :id: REQ_LIB_104
   :status: proposed
   :priority: should
   :area: LIB
   :subarea: 3D export and MCAD collaboration
   :kicad: no
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   The tool shall exchange data with MCAD using IDX/EDMD: export a baseline, then send and receive incremental change proposals (outline, holes, keepouts, component moves) that the user accepts or rejects item by item, with a transaction history.

   Allegro: IDX 1.2/2.0 baseline and incremental import/export, rebaseline, accept/reject per change, transaction history. OrCAD X: ECO > IDX Import ("IDX In", Use as Baseline, IDX Flow Manager). Altium: MCAD IDX Exchange panel (Export Baseline, Import Baseline; extension plus subscription). KiCad: none.

   Sources:

   - https://resources.pcb.cadence.com/i/1180284/7
   - https://www.ema-eda.com/how-to-page/how-to-import-a-board-outline-from-an-idx-file-with-orcad-x-presto/
   - A-MCAD

.. req:: Direct MCAD round-trip collaboration
   :id: REQ_LIB_105
   :status: proposed
   :priority: could
   :area: LIB
   :subarea: 3D export and MCAD collaboration
   :kicad: no
   :altium: yes
   :orcad: partial
   :allegro: partial
   :ticad: unassessed

   The tool could provide a push/pull collaboration channel with MCAD tools through a documented exchange (not a proprietary single-vendor bridge) that synchronises board shape, cutouts, components, holes, copper and rigid-flex bends.

   Altium MCAD CoDesigner: push/pull via Workspace with SOLIDWORKS, Inventor, Creo, NX and Fusion; syncs board shape, components, 3D copper, countersinks, cavities, rigid-flex and component links. Cadence: IDX-based flows with SOLIDWORKS/Creo (EMA). KiCad: none.

   Sources:

   - https://www.altium.com/documentation/altium-codesigner/new
   - https://www.ema-eda.com/products/orcad/features/on-demand-ecad-mcad-collaboration/

.. req:: Board outline from 3D/MCAD model
   :id: REQ_LIB_107
   :status: proposed
   :priority: could
   :area: LIB
   :subarea: 3D export and MCAD collaboration
   :kicad: no
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   The tool should derive or update the board outline from an imported MCAD board model or STEP face.

   Altium: board shape from MCAD board shape (Design > Board Shape > Define from 3D body). OrCAD X: IDX outline import. KiCad: none.

   Sources:

   - A-MCAD
   - https://www.ema-eda.com/how-to-page/how-to-import-a-board-outline-from-an-idx-file-with-orcad-x-presto/

.. req:: Component placement exchange with MCAD
   :id: REQ_LIB_108
   :status: proposed
   :priority: should
   :area: LIB
   :subarea: 3D export and MCAD collaboration
   :kicad: partial
   :altium: partial
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   The tool shall export and import component placement (reference, position, rotation, side) as a CSV/text file so placements fixed in MCAD can be applied to the board.

   KiCad: position file export (place_file_exporter), with import via the API/scripts only. OrCAD X: ECO > Import Placement and Manufacturing > Export Placement. Altium: Pick and Place export, and placement through IDF/IDX import.

   Sources:

   - pcbnew/exporters/place_file_exporter.cpp
   - https://resources.pcb.cadence.com/orcad-x-presto-user-guide/09-placing-components-and-circuits-in-orcad-x-presto

.. req:: Mechanical ownership locking
   :id: REQ_LIB_109
   :status: proposed
   :priority: could
   :area: LIB
   :subarea: 3D export and MCAD collaboration
   :kicad: partial
   :altium: yes
   :orcad: unknown
   :allegro: yes
   :ticad: unassessed

   Objects received from MCAD (outline, mounting holes, connectors) shall be lockable and flagged as mechanically owned so electrical edits do not move them unintentionally.

   Allegro: FIXED property plus IDX ownership. Altium: locked objects and CoDesigner component links. KiCad: locked items.

   Sources:

   - include/board_item.h
   - https://resources.pcb.cadence.com/i/1180284/7

Netlist, ECO and schematic interface
------------------------------------

.. req:: Forward annotation with change preview
   :id: REQ_LIB_110
   :status: proposed
   :priority: must
   :area: LIB
   :subarea: Netlist, ECO and schematic interface
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   The board editor shall import a netlist (from the integrated schematic tool or a file) and show a list of proposed changes (add/remove/replace footprints, change values, fields, nets, net classes) that the user reviews before applying.

   KiCad: Update PCB from Schematic (dialog_update_pcb) with dry-run messages, and Import Netlist. Altium: Engineering Change Order dialog (Validate Changes, Execute Changes). OrCAD X: PCB > Update Layout from Capture. Allegro: File > Import > Logic.

   Sources:

   - pcbnew/dialogs/dialog_update_pcb.cpp
   - pcbnew/netlist_reader/board_netlist_updater.cpp
   - https://www.altium.com/documentation/altium-designer/differences-panel

.. req:: Selective ECO options
   :id: REQ_LIB_111
   :status: proposed
   :priority: must
   :area: LIB
   :subarea: Netlist, ECO and schematic interface
   :kicad: yes
   :altium: yes
   :orcad: unknown
   :allegro: partial
   :ticad: unassessed

   The netlist update shall offer options to match footprints by reference or by persistent ID, update or keep footprints, delete extra footprints, override locks, update/remove fields, transfer groups and apply reuse-block layouts, and shall let the user exclude individual changes.

   KiCad dialog_update_pcb options: Relink footprints, Transfer groups, Apply design block layouts, Update footprints, Delete extra footprints, Override locks, Update fields, Remove extra fields. Altium: per-line enable checkboxes in the ECO dialog, and the Comparator settings (Generate Change Orders or Ignore Differences).

   Sources:

   - pcbnew/dialogs/dialog_update_pcb_base.h
   - https://www.altium.com/documentation/altium-designer/differences-panel

.. req:: Netlist file formats
   :id: REQ_LIB_112
   :status: proposed
   :priority: must
   :area: LIB
   :subarea: Netlist, ECO and schematic interface
   :kicad: yes
   :altium: partial
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   The board editor shall import a documented native netlist format and common third-party netlist formats (e.g. generic keyword/ASCII and Telesis/Allegro third-party formats).

   KiCad: KiCad S-expression and legacy netlists (kicad_netlist_reader, legacy_netlist_reader). Allegro: Import Logic (Cadence and third-party netlists). Altium: netlist import via a blank project.

   Sources:

   - pcbnew/netlist_reader/netlist_reader.cpp

.. req:: Persistent symbol-to-footprint link
   :id: REQ_LIB_113
   :status: proposed
   :priority: must
   :area: LIB
   :subarea: Netlist, ECO and schematic interface
   :kicad: yes
   :altium: yes
   :orcad: unknown
   :allegro: unknown
   :ticad: unassessed

   Each footprint shall store a persistent link (unique ID path) to its schematic symbol so that re-annotation of references does not break the association.

   KiCad: footprint path (KIID path) with relink by reference when needed (MAIL_PCB_UPDATE_LINKS). Altium: Unique IDs (Component Links). Allegro: unknown.

   Sources:

   - pcbnew/footprint.h
   - include/mail_type.h

.. req:: Back annotation
   :id: REQ_LIB_114
   :status: proposed
   :priority: must
   :area: LIB
   :subarea: Netlist, ECO and schematic interface
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   The board editor shall send board-side changes (reference re-annotation, footprint assignment, values, fields, net changes) back to the schematic as a reviewable change list.

   KiCad: Update Schematic from PCB (MAIL_SCH_UPDATE; references, values, footprints, nets). Altium: Design > Update Schematics. OrCAD X: PCB > Update Schematic (menu path unverified). Allegro: back-annotation to System Capture (File > Import > Layout) or a Capture swap file.

   Sources:

   - include/mail_type.h
   - https://community.cadence.com/cadence_blogs_8/b/pcb/posts/customer-support-recommended-pin-swapping-in-allegro-design-entry-cis-and-pcb-editor-flow

.. req:: Pin and gate swap with back annotation
   :id: REQ_LIB_116
   :status: proposed
   :priority: should
   :area: LIB
   :subarea: Netlist, ECO and schematic interface
   :kicad: yes
   :altium: yes
   :orcad: unknown
   :allegro: yes
   :ticad: unassessed

   The board editor shall support swapping equivalent pins and equivalent gates (as defined by swap groups from the netlist/library), update the copper nets, and back-annotate the swaps.

   KiCad: Swap Pad Nets and Swap Gate Nets ('swapPadNets', 'swapGateNets'), back-annotated through Update Schematic. Altium: Configure Pin Swapping (pin, pair and part groups), with back-annotation by swapping symbol pins or net labels. Allegro: Place > Swap > Pins/Functions, then back-annotate.

   Sources:

   - pcbnew/tools/pcb_actions.cpp
   - https://www.altium.com/documentation/altium-designer/swapping-pins-pairs-parts

.. req:: Cross-probing with the integrated schematic tool
   :id: REQ_LIB_117
   :status: proposed
   :priority: must
   :area: LIB
   :subarea: Netlist, ECO and schematic interface
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   Also covers BRD_077 (the same feature as surveyed in another area).

   Selecting a component, pin or net in the board shall highlight and select it in the schematic and vice versa, with options for cross-select, zoom-to and net highlight.

   KiCad: Kiway MAIL_CROSS_PROBE and MAIL_SELECTION (selection sync). Altium: Tools > Cross Probe (Continuous / Jump To) and Cross Select Mode. OrCAD X: layout-to-schematic cross-select with Capture.

   Sources:

   - include/mail_type.h
   - https://www.altium.com/documentation/altium-designer/cross-probing-selecting-schematics-pcb

.. req:: Documented external cross-probing interface
   :id: REQ_LIB_118
   :status: proposed
   :priority: must
   :area: LIB
   :subarea: Netlist, ECO and schematic interface
   :kicad: yes
   :altium: partial
   :orcad: partial
   :allegro: partial
   :ticad: unassessed

   The board editor shall expose a documented, local inter-process interface (e.g. socket or API) through which an external schematic tool can send and receive cross-probe and selection messages for components, pins and nets.

   KiCad: eda_dde socket on port 4242 (PCB) / 4243 (schematic), with messages "$PART:", "$PIN:", "$NET:", plus the KiCad IPC API (protobuf). Altium: DXP API (internal). Allegro: SKILL/IPC with Capture (proprietary).

   Sources:

   - common/eda_dde.cpp
   - include/eda_dde.h

.. req:: Netlist export from board
   :id: REQ_LIB_119
   :status: proposed
   :priority: should
   :area: LIB
   :subarea: Netlist, ECO and schematic interface
   :kicad: yes
   :altium: yes
   :orcad: unknown
   :allegro: yes
   :ticad: unassessed

   The board editor shall export the board's current connectivity as a netlist for comparison with the schematic.

   KiCad: MAIL_PCB_GET_NETLIST, IPC-D-356 and GenCAD exports. Altium: Design > Netlist > Create Netlist From Connected Copper. Allegro: Export Netlist.

   Sources:

   - include/mail_type.h
   - pcbnew/exporters/export_d356.cpp

Import and export of other tools' data
--------------------------------------

.. req:: Board import from other PCB tools
   :id: REQ_LIB_120
   :status: proposed
   :priority: must
   :area: LIB
   :subarea: Import and export of other tools' data
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   The tool shall import complete boards (stackup, outline, footprints, pads, tracks, vias, zones, rules where possible, text) from at least Altium, Allegro, PADS, Eagle and EasyEDA files on disk, reporting what could not be translated.

   KiCad 10 PCB_FILE_T: Altium Designer/CircuitStudio/CircuitMaker/SolidWorks PCB, Allegro (.brd binary, new in 10) and Fabmaster ASCII, CADSTAR archive, Eagle, EasyEDA (Std/Pro), gEDA, P-CAD, PADS, Legacy KiCad. Altium Import Wizard: Allegro (needs Allegro installed), OrCAD, PADS, Xpedition, Eagle, KiCad, CADSTAR, CR-5000, P-CAD. OrCAD X: Import Altium PCB, Eagle, PADS. Allegro: CAD Translators (Altium ASCII, PADS, Eagle2Allegro); no KiCad or CADSTAR.

   Sources:

   - pcbnew/pcb_io/pcb_io_mgr.h
   - pcbnew/pcb_io/\*
   - A-IF
   - https://ema-eda.com/how-to-page/how-to-import-an-altium-pcb-file-in-orcad-x-presto

.. req:: Layer mapping on import
   :id: REQ_LIB_121
   :status: proposed
   :priority: must
   :area: LIB
   :subarea: Import and export of other tools' data
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   Importers shall present a layer-mapping dialog, auto-matching foreign layers to native layers and letting the user remap or drop them.

   KiCad: Imported Layers dialog (dialog_imported_layers, plugin_common_layer_mapping). Altium: Import Wizard layer mapping. Allegro: .cnv mapping for DXF.

   Sources:

   - pcbnew/dialogs/dialog_imported_layers_base.h
   - pcbnew/pcb_io/common/plugin_common_layer_mapping.h

.. req:: Rule translation on import
   :id: REQ_LIB_122
   :status: proposed
   :priority: should
   :area: LIB
   :subarea: Import and export of other tools' data
   :kicad: partial
   :altium: yes
   :orcad: unknown
   :allegro: no
   :ticad: unassessed

   Importers shall translate design rules and net classes from the source format where expressible, and list the rules that were not translated.

   KiCad: altium_rule_transformer converts Altium rules to custom DRC rules. Allegro: Altium rules not imported. Altium Import Wizard: imports rules from supported tools.

   Sources:

   - pcbnew/pcb_io/altium/altium_rule_transformer.cpp

.. req:: Library import from other tools
   :id: REQ_LIB_123
   :status: proposed
   :priority: must
   :area: LIB
   :subarea: Import and export of other tools' data
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: unknown
   :ticad: unassessed

   The tool shall import footprint libraries from other tools' library files (e.g. Altium PcbLib/IntLib, Eagle lbr, PADS libraries, Allegro symbols) into native libraries.

   KiCad: Altium .PcbLib, Eagle .lbr, EasyEDA and gEDA via the library table, plus Import Footprint. Altium: Import Wizard / Library Importer. OrCAD X: PADS Library translator. Allegro: unknown.

   Sources:

   - pcbnew/pcb_io/pcb_io_mgr.h
   - A-IF

.. req:: Export to other PCB tools
   :id: REQ_LIB_125
   :status: proposed
   :priority: could
   :area: LIB
   :subarea: Import and export of other tools' data
   :kicad: partial
   :altium: yes
   :orcad: unknown
   :allegro: partial
   :ticad: unassessed

   The tool could export the board in a format readable by other PCB tools (e.g. a neutral ASCII interchange or another tool's ASCII format).

   Altium: exports Specctra, P-CAD ASCII PCB, Protel PCB 2.8 ASCII, CircuitMaker/CircuitStudio. KiCad: neutral formats only (Specctra DSN, GenCAD, IPC-2581, ODB++). Allegro: IPC-2581 and Specctra.

   Sources:

   - A-IF
   - pcbnew/exporters/export_gencad.cpp

.. req:: Neutral manufacturing/CAD data exchange
   :id: REQ_LIB_127
   :status: proposed
   :priority: must
   :area: LIB
   :subarea: Import and export of other tools' data
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   The tool shall export IPC-2581, ODB++, GenCAD, IPC-D-356 and HyperLynx for downstream CAM, test and analysis tools.

   KiCad: IPC-2581, ODB++, GenCAD, IPC-D-356, HyperLynx (.hyp). Altium: IPC-2581, ODB++, HyperLynx, Ansys EDB, Simbeor. Allegro: IPC-2581 (Rev A/B), ODB++ via the Valor ODB++ Inside add-on, Cadence SI formats.

   Sources:

   - pcbnew/exporters/
   - kicad/cli/command_pcb_export_ipc2581.cpp
   - kicad/cli/command_pcb_export_odb.cpp
   - A-IF

.. req:: Import of manufacturing data back to a board
   :id: REQ_LIB_128
   :status: proposed
   :priority: could
   :area: LIB
   :subarea: Import and export of other tools' data
   :kicad: partial
   :altium: yes
   :orcad: unknown
   :allegro: partial
   :ticad: unassessed

   The tool could reconstruct a board from Gerber/drill, ODB++ or IPC-2581 data (with copper converted to tracks, pads and regions) for reverse engineering.

   Altium: CAM Editor imports Gerber, ODB++, IPC-D-356 and NC drill, with conversion to a PCB document (KB). Allegro: IPC-2581 stackup import via Cross-Section Editor; board import "for viewing only". KiCad: GerbView can export Gerber layers to a PCB.

   Sources:

   - gerbview/export_to_pcbnew.cpp
   - https://www.altium.com/documentation/altium-designer/cam-editor-imports-exports
   - https://community.cadence.com/cadence_blogs_8/b/pcb/posts/exchanging-stackup-using-ipc2581

.. req:: Stackup exchange
   :id: REQ_LIB_129
   :status: proposed
   :priority: should
   :area: LIB
   :subarea: Import and export of other tools' data
   :kicad: partial
   :altium: yes
   :orcad: unknown
   :allegro: yes
   :ticad: unassessed

   The tool shall import and export the layer stackup in a neutral format (e.g. IPC-2581 stackup) for fabricator and SI-tool exchange.

   Allegro Cross-Section Editor: Import/Export IPC-2581 stackup. Altium: Layer Stack Manager import/export. KiCad: stackup in IPC-2581/ODB++ export, and import from another board.

   Sources:

   - https://community.cadence.com/cadence_blogs_8/b/pcb/posts/exchanging-stackup-using-ipc2581

.. req:: Graphics import (DXF/SVG)
   :id: REQ_LIB_130
   :status: proposed
   :priority: must
   :area: LIB
   :subarea: Import and export of other tools' data
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   The board and footprint editors shall import DXF and SVG graphics onto a chosen layer with scale, units, line width, origin/interactive placement and grouping, optionally converting closed shapes to filled polygons.

   KiCad: Import Graphics (DXF, SVG; placement, layer, scale, group, fix discontinuities), with drag-and-drop import ('ddImportGraphics'). Altium: DXF/DWG import and SVG via Place > Graphics. OrCAD X/Allegro: DXF In.

   Sources:

   - pcbnew/import_gfx/graphics_importer_pcbnew.cpp
   - https://www.altium.com/documentation/altium-designer/design-tools-interfacing/autocad-dxf-import-export

.. req:: Image to footprint or logo conversion
   :id: REQ_LIB_131
   :status: proposed
   :priority: should
   :area: LIB
   :subarea: Import and export of other tools' data
   :kicad: yes
   :altium: yes
   :orcad: unknown
   :allegro: partial
   :ticad: unassessed

   The tool shall convert a raster image (PNG/JPEG/BMP) into vectorised polygons on a chosen layer (silk, copper, mask, user) at a given size/DPI with threshold and invert options, outputting a footprint or placing directly.

   KiCad: Image Converter (bitmap2component, potrace vectorisation; outputs footprint, symbol, PostScript, drawing sheet). Altium: Place > Graphics, Import Image (JPG/BMP/PNG/SVG; Inverted Levels, Union, DPI). Allegro: File > Import > Logo (monochrome BMP to lines). OrCAD X: unknown.

   Sources:

   - bitmap2component/bitmap2component.h
   - https://www.altium.com/documentation/altium-designer/pcb-dlg-importimagepropertiesformimport-image-ad
   - https://community.cadence.com/cadence_technology_forums/pcb-design/f/allegro-x-pcb-editor/64968/idea-for-improvement-with-file-import-logo-feature

.. req:: Bitmap image objects
   :id: REQ_LIB_132
   :status: proposed
   :priority: could
   :area: LIB
   :subarea: Import and export of other tools' data
   :kicad: yes
   :altium: yes
   :orcad: unknown
   :allegro: unknown
   :ticad: unassessed

   The board and footprint editors could place reference bitmap images (e.g. for tracing mechanical drawings) on a non-fabricated layer.

   KiCad: reference images (PCB_REFERENCE_IMAGE). Altium: image import. Others: unknown.

   Sources:

   - pcbnew/pcb_reference_image.h

.. req:: Command-line import and export
   :id: REQ_LIB_133
   :status: proposed
   :priority: should
   :area: LIB
   :subarea: Import and export of other tools' data
   :kicad: yes
   :altium: partial
   :orcad: unknown
   :allegro: yes
   :ticad: unassessed

   All import and export translators shall be runnable from a command-line interface with options equivalent to the dialogs.

   KiCad: 'kicad-cli pcb import' and 'pcb export' (step, glb, vrml, dxf, gencad, ipc2581, ipcd356, odb, svg, pdf, pos, drill). Allegro: batch translators and SKILL. Altium: OutJobs (GUI-driven, with a scripting API).

   Sources:

   - kicad/cli/command_pcb_import.cpp
   - kicad/cli/command_pcb_export_3d.cpp

Design reuse
------------

.. req:: Design-block libraries
   :id: REQ_LIB_134
   :status: proposed
   :priority: must
   :area: LIB
   :subarea: Design reuse
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   The tool shall store reusable board fragments (components with relative placement, routing, zones, graphics and rule areas, optionally with linked schematic) in browsable libraries with preview, description and keywords.

   KiCad 10: Design Blocks panel ('showDesignBlockPanel') and design block libraries (design_block_io), with PCB layout stored with schematic. Altium: Design Reuse panel (Reuse Blocks, Snippets, Device/Managed Sheets). Allegro: reuse modules (.mdd) and the Pulse Module Manager. OrCAD X: Place Replicate modules (.mdd).

   Sources:

   - common/design_block_io.cpp
   - pcbnew/pcb_design_block_utils.cpp
   - https://www.altium.com/documentation/altium-designer/design-reuse

.. req:: Apply block layout to netlist-matched parts
   :id: REQ_LIB_135
   :status: proposed
   :priority: must
   :area: LIB
   :subarea: Design reuse
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   When a reuse block's circuit already exists in the netlist, the tool shall apply the stored layout to the matching footprints (matching by hierarchy/ID) and remap nets.

   KiCad: Apply Design Block Layout ('applyDesignBlockLayout'), plus "Apply design block layouts" in Update PCB. Altium: Reuse Blocks placed through the ECO. Allegro/OrCAD: Place Replicate Apply (.mdd) to matched circuits, with 'module_instance_no_rename'.

   Sources:

   - pcbnew/tools/pcb_actions.cpp
   - pcbnew/dialogs/dialog_update_pcb_base.h
   - https://community.cadence.com/cadence_blogs_8/b/pcb/posts/what-s-good-about-allegro-placement-replication-fine-tuning-look-to-spb16-3-and-see

.. req:: Save selection as reuse block and keep linked
   :id: REQ_LIB_136
   :status: proposed
   :priority: should
   :area: LIB
   :subarea: Design reuse
   :kicad: yes
   :altium: yes
   :orcad: unknown
   :allegro: yes
   :ticad: unassessed

   The user shall save a selection from a board as a new or updated reuse block, and placed instances shall keep a link to the block so later block changes can be propagated.

   KiCad: Save to Linked Design Block / Place Linked Design Block. Altium: Reuse Block revisions in the Workspace. Allegro: Pulse Module Manager updates modules in layout.

   Sources:

   - pcbnew/tools/pcb_actions.cpp
   - https://community.cadence.com/cadence_technology_forums/pcb-design/f/allegro-x-pulse-edm/59762/updating-modules-in-layout-with-pulse-module-manager

.. req:: Stackup-tolerant reuse
   :id: REQ_LIB_137
   :status: proposed
   :priority: could
   :area: LIB
   :subarea: Design reuse
   :kicad: unknown
   :altium: unknown
   :orcad: unknown
   :allegro: yes
   :ticad: unassessed

   Reuse blocks shall be placeable into boards with a different layer count by mapping layers by name or function, reporting unmappable content.

   Allegro: REUSE across different layer counts if layer names match. KiCad: blocks are stored as board files, with layer mapping on paste (unknown).

   Sources:

   - https://community.cadence.com/cadence_technology_forums/pcb-design/f/allegro-x-pcb-editor/51126/reuse-module-with-different-stackup

.. req:: Snippets (graphics-only reuse)
   :id: REQ_LIB_138
   :status: proposed
   :priority: should
   :area: LIB
   :subarea: Design reuse
   :kicad: yes
   :altium: yes
   :orcad: unknown
   :allegro: partial
   :ticad: unassessed

   The tool shall store and paste unconnected board snippets (graphics, cutouts, mechanical patterns, net-less copper) from a library.

   Altium: Snippets (local and Workspace). KiCad: design blocks without a schematic. Allegro: mechanical symbols.

   Sources:

   - https://www.altium.com/documentation/altium-designer/design-reuse
   - common/design_block.cpp

