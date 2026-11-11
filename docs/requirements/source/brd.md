# Board setup and placement

## Board outline and mechanical definition

### Draw board outline from primitives
- ID: REQ_BRD_001
- Statement: ticad shall let the user define the board outline by drawing lines, arcs, circles, rectangles, polygons and Bezier curves on a board outline layer.
- Detail: KiCad draws on the `Edge.Cuts` layer with the normal drawing tools (`InteractiveDrawing.line/arc/rectangle/circle/graphicPolygon/bezier`). Altium uses `Design » Board Shape » Redefine Board Shape` / Board Planning Mode. Allegro/OrCAD X use the Design_Outline (Board Geometry) class, `Setup > Outlines > Board Outline`.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/tools/pcb_actions.cpp; kicad:pcbnew/tools/drawing_tool.cpp; https://www.altium.com/documentation/altium-designer/defining-board-shape; https://www.ema-eda.com/how-to-page/how-to-create-a-board-outline-from-a-dxf-in-orcad-x/
- Was: SRV_BRD_001

### Closed contours as board outline
- ID: REQ_BRD_002
- Statement: ticad shall treat every set of closed contours on the board outline layer as the board outline.
- Detail: KiCad draws on the `Edge.Cuts` layer with the normal drawing tools (`InteractiveDrawing.line/arc/rectangle/circle/graphicPolygon/bezier`). Altium uses `Design » Board Shape » Redefine Board Shape` / Board Planning Mode. Allegro/OrCAD X use the Design_Outline (Board Geometry) class, `Setup > Outlines > Board Outline`.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/tools/pcb_actions.cpp; kicad:pcbnew/tools/drawing_tool.cpp; https://www.altium.com/documentation/altium-designer/defining-board-shape; https://www.ema-eda.com/how-to-page/how-to-create-a-board-outline-from-a-dxf-in-orcad-x/
- Was: SRV_BRD_001

### Define outline from selected objects
- ID: REQ_BRD_003
- Statement: ticad shall set the board outline from a user selection of graphic objects that form a closed contour.
- Detail: Altium `Design » Board Shape » Define Board Shape from Selected Objects` (traces centreline or outer edge). OrCAD X / Allegro `Shape > Create Shape from Lines` after DXF import. KiCad achieves it by changing the layer of selected shapes to `Edge.Cuts` (no dedicated command).
- Found in: KiCad partial; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: https://www.altium.com/documentation/altium-designer/defining-board-shape; https://www.altium.com/documentation/altium-designer/pcb/rigid-flex-design/standard; https://www.ema-eda.com/how-to-page/how-to-create-a-board-outline-from-a-dxf-in-orcad-x/
- Was: SRV_BRD_002

### Edit outline vertices and edges
- ID: REQ_BRD_004
- Statement: ticad shall let the user move, add and delete board outline vertices, move board outline edges and convert board outline segments to arcs interactively.
- Detail: KiCad point editor (`PointEditor.removeCorner`, `InteractiveEdit.editVertices`, `moveCorner`, `moveMidpoint`). Altium `Design » Edit Board Shape`. Allegro uses `Edit > Vertex`, `Shape > Edit Boundary`.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/tools/pcb_point_editor.cpp; kicad:pcbnew/tools/pcb_actions.cpp; https://www.altium.com/documentation/altium-designer/pcb/rigid-flex-design/standard
- Was: SRV_BRD_003

### Board outline validation
- ID: REQ_BRD_005
- Statement: ticad shall report a board outline that is not closed, intersects itself or contains overlapping segments, identifying the location of each defect.
- Detail: KiCad DRC "Board outline/edge cuts malformed" with chaining epsilon (`DEFAULT_CHAINING_EPSILON_MM`), shown by DRC and 3D viewer. Altium shape definition fails when tracing cannot close; Allegro reports via DRC/outline checks.
- Found in: KiCad yes; Altium partial; OrCAD X unknown; Allegro X unknown
- Priority: must
- Sources: kicad:pcbnew/board.h; kicad:pcbnew/drc/; https://www.altium.com/documentation/altium-designer/pcb/rigid-flex-design/standard
- Was: SRV_BRD_004

### Internal cut-outs
- ID: REQ_BRD_006
- Statement: ticad shall support internal cut-outs of arbitrary shape inside the board outline.
- Detail: KiCad treats inner closed Edge.Cuts contours as cut-outs and supports oval/slot pads. Altium uses board cutout regions (Region kind = Board Cutout) and slot holes. Allegro uses `Setup > Outlines > Board Outline` cutout option and slotted padstacks.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/padstack.h; https://www.altium.com/documentation/altium-designer/defining-board-shape; https://www.altium.com/documentation/altium-designer/pcb/rigid-flex-design/standard
- Was: SRV_BRD_005

### Routed slots
- ID: REQ_BRD_007
- Statement: ticad shall support plated and non-plated routed slots inside the board outline.
- Detail: KiCad treats inner closed Edge.Cuts contours as cut-outs and supports oval/slot pads. Altium uses board cutout regions (Region kind = Board Cutout) and slot holes. Allegro uses `Setup > Outlines > Board Outline` cutout option and slotted padstacks.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/padstack.h; https://www.altium.com/documentation/altium-designer/defining-board-shape; https://www.altium.com/documentation/altium-designer/pcb/rigid-flex-design/standard
- Was: SRV_BRD_005

### Outline corner fillets
- ID: REQ_BRD_008
- Statement: ticad shall fillet selected board outline corners with a user-specified radius.
- Detail: KiCad `InteractiveEdit.filletLines`, `chamferLines`, `dogboneCorners`. Altium polygon edit and board shape edit support arcs; Allegro board outline dialog has corner fillet/chamfer options and `Manufacture > Drafting > Fillet/Chamfer`.
- Found in: KiCad yes; Altium partial; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: kicad:pcbnew/tools/pcb_actions.cpp; kicad:pcbnew/tools/item_modification_routine.cpp
- Was: SRV_BRD_006

### Outline corner chamfers
- ID: REQ_BRD_009
- Statement: ticad shall chamfer selected board outline corners with a user-specified distance.
- Detail: KiCad `InteractiveEdit.filletLines`, `chamferLines`, `dogboneCorners`. Altium polygon edit and board shape edit support arcs; Allegro board outline dialog has corner fillet/chamfer options and `Manufacture > Drafting > Fillet/Chamfer`.
- Found in: KiCad yes; Altium partial; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: kicad:pcbnew/tools/pcb_actions.cpp; kicad:pcbnew/tools/item_modification_routine.cpp
- Was: SRV_BRD_006

### Dog-bone relief for internal corners
- ID: REQ_BRD_010
- Statement: ticad shall add dog-bone relief to internal corners of routed slots.
- Detail: KiCad `InteractiveEdit.filletLines`, `chamferLines`, `dogboneCorners`. Altium polygon edit and board shape edit support arcs; Allegro board outline dialog has corner fillet/chamfer options and `Manufacture > Drafting > Fillet/Chamfer`.
- Found in: KiCad yes; Altium partial; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: kicad:pcbnew/tools/pcb_actions.cpp; kicad:pcbnew/tools/item_modification_routine.cpp
- Was: SRV_BRD_006

### Boolean operations on outline shapes
- ID: REQ_BRD_011
- Statement: ticad shall merge, subtract and intersect selected closed shapes to build board outlines and cut-outs.
- Detail: KiCad `InteractiveEdit.mergePolygons`, `subtractPolygons`, `intersectPolygons`, `healShapes`, `extendLines`. Altium/Allegro rely on shape editing and composite shape commands; boolean shape merge exists in Allegro shape editing (`Shape > Merge Shapes`).
- Found in: KiCad yes; Altium partial; OrCAD X partial; Allegro X partial
- Priority: should
- Sources: kicad:pcbnew/tools/pcb_actions.cpp; kicad:pcbnew/tools/item_modification_routine.cpp
- Was: SRV_BRD_007

### Import mechanical drawings
- ID: REQ_BRD_012
- Statement: ticad shall import DXF, DWG and SVG files with a user-set unit, scale, origin offset and source-layer to board-layer mapping.
- Detail: KiCad `Import Graphics` dialog (DXF, SVG; layer, scale, offset, place interactively). Altium `File » Import » DXF/DWG` with layer mapping. OrCAD X/Allegro `File > Import > MCAD > DXF` with layer conversion file.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/import_gfx/dialog_import_graphics.cpp; kicad:pcbnew/import_gfx/; https://www.altium.com/documentation/knowledge-base/altium-designer/import-a-mechanical-outline-to-pcb; https://www.ema-eda.com/how-to-page/how-to-create-a-board-outline-from-a-dxf-in-orcad-x/; kicad:pcbnew/import_gfx/dialog_import_graphics.cpp; kicad:kicad/cli/command_pcb_export_dxf.cpp; https://www.ema-eda.com/how-to-page/how-to-create-a-board-outline-from-a-dxf-in-orcad-x-presto/
- Was: SRV_BRD_008, SRV_LIB_106

### Export outline to DXF
- ID: REQ_BRD_013
- Statement: ticad shall export the board outline and other layers as DXF files.
- Detail: KiCad `Import Graphics` dialog (DXF, SVG; layer, scale, offset, place interactively). Altium `File » Import » DXF/DWG` with layer mapping. OrCAD X/Allegro `File > Import > MCAD > DXF` with layer conversion file.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: kicad:pcbnew/import_gfx/dialog_import_graphics.cpp; kicad:kicad/cli/command_pcb_export_dxf.cpp; https://www.ema-eda.com/how-to-page/how-to-create-a-board-outline-from-a-dxf-in-orcad-x-presto/
- Was: SRV_BRD_008, SRV_LIB_106

### Import mechanical data from IDF and IDX
- ID: REQ_BRD_014
- Statement: ticad shall import board outline, cut-outs, rule areas, mounting holes and fixed component positions from IDF 3.0, IDF 4.0 and IDX files.
- Detail: Allegro/OrCAD X `File > Import > IDF/IDX` and the IDX Flow Manager (maps BoardOutline, keepins/keepouts). Altium uses MCAD CoDesigner instead of file IDF import for this flow. KiCad exports IDF/STEP but has no IDF/IDX outline import.
- Found in: KiCad no; Altium partial; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: https://www.ema-eda.com/how-to-page/how-to-import-a-board-outline-from-an-idx-file-with-orcad-x-presto/; https://community.cadence.com/cadence_technology_forums/pcb-design/f/allegro-x-pcb-editor/57937/understanding-mechanical-data-exchange-formats; kicad:pcbnew/exporters/
- Was: SRV_BRD_009

### Bidirectional ECAD-MCAD exchange
- ID: REQ_BRD_015
- Statement: ticad shall exchange board outline, cut-outs, component positions and rule areas incrementally in both directions with MCAD tools, presenting each change to the user for acceptance.
- Detail: Altium MCAD CoDesigner (SOLIDWORKS, Creo, Inventor, NX, Fusion). Allegro X MCADx / IDX incremental exchange (`Tools > MCADX Collaboration`). KiCad has only one-way STEP export.
- Found in: KiCad no; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: https://www.ema-eda.com/how-to-page/how-to-seamlessly-collaborate-between-mcad-and-ecad-with-mcadx/; https://www.ema-eda.com/how-to-page/how-to-import-a-board-outline-from-an-idx-file-with-orcad-x-presto/; https://www.altium.com/documentation/knowledge-base/altium-designer/understanding-component-height-vs-3d-body-height-in-altium-designer
- Was: SRV_BRD_010

### Board outline from 3D body
- ID: REQ_BRD_016
- Statement: ticad shall derive the board outline from a user-selected face of an imported mechanical CAD model of the board.
- Detail: Altium `Design » Board Shape » Define Board Shape from 3D body`. Not found in KiCad or Cadence public docs.
- Found in: KiCad no; Altium yes; OrCAD X yes; Allegro X yes
- Priority: could
- Sources: https://www.altium.com/documentation/altium-designer/defining-board-shape; https://www.altium.com/documentation/altium-designer/design-tools-interfacing/mechanical-data-import-export; https://www.ema-eda.com/how-to-page/how-to-import-a-board-outline-from-an-idx-file-with-orcad-x-presto/
- Was: SRV_BRD_011, SRV_LIB_107

### Multiple board outlines
- ID: REQ_BRD_017
- Statement: ticad shall hold more than one disjoint board outline in one board and treat each as a separate board body in DRC, the 3D view and fabrication outputs.
- Detail: KiCad accepts multiple disjoint Edge.Cuts outlines (used for panels). Altium supports board regions and multi-board via separate projects; Allegro supports multiple outlines in panels.
- Found in: KiCad yes; Altium partial; OrCAD X unknown; Allegro X partial
- Priority: should
- Sources: kicad:pcbnew/board.h; https://www.altium.com/documentation/altium-designer/pcb/rigid-flex-design/standard
- Was: SRV_BRD_012

### Plated board edge attribute
- ID: REQ_BRD_018
- Statement: ticad shall store a plated board edge attribute for the board and include it in fabrication outputs.
- Detail: KiCad Board Setup `Board Finish` panel: plated board edge, copper finish, edge card connectors (None/Yes/Yes, bevelled). Castellated pad property. Altium uses layer stack surface finish and edge plating via board region properties.
- Found in: KiCad yes; Altium partial; OrCAD X unknown; Allegro X partial
- Priority: should
- Sources: kicad:pcbnew/board_stackup_manager/panel_board_finish.cpp; kicad:pcbnew/padstack.h
- Was: SRV_BRD_013

### Castellated pad attribute
- ID: REQ_BRD_019
- Statement: ticad shall store a castellated attribute on a pad and include it in fabrication outputs.
- Detail: KiCad Board Setup `Board Finish` panel: plated board edge, copper finish, edge card connectors (None/Yes/Yes, bevelled). Castellated pad property. Altium uses layer stack surface finish and edge plating via board region properties.
- Found in: KiCad yes; Altium partial; OrCAD X unknown; Allegro X partial
- Priority: should
- Sources: kicad:pcbnew/board_stackup_manager/panel_board_finish.cpp; kicad:pcbnew/padstack.h
- Was: SRV_BRD_013

### Edge-card connector bevel attribute
- ID: REQ_BRD_020
- Statement: ticad shall store an edge-card connector bevel attribute for the board and include it in fabrication outputs.
- Detail: KiCad Board Setup `Board Finish` panel: plated board edge, copper finish, edge card connectors (None/Yes/Yes, bevelled). Castellated pad property. Altium uses layer stack surface finish and edge plating via board region properties.
- Found in: KiCad yes; Altium partial; OrCAD X unknown; Allegro X partial
- Priority: should
- Sources: kicad:pcbnew/board_stackup_manager/panel_board_finish.cpp; kicad:pcbnew/padstack.h
- Was: SRV_BRD_013

### Copper to board edge clearance
- ID: REQ_BRD_021
- Statement: ticad shall check a user-defined minimum clearance between copper and the board outline, cut-outs and slots.
- Detail: KiCad `edge_clearance` constraint (Board Setup Constraints). Altium Board Outline Clearance rule. Allegro route keepin / `Setup > Areas > Route Keepin` and DFM outline checks.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/drc/drc_rule_parser.cpp; kicad:pcbnew/dialogs/panel_setup_constraints.cpp
- Was: SRV_BRD_014

### Reference images for tracing
- ID: REQ_BRD_022
- Statement: ticad shall place a scaled and positioned bitmap reference image that is excluded from outputs, for tracing mechanical outlines.
- Detail: KiCad `InteractiveDrawing.placeReferenceImage`. Altium/Cadence: no equivalent found in public docs.
- Found in: KiCad yes; Altium unknown; OrCAD X unknown; Allegro X unknown
- Priority: could
- Sources: kicad:pcbnew/tools/pcb_actions.cpp
- Was: SRV_BRD_015

## Rigid-flex

### Board regions with own layer stacks
- ID: REQ_BRD_023
- Statement: ticad shall let the user divide the board into named regions and assign each region its own layer stack of rigid or flex type.
- Detail: Altium Rigid-Flex: substacks in Layer Stack Manager (`Is Flex`), `Design » Define Split Line` in Board Planning Mode; Advanced Rigid-Flex mode (regions defined by adjacent edges, branches). Allegro/OrCAD X: zones with per-zone cross-sections, dynamic zone-aware placement; Presto chapter "Creating Zones and Bends". KiCad has no rigid-flex support.
- Found in: KiCad no; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: https://www.altium.com/documentation/altium-designer/pcb/rigid-flex-design/standard; https://www.altium.com/documentation/altium-designer/pcb/defining-layer-stack; https://community.cadence.com/cadence_blogs_8/b/pcb/posts/understanding-advanced-flex-and-rigid-flex-design-support-in-allegro-17-2-2016; https://resources.pcb.cadence.com/orcad-x-presto-user-guide/08-creating-zones-and-bends-for-rigid-flex-design-in-orcad-x-presto
- Was: SRV_BRD_016

### Bend lines with angle and radius
- ID: REQ_BRD_024
- Statement: ticad shall define bend lines in flex regions with a bend angle, bend radius and fold sequence.
- Detail: Altium `Design » Define Bending Line` (Bending Angle, Radius, Fold Index) and 3D fold. Allegro Bend Editor defines bend line as centre of the bend zone arc and bend area keepouts. Presto: bends chapter.
- Found in: KiCad no; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: https://www.altium.com/documentation/altium-designer/pcb/rigid-flex-design/standard; https://community.cadence.com/cadence_blogs_8/b/pcb/posts/bend-flex-boards; https://resources.pcb.cadence.com/orcad-x-presto-user-guide/08-creating-zones-and-bends-for-rigid-flex-design-in-orcad-x-presto
- Was: SRV_BRD_017

### Fold and unfold in 3D
- ID: REQ_BRD_025
- Statement: ticad shall fold and unfold the board in the 3D view according to its bend lines.
- Detail: Altium `Design » Define Bending Line` (Bending Angle, Radius, Fold Index) and 3D fold. Allegro Bend Editor defines bend line as centre of the bend zone arc and bend area keepouts. Presto: bends chapter.
- Found in: KiCad no; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: https://www.altium.com/documentation/altium-designer/pcb/rigid-flex-design/standard; https://community.cadence.com/cadence_blogs_8/b/pcb/posts/bend-flex-boards; https://resources.pcb.cadence.com/orcad-x-presto-user-guide/08-creating-zones-and-bends-for-rigid-flex-design-in-orcad-x-presto
- Was: SRV_BRD_017

### Flex-specific layer types
- ID: REQ_BRD_026
- Statement: ticad shall provide flex-specific layer types (coverlay, stiffener, adhesive, bend area and pressure-sensitive adhesive) per region and write them to fabrication outputs.
- Detail: Altium Solder Mask/Coverlay layer type and coverlay on flex regions. Allegro: coverlay, stiffener and bend area classes with inter-layer checks (coverlay-to-pad, stiffener-to-bend).
- Found in: KiCad no; Altium yes; OrCAD X unknown; Allegro X yes
- Priority: should
- Sources: https://www.altium.com/documentation/altium-designer/pcb/defining-layer-stack; https://community.cadence.com/cadence_blogs_8/b/pcb/posts/understanding-advanced-flex-and-rigid-flex-design-support-in-allegro-17-2-2016
- Was: SRV_BRD_018

### Rigid-flex inter-layer and bend-area checks
- ID: REQ_BRD_027
- Statement: ticad shall check that no via or component lies in a bend area, coverlay-to-pad and stiffener-to-bend clearances, and track direction across bends.
- Detail: Allegro in-design inter-layer checks (bend area to via/component, stiffener to bend area, coverlay to pad). Altium has rigid-flex region checks in 3D and DRC for components in bend areas via rules.
- Found in: KiCad no; Altium partial; OrCAD X unknown; Allegro X yes
- Priority: could
- Sources: https://iconnect007.com/article/97787/cadence-paper-automating-interlayer-indesign-checks-in-rigidflex-pcbs/97790/pcb?page=1; https://community.cadence.com/cadence_blogs_8/b/pcb/posts/understanding-advanced-flex-and-rigid-flex-design-support-in-allegro-17-2-2016
- Was: SRV_BRD_019

### Zone-aware placement in rigid-flex
- ID: REQ_BRD_028
- Statement: ticad shall map a component moved between rigid and flex regions to the outer layer of the destination region.
- Detail: Allegro "dynamic zone-aware placement" moves parts to the database layer that is the flex outer layer; zone adherence check for placement.
- Found in: KiCad no; Altium partial; OrCAD X unknown; Allegro X yes
- Priority: could
- Sources: https://community.cadence.com/cadence_blogs_8/b/pcb/posts/understanding-advanced-flex-and-rigid-flex-design-support-in-allegro-17-2-2016; https://community.cadence.com/cadence_technology_forums/pcb-design/f/allegro-x-pcb-editor/58662/how-to-enable-the-zone-adherence-checks-for-component-placement
- Was: SRV_BRD_020

## Layer stack

### Copper layer count
- ID: REQ_BRD_029
- Statement: ticad shall allow a board to have from 1 to 32 copper layers.
- Detail: KiCad stackup panel: 1-32 copper layers; layer types `LT_SIGNAL/POWER/MIXED/JUMPER`. Altium: up to 128 signal and 16 plane layers; types Signal, Internal Plane. Allegro cross-section: Conductor/Plane.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/board.h; kicad:pcbnew/board_stackup_manager/panel_board_stackup.cpp; https://www.altium.com/documentation/altium-designer/pcb/defining-layer-stack
- Was: SRV_BRD_021

### Copper layer types
- ID: REQ_BRD_030
- Statement: ticad shall let the user set each copper layer to signal, plane, mixed or jumper type.
- Detail: KiCad stackup panel: 1-32 copper layers; layer types `LT_SIGNAL/POWER/MIXED/JUMPER`. Altium: up to 128 signal and 16 plane layers; types Signal, Internal Plane. Allegro cross-section: Conductor/Plane.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/board.h; kicad:pcbnew/board_stackup_manager/panel_board_stackup.cpp; https://www.altium.com/documentation/altium-designer/pcb/defining-layer-stack
- Was: SRV_BRD_021

### User layer naming
- ID: REQ_BRD_031
- Statement: ticad shall let the user name every layer and show the name in the user interface and in outputs.
- Detail: KiCad Board Setup `Board Editor Layers` panel (rename copper and user layers). Altium Layer Name. Allegro subclass names.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/dialogs/panel_setup_layers.cpp; https://www.altium.com/documentation/altium-designer/pcb/defining-layer-stack
- Was: SRV_BRD_022

### Dielectric and non-copper layers
- ID: REQ_BRD_032
- Statement: ticad shall model dielectric, solder mask, silkscreen, paste and surface finish layers in the layer stack, each with thickness, material, colour, dielectric constant and loss tangent.
- Detail: KiCad stackup columns Layer, Type, Material, Thickness, Color, Epsilon R, Loss Tan; add/remove dielectric sublayers. Altium: Dk, Df, frequency, resin, Tg, roughness model. Allegro Cross-section Editor columns.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/board_stackup_manager/panel_board_stackup_base.cpp; https://www.altium.com/documentation/altium-designer/pcb/defining-layer-stack; https://community.cadence.com/cadence_blogs_8/b/pcb/posts/why-move-up-to-allegro-17-2-2016-so-how-does-your-design-stack-up-reason-5-of-10
- Was: SRV_BRD_023

### Materials library
- ID: REQ_BRD_033
- Statement: ticad shall provide a user-editable materials library of dielectrics, copper weights and solder masks with frequency-dependent properties for selection into the layer stack.
- Detail: KiCad `Dielectric list manager` with predefined materials (FR4, PTFE, polyimide, etc.). Altium `Tools » Material Library` with manufacturer data. Allegro Material Editor (`material.cmx`, replaces materials.dat), shared with Sigrity.
- Found in: KiCad partial; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: kicad:pcbnew/board_stackup_manager/dialog_dielectric_list_manager.cpp; kicad:pcbnew/board_stackup_manager/stackup_predefined_prms.cpp; https://www.altium.com/documentation/altium-designer/pcb/defining-layer-stack; https://community.cadence.com/cadence_blogs_8/b/pcb/posts/single-material-file
- Was: SRV_BRD_024

### Board thickness calculation
- ID: REQ_BRD_034
- Statement: ticad shall calculate the total board thickness from the layer stack.
- Detail: KiCad "Board thickness from stackup" and `Adjust Dielectric Thickness`. Altium shows total thickness and `.Total_Thickness` special string. Allegro cross-section totals.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/board_stackup_manager/panel_board_stackup.cpp; https://www.altium.com/documentation/altium-designer/pcb/defining-layer-stack
- Was: SRV_BRD_025

### Dielectric thickness adjustment
- ID: REQ_BRD_035
- Statement: ticad shall adjust dielectric thicknesses so that the total board thickness meets a user-entered target.
- Detail: KiCad "Board thickness from stackup" and `Adjust Dielectric Thickness`. Altium shows total thickness and `.Total_Thickness` special string. Allegro cross-section totals.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/board_stackup_manager/panel_board_stackup.cpp; https://www.altium.com/documentation/altium-designer/pcb/defining-layer-stack
- Was: SRV_BRD_025

### Layer stack symmetry check
- ID: REQ_BRD_036
- Statement: ticad shall check that the layer stack is symmetric about its centre.
- Detail: Altium `Stack Symmetry` option with mirror. KiCad and Cadence: not found.
- Found in: KiCad no; Altium yes; OrCAD X unknown; Allegro X unknown
- Priority: could
- Sources: https://www.altium.com/documentation/altium-designer/pcb/defining-layer-stack
- Was: SRV_BRD_026

### Symmetric layer stack editing
- ID: REQ_BRD_037
- Statement: ticad shall mirror a layer stack edit to the symmetric layer when the user enables symmetry.
- Detail: Altium `Stack Symmetry` option with mirror. KiCad and Cadence: not found.
- Found in: KiCad no; Altium yes; OrCAD X unknown; Allegro X unknown
- Priority: could
- Sources: https://www.altium.com/documentation/altium-designer/pcb/defining-layer-stack
- Was: SRV_BRD_026

### Impedance profiles
- ID: REQ_BRD_038
- Statement: ticad shall let the user define named impedance profiles (single-ended, differential, microstrip, stripline and coplanar) per layer with reference layers.
- Detail: Altium Impedance tab (Top Ref/Bottom Ref, Etch, Trace Gap), profiles selectable in width rules. Allegro cross-section editor has a 2D field solver and impedance columns. KiCad has an "Impedance controlled" flag and a standalone calculator only; KiCad 10 adds tuning profiles in Board Setup but not stackup-coupled impedance solving.
- Found in: KiCad partial; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: kicad:pcbnew/board_stackup_manager/panel_board_stackup_base.cpp; kicad:pcbnew/dialogs/panel_setup_tuning_profiles.cpp; https://www.altium.com/documentation/altium-designer/pcb/defining-layer-stack; https://community.cadence.com/cadence_blogs_8/b/pcb/posts/why-move-up-to-allegro-17-2-2016-so-how-does-your-design-stack-up-reason-5-of-10
- Was: SRV_BRD_027

### Impedance-driven track geometry
- ID: REQ_BRD_039
- Statement: ticad shall calculate the track width and gap that give the target impedance of an impedance profile.
- Detail: Altium Impedance tab (Top Ref/Bottom Ref, Etch, Trace Gap), profiles selectable in width rules. Allegro cross-section editor has a 2D field solver and impedance columns. KiCad has an "Impedance controlled" flag and a standalone calculator only; KiCad 10 adds tuning profiles in Board Setup but not stackup-coupled impedance solving.
- Found in: KiCad partial; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: kicad:pcbnew/board_stackup_manager/panel_board_stackup_base.cpp; kicad:pcbnew/dialogs/panel_setup_tuning_profiles.cpp; https://www.altium.com/documentation/altium-designer/pcb/defining-layer-stack; https://community.cadence.com/cadence_blogs_8/b/pcb/posts/why-move-up-to-allegro-17-2-2016-so-how-does-your-design-stack-up-reason-5-of-10
- Was: SRV_BRD_027

### Via span definition
- ID: REQ_BRD_040
- Statement: ticad shall let the user define the permitted via layer spans, including through, blind, buried, micro and stacked or staggered micro spans.
- Detail: Altium `Via Types` tab (Thru/Blind/Buried, µVia, mirror). KiCad supports through, blind/buried and microvia via types with any start/end layer (no span table). Allegro defines via spans through padstacks and `Setup > B/B Via Definitions`.
- Found in: KiCad partial; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/pcb_track.h; https://www.altium.com/documentation/altium-designer/pcb/defining-layer-stack
- Was: SRV_BRD_028

### Via placement restricted to spans
- ID: REQ_BRD_041
- Statement: ticad shall restrict via placement to the permitted via spans.
- Detail: Altium `Via Types` tab (Thru/Blind/Buried, µVia, mirror). KiCad supports through, blind/buried and microvia via types with any start/end layer (no span table). Allegro defines via spans through padstacks and `Setup > B/B Via Definitions`.
- Found in: KiCad partial; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/pcb_track.h; https://www.altium.com/documentation/altium-designer/pcb/defining-layer-stack
- Was: SRV_BRD_028

### Counterbore and countersink holes
- ID: REQ_BRD_044
- Statement: ticad shall define counterbored and countersunk holes with diameter, depth and angle.
- Detail: KiCad 10 `PAD_DRILL_POST_MACHINING_MODE` (counterbore/countersink). Altium pad countersink/counterbore properties. Allegro: unknown.
- Found in: KiCad yes; Altium yes; OrCAD X unknown; Allegro X unknown
- Priority: could
- Sources: kicad:pcbnew/padstack.h
- Was: SRV_BRD_030

### Counterbore and countersink outputs
- ID: REQ_BRD_045
- Statement: ticad shall include counterbored and countersunk holes in drill outputs and the 3D view.
- Detail: KiCad 10 `PAD_DRILL_POST_MACHINING_MODE` (counterbore/countersink). Altium pad countersink/counterbore properties. Allegro: unknown.
- Found in: KiCad yes; Altium yes; OrCAD X unknown; Allegro X unknown
- Priority: could
- Sources: kicad:pcbnew/padstack.h
- Was: SRV_BRD_030

### Embedded components in cavities
- ID: REQ_BRD_046
- Statement: ticad shall place a component on an internal layer within a cavity of user-defined height and up or down orientation per layer.
- Detail: Altium: cavity regions in footprint (Kind=Cavity, Cavity Height), layer Orientation in LSM, managed stacks. Allegro embedded component support (Miniaturization option) with DRC. KiCad: not supported.
- Found in: KiCad no; Altium yes; OrCAD X unknown; Allegro X yes
- Priority: could
- Sources: https://www.altium.com/documentation/altium-designer/pcb/embedded-components; https://community.cadence.com/cadence_blogs_8/b/pcb/posts/whats-new-in-allegro-x-pcb-editor-in-release-231
- Was: SRV_BRD_031

### Cavity fabrication data
- ID: REQ_BRD_047
- Statement: ticad shall write cavity geometry and height to fabrication outputs.
- Detail: Altium: cavity regions in footprint (Kind=Cavity, Cavity Height), layer Orientation in LSM, managed stacks. Allegro embedded component support (Miniaturization option) with DRC. KiCad: not supported.
- Found in: KiCad no; Altium yes; OrCAD X unknown; Allegro X yes
- Priority: could
- Sources: https://www.altium.com/documentation/altium-designer/pcb/embedded-components; https://community.cadence.com/cadence_blogs_8/b/pcb/posts/whats-new-in-allegro-x-pcb-editor-in-release-231
- Was: SRV_BRD_031

### Copper weight and plating parameters
- ID: REQ_BRD_048
- Statement: ticad shall record per-layer copper weight, surface roughness model and via plating thickness in the layer stack.
- Detail: Altium: Weight, Surface Roughness (model type, factor), Copper Resistance, Via Plating Thickness. Allegro: conductivity, roughness in cross-section. KiCad: thickness only.
- Found in: KiCad partial; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: https://www.altium.com/documentation/altium-designer/pcb/defining-layer-stack; kicad:pcbnew/board_stackup_manager/board_stackup.h
- Was: SRV_BRD_032

### Layer stack templates
- ID: REQ_BRD_049
- Statement: ticad shall save and load a layer stack as a template file.
- Detail: Altium Presets, Stackup Templates, Load/Save `.stackup`, Export CSV, Simbeor export. KiCad `Export to Clipboard`, stackup in IPC-2581/ODB++ and Gerber job file. Allegro cross-section import/export (XML) and IPC-2581.
- Found in: KiCad partial; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: kicad:pcbnew/board_stackup_manager/panel_board_stackup.cpp; https://www.altium.com/documentation/altium-designer/pcb/defining-layer-stack
- Was: SRV_BRD_033

### Layer stack table export
- ID: REQ_BRD_050
- Statement: ticad shall export the layer stack as a table in CSV format or to the clipboard.
- Detail: Altium Presets, Stackup Templates, Load/Save `.stackup`, Export CSV, Simbeor export. KiCad `Export to Clipboard`, stackup in IPC-2581/ODB++ and Gerber job file. Allegro cross-section import/export (XML) and IPC-2581.
- Found in: KiCad partial; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: kicad:pcbnew/board_stackup_manager/panel_board_stackup.cpp; https://www.altium.com/documentation/altium-designer/pcb/defining-layer-stack
- Was: SRV_BRD_033

### Layer stack table on the board
- ID: REQ_BRD_052
- Statement: ticad shall place a layer stack table on the board that updates when the layer stack changes.
- Detail: KiCad `InteractiveDrawing.placeStackup`, `placeCharacteristics`. Altium Layer Stack Table object and Drill Table. Allegro cross-section chart (`Manufacture > Cross Section Chart`).
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: kicad:pcbnew/tools/pcb_actions.cpp; https://www.altium.com/documentation/altium-designer/pcb/defining-layer-stack; https://community.cadence.com/cadence_technology_forums/pcb-design/f/allegro-x-pcb-editor/51537/cross-section-chart-and-table
- Was: SRV_BRD_034

### Board characteristics table
- ID: REQ_BRD_053
- Statement: ticad shall place a board characteristics table on the board that updates when the board changes.
- Detail: KiCad `InteractiveDrawing.placeStackup`, `placeCharacteristics`. Altium Layer Stack Table object and Drill Table. Allegro cross-section chart (`Manufacture > Cross Section Chart`).
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: kicad:pcbnew/tools/pcb_actions.cpp; https://www.altium.com/documentation/altium-designer/pcb/defining-layer-stack; https://community.cadence.com/cadence_technology_forums/pcb-design/f/allegro-x-pcb-editor/51537/cross-section-chart-and-table
- Was: SRV_BRD_034

### Layer stack cross-section preview
- ID: REQ_BRD_054
- Statement: ticad shall show a 2D and a 3D cross-section preview of the layer stack, including via spans.
- Detail: Altium Layerstack Visualizer (2D/3D). Allegro cross-section preview. KiCad: tabular only.
- Found in: KiCad no; Altium yes; OrCAD X unknown; Allegro X partial
- Priority: could
- Sources: https://www.altium.com/documentation/altium-designer/pcb/defining-layer-stack
- Was: SRV_BRD_035

### User-defined mechanical layers
- ID: REQ_BRD_055
- Statement: ticad shall provide an extensible set of named mechanical and user layers, each with a user-assigned function.
- Detail: KiCad adds user-defined layers (User 1 to User n) with front, back or auxiliary type and keeps front and back layer pairs. Altium has unlimited mechanical layers with layer types and layer pairs. Allegro uses classes and subclasses.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/dialogs/panel_setup_layers.cpp; https://www.altium.com/documentation/altium-designer/pcb/defining-layer-stack
- Was: SRV_BRD_036

### Front and back layer pairing
- ID: REQ_BRD_056
- Statement: ticad shall pair front and back layers and swap the pair when a component is flipped.
- Detail: KiCad adds user-defined layers (User 1 to User n) with front, back or auxiliary type and keeps front and back layer pairs. Altium has unlimited mechanical layers with layer types and layer pairs. Allegro uses classes and subclasses.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/dialogs/panel_setup_layers.cpp; https://www.altium.com/documentation/altium-designer/pcb/defining-layer-stack
- Was: SRV_BRD_036

### Move layer content
- ID: REQ_BRD_057
- Statement: ticad shall move all content from one layer to another layer in one operation.
- Detail: KiCad `GlobalEdit.swapLayers` (Swap Layers dialog). Altium layer move in LSM retains objects. Allegro `Edit > Change` by subclass / `Tools > Layer Swap`.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: kicad:pcbnew/dialogs/dialog_swap_layers.cpp; kicad:pcbnew/tools/pcb_actions.cpp
- Was: SRV_BRD_037, SRV_RTE_073

### Swap layer content
- ID: REQ_BRD_058
- Statement: ticad shall swap all content between two layers in one operation.
- Detail: KiCad `GlobalEdit.swapLayers` (Swap Layers dialog). Altium layer move in LSM retains objects. Allegro `Edit > Change` by subclass / `Tools > Layer Swap`.
- Found in: KiCad yes; Altium partial; OrCAD X unknown; Allegro X partial
- Priority: should
- Sources: kicad:pcbnew/dialogs/dialog_swap_layers.cpp
- Was: SRV_BRD_037

### Single-layer board outputs
- ID: REQ_BRD_059
- Statement: ticad shall generate correct solder mask and silkscreen outputs for a board with one copper layer.
- Detail: KiCad 1-layer option (9+). Altium single-layer stack by removing top or bottom. Allegro supports single-layer boards.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: kicad:pcbnew/board_stackup_manager/panel_board_stackup_base.cpp; https://www.altium.com/documentation/altium-designer/pcb/defining-layer-stack
- Was: SRV_BRD_038

## Board and design setup

### Central board setup dialog
- ID: REQ_BRD_060
- Statement: ticad shall provide a single board setup dialog for the layer stack, layers, text and graphics defaults, design rules, net classes, mask and paste settings, predefined sizes and formatting.
- Detail: KiCad `EditorControl.boardSetup` (Board Setup with panels: Layers, Stackup, Board Finish, Mask & Paste, Text & Graphics, Dimensions, Zones, Constraints, Pre-defined Sizes, Teardrops, Tuning, Net Classes, Custom Rules, Violation Severity). Altium Board Options + Properties panel + LSM + Rules editor. Allegro `Setup > Design Parameters` plus Constraint Manager and Cross-section.
- Found in: KiCad yes; Altium partial; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/dialogs/dialog_board_setup.cpp; https://www.altium.com/documentation/altium-designer/pcb/grids-guides
- Was: SRV_BRD_039

### Drawing sheet size
- ID: REQ_BRD_061
- Statement: ticad shall let the user set the drawing sheet size and extents of the board.
- Detail: KiCad page settings and units toggle. Altium Properties panel (units, sheet). Allegro `Setup > Design Parameters > Design` (user units, accuracy, extents).
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/dialogs/dialog_board_setup.cpp
- Was: SRV_BRD_040

### Display units and precision
- ID: REQ_BRD_062
- Statement: ticad shall display coordinates in millimetres, mils or inches at a user-set precision, switchable at any time without changing stored geometry.
- Detail: KiCad page settings and units toggle. Altium Properties panel (units, sheet). Allegro `Setup > Design Parameters > Design` (user units, accuracy, extents).
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/dialogs/dialog_board_setup.cpp
- Was: SRV_BRD_040

### Fixed absolute origin
- ID: REQ_BRD_063
- Statement: ticad shall keep a fixed absolute origin that the user cannot move.
- Detail: KiCad `common.Control.gridSetOrigin/gridResetOrigin`, `EditorControl.drillSetOrigin/drillResetOrigin`, local origin (space bar). Altium `Edit » Origin » Set`. Allegro `Setup > Change Drawing Origin`, datums.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:common/tool/actions.cpp; kicad:pcbnew/tools/pcb_actions.cpp; kicad:pcbnew/dialogs/panel_pcbnew_display_origin.cpp
- Was: SRV_BRD_041

### Local relative origin
- ID: REQ_BRD_065
- Statement: ticad shall let the user set a local origin from which coordinates are shown relative.
- Detail: KiCad `common.Control.gridSetOrigin/gridResetOrigin`, `EditorControl.drillSetOrigin/drillResetOrigin`, local origin (space bar). Altium `Edit » Origin » Set`. Allegro `Setup > Change Drawing Origin`, datums.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:common/tool/actions.cpp; kicad:pcbnew/tools/pcb_actions.cpp; kicad:pcbnew/dialogs/panel_pcbnew_display_origin.cpp
- Was: SRV_BRD_041

### Drill and placement origin setting
- ID: REQ_BRD_066
- Statement: ticad shall let the user set a drill and placement origin used by outputs.
- Detail: KiCad `common.Control.gridSetOrigin/gridResetOrigin`, `EditorControl.drillSetOrigin/drillResetOrigin`, local origin (space bar). Altium `Edit » Origin » Set`. Allegro `Setup > Change Drawing Origin`, datums.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:common/tool/actions.cpp; kicad:pcbnew/tools/pcb_actions.cpp; kicad:pcbnew/dialogs/panel_pcbnew_display_origin.cpp
- Was: SRV_BRD_041

### Grid presets
- ID: REQ_BRD_067
- Statement: ticad shall store user-defined grid presets and switch between them with a single shortcut.
- Detail: KiCad grid list, fast grid 1/2, grid overrides for connected items, wires, vias, text, graphics (`common.Control.gridPreset`, `toggleGridOverrides`). Altium Grid Manager with object-purpose (Comp) grids and priorities, `.PCBGrid` export. Allegro `Setup > Grids` per-layer etch/non-etch grids.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:common/dialogs/panel_grid_settings.cpp; kicad:common/tool/actions.cpp; https://www.altium.com/documentation/altium-designer/pcb/grids-guides
- Was: SRV_BRD_042

### Independent X and Y grid spacing
- ID: REQ_BRD_068
- Statement: ticad shall allow different X and Y spacing in one grid.
- Detail: KiCad grid list, fast grid 1/2, grid overrides for connected items, wires, vias, text, graphics (`common.Control.gridPreset`, `toggleGridOverrides`). Altium Grid Manager with object-purpose (Comp) grids and priorities, `.PCBGrid` export. Allegro `Setup > Grids` per-layer etch/non-etch grids.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:common/dialogs/panel_grid_settings.cpp; kicad:common/tool/actions.cpp; https://www.altium.com/documentation/altium-designer/pcb/grids-guides
- Was: SRV_BRD_042

### Grids per object type
- ID: REQ_BRD_069
- Statement: ticad shall use separate grids for components, routing, vias, text and graphics.
- Detail: KiCad grid list, fast grid 1/2, grid overrides for connected items, wires, vias, text, graphics (`common.Control.gridPreset`, `toggleGridOverrides`). Altium Grid Manager with object-purpose (Comp) grids and priorities, `.PCBGrid` export. Allegro `Setup > Grids` per-layer etch/non-etch grids.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:common/dialogs/panel_grid_settings.cpp; kicad:common/tool/actions.cpp; https://www.altium.com/documentation/altium-designer/pcb/grids-guides
- Was: SRV_BRD_042

### Local Cartesian grids
- ID: REQ_BRD_070
- Statement: ticad shall provide a local Cartesian grid, with user-set rotation, over a user-defined region.
- Detail: Altium Grid Manager: local Cartesian and Polar Grid Editor (origin, angular range). Allegro supports angular placement via `Place > Polar`/datum; KiCad has no polar grid (polar coordinates in dialogs only).
- Found in: KiCad partial; Altium yes; OrCAD X unknown; Allegro X partial
- Priority: could
- Sources: https://www.altium.com/documentation/altium-designer/pcb/grids-guides; kicad:pcbnew/dialogs/dialog_position_relative_base.cpp
- Was: SRV_BRD_043

### Polar grids
- ID: REQ_BRD_071
- Statement: ticad shall provide a polar grid with a user-set origin, angular step and radial step.
- Detail: Altium Grid Manager: local Cartesian and Polar Grid Editor (origin, angular range). Allegro supports angular placement via `Place > Polar`/datum; KiCad has no polar grid (polar coordinates in dialogs only).
- Found in: KiCad partial; Altium yes; OrCAD X unknown; Allegro X partial
- Priority: could
- Sources: https://www.altium.com/documentation/altium-designer/pcb/grids-guides; kicad:pcbnew/dialogs/dialog_position_relative_base.cpp
- Was: SRV_BRD_043

### Predefined track and via sizes
- ID: REQ_BRD_072
- Statement: ticad shall store user-defined lists of track widths, via sizes and differential-pair dimensions for selection during routing.
- Detail: KiCad Board Setup `Pre-defined Sizes` (tracks, vias, diff pairs). Altium width/via rules preferred values and favourite widths. Allegro Constraint Manager physical CSets.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/dialogs/panel_setup_tracks_and_vias.cpp
- Was: SRV_BRD_044

### Text and graphics defaults per layer class
- ID: REQ_BRD_073
- Statement: ticad shall let the user define the default line width, text size, text thickness, italic setting and keep-upright setting per layer class.
- Detail: KiCad `Text & Graphics` panel per layer class. Altium Preferences PCB Defaults. Allegro `Setup > Design Parameters > Text` (text blocks).
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/dialogs/panel_setup_text_and_graphics.cpp
- Was: SRV_BRD_045

### Dimension defaults
- ID: REQ_BRD_074
- Statement: ticad shall let the user define default dimension styles: units, precision, prefix, suffix, arrow size, text position and extension line offsets.
- Detail: KiCad `Dimensions` setup panel. Altium dimension defaults in Preferences. Allegro Dimension Environment parameters.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: kicad:pcbnew/dialogs/panel_setup_dimensions.cpp
- Was: SRV_BRD_046

### Solder mask global settings
- ID: REQ_BRD_075
- Statement: ticad shall let the user set the board-level solder mask expansion, minimum mask web and mask-to-copper clearance.
- Detail: KiCad `Mask & Paste` panel (expansion, min web width, mask-to-copper clearance, bridged apertures, tent vias front/back, paste clearance/relative). Altium Solder Mask Expansion and Paste Mask Expansion rules, tenting. Allegro padstack mask/paste definitions and DFM rules.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/dialogs/panel_setup_mask_and_paste.cpp
- Was: SRV_BRD_047

### Paste global settings
- ID: REQ_BRD_076
- Statement: ticad shall let the user set the board-level paste clearance as an absolute and as a relative value.
- Detail: KiCad `Mask & Paste` panel (expansion, min web width, mask-to-copper clearance, bridged apertures, tent vias front/back, paste clearance/relative). Altium Solder Mask Expansion and Paste Mask Expansion rules, tenting. Allegro padstack mask/paste definitions and DFM rules.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/dialogs/panel_setup_mask_and_paste.cpp
- Was: SRV_BRD_047

### Via tenting
- ID: REQ_BRD_077
- Statement: ticad shall let the user set via tenting separately for the front and the back of the board.
- Detail: KiCad `Mask & Paste` panel (expansion, min web width, mask-to-copper clearance, bridged apertures, tent vias front/back, paste clearance/relative). Altium Solder Mask Expansion and Paste Mask Expansion rules, tenting. Allegro padstack mask/paste definitions and DFM rules.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/dialogs/panel_setup_mask_and_paste.cpp
- Was: SRV_BRD_047

### Per-footprint and per-pad mask overrides
- ID: REQ_BRD_078
- Statement: ticad shall let the user override the board-level solder mask and paste settings per footprint and per pad.
- Detail: KiCad `Mask & Paste` panel (expansion, min web width, mask-to-copper clearance, bridged apertures, tent vias front/back, paste clearance/relative). Altium Solder Mask Expansion and Paste Mask Expansion rules, tenting. Allegro padstack mask/paste definitions and DFM rules.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/dialogs/panel_setup_mask_and_paste.cpp
- Was: SRV_BRD_047

### Zone defaults
- ID: REQ_BRD_079
- Statement: ticad shall apply user-defined default zone properties (clearance, minimum width, thermal relief, fill mode and hatch) to each new zone.
- Detail: KiCad `Zones` setup panel and hatch offset panel. Altium Polygon defaults and Plane rules. Allegro `Shape > Global Dynamic Params`.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: kicad:pcbnew/dialogs/panel_setup_zones.cpp; kicad:pcbnew/dialogs/panel_setup_zone_hatch_offsets.cpp
- Was: SRV_BRD_048

### Board text variables
- ID: REQ_BRD_080
- Statement: ticad shall substitute board-level text variables (title, revision, date, board thickness and layer name) in text placed on the board.
- Detail: KiCad text variables (project) and `${LAYER}` etc. Altium special strings (`.Total_Thickness`, `.Layer_Name`). Allegro uses text parameters and drawing title blocks.
- Found in: KiCad yes; Altium yes; OrCAD X partial; Allegro X partial
- Priority: should
- Sources: kicad:pcbnew/dialogs/panel_setup_formatting.cpp; https://www.altium.com/documentation/altium-designer/pcb/defining-layer-stack
- Was: SRV_BRD_049

### Import settings from another board
- ID: REQ_BRD_081
- Statement: ticad shall import user-selected setup categories (layers, layer stack, design rules, net classes and text and graphics defaults) from another board file.
- Detail: KiCad `Import Settings from Another Board` dialog. Altium imports rules and stackup separately. Allegro `File > Import > Techfile` and `Tools > Technology File`.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: kicad:pcbnew/dialogs/dialog_import_settings.cpp
- Was: SRV_BRD_050, SRV_LIB_124

### Board templates
- ID: REQ_BRD_082
- Statement: ticad shall create a new board from a template holding a board outline, layer stack, layers, design rules, title block and mechanical features.
- Detail: KiCad project templates. Altium Board templates/Workspace templates. Allegro `.brd` seed files and technology files.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: https://docs.kicad.org/; https://www.altium.com/documentation/altium-designer/pcb/defining-layer-stack
- Was: SRV_BRD_051

### Rotation increment
- ID: REQ_BRD_083
- Statement: ticad shall let the user set the default rotation increment for placement and graphics.
- Detail: KiCad rotation angle setting and `EditorControl.angleSnapModeChanged`. Altium Rotation Step in Preferences. Allegro `Setup > Design Parameters > Mirror/Rotation`.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/tools/pcb_actions.cpp
- Was: SRV_BRD_052

### Angle snapping mode
- ID: REQ_BRD_084
- Statement: ticad shall let the user set the angle snapping mode for placement and graphics.
- Detail: KiCad rotation angle setting and `EditorControl.angleSnapModeChanged`. Altium Rotation Step in Preferences. Allegro `Setup > Design Parameters > Mirror/Rotation`.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/tools/pcb_actions.cpp
- Was: SRV_BRD_052

## Interactive component placement

### Place footprint from library
- ID: REQ_BRD_085
- Statement: ticad shall attach a footprint chosen from the library to the cursor for interactive positioning.
- Detail: KiCad has a footprint chooser, a place-footprint action and a find-and-move action that finds an item by reference. Altium drags from the Components panel or moves a component chosen by designator to the cursor. Allegro places manually from a placement list by reference designator, part or symbol, and OrCAD X places from engineering change orders.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/tools/pcb_actions.cpp; https://www.altium.com/documentation/altium-designer/pcb/placing-components/advanced-tools; https://www.ema-eda.com/how-to-page/how-to-quick-place-components-on-the-pcb-with-orcad-x/
- Was: SRV_BRD_053

### Place from unplaced component list
- ID: REQ_BRD_086
- Statement: ticad shall attach a component chosen from the list of unplaced components or pending netlist changes to the cursor for interactive positioning.
- Detail: KiCad has a footprint chooser, a place-footprint action and a find-and-move action that finds an item by reference. Altium drags from the Components panel or moves a component chosen by designator to the cursor. Allegro places manually from a placement list by reference designator, part or symbol, and OrCAD X places from engineering change orders.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/tools/pcb_actions.cpp; https://www.altium.com/documentation/altium-designer/pcb/placing-components/advanced-tools; https://www.ema-eda.com/how-to-page/how-to-quick-place-components-on-the-pcb-with-orcad-x/
- Was: SRV_BRD_053

### Find and move by reference designator
- ID: REQ_BRD_087
- Statement: ticad shall find a component by reference designator and move it to the cursor.
- Detail: KiCad has a footprint chooser, a place-footprint action and a find-and-move action that finds an item by reference. Altium drags from the Components panel or moves a component chosen by designator to the cursor. Allegro places manually from a placement list by reference designator, part or symbol, and OrCAD X places from engineering change orders.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/tools/pcb_actions.cpp; https://www.altium.com/documentation/altium-designer/pcb/placing-components/advanced-tools; https://www.ema-eda.com/how-to-page/how-to-quick-place-components-on-the-pcb-with-orcad-x/
- Was: SRV_BRD_053

### Move with reference point
- ID: REQ_BRD_088
- Statement: ticad shall move a selection by dragging with a user-chosen anchor point.
- Detail: KiCad `InteractiveMove.move`, `moveWithReference`, `InteractiveEdit.moveExact`, `PositionRelative.positionRelative` (relative to item, grid or local origin, polar). Altium Properties panel X/Y and `Edit » Move » Move Selection by X, Y`. Allegro `Move` with point options and `ix/iy` command-line coordinates.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/tools/pcb_actions.cpp; kicad:pcbnew/tools/position_relative_tool.cpp; https://www.altium.com/documentation/altium-designer/pcb/placing-components
- Was: SRV_BRD_054

### Exact numeric move
- ID: REQ_BRD_089
- Statement: ticad shall move a selection by an absolute or relative offset entered numerically in Cartesian or polar coordinates.
- Detail: KiCad `InteractiveMove.move`, `moveWithReference`, `InteractiveEdit.moveExact`, `PositionRelative.positionRelative` (relative to item, grid or local origin, polar). Altium Properties panel X/Y and `Edit » Move » Move Selection by X, Y`. Allegro `Move` with point options and `ix/iy` command-line coordinates.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/tools/pcb_actions.cpp; kicad:pcbnew/tools/position_relative_tool.cpp; https://www.altium.com/documentation/altium-designer/pcb/placing-components
- Was: SRV_BRD_054

### Move individually
- ID: REQ_BRD_090
- Statement: ticad shall move each item of a multi-item selection one after another in a single command.
- Detail: KiCad `InteractiveMove.moveIndividually`. Altium Reposition Selected Components (in selection order). Allegro `Place > Manually` sequential placement.
- Found in: KiCad yes; Altium yes; OrCAD X partial; Allegro X yes
- Priority: should
- Sources: kicad:pcbnew/tools/pcb_actions.cpp; https://www.altium.com/documentation/altium-designer/pcb/placing-components/advanced-tools
- Was: SRV_BRD_055

### Rotate by increment
- ID: REQ_BRD_091
- Statement: ticad shall rotate selected components by the configured rotation increment on a single command.
- Detail: KiCad `rotateCw/rotateCcw`, properties dialog angle. Altium Spacebar/Shift+Spacebar and Rotation field; `Tools » Optimize Component Rotation`. Allegro `Edit > Spin`, rotation in Placement mode.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/tools/pcb_actions.cpp; https://www.altium.com/documentation/altium-designer/pcb/placing-components
- Was: SRV_BRD_056

### Rotate by entered angle
- ID: REQ_BRD_092
- Statement: ticad shall rotate selected components by a user-entered angle about the component origin or the selection centre.
- Detail: KiCad `rotateCw/rotateCcw`, properties dialog angle. Altium Spacebar/Shift+Spacebar and Rotation field; `Tools » Optimize Component Rotation`. Allegro `Edit > Spin`, rotation in Placement mode.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/tools/pcb_actions.cpp; https://www.altium.com/documentation/altium-designer/pcb/placing-components
- Was: SRV_BRD_056

### Flip component to opposite side
- ID: REQ_BRD_093
- Statement: ticad shall flip a component to the opposite board side, mirroring its geometry and swapping its paired layers about a user-selected flip axis.
- Detail: KiCad `InteractiveEdit.flip` (left/right or top/bottom flip preference). Altium Layer property / L key while dragging. Allegro `Edit > Mirror` / `Place > Mirror`.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/tools/pcb_actions.cpp; https://www.altium.com/documentation/altium-designer/pcb/placing-components
- Was: SRV_BRD_057

### Swap component positions
- ID: REQ_BRD_094
- Statement: ticad shall swap the positions, orientations and sides of two selected components.
- Detail: KiCad `InteractiveEdit.swap`. Altium `Swap Components`. Allegro `Place > Swap > Components`.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: kicad:pcbnew/tools/pcb_actions.cpp; https://www.altium.com/documentation/altium-designer/pcb/placing-components/advanced-tools
- Was: SRV_BRD_058

### Align components
- ID: REQ_BRD_095
- Statement: ticad shall align selected components on their left, right, top, bottom or centre lines.
- Detail: KiCad `AlignAndDistribute.alignTop/Bottom/Left/Right/CenterX/CenterY`, `distributeHorizontallyCenters/Gaps`, `distributeVerticallyCenters/Gaps`. Altium `Align` submenu (align, distribute, increase/decrease spacing). OrCAD X / Allegro Align Components in Properties panel / Placement Edit (needs 3+ for distribute).
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/tools/align_distribute_tool.cpp; https://resources.pcb.cadence.com/blog/2024-use-the-orcad-x-align-components-feature-for-better-assemblies; https://www.altium.com/documentation/altium-designer/pcb-placement-editing-techniques
- Was: SRV_BRD_059

### Distribute components
- ID: REQ_BRD_096
- Statement: ticad shall distribute three or more selected components horizontally or vertically with equal centre spacing or equal gaps.
- Detail: KiCad `AlignAndDistribute.alignTop/Bottom/Left/Right/CenterX/CenterY`, `distributeHorizontallyCenters/Gaps`, `distributeVerticallyCenters/Gaps`. Altium `Align` submenu (align, distribute, increase/decrease spacing). OrCAD X / Allegro Align Components in Properties panel / Placement Edit (needs 3+ for distribute).
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/tools/align_distribute_tool.cpp; https://resources.pcb.cadence.com/blog/2024-use-the-orcad-x-align-components-feature-for-better-assemblies; https://www.altium.com/documentation/altium-designer/pcb-placement-editing-techniques
- Was: SRV_BRD_059

### Align to anchor item
- ID: REQ_BRD_097
- Statement: ticad shall align a selection to a user-chosen anchor item rather than to the selection extremes.
- Detail: KiCad aligns to the locked item or the item under the cursor. Altium `Align To Grid` and align to selection anchor; Shift-alignment to pads. Allegro alignment to a reference component in Placement Edit mode.
- Found in: KiCad partial; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: kicad:pcbnew/tools/align_distribute_tool.cpp; https://www.altium.com/documentation/altium-designer/pcb/placing-components/advanced-tools; https://resources.pcb.cadence.com/blog/2024-use-the-orcad-x-align-components-feature-for-better-assemblies
- Was: SRV_BRD_060

### Alignment guides during move
- ID: REQ_BRD_098
- Statement: ticad shall show alignment guides to the edges, centres and pad centres of nearby components while the user moves a component, and snap the moved component to them.
- Detail: Altium Smart Component Alignment (Ctrl: component boundaries; Shift: pads). KiCad construction-geometry snapping and snap lines (`construction_manager`) for points/lines of nearby items. Cadence: alignment guides not confirmed.
- Found in: KiCad partial; Altium yes; OrCAD X unknown; Allegro X unknown
- Priority: should
- Sources: kicad:common/tool/construction_manager.cpp; kicad:pcbnew/tools/pcb_grid_helper.cpp; https://www.altium.com/documentation/altium-designer/pcb/placing-components/advanced-tools
- Was: SRV_BRD_061

### Snap to grid
- ID: REQ_BRD_099
- Statement: ticad shall snap the cursor and moved objects to the active grid.
- Detail: KiCad grid helper with magnetic pads/graphics and snap to anchors. Altium Snap Options (Snap to Board Shape, object hotspots) and Smart Component Snap to nearest pad. Allegro `Snap Pick To` (pin, segment vertex, intersection).
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/tools/pcb_grid_helper.cpp; https://www.altium.com/documentation/altium-designer/pcb/placing-components/advanced-tools; https://www.altium.com/documentation/altium-designer/pcb/grids-guides
- Was: SRV_BRD_062

### Snap to object features
- ID: REQ_BRD_100
- Statement: ticad shall snap the cursor to pad centres, component origins, line ends, midpoints, centres and intersections, with each snap type individually switchable.
- Detail: KiCad grid helper with magnetic pads/graphics and snap to anchors. Altium Snap Options (Snap to Board Shape, object hotspots) and Smart Component Snap to nearest pad. Allegro `Snap Pick To` (pin, segment vertex, intersection).
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/tools/pcb_grid_helper.cpp; https://www.altium.com/documentation/altium-designer/pcb/placing-components/advanced-tools; https://www.altium.com/documentation/altium-designer/pcb/grids-guides
- Was: SRV_BRD_062

### Move to grid
- ID: REQ_BRD_101
- Statement: ticad shall snap the origins of all selected components onto the placement grid in one command.
- Detail: Altium `Move Components to Grid` (Tools » Component Placement / Align to Grid). KiCad: no single command (move snaps). Allegro: `Place > Move to grid` not confirmed.
- Found in: KiCad no; Altium yes; OrCAD X unknown; Allegro X unknown
- Priority: could
- Sources: https://www.altium.com/documentation/altium-designer/pcb-placement-editing-techniques
- Was: SRV_BRD_063

### Push placement mode
- ID: REQ_BRD_102
- Statement: ticad shall provide a placement mode in which a moved component pushes neighbouring unlocked components aside to keep component clearance.
- Detail: Altium placement modes cycled with R: Ignore Obstacles, Push Obstacles, Avoid Obstacles (locked parts not pushed). KiCad: no component shove (only courtyard collision display). Cadence: not confirmed.
- Found in: KiCad no; Altium yes; OrCAD X unknown; Allegro X unknown
- Priority: should
- Sources: https://www.altium.com/documentation/altium-designer/pcb/placing-components/advanced-tools
- Was: SRV_BRD_064

### Avoid placement mode
- ID: REQ_BRD_103
- Statement: ticad shall provide a placement mode in which a moved component stops at the nearest position that meets component clearance.
- Detail: Altium placement modes cycled with R: Ignore Obstacles, Push Obstacles, Avoid Obstacles (locked parts not pushed). KiCad: no component shove (only courtyard collision display). Cadence: not confirmed.
- Found in: KiCad no; Altium yes; OrCAD X unknown; Allegro X unknown
- Priority: should
- Sources: https://www.altium.com/documentation/altium-designer/pcb/placing-components/advanced-tools
- Was: SRV_BRD_064

### Stretch tracks when moving a component
- ID: REQ_BRD_104
- Statement: ticad shall keep the tracks of a moved component attached by stretching them when the user selects stretch mode.
- Detail: KiCad drag (`InteractiveRouter.InlineDrag` / drag footprints with tracks). Altium drag with connected tracks option. Presto moves components and dynamically adjusts routed traces; Allegro `Slide` / move with stretch etch option.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: kicad:pcbnew/tools/pcb_actions.cpp; https://community.cadence.com/cadence_technology_forums/orcadx/f/orcad-x-presto-pcb/62979/how-to-move-or-align-components-objects-in-orcad-x-presto
- Was: SRV_BRD_065

### Re-route tracks when moving a component
- ID: REQ_BRD_105
- Statement: ticad shall keep the tracks of a moved component attached by re-routing them when the user selects re-route mode.
- Detail: KiCad drag (`InteractiveRouter.InlineDrag` / drag footprints with tracks). Altium drag with connected tracks option. Presto moves components and dynamically adjusts routed traces; Allegro `Slide` / move with stretch etch option.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: kicad:pcbnew/tools/pcb_actions.cpp; https://community.cadence.com/cadence_technology_forums/orcadx/f/orcad-x-presto-pcb/62979/how-to-move-or-align-components-objects-in-orcad-x-presto
- Was: SRV_BRD_065

### Live ratsnest during move
- ID: REQ_BRD_106
- Statement: ticad shall update the ratsnest live while the user moves a component.
- Detail: KiCad dynamic ratsnest (`Control.updateLocalRatsnest`, hide dynamic ratsnest). Altium Optimal Placement Vector / Component Positioning Guide. Allegro rats display and placement "rats" options.
- Found in: KiCad partial; Altium yes; OrCAD X partial; Allegro X partial
- Priority: should
- Sources: kicad:pcbnew/tools/pcb_actions.cpp; https://www.altium.com/documentation/altium-designer/pcb/placing-components/advanced-tools
- Was: SRV_BRD_066

### Optimal position vector
- ID: REQ_BRD_107
- Statement: ticad shall show the optimal-position vector, pointing at the centroid of the component's connections, while the user moves a component.
- Detail: KiCad dynamic ratsnest (`Control.updateLocalRatsnest`, hide dynamic ratsnest). Altium Optimal Placement Vector / Component Positioning Guide. Allegro rats display and placement "rats" options.
- Found in: KiCad partial; Altium yes; OrCAD X partial; Allegro X partial
- Priority: should
- Sources: kicad:pcbnew/tools/pcb_actions.cpp; https://www.altium.com/documentation/altium-designer/pcb/placing-components/advanced-tools
- Was: SRV_BRD_066

### Lock and unlock items
- ID: REQ_BRD_108
- Statement: ticad shall lock components and other items so that interactive edits do not move them.
- Detail: KiCad `EditorControl.lock/unlock/toggleLock`. Altium Locked property, Primitives/Strings locks. Allegro `Edit > Fix/Unfix` (FIXED property).
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/tools/pcb_actions.cpp; https://www.altium.com/documentation/altium-designer/pcb/placing-components
- Was: SRV_BRD_067

### Lock state display
- ID: REQ_BRD_109
- Statement: ticad shall show the lock state of each item on the canvas.
- Detail: KiCad `EditorControl.lock/unlock/toggleLock`. Altium Locked property, Primitives/Strings locks. Allegro `Edit > Fix/Unfix` (FIXED property).
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/tools/pcb_actions.cpp; https://www.altium.com/documentation/altium-designer/pcb/placing-components
- Was: SRV_BRD_067

### Bulk lock editing
- ID: REQ_BRD_110
- Statement: ticad shall set or clear the lock of all selected items in one command.
- Detail: KiCad `EditorControl.lock/unlock/toggleLock`. Altium Locked property, Primitives/Strings locks. Allegro `Edit > Fix/Unfix` (FIXED property).
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/tools/pcb_actions.cpp; https://www.altium.com/documentation/altium-designer/pcb/placing-components
- Was: SRV_BRD_067

### Duplicate with designator increment
- ID: REQ_BRD_111
- Statement: ticad shall duplicate a selection and increment the reference designators of the copies.
- Detail: KiCad duplicate / duplicate-increment, `copyWithReference`, paste special. Altium `Edit » Paste Special` (Paste Array, keep net name, duplicate designator). Allegro `Edit > Copy`, Presto Paste Special.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/tools/pcb_actions.cpp; https://www.altium.com/documentation/altium-designer/pcb/placing-components; https://community.cadence.com/cadence_technology_forums/orcadx/f/orcad-x-presto-pcb/58546/how-to-create-keepout-shapes-and-define-constraint-regions
- Was: SRV_BRD_068

### Paste keeping net names
- ID: REQ_BRD_112
- Statement: ticad shall paste copied items with their net names kept when the user selects that option.
- Detail: KiCad duplicate / duplicate-increment, `copyWithReference`, paste special. Altium `Edit » Paste Special` (Paste Array, keep net name, duplicate designator). Allegro `Edit > Copy`, Presto Paste Special.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/tools/pcb_actions.cpp; https://www.altium.com/documentation/altium-designer/pcb/placing-components; https://community.cadence.com/cadence_technology_forums/orcadx/f/orcad-x-presto-pcb/58546/how-to-create-keepout-shapes-and-define-constraint-regions
- Was: SRV_BRD_068

### Paste at original location
- ID: REQ_BRD_113
- Statement: ticad shall paste copied items at their original location when the user selects that option.
- Detail: KiCad duplicate / duplicate-increment, `copyWithReference`, paste special. Altium `Edit » Paste Special` (Paste Array, keep net name, duplicate designator). Allegro `Edit > Copy`, Presto Paste Special.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/tools/pcb_actions.cpp; https://www.altium.com/documentation/altium-designer/pcb/placing-components; https://community.cadence.com/cadence_technology_forums/orcadx/f/orcad-x-presto-pcb/58546/how-to-create-keepout-shapes-and-define-constraint-regions
- Was: SRV_BRD_068

### Component text positioning
- ID: REQ_BRD_114
- Statement: ticad shall move, rotate and resize the reference and value texts of a component independently of the component.
- Detail: KiCad footprint text editing and "Update/reset text positions" in exchange footprints. Altium designator/comment handles, Hide/Show Designator, `Component Text Autoposition`. Allegro refdes text on silk and assembly subclasses.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/dialogs/dialog_exchange_footprints_base.cpp; https://www.altium.com/documentation/altium-designer/pcb/placing-components
- Was: SRV_BRD_069

### Component text visibility
- ID: REQ_BRD_115
- Statement: ticad shall hide and show the reference and value texts of a component independently of the component.
- Detail: KiCad footprint text editing and "Update/reset text positions" in exchange footprints. Altium designator/comment handles, Hide/Show Designator, `Component Text Autoposition`. Allegro refdes text on silk and assembly subclasses.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/dialogs/dialog_exchange_footprints_base.cpp; https://www.altium.com/documentation/altium-designer/pcb/placing-components
- Was: SRV_BRD_069

### Reset component text to library
- ID: REQ_BRD_116
- Statement: ticad shall reset the reference and value texts of a component to their library positions.
- Detail: KiCad footprint text editing and "Update/reset text positions" in exchange footprints. Altium designator/comment handles, Hide/Show Designator, `Component Text Autoposition`. Allegro refdes text on silk and assembly subclasses.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/dialogs/dialog_exchange_footprints_base.cpp; https://www.altium.com/documentation/altium-designer/pcb/placing-components
- Was: SRV_BRD_069

### Assembly designator layer
- ID: REQ_BRD_117
- Statement: ticad shall maintain reference designator text on assembly layers separately from silkscreen, placed at the component centre.
- Detail: KiCad `${REFERENCE}` on F.Fab/B.Fab. Altium `Tools » Add Designators for Assembly Drawing`. Allegro RefDes/Assembly_Top subclasses.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: https://www.altium.com/documentation/altium-designer/pcb/placing-components
- Was: SRV_BRD_070

### Selection filters
- ID: REQ_BRD_119
- Statement: ticad shall filter selections by object type, side, locked state and layer.
- Detail: KiCad selection filter panel (`InteractiveSelection.FilterSelection`). Altium Selection Filter. Allegro Find filter / Placement Edit application mode.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/tools/pcb_selection_tool.cpp
- Was: SRV_BRD_072

### Placement editing mode
- ID: REQ_BRD_120
- Statement: ticad shall provide an editing mode in which a single click selects and drags components, the context menu shows placement commands and tracks are ignored.
- Detail: Allegro/OrCAD X `Placement Edit` application mode. Altium/KiCad achieve this with selection filters.
- Found in: KiCad partial; Altium partial; OrCAD X yes; Allegro X yes
- Priority: could
- Sources: https://community.cadence.com/cadence_blogs_8/b/pcb/posts/place-replicate-to-increase-ip-reuse-and-decrease-design-time
- Was: SRV_BRD_073

### Explode component to primitives
- ID: REQ_BRD_121
- Statement: ticad shall convert a placed component into free primitives.
- Detail: Altium `Explode Component to Free Primitives`, `Add Selected Primitives to Component`. KiCad: edit footprint in place and save to board (`ModuleEditor.loadFootprintFromBoard/saveFootprintToBoard`). Allegro: `Refresh Symbol`/symbol edit.
- Found in: KiCad partial; Altium yes; OrCAD X unknown; Allegro X partial
- Priority: could
- Sources: kicad:pcbnew/tools/pcb_actions.cpp; https://www.altium.com/documentation/altium-designer/pcb/placing-components
- Was: SRV_BRD_074

### Add primitives to component
- ID: REQ_BRD_122
- Statement: ticad shall add free primitives to a placed component.
- Detail: Altium `Explode Component to Free Primitives`, `Add Selected Primitives to Component`. KiCad: edit footprint in place and save to board (`ModuleEditor.loadFootprintFromBoard/saveFootprintToBoard`). Allegro: `Refresh Symbol`/symbol edit.
- Found in: KiCad partial; Altium yes; OrCAD X unknown; Allegro X partial
- Priority: could
- Sources: kicad:pcbnew/tools/pcb_actions.cpp; https://www.altium.com/documentation/altium-designer/pcb/placing-components
- Was: SRV_BRD_074

## Placement automation

### Initial spread of unplaced components
- ID: REQ_BRD_123
- Statement: ticad shall place new components outside the board outline in a compact arrangement grouped by schematic sheet, room or value when the user imports a netlist.
- Detail: KiCad spreads new footprints (`spread_footprints`) and `packAndMoveFootprints`. Altium places new components to the right of the board grouped by room. OrCAD X Quickplace (by room, net name, refdes; Around Package Keepin), Presto `ECO > Quickplace Components`.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/autorouter/spread_footprints.cpp; https://www.ema-eda.com/how-to-page/how-to-quick-place-components-on-the-pcb-with-orcad-x/
- Was: SRV_BRD_075

### Arrange within rectangle
- ID: REQ_BRD_124
- Statement: ticad shall arrange selected components compactly inside a user-drawn rectangle.
- Detail: Altium `Arrange Within Room`, `Arrange Within Rectangle`, `Arrange Outside Board`. KiCad `InteractiveEdit.packAndMoveFootprints`. Allegro Quickplace by room / `Place > Autoplace`.
- Found in: KiCad partial; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: kicad:pcbnew/tools/pcb_actions.cpp; https://www.altium.com/documentation/altium-designer/pcb/placing-components/advanced-tools; https://www.ema-eda.com/how-to-page/how-to-quick-place-components-on-the-pcb-with-orcad-x/
- Was: SRV_BRD_076

### Arrange within room
- ID: REQ_BRD_125
- Statement: ticad shall arrange selected components compactly inside their room.
- Detail: Altium `Arrange Within Room`, `Arrange Within Rectangle`, `Arrange Outside Board`. KiCad `InteractiveEdit.packAndMoveFootprints`. Allegro Quickplace by room / `Place > Autoplace`.
- Found in: KiCad partial; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: kicad:pcbnew/tools/pcb_actions.cpp; https://www.altium.com/documentation/altium-designer/pcb/placing-components/advanced-tools; https://www.ema-eda.com/how-to-page/how-to-quick-place-components-on-the-pcb-with-orcad-x/
- Was: SRV_BRD_076

### Arrange outside board
- ID: REQ_BRD_126
- Statement: ticad shall arrange selected components compactly outside the board outline.
- Detail: Altium `Arrange Within Room`, `Arrange Within Rectangle`, `Arrange Outside Board`. KiCad `InteractiveEdit.packAndMoveFootprints`. Allegro Quickplace by room / `Place > Autoplace`.
- Found in: KiCad partial; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: kicad:pcbnew/tools/pcb_actions.cpp; https://www.altium.com/documentation/altium-designer/pcb/placing-components/advanced-tools; https://www.ema-eda.com/how-to-page/how-to-quick-place-components-on-the-pcb-with-orcad-x/
- Was: SRV_BRD_076

### Cross-placement one by one
- ID: REQ_BRD_127
- Statement: ticad shall attach the components selected in the schematic to the cursor one after another in the board editor.
- Detail: Altium Reposition Selected Components with cross-select order. OrCAD X cross-placement (place parts selected in Capture). KiCad selects synced items and grabs them via move.
- Found in: KiCad partial; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: https://www.altium.com/documentation/altium-designer/pcb/placing-components/advanced-tools; https://resources.pcb.cadence.com/blog/2024-cross-select-components-in-orcad-x; https://www.ema-eda.com/how-to-page/how-to-place-components-on-the-pcb-from-the-schematic/
- Was: SRV_BRD_078

### Cross-placement as cluster
- ID: REQ_BRD_128
- Statement: ticad shall attach the components selected in the schematic to the cursor as one cluster in the board editor.
- Detail: Altium Reposition Selected Components with cross-select order. OrCAD X cross-placement (place parts selected in Capture). KiCad selects synced items and grabs them via move.
- Found in: KiCad partial; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: https://www.altium.com/documentation/altium-designer/pcb/placing-components/advanced-tools; https://resources.pcb.cadence.com/blog/2024-cross-select-components-in-orcad-x; https://www.ema-eda.com/how-to-page/how-to-place-components-on-the-pcb-from-the-schematic/
- Was: SRV_BRD_078

### Select by schematic sheet
- ID: REQ_BRD_129
- Statement: ticad shall select all components that belong to a chosen schematic sheet.
- Detail: KiCad `InteractiveSelection.SelectOnSheet`, `SelectSameSheet`. Altium component classes per sheet, select by room/class. Allegro Quickplace / Find by schematic page or property.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/tools/pcb_actions.cpp
- Was: SRV_BRD_079

### Select by hierarchical block
- ID: REQ_BRD_130
- Statement: ticad shall select all components that belong to a chosen hierarchical block.
- Detail: KiCad `InteractiveSelection.SelectOnSheet`, `SelectSameSheet`. Altium component classes per sheet, select by room/class. Allegro Quickplace / Find by schematic page or property.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/tools/pcb_actions.cpp
- Was: SRV_BRD_079

### Select by component class
- ID: REQ_BRD_131
- Statement: ticad shall select all components that belong to a chosen component class.
- Detail: KiCad `InteractiveSelection.SelectOnSheet`, `SelectSameSheet`. Altium component classes per sheet, select by room/class. Allegro Quickplace / Find by schematic page or property.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/tools/pcb_actions.cpp
- Was: SRV_BRD_079

### Place from file
- ID: REQ_BRD_132
- Statement: ticad shall position components from an external placement file.
- Detail: Altium `Place From File`. OrCAD X/Allegro placement files (`File > Import > Placement`). KiCad exports position files but imports placement only via footprint associations/scripting.
- Found in: KiCad partial; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: https://www.altium.com/documentation/altium-designer/pcb/placing-components/advanced-tools; https://resources.pcb.cadence.com/orcad-x-how-to-series/orcad-x-how-to-use-placement-files; kicad:pcbnew/dialogs/dialog_gen_footprint_position.cpp
- Was: SRV_BRD_080

### Export placement file
- ID: REQ_BRD_133
- Statement: ticad shall export component positions as a placement file that the user can reuse.
- Detail: Altium `Place From File`. OrCAD X/Allegro placement files (`File > Import > Placement`). KiCad exports position files but imports placement only via footprint associations/scripting.
- Found in: KiCad partial; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: https://www.altium.com/documentation/altium-designer/pcb/placing-components/advanced-tools; https://resources.pcb.cadence.com/orcad-x-how-to-series/orcad-x-how-to-use-placement-files; kicad:pcbnew/dialogs/dialog_gen_footprint_position.cpp
- Was: SRV_BRD_080

### Automatic placement
- ID: REQ_BRD_134
- Statement: ticad shall place selected or off-board components automatically while respecting rooms, rule areas, board sides and clustering by connectivity.
- Detail: KiCad `Autoplacer.autoplaceSelected/autoplaceOffboard` (basic). Allegro `Place > Autoplace` and Allegro X AI placement (rooms, class-to-class spacing). Altium: auto-placer removed/legacy.
- Found in: KiCad partial; Altium partial; OrCAD X yes; Allegro X yes
- Priority: could
- Sources: kicad:pcbnew/autorouter/ar_autoplacer.cpp; https://www.ema-eda.com/ema-resources/how-to-page/how-to-configure-constraints-for-x-ai/
- Was: SRV_BRD_081

### Geographic re-annotation
- ID: REQ_BRD_135
- Statement: ticad shall renumber reference designators by board position using a user-selected direction, board side and starting number.
- Detail: KiCad `ReannotateTool.ShowReannotateDialog` (Geographical Reannotate). Altium `Tools » Re-Annotate`. Allegro `Logic > Auto Rename Refdes`.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: kicad:pcbnew/dialogs/dialog_board_reannotate.cpp
- Was: SRV_BRD_082, SRV_LIB_115

### Reference change back-annotation
- ID: REQ_BRD_136
- Statement: ticad shall back-annotate re-annotated reference designators to the schematic.
- Detail: KiCad `ReannotateTool.ShowReannotateDialog` (Geographical Reannotate). Altium `Tools » Re-Annotate`. Allegro `Logic > Auto Rename Refdes`.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: kicad:pcbnew/dialogs/dialog_board_reannotate.cpp
- Was: SRV_BRD_082, SRV_LIB_115

### Placement density map
- ID: REQ_BRD_137
- Statement: ticad shall display a placement density or connection congestion map.
- Detail: Allegro X AI placement and density analysis; Allegro "Density" and rats congestion views. Not found in KiCad or Altium (Altium has heat map only for PDN Analyzer). Unverified for Cadence in public docs.
- Found in: KiCad no; Altium no; OrCAD X unknown; Allegro X unknown
- Priority: could
- Sources: https://community.cadence.com/cadence_blogs_8/b/pcb/posts/cadence-orcad-x-and-allegro-x-24-1-is-now-available
- Was: SRV_BRD_083

### Placement statistics
- ID: REQ_BRD_138
- Statement: ticad shall report component counts by type and side, and the numbers of placed and unplaced components.
- Detail: KiCad `InspectionTool.ShowBoardStatistics`. Altium Board Information/Report. Allegro `Tools > Reports > Placed/Unplaced Components`.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: kicad:pcbnew/dialogs/dialog_board_statistics.cpp
- Was: SRV_BRD_084

### Board utilisation
- ID: REQ_BRD_139
- Statement: ticad shall report the board area and the share of it covered by component area.
- Detail: KiCad `InspectionTool.ShowBoardStatistics`. Altium Board Information/Report. Allegro `Tools > Reports > Placed/Unplaced Components`.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: kicad:pcbnew/dialogs/dialog_board_statistics.cpp
- Was: SRV_BRD_084

## Rooms, rule areas and keep-outs

### Rooms bound to components
- ID: REQ_BRD_140
- Statement: ticad shall let the user define a room bound to the components of a schematic sheet, component class or group.
- Detail: KiCad rule area "Placement" tab: place items from sheet / component class / group, with `Multichannel.generatePlacementRuleAreas`. Altium Rooms (auto-generated per sheet, Room Definition rule, Arrange Within Room). Allegro/OrCAD X Rooms (ROOM property, Quickplace by room, max height).
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/dialogs/panel_rule_area_properties_placement_base.cpp; kicad:pcbnew/dialogs/dialog_multichannel_generate_rule_areas.cpp; https://www.altium.com/documentation/altium-designer/working-with-rooms; https://www.ema-eda.com/ema-resources/how-to-page/how-to-configure-constraints-for-x-ai/
- Was: SRV_BRD_085, SRV_BRD_125

### Room moves its contents
- ID: REQ_BRD_141
- Statement: ticad shall move the components of a room together with the room when the user moves it.
- Detail: KiCad rule area "Placement" tab: place items from sheet / component class / group, with `Multichannel.generatePlacementRuleAreas`. Altium Rooms (auto-generated per sheet, Room Definition rule, Arrange Within Room). Allegro/OrCAD X Rooms (ROOM property, Quickplace by room, max height).
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/dialogs/panel_rule_area_properties_placement_base.cpp; kicad:pcbnew/dialogs/dialog_multichannel_generate_rule_areas.cpp; https://www.altium.com/documentation/altium-designer/working-with-rooms; https://www.ema-eda.com/ema-resources/how-to-page/how-to-configure-constraints-for-x-ai/
- Was: SRV_BRD_085

### Component outside its room
- ID: REQ_BRD_142
- Statement: ticad shall flag a component that lies outside the room to which it is assigned.
- Detail: KiCad rule area "Placement" tab: place items from sheet / component class / group, with `Multichannel.generatePlacementRuleAreas`. Altium Rooms (auto-generated per sheet, Room Definition rule, Arrange Within Room). Allegro/OrCAD X Rooms (ROOM property, Quickplace by room, max height).
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/dialogs/panel_rule_area_properties_placement_base.cpp; kicad:pcbnew/dialogs/dialog_multichannel_generate_rule_areas.cpp; https://www.altium.com/documentation/altium-designer/working-with-rooms; https://www.ema-eda.com/ema-resources/how-to-page/how-to-configure-constraints-for-x-ai/
- Was: SRV_BRD_085, SRV_BRD_125

### Automatic room generation
- ID: REQ_BRD_143
- Statement: ticad shall generate rooms from schematic sheets or component classes, sized to their contents.
- Detail: KiCad `Generate Placement Rule Areas`. Altium rooms created on ECO for each schematic sheet/channel. Allegro rooms from schematic ROOM property.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: kicad:pcbnew/tools/multichannel_tool.cpp; https://www.altium.com/documentation/altium-designer/working-with-rooms
- Was: SRV_BRD_086

### Rules scoped to a rule area
- ID: REQ_BRD_144
- Statement: ticad shall let the user scope design rules for clearance, track width, component height and via style to a rule area.
- Detail: KiCad custom rules with `insideArea()`/`enclosedByArea()` conditions. Altium `WithinRoom()` query. Allegro constraint regions.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/dialogs/panel_setup_rules_help_8expression_functions.md; https://community.cadence.com/cadence_technology_forums/orcadx/f/orcad-x-presto-pcb/58546/how-to-create-keepout-shapes-and-define-constraint-regions
- Was: SRV_BRD_087

### Keep-out rule areas by object type
- ID: REQ_BRD_145
- Statement: ticad shall provide rule areas on user-chosen layers that each forbid the object types the user selects from track, via, pad, zone and footprint.
- Detail: KiCad rule area Keepout tab: Keep out tracks, vias, pads, zone fills, footprints. Altium keep-out layer and per-layer keepouts with restrictions (Via, Track, Copper, SMD Pad, TH Pad). Allegro Route Keepout, Via Keepout, Package Keepout, Shape Keepout.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/dialogs/panel_rule_area_properties_keepout_base.cpp; https://community.cadence.com/cadence_technology_forums/orcadx/f/orcad-x-presto-pcb/58546/how-to-create-keepout-shapes-and-define-constraint-regions
- Was: SRV_BRD_088

### Package keep-in areas
- ID: REQ_BRD_146
- Statement: ticad shall provide keep-in rule areas that restrict component placement to inside a boundary.
- Detail: Allegro/OrCAD X `Setup > Areas > Package Keepin / Route Keepin` (Quickplace Around Package Keepin). Altium: board outline clearance and room "Keep Objects Inside". KiCad: emulated via keep-outs and edge clearance only.
- Found in: KiCad partial; Altium partial; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: https://www.ema-eda.com/how-to-page/how-to-quick-place-components-on-the-pcb-with-orcad-x/; https://www.ema-eda.com/how-to-page/how-to-import-a-board-outline-from-an-idx-file-with-orcad-x-presto/; https://www.altium.com/documentation/altium-designer/working-with-rooms
- Was: SRV_BRD_089

### Route keep-in areas
- ID: REQ_BRD_147
- Statement: ticad shall provide keep-in rule areas that restrict routing to inside a boundary.
- Detail: Allegro/OrCAD X `Setup > Areas > Package Keepin / Route Keepin` (Quickplace Around Package Keepin). Altium: board outline clearance and room "Keep Objects Inside". KiCad: emulated via keep-outs and edge clearance only.
- Found in: KiCad partial; Altium partial; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: https://www.ema-eda.com/how-to-page/how-to-quick-place-components-on-the-pcb-with-orcad-x/; https://www.ema-eda.com/how-to-page/how-to-import-a-board-outline-from-an-idx-file-with-orcad-x-presto/; https://www.altium.com/documentation/altium-designer/working-with-rooms
- Was: SRV_BRD_089

### Height-restricted areas
- ID: REQ_BRD_148
- Statement: ticad shall let the user define areas with minimum and maximum component heights per board side.
- Detail: Altium Height rule scoped to a room (KB: restrict placement by height). Allegro Package Keepout with PACKAGE_HEIGHT_MIN/MAX; rooms with max height. KiCad has no component height property or height DRC.
- Found in: KiCad no; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: https://www.altium.com/documentation/knowledge-base/altium-designer/how-to-create-an-area-on-the-pcb-where-component-footprint-placement-is-restricted-based-upon-footprint-height; https://community.cadence.com/cadence_technology_forums/pcb-design/f/allegro-x-pcb-editor/63473/height-zone-check
- Was: SRV_BRD_090

### Component height from 3D model
- ID: REQ_BRD_151
- Statement: ticad shall derive the component height from the 3D model of the footprint, with a manual override.
- Detail: Altium footprint Height property, falls back when no 3D body; tallest 3D body used otherwise. Allegro PACKAGE_HEIGHT_MAX/MIN on place bound. KiCad: no height property.
- Found in: KiCad no; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: https://www.altium.com/documentation/knowledge-base/altium-designer/understanding-component-height-vs-3d-body-height-in-altium-designer; https://community.cadence.com/cadence_technology_forums/pcb-design/f/allegro-x-pcb-editor/63473/height-zone-check
- Was: SRV_BRD_091

### Convert graphics to rule areas
- ID: REQ_BRD_152
- Statement: ticad shall convert selected closed graphics into rule areas.
- Detail: KiCad `Convert.convertToKeepout`, `convertToZone`. Altium `Tools » Convert` (region to keepout). Allegro `Shape > Change Shape Type`.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: kicad:pcbnew/tools/convert_tool.cpp
- Was: SRV_BRD_092

### Convert graphics to zones
- ID: REQ_BRD_153
- Statement: ticad shall convert selected closed graphics into zones.
- Detail: KiCad `Convert.convertToKeepout`, `convertToZone`. Altium `Tools » Convert` (region to keepout). Allegro `Shape > Change Shape Type`.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: kicad:pcbnew/tools/convert_tool.cpp
- Was: SRV_BRD_092

### Convert rule areas and zones to graphics
- ID: REQ_BRD_154
- Statement: ticad shall convert rule areas and zones back into closed graphics.
- Detail: KiCad `Convert.convertToKeepout`, `convertToZone`. Altium `Tools » Convert` (region to keepout). Allegro `Shape > Change Shape Type`.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: kicad:pcbnew/tools/convert_tool.cpp
- Was: SRV_BRD_092

### Board side restriction
- ID: REQ_BRD_156
- Statement: ticad shall let the user restrict a component or component class to the top side or the bottom side of the board.
- Detail: Altium Permitted Layers rule. Allegro placement constraint (`PLACE_TOP/BOTTOM`), DFA. KiCad custom rules can assert footprint side (`assertion` with `A.Layer`).
- Found in: KiCad partial; Altium yes; OrCAD X unknown; Allegro X yes
- Priority: should
- Sources: kicad:pcbnew/drc/drc_rule_parser.cpp
- Was: SRV_BRD_094

### Board side violation check
- ID: REQ_BRD_157
- Statement: ticad shall flag a component placed on a board side that is forbidden for it.
- Detail: Altium Permitted Layers rule. Allegro placement constraint (`PLACE_TOP/BOTTOM`), DFA. KiCad custom rules can assert footprint side (`assertion` with `A.Layer`).
- Found in: KiCad partial; Altium yes; OrCAD X unknown; Allegro X yes
- Priority: should
- Sources: kicad:pcbnew/drc/drc_rule_parser.cpp
- Was: SRV_BRD_094

### Component orientation restriction
- ID: REQ_BRD_158
- Statement: ticad shall let the user restrict the allowed rotations of a component class.
- Detail: Altium Component Orientations rule. Allegro placement orientation constraint. KiCad via custom `assertion` rules on orientation.
- Found in: KiCad partial; Altium yes; OrCAD X unknown; Allegro X yes
- Priority: could
- Sources: kicad:pcbnew/drc/drc_rule_parser.cpp
- Was: SRV_BRD_095

### Component orientation violation check
- ID: REQ_BRD_159
- Statement: ticad shall flag a component whose rotation is not allowed for its class.
- Detail: Altium Component Orientations rule. Allegro placement orientation constraint. KiCad via custom `assertion` rules on orientation.
- Found in: KiCad partial; Altium yes; OrCAD X unknown; Allegro X yes
- Priority: could
- Sources: kicad:pcbnew/drc/drc_rule_parser.cpp
- Was: SRV_BRD_095

## Groups, arrays and layout reuse

### Groups
- ID: REQ_BRD_160
- Statement: ticad shall group components, tracks, graphics and zones into named, nestable groups that are selected and moved as one.
- Detail: KiCad `common.Interactive.group/ungroup/addToGroup/removeFromGroup/groupEnter/groupLeave`, group properties. Altium Unions (`Tools » Convert » Create Union`) and component groups. Allegro groups (`Edit > Group`), modules.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:common/tool/actions.cpp; kicad:pcbnew/tools/pcb_group_tool.cpp
- Was: SRV_BRD_096

### Group editing
- ID: REQ_BRD_161
- Statement: ticad shall let the user enter and leave a group to edit its members.
- Detail: KiCad `common.Interactive.group/ungroup/addToGroup/removeFromGroup/groupEnter/groupLeave`, group properties. Altium Unions (`Tools » Convert » Create Union`) and component groups. Allegro groups (`Edit > Group`), modules.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:common/tool/actions.cpp; kicad:pcbnew/tools/pcb_group_tool.cpp; https://www.altium.com/documentation/altium-designer/pcb/pcb-panel
- Was: SRV_BRD_096, SRV_UI_094

### Rectangular array duplication
- ID: REQ_BRD_162
- Statement: ticad shall duplicate a selection as a rectangular array with user-set row and column counts, spacing, stagger and offsets.
- Detail: KiCad `Array.createArray` grid array (counts, spacing, stagger, numbering schemes, Duplicate vs Arrange selection, keep or assign unique designators). Altium `Paste Array` (linear). Allegro `Edit > Copy` with X/Y count and spacing.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/dialogs/dialog_create_array_base.cpp; kicad:pcbnew/tools/array_tool.cpp; kicad:pcbnew/tools/pcb_actions.cpp; https://www.altium.com/documentation/altium-designer/pcb/placing-components; https://community.cadence.com/cadence_technology_forums/orcadx/f/orcad-x-presto-pcb/58546/how-to-create-keepout-shapes-and-define-constraint-regions
- Was: SRV_BRD_097, SRV_BRD_068

### Rectangular array arrangement
- ID: REQ_BRD_163
- Statement: ticad shall arrange the items of a selection into a rectangular array with user-set row and column counts, spacing, stagger and offsets.
- Detail: KiCad `Array.createArray` grid array (counts, spacing, stagger, numbering schemes, Duplicate vs Arrange selection, keep or assign unique designators). Altium `Paste Array` (linear). Allegro `Edit > Copy` with X/Y count and spacing.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/dialogs/dialog_create_array_base.cpp; kicad:pcbnew/tools/array_tool.cpp
- Was: SRV_BRD_097

### Array reference renumbering
- ID: REQ_BRD_164
- Statement: ticad shall renumber reference designators and pad numbers of array copies by a user-selected numbering scheme.
- Detail: KiCad `Array.createArray` grid array (counts, spacing, stagger, numbering schemes, Duplicate vs Arrange selection, keep or assign unique designators). Altium `Paste Array` (linear). Allegro `Edit > Copy` with X/Y count and spacing.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/dialogs/dialog_create_array_base.cpp; kicad:pcbnew/tools/array_tool.cpp
- Was: SRV_BRD_097

### Circular array duplication
- ID: REQ_BRD_165
- Statement: ticad shall duplicate a selection around a centre point with a user-set angle step, count and start angle.
- Detail: KiCad circular array (centre, angle, count, rotate items). Altium Paste Array (circular). Allegro `Place > Polar` / copy with rotation (partial).
- Found in: KiCad yes; Altium yes; OrCAD X unknown; Allegro X partial
- Priority: should
- Sources: kicad:pcbnew/dialogs/dialog_create_array_base.cpp
- Was: SRV_BRD_098

### Circular array arrangement
- ID: REQ_BRD_166
- Statement: ticad shall arrange the items of a selection around a centre point with a user-set angle step, count and start angle, rotating the items when the user selects that option.
- Detail: KiCad circular array (centre, angle, count, rotate items). Altium Paste Array (circular). Allegro `Place > Polar` / copy with rotation (partial).
- Found in: KiCad yes; Altium yes; OrCAD X unknown; Allegro X partial
- Priority: should
- Sources: kicad:pcbnew/dialogs/dialog_create_array_base.cpp
- Was: SRV_BRD_098

### Multi-channel placement replication
- ID: REQ_BRD_167
- Statement: ticad shall copy the placement of a reference channel to each matching channel, matching components by schematic hierarchy and anchoring on a user-chosen component.
- Detail: KiCad `Multichannel.repeatLayout` (reference rule area, anchor footprint, copy placement/routing/other items, group with targets, include locked items). Altium `Copy Room Formats` with channel classes. Allegro/OrCAD X `Place Replicate` (create/apply/update modules, mapping dialog).
- Found in: KiCad yes; Altium yes; OrCAD X unknown; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/tools/multichannel_tool.cpp; kicad:pcbnew/dialogs/dialog_multichannel_repeat_layout_base.cpp; https://resources.altium.com/p/how-to-simplify-your-circuit-replication-with-multi-channel-design; https://community.cadence.com/cadence_blogs_8/b/pcb/posts/place-replicate-to-increase-ip-reuse-and-decrease-design-time
- Was: SRV_BRD_099

### Multi-channel routing replication
- ID: REQ_BRD_168
- Statement: ticad shall copy the tracks, vias and zones of a reference channel to each matching channel.
- Detail: KiCad `Multichannel.repeatLayout` (reference rule area, anchor footprint, copy placement/routing/other items, group with targets, include locked items). Altium `Copy Room Formats` with channel classes. Allegro/OrCAD X `Place Replicate` (create/apply/update modules, mapping dialog).
- Found in: KiCad yes; Altium yes; OrCAD X unknown; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/tools/multichannel_tool.cpp; kicad:pcbnew/dialogs/dialog_multichannel_repeat_layout_base.cpp; https://resources.altium.com/p/how-to-simplify-your-circuit-replication-with-multi-channel-design; https://community.cadence.com/cadence_blogs_8/b/pcb/posts/place-replicate-to-increase-ip-reuse-and-decrease-design-time
- Was: SRV_BRD_099

### Manual mapping for replication
- ID: REQ_BRD_169
- Statement: ticad shall present a mapping dialog for manual component correspondence when automatic matching between source and target circuits fails.
- Detail: Allegro Place Replicate Unmatched Component Interface (`plc_rep_show_matching_dialog`). Altium Confirm Channel Format Copy. KiCad reports per-target status/details only.
- Found in: KiCad partial; Altium partial; OrCAD X unknown; Allegro X yes
- Priority: should
- Sources: https://community.cadence.com/cadence_technology_forums/pcb-design/f/allegro-x-pcb-editor/59084/place-replicate-apply-force-manual-mapping; kicad:pcbnew/dialogs/dialog_multichannel_repeat_layout.cpp
- Was: SRV_BRD_100

### Update replicated instances
- ID: REQ_BRD_170
- Statement: ticad shall update all instances of a replicated block after the source changes, preserving the nets of each instance.
- Detail: Allegro `Place Replicate Update`. KiCad re-run Repeat Layout. Altium re-run Copy Room Formats.
- Found in: KiCad yes; Altium yes; OrCAD X unknown; Allegro X yes
- Priority: should
- Sources: https://community.cadence.com/cadence_blogs_8/b/pcb/posts/place-replicate-to-increase-ip-reuse-and-decrease-design-time; kicad:pcbnew/tools/multichannel_tool.cpp
- Was: SRV_BRD_101

### Reusable layout blocks in a library
- ID: REQ_BRD_171
- Statement: ticad shall save a selection of components, tracks, zones and graphics as a design block in a library.
- Detail: KiCad design blocks (`PcbDesignBlockControl.saveSelectionAsDesignBlock`, `placeDesignBlock`, `placeLinkedDesignBlock`, `applyDesignBlockLayout`, `saveToLinkedDesignBlock`). Altium Reuse Blocks and Snippets (Design Reuse panel). Allegro module `.mdd` files (`Tools > Create Module`, Place Replicate Apply across designs).
- Found in: KiCad yes; Altium yes; OrCAD X unknown; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/tools/pcb_design_block_control.cpp; kicad:pcbnew/tools/pcb_actions.cpp; https://www.altium.com/documentation/altium-designer/snippets-panel; https://community.cadence.com/cadence_technology_forums/pcb-design/f/allegro-x-pcb-editor/64662/how-to-copy-a-part-of-design
- Was: SRV_BRD_102

### Place design block in a board
- ID: REQ_BRD_172
- Statement: ticad shall place a design block from a library into a board, mapping it to the existing netlist components.
- Detail: KiCad design blocks (`PcbDesignBlockControl.saveSelectionAsDesignBlock`, `placeDesignBlock`, `placeLinkedDesignBlock`, `applyDesignBlockLayout`, `saveToLinkedDesignBlock`). Altium Reuse Blocks and Snippets (Design Reuse panel). Allegro module `.mdd` files (`Tools > Create Module`, Place Replicate Apply across designs).
- Found in: KiCad yes; Altium yes; OrCAD X unknown; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/tools/pcb_design_block_control.cpp; kicad:pcbnew/tools/pcb_actions.cpp; https://www.altium.com/documentation/altium-designer/snippets-panel; https://community.cadence.com/cadence_technology_forums/pcb-design/f/allegro-x-pcb-editor/64662/how-to-copy-a-part-of-design
- Was: SRV_BRD_102

### Update design block from source
- ID: REQ_BRD_173
- Statement: ticad shall update a placed design block from its library source when the user requests it.
- Detail: KiCad linked design blocks (`placeLinkedDesignBlock`, `updateDesignBlockFromSelection`, `saveToLinkedDesignBlock`). Altium managed reuse blocks with revisions in Workspace. Allegro module refresh.
- Found in: KiCad yes; Altium yes; OrCAD X unknown; Allegro X partial
- Priority: should
- Sources: kicad:pcbnew/tools/pcb_design_block_control.cpp; https://www.altium.com/documentation/altium-designer/snippets-panel
- Was: SRV_BRD_103

### Push design block edits to source
- ID: REQ_BRD_174
- Statement: ticad shall write edits made to a placed design block back to its library source.
- Detail: KiCad linked design blocks (`placeLinkedDesignBlock`, `updateDesignBlockFromSelection`, `saveToLinkedDesignBlock`). Altium managed reuse blocks with revisions in Workspace. Allegro module refresh.
- Found in: KiCad yes; Altium yes; OrCAD X unknown; Allegro X partial
- Priority: should
- Sources: kicad:pcbnew/tools/pcb_design_block_control.cpp; https://www.altium.com/documentation/altium-designer/snippets-panel
- Was: SRV_BRD_103

### Append layout from another board
- ID: REQ_BRD_175
- Statement: ticad shall append the layout of another board file to the current board, remapping nets.
- Detail: KiCad `EditorControl.appendBoard` and clipboard paste between boards. Altium snippets/paste. Allegro `File > Import > Sub-Drawing` (`clp` files).
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: kicad:pcbnew/tools/pcb_actions.cpp; https://resources.pcb.cadence.com/blog/whats-new-in-allegro-x
- Was: SRV_BRD_104

### Paste layout between boards
- ID: REQ_BRD_176
- Statement: ticad shall paste items copied from another board into the current board, remapping nets.
- Detail: KiCad `EditorControl.appendBoard` and clipboard paste between boards. Altium snippets/paste. Allegro `File > Import > Sub-Drawing` (`clp` files).
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: kicad:pcbnew/tools/pcb_actions.cpp; https://resources.pcb.cadence.com/blog/whats-new-in-allegro-x
- Was: SRV_BRD_104

### Copy placement pattern to a matching set
- ID: REQ_BRD_177
- Statement: ticad shall apply the relative placement of one set of components to another selected set with matching footprints, without hierarchy information.
- Detail: KiCad `Repeat Layout` works on rule areas/groups; Allegro Place Replicate works on arbitrary selections. Altium requires channels/rooms.
- Found in: KiCad partial; Altium partial; OrCAD X unknown; Allegro X yes
- Priority: could
- Sources: https://community.cadence.com/cadence_blogs_8/b/pcb/posts/place-replicate-to-increase-ip-reuse-and-decrease-design-time; kicad:pcbnew/tools/multichannel_tool.cpp
- Was: SRV_BRD_105

## Footprint updates, changes and swapping

### Update footprints from library
- ID: REQ_BRD_178
- Statement: ticad shall update placed footprints from the library, preserving position, side and nets.
- Detail: KiCad `GlobalEdit.updateFootprint(s)` with options to reset text layers/sizes/positions/content, fabrication attributes, clearance overrides, 3D models, remove extra text. Altium `Tools » Update From PCB Libraries`. Allegro `Place > Update Symbols`.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/dialogs/dialog_exchange_footprints_base.cpp
- Was: SRV_BRD_106

### Footprint update scope
- ID: REQ_BRD_179
- Statement: ticad shall let the user choose the footprints to update by all, selection, reference, value or library ID.
- Detail: KiCad `GlobalEdit.updateFootprint(s)` with options to reset text layers/sizes/positions/content, fabrication attributes, clearance overrides, 3D models, remove extra text. Altium `Tools » Update From PCB Libraries`. Allegro `Place > Update Symbols`.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/dialogs/dialog_exchange_footprints_base.cpp
- Was: SRV_BRD_106

### Keep local overrides on update
- ID: REQ_BRD_180
- Statement: ticad shall keep local overrides of a footprint during an update when the user selects that option.
- Detail: KiCad `GlobalEdit.updateFootprint(s)` with options to reset text layers/sizes/positions/content, fabrication attributes, clearance overrides, 3D models, remove extra text. Altium `Tools » Update From PCB Libraries`. Allegro `Place > Update Symbols`.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/dialogs/dialog_exchange_footprints_base.cpp
- Was: SRV_BRD_106

### Change footprint
- ID: REQ_BRD_181
- Statement: ticad shall replace the footprint of a selected component with a different library footprint while keeping its reference designator, nets and placement.
- Detail: KiCad `GlobalEdit.changeFootprint(s)`. Altium component Footprint property / ECO. Allegro via schematic/netlist or `Edit > Change Symbol` (via Capture ECO).
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/dialogs/dialog_exchange_footprints.cpp
- Was: SRV_BRD_107

### Footprint change back-annotation
- ID: REQ_BRD_182
- Statement: ticad shall back-annotate a footprint change to the schematic.
- Detail: KiCad `GlobalEdit.changeFootprint(s)`. Altium component Footprint property / ECO. Allegro via schematic/netlist or `Edit > Change Symbol` (via Capture ECO).
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/dialogs/dialog_exchange_footprints.cpp
- Was: SRV_BRD_107

### Footprint difference from library
- ID: REQ_BRD_183
- Statement: ticad shall report each placed footprint that differs from its library source and show the differences.
- Detail: KiCad `InspectionTool.DiffFootprint` and DRC "footprint does not match library". Altium Component Links / library update check. Allegro `Tools > Database Check`.
- Found in: KiCad yes; Altium partial; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: kicad:pcbnew/tools/board_inspection_tool.cpp; kicad:pcbnew/dialogs/dialog_footprint_checker.cpp; kicad:pcbnew/drc/drc_test_provider_library_parity.cpp
- Was: SRV_BRD_108, SRV_BRD_127, SRV_RUL_090

### Edit footprint in place
- ID: REQ_BRD_184
- Statement: ticad shall open a placed footprint for editing and save it back to the board only.
- Detail: KiCad `ModuleEditor.loadFootprintFromBoard`/`saveFootprintToBoard`. Altium `Edit Footprint` in place. Allegro `Edit Symbol` (in-design symbol edit).
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: kicad:pcbnew/tools/pcb_actions.cpp
- Was: SRV_BRD_109

### Save edited footprint to library
- ID: REQ_BRD_185
- Statement: ticad shall save a footprint edited in place to the library.
- Detail: KiCad `ModuleEditor.loadFootprintFromBoard`/`saveFootprintToBoard`. Altium `Edit Footprint` in place. Allegro `Edit Symbol` (in-design symbol edit).
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: kicad:pcbnew/tools/pcb_actions.cpp
- Was: SRV_BRD_109

### Automatic pin and gate swap optimisation
- ID: REQ_BRD_190
- Statement: ticad shall swap equivalent pins and gates automatically to minimise ratsnest length.
- Detail: Altium Automatic Pin/Part Swap (FPGA/pin swapping optimiser). Allegro `Place > Autoswap`. KiCad: manual only.
- Found in: KiCad no; Altium yes; OrCAD X unknown; Allegro X yes
- Priority: could
- Sources: https://www.altium.com/documentation/altium-designer/pcb/placing-components
- Was: SRV_BRD_112

### 3D model path remapping
- ID: REQ_BRD_192
- Statement: ticad shall remap the 3D model paths of footprints in bulk.
- Detail: KiCad footprint 3D models, `GlobalEdit.migrate3DModels`, `collect3DModels`. Altium 3D bodies/STEP. Allegro 3DX Model Mapper (24.1).
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/tools/pcb_actions.cpp; https://community.cadence.com/cadence_blogs_8/b/pcb/posts/cadence-orcad-x-and-allegro-x-24-1-is-now-available
- Was: SRV_BRD_114

## Variants and assembly options

### Assembly variants
- ID: REQ_BRD_193
- Statement: ticad shall let the user define named assembly variants that set the fitted or not-fitted state of each component.
- Detail: KiCad 10 `FOOTPRINT_VARIANT` (per-variant DNP, exclusions, field overrides, synced from schematic). Altium Variant Manager (Fitted/Not Fitted/Alternate). Allegro/OrCAD X variants from Capture CIS with variant assembly outputs.
- Found in: KiCad yes; Altium yes; OrCAD X partial; Allegro X partial
- Priority: must
- Sources: kicad:pcbnew/footprint.h; https://www.altium.com/documentation/altium-designer/design-variants; kicad:common/jobs/job_export_pcb_plot.h; kicad:common/jobs/job_export_pcb_pos.h; https://community.cadence.com/cadence_technology_forums/pcb-design/f/allegro-x-pcb-editor/54126/allegro-assembly-drawing-and-pick-n-place-exportation-for-variant-excluding-not-fitted-parts
- Was: SRV_BRD_115, SRV_OUT_049

### Variant field overrides
- ID: REQ_BRD_194
- Statement: ticad shall let the user override component field values per assembly variant.
- Detail: KiCad 10 `FOOTPRINT_VARIANT` (per-variant DNP, exclusions, field overrides, synced from schematic). Altium Variant Manager (Fitted/Not Fitted/Alternate). Allegro/OrCAD X variants from Capture CIS with variant assembly outputs.
- Found in: KiCad yes; Altium yes; OrCAD X partial; Allegro X partial
- Priority: should
- Sources: kicad:pcbnew/footprint.h; https://www.altium.com/documentation/altium-designer/design-variants
- Was: SRV_BRD_115

### Active variant selection
- ID: REQ_BRD_195
- Statement: ticad shall let the user select the active assembly variant.
- Detail: KiCad 10 `FOOTPRINT_VARIANT` (per-variant DNP, exclusions, field overrides, synced from schematic). Altium Variant Manager (Fitted/Not Fitted/Alternate). Allegro/OrCAD X variants from Capture CIS with variant assembly outputs.
- Found in: KiCad yes; Altium yes; OrCAD X partial; Allegro X partial
- Priority: should
- Sources: kicad:pcbnew/footprint.h; https://www.altium.com/documentation/altium-designer/design-variants
- Was: SRV_BRD_115

### Not-fitted display on canvas
- ID: REQ_BRD_196
- Statement: ticad shall visually distinguish the not-fitted components of the active variant on the canvas.
- Detail: KiCad DNP attribute (`FP_DNP`) with dimmed/crossed display and 3D hide option. Altium Not Fitted components shown greyed with cross. Allegro variant display unknown.
- Found in: KiCad yes; Altium yes; OrCAD X unknown; Allegro X unknown
- Priority: should
- Sources: kicad:pcbnew/footprint.h
- Was: SRV_BRD_116

### Not-fitted display in 3D
- ID: REQ_BRD_197
- Statement: ticad shall visually distinguish the not-fitted components of the active variant in the 3D view.
- Detail: KiCad DNP attribute (`FP_DNP`) with dimmed/crossed display and 3D hide option. Altium Not Fitted components shown greyed with cross. Allegro variant display unknown.
- Found in: KiCad yes; Altium yes; OrCAD X unknown; Allegro X unknown
- Priority: should
- Sources: kicad:pcbnew/footprint.h
- Was: SRV_BRD_116

### Exclude from BOM
- ID: REQ_BRD_198
- Statement: ticad shall let the user flag a component as excluded from the bill of materials independently of its fitted state.
- Detail: KiCad `toggleExcludeFromBOM`, `toggleExcludeFromPosFiles`, attributes FP_EXCLUDE_FROM_BOM/POS. Altium component Kind (Standard no BOM, Mechanical, Graphical). Allegro NO_BOM property.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/footprint.h; kicad:pcbnew/tools/pcb_actions.cpp
- Was: SRV_BRD_117

### Exclude from placement output
- ID: REQ_BRD_199
- Statement: ticad shall let the user flag a component as excluded from the pick-and-place output independently of its fitted state.
- Detail: KiCad `toggleExcludeFromBOM`, `toggleExcludeFromPosFiles`, attributes FP_EXCLUDE_FROM_BOM/POS. Altium component Kind (Standard no BOM, Mechanical, Graphical). Allegro NO_BOM property.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/footprint.h; kicad:pcbnew/tools/pcb_actions.cpp
- Was: SRV_BRD_117

### Alternate components per variant
- ID: REQ_BRD_200
- Statement: ticad shall allow alternative components to occupy the same location in different variants without reporting DRC conflicts between them.
- Detail: Altium alternate parts in variants; KiCad/Allegro: overlapping alternates require DRC exclusions or rules.
- Found in: KiCad partial; Altium partial; OrCAD X unknown; Allegro X unknown
- Priority: could
- Sources: kicad:pcbnew/footprint.h
- Was: SRV_BRD_118

### Board-only components
- ID: REQ_BRD_201
- Statement: ticad shall preserve components that exist only on the board, such as mechanical parts, fiducials and logos, when the user updates the board from the netlist.
- Detail: KiCad `FP_BOARD_ONLY` attribute. Altium Mechanical/Graphical component kinds. Allegro mechanical symbols.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/footprint.h
- Was: SRV_BRD_119

## Placement checking

### Live courtyard collision during move
- ID: REQ_BRD_202
- Statement: ticad shall highlight overlaps between component courtyards in real time while the user moves a component.
- Detail: KiCad `DRC_INTERACTIVE_COURTYARD_CLEARANCE` (`m_ShowCourtyardCollisions`). Altium online DRC Component Clearance during placement. Allegro online DRC for place-bound overlap and DFA circles while dragging.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/tools/edit_tool_move_fct.cpp; kicad:pcbnew/drc/drc_interactive_courtyard_clearance.cpp; https://www.altium.com/documentation/altium-designer/pcb-placement-rule-component-clearance; https://community.cadence.com/cadence_technology_forums/pcb-design/f/allegro-x-pcb-editor/37828/package-to-package-spacing
- Was: SRV_BRD_120

### Component clearance rule
- ID: REQ_BRD_203
- Statement: ticad shall check a user-defined minimum clearance between component courtyards, scoped by component class, board side or rule area.
- Detail: KiCad `courtyard_clearance` constraint and DRC for missing/malformed courtyards. Altium Component Clearance rule (horizontal/vertical, 3D body or courtyard fallback). Allegro place-bound DRC.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/drc/drc_rule_parser.cpp; https://www.altium.com/documentation/altium-designer/pcb-placement-rule-component-clearance
- Was: SRV_BRD_121

### Courtyard validity check
- ID: REQ_BRD_204
- Statement: ticad shall report footprints with a missing or malformed courtyard.
- Detail: KiCad `courtyard_clearance` constraint and DRC for missing/malformed courtyards. Altium Component Clearance rule (horizontal/vertical, 3D body or courtyard fallback). Allegro place-bound DRC.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/drc/drc_rule_parser.cpp; https://www.altium.com/documentation/altium-designer/pcb-placement-rule-component-clearance; kicad:pcbnew/dialogs/dialog_footprint_checker.cpp
- Was: SRV_BRD_121, SRV_BRD_127

### Component 3D collision check
- ID: REQ_BRD_205
- Statement: ticad shall report overlaps between the 3D models of components together with their vertical clearance.
- Detail: Altium Component Clearance rule using 3D bodies (vertical clearance), 3D mode collision display, enclosure via MCAD. Allegro X 3DX Canvas 3D DRC (internal design; mechanical models limited). KiCad: none.
- Found in: KiCad partial; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: https://www.altium.com/documentation/altium-designer/pcb-placement-rule-component-clearance; https://community.cadence.com/cadence_technology_forums/pcb-design/f/allegro-x-pcb-editor/66142/add-collision-detection-and-ability-to-xy-snap-to-faces-to-3dx; https://ema-eda.com/how-to-page/how-to-use-3d-functionality-in-orcad-x; kicad:pcbnew/drc/drc_test_provider_courtyard_clearance.cpp
- Was: SRV_BRD_123, SRV_LIB_096

### Mechanical body collision check
- ID: REQ_BRD_206
- Statement: ticad shall report overlaps between component 3D models and imported mechanical bodies together with their vertical clearance.
- Detail: Altium Component Clearance rule using 3D bodies (vertical clearance), 3D mode collision display, enclosure via MCAD. Allegro X 3DX Canvas 3D DRC (internal design; mechanical models limited). KiCad: none.
- Found in: KiCad no; Altium yes; OrCAD X yes; Allegro X partial
- Priority: should
- Sources: https://www.altium.com/documentation/altium-designer/pcb-placement-rule-component-clearance; https://community.cadence.com/cadence_technology_forums/pcb-design/f/allegro-x-pcb-editor/66142/add-collision-detection-and-ability-to-xy-snap-to-faces-to-3dx; https://www.altium.com/documentation/altium-designer/design-tools-interfacing/mechanical-data-import-export; https://ema-eda.com/how-to-page/how-to-use-3d-functionality-in-orcad-x
- Was: SRV_BRD_123, SRV_LIB_098

### Component outside board check
- ID: REQ_BRD_207
- Statement: ticad shall flag components placed outside the board outline.
- Detail: KiCad DRC courtyard vs edge / footprint keepout. Altium Room Definition and Board Outline Clearance. Allegro package keepin/keepout DRC.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/dialogs/panel_rule_area_properties_keepout_base.cpp
- Was: SRV_BRD_124

### Component over cut-out check
- ID: REQ_BRD_208
- Statement: ticad shall flag components that overlap a cut-out.
- Detail: KiCad DRC courtyard vs edge / footprint keepout. Altium Room Definition and Board Outline Clearance. Allegro package keepin/keepout DRC.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/dialogs/panel_rule_area_properties_keepout_base.cpp
- Was: SRV_BRD_124

### Component in keep-out check
- ID: REQ_BRD_209
- Statement: ticad shall flag components that violate a placement rule area.
- Detail: KiCad DRC courtyard vs edge / footprint keepout. Altium Room Definition and Board Outline Clearance. Allegro package keepin/keepout DRC.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/dialogs/panel_rule_area_properties_keepout_base.cpp
- Was: SRV_BRD_124

### Unplaced components report
- ID: REQ_BRD_210
- Statement: ticad shall list the components that are not yet placed on the board.
- Detail: KiCad off-board footprints shown via selection; Altium Components outside board; Allegro `Place > Manually` unplaced list and Unplaced report.
- Found in: KiCad partial; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: https://www.ema-eda.com/how-to-page/how-to-quick-place-components-on-the-pcb-with-orcad-x/
- Was: SRV_BRD_126

### Placement from unplaced list
- ID: REQ_BRD_211
- Statement: ticad shall let the user select and place components directly from the unplaced components list.
- Detail: KiCad off-board footprints shown via selection; Altium Components outside board; Allegro `Place > Manually` unplaced list and Unplaced report.
- Found in: KiCad partial; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: https://www.ema-eda.com/how-to-page/how-to-quick-place-components-on-the-pcb-with-orcad-x/
- Was: SRV_BRD_126

### Footprint net check
- ID: REQ_BRD_212
- Statement: ticad shall report each pad without a net and each pad with an unexpected net on placed footprints.
- Detail: KiCad DRC parity and library checks, footprint checker. Altium Component Links check. Allegro DBDoctor.
- Found in: KiCad yes; Altium partial; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: kicad:pcbnew/dialogs/dialog_footprint_checker.cpp
- Was: SRV_BRD_127

## Mechanical items

### Mounting holes
- ID: REQ_BRD_213
- Statement: ticad shall place mounting holes, plated or non-plated, with optional pad ring, rule area and net.
- Detail: KiCad mounting hole footprints (board-only, NPTH pads). Altium free pads/mechanical components. Allegro mechanical symbols / `Place > Manually > Mechanical Symbols`.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/footprint.h; kicad:pcbnew/padstack.h
- Was: SRV_BRD_128

### Fiducials
- ID: REQ_BRD_214
- Statement: ticad shall place global and local fiducials, each with a solder mask opening and a rule area.
- Detail: KiCad pad property `FIDUCIAL_GLBL` / `FIDUCIAL_LOCAL`. Altium fiducial components (Mechanical kind). Allegro fiducial symbols, FIDUCIAL property in placement output.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/padstack.h
- Was: SRV_BRD_129

### Fiducial flagging for assembly
- ID: REQ_BRD_215
- Statement: ticad shall flag fiducials in assembly outputs.
- Detail: KiCad pad property `FIDUCIAL_GLBL` / `FIDUCIAL_LOCAL`. Altium fiducial components (Mechanical kind). Allegro fiducial symbols, FIDUCIAL property in placement output.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/padstack.h
- Was: SRV_BRD_129

### Tooling holes
- ID: REQ_BRD_216
- Statement: ticad shall place non-plated tooling holes with defined diameters and positions and include them in drill and panel outputs.
- Detail: KiCad NPTH pads/footprints. Altium free holes. Allegro mechanical symbols and `Manufacture > NC`.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/padstack.h
- Was: SRV_BRD_130

### Test point placement
- ID: REQ_BRD_217
- Statement: ticad shall place test points on nets as a pad or a via.
- Detail: KiCad pad property `TESTPOINT` and IPC-D-356 export. Altium Testpoint styles/usage rules and Testpoint Manager. Allegro `Manufacture > Testprep` (auto testpoint generation).
- Found in: KiCad partial; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: kicad:pcbnew/padstack.h; kicad:pcbnew/tools/pcb_actions.cpp
- Was: SRV_BRD_131

### Test point flagging
- ID: REQ_BRD_218
- Statement: ticad shall let the user flag a pad as a test point.
- Detail: KiCad pad property `TESTPOINT` and IPC-D-356 export. Altium Testpoint styles/usage rules and Testpoint Manager. Allegro `Manufacture > Testprep` (auto testpoint generation).
- Found in: KiCad partial; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: kicad:pcbnew/padstack.h; kicad:pcbnew/tools/pcb_actions.cpp
- Was: SRV_BRD_131

### Test coverage and probe spacing report
- ID: REQ_BRD_219
- Statement: ticad shall report test point coverage and probe spacing.
- Detail: KiCad pad property `TESTPOINT` and IPC-D-356 export. Altium Testpoint styles/usage rules and Testpoint Manager. Allegro `Manufacture > Testprep` (auto testpoint generation).
- Found in: KiCad partial; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: kicad:pcbnew/padstack.h; kicad:pcbnew/tools/pcb_actions.cpp
- Was: SRV_BRD_131

### Automatic test point generation
- ID: REQ_BRD_220
- Statement: ticad shall assign or add a test point to each net automatically under user-set probe size, spacing and side constraints.
- Detail: Allegro Testprep Automatic. Altium Testpoint Manager (auto assign). KiCad: none.
- Found in: KiCad no; Altium yes; OrCAD X unknown; Allegro X yes
- Priority: could
- Sources: https://www.altium.com/documentation/altium-designer/pcb-testpoint-manager
- Was: SRV_BRD_132

### Radial and diameter dimensions
- ID: REQ_BRD_223
- Statement: ticad shall place radius and diameter dimensions.
- Detail: KiCad `radialDimension`, `centerDimension`, `leader`. Altium Radial, Diameter, Angular, Leader, Center dimensions. Allegro angular, radial, leader dimensions.
- Found in: KiCad partial; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: kicad:pcbnew/tools/pcb_actions.cpp
- Was: SRV_BRD_134

### Leader callouts
- ID: REQ_BRD_226
- Statement: ticad shall place leader dimensions with callout text.
- Detail: KiCad `radialDimension`, `centerDimension`, `leader`. Altium Radial, Diameter, Angular, Leader, Center dimensions. Allegro angular, radial, leader dimensions.
- Found in: KiCad partial; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: kicad:pcbnew/tools/pcb_actions.cpp
- Was: SRV_BRD_134

### Object-to-object measurement
- ID: REQ_BRD_229
- Statement: ticad shall measure the distance between two objects edge-to-edge and centre-to-centre.
- Detail: KiCad measure tool. Altium `Reports » Measure Distance / Measure Primitives`. Allegro `Display > Measure`.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/tools/pcb_viewer_tools.cpp
- Was: SRV_BRD_136

### Fabrication notes and drawings
- ID: REQ_BRD_230
- Statement: ticad shall place text, text boxes, tables and graphics on mechanical and documentation layers.
- Detail: KiCad `text`, `textbox`, `drawTable`. Altium strings, text frames. Allegro text and drafting on Manufacturing subclasses.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: kicad:pcbnew/tools/pcb_actions.cpp
- Was: SRV_BRD_137

### Reference points
- ID: REQ_BRD_231
- Statement: ticad shall place named reference points usable for snapping, dimensioning and as placement anchors.
- Detail: KiCad `InteractiveDrawing.placePoint` (PCB point objects). Allegro datum points. Altium snap points / origin markers.
- Found in: KiCad yes; Altium partial; OrCAD X unknown; Allegro X yes
- Priority: could
- Sources: kicad:pcbnew/tools/pcb_actions.cpp
- Was: SRV_BRD_138

### Barcodes
- ID: REQ_BRD_232
- Statement: ticad shall place barcodes and QR codes on silkscreen or copper layers.
- Detail: KiCad `InteractiveDrawing.barcode`, import graphics. Altium Barcode in text objects, logo import. Allegro logo import (`File > Import > Logo`).
- Found in: KiCad yes; Altium yes; OrCAD X unknown; Allegro X partial
- Priority: could
- Sources: kicad:pcbnew/tools/pcb_actions.cpp
- Was: SRV_BRD_139

### Logo import
- ID: REQ_BRD_233
- Statement: ticad shall place imported logos on silkscreen or copper layers.
- Detail: KiCad `InteractiveDrawing.barcode`, import graphics. Altium Barcode in text objects, logo import. Allegro logo import (`File > Import > Logo`).
- Found in: KiCad yes; Altium yes; OrCAD X unknown; Allegro X partial
- Priority: could
- Sources: kicad:pcbnew/tools/pcb_actions.cpp
- Was: SRV_BRD_139

