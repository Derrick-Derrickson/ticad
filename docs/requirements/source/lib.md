# Libraries, 3D and data exchange

## Footprint editor: pads

### Standard pad shapes
- ID: REQ_LIB_001
- Statement: ticad shall provide circular, rectangular, oval, rounded-rectangle, chamfered-rectangle, trapezoidal and octagonal pad shapes, with a corner radius as a ratio or an absolute value on rounded rectangles and selectable corners on chamfered rectangles.
- Detail: KiCad offers circle, rect, oval, trapezoid, roundrect, chamfered rect and custom. Altium adds donut shapes. The Allegro and OrCAD X Padstack Editor offers circle, square, oblong, rectangle, rounded and chamfered rectangle, octagon and donut.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/padstack.h; kicad:pcbnew/dialogs/dialog_pad_properties.cpp; https://www.altium.com/documentation/altium-designer/pcb-pad-properties; https://community.cadence.com/cadence_blogs_8/b/pcb/posts/why-move-up-to-allegro-17-2-2016-new-padstack-editor-more-than-just-a-new-gui-reason-3-of-10
- Was: SRV_LIB_001

### Custom pad shapes
- ID: REQ_LIB_002
- Statement: ticad shall build a custom pad shape from polygons, lines, arcs, circles and rectangles around an anchor pad.
- Detail: KiCad: custom pads with primitives and an anchor shape, plus Explode Pad and Recombine Pad; zone clearance can follow the outline or the convex hull. Altium: Custom Shape pads edited by vertex, or created from a Region. Allegro: shape symbols (.ssm) used as pad geometry.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/padstack.h; kicad:pcbnew/tools/pcb_actions.cpp; https://www.altium.com/documentation/altium-designer/pcb-pad-properties; https://community.cadence.com/cadence_technology_forums/pcb-design/f/pcb-design/5491/allegro-padstacks-defined-geometry-vs-flash
- Was: SRV_LIB_002

### Pad creation from graphics
- ID: REQ_LIB_003
- Statement: ticad shall convert selected drawn graphics into a custom pad.
- Detail: KiCad: custom pads with primitives and an anchor shape, plus Explode Pad and Recombine Pad; zone clearance can follow the outline or the convex hull. Altium: Custom Shape pads edited by vertex, or created from a Region. Allegro: shape symbols (.ssm) used as pad geometry.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/padstack.h; kicad:pcbnew/tools/pcb_actions.cpp; https://www.altium.com/documentation/altium-designer/pcb-pad-properties; https://community.cadence.com/cadence_technology_forums/pcb-design/f/pcb-design/5491/allegro-padstacks-defined-geometry-vs-flash
- Was: SRV_LIB_002

### Custom pad explosion
- ID: REQ_LIB_004
- Statement: ticad shall break a custom pad back into its graphic primitives.
- Detail: KiCad: custom pads with primitives and an anchor shape, plus Explode Pad and Recombine Pad; zone clearance can follow the outline or the convex hull. Altium: Custom Shape pads edited by vertex, or created from a Region. Allegro: shape symbols (.ssm) used as pad geometry.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/padstack.h; kicad:pcbnew/tools/pcb_actions.cpp; https://www.altium.com/documentation/altium-designer/pcb-pad-properties; https://community.cadence.com/cadence_technology_forums/pcb-design/f/pcb-design/5491/allegro-padstacks-defined-geometry-vs-flash
- Was: SRV_LIB_002

### Per-layer pad shape modes
- ID: REQ_LIB_005
- Statement: ticad shall let a padstack define the copper shape and size per copper layer in three modes: identical on all layers, top with inner and bottom, and fully per layer.
- Detail: KiCad PADSTACK modes: NORMAL, FRONT_INNER_BACK, CUSTOM. Altium: Simple, Top-Middle-Bottom, Full Stack. Allegro Padstack Editor: a Design Layers tab with a row per begin, internal and end layer and per named layer.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/padstack.h; https://www.altium.com/documentation/altium-designer/pcb-pad-properties; https://community.cadence.com/cadence_blogs_8/b/pcb/posts/whats-new-in-allegro-x-pcb-editor-in-release-231
- Was: SRV_LIB_003

### Per-layer anti-pad shape
- ID: REQ_LIB_006
- Statement: ticad shall let a padstack carry an optional anti-pad shape on each copper layer that overrides the rule-derived plane clearance.
- Detail: Allegro: per-layer Regular Pad, Thermal Relief, Anti Pad and Keepout columns; thermal shapes can be flash symbols (.fsm). KiCad derives anti-pads and thermals from clearance and zone rules, with per-pad overrides. Altium derives them from power plane rules plus pad and via templates.
- Found in: KiCad partial; Altium partial; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: https://community.cadence.com/cadence_blogs_8/b/pcb/posts/why-move-up-to-allegro-17-2-2016-new-padstack-editor-more-than-just-a-new-gui-reason-3-of-10; kicad:pcbnew/pad.h
- Was: SRV_LIB_004

### Per-layer thermal relief shape
- ID: REQ_LIB_007
- Statement: ticad shall let a padstack carry an optional thermal relief shape on each copper layer that overrides the rule-derived thermal relief.
- Detail: Allegro: per-layer Regular Pad, Thermal Relief, Anti Pad and Keepout columns; thermal shapes can be flash symbols (.fsm). KiCad derives anti-pads and thermals from clearance and zone rules, with per-pad overrides. Altium derives them from power plane rules plus pad and via templates.
- Found in: KiCad partial; Altium partial; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: https://community.cadence.com/cadence_blogs_8/b/pcb/posts/why-move-up-to-allegro-17-2-2016-new-padstack-editor-more-than-just-a-new-gui-reason-3-of-10; kicad:pcbnew/pad.h
- Was: SRV_LIB_004

### Per-layer pad route keepout
- ID: REQ_LIB_008
- Statement: ticad shall let a padstack carry an optional route keepout on each copper layer.
- Detail: Allegro: per-layer Regular Pad, Thermal Relief, Anti Pad and Keepout columns; thermal shapes can be flash symbols (.fsm). KiCad derives anti-pads and thermals from clearance and zone rules, with per-pad overrides. Altium derives them from power plane rules plus pad and via templates.
- Found in: KiCad partial; Altium partial; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: https://community.cadence.com/cadence_blogs_8/b/pcb/posts/why-move-up-to-allegro-17-2-2016-new-padstack-editor-more-than-just-a-new-gui-reason-3-of-10; kicad:pcbnew/pad.h
- Was: SRV_LIB_004

### Per-pad thermal relief overrides
- ID: REQ_LIB_009
- Statement: ticad shall let the user override, for each pad, the zone connection style (solid, thermal relief, none or inherited), the thermal spoke width, the thermal gap and the spoke angle.
- Detail: KiCad pad properties: Connection to Zones and thermal relief spoke width, gap and angle. Altium sets these with Polygon Connect Style rules scoped to a pad. Allegro uses thermal shapes per padstack, or dynamic thermals from shape parameters.
- Found in: KiCad yes; Altium partial; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/dialogs/dialog_pad_properties_base.h; https://www.altium.com/documentation/altium-designer/pcb-plane-rule-polygon-connect-style; https://community.cadence.com/cadence_blogs_8/b/pcb/posts/whats-new-in-allegro-x-pcb-editor-in-release-231
- Was: SRV_LIB_005

### Pad types
- ID: REQ_LIB_010
- Statement: ticad shall distinguish plated through-hole, SMD, edge-connector, non-plated hole and aperture-only pad types, where an aperture-only pad has no copper.
- Detail: KiCad pad types: PTH, SMD, Edge Connector, NPTH (mechanical) and SMD Aperture. Altium: a Plated checkbox and single-layer pads on any layer. Allegro: plated or non-plated drill, with SMD pads defined by having no drill.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/pad.h; https://www.altium.com/documentation/altium-designer/pcb-pad-properties
- Was: SRV_LIB_006

### Drill and slot definition
- ID: REQ_LIB_011
- Statement: ticad shall define pad holes as round or slotted with independent X and Y sizes, an offset from the pad centre and a plating state.
- Detail: KiCad: drill shape circle or oblong, plus Offset X and Y. Altium: Round, Rectangular and Slot holes, and a Copper Offset from the hole centre. Allegro: circle, square, oval slot and rectangle slot, with drill tolerances and drill symbol figure and characters.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/padstack.h; https://www.altium.com/documentation/altium-designer/pcb-pad-properties
- Was: SRV_LIB_007

### Drill tolerance and symbol
- ID: REQ_LIB_012
- Statement: ticad shall store a drill tolerance and a drill-chart symbol on each drilled pad and via for use in the drill table and the fabrication drawing.
- Detail: Allegro Padstack Editor Drill tab: tolerance, figure, characters and non-standard drill type (laser, plasma, punch, wet or dry etching). KiCad generates drill map symbols automatically. Altium assigns drill symbols in the Drill Table settings.
- Found in: KiCad partial; Altium partial; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: https://community.cadence.com/cadence_technology_forums/pcb-design/f/allegro-x-pcb-editor/57509/how-to-force-pcb-designer-to-update-existing-design-padstacks-with-newly-added-drill-tolerances; kicad:pcbnew/exporters/gendrill_writer_base.cpp
- Was: SRV_LIB_008

### Back-drill definition
- ID: REQ_LIB_013
- Statement: ticad shall define back-drilling of a via or through-hole pad from the top side, the bottom side or both, to a drill-stop layer or a maximum stub length.
- Detail: KiCad 10 PADSTACK: BACKDRILL_MODE (none, bottom, top, both) and POST_MACHINING_PROPS (mode, size, depth, angle). Allegro 23.1: counterbore and countersink from the primary or secondary side (Secondary Drill tab), with backdrill setup options. Altium: counterbore and countersink pad holes, which CoDesigner passes to MCAD.
- Found in: KiCad yes; Altium yes; OrCAD X partial; Allegro X yes
- Priority: should
- Sources: kicad:pcbnew/padstack.h; https://community.cadence.com/cadence_blogs_8/b/pcb/posts/whats-new-in-allegro-x-pcb-editor-in-release-231; https://www.altium.com/documentation/altium-codesigner/new; kicad:pcbnew/dialogs/dialog_track_via_properties_base.h; https://www.altium.com/documentation/altium-designer/pcb/defining-layer-stack; https://altium.com/documentation/altium-designer/pcb-high-speed-rule-max-via-stub-length-back-drilling
- Was: SRV_LIB_009, SRV_BRD_029, SRV_RTE_080

### Counterbore and countersink definition
- ID: REQ_LIB_014
- Statement: ticad shall define counterbore and countersink post-machining in a padstack from either side, with a diameter, a depth and an angle.
- Detail: KiCad 10 PADSTACK: BACKDRILL_MODE (none, bottom, top, both) and POST_MACHINING_PROPS (mode, size, depth, angle). Allegro 23.1: counterbore and countersink from the primary or secondary side (Secondary Drill tab), with backdrill setup options. Altium: counterbore and countersink pad holes, which CoDesigner passes to MCAD.
- Found in: KiCad yes; Altium yes; OrCAD X unknown; Allegro X yes
- Priority: should
- Sources: kicad:pcbnew/padstack.h; https://community.cadence.com/cadence_blogs_8/b/pcb/posts/whats-new-in-allegro-x-pcb-editor-in-release-231; https://www.altium.com/documentation/altium-codesigner/new
- Was: SRV_LIB_009

### Via protection properties
- ID: REQ_LIB_015
- Statement: ticad shall record tenting, plugging, filling and capping per side on a padstack so that the IPC-4761 via protection types can be specified and exported.
- Detail: KiCad 10: MASK_LAYER_PROPS has_covering and has_plugging, and DRILL_PROPS is_filled and is_capped. Altium: Tented, plus fill and cap types in pad and via templates. Allegro: via fill and plugging attributes are not confirmed.
- Found in: KiCad yes; Altium yes; OrCAD X unknown; Allegro X unknown
- Priority: should
- Sources: kicad:pcbnew/padstack.h; https://www.altium.com/documentation/altium-designer/components-libraries/pad-via-templates-libraries; kicad:pcbnew/pcb_track.h
- Was: SRV_LIB_010, SRV_RTE_081

### Solder mask and paste per pad
- ID: REQ_LIB_016
- Statement: ticad shall let the user set, for each pad, the solder-mask expansion, the paste expansion (absolute or ratio) and mask and paste on or off per outer side, defaulting to the board values when unset.
- Detail: KiCad MASK_LAYER_PROPS: solder_mask_margin, solder_paste_margin, ratio, has_solder_mask and has_solder_paste. Altium: Solder and Paste Mask Expansion by Rule, Manual or Custom Shape with an offset. Allegro: SOLDERMASK and PASTEMASK layers in the padstack; OrCAD X 25.1 edits mask in the canvas from the Property panel.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/padstack.h; https://www.altium.com/documentation/altium-designer/pcb-pad-properties; https://www.ema-eda.com/ema-resources/videos/in-design-pad-editing-in-orcad-x-25-1/
- Was: SRV_LIB_011

### Paste apertures independent of copper
- ID: REQ_LIB_017
- Statement: ticad shall let the user define paste apertures independent of the copper pad, such as a window-pane pattern on an exposed thermal pad, that carry no connectivity.
- Detail: KiCad: aperture pads or graphics on the paste layer. Altium: Custom Shape mask expansions, or regions on the paste layer. Allegro: paste shapes drawn in the symbol, with null paste in the padstack.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/pad.h; https://www.altium.com/documentation/altium-designer/pcb-pad-properties; https://community.cadence.com/cadence_technology_forums/pcb-design/f/allegro-x-pcb-editor/43544/how-tomake-a-custom-pastemask-shape
- Was: SRV_LIB_012

### Pad fabrication property
- ID: REQ_LIB_018
- Statement: ticad shall assign each pad one fabrication property from none, BGA, global fiducial, local fiducial, test point, heatsink, castellated, mechanical and press-fit.
- Detail: KiCad PAD_PROP enum maps to Gerber X2 attributes, and checks and outputs honour the value. Altium: a Testpoint property for fabrication or assembly; no dedicated castellated or fiducial flag is documented. Allegro: a testpoint property and fiducial symbols.
- Found in: KiCad yes; Altium partial; OrCAD X unknown; Allegro X partial
- Priority: must
- Sources: kicad:pcbnew/padstack.h; https://www.altium.com/documentation/altium-designer/pcb-pad-properties
- Was: SRV_LIB_013

### Test point designation
- ID: REQ_LIB_019
- Statement: ticad shall let the user mark a pad or via as a fabrication test point or an assembly test point on a chosen side.
- Detail: Marked points feed test-point reports and IPC-D-356 export. Altium: Testpoint checkboxes per pad and via, plus the Testpoint Style and Usage rules. KiCad: the TESTPOINT pad property; Allegro: Testprep.
- Found in: KiCad partial; Altium yes; OrCAD X unknown; Allegro X yes
- Priority: should
- Sources: kicad:pcbnew/exporters/export_d356.cpp; https://www.altium.com/documentation/altium-designer/pcb-pad-properties
- Was: SRV_LIB_014

### Pad number
- ID: REQ_LIB_020
- Statement: ticad shall give each pad an alphanumeric pad number that need not be unique within the footprint.
- Detail: KiCad: pad number, pin function and pin type shown on the pad when zoomed in. Altium: Designator plus net from the ECO. Allegro: pin number, with pin name and pin use from the device file.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/pad.h
- Was: SRV_LIB_015

### Pad pin function and type
- ID: REQ_LIB_021
- Statement: ticad shall store on each pad a pin function name and an electrical pin type taken from the netlist.
- Detail: KiCad: pad number, pin function and pin type shown on the pad when zoomed in. Altium: Designator plus net from the ECO. Allegro: pin number, with pin name and pin use from the device file.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/pad.h
- Was: SRV_LIB_015

### Pad-to-die length and delay
- ID: REQ_LIB_022
- Statement: ticad shall store an optional pad-to-die length or delay on each pad and add it to the net length used in length matching.
- Detail: KiCad: pad-to-die length and delay (SetPadToDieLength, GetPadToDieDelay). Altium: Pin Package Length in the footprint pad properties. Allegro: a PIN_DELAY property on pins.
- Found in: KiCad yes; Altium yes; OrCAD X unknown; Allegro X yes
- Priority: should
- Sources: kicad:pcbnew/pad.h; https://www.altium.com/documentation/altium-designer/pcb-pad-properties
- Was: SRV_LIB_016

### Net-tie pad groups
- ID: REQ_LIB_023
- Statement: ticad shall let a footprint declare net-tie pad groups whose members DRC accepts as deliberately shorted.
- Detail: KiCad: net-tie pad groups (CheckNetTiePadGroups), jumper pad groups, and duplicate pad numbers treated as jumpers. Altium: Jumper ID (1-1000) on pads, and the Net Tie component type.
- Found in: KiCad yes; Altium yes; OrCAD X unknown; Allegro X partial
- Priority: should
- Sources: kicad:pcbnew/footprint.h; kicad:pcbnew/footprint.cpp; https://www.altium.com/documentation/altium-designer/pcb-pad-properties
- Was: SRV_LIB_017

### Jumper pad groups
- ID: REQ_LIB_024
- Statement: ticad shall let a footprint declare jumper pad groups whose members netlisting treats as internally connected.
- Detail: KiCad: net-tie pad groups (CheckNetTiePadGroups), jumper pad groups, and duplicate pad numbers treated as jumpers. Altium: Jumper ID (1-1000) on pads, and the Net Tie component type.
- Found in: KiCad yes; Altium yes; OrCAD X unknown; Allegro X partial
- Priority: should
- Sources: kicad:pcbnew/footprint.h; kicad:pcbnew/footprint.cpp; https://www.altium.com/documentation/altium-designer/pcb-pad-properties
- Was: SRV_LIB_017

### Interactive pad renumbering
- ID: REQ_LIB_025
- Statement: ticad shall provide an interactive renumbering tool that assigns pad numbers in click order or by geometric sweep from a start value, an increment and an optional prefix.
- Detail: KiCad: Renumber Pads (enumeratePads; dialog_enum_pads with first number, increment and prefix). Altium: no dedicated renumber command was found in the documentation. Allegro: pin renumbering in the symbol editor, command name unverified.
- Found in: KiCad yes; Altium unknown; OrCAD X unknown; Allegro X unknown
- Priority: must
- Sources: kicad:pcbnew/dialogs/dialog_enum_pads.cpp; kicad:pcbnew/tools/pcb_actions.cpp
- Was: SRV_LIB_018

### Pad array creation
- ID: REQ_LIB_026
- Statement: ticad shall create linear and circular pad arrays with automatic numbering schemes: numeric, alphabetic, and BGA-style row and column letters that skip the letters I, O, Q, S, X and Z.
- Detail: KiCad Create Array dialog: grid and circular arrays with numbering options including BGA style. Altium: Paste Special > Paste Array. Allegro: Add Pin with rows, columns and a pin-number increment.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/dialogs/dialog_create_array.cpp; https://www.altium.com/documentation/altium-designer/pcb-libraries
- Was: SRV_LIB_019

### Tabular pad editing
- ID: REQ_LIB_027
- Statement: ticad shall offer a spreadsheet view of every pad in a footprint, with number, position, size, shape, drill and type columns, for bulk inspection and editing.
- Detail: KiCad 10: Pad Table (padTable, dialog_fp_edit_pad_table). OrCAD X HotFix 003: spreadsheet-like pin-location editing in the Presto footprint editor. Altium: the PCB List panel.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X unknown
- Priority: should
- Sources: kicad:pcbnew/dialogs/dialog_fp_edit_pad_table.cpp; https://resources.pcb.cadence.com/vidyard-all-players-12/orcad-x-feature-new-features-in-presto-footprint-editor
- Was: SRV_LIB_020

### Default pad properties
- ID: REQ_LIB_028
- Statement: ticad shall apply user-defined default properties to each new pad.
- Detail: KiCad: Default Pad Properties, plus Push Pad Properties to other pads with shape and type filters. Altium: Find Similar Objects followed by a Properties edit. Allegro: padstack replace (Tools > Padstack > Replace).
- Found in: KiCad yes; Altium yes; OrCAD X unknown; Allegro X yes
- Priority: should
- Sources: kicad:pcbnew/dialogs/dialog_push_pad_properties.cpp; kicad:pcbnew/tools/pcb_actions.cpp
- Was: SRV_LIB_021

### Pad property copy to similar pad
- ID: REQ_LIB_029
- Statement: ticad shall copy the properties of one pad to every similar pad in the footprint or on the board.
- Detail: KiCad: Default Pad Properties, plus Push Pad Properties to other pads with shape and type filters. Altium: Find Similar Objects followed by a Properties edit. Allegro: padstack replace (Tools > Padstack > Replace).
- Found in: KiCad yes; Altium yes; OrCAD X unknown; Allegro X yes
- Priority: should
- Sources: kicad:pcbnew/dialogs/dialog_push_pad_properties.cpp; kicad:pcbnew/tools/pcb_actions.cpp
- Was: SRV_LIB_021

### Unused-layer pad removal
- ID: REQ_LIB_030
- Statement: ticad shall remove or keep the copper annulus of through-hole pads and vias on layers where they have no connection, selectable per pad and globally.
- Detail: KiCad: Remove Unused Pads (dialog_unused_pad_layers) and UNCONNECTED_LAYER_MODE. Altium: remove unused pad shapes. Allegro: dynamic unused pad suppression.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: kicad:pcbnew/dialogs/dialog_unused_pad_layers.cpp; kicad:pcbnew/padstack.h
- Was: SRV_LIB_022, SRV_BRD_113

## Padstack and via libraries

### Padstack editor
- ID: REQ_LIB_031
- Statement: ticad shall provide a padstack editor that creates, edits and previews named pad and via padstacks with layer, drill, mask, paste and post-machining definitions.
- Detail: Allegro X and OrCAD X Padstack Editor (.pad files) has Start, Drill, Secondary Drill, Drill Symbol, Drill Offset, Design Layers and Mask Layers tabs, plus a 2D and 3D preview. Altium: the Pad Via Template Editor. KiCad has no standalone padstack objects, because each pad or via holds its own padstack.
- Found in: KiCad no; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: https://community.cadence.com/cadence_blogs_8/b/pcb/posts/why-move-up-to-allegro-17-2-2016-new-padstack-editor-more-than-just-a-new-gui-reason-3-of-10; https://www.altium.com/documentation/altium-designer/components-libraries/pad-via-templates-libraries
- Was: SRV_LIB_023

### Padstack libraries
- ID: REQ_LIB_032
- Statement: ticad shall store named pad and via definitions in project or global libraries that footprints and boards share.
- Detail: Altium: .PvLib Pad Via Library and the Pad Via Library panel, with templates created from pads selected on a board. Allegro: padstack library directories on padpath. KiCad has none, because via sizes are net class and rule values only.
- Found in: KiCad no; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: https://www.altium.com/documentation/altium-designer/components-libraries/pad-via-templates-libraries
- Was: SRV_LIB_024

### Padstack update from library
- ID: REQ_LIB_033
- Statement: ticad shall update the padstacks placed on a board from their library definitions on request, keeping local overrides when the user selects that option.
- Detail: Allegro: Tools > Padstack > Refresh, and Place > Update Symbols with Update symbol padstacks from library and Reset customizable drill data. Altium: templates linked to a library can be updated. KiCad: only by updating whole footprints.
- Found in: KiCad partial; Altium yes; OrCAD X unknown; Allegro X yes
- Priority: should
- Sources: https://community.cadence.com/cadence_technology_forums/pcb-design/f/allegro-x-pcb-editor/59071/allegro-design-17-4-after-revising-pad-stack-what-is-preventing-me-from-updating-the-pad-stack-in-the-design
- Was: SRV_LIB_025

### Padstack update report
- ID: REQ_LIB_034
- Statement: ticad shall report each padstack that an update from the library changed.
- Detail: Allegro: Tools > Padstack > Refresh, and Place > Update Symbols with Update symbol padstacks from library and Reset customizable drill data. Altium: templates linked to a library can be updated. KiCad: only by updating whole footprints.
- Found in: KiCad partial; Altium yes; OrCAD X unknown; Allegro X yes
- Priority: should
- Sources: https://community.cadence.com/cadence_technology_forums/pcb-design/f/allegro-x-pcb-editor/59071/allegro-design-17-4-after-revising-pad-stack-what-is-preventing-me-from-updating-the-pad-stack-in-the-design
- Was: SRV_LIB_025

### Parametric padstack sizing
- ID: REQ_LIB_035
- Statement: ticad shall recompute dependent padstack dimensions, such as mask expansion and anti-pad clearance, when the base pad size changes.
- Detail: OrCAD X Presto: parametric SMD padstacks. KiCad: rule-derived mask, paste and clearance values. Altium: rule-based expansions.
- Found in: KiCad partial; Altium partial; OrCAD X yes; Allegro X unknown
- Priority: could
- Sources: https://resources.pcb.cadence.com/vidyard-all-players-12/orcad-x-feature-new-features-in-presto-footprint-editor
- Was: SRV_LIB_026

### Padstack search when adding pins
- ID: REQ_LIB_036
- Statement: ticad shall let the user search library and in-design padstacks, with a preview, when adding a pin in the footprint editor.
- Detail: OrCAD X: Add Pin using Search in the floating toolbar, with padstack preview. Altium: template selection in the pad properties.
- Found in: KiCad no; Altium yes; OrCAD X yes; Allegro X unknown
- Priority: could
- Sources: https://resources.pcb.cadence.com/vidyard-all-players-12/orcad-x-feature-new-features-in-presto-footprint-editor
- Was: SRV_LIB_027

### Blind, buried and micro via padstacks
- ID: REQ_LIB_037
- Statement: ticad shall define blind, buried and micro via padstacks with start and end layers.
- Detail: KiCad: via types through, blind, buried and micro, with layer pairs. Altium: via templates with a layer span. Allegro 23.1 adds laser drill definitions.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/pcb_track.h; https://community.cadence.com/cadence_blogs_8/b/pcb/posts/whats-new-in-allegro-x-pcb-editor-in-release-231
- Was: SRV_LIB_028

### Slotted micro via holes
- ID: REQ_LIB_038
- Statement: ticad shall define oval and rectangular slotted holes in micro via padstacks.
- Detail: Allegro 23.1: oval and rectangular slots for microvia padstacks, and drilled holes and slots before plating.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/pcb_track.h; https://community.cadence.com/cadence_blogs_8/b/pcb/posts/whats-new-in-allegro-x-pcb-editor-in-release-231
- Was: SRV_LIB_028

## Footprint editor: graphics, text and properties

### Footprint layers
- ID: REQ_LIB_039
- Statement: ticad shall provide footprint layers for copper, silkscreen, fabrication, courtyard, mask, paste, adhesive and user graphics.
- Detail: KiCad: front and back layer pairs (Silk, Fab, CrtYd, Mask, Paste, Adhesive) and User layers. Altium: component layer pairs typed Assembly, Courtyard, 3D Body, Designator, Value, Glue Points and Component Outline, with unlimited mechanical layers. Allegro: classes and subclasses such as PACKAGE GEOMETRY/ASSEMBLY_TOP, PLACE_BOUND_TOP, SILKSCREEN_TOP and DFA_BOUND_TOP.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:include/layer_ids.h; https://www.altium.com/documentation/altium-designer/mechanical-layers
- Was: SRV_LIB_029

### Footprint layer swap on flip
- ID: REQ_LIB_040
- Statement: ticad shall swap the top and bottom footprint layer pairs when the user flips a footprint to the other side.
- Detail: KiCad: front and back layer pairs (Silk, Fab, CrtYd, Mask, Paste, Adhesive) and User layers. Altium: component layer pairs typed Assembly, Courtyard, 3D Body, Designator, Value, Glue Points and Component Outline, with unlimited mechanical layers. Allegro: classes and subclasses such as PACKAGE GEOMETRY/ASSEMBLY_TOP, PLACE_BOUND_TOP, SILKSCREEN_TOP and DFA_BOUND_TOP.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:include/layer_ids.h; https://www.altium.com/documentation/altium-designer/mechanical-layers
- Was: SRV_LIB_029

### Footprint courtyard
- ID: REQ_LIB_041
- Statement: ticad shall store a courtyard outline on each side of a footprint for use in overlap checks.
- Detail: KiCad: F.CrtYd and B.CrtYd, with DRC for missing, malformed and overlapping courtyards and an allow-missing-courtyard attribute. Allegro: PLACE_BOUND_TOP is auto-created since 17.2 (Auto Create Place Bound); DFA_BOUND is used for DFA. Altium: the Courtyard layer type, used for collision checks when there is no 3D body.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/drc/drc_test_provider_courtyard_clearance.cpp; https://community.cadence.com/cadence_technology_forums/pcb-design/f/allegro-x-pcb-editor/58392/auto-placebound-of-footprints
- Was: SRV_LIB_030

### Courtyard generation
- ID: REQ_LIB_042
- Statement: ticad shall generate a courtyard for a footprint that has none when the user requests it.
- Detail: KiCad: F.CrtYd and B.CrtYd, with DRC for missing, malformed and overlapping courtyards and an allow-missing-courtyard attribute. Allegro: PLACE_BOUND_TOP is auto-created since 17.2 (Auto Create Place Bound); DFA_BOUND is used for DFA. Altium: the Courtyard layer type, used for collision checks when there is no 3D body.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/drc/drc_test_provider_courtyard_clearance.cpp; https://community.cadence.com/cadence_technology_forums/pcb-design/f/allegro-x-pcb-editor/58392/auto-placebound-of-footprints
- Was: SRV_LIB_030

### Footprint component height
- ID: REQ_LIB_043
- Statement: ticad shall store a minimum and a maximum component height in a footprint, optionally per outline region.
- Detail: Heights feed height-limit rules, IDF and IDX export and 3D placeholders. Allegro: PACKAGE_HEIGHT_MAX and MIN properties on place-bound shapes. Altium: 3D body Overall Height and Standoff; KiCad takes height from the 3D model only.
- Found in: KiCad no; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: https://community.cadence.com/cadence_technology_forums/pcb-design/f/allegro-x-pcb-editor/30988/how-to-extract-over-thousands-of-symbol-s-subclass-with-skill; https://altium.com/documentation/altium-designer/3d-bodies; https://www.altium.com/documentation/knowledge-base/altium-designer/understanding-component-height-vs-3d-body-height-in-altium-designer; https://community.cadence.com/cadence_technology_forums/pcb-design/f/allegro-x-pcb-editor/63473/height-zone-check
- Was: SRV_LIB_031, SRV_BRD_091

### Footprint graphic primitives
- ID: REQ_LIB_044
- Statement: ticad shall provide lines, arcs, circles, rectangles, polygons, Bezier curves, filled shapes, dimensions, reference points and tables in the footprint editor, with the same snapping and constraints as the board editor.
- Detail: KiCad uses the board editor shape tools in the footprint editor (PCB_SHAPE including Bezier, PCB_TABLE, dimensions, placePoint in 10). Altium: the same primitives as the PCB editor. Presto: the footprint editor shares the layout interface.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/pcb_shape.h; kicad:pcbnew/tools/pcb_actions.cpp; https://resources.pcb.cadence.com/vidyard-all-players-12/orcad-x-feature-new-features-in-presto-footprint-editor
- Was: SRV_LIB_032

### Footprint zones and rule areas
- ID: REQ_LIB_045
- Statement: ticad shall let a footprint contain zones and rule areas that move with the footprint and act on the board.
- Detail: KiCad: footprint zones and rule areas (keepout tracks, vias, pads, zones, footprints). Altium: polygons and keepout primitives in footprints. Allegro: ROUTE KEEPOUT and VIA KEEPOUT shapes in package symbols.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/zone.h; https://docs.kicad.org/10.0/en/pcbnew/pcbnew.html; kicad:pcbnew/footprint.h
- Was: SRV_LIB_033, SRV_BRD_093

### Footprint text fields
- ID: REQ_LIB_046
- Statement: ticad shall give each footprint reference and value fields plus user-defined fields, each with its own layer, position, size and visibility.
- Detail: KiCad: Reference, Value, Datasheet, Description and user fields, with text variables; text can sit on Fab layers (${REFERENCE} on F.Fab). Altium: designator and comment strings and special strings such as .Designator on any layer. Allegro: REFDES and other labels on ASSEMBLY and SILKSCREEN subclasses.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/footprint.h; kicad:pcbnew/pcb_field.h
- Was: SRV_LIB_034

### Text variables
- ID: REQ_LIB_047
- Statement: ticad shall resolve text variables such as ${REFERENCE} in footprint text to the value on the board.
- Detail: KiCad: Reference, Value, Datasheet, Description and user fields, with text variables; text can sit on Fab layers (${REFERENCE} on F.Fab). Altium: designator and comment strings and special strings such as .Designator on any layer. Allegro: REFDES and other labels on ASSEMBLY and SILKSCREEN subclasses.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/footprint.h; kicad:pcbnew/pcb_field.h
- Was: SRV_LIB_034

### Text fonts
- ID: REQ_LIB_048
- Statement: ticad shall render footprint and board text in a stroke font and in system TrueType and OpenType fonts.
- Detail: KiCad: stroke and outline (system) fonts, knockout and keep-upright. Altium: Stroke, TrueType and Barcode text. OrCAD X 25.1 added OpenType and TrueType fonts on the canvas.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X unknown
- Priority: must
- Sources: kicad:common/font/; https://community.cadence.com/cadence_blogs_8/b/pcb/posts/cadence-orcad-x-and-allegro-x-25-1-is-now-available
- Was: SRV_LIB_035

### Text style options
- ID: REQ_LIB_049
- Statement: ticad shall apply bold, italic, mirrored, knockout and keep-upright options to footprint and board text.
- Detail: KiCad: stroke and outline (system) fonts, knockout and keep-upright. Altium: Stroke, TrueType and Barcode text. OrCAD X 25.1 added OpenType and TrueType fonts on the canvas.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X unknown
- Priority: must
- Sources: kicad:common/font/; https://community.cadence.com/cadence_blogs_8/b/pcb/posts/cadence-orcad-x-and-allegro-x-25-1-is-now-available
- Was: SRV_LIB_035

### Barcode and QR code objects
- ID: REQ_LIB_050
- Statement: ticad shall place barcode and QR-code objects whose content comes from text variables.
- Detail: KiCad 10: placeBarcode, plus QR-code and USS-39 footprint wizards. Altium: Barcode text (Code 39 and 128). Allegro and OrCAD X: unknown.
- Found in: KiCad yes; Altium yes; OrCAD X unknown; Allegro X unknown
- Priority: could
- Sources: kicad:pcbnew/tools/pcb_actions.cpp; kicad:pcbnew/python/plugins/qrcode_footprint_wizard.py
- Was: SRV_LIB_036

### Footprint attributes
- ID: REQ_LIB_051
- Statement: ticad shall store on each footprint the attributes mount type (SMD, through-hole or other), exclude from position files, exclude from BOM, not in netlist (board-only), do-not-populate, allow missing courtyard and allow solder-mask bridges.
- Detail: KiCad FP_ flags: THROUGH_HOLE, SMD, EXCLUDE_FROM_POS_FILES, EXCLUDE_FROM_BOM, BOARD_ONLY, DNP, plus allow missing courtyard and allow soldermask bridges. Altium: Component Type (Standard, Mechanical, Graphical, Net Tie, Standard No BOM, Jumper). Allegro: symbol properties.
- Found in: KiCad yes; Altium yes; OrCAD X unknown; Allegro X partial
- Priority: must
- Sources: kicad:pcbnew/footprint.h
- Was: SRV_LIB_037

### Footprint description and keywords
- ID: REQ_LIB_052
- Statement: ticad shall store a description, keywords and a datasheet link in each footprint.
- Detail: KiCad: Description and Keywords, searched in the footprint chooser. Altium: Description, Height and Type in the footprint properties. Allegro: symbol text properties.
- Found in: KiCad yes; Altium yes; OrCAD X unknown; Allegro X partial
- Priority: must
- Sources: kicad:pcbnew/footprint.h; https://www.altium.com/documentation/altium-designer/pcb-libraries
- Was: SRV_LIB_038

### Footprint-level clearance overrides
- ID: REQ_LIB_053
- Statement: ticad shall let a footprint override copper clearance, mask and paste margins and zone connection for all its pads unless a pad overrides them.
- Detail: KiCad: footprint properties Clearance Overrides and the Settings tab. Altium: rule scoping by component or footprint (InComponent). Allegro: constraint regions and properties.
- Found in: KiCad yes; Altium partial; OrCAD X unknown; Allegro X partial
- Priority: should
- Sources: kicad:pcbnew/dialogs/dialog_footprint_properties_fp_editor.cpp
- Was: SRV_LIB_039

### Footprint private layers
- ID: REQ_LIB_054
- Statement: ticad shall let a footprint carry private layers whose graphics are visible only in the footprint editor.
- Detail: KiCad: Private Layers in the footprint properties, plus component classes (KiCad 9 and later) usable in custom rules. Altium: component classes on the board.
- Found in: KiCad yes; Altium partial; OrCAD X unknown; Allegro X unknown
- Priority: could
- Sources: kicad:pcbnew/footprint.h
- Was: SRV_LIB_040

### Footprint component class
- ID: REQ_LIB_055
- Statement: ticad shall let a footprint carry an optional component class that design rules can match.
- Detail: KiCad: Private Layers in the footprint properties, plus component classes (KiCad 9 and later) usable in custom rules. Altium: component classes on the board.
- Found in: KiCad yes; Altium partial; OrCAD X unknown; Allegro X unknown
- Priority: could
- Sources: kicad:pcbnew/footprint.h
- Was: SRV_LIB_040

### Footprint checker
- ID: REQ_LIB_056
- Statement: ticad shall run a footprint check in the footprint editor that reports missing or malformed courtyards, overlapping or shorting pads, pad issues (drill larger than the pad, missing mask or paste, SMD pad on inner layers), clipped silkscreen, invalid net-tie groups and attribute inconsistencies, each with a jump-to-location marker.
- Detail: KiCad Footprint Checker: CheckFootprintAttributes, CheckPads, CheckShortingPads, CheckNetTies, CheckNetTiePadGroups, CheckClippedSilk, plus colocated or too-close holes. Altium: Reports > Component Rule Check (.ERR file with duplicate primitives, missing pad designators, floating copper, unconnected and short circuits). Allegro: database check and dbdoctor.
- Found in: KiCad yes; Altium yes; OrCAD X unknown; Allegro X partial
- Priority: must
- Sources: kicad:pcbnew/dialogs/dialog_footprint_checker.cpp; kicad:pcbnew/footprint.cpp; https://www.altium.com/documentation/altium-designer/pcb-libraries
- Was: SRV_LIB_041

### Library-wide quality checks
- ID: REQ_LIB_057
- Statement: ticad shall check a whole footprint library against user-defined library rules, such as silkscreen-to-pad clearance, courtyard margin and naming, and write a report.
- Detail: Altium: Component Rule Check on the whole library, Library Report (HTML or Word) and Library List. KiCad: checks run per footprint in the GUI, CLI fp upgrade and fp export svg, and the Library Convention checker is an external script. Allegro Pulse: library checking.
- Found in: KiCad partial; Altium yes; OrCAD X unknown; Allegro X yes
- Priority: should
- Sources: kicad:kicad/cli/command_fp_upgrade.cpp; https://www.altium.com/documentation/altium-designer/pcb-libraries; https://www.ema-eda.com/wp-content/uploads/2024/04/allegro-pulse-ds.pdf
- Was: SRV_LIB_042

### Footprint graphics cleanup
- ID: REQ_LIB_058
- Statement: ticad shall provide a cleanup tool that merges collinear lines, removes duplicate items and converts line chains to polygons.
- Detail: KiCad: Cleanup Graphics (dialog_cleanup_graphics). Altium: remove duplicate primitives via Component Rule Check. Allegro: unknown.
- Found in: KiCad yes; Altium partial; OrCAD X unknown; Allegro X unknown
- Priority: could
- Sources: kicad:pcbnew/dialogs/dialog_cleanup_graphics.cpp
- Was: SRV_LIB_043

### Footprint and board repair
- ID: REQ_LIB_059
- Statement: ticad shall detect and repair corrupt or inconsistent footprint data, such as duplicate UUIDs and invalid layers, in boards and libraries.
- Detail: KiCad: Repair Footprint and Repair Board (repairFootprint, repairBoard). Allegro: DBDoctor. Altium: unknown.
- Found in: KiCad yes; Altium unknown; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: kicad:pcbnew/tools/pcb_actions.cpp; https://community.cadence.com/cadence_technology_forums/pcb-design/f/allegro-x-pcb-editor/58598/how-do-you-use-allegro_uprev-to-update-dra-padstacks-etc-i-need-to-update-my-library-and-using-dbdoctor-is-a-little-tedious
- Was: SRV_LIB_044

### Footprint anchor relocation
- ID: REQ_LIB_060
- Statement: ticad shall let the user move the footprint anchor to a chosen point, such as pad 1, the centroid or the pick-and-place centre, without moving the geometry.
- Detail: KiCad: Move Anchor and Set footprint anchor. Altium: Edit > Set Reference (Pin 1, Center, Location). Allegro: Setup > Change Drawing Origin.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/tools/footprint_editor_control.cpp; https://www.altium.com/documentation/altium-designer/pcb-libraries
- Was: SRV_LIB_045

### Non-electrical footprints
- ID: REQ_LIB_061
- Statement: ticad shall store non-electrical footprints, such as mechanical parts, mounting holes, logos, drawing formats with title blocks and board outline templates, that need not appear in the netlist.
- Detail: Allegro: mechanical symbols (.bsm, which can hold the board outline and keepouts), format symbols (.osm) and shape and flash symbols. Altium: Mechanical and Graphical component types. KiCad: board-only footprints, drawing sheets and design blocks.
- Found in: KiCad partial; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: https://community.cadence.com/cadence_technology_forums/f/pcb-design/10684/place_bound_top-vs-dfa_bound_top-vs-package_keepout_top; kicad:pcbnew/footprint.h
- Was: SRV_LIB_046

## Footprint generators

### IPC-7351 footprint calculator
- ID: REQ_LIB_062
- Statement: ticad shall generate footprints from package dimensions (body, lead span and terminal size with tolerances) using IPC-7351 formulas at a selectable density level of most, nominal or least, including pad, courtyard, silkscreen, assembly outline and name.
- Detail: Altium: IPC Compliant Footprint Wizard (IPC-7351, needs the IPC Footprint Generator extension). OrCAD X 24.1: File > New > Template Based Footprint with IPC-A, B and C density, producing footprint, padstacks and 3D model. Allegro: ECAD-MCAD Library Creator (IPC-7351 with custom rules); KiCad's bundled Python wizards are not IPC-formula driven.
- Found in: KiCad no; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: https://www.altium.com/documentation/altium-designer/pcb-libraries; https://www.ema-eda.com/how-to-page/how-to-create-pcb-footprints-from-a-template-in-orcad-x-presto; https://www.cadence.com/en_US/home/resources/datasheets/allegro-ecad-mcad-library-creator-ds.html
- Was: SRV_LIB_047

### Package-family generators
- ID: REQ_LIB_063
- Statement: ticad shall provide parametric footprint generators for chip (R, C, L), SOT, SOIC, SSOP, TSSOP, QFP, QFN and DFN with exposed pad, BGA (full, perimeter and depopulated), PGA, DIP, SIP, pin header, connector and FPC connector packages.
- Detail: KiCad Footprint Wizards: BGA, QFN, QFP, SDIP, ZIP, FPC, circular pad array, microMatch connectors. Altium Footprint Wizard: BGA, BQFP, CFP, chip, DIP, LCC, PGA, QUAD, SBGA, SOP, SPGA, edge connectors. OrCAD X offers hundreds of package templates; Allegro Library Creator offers package templates.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/python/plugins; kicad:pcbnew/footprint_wizard.cpp; https://www.altium.com/documentation/altium-designer/pcb-libraries
- Was: SRV_LIB_048

### Batch footprint generation from tables
- ID: REQ_LIB_064
- Statement: ticad shall generate multiple footprints in one run from a CSV or spreadsheet table of package dimensions, write them to a chosen library and produce a report.
- Detail: Altium: Tools > IPC Compliant Footprints Batch Generator (Excel and CSV templates; output to one library, one library per file or one per footprint; HTML report). KiCad: no GUI batch, though scripting is possible.
- Found in: KiCad partial; Altium yes; OrCAD X unknown; Allegro X unknown
- Priority: could
- Sources: https://www.altium.com/documentation/altium-designer/pcb-libraries
- Was: SRV_LIB_049

### Footprint wizard plug-in API
- ID: REQ_LIB_065
- Statement: ticad shall expose a documented plug-in API for user-written footprint generators that present parameters in a GUI and preview the result live.
- Detail: KiCad: Python FootprintWizardBase with parameter pages in the Footprint Wizard frame. Altium: script-based (DelphiScript). Allegro: SKILL.
- Found in: KiCad yes; Altium partial; OrCAD X unknown; Allegro X partial
- Priority: should
- Sources: kicad:pcbnew/python/plugins/FootprintWizardBase.py; kicad:pcbnew/footprint_wizard_frame.cpp
- Was: SRV_LIB_050

### Touch and slider footprint generators
- ID: REQ_LIB_066
- Statement: ticad shall provide generators for capacitive touch buttons, sliders and wheels.
- Detail: KiCad wizards: mutual-capacitance button, touch slider and scroll wheel. Other tools: unknown.
- Found in: KiCad yes; Altium unknown; OrCAD X unknown; Allegro X unknown
- Priority: could
- Sources: kicad:pcbnew/python/plugins/touch_slider_wizard.py; kicad:pcbnew/python/plugins/scrollwheel_wizard.py
- Was: SRV_LIB_051

### Footprint from 3D model
- ID: REQ_LIB_067
- Statement: ticad shall derive a footprint (pads, outlines and courtyard) from an imported STEP model of the part.
- Detail: Allegro ECAD-MCAD Library Creator: footprint creation using a STEP model. Other tools: no.
- Found in: KiCad no; Altium no; OrCAD X unknown; Allegro X yes
- Priority: could
- Sources: https://community.cadence.com/cadence_blogs_8/b/pcb/posts/boardsurfers-footprint-creation-using-a-step-model-in-library-creator
- Was: SRV_LIB_052

### Generated 3D model with footprint
- ID: REQ_LIB_068
- Statement: ticad shall produce, on request, a parametric 3D body in STEP format or as a basic primitive, aligned to the footprint, from its land-pattern generators.
- Detail: Altium IPC wizard: generates STEP or extruded 3D bodies. OrCAD X template generator: footprint plus 3D model. Allegro Library Creator: exports .dra, padstacks and STEP; KiCad wizards generate no 3D model.
- Found in: KiCad no; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: https://www.altium.com/documentation/altium-designer/pcb-libraries; https://www.ema-eda.com/ema-resources/videos/orcad-x-24-1-template-based-footprint-wizard
- Was: SRV_LIB_053

## Library management

### Global and project library tables
- ID: REQ_LIB_069
- Statement: ticad shall resolve footprint libraries through a global table and a project table, with project entries overriding global entries of the same nickname.
- Detail: KiCad: fp-lib-table (global and project), nicknames, ${KICAD10_FOOTPRINT_DIR} and ${KIPRJMOD}, plugin type per row, enable and visible flags. Altium: Available File-based Libraries (Project, Installed, Search Path). Allegro: psmpath and padpath search paths in user preferences.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:common/libraries/library_table.cpp; kicad:pcbnew/dialogs/panel_fp_lib_table.cpp
- Was: SRV_LIB_054

### Library table entry fields
- ID: REQ_LIB_070
- Statement: ticad shall store for each library table entry a nickname, a path with environment-variable substitution, a format, options, a description and enabled and visible flags.
- Detail: KiCad: fp-lib-table (global and project), nicknames, ${KICAD10_FOOTPRINT_DIR} and ${KIPRJMOD}, plugin type per row, enable and visible flags. Altium: Available File-based Libraries (Project, Installed, Search Path). Allegro: psmpath and padpath search paths in user preferences.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:common/libraries/library_table.cpp; kicad:pcbnew/dialogs/panel_fp_lib_table.cpp
- Was: SRV_LIB_054

### Library-qualified footprint identity
- ID: REQ_LIB_071
- Statement: ticad shall record on every placed footprint the library nickname and item name it came from, and the revision when the library is managed.
- Detail: KiCad: LIB_ID lib:footprint. Altium: footprint name plus library reference, or Workspace item revision. Allegro: symbol name resolved on psmpath.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:include/lib_id.h
- Was: SRV_LIB_055

### Library browser with preview
- ID: REQ_LIB_072
- Statement: ticad shall provide a library browser that lists libraries and footprints in a tree with a live 2D footprint preview, a 3D preview and the footprint metadata.
- Detail: KiCad: Footprint Library Browser plus Footprint Chooser (2D and 3D preview). Altium: Components panel and PCB Library panel with a 3D preview. OrCAD X: Component Explorer.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X partial
- Priority: must
- Sources: kicad:pcbnew/fp_tree_model_adapter.cpp; kicad:pcbnew/footprint_preview_panel.cpp; https://ema-eda.com/how-to-page/how-to-use-unified-search-in-orcad-capture
- Was: SRV_LIB_056

### Library search
- ID: REQ_LIB_073
- Statement: ticad shall search footprint names, descriptions and keywords in the library browser with wildcard and regular-expression patterns.
- Detail: KiCad Footprint Chooser: keyword search plus filters by pin count, footprint filter patterns from the symbol, and library. Altium Components panel: parametric filters and a Lifecycle filter. OrCAD: Unified Search.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X unknown
- Priority: must
- Sources: kicad:pcbnew/fp_tree_model_adapter.cpp; https://www.altium.com/documentation/altium-designer/components-libraries/searching-manufacturer-parts
- Was: SRV_LIB_057

### Library filtering
- ID: REQ_LIB_074
- Statement: ticad shall filter the library browser by library, pad count and the footprint filters of the schematic symbol.
- Detail: KiCad Footprint Chooser: keyword search plus filters by pin count, footprint filter patterns from the symbol, and library. Altium Components panel: parametric filters and a Lifecycle filter. OrCAD: Unified Search.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X unknown
- Priority: must
- Sources: kicad:pcbnew/fp_tree_model_adapter.cpp; https://www.altium.com/documentation/altium-designer/components-libraries/searching-manufacturer-parts
- Was: SRV_LIB_057

### Favourite libraries
- ID: REQ_LIB_075
- Statement: ticad shall keep a list of pinned favourite libraries in the library browser.
- Detail: KiCad: Pin library, plus Recently Used in the chooser tree. Altium: Favorites in the Components panel.
- Found in: KiCad yes; Altium yes; OrCAD X unknown; Allegro X unknown
- Priority: should
- Sources: kicad:common/lib_tree_model_adapter.cpp
- Was: SRV_LIB_058

### Recently used footprints
- ID: REQ_LIB_076
- Statement: ticad shall keep a list of recently used footprints in the library browser.
- Detail: KiCad: Pin library, plus Recently Used in the chooser tree. Altium: Favorites in the Components panel.
- Found in: KiCad yes; Altium yes; OrCAD X unknown; Allegro X unknown
- Priority: should
- Sources: kicad:common/lib_tree_model_adapter.cpp
- Was: SRV_LIB_058

### Library editing operations
- ID: REQ_LIB_077
- Statement: ticad shall create, rename, copy, move, delete and save as libraries and footprints, including cut, copy and paste of footprints between libraries.
- Detail: KiCad Footprint Editor library tree: New, Add and Save As Library, and Cut, Copy, Paste, Duplicate and Delete footprint. Altium: PCB Library panel operations. Allegro: per-file .dra and .psm management.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/tools/footprint_editor_control.cpp
- Was: SRV_LIB_059

### Library from board
- ID: REQ_LIB_078
- Statement: ticad shall export all footprints used on a board, or a selection of them, into a new or existing library.
- Detail: KiCad: Export Footprints to Library and Export Footprints to New Library (exportFootprints). Altium: Design > Make PCB Library and Make Integrated Library. Allegro: File > Export > Libraries; OrCAD X 25.1 extracts libraries directly from existing designs.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/tools/pcb_actions.cpp; https://community.cadence.com/cadence_blogs_8/b/pcb/posts/cadence-orcad-x-and-allegro-x-25-1-is-now-available
- Was: SRV_LIB_060

### Placed footprint editing
- ID: REQ_LIB_079
- Statement: ticad shall open a placed footprint in the footprint editor for editing.
- Detail: KiCad: Edit Footprint (board copy) and Edit Library Footprint (editLibFpInFpEditor), with Update footprint on board or Save to library. Altium: Tools > Update PCB with Current Footprint. Allegro: Edit Symbol from the board, then Place > Update Symbols.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/tools/pcb_actions.cpp; https://www.altium.com/documentation/altium-designer/pcb-libraries
- Was: SRV_LIB_061

### Board-only footprint write-back
- ID: REQ_LIB_080
- Statement: ticad shall write an edited footprint back into the board only, leaving the library unchanged.
- Detail: KiCad: Update footprint on board from the footprint editor. Altium: Tools > Update PCB with Current Footprint. Allegro: Edit Symbol, then Place > Update Symbols.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/tools/pcb_actions.cpp; https://www.altium.com/documentation/altium-designer/pcb-libraries
- Was: SRV_LIB_061

### Footprint save to library from board
- ID: REQ_LIB_081
- Statement: ticad shall save a footprint edited in the board back to its library item or to a new library item.
- Detail: KiCad: Save to library from the board-footprint editor. Altium: Update PCB With Current or All Footprints. Allegro: Edit Symbol, save .dra, then Update Symbols.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/tools/footprint_editor_control.cpp; kicad:pcbnew/tools/pcb_actions.cpp; https://www.altium.com/documentation/altium-designer/pcb-libraries
- Was: SRV_LIB_061, SRV_LIB_081

### Foreign library formats read in place
- ID: REQ_LIB_082
- Statement: ticad shall read footprint libraries in other tools' native file formats, read-only at least, from the library table without conversion.
- Detail: KiCad fp-lib-table plugin types: KiCad, Legacy, Altium (.PcbLib, including CircuitStudio and CircuitMaker), Eagle (.lbr), EasyEDA and EasyEDA Pro, gEDA. Altium: Library Importer converts to Workspace or file libraries rather than reading them in place.
- Found in: KiCad yes; Altium partial; OrCAD X unknown; Allegro X no
- Priority: should
- Sources: kicad:pcbnew/pcb_io/pcb_io_mgr.h; kicad:pcbnew/footprint_library_adapter.cpp
- Was: SRV_LIB_062

### Library format upgrade
- ID: REQ_LIB_083
- Statement: ticad shall upgrade libraries from older file-format versions in one batch operation.
- Detail: KiCad CLI: kicad-cli fp upgrade, and pcb upgrade. Allegro: allegro_uprev. Altium: Library Migrator to Workspace.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: kicad:kicad/cli/command_fp_upgrade.cpp; https://www.altium.com/documentation/altium-designer/migrating-existing-libraries-to-connected-workspace
- Was: SRV_LIB_063

### Library import from other tools
- ID: REQ_LIB_084
- Statement: ticad shall import footprint libraries from other tools' library files, such as Altium PcbLib and IntLib, Eagle lbr, PADS library and Allegro symbol files, into native libraries.
- Detail: KiCad: Altium .PcbLib, Eagle .lbr, EasyEDA and gEDA through the library table, plus Import Footprint. Altium: Import Wizard and Library Importer. OrCAD X: PADS Library translator.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/pcb_io/pcb_io_mgr.h; https://www.altium.com/documentation/altium-designer/design-tools-interfacing; https://www.altium.com/documentation/altium-designer/migrating-existing-libraries-to-connected-workspace
- Was: SRV_LIB_063, SRV_LIB_123

### Library migration loss log
- ID: REQ_LIB_085
- Statement: ticad shall write a log of the items lost when it migrates a library from another tool.
- Detail: Altium: Library Importer and Library Migrator to Workspace. OrCAD X: PADS Library translator. Allegro: allegro_uprev.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: https://www.altium.com/documentation/altium-designer/migrating-existing-libraries-to-connected-workspace; kicad:kicad/cli/command_fp_upgrade.cpp
- Was: SRV_LIB_063

### Footprint image export
- ID: REQ_LIB_086
- Statement: ticad shall export footprint images in SVG and PDF formats.
- Detail: KiCad: CLI fp export svg. Altium: Library Report (HTML or Word) and a per-footprint .CMP report.
- Found in: KiCad yes; Altium yes; OrCAD X unknown; Allegro X unknown
- Priority: could
- Sources: kicad:kicad/cli/command_fp_export_svg.cpp; https://www.altium.com/documentation/altium-designer/pcb-libraries
- Was: SRV_LIB_064

### Library report export
- ID: REQ_LIB_087
- Statement: ticad shall export a library report for documentation and review.
- Detail: KiCad: CLI fp export svg. Altium: Library Report (HTML or Word) and a per-footprint .CMP report.
- Found in: KiCad yes; Altium yes; OrCAD X unknown; Allegro X unknown
- Priority: could
- Sources: kicad:kicad/cli/command_fp_export_svg.cpp; https://www.altium.com/documentation/altium-designer/pcb-libraries
- Was: SRV_LIB_064

### Command-line library operations
- ID: REQ_LIB_088
- Statement: ticad shall run library upgrade, export and check operations from a command line without the GUI.
- Detail: KiCad: kicad-cli fp commands plus the Python and IPC API. Allegro: SKILL and batch utilities. Altium: scripting inside the application only.
- Found in: KiCad partial; Altium yes; OrCAD X unknown; Allegro X yes
- Priority: should
- Sources: kicad:kicad/cli/command_fp.h
- Was: SRV_LIB_065

### Library programming interface
- ID: REQ_LIB_089
- Statement: ticad shall expose library upgrade, export and check operations through a programming interface without the GUI.
- Detail: KiCad: kicad-cli fp commands plus the Python and IPC API. Allegro: SKILL and batch utilities. Altium: scripting inside the application only.
- Found in: KiCad partial; Altium yes; OrCAD X unknown; Allegro X yes
- Priority: should
- Sources: kicad:kicad/cli/command_fp.h
- Was: SRV_LIB_065

### Library change reload
- ID: REQ_LIB_090
- Statement: ticad shall detect external changes to library files and reload them in the library browser without a restart.
- Detail: KiCad: library tables are reloaded and MAIL_RELOAD_LIB is sent between frames. Altium: linked 3D models warn when the source file changes.
- Found in: KiCad yes; Altium yes; OrCAD X unknown; Allegro X unknown
- Priority: should
- Sources: kicad:include/mail_type.h
- Was: SRV_LIB_066

## Managed libraries and part data

### Managed component libraries
- ID: REQ_LIB_091
- Statement: ticad shall store footprints, 3D models and component definitions as versioned items on a managed library server, with check-out and check-in or publish operations.
- Detail: Altium: Workspace libraries (Altium 365 or Enterprise Server) with items, revisions and the Explorer panel. OrCAD X: OnCloud Workspaces (check-out locks; Publish creates a version). Allegro: Pulse and EDM library management; KiCad 10 has remote providers and HTTP libraries with read access only and no server-side versioning.
- Found in: KiCad partial; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: kicad:common/remote_provider_client.cpp; kicad:common/http_lib/; https://resources.pcb.cadence.com/blog/orcad-x-oncloud-workspaces; https://www.ema-eda.com/wp-content/uploads/2024/04/allegro-pulse-ds.pdf
- Was: SRV_LIB_067

### Database-backed libraries
- ID: REQ_LIB_092
- Statement: ticad shall read component records (part number, parameters, footprint link and 3D model link) from an external database or HTTP service through a documented, vendor-neutral connector.
- Detail: KiCad: database libraries (ODBC) and HTTP libraries (symbol side, linking to footprints). Altium: database libraries (DbLib, SVNDbLib) and Custom Database Parts Provider. OrCAD: CIS database.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: kicad:common/http_lib/; https://www.altium.com/documentation/altium-designer/components-libraries/searching-manufacturer-parts
- Was: SRV_LIB_068

### Library item revisions
- ID: REQ_LIB_093
- Statement: ticad shall keep immutable revisions with a history for each managed library item.
- Detail: Altium: item revisions, with the Explorer panel showing history; designs reference revisions. OrCAD X OnCloud: version history and restore of components and projects. KiCad: no built-in revisions, so users rely on Git.
- Found in: KiCad no; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: https://www.altium.com/documentation/altium-designer/managing-workspace-item-revision-lifecycle; https://resources.pcb.cadence.com/blog/orcad-x-oncloud-workspaces
- Was: SRV_LIB_069

### Design revision reference
- ID: REQ_LIB_094
- Statement: ticad shall let a design reference a specific revision of a managed library item.
- Detail: Altium: item revisions, with the Explorer panel showing history; designs reference revisions. OrCAD X OnCloud: version history and restore of components and projects. KiCad: no built-in revisions, so users rely on Git.
- Found in: KiCad no; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: https://www.altium.com/documentation/altium-designer/managing-workspace-item-revision-lifecycle; https://resources.pcb.cadence.com/blog/orcad-x-oncloud-workspaces
- Was: SRV_LIB_069

### Lifecycle states
- ID: REQ_LIB_095
- Statement: ticad shall assign each managed library item a user-defined lifecycle state, such as new, in design, released, deprecated or obsolete.
- Detail: Altium: lifecycle definitions with promote and rollback, blocked states, and Component State Checking at release. Allegro EDM: Database Editor lifecycle states. OrCAD X: marketing mentions component lifecycle management.
- Found in: KiCad no; Altium yes; OrCAD X unknown; Allegro X yes
- Priority: should
- Sources: https://www.altium.com/documentation/altium-designer/managing-workspace-item-revision-lifecycle; https://newstaging.cadence.com/content/dam/cadence-www/global/en_US/documents/tools/pcb-design-analysis/allegro-edm-ds.pdf
- Was: SRV_LIB_070

### Lifecycle state enforcement
- ID: REQ_LIB_096
- Statement: ticad shall apply a user-selected action, block or warn, when a design or release uses a library item in a disallowed lifecycle state.
- Detail: Altium: lifecycle definitions with promote and rollback, blocked states, and Component State Checking at release. Allegro EDM: Database Editor lifecycle states. OrCAD X: marketing mentions component lifecycle management.
- Found in: KiCad no; Altium yes; OrCAD X unknown; Allegro X yes
- Priority: should
- Sources: https://www.altium.com/documentation/altium-designer/managing-workspace-item-revision-lifecycle; https://newstaging.cadence.com/content/dam/cadence-www/global/en_US/documents/tools/pcb-design-analysis/allegro-edm-ds.pdf
- Was: SRV_LIB_070

### Where-used query
- ID: REQ_LIB_097
- Statement: ticad shall report in which components, libraries and boards, with revisions, a footprint, padstack or 3D model is used.
- Detail: Altium: Where-used tab in the Explorer panel, plus Where Used in the Altium 365 web view. KiCad: Footprint Associations shows the library link for placed parts only. Allegro and OrCAD: unknown.
- Found in: KiCad partial; Altium yes; OrCAD X unknown; Allegro X unknown
- Priority: should
- Sources: https://www.altium.com/documentation/altium-designer/managing-workspace-item-revision-lifecycle; kicad:pcbnew/dialogs/dialog_footprint_associations.cpp
- Was: SRV_LIB_071

### Shared library permissions
- ID: REQ_LIB_098
- Statement: ticad shall apply per-user or per-role read and write permissions to shared libraries.
- Detail: OrCAD X OnCloud: check-out lock with administrator override, plus access control and data residency (24.1). Altium Workspace: sharing permissions.
- Found in: KiCad no; Altium yes; OrCAD X yes; Allegro X unknown
- Priority: could
- Sources: https://resources.pcb.cadence.com/blog/orcad-x-oncloud-workspaces
- Was: SRV_LIB_072

### Shared library edit locking
- ID: REQ_LIB_099
- Statement: ticad shall lock a shared library item against edits by other users while one user has it checked out.
- Detail: OrCAD X OnCloud: check-out lock with administrator override, plus access control and data residency (24.1). Altium Workspace: sharing permissions.
- Found in: KiCad no; Altium yes; OrCAD X yes; Allegro X unknown
- Priority: could
- Sources: https://resources.pcb.cadence.com/blog/orcad-x-oncloud-workspaces
- Was: SRV_LIB_072

### Typed component parameters
- ID: REQ_LIB_100
- Statement: ticad shall store typed parameters on a component, including value, tolerance, rating, manufacturer and manufacturer part number.
- Detail: KiCad: footprint fields mirrored from the symbol. Altium: component parameters and parametric search. OrCAD CIS: database parameters.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/footprint.h; https://www.altium.com/documentation/altium-designer/components-libraries/searching-manufacturer-parts
- Was: SRV_LIB_073

### Component parameter display
- ID: REQ_LIB_101
- Statement: ticad shall show component parameters on the board as text.
- Detail: KiCad: footprint fields mirrored from the symbol. Altium: component parameters and parametric search. OrCAD CIS: database parameters.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/footprint.h; https://www.altium.com/documentation/altium-designer/components-libraries/searching-manufacturer-parts
- Was: SRV_LIB_073

### Component parameter filtering
- ID: REQ_LIB_102
- Statement: ticad shall filter the library browser by component parameter.
- Detail: KiCad: footprint fields mirrored from the symbol. Altium: component parameters and parametric search. OrCAD CIS: database parameters.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/footprint.h; https://www.altium.com/documentation/altium-designer/components-libraries/searching-manufacturer-parts
- Was: SRV_LIB_073

### Component parameter BOM export
- ID: REQ_LIB_103
- Statement: ticad shall include component parameters in an exported bill of materials.
- Detail: KiCad: footprint fields mirrored from the symbol. Altium: component parameters and parametric search. OrCAD CIS: database parameters.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/footprint.h; https://www.altium.com/documentation/altium-designer/components-libraries/searching-manufacturer-parts
- Was: SRV_LIB_073

### Part search providers
- ID: REQ_LIB_104
- Statement: ticad shall provide a part-search panel backed by user-configured content providers that return parametrics, lifecycle, availability and downloadable footprints and 3D models, without depending on any single supplier.
- Detail: Altium: Manufacturer Part Search panel (Altium Parts Provider or Custom Database Parts Provider; lifecycle, stock and price, Alternatives, Save to Workspace). OrCAD X: Unified Search with multiple content providers and Live BOM (cloud). KiCad 10: remote provider client with a configurable api_base_url and parts endpoint template.
- Found in: KiCad partial; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: kicad:common/remote_provider_client.cpp; https://www.altium.com/documentation/altium-designer/components-libraries/searching-manufacturer-parts; https://ema-eda.com/how-to-page/how-to-use-unified-search-in-orcad-capture
- Was: SRV_LIB_074

### Alternate parts
- ID: REQ_LIB_105
- Statement: ticad shall store alternate manufacturer parts for a component, all sharing the component's footprint.
- Detail: Altium: Part Choices. OrCAD CIS: alternate parts. KiCad: user fields only.
- Found in: KiCad partial; Altium yes; OrCAD X yes; Allegro X unknown
- Priority: could
- Sources: https://www.altium.com/documentation/altium-designer/components-libraries/searching-manufacturer-parts
- Was: SRV_LIB_075

### Vendor library package import
- ID: REQ_LIB_106
- Statement: ticad shall import a downloaded third-party library package, with footprint, 3D model and metadata, into a chosen library in one action.
- Detail: KiCad: Import Footprint (importFootprint), drag-and-drop import (ddImportFootprint) and footprint_import_reconciler. Altium: Download as File Library and Save to Workspace. OrCAD: Place from content providers.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X unknown
- Priority: should
- Sources: kicad:pcbnew/footprint_import_reconciler.cpp; kicad:pcbnew/tools/pcb_actions.cpp
- Was: SRV_LIB_076

## Library-to-board synchronisation

### Footprint update from library
- ID: REQ_LIB_107
- Statement: ticad shall update selected or all footprints on the board from their current library versions, with user-selected options to keep or reset text positions, content, effects and layers, fabrication attributes, clearance overrides and 3D models, and to remove items absent from the library footprint.
- Detail: KiCad: Update Footprints from Library (dialog_exchange_footprints). Altium: Tools > Update From PCB Libraries (Accept Changes, Generate ECO). Allegro: Place > Update Symbols (ignore FIXED, update padstacks, reset drill data).
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/dialogs/dialog_exchange_footprints.cpp; https://www.altium.com/documentation/altium-designer/workspacemanager-dlg-pcblibupdateformupdate-from-pcb-libraries-ad
- Was: SRV_LIB_077

### Footprint comparison with library
- ID: REQ_LIB_108
- Statement: ticad shall compare a placed footprint against its library source and list each geometric or property difference within a tolerance before any update.
- Detail: KiCad: Compare Footprint with Library (diffFootprint, with highlight). Altium: Update From PCB Libraries with a Match column, Difference Details and a Footprint Comparison Report that an output job can generate. Allegro: unknown.
- Found in: KiCad yes; Altium yes; OrCAD X unknown; Allegro X unknown
- Priority: must
- Sources: kicad:pcbnew/tools/board_inspection_tool.cpp; kicad:pcbnew/tools/pcb_actions.cpp
- Was: SRV_LIB_078

### Footprint swap
- ID: REQ_LIB_110
- Statement: ticad shall replace the footprint of one component, of the components with the same value, or of the components with the same current footprint, with a different library footprint, preserving position, orientation, side, nets and selected field data.
- Detail: KiCad: Change Footprints (changeFootprints) with match by reference, value or library ID. Altium: change Footprint in the component properties, or through the ECO from the schematic. Allegro: Place > Replace symbol, name unverified.
- Found in: KiCad yes; Altium yes; OrCAD X unknown; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/dialogs/dialog_exchange_footprints.cpp
- Was: SRV_LIB_080

### Footprint associations report
- ID: REQ_LIB_111
- Statement: ticad shall report for every placed footprint its source library identifier, its schematic symbol link and whether it matches the library.
- Detail: KiCad: Show Footprint Associations (showFootprintAssociations) and export_footprint_associations. Altium: Component Links (Project > Component Links).
- Found in: KiCad yes; Altium yes; OrCAD X unknown; Allegro X unknown
- Priority: could
- Sources: kicad:pcbnew/dialogs/dialog_footprint_associations.cpp; kicad:pcbnew/exporters/export_footprint_associations.cpp
- Was: SRV_LIB_082

### Embedded footprints and padstacks
- ID: REQ_LIB_112
- Statement: ticad shall store a full copy of every footprint and padstack used on the board in the board file, so that the board opens and fabricates without the original libraries.
- Detail: KiCad: footprints are embedded in .kicad_pcb, and KiCad 9 and later can embed 3D models and fonts (embedded files). Altium: the PcbDoc holds footprints, and 3D models can be embedded. Allegro: padstacks and symbols live in the .brd database.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:common/embedded_files.cpp; kicad:pcbnew/footprint.h
- Was: SRV_LIB_083

### Embedded 3D models
- ID: REQ_LIB_113
- Statement: ticad shall let the user embed 3D model data in a library footprint or in the board file instead of linking it.
- Detail: KiCad 9 and later: embedded files for 3D models. Altium: embedded generic models.
- Found in: KiCad yes; Altium yes; OrCAD X unknown; Allegro X unknown
- Priority: must
- Sources: kicad:common/embedded_files.cpp; https://altium.com/documentation/altium-designer/3d-bodies
- Was: SRV_LIB_083, SRV_LIB_088

## 3D models

### 3D model association
- ID: REQ_LIB_114
- Statement: ticad shall let a footprint reference one or more 3D models in STEP, STPZ, IGES, WRL and X3D formats through library-relative or environment-variable paths.
- Detail: KiCad: 3D Models panel (multiple models; offset, rotation, scale, opacity, show) with plugins for oce (STEP, IGES, STPZ), vrml (WRL, X3D) and idf. Altium: generic 3D bodies (STEP, Parasolid, SldPrt; linked or embedded). Allegro and OrCAD: STEP mapping with a steppath search.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/dialogs/panel_fp_properties_3d_model.cpp; kicad:plugins/3d/; https://altium.com/documentation/altium-designer/3d-bodies; kicad:pcbnew/tools/pcb_actions.cpp; https://community.cadence.com/cadence_blogs_8/b/pcb/posts/cadence-orcad-x-and-allegro-x-24-1-is-now-available
- Was: SRV_LIB_084, SRV_BRD_114

### 3D model placement and display
- ID: REQ_LIB_115
- Statement: ticad shall let the user set the offset, rotation, scale, opacity and visibility of each 3D model of a footprint.
- Detail: KiCad: 3D Models panel (multiple models; offset, rotation, scale, opacity, show) with plugins for oce (STEP, IGES, STPZ), vrml (WRL, X3D) and idf. Altium: generic 3D bodies (STEP, Parasolid, SldPrt; linked or embedded). Allegro and OrCAD: STEP mapping with a steppath search.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/dialogs/panel_fp_properties_3d_model.cpp; kicad:plugins/3d/; https://altium.com/documentation/altium-designer/3d-bodies
- Was: SRV_LIB_084

### 3D model alignment preview
- ID: REQ_LIB_116
- Statement: ticad shall show a live 3D preview while the user aligns a 3D model in the footprint editor.
- Detail: Altium: Tools > 3D Body Placement > Align Face With Board, and Add Snap Points From Vertices. OrCAD X and Allegro: 3D Mapper modes AUTO, MAN, TOP, BTM, XY and Z with offset and rotation, plus .map export and import. KiCad: numeric offset and rotation with a live preview, but no face-alignment aid.
- Found in: KiCad partial; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: kicad:pcbnew/dialogs/panel_fp_properties_3d_model.cpp; https://ema-eda.com/how-to-page/how-to-use-3d-functionality-in-orcad-x; https://community.cadence.com/cadence_technology_forums/pcb-design/f/allegro-x-pcb-editor/40864/step-files-not-updating-in-board-but-update-in-some-symbols
- Was: SRV_LIB_085

### 3D model alignment aids
- ID: REQ_LIB_117
- Statement: ticad shall provide alignment aids for 3D models: align face to board, snap to model vertices and automatic top, bottom, XY and Z mapping.
- Detail: Altium: Tools > 3D Body Placement > Align Face With Board, and Add Snap Points From Vertices. OrCAD X and Allegro: 3D Mapper modes AUTO, MAN, TOP, BTM, XY and Z with offset and rotation, plus .map export and import. KiCad: numeric offset and rotation with a live preview, but no face-alignment aid.
- Found in: KiCad partial; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: kicad:pcbnew/dialogs/panel_fp_properties_3d_model.cpp; https://ema-eda.com/how-to-page/how-to-use-3d-functionality-in-orcad-x; https://community.cadence.com/cadence_technology_forums/pcb-design/f/allegro-x-pcb-editor/40864/step-files-not-updating-in-board-but-update-in-some-symbols
- Was: SRV_LIB_085

### Basic 3D primitive bodies
- ID: REQ_LIB_118
- Statement: ticad shall let the user define a 3D body in a footprint as an extruded polygon with standoff and height, a cylinder or a sphere when no model exists.
- Detail: Altium: Extruded, Cylinder and Sphere 3D bodies (Place > Extruded 3D Body). Allegro: place-bound height produces block placeholders. KiCad: no primitive 3D bodies.
- Found in: KiCad no; Altium yes; OrCAD X partial; Allegro X partial
- Priority: should
- Sources: https://altium.com/documentation/altium-designer/3d-bodies
- Was: SRV_LIB_086

### 3D model path migration
- ID: REQ_LIB_119
- Statement: ticad shall remap missing 3D model paths, old library paths and environment variables in bulk.
- Detail: KiCad: Migrate 3D Models dialog (dialog_migrate_3d_models). Allegro: steppath and .map re-import.
- Found in: KiCad yes; Altium unknown; OrCAD X unknown; Allegro X partial
- Priority: should
- Sources: kicad:pcbnew/dialogs/dialog_migrate_3d_models.cpp
- Was: SRV_LIB_087

## 3D viewer

### Interactive 3D board viewer
- ID: REQ_LIB_120
- Statement: ticad shall render the board in 3D, including board body, copper, mask, silkscreen, paste and components, with orbit, pan, zoom and preset views, and update the view as the design changes.
- Detail: KiCad 3D Viewer (OpenGL, with SpaceMouse and navlib support). Altium: 3D Layout Mode (key 3), orthographic and perspective. OrCAD X and Allegro: 3DX Canvas.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:3d-viewer/3d_viewer/eda_3d_viewer_frame.cpp; kicad:3d-viewer/3d_navlib/; https://www.altium.com/documentation/altium-designer/pcb/3d-view; https://ema-eda.com/how-to-page/how-to-use-3d-functionality-in-orcad-x
- Was: SRV_LIB_089

### 3D projection modes
- ID: REQ_LIB_121
- Statement: ticad shall switch the 3D viewer between orthographic and perspective projection.
- Detail: KiCad 3D Viewer (OpenGL, with SpaceMouse and navlib support). Altium: 3D Layout Mode (key 3), orthographic and perspective. OrCAD X and Allegro: 3DX Canvas.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:3d-viewer/3d_viewer/eda_3d_viewer_frame.cpp; kicad:3d-viewer/3d_navlib/; https://www.altium.com/documentation/altium-designer/pcb/3d-view; https://ema-eda.com/how-to-page/how-to-use-3d-functionality-in-orcad-x
- Was: SRV_LIB_089

### 3D mouse input
- ID: REQ_LIB_122
- Statement: ticad shall accept 3D mouse input to navigate the 3D viewer.
- Detail: KiCad 3D Viewer (OpenGL, with SpaceMouse and navlib support). Altium: 3D Layout Mode (key 3), orthographic and perspective. OrCAD X and Allegro: 3DX Canvas.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:3d-viewer/3d_viewer/eda_3d_viewer_frame.cpp; kicad:3d-viewer/3d_navlib/; https://www.altium.com/documentation/altium-designer/pcb/3d-view; https://ema-eda.com/how-to-page/how-to-use-3d-functionality-in-orcad-x
- Was: SRV_LIB_089

### Realistic 3D material mode
- ID: REQ_LIB_123
- Statement: ticad shall colour the board, mask, silkscreen and finish in the 3D viewer from the layer stack.
- Detail: KiCad: realistic mode from stackup colours, plus a raytracing renderer with shadows, reflections, refractions, post-processing and SSAO. Altium: Realistic and By Layer colours, and the PCB 3D Movie Editor. Raytracing in Altium, OrCAD and Allegro: unknown.
- Found in: KiCad yes; Altium unknown; OrCAD X unknown; Allegro X unknown
- Priority: should
- Sources: kicad:3d-viewer/3d_rendering/raytracing/; kicad:3d-viewer/3d_rendering/post_shader_ssao.cpp; https://www.altium.com/documentation/altium-designer/pcb/3d-view
- Was: SRV_LIB_090

### Raytraced 3D rendering
- ID: REQ_LIB_124
- Statement: ticad shall render presentation images of the board with raytracing or physically based shading.
- Detail: KiCad: realistic mode from stackup colours, plus a raytracing renderer with shadows, reflections, refractions, post-processing and SSAO. Altium: Realistic and By Layer colours, and the PCB 3D Movie Editor. Raytracing in Altium, OrCAD and Allegro: unknown.
- Found in: KiCad yes; Altium unknown; OrCAD X unknown; Allegro X unknown
- Priority: should
- Sources: kicad:3d-viewer/3d_rendering/raytracing/; kicad:3d-viewer/3d_rendering/post_shader_ssao.cpp; https://www.altium.com/documentation/altium-designer/pcb/3d-view
- Was: SRV_LIB_090

### 3D layer and object visibility
- ID: REQ_LIB_125
- Statement: ticad shall toggle the visibility of individual layers and of object classes (THT, SMD and virtual components, DNP, models, zones and user layers) in the 3D viewer.
- Detail: KiCad 3D Appearance manager with presets, and show and hide of THT, SMD, virtual and DNP models. Altium: View Configuration with layer transparency. OrCAD: 3D canvas filters.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:3d-viewer/3d_viewer/; https://www.altium.com/documentation/altium-designer/pcb/3d-view
- Was: SRV_LIB_091

### 3D visibility presets
- ID: REQ_LIB_126
- Statement: ticad shall save and recall 3D viewer visibility presets.
- Detail: KiCad 3D Appearance manager with presets, and show and hide of THT, SMD, virtual and DNP models. Altium: View Configuration with layer transparency. OrCAD: 3D canvas filters.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:3d-viewer/3d_viewer/; https://www.altium.com/documentation/altium-designer/pcb/3d-view
- Was: SRV_LIB_091

### 3D cross-section view
- ID: REQ_LIB_127
- Statement: ticad shall provide an adjustable cutting plane in the 3D viewer, along any axis with offset, tilt and invert, to view the board and components in section.
- Detail: Altium: View > Toggle Section View with a drag gizmo and Invert Cutout. OrCAD X and Allegro: Enable Cutting plane with Offset and Tilt (3DX Canvas). KiCad: none in the 3D viewer.
- Found in: KiCad no; Altium yes; OrCAD X partial; Allegro X yes
- Priority: should
- Sources: https://www.altium.com/documentation/altium-designer/pcb/3d-view; https://community.cadence.com/cadence_technology_forums/pcb-design/f/allegro-x-pcb-editor/63057/3d-canvas-versus-3dx-canvas
- Was: SRV_LIB_092

### 3D measurement
- ID: REQ_LIB_128
- Statement: ticad shall measure distances between points, edges and faces of board and component geometry in the 3D viewer.
- Detail: Altium: Reports > Measure 3D Objects. OrCAD X: ALT+hover distance between components. KiCad: none in 3D.
- Found in: KiCad no; Altium yes; OrCAD X yes; Allegro X unknown
- Priority: should
- Sources: https://www.altium.com/documentation/altium-designer/pcb/3d-view; https://ema-eda.com/how-to-page/how-to-use-3d-functionality-in-orcad-x
- Was: SRV_LIB_093

### 3D board thickness scaling
- ID: REQ_LIB_129
- Statement: ticad shall scale the displayed board thickness in the 3D viewer to exaggerate it for inspection.
- Detail: Altium: board thickness scaling 1x to 100x, plus folded rigid-flex (and Export Folded Board in STEP). KiCad: none.
- Found in: KiCad no; Altium yes; OrCAD X unknown; Allegro X unknown
- Priority: could
- Sources: https://www.altium.com/documentation/altium-designer/pcb/3d-view; https://www.altium.com/documentation/altium-designer/design-tools-interfacing/mechanical-data-import-export
- Was: SRV_LIB_094

### Folded rigid-flex 3D view
- ID: REQ_LIB_130
- Statement: ticad shall show a rigid-flex board in the 3D viewer folded according to its bend definitions.
- Detail: Altium: board thickness scaling 1x to 100x, plus folded rigid-flex (and Export Folded Board in STEP). KiCad: none.
- Found in: KiCad no; Altium yes; OrCAD X unknown; Allegro X unknown
- Priority: could
- Sources: https://www.altium.com/documentation/altium-designer/pcb/3d-view; https://www.altium.com/documentation/altium-designer/design-tools-interfacing/mechanical-data-import-export
- Was: SRV_LIB_094

### 3D image export
- ID: REQ_LIB_131
- Statement: ticad shall export rendered 3D images in PNG and JPEG formats, or to the clipboard, at a user-chosen resolution.
- Detail: KiCad: Export Image and Copy to clipboard, and kicad-cli pcb render (raytraced). Altium: File > Export > PCB 3D Print, plus PCB 3D Video (Movie Editor) and PDF3D. Allegro and OrCAD: 3D PDF export.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X unknown
- Priority: should
- Sources: kicad:kicad/cli/command_pcb_render.cpp; https://www.altium.com/documentation/altium-designer/pcb/3d-view
- Was: SRV_LIB_095

## 3D export and MCAD collaboration

### Enclosure model import
- ID: REQ_LIB_135
- Statement: ticad shall import STEP models of enclosures and mechanical parts into the 3D scene of the board, positioned relative to the board.
- Detail: Altium: enclosure STEP imported as a 3D body, with board shape definable from the MCAD board shape. OrCAD X: enclosure STEP added under the Mechanical category in the 3D canvas. Allegro: unknown (a forum post says enclosure checks were not supported in older 3DX); KiCad: no.
- Found in: KiCad no; Altium yes; OrCAD X yes; Allegro X unknown
- Priority: should
- Sources: https://www.altium.com/documentation/altium-designer/design-tools-interfacing/mechanical-data-import-export; https://ema-eda.com/how-to-page/how-to-use-3d-functionality-in-orcad-x
- Was: SRV_LIB_098

### STEP board assembly export
- ID: REQ_LIB_137
- Statement: ticad shall export the board and components as a STEP assembly in AP214 or AP242 format, with user-selected options to include copper, mask and silkscreen, to include or exclude DNP, virtual and unmodelled parts, to substitute models, to set the origin (absolute, grid, drill or place origin, board centre) and to fuse or keep separate shapes.
- Detail: KiCad: Export STEP (dialog_export_step and kicad-cli pcb export step) with copper, silkscreen, solder-mask, board-only, no-DNP, origin and fuse options. Altium: File > Export > STEP 3D (AP214; Folded Board, Skip Free and Hidden 3D Bodies, Export As Single Part, pad hole options). Allegro: File > Export > STEP (24.1 uses Spatial InterOp 3D); OrCAD X: File > 3D Export.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/exporters/step/exporter_step.cpp; kicad:kicad/cli/command_pcb_export_3d.cpp; https://www.altium.com/documentation/altium-designer/design-tools-interfacing/mechanical-data-import-export
- Was: SRV_LIB_099

### 3D mesh export
- ID: REQ_LIB_138
- Statement: ticad shall export the 3D board in at least one of the VRML, glTF, STL and PLY mesh formats.
- Detail: KiCad 10 3D export formats: STEP, STPZ, BREP, XAO, GLB, PLY, STL, U3D, PDF (3D), plus VRML (dialog_export_vrml). Altium: Parasolid (can include copper), VRML and PDF3D; native glTF not found. OrCAD X: STEP, IGES, ACIS and 3D PDF (per a Cadence FAQ snippet).
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X partial
- Priority: should
- Sources: kicad:kicad/cli/command_pcb_export_3d.cpp; kicad:pcbnew/exporters/exporter_vrml.cpp; https://www.altium.com/documentation/altium-designer/design-tools-interfacing/mechanical-data-import-export
- Was: SRV_LIB_100

### 3D B-rep export
- ID: REQ_LIB_139
- Statement: ticad shall export the 3D board in at least one of the BREP, Parasolid, XAO and IGES boundary-representation formats.
- Detail: KiCad 10 3D export formats: STEP, STPZ, BREP, XAO, GLB, PLY, STL, U3D, PDF (3D), plus VRML (dialog_export_vrml). Altium: Parasolid (can include copper), VRML and PDF3D; native glTF not found. OrCAD X: STEP, IGES, ACIS and 3D PDF (per a Cadence FAQ snippet).
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X partial
- Priority: should
- Sources: kicad:kicad/cli/command_pcb_export_3d.cpp; kicad:pcbnew/exporters/exporter_vrml.cpp; https://www.altium.com/documentation/altium-designer/design-tools-interfacing/mechanical-data-import-export
- Was: SRV_LIB_100

### Per-footprint STEP export
- ID: REQ_LIB_140
- Statement: ticad shall export the 3D model of a single footprint, with generated pad and body, as a STEP file.
- Detail: OrCAD X and Allegro: 3d_model_export per footprint. Allegro Library Creator: STEP output. KiCad: none, beyond exporting a board that contains one part.
- Found in: KiCad no; Altium unknown; OrCAD X yes; Allegro X yes
- Priority: could
- Sources: https://community.cadence.com/cadence_technology_forums/orcadx/f/orcad-x-presto-pcb/63108/how-to-export-the-3d-model-step-file-for-individual-footprints-from-the-pcb-board
- Was: SRV_LIB_102

### IDF export
- ID: REQ_LIB_141
- Statement: ticad shall export an IDF 3.0 board file (.emn) and library file (.emp) containing the outline, cutouts, holes, keepouts, component placements and heights.
- Detail: KiCad: Export IDF (export_idf.cpp, IDFv3) only, with no board import. Altium: File > Import/Export > IDF Board (up to v3.0). Allegro: File > Export/Import > IDF (2.0 and 3.0); OrCAD X: IDF export listed.
- Found in: KiCad partial; Altium yes; OrCAD X partial; Allegro X yes
- Priority: should
- Sources: kicad:pcbnew/exporters/export_idf.cpp; https://www.altium.com/documentation/altium-designer/design-tools-interfacing/mechanical-data-import-export; https://community.cadence.com/cadence_technology_forums/pcb-design/f/allegro-x-pcb-editor/57937/understanding-mechanical-data-exchange-formats
- Was: SRV_LIB_103

### IDF board import
- ID: REQ_LIB_142
- Statement: ticad shall import an IDF board file to update the board outline and the component placements.
- Detail: KiCad: Export IDF (export_idf.cpp, IDFv3) only, with no board import. Altium: File > Import/Export > IDF Board (up to v3.0). Allegro: File > Export/Import > IDF (2.0 and 3.0); OrCAD X: IDF export listed.
- Found in: KiCad partial; Altium yes; OrCAD X partial; Allegro X yes
- Priority: should
- Sources: kicad:pcbnew/exporters/export_idf.cpp; https://www.altium.com/documentation/altium-designer/design-tools-interfacing/mechanical-data-import-export; https://community.cadence.com/cadence_technology_forums/pcb-design/f/allegro-x-pcb-editor/57937/understanding-mechanical-data-exchange-formats
- Was: SRV_LIB_103

### IDX baseline export
- ID: REQ_LIB_143
- Statement: ticad shall export an IDX (ProSTEP EDMD) baseline of the board for MCAD tools.
- Detail: Allegro: IDX 1.2 and 2.0 baseline and incremental import and export, rebaseline, accept or reject per change and transaction history; OrCAD X: ECO > IDX Import (IDX In, Use as Baseline, IDX Flow Manager); Altium: MCAD IDX Exchange panel (Export Baseline, Import Baseline; extension plus subscription). KiCad: none.
- Found in: KiCad no; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: https://resources.pcb.cadence.com/i/1180284/7; https://www.ema-eda.com/how-to-page/how-to-import-a-board-outline-from-an-idx-file-with-orcad-x-presto/; https://www.altium.com/documentation/altium-designer/design-tools-interfacing/mechanical-data-import-export
- Was: SRV_LIB_104

### IDX incremental exchange
- ID: REQ_LIB_144
- Statement: ticad shall send and receive IDX incremental change proposals for the board outline, holes, keepouts and component moves.
- Detail: Allegro: IDX 1.2 and 2.0 baseline and incremental import and export, rebaseline, accept or reject per change and transaction history; OrCAD X: ECO > IDX Import (IDX In, Use as Baseline, IDX Flow Manager); Altium: MCAD IDX Exchange panel (Export Baseline, Import Baseline; extension plus subscription). KiCad: none.
- Found in: KiCad no; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: https://resources.pcb.cadence.com/i/1180284/7; https://www.ema-eda.com/how-to-page/how-to-import-a-board-outline-from-an-idx-file-with-orcad-x-presto/; https://www.altium.com/documentation/altium-designer/design-tools-interfacing/mechanical-data-import-export
- Was: SRV_LIB_104

### IDX change review
- ID: REQ_LIB_145
- Statement: ticad shall let the user accept or reject each received IDX change item by item.
- Detail: Allegro: IDX 1.2 and 2.0 baseline and incremental import and export, rebaseline, accept or reject per change and transaction history; OrCAD X: ECO > IDX Import (IDX In, Use as Baseline, IDX Flow Manager); Altium: MCAD IDX Exchange panel (Export Baseline, Import Baseline; extension plus subscription). KiCad: none.
- Found in: KiCad no; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: https://resources.pcb.cadence.com/i/1180284/7; https://www.ema-eda.com/how-to-page/how-to-import-a-board-outline-from-an-idx-file-with-orcad-x-presto/; https://www.altium.com/documentation/altium-designer/design-tools-interfacing/mechanical-data-import-export
- Was: SRV_LIB_104

### IDX transaction history
- ID: REQ_LIB_146
- Statement: ticad shall keep a transaction history of IDX exchanges.
- Detail: Allegro: IDX 1.2 and 2.0 baseline and incremental import and export, rebaseline, accept or reject per change and transaction history; OrCAD X: ECO > IDX Import (IDX In, Use as Baseline, IDX Flow Manager); Altium: MCAD IDX Exchange panel (Export Baseline, Import Baseline; extension plus subscription). KiCad: none.
- Found in: KiCad no; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: https://resources.pcb.cadence.com/i/1180284/7; https://www.ema-eda.com/how-to-page/how-to-import-a-board-outline-from-an-idx-file-with-orcad-x-presto/; https://www.altium.com/documentation/altium-designer/design-tools-interfacing/mechanical-data-import-export
- Was: SRV_LIB_104

### MCAD round-trip synchronisation
- ID: REQ_LIB_147
- Statement: ticad shall synchronise board shape, cutouts, components, holes, copper and rigid-flex bends with an MCAD tool in both directions through a documented exchange rather than a proprietary single-vendor bridge.
- Detail: Altium MCAD CoDesigner: push and pull via Workspace with SOLIDWORKS, Inventor, Creo, NX and Fusion, syncing board shape, components, 3D copper, countersinks, cavities, rigid-flex and component links. Cadence: IDX-based flows with SOLIDWORKS and Creo (EMA). KiCad: none.
- Found in: KiCad no; Altium yes; OrCAD X partial; Allegro X partial
- Priority: could
- Sources: https://www.altium.com/documentation/altium-codesigner/new; https://www.ema-eda.com/products/orcad/features/on-demand-ecad-mcad-collaboration/
- Was: SRV_LIB_105

### Component placement export
- ID: REQ_LIB_149
- Statement: ticad shall export component reference, position, rotation and side as a CSV or text file.
- Detail: KiCad: position file export (place_file_exporter), with import via the API or scripts only. OrCAD X: ECO > Import Placement and Manufacturing > Export Placement. Altium: Pick and Place export, and placement through IDF or IDX import.
- Found in: KiCad partial; Altium partial; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: kicad:pcbnew/exporters/place_file_exporter.cpp; https://resources.pcb.cadence.com/orcad-x-presto-user-guide/09-placing-components-and-circuits-in-orcad-x-presto
- Was: SRV_LIB_108

### Component placement import
- ID: REQ_LIB_150
- Statement: ticad shall import a CSV or text file of component reference, position, rotation and side to apply placements fixed in MCAD to the board.
- Detail: KiCad: position file export (place_file_exporter), with import via the API or scripts only. OrCAD X: ECO > Import Placement and Manufacturing > Export Placement. Altium: Pick and Place export, and placement through IDF or IDX import.
- Found in: KiCad partial; Altium partial; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: kicad:pcbnew/exporters/place_file_exporter.cpp; https://resources.pcb.cadence.com/orcad-x-presto-user-guide/09-placing-components-and-circuits-in-orcad-x-presto
- Was: SRV_LIB_108

### Mechanical ownership flag
- ID: REQ_LIB_151
- Statement: ticad shall flag objects received from MCAD, such as the outline, mounting holes and connectors, as mechanically owned.
- Detail: Allegro: FIXED property plus IDX ownership. Altium: locked objects and CoDesigner component links. KiCad: locked items.
- Found in: KiCad partial; Altium yes; OrCAD X unknown; Allegro X yes
- Priority: could
- Sources: kicad:include/board_item.h; https://resources.pcb.cadence.com/i/1180284/7
- Was: SRV_LIB_109

### Mechanical ownership locking
- ID: REQ_LIB_152
- Statement: ticad shall not move mechanically owned objects during electrical edits.
- Detail: Allegro: FIXED property plus IDX ownership. Altium: locked objects and CoDesigner component links. KiCad: locked items.
- Found in: KiCad partial; Altium yes; OrCAD X unknown; Allegro X yes
- Priority: could
- Sources: kicad:include/board_item.h; https://resources.pcb.cadence.com/i/1180284/7
- Was: SRV_LIB_109

## Netlist, ECO and schematic interface

### Netlist update from schematic
- ID: REQ_LIB_153
- Statement: ticad shall import the netlist directly from the integrated schematic tool to update the board.
- Detail: KiCad: Update PCB from Schematic (dialog_update_pcb) with dry-run messages, and Import Netlist. Altium: Engineering Change Order dialog (Validate Changes, Execute Changes). OrCAD X: PCB > Update Layout from Capture; Allegro: File > Import > Logic.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/dialogs/dialog_update_pcb.cpp; kicad:pcbnew/netlist_reader/board_netlist_updater.cpp; https://www.altium.com/documentation/altium-designer/differences-panel
- Was: SRV_LIB_110

### Forward annotation change preview
- ID: REQ_LIB_154
- Statement: ticad shall list the proposed changes of a netlist update, covering added, removed and replaced footprints and changed values, fields, nets and net classes, for the user to review before applying them.
- Detail: KiCad: Update PCB from Schematic (dialog_update_pcb) with dry-run messages, and Import Netlist. Altium: Engineering Change Order dialog (Validate Changes, Execute Changes). OrCAD X: PCB > Update Layout from Capture; Allegro: File > Import > Logic.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/dialogs/dialog_update_pcb.cpp; kicad:pcbnew/netlist_reader/board_netlist_updater.cpp; https://www.altium.com/documentation/altium-designer/differences-panel
- Was: SRV_LIB_110

### Netlist update options
- ID: REQ_LIB_155
- Statement: ticad shall offer netlist update options to match footprints by reference or by persistent ID, update or keep footprints, delete extra footprints, override locks, update or remove fields, transfer groups and apply design block layouts.
- Detail: KiCad dialog_update_pcb options: Relink footprints, Transfer groups, Apply design block layouts, Update footprints, Delete extra footprints, Override locks, Update fields, Remove extra fields. Altium: per-line enable checkboxes in the ECO dialog, and Comparator settings (Generate Change Orders or Ignore Differences).
- Found in: KiCad yes; Altium yes; OrCAD X unknown; Allegro X partial
- Priority: must
- Sources: kicad:pcbnew/dialogs/dialog_update_pcb_base.h; https://www.altium.com/documentation/altium-designer/differences-panel
- Was: SRV_LIB_111

### Per-change update exclusion
- ID: REQ_LIB_156
- Statement: ticad shall let the user exclude individual changes from a netlist update.
- Detail: KiCad dialog_update_pcb options: Relink footprints, Transfer groups, Apply design block layouts, Update footprints, Delete extra footprints, Override locks, Update fields, Remove extra fields. Altium: per-line enable checkboxes in the ECO dialog, and Comparator settings (Generate Change Orders or Ignore Differences).
- Found in: KiCad yes; Altium yes; OrCAD X unknown; Allegro X partial
- Priority: must
- Sources: kicad:pcbnew/dialogs/dialog_update_pcb_base.h; https://www.altium.com/documentation/altium-designer/differences-panel
- Was: SRV_LIB_111

### Native netlist import
- ID: REQ_LIB_157
- Statement: ticad shall import a documented native netlist format.
- Detail: KiCad: KiCad S-expression and legacy netlists (kicad_netlist_reader, legacy_netlist_reader). Allegro: Import Logic (Cadence and third-party netlists). Altium: netlist import via a blank project.
- Found in: KiCad yes; Altium partial; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/netlist_reader/netlist_reader.cpp
- Was: SRV_LIB_112

### Third-party netlist import
- ID: REQ_LIB_158
- Statement: ticad shall import third-party netlist formats, including a generic keyword ASCII format and the Telesis format.
- Detail: KiCad: KiCad S-expression and legacy netlists (kicad_netlist_reader, legacy_netlist_reader). Allegro: Import Logic (Cadence and third-party netlists). Altium: netlist import via a blank project.
- Found in: KiCad yes; Altium partial; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/netlist_reader/netlist_reader.cpp
- Was: SRV_LIB_112

### Persistent symbol-to-footprint link
- ID: REQ_LIB_159
- Statement: ticad shall store on each footprint a persistent unique-identifier path to its schematic symbol so that re-annotation of references does not break the link.
- Detail: KiCad: footprint path (KIID path) with relink by reference when needed (MAIL_PCB_UPDATE_LINKS). Altium: Unique IDs (Component Links). Allegro: unknown.
- Found in: KiCad yes; Altium yes; OrCAD X unknown; Allegro X unknown
- Priority: must
- Sources: kicad:pcbnew/footprint.h; kicad:include/mail_type.h
- Was: SRV_LIB_113

### Back annotation
- ID: REQ_LIB_160
- Statement: ticad shall send board-side changes to reference, footprint assignment, value, fields and nets back to the schematic as a change list that the user reviews.
- Detail: KiCad: Update Schematic from PCB (MAIL_SCH_UPDATE). Altium: Design > Update Schematics; OrCAD X: PCB > Update Schematic (menu path unverified). Allegro: back-annotation to System Capture (File > Import > Layout) or a Capture swap file.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:include/mail_type.h; https://community.cadence.com/cadence_blogs_8/b/pcb/posts/customer-support-recommended-pin-swapping-in-allegro-design-entry-cis-and-pcb-editor-flow
- Was: SRV_LIB_114

### Pin swap
- ID: REQ_LIB_161
- Statement: ticad shall swap equivalent pins, as defined by swap groups from the netlist or library, and update the copper nets.
- Detail: KiCad: Swap Pad Nets and Swap Gate Nets (swapPadNets, swapGateNets), back-annotated through Update Schematic. Altium: Configure Pin Swapping (pin, pair and part groups), back-annotated by swapping symbol pins or net labels. Allegro: Place > Swap > Pins and Functions, then back-annotate.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: kicad:pcbnew/tools/pcb_actions.cpp; https://www.altium.com/documentation/altium-designer/swapping-pins-pairs-parts; https://www.altium.com/documentation/altium-designer/pcb/placing-components
- Was: SRV_LIB_116, SRV_BRD_110

### Gate swap
- ID: REQ_LIB_162
- Statement: ticad shall swap equivalent gates, as defined by swap groups from the netlist or library, and update the copper nets.
- Detail: KiCad: Swap Pad Nets and Swap Gate Nets (swapPadNets, swapGateNets), back-annotated through Update Schematic. Altium: Configure Pin Swapping (pin, pair and part groups), back-annotated by swapping symbol pins or net labels. Allegro: Place > Swap > Pins and Functions, then back-annotate.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: kicad:pcbnew/tools/pcb_actions.cpp; https://www.altium.com/documentation/altium-designer/swapping-pins-pairs-parts; https://www.altium.com/documentation/altium-designer/pcb/placing-components
- Was: SRV_LIB_116, SRV_BRD_111

### Swap back annotation
- ID: REQ_LIB_163
- Statement: ticad shall back-annotate pin and gate swaps to the schematic.
- Detail: KiCad: Swap Pad Nets and Swap Gate Nets (swapPadNets, swapGateNets), back-annotated through Update Schematic. Altium: Configure Pin Swapping (pin, pair and part groups), back-annotated by swapping symbol pins or net labels. Allegro: Place > Swap > Pins and Functions, then back-annotate.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: kicad:pcbnew/tools/pcb_actions.cpp; https://www.altium.com/documentation/altium-designer/swapping-pins-pairs-parts; https://www.altium.com/documentation/altium-designer/pcb/placing-components
- Was: SRV_LIB_116, SRV_BRD_110, SRV_BRD_111

### Cross-probe from board to schematic
- ID: REQ_LIB_164
- Statement: ticad shall highlight and select in the schematic the component, pin or net that the user selects in the board.
- Detail: KiCad: Kiway MAIL_CROSS_PROBE and MAIL_SELECTION (selection sync). Altium: Tools > Cross Probe (Continuous, Jump To) and Cross Select Mode. OrCAD X: layout-to-schematic cross-select with Capture.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:include/mail_type.h; kicad:pcbnew/tools/pcb_actions.cpp; https://www.altium.com/documentation/altium-designer/cross-probing-selecting-schematics-pcb
- Was: SRV_LIB_117, SRV_BRD_077

### Cross-probe from schematic to board
- ID: REQ_LIB_165
- Statement: ticad shall highlight and select in the board the component or net that the user selects in the schematic or the bill of materials.
- Detail: KiCad: Kiway MAIL_CROSS_PROBE and MAIL_SELECTION (selection sync). Altium: Tools > Cross Probe (Continuous, Jump To) and Cross Select Mode. OrCAD X: layout-to-schematic cross-select with Capture.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:include/mail_type.h; kicad:pcbnew/tools/pcb_actions.cpp; https://www.altium.com/documentation/altium-designer/cross-probing-selecting-schematics-pcb
- Was: SRV_LIB_117, SRV_BRD_077

### Automatic cross-select option
- ID: REQ_LIB_166
- Statement: ticad shall provide a user option that turns automatic cross-select between the board and the schematic on or off.
- Detail: KiCad: Kiway MAIL_CROSS_PROBE and MAIL_SELECTION (selection sync). Altium: Tools > Cross Probe (Continuous, Jump To) and Cross Select Mode. OrCAD X: layout-to-schematic cross-select with Capture.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:include/mail_type.h; kicad:pcbnew/tools/pcb_actions.cpp; https://www.altium.com/documentation/altium-designer/cross-probing-selecting-schematics-pcb
- Was: SRV_LIB_117, SRV_BRD_077

### External cross-probing interface
- ID: REQ_LIB_167
- Statement: ticad shall expose a documented local inter-process interface through which an external schematic tool sends and receives cross-probe and selection messages for components, pins and nets.
- Detail: KiCad: eda_dde socket on port 4242 (PCB) and 4243 (schematic), with messages $PART:, $PIN: and $NET:, plus the KiCad IPC API (protobuf). Altium: DXP API (internal). Allegro: SKILL and IPC with Capture (proprietary).
- Found in: KiCad yes; Altium partial; OrCAD X partial; Allegro X partial
- Priority: must
- Sources: kicad:common/eda_dde.cpp; kicad:include/eda_dde.h
- Was: SRV_LIB_118

### Netlist export from board
- ID: REQ_LIB_168
- Statement: ticad shall export the current board connectivity as a netlist for comparison with the schematic.
- Detail: KiCad: MAIL_PCB_GET_NETLIST, IPC-D-356 and GenCAD exports. Altium: Design > Netlist > Create Netlist From Connected Copper. Allegro: Export Netlist.
- Found in: KiCad yes; Altium yes; OrCAD X unknown; Allegro X yes
- Priority: should
- Sources: kicad:include/mail_type.h; kicad:pcbnew/exporters/export_d356.cpp
- Was: SRV_LIB_119

## Import and export of other tools' data

### Board import from other PCB tools
- ID: REQ_LIB_169
- Statement: ticad shall import boards, with layer stack, board outline, footprints, pads, tracks, vias, zones, rules and text, from Altium, Allegro, PADS, Eagle and EasyEDA files on disk.
- Detail: KiCad 10 PCB_FILE_T: Altium Designer, CircuitStudio, CircuitMaker, SolidWorks PCB, Allegro (.brd binary, new in 10), Fabmaster ASCII, CADSTAR archive, Eagle, EasyEDA (Std and Pro), gEDA, P-CAD, PADS, Legacy KiCad. Altium Import Wizard: Allegro (needs Allegro installed), OrCAD, PADS, Xpedition, Eagle, KiCad, CADSTAR, CR-5000, P-CAD. OrCAD X: Import Altium PCB, Eagle, PADS; Allegro: CAD Translators (no KiCad or CADSTAR).
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/pcb_io/pcb_io_mgr.h; kicad:pcbnew/pcb_io; https://www.altium.com/documentation/altium-designer/design-tools-interfacing; https://ema-eda.com/how-to-page/how-to-import-an-altium-pcb-file-in-orcad-x-presto
- Was: SRV_LIB_120

### Board import translation report
- ID: REQ_LIB_170
- Statement: ticad shall report the items that it could not translate when it imports a board file.
- Detail: KiCad 10 PCB_FILE_T: Altium Designer, CircuitStudio, CircuitMaker, SolidWorks PCB, Allegro (.brd binary, new in 10), Fabmaster ASCII, CADSTAR archive, Eagle, EasyEDA (Std and Pro), gEDA, P-CAD, PADS, Legacy KiCad. Altium Import Wizard: Allegro (needs Allegro installed), OrCAD, PADS, Xpedition, Eagle, KiCad, CADSTAR, CR-5000, P-CAD. OrCAD X: Import Altium PCB, Eagle, PADS; Allegro: CAD Translators (no KiCad or CADSTAR).
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/pcb_io/pcb_io_mgr.h; kicad:pcbnew/pcb_io; https://www.altium.com/documentation/altium-designer/design-tools-interfacing; https://ema-eda.com/how-to-page/how-to-import-an-altium-pcb-file-in-orcad-x-presto
- Was: SRV_LIB_120

### Layer mapping on import
- ID: REQ_LIB_171
- Statement: ticad shall present a layer-mapping dialog on board import that auto-matches foreign layers to native layers and lets the user remap or drop them.
- Detail: KiCad: Imported Layers dialog (dialog_imported_layers, plugin_common_layer_mapping). Altium: Import Wizard layer mapping. Allegro: .cnv mapping for DXF.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/dialogs/dialog_imported_layers_base.h; kicad:pcbnew/pcb_io/common/plugin_common_layer_mapping.h
- Was: SRV_LIB_121

### Design rule translation on import
- ID: REQ_LIB_172
- Statement: ticad shall translate design rules and net classes from the source format on board import when the target has an equivalent.
- Detail: KiCad: altium_rule_transformer converts Altium rules to custom DRC rules. Allegro: Altium rules are not imported. Altium Import Wizard: imports rules from supported tools.
- Found in: KiCad partial; Altium yes; OrCAD X unknown; Allegro X no
- Priority: should
- Sources: kicad:pcbnew/pcb_io/altium/altium_rule_transformer.cpp
- Was: SRV_LIB_122

### Untranslated rule report
- ID: REQ_LIB_173
- Statement: ticad shall list the design rules that it did not translate on board import.
- Detail: KiCad: altium_rule_transformer converts Altium rules to custom DRC rules. Allegro: Altium rules are not imported. Altium Import Wizard: imports rules from supported tools.
- Found in: KiCad partial; Altium yes; OrCAD X unknown; Allegro X no
- Priority: should
- Sources: kicad:pcbnew/pcb_io/altium/altium_rule_transformer.cpp
- Was: SRV_LIB_122

### Export to other PCB tools
- ID: REQ_LIB_174
- Statement: ticad shall export the board in a neutral ASCII interchange format or in another PCB tool's ASCII format.
- Detail: Altium: exports Specctra, P-CAD ASCII PCB, Protel PCB 2.8 ASCII, CircuitMaker and CircuitStudio. KiCad: neutral formats only (Specctra DSN, GenCAD, IPC-2581, ODB++). Allegro: IPC-2581 and Specctra.
- Found in: KiCad partial; Altium yes; OrCAD X unknown; Allegro X partial
- Priority: could
- Sources: https://www.altium.com/documentation/altium-designer/design-tools-interfacing; kicad:pcbnew/exporters/export_gencad.cpp
- Was: SRV_LIB_125

### HyperLynx export
- ID: REQ_LIB_175
- Statement: ticad shall export HyperLynx files for signal-integrity analysis tools.
- Detail: KiCad: IPC-2581, ODB++, GenCAD, IPC-D-356, HyperLynx (.hyp). Altium: IPC-2581, ODB++, HyperLynx, Ansys EDB, Simbeor. Allegro: IPC-2581 (Rev A and B), ODB++ via the Valor ODB++ Inside add-on, Cadence SI formats.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/exporters; kicad:kicad/cli/command_pcb_export_ipc2581.cpp; kicad:kicad/cli/command_pcb_export_odb.cpp; https://www.altium.com/documentation/altium-designer/design-tools-interfacing
- Was: SRV_LIB_127

### Board reconstruction from manufacturing data
- ID: REQ_LIB_176
- Statement: ticad shall reconstruct a board from Gerber and drill, ODB++ or IPC-2581 data, converting copper to tracks, pads and regions, for reverse engineering.
- Detail: Altium: CAM Editor imports Gerber, ODB++, IPC-D-356 and NC drill, with conversion to a PCB document. Allegro: IPC-2581 stackup import via Cross-Section Editor, and board import for viewing only. KiCad: GerbView can export Gerber layers to a PCB.
- Found in: KiCad partial; Altium yes; OrCAD X unknown; Allegro X partial
- Priority: could
- Sources: kicad:gerbview/export_to_pcbnew.cpp; https://www.altium.com/documentation/altium-designer/cam-editor-imports-exports; https://community.cadence.com/cadence_blogs_8/b/pcb/posts/exchanging-stackup-using-ipc2581
- Was: SRV_LIB_128

### Layer stack import
- ID: REQ_LIB_177
- Statement: ticad shall import the layer stack from a neutral format such as IPC-2581 stackup.
- Detail: Allegro Cross-Section Editor: Import and Export IPC-2581 stackup. Altium: Layer Stack Manager import and export. KiCad: stackup in IPC-2581 and ODB++ export, and import from another board.
- Found in: KiCad partial; Altium yes; OrCAD X unknown; Allegro X yes
- Priority: should
- Sources: https://community.cadence.com/cadence_blogs_8/b/pcb/posts/exchanging-stackup-using-ipc2581
- Was: SRV_LIB_129

### Graphics import from DXF and SVG
- ID: REQ_LIB_179
- Statement: ticad shall import DXF and SVG graphics in the board and footprint editors onto a chosen layer, with scale, units, line width, origin or interactive placement and grouping, optionally converting closed shapes to filled polygons.
- Detail: KiCad: Import Graphics (DXF, SVG; placement, layer, scale, group, fix discontinuities), with drag-and-drop import (ddImportGraphics). Altium: DXF and DWG import and SVG via Place > Graphics. OrCAD X and Allegro: DXF In.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/import_gfx/graphics_importer_pcbnew.cpp; https://www.altium.com/documentation/altium-designer/design-tools-interfacing/autocad-dxf-import-export
- Was: SRV_LIB_130

### Image to polygon conversion
- ID: REQ_LIB_180
- Statement: ticad shall convert a raster image in PNG, JPEG or BMP format into vector polygons on a chosen silkscreen, copper, mask or user layer at a chosen size or resolution, with threshold and invert options, and deliver the polygons as a new footprint or place them directly.
- Detail: KiCad: Image Converter (bitmap2component, potrace vectorisation; outputs footprint, symbol, PostScript, drawing sheet). Altium: Place > Graphics, Import Image (JPG, BMP, PNG, SVG; Inverted Levels, Union, DPI). Allegro: File > Import > Logo (monochrome BMP to lines); OrCAD X: unknown.
- Found in: KiCad yes; Altium yes; OrCAD X unknown; Allegro X partial
- Priority: should
- Sources: kicad:bitmap2component/bitmap2component.h; https://www.altium.com/documentation/altium-designer/pcb-dlg-importimagepropertiesformimport-image-ad; https://community.cadence.com/cadence_technology_forums/pcb-design/f/allegro-x-pcb-editor/64968/idea-for-improvement-with-file-import-logo-feature
- Was: SRV_LIB_131

### Reference bitmap images
- ID: REQ_LIB_181
- Statement: ticad shall place reference bitmap images, such as mechanical drawings for tracing, on a non-fabricated layer of the board and footprint editors.
- Detail: KiCad: reference images (PCB_REFERENCE_IMAGE). Altium: image import. Others: unknown.
- Found in: KiCad yes; Altium yes; OrCAD X unknown; Allegro X unknown
- Priority: could
- Sources: kicad:pcbnew/pcb_reference_image.h
- Was: SRV_LIB_132

### Command-line import
- ID: REQ_LIB_182
- Statement: ticad shall run every import translator from the command line with options equivalent to those of its dialog.
- Detail: KiCad: kicad-cli pcb import and pcb export (step, glb, vrml, dxf, gencad, ipc2581, ipcd356, odb, svg, pdf, pos, drill). Allegro: batch translators and SKILL. Altium: output jobs (GUI-driven, with a scripting API).
- Found in: KiCad yes; Altium partial; OrCAD X unknown; Allegro X yes
- Priority: should
- Sources: kicad:kicad/cli/command_pcb_import.cpp; kicad:kicad/cli/command_pcb_export_3d.cpp
- Was: SRV_LIB_133

## Design reuse

### Design block libraries
- ID: REQ_LIB_183
- Statement: ticad shall store design blocks, being components with relative placement, routing, zones, graphics and rule areas with an optional linked schematic or without connectivity, in libraries.
- Detail: KiCad 10: Design Blocks panel (showDesignBlockPanel) and design block libraries (design_block_io), with PCB layout stored with the schematic. Altium: Design Reuse panel (Reuse Blocks, Snippets, Device and Managed Sheets); snippets hold graphics, cutouts, mechanical patterns and net-less copper. Allegro: reuse modules (.mdd) and the Pulse Module Manager; OrCAD X: Place Replicate modules (.mdd).
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:common/design_block_io.cpp; kicad:pcbnew/pcb_design_block_utils.cpp; https://www.altium.com/documentation/altium-designer/design-reuse; kicad:common/design_block.cpp
- Was: SRV_LIB_134, SRV_LIB_138

### Design block library browsing
- ID: REQ_LIB_184
- Statement: ticad shall list design blocks in a browsable library with a preview, a description and keywords.
- Detail: KiCad 10: Design Blocks panel with preview. Altium: Design Reuse panel. Allegro: Pulse Module Manager.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:common/design_block_io.cpp; kicad:pcbnew/pcb_design_block_utils.cpp; https://www.altium.com/documentation/altium-designer/design-reuse
- Was: SRV_LIB_134

### Design block placement
- ID: REQ_LIB_185
- Statement: ticad shall paste a design block from a library onto the board, including unconnected design blocks of graphics, cutouts, mechanical patterns and net-less copper.
- Detail: Altium: Snippets (local and Workspace). KiCad: design blocks without a schematic. Allegro: mechanical symbols.
- Found in: KiCad yes; Altium yes; OrCAD X unknown; Allegro X partial
- Priority: should
- Sources: https://www.altium.com/documentation/altium-designer/design-reuse; kicad:common/design_block.cpp
- Was: SRV_LIB_138

### Design block layout application
- ID: REQ_LIB_186
- Statement: ticad shall apply the stored layout of a design block to the footprints that match its circuit in the netlist, matching by hierarchy path or identifier and remapping nets.
- Detail: KiCad: Apply Design Block Layout (applyDesignBlockLayout), plus Apply design block layouts in Update PCB. Altium: Reuse Blocks placed through the ECO. Allegro and OrCAD: Place Replicate Apply (.mdd) to matched circuits, with module_instance_no_rename.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/tools/pcb_actions.cpp; kicad:pcbnew/dialogs/dialog_update_pcb_base.h; https://community.cadence.com/cadence_blogs_8/b/pcb/posts/what-s-good-about-allegro-placement-replication-fine-tuning-look-to-spb16-3-and-see
- Was: SRV_LIB_135

### Design block creation from selection
- ID: REQ_LIB_187
- Statement: ticad shall save a selection from the board as a new or updated design block.
- Detail: KiCad: Save to Linked Design Block and Place Linked Design Block. Altium: Reuse Block revisions in the Workspace. Allegro: Pulse Module Manager updates modules in the layout.
- Found in: KiCad yes; Altium yes; OrCAD X unknown; Allegro X yes
- Priority: should
- Sources: kicad:pcbnew/tools/pcb_actions.cpp; https://community.cadence.com/cadence_technology_forums/pcb-design/f/allegro-x-pulse-edm/59762/updating-modules-in-layout-with-pulse-module-manager
- Was: SRV_LIB_136

### Design block link propagation
- ID: REQ_LIB_188
- Statement: ticad shall keep a link from each placed design block instance to its design block and propagate later design block changes through it.
- Detail: KiCad: Save to Linked Design Block and Place Linked Design Block. Altium: Reuse Block revisions in the Workspace. Allegro: Pulse Module Manager updates modules in the layout.
- Found in: KiCad yes; Altium yes; OrCAD X unknown; Allegro X yes
- Priority: should
- Sources: kicad:pcbnew/tools/pcb_actions.cpp; https://community.cadence.com/cadence_technology_forums/pcb-design/f/allegro-x-pulse-edm/59762/updating-modules-in-layout-with-pulse-module-manager
- Was: SRV_LIB_136

### Design block placement across layer stacks
- ID: REQ_LIB_189
- Statement: ticad shall place a design block into a board with a different layer count by mapping layers by name or function, and report the content that it cannot map.
- Detail: Allegro: reuse across different layer counts if layer names match. KiCad: blocks are stored as board files, with layer mapping on paste unconfirmed.
- Found in: KiCad unknown; Altium unknown; OrCAD X unknown; Allegro X yes
- Priority: could
- Sources: https://community.cadence.com/cadence_technology_forums/pcb-design/f/allegro-x-pcb-editor/51126/reuse-module-with-different-stackup
- Was: SRV_LIB_137

