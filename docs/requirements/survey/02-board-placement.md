# 02 - Board setup, mechanical definition and component placement

Scope: board outline and mechanical definition, rigid-flex, layer stack, board/design setup, component placement and placement automation, rooms and keep-outs, groups/arrays/reuse, footprint update and swapping, variants, placement checking, mechanical items.

Survey notes:
- KiCad paths are relative to `/home/tom/dev/ticad/third_party/kicad` (KiCad 10 development source). Action IDs are from `pcbnew/tools/pcb_actions.cpp` (`pcbnew.<Tool>.<action>`) and `common/tool/actions.cpp` (`common.<Tool>.<action>`).
- Altium Designer pages are the current unversioned altium.com documentation.
- Cadence's full OrCAD X / Allegro X user guides are login-gated or delivered as embedded flipbooks that cannot be fetched. Cadence ratings are therefore based on public Cadence blogs, community answers from Cadence staff, EMA (Cadence channel partner) how-to pages, and long-standing documented command names (e.g. `Place > Quickplace`, `Setup > Cross-section`). Where neither confirmed, the rating is "unknown". OrCAD X is rated on OrCAD X Professional (PCB Editor plus Presto); features that are Allegro-only options (High-Speed, Miniaturization, Productivity) are marked "unknown" or "no" for OrCAD X.

Common source shorthands used below (full URLs):
- [A-ADV] https://www.altium.com/documentation/altium-designer/pcb/placing-components/advanced-tools
- [A-COMP] https://www.altium.com/documentation/altium-designer/pcb/placing-components
- [A-LSM] https://www.altium.com/documentation/altium-designer/pcb/defining-layer-stack
- [A-SHAPE] https://www.altium.com/documentation/altium-designer/defining-board-shape
- [A-RF] https://www.altium.com/documentation/altium-designer/pcb/rigid-flex-design/standard
- [A-GRID] https://www.altium.com/documentation/altium-designer/pcb/grids-guides
- [A-ROOM] https://www.altium.com/documentation/altium-designer/working-with-rooms
- [A-REUSE] https://www.altium.com/documentation/altium-designer/snippets-panel
- [A-EMB] https://www.altium.com/documentation/altium-designer/pcb/embedded-components
- [A-CC] https://www.altium.com/documentation/altium-designer/pcb-placement-rule-component-clearance
- [A-HGT] https://www.altium.com/documentation/knowledge-base/altium-designer/understanding-component-height-vs-3d-body-height-in-altium-designer
- [A-DXF] https://www.altium.com/documentation/knowledge-base/altium-designer/import-a-mechanical-outline-to-pcb
- [A-MC] https://resources.altium.com/p/how-to-simplify-your-circuit-replication-with-multi-channel-design
- [C-QP] https://www.ema-eda.com/how-to-page/how-to-quick-place-components-on-the-pcb-with-orcad-x/
- [C-ALIGN] https://resources.pcb.cadence.com/blog/2024-use-the-orcad-x-align-components-feature-for-better-assemblies
- [C-XSEL] https://resources.pcb.cadence.com/blog/2024-cross-select-components-in-orcad-x
- [C-REP] https://community.cadence.com/cadence_blogs_8/b/pcb/posts/place-replicate-to-increase-ip-reuse-and-decrease-design-time
- [C-COPY] https://community.cadence.com/cadence_technology_forums/pcb-design/f/allegro-x-pcb-editor/64662/how-to-copy-a-part-of-design
- [C-DXF] https://www.ema-eda.com/how-to-page/how-to-create-a-board-outline-from-a-dxf-in-orcad-x/
- [C-IDX] https://www.ema-eda.com/how-to-page/how-to-import-a-board-outline-from-an-idx-file-with-orcad-x-presto/
- [C-MCADFMT] https://community.cadence.com/cadence_technology_forums/pcb-design/f/allegro-x-pcb-editor/57937/understanding-mechanical-data-exchange-formats
- [C-MCADX] https://www.ema-eda.com/how-to-page/how-to-seamlessly-collaborate-between-mcad-and-ecad-with-mcadx/
- [C-FLEX] https://community.cadence.com/cadence_blogs_8/b/pcb/posts/understanding-advanced-flex-and-rigid-flex-design-support-in-allegro-17-2-2016
- [C-BEND] https://community.cadence.com/cadence_blogs_8/b/pcb/posts/bend-flex-boards
- [C-PRESTO08] https://resources.pcb.cadence.com/orcad-x-presto-user-guide/08-creating-zones-and-bends-for-rigid-flex-design-in-orcad-x-presto
- [C-XSEC] https://community.cadence.com/cadence_blogs_8/b/pcb/posts/why-move-up-to-allegro-17-2-2016-so-how-does-your-design-stack-up-reason-5-of-10
- [C-MAT] https://community.cadence.com/cadence_blogs_8/b/pcb/posts/single-material-file
- [C-DFA] https://community.cadence.com/cadence_technology_forums/pcb-design/f/allegro-x-pcb-editor/37828/package-to-package-spacing
- [C-HGT] https://community.cadence.com/cadence_technology_forums/pcb-design/f/allegro-x-pcb-editor/63473/height-zone-check
- [C-KO] https://community.cadence.com/cadence_technology_forums/orcadx/f/orcad-x-presto-pcb/58546/how-to-create-keepout-shapes-and-define-constraint-regions
- [C-ZONE] https://community.cadence.com/cadence_technology_forums/pcb-design/f/allegro-x-pcb-editor/58662/how-to-enable-the-zone-adherence-checks-for-component-placement
- [C-ROOMS] https://www.ema-eda.com/ema-resources/how-to-page/how-to-configure-constraints-for-x-ai/
- [C-241] https://community.cadence.com/cadence_blogs_8/b/pcb/posts/cadence-orcad-x-and-allegro-x-24-1-is-now-available
- [C-3DX] https://community.cadence.com/cadence_technology_forums/pcb-design/f/allegro-x-pcb-editor/66142/add-collision-detection-and-ability-to-xy-snap-to-faces-to-3dx

---

## Board outline and mechanical definition

### Draw board outline from primitives
- Statement: The editor shall let the user define the board outline by drawing lines, arcs, circles, rectangles, polygons and Bezier curves on a dedicated board-edge layer, and shall treat any closed contour set as the board shape.
- Detail: KiCad draws on the `Edge.Cuts` layer with the normal drawing tools (`InteractiveDrawing.line/arc/rectangle/circle/graphicPolygon/bezier`). Altium uses `Design » Board Shape » Redefine Board Shape` / Board Planning Mode. Allegro/OrCAD X use the Design_Outline (Board Geometry) class, `Setup > Outlines > Board Outline`.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: pcbnew/tools/pcb_actions.cpp; pcbnew/tools/drawing_tool.cpp; [A-SHAPE]; [C-DXF]

### Define outline from selected objects
- Statement: The editor shall create or replace the board outline from a user selection of existing graphic objects that form a closed contour.
- Detail: Altium `Design » Board Shape » Define Board Shape from Selected Objects` (traces centreline or outer edge). OrCAD X / Allegro `Shape > Create Shape from Lines` after DXF import. KiCad achieves it by changing the layer of selected shapes to `Edge.Cuts` (no dedicated command).
- Found in: KiCad partial; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: [A-SHAPE]; [A-RF]; [C-DXF]

### Edit outline vertices
- Statement: The editor shall allow interactive editing of the outline's vertices and edges (move, add, delete vertex; move edge; convert segment to arc).
- Detail: KiCad point editor (`PointEditor.removeCorner`, `InteractiveEdit.editVertices`, `moveCorner`, `moveMidpoint`). Altium `Design » Edit Board Shape`. Allegro uses `Edit > Vertex`, `Shape > Edit Boundary`.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: pcbnew/tools/pcb_point_editor.cpp; pcbnew/tools/pcb_actions.cpp; [A-RF]

### Board outline validation
- Statement: The editor shall detect and report outlines that are not closed, self-intersect, or contain overlapping/duplicate segments, and identify the offending location.
- Detail: KiCad DRC "Board outline/edge cuts malformed" with chaining epsilon (`DEFAULT_CHAINING_EPSILON_MM`), shown by DRC and 3D viewer. Altium shape definition fails when tracing cannot close; Allegro reports via DRC/outline checks.
- Found in: KiCad yes; Altium partial; OrCAD X unknown; Allegro X unknown
- Priority: must
- Sources: pcbnew/board.h; pcbnew/drc/; [A-RF]

### Internal cut-outs and slots
- Statement: The editor shall support internal cut-outs of arbitrary shape and routed slots (including plated and non-plated slot holes) inside the board outline.
- Detail: KiCad treats inner closed Edge.Cuts contours as cut-outs and supports oval/slot pads. Altium uses board cutout regions (Region kind = Board Cutout) and slot holes. Allegro uses `Setup > Outlines > Board Outline` cutout option and slotted padstacks.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: pcbnew/padstack.h; [A-SHAPE]; [A-RF]

### Rounded, chamfered and dog-bone corners
- Statement: The editor shall be able to fillet or chamfer selected outline corners with a user-specified radius or distance, and to add dog-bone relief to internal corners for routed slots.
- Detail: KiCad `InteractiveEdit.filletLines`, `chamferLines`, `dogboneCorners`. Altium polygon edit and board shape edit support arcs; Allegro board outline dialog has corner fillet/chamfer options and `Manufacture > Drafting > Fillet/Chamfer`.
- Found in: KiCad yes; Altium partial; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: pcbnew/tools/pcb_actions.cpp; pcbnew/tools/item_modification_routine.cpp

### Boolean operations on outline shapes
- Statement: The editor shall provide union, subtraction and intersection of selected closed shapes to build complex outlines and cut-outs.
- Detail: KiCad `InteractiveEdit.mergePolygons`, `subtractPolygons`, `intersectPolygons`, `healShapes`, `extendLines`. Altium/Allegro rely on shape editing and composite shape commands; boolean shape merge exists in Allegro shape editing (`Shape > Merge Shapes`).
- Found in: KiCad yes; Altium partial; OrCAD X partial; Allegro X partial
- Priority: should
- Sources: pcbnew/tools/pcb_actions.cpp; pcbnew/tools/item_modification_routine.cpp

### Import outline from DXF/DWG/SVG
- Statement: The editor shall import 2D mechanical drawings (DXF, DWG, SVG) with unit, scale, origin offset and source-layer to board-layer mapping, so imported geometry can become the board outline or other mechanical features.
- Detail: KiCad `Import Graphics` dialog (DXF, SVG; layer, scale, offset, place interactively). Altium `File » Import » DXF/DWG` with layer mapping. OrCAD X/Allegro `File > Import > MCAD > DXF` with layer conversion file.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: pcbnew/dialogs/dialog_import_graphics.cpp; pcbnew/import_gfx/; [A-DXF]; [C-DXF]

### Import outline and mechanical data via IDF/IDX
- Statement: The editor shall import board outline, cut-outs, keep-outs, mounting holes and fixed component positions from IDF 3.0/4.0 and IDX (ProSTEP EDMD) files.
- Detail: Allegro/OrCAD X `File > Import > IDF/IDX` and the IDX Flow Manager (maps BoardOutline, keepins/keepouts). Altium uses MCAD CoDesigner instead of file IDF import for this flow. KiCad exports IDF/STEP but has no IDF/IDX outline import.
- Found in: KiCad no; Altium partial; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: [C-IDX]; [C-MCADFMT]; pcbnew/exporters/ (export only)

### Bidirectional ECAD-MCAD collaboration
- Statement: The editor shall support incremental bidirectional exchange of board shape, cut-outs, component positions and keep-outs with MCAD tools, presenting changes for accept/reject.
- Detail: Altium MCAD CoDesigner (SOLIDWORKS, Creo, Inventor, NX, Fusion). Allegro X MCADx / IDX incremental exchange (`Tools > MCADX Collaboration`). KiCad has only one-way STEP export.
- Found in: KiCad no; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: [C-MCADX]; [C-IDX]; [A-HGT]

### Board shape from 3D body
- Statement: The editor shall define the board shape from a selected face of an imported 3D (STEP) model of the board blank.
- Detail: Altium `Design » Board Shape » Define Board Shape from 3D body`. Not found in KiCad or Cadence public docs.
- Found in: KiCad no; Altium yes; OrCAD X unknown; Allegro X unknown
- Priority: could
- Sources: [A-SHAPE]

### Multiple board outlines and sub-boards
- Statement: The editor shall allow more than one disjoint board region in one design and correctly treat each as a separate board body for DRC, 3D and fabrication output.
- Detail: KiCad accepts multiple disjoint Edge.Cuts outlines (used for panels). Altium supports board regions and multi-board via separate projects; Allegro supports multiple outlines in panels.
- Found in: KiCad yes; Altium partial; OrCAD X unknown; Allegro X partial
- Priority: should
- Sources: pcbnew/board.h; [A-RF]

### Plated board edge and edge connector options
- Statement: The editor shall record board-finish attributes including plated board edges/castellations and edge-card connector bevelling, and pass them to fabrication outputs.
- Detail: KiCad Board Setup `Board Finish` panel: plated board edge, copper finish, edge card connectors (None/Yes/Yes, bevelled). Castellated pad property. Altium uses layer stack surface finish and edge plating via board region properties.
- Found in: KiCad yes; Altium partial; OrCAD X unknown; Allegro X partial
- Priority: should
- Sources: pcbnew/board_stackup_manager/panel_board_finish.cpp; pcbnew/padstack.h (PAD_PROP::CASTELLATED)

### Board outline to 3D and outline clearance
- Statement: The editor shall enforce a user-defined minimum copper-to-board-edge clearance against the outline, cut-outs and slots.
- Detail: KiCad `edge_clearance` constraint (Board Setup Constraints). Altium Board Outline Clearance rule. Allegro route keepin / `Setup > Areas > Route Keepin` and DFM outline checks.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: pcbnew/drc/drc_rule_parser.cpp; pcbnew/dialogs/panel_setup_constraints.cpp

### Reference images for tracing
- Statement: The editor shall allow placing a scaled, positioned reference image (bitmap) as a non-plotting underlay to trace mechanical outlines.
- Detail: KiCad `InteractiveDrawing.placeReferenceImage`. Altium/Cadence: no equivalent found in public docs.
- Found in: KiCad yes; Altium unknown; OrCAD X unknown; Allegro X unknown
- Priority: could
- Sources: pcbnew/tools/pcb_actions.cpp

## Rigid-flex

### Board regions with per-region stackups
- Statement: The editor shall let the user split the board into named regions (zones) and assign each region its own layer substack (rigid or flex).
- Detail: Altium Rigid-Flex: substacks in Layer Stack Manager (`Is Flex`), `Design » Define Split Line` in Board Planning Mode; Advanced Rigid-Flex mode (regions defined by adjacent edges, branches). Allegro/OrCAD X: zones with per-zone cross-sections, dynamic zone-aware placement; Presto chapter "Creating Zones and Bends". KiCad has no rigid-flex support.
- Found in: KiCad no; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: [A-RF]; [A-LSM]; [C-FLEX]; [C-PRESTO08]

### Bend lines with radius, angle and fold order
- Statement: The editor shall support bend lines in flex regions with bend angle, bend radius and fold sequence, and fold/unfold the board in 3D.
- Detail: Altium `Design » Define Bending Line` (Bending Angle, Radius, Fold Index) and 3D fold. Allegro Bend Editor defines bend line as centre of the bend zone arc and bend area keepouts. Presto: bends chapter.
- Found in: KiCad no; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: [A-RF]; [C-BEND]; [C-PRESTO08]

### Coverlay, stiffener and flex-specific layers
- Statement: The editor shall support flex-specific materials and layer types (coverlay, stiffener, adhesive, bend-area, PSA) defined per region and output to fabrication.
- Detail: Altium Solder Mask/Coverlay layer type and coverlay on flex regions. Allegro: coverlay, stiffener and bend area classes with inter-layer checks (coverlay-to-pad, stiffener-to-bend).
- Found in: KiCad no; Altium yes; OrCAD X unknown; Allegro X yes
- Priority: should
- Sources: [A-LSM]; [C-FLEX]

### Rigid-flex inter-layer and bend-area checks
- Statement: The editor shall check flex-specific rules such as vias/components in bend areas, coverlay-to-pad, stiffener-to-bend, and track-direction across bends.
- Detail: Allegro in-design inter-layer checks (bend area to via/component, stiffener to bend area, coverlay to pad). Altium has rigid-flex region checks in 3D and DRC for components in bend areas via rules.
- Found in: KiCad no; Altium partial; OrCAD X unknown; Allegro X yes
- Priority: could
- Sources: https://iconnect007.com/article/97787/cadence-paper-automating-interlayer-indesign-checks-in-rigidflex-pcbs/97790/pcb?page=1; [C-FLEX]

### Zone-aware placement in rigid-flex
- Statement: When a component is moved between rigid and flex regions, the editor shall automatically map it to the correct physical outer layer of the destination region.
- Detail: Allegro "dynamic zone-aware placement" moves parts to the database layer that is the flex outer layer; zone adherence check for placement.
- Found in: KiCad no; Altium partial; OrCAD X unknown; Allegro X yes
- Priority: could
- Sources: [C-FLEX]; [C-ZONE]

## Layer stack manager

### Copper layer count and layer types
- Statement: The editor shall support configurable copper layer counts from 1 to at least 32 and allow each copper layer to be typed (signal, plane, mixed, jumper).
- Detail: KiCad stackup panel: 1-32 copper layers; layer types `LT_SIGNAL/POWER/MIXED/JUMPER`. Altium: up to 128 signal and 16 plane layers; types Signal, Internal Plane. Allegro cross-section: Conductor/Plane.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: pcbnew/board.h (LAYER_T); pcbnew/board_stackup_manager/panel_board_stackup.cpp; [A-LSM]

### User layer naming
- Statement: The editor shall allow user names for every layer while keeping stable internal IDs, and use the names throughout UI and outputs.
- Detail: KiCad Board Setup `Board Editor Layers` panel (rename copper and user layers). Altium Layer Name. Allegro subclass names.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: pcbnew/dialogs/panel_setup_layers.cpp; [A-LSM]

### Dielectric and non-copper layers in stackup
- Statement: The stackup shall model dielectric (core, prepreg), solder mask, silkscreen, paste and surface finish layers with thickness, material, colour, Dk and loss tangent.
- Detail: KiCad stackup columns Layer, Type, Material, Thickness, Color, Epsilon R, Loss Tan; add/remove dielectric sublayers. Altium: Dk, Df, frequency, resin, Tg, roughness model. Allegro Cross-section Editor columns.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: pcbnew/board_stackup_manager/panel_board_stackup_base.cpp; [A-LSM]; [C-XSEC]

### Materials library
- Statement: The editor shall provide an editable materials library (dielectrics, copper weights, mask) with frequency-dependent properties that can be selected into the stackup.
- Detail: KiCad `Dielectric list manager` with predefined materials (FR4, PTFE, polyimide, etc.). Altium `Tools » Material Library` with manufacturer data. Allegro Material Editor (`material.cmx`, replaces materials.dat), shared with Sigrity.
- Found in: KiCad partial; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: pcbnew/board_stackup_manager/dialog_dielectric_list_manager.cpp; pcbnew/board_stackup_manager/stackup_predefined_prms.cpp; [A-LSM]; [C-MAT]

### Board thickness calculation and adjustment
- Statement: The editor shall compute total board thickness from the stackup and offer to adjust dielectric thicknesses to meet a target thickness.
- Detail: KiCad "Board thickness from stackup" and `Adjust Dielectric Thickness`. Altium shows total thickness and `.Total_Thickness` special string. Allegro cross-section totals.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: pcbnew/board_stackup_manager/panel_board_stackup.cpp; [A-LSM]

### Stack symmetry
- Statement: The editor shall be able to enforce or check stackup symmetry about the centre and mirror edits to the symmetric layer.
- Detail: Altium `Stack Symmetry` option with mirror. KiCad and Cadence: not found.
- Found in: KiCad no; Altium yes; OrCAD X unknown; Allegro X unknown
- Priority: could
- Sources: [A-LSM]

### Impedance profiles in the stackup
- Statement: The stackup editor shall define named impedance profiles (single-ended, differential, microstrip, stripline, coplanar) per layer with reference layers, and calculate the required trace width/gap with a field solver.
- Detail: Altium Impedance tab (Top Ref/Bottom Ref, Etch, Trace Gap), profiles selectable in width rules. Allegro cross-section editor has a 2D field solver and impedance columns. KiCad has an "Impedance controlled" flag and a standalone calculator only; KiCad 10 adds tuning profiles in Board Setup but not stackup-coupled impedance solving.
- Found in: KiCad partial; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: pcbnew/board_stackup_manager/panel_board_stackup_base.cpp; pcbnew/dialogs/panel_setup_tuning_profiles.cpp; [A-LSM]; [C-XSEC]

### Via spans (blind, buried, micro, skip)
- Statement: The stackup editor shall define the allowed via layer spans, including through, blind, buried, microvia and stacked/staggered microvia spans, and restrict via placement to them.
- Detail: Altium `Via Types` tab (Thru/Blind/Buried, µVia, mirror). KiCad supports through, blind/buried and microvia via types with any start/end layer (no span table). Allegro defines via spans through padstacks and `Setup > B/B Via Definitions`.
- Found in: KiCad partial; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: pcbnew/pcb_track.h; [A-LSM]

### Back-drill definition
- Statement: The editor shall support back-drilling of via and pad stubs, with spans or per-object settings (from top, bottom or both, must-not-cut layer, depth), and generate back-drill outputs.
- Detail: KiCad 10 padstack `BACKDRILL_MODE` (NO/BOTTOM/TOP/BOTH) and `POST_MACHINING_PROPS` (counterbore/countersink). Altium `Back Drills` tab (first/last layer, mirror). Allegro `Manufacture > NC > Backdrill Setup and Analysis` (High-Speed option).
- Found in: KiCad yes; Altium yes; OrCAD X unknown; Allegro X yes
- Priority: should
- Sources: pcbnew/padstack.h; pcbnew/dialogs/dialog_track_via_properties_base.h; [A-LSM]

### Counterbore and countersink holes
- Statement: The editor shall support counterbored and countersunk holes with diameter, depth and angle, and include them in drill/fabrication output and 3D.
- Detail: KiCad 10 `PAD_DRILL_POST_MACHINING_MODE` (counterbore/countersink). Altium pad countersink/counterbore properties. Allegro: unknown.
- Found in: KiCad yes; Altium yes; OrCAD X unknown; Allegro X unknown
- Priority: could
- Sources: pcbnew/padstack.h

### Embedded components and cavities
- Statement: The editor shall allow components to be placed on internal layers in cavities, with cavity height, orientation (up/down) per layer, and corresponding fabrication data.
- Detail: Altium: cavity regions in footprint (Kind=Cavity, Cavity Height), layer Orientation in LSM, managed stacks. Allegro embedded component support (Miniaturization option) with DRC. KiCad: not supported.
- Found in: KiCad no; Altium yes; OrCAD X unknown; Allegro X yes
- Priority: could
- Sources: [A-EMB]; https://community.cadence.com/cadence_blogs_8/b/pcb/posts/whats-new-in-allegro-x-pcb-editor-in-release-231

### Copper weight, roughness and plating parameters
- Statement: The stackup shall record per-layer copper weight/thickness, surface roughness model and via plating thickness for use by impedance and analysis tools.
- Detail: Altium: Weight, Surface Roughness (model type, factor), Copper Resistance, Via Plating Thickness. Allegro: conductivity, roughness in cross-section. KiCad: thickness only.
- Found in: KiCad partial; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: [A-LSM]; pcbnew/board_stackup_manager/board_stackup.h

### Stackup templates, import and export
- Statement: The editor shall save and load stackups as templates/files and export the stackup as a table (CSV/clipboard) and to fabrication formats (IPC-2581, ODB++).
- Detail: Altium Presets, Stackup Templates, Load/Save `.stackup`, Export CSV, Simbeor export. KiCad `Export to Clipboard`, stackup in IPC-2581/ODB++ and Gerber job file. Allegro cross-section import/export (XML) and IPC-2581.
- Found in: KiCad partial; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: pcbnew/board_stackup_manager/panel_board_stackup.cpp; [A-LSM]

### Stackup table on the board
- Statement: The editor shall place an auto-updating stackup table and board characteristics table as drawing objects on the board.
- Detail: KiCad `InteractiveDrawing.placeStackup`, `placeCharacteristics`. Altium Layer Stack Table object and Drill Table. Allegro cross-section chart (`Manufacture > Cross Section Chart`).
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: pcbnew/tools/pcb_actions.cpp; [A-LSM]; https://community.cadence.com/cadence_technology_forums/pcb-design/f/allegro-x-pcb-editor/51537/cross-section-chart-and-table

### Stackup visualisation
- Statement: The stackup editor shall show a 2D/3D cross-section preview of the stack including via spans.
- Detail: Altium Layerstack Visualizer (2D/3D). Allegro cross-section preview. KiCad: tabular only.
- Found in: KiCad no; Altium yes; OrCAD X unknown; Allegro X partial
- Priority: could
- Sources: [A-LSM]

### Mechanical/user layers with types and pairs
- Statement: The editor shall provide an extensible set of named mechanical/user layers with assignable functions (assembly, courtyard, fabrication, dimensions, keep-out, board outline) and front/back layer pairing that swaps on flip.
- Detail: KiCad `Add User Defined Layer...`, User.1..n with types (front/back/auxiliary), F./B. layer pairs. Altium unlimited mechanical layers with Layer Type and layer pairs. Allegro classes/subclasses.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: pcbnew/dialogs/panel_setup_layers.cpp; [A-LSM]

### Swap/remap layers
- Statement: The editor shall move all content from one layer to another, or swap content between layers, in one operation.
- Detail: KiCad `GlobalEdit.swapLayers` (Swap Layers dialog). Altium layer move in LSM retains objects. Allegro `Edit > Change` by subclass / `Tools > Layer Swap`.
- Found in: KiCad yes; Altium partial; OrCAD X unknown; Allegro X partial
- Priority: should
- Sources: pcbnew/dialogs/dialog_swap_layers.cpp

### Single-sided and odd-layer boards
- Statement: The editor shall support single-layer boards (copper on one side only), including correct mask/silk handling and output.
- Detail: KiCad 1-layer option (9+). Altium single-layer stack by removing top or bottom. Allegro supports single-layer boards.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: pcbnew/board_stackup_manager/panel_board_stackup_base.cpp; [A-LSM]

## Board and design setup

### Central board setup dialog
- Statement: The editor shall provide a single board setup dialog covering stackup, layers, text/graphics defaults, constraints, net classes, mask/paste, track/via presets, design rules and formatting.
- Detail: KiCad `EditorControl.boardSetup` (Board Setup with panels: Layers, Stackup, Board Finish, Mask & Paste, Text & Graphics, Dimensions, Zones, Constraints, Pre-defined Sizes, Teardrops, Tuning, Net Classes, Custom Rules, Violation Severity). Altium Board Options + Properties panel + LSM + Rules editor. Allegro `Setup > Design Parameters` plus Constraint Manager and Cross-section.
- Found in: KiCad yes; Altium partial; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: pcbnew/dialogs/dialog_board_setup.cpp; [A-GRID]

### Board extents and units
- Statement: The editor shall define drawing extents/sheet size, display units (mm, mil, inch) and precision, switchable at any time without changing stored geometry.
- Detail: KiCad page settings and units toggle. Altium Properties panel (units, sheet). Allegro `Setup > Design Parameters > Design` (user units, accuracy, extents).
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: pcbnew/dialogs/dialog_board_setup.cpp

### Origins (absolute, user, drill/placement)
- Statement: The editor shall support a fixed absolute origin plus user-settable grid origin, local/relative origin and drill/place (auxiliary) origin used for outputs.
- Detail: KiCad `common.Control.gridSetOrigin/gridResetOrigin`, `EditorControl.drillSetOrigin/drillResetOrigin`, local origin (space bar). Altium `Edit » Origin » Set`. Allegro `Setup > Change Drawing Origin`, datums.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: common/tool/actions.cpp; pcbnew/tools/pcb_actions.cpp; pcbnew/dialogs/panel_pcbnew_display_origin.cpp

### Multiple grids and grid presets
- Statement: The editor shall offer user-defined grid presets with fast switching, independent X/Y spacing, and separate grids per object type (components, routing, vias, text, graphics).
- Detail: KiCad grid list, fast grid 1/2, grid overrides for connected items, wires, vias, text, graphics (`common.Control.gridPreset`, `toggleGridOverrides`). Altium Grid Manager with object-purpose (Comp) grids and priorities, `.PCBGrid` export. Allegro `Setup > Grids` per-layer etch/non-etch grids.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: common/dialogs/panel_grid_settings.cpp; common/tool/actions.cpp; [A-GRID]

### Local and polar grids
- Statement: The editor shall support local Cartesian grids over a region (with rotation) and polar grids with origin, angular step and radial step.
- Detail: Altium Grid Manager: local Cartesian and Polar Grid Editor (origin, angular range). Allegro supports angular placement via `Place > Polar`/datum; KiCad has no polar grid (polar coordinates in dialogs only).
- Found in: KiCad partial; Altium yes; OrCAD X unknown; Allegro X partial
- Priority: could
- Sources: [A-GRID]; pcbnew/dialogs/dialog_position_relative_base.cpp

### Default track widths, via sizes and diff pair presets
- Statement: The editor shall store lists of predefined track widths, via sizes and differential-pair dimensions selectable during routing.
- Detail: KiCad Board Setup `Pre-defined Sizes` (tracks, vias, diff pairs). Altium width/via rules preferred values and favourite widths. Allegro Constraint Manager physical CSets.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: pcbnew/dialogs/panel_setup_tracks_and_vias.cpp

### Text and graphics defaults per layer class
- Statement: The editor shall define default line width, text size, thickness, italic and keep-upright per layer class (silk, copper, edge, courtyard, fab, other).
- Detail: KiCad `Text & Graphics` panel per layer class. Altium Preferences PCB Defaults. Allegro `Setup > Design Parameters > Text` (text blocks).
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: pcbnew/dialogs/panel_setup_text_and_graphics.cpp

### Dimension defaults
- Statement: The editor shall define default dimension styles (units, precision, prefix/suffix, arrow size, text position, extension line offsets).
- Detail: KiCad `Dimensions` setup panel. Altium dimension defaults in Preferences. Allegro Dimension Environment parameters.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: pcbnew/dialogs/panel_setup_dimensions.cpp

### Solder mask and paste global settings
- Statement: The editor shall set board-level solder mask expansion, minimum mask web, mask-to-copper clearance, paste absolute/relative clearance and via tenting (front/back), overridable per footprint and pad.
- Detail: KiCad `Mask & Paste` panel (expansion, min web width, mask-to-copper clearance, bridged apertures, tent vias front/back, paste clearance/relative). Altium Solder Mask Expansion and Paste Mask Expansion rules, tenting. Allegro padstack mask/paste definitions and DFM rules.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: pcbnew/dialogs/panel_setup_mask_and_paste.cpp

### Zone/plane defaults
- Statement: The editor shall define default copper zone properties (clearance, minimum width, thermal relief, fill mode, hatch) applied to new zones.
- Detail: KiCad `Zones` setup panel and hatch offset panel. Altium Polygon defaults and Plane rules. Allegro `Shape > Global Dynamic Params`.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: pcbnew/dialogs/panel_setup_zones.cpp; pcbnew/dialogs/panel_setup_zone_hatch_offsets.cpp

### Board and project text variables
- Statement: The editor shall support board-level text variables/special strings (title, revision, date, board thickness, layer name) substituted in text on the board.
- Detail: KiCad text variables (project) and `${LAYER}` etc. Altium special strings (`.Total_Thickness`, `.Layer_Name`). Allegro uses text parameters and drawing title blocks.
- Found in: KiCad yes; Altium yes; OrCAD X partial; Allegro X partial
- Priority: should
- Sources: pcbnew/dialogs/panel_setup_formatting.cpp; [A-LSM]

### Import settings from another board
- Statement: The editor shall import selected setup categories (layers, stackup, rules, net classes, defaults) from another design file.
- Detail: KiCad `Import Settings from Another Board` dialog. Altium imports rules and stackup separately. Allegro `File > Import > Techfile` and `Tools > Technology File`.
- Found in: KiCad yes; Altium partial; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: pcbnew/dialogs/dialog_import_settings.cpp

### Board templates
- Statement: The editor shall create new boards from templates containing outline, stackup, layers, rules, title block and mechanical features.
- Detail: KiCad project templates. Altium Board templates/Workspace templates. Allegro `.brd` seed files and technology files.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: https://docs.kicad.org/ (project templates); [A-LSM]

### Angle snap and placement rotation step
- Statement: The editor shall let the user set the default rotation increment and angle-snapping mode for placement and graphics.
- Detail: KiCad rotation angle setting and `EditorControl.angleSnapModeChanged`. Altium Rotation Step in Preferences. Allegro `Setup > Design Parameters > Mirror/Rotation`.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: pcbnew/tools/pcb_actions.cpp

## Interactive component placement

### Place component from library or netlist
- Statement: The editor shall place footprints from the library, from a pending netlist/ECO list, or by reference designator search, attaching them to the cursor for interactive positioning.
- Detail: KiCad `EditorControl.placeFootprint`, footprint chooser, `InteractiveEdit.FindMove` (find and move by reference). Altium Components panel drag, `Edit » Move » Component` (Choose Component dialog: Jump to/Move to cursor). Allegro `Place > Manually` (Placement List by refdes/part/symbol). Presto ECO placement.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: pcbnew/tools/pcb_actions.cpp; [A-ADV]; [C-QP]

### Move with reference point and exact move
- Statement: The editor shall move selections by dragging (with choice of anchor/reference point) or by an exact absolute or relative offset entered numerically (Cartesian or polar).
- Detail: KiCad `InteractiveMove.move`, `moveWithReference`, `InteractiveEdit.moveExact`, `PositionRelative.positionRelative` (relative to item, grid or local origin, polar). Altium Properties panel X/Y and `Edit » Move » Move Selection by X, Y`. Allegro `Move` with point options and `ix/iy` command-line coordinates.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: pcbnew/tools/pcb_actions.cpp; pcbnew/tools/position_relative_tool.cpp; [A-COMP]

### Move individually
- Statement: The editor shall move each item of a multi-selection one after another in a single command.
- Detail: KiCad `InteractiveMove.moveIndividually`. Altium Reposition Selected Components (in selection order). Allegro `Place > Manually` sequential placement.
- Found in: KiCad yes; Altium yes; OrCAD X partial; Allegro X yes
- Priority: should
- Sources: pcbnew/tools/pcb_actions.cpp; [A-ADV]

### Rotate by any angle
- Statement: The editor shall rotate selected components by the configured increment or an arbitrary entered angle, about the component origin or a selection centre.
- Detail: KiCad `rotateCw/rotateCcw`, properties dialog angle. Altium Spacebar/Shift+Spacebar and Rotation field; `Tools » Optimize Component Rotation`. Allegro `Edit > Spin`, rotation in Placement mode.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: pcbnew/tools/pcb_actions.cpp; [A-COMP]

### Flip component to the opposite side
- Statement: The editor shall flip components to the opposite board side, mirroring geometry and remapping all paired layers, with a configurable flip axis.
- Detail: KiCad `InteractiveEdit.flip` (left/right or top/bottom flip preference). Altium Layer property / L key while dragging. Allegro `Edit > Mirror` / `Place > Mirror`.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: pcbnew/tools/pcb_actions.cpp; [A-COMP]

### Swap positions of components
- Statement: The editor shall swap the positions (and orientations, sides) of two or more selected components.
- Detail: KiCad `InteractiveEdit.swap`. Altium `Swap Components`. Allegro `Place > Swap > Components`.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: pcbnew/tools/pcb_actions.cpp; [A-ADV]

### Align and distribute
- Statement: The editor shall align selected components on left/right/top/bottom/centre lines and distribute them by equal centre spacing or equal gaps, horizontally and vertically.
- Detail: KiCad `AlignAndDistribute.alignTop/Bottom/Left/Right/CenterX/CenterY`, `distributeHorizontallyCenters/Gaps`, `distributeVerticallyCenters/Gaps`. Altium `Align` submenu (align, distribute, increase/decrease spacing). OrCAD X / Allegro Align Components in Properties panel / Placement Edit (needs 3+ for distribute).
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: pcbnew/tools/align_distribute_tool.cpp; [C-ALIGN]; https://www.altium.com/documentation/altium-designer/pcb-placement-editing-techniques

### Align to reference component or pad
- Statement: The editor shall align a selection to a chosen anchor item (e.g. the first selected or a locked part) rather than the selection extremes, including pad-to-pad alignment.
- Detail: KiCad aligns to the locked item or the item under the cursor. Altium `Align To Grid` and align to selection anchor; Shift-alignment to pads. Allegro alignment to a reference component in Placement Edit mode.
- Found in: KiCad partial; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: pcbnew/tools/align_distribute_tool.cpp; [A-ADV]; [C-ALIGN]

### Interactive alignment guides during move
- Statement: While moving components, the editor shall display dynamic alignment guides to edges, centres and pads of nearby components and snap to them.
- Detail: Altium Smart Component Alignment (Ctrl: component boundaries; Shift: pads). KiCad construction-geometry snapping and snap lines (`construction_manager`) for points/lines of nearby items. Cadence: alignment guides not confirmed.
- Found in: KiCad partial; Altium yes; OrCAD X unknown; Allegro X unknown
- Priority: should
- Sources: common/tool/construction_manager.cpp; pcbnew/tools/pcb_grid_helper.cpp; [A-ADV]

### Snap to grid, pads and object geometry
- Statement: The editor shall snap cursor and moved objects to the active grid and to object features (pad centres, component origins, line ends, midpoints, centres, intersections), with snap types individually switchable.
- Detail: KiCad grid helper with magnetic pads/graphics and snap to anchors. Altium Snap Options (Snap to Board Shape, object hotspots) and Smart Component Snap to nearest pad. Allegro `Snap Pick To` (pin, segment vertex, intersection).
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: pcbnew/tools/pcb_grid_helper.cpp; [A-ADV]; [A-GRID]

### Move to grid
- Statement: The editor shall snap off-grid component origins of a selection onto the current placement grid in one command.
- Detail: Altium `Move Components to Grid` (Tools » Component Placement / Align to Grid). KiCad: no single command (move snaps). Allegro: `Place > Move to grid` not confirmed.
- Found in: KiCad no; Altium yes; OrCAD X unknown; Allegro X unknown
- Priority: could
- Sources: https://www.altium.com/documentation/altium-designer/pcb-placement-editing-techniques

### Push placement (shove components)
- Statement: The editor shall offer a placement mode in which the moved component pushes neighbouring unlocked components aside to maintain component clearance, and an avoid mode that stops at the nearest legal position.
- Detail: Altium placement modes cycled with R: Ignore Obstacles, Push Obstacles, Avoid Obstacles (locked parts not pushed). KiCad: no component shove (only courtyard collision display). Cadence: not confirmed.
- Found in: KiCad no; Altium yes; OrCAD X unknown; Allegro X unknown
- Priority: should
- Sources: [A-ADV]

### Drag with attached routing
- Statement: When a placed component is moved, the editor shall keep connected tracks attached, either stretching them or re-routing them, according to a user choice.
- Detail: KiCad drag (`InteractiveRouter.InlineDrag` / drag footprints with tracks). Altium drag with connected tracks option. Presto moves components and dynamically adjusts routed traces; Allegro `Slide` / move with stretch etch option.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: pcbnew/tools/pcb_actions.cpp; https://community.cadence.com/cadence_technology_forums/orcadx/f/orcad-x-presto-pcb/62979/how-to-move-or-align-components-objects-in-orcad-x-presto

### Ratsnest and placement guidance during move
- Statement: The editor shall update ratsnest connections live while moving and optionally show the optimal-position vector (centroid of connections) for the moved component.
- Detail: KiCad dynamic ratsnest (`Control.updateLocalRatsnest`, hide dynamic ratsnest). Altium Optimal Placement Vector / Component Positioning Guide. Allegro rats display and placement "rats" options.
- Found in: KiCad partial; Altium yes; OrCAD X partial; Allegro X partial
- Priority: should
- Sources: pcbnew/tools/pcb_actions.cpp; [A-ADV]

### Lock and unlock placement
- Statement: The editor shall lock components (and other items) so they cannot be moved accidentally, with lock state visible and bulk-editable.
- Detail: KiCad `EditorControl.lock/unlock/toggleLock`. Altium Locked property, Primitives/Strings locks. Allegro `Edit > Fix/Unfix` (FIXED property).
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: pcbnew/tools/pcb_actions.cpp; [A-COMP]

### Duplicate and paste special
- Statement: The editor shall duplicate selections with optional reference-designator increment and paste with options (keep net names, place at original location, array).
- Detail: KiCad duplicate / duplicate-increment, `copyWithReference`, paste special. Altium `Edit » Paste Special` (Paste Array, keep net name, duplicate designator). Allegro `Edit > Copy`, Presto Paste Special.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: pcbnew/tools/pcb_actions.cpp; [A-COMP]; https://community.cadence.com/cadence_technology_forums/orcadx/f/orcad-x-presto-pcb/58546/how-to-create-keepout-shapes-and-define-constraint-regions

### Component text handling
- Statement: The editor shall move, rotate, resize and hide reference/value texts independently of the component and reset them to library positions.
- Detail: KiCad footprint text editing and "Update/reset text positions" in exchange footprints. Altium designator/comment handles, Hide/Show Designator, `Component Text Autoposition`. Allegro refdes text on silk and assembly subclasses.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: pcbnew/dialogs/dialog_exchange_footprints_base.cpp; [A-COMP]

### Assembly designator layer
- Statement: The editor shall maintain separate reference-designator text on assembly layers in addition to silkscreen, auto-placed at component centre.
- Detail: KiCad `${REFERENCE}` on F.Fab/B.Fab. Altium `Tools » Add Designators for Assembly Drawing`. Allegro RefDes/Assembly_Top subclasses.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: [A-COMP]

### Flip board view
- Statement: The editor shall display the board as viewed from the bottom (mirrored) for placing and editing back-side components.
- Detail: KiCad `Control.flipBoard`. Altium `View » Flip Board`. Allegro/Presto bottom view (`View > Flip Design`).
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: pcbnew/tools/pcb_actions.cpp

### Selection filters for placement
- Statement: The editor shall filter selections by object type, side, locked state and layer so only components (or only specific items) are picked during placement.
- Detail: KiCad selection filter panel (`InteractiveSelection.FilterSelection`). Altium Selection Filter. Allegro Find filter / Placement Edit application mode.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: pcbnew/tools/pcb_selection_tool.cpp

### Placement application mode
- Statement: The editor shall provide a placement-focused editing mode where single-click selects and drags components, context menus show placement commands and routing objects are ignored.
- Detail: Allegro/OrCAD X `Placement Edit` application mode. Altium/KiCad achieve this with selection filters. 
- Found in: KiCad partial; Altium partial; OrCAD X yes; Allegro X yes
- Priority: could
- Sources: [C-REP]

### Explode / add primitives to component
- Statement: The editor shall convert a placed component into free primitives and add free primitives to a placed component.
- Detail: Altium `Explode Component to Free Primitives`, `Add Selected Primitives to Component`. KiCad: edit footprint in place and save to board (`ModuleEditor.loadFootprintFromBoard/saveFootprintToBoard`). Allegro: `Refresh Symbol`/symbol edit.
- Found in: KiCad partial; Altium yes; OrCAD X unknown; Allegro X partial
- Priority: could
- Sources: pcbnew/tools/pcb_actions.cpp; [A-COMP]

## Placement automation and cross-probing

### Initial spread of unplaced components
- Statement: On netlist import, the editor shall place new components off-board or in a defined area in a compact, grouped arrangement (by sheet, room or value) rather than stacked.
- Detail: KiCad spreads new footprints (`spread_footprints`) and `packAndMoveFootprints`. Altium places new components to the right of the board grouped by room. OrCAD X Quickplace (by room, net name, refdes; Around Package Keepin), Presto `ECO > Quickplace Components`.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: pcbnew/autorouter/spread_footprints.cpp; [C-QP]

### Pack and arrange selected components
- Statement: The editor shall arrange a selection of components compactly inside a user-drawn rectangle, inside their room, or outside the board.
- Detail: Altium `Arrange Within Room`, `Arrange Within Rectangle`, `Arrange Outside Board`. KiCad `InteractiveEdit.packAndMoveFootprints`. Allegro Quickplace by room / `Place > Autoplace`.
- Found in: KiCad partial; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: pcbnew/tools/pcb_actions.cpp; [A-ADV]; [C-QP]

### Cross-probe and cross-select with schematic
- Statement: Selecting a component or net in the schematic (or BOM) shall select/highlight it in the board editor and vice versa, with an option for automatic cross-select.
- Detail: KiCad `InteractiveSelection.SyncSelection`, `SelectOnSchematic`. Altium Cross Select Mode. OrCAD X Cross Probe and automatic cross-probe, Intertool Communication.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: pcbnew/tools/pcb_actions.cpp; [C-XSEL]

### Cross-placement from schematic selection
- Statement: The editor shall place, one after another or as a cluster, the components selected in the schematic, attaching them to the cursor in the board editor.
- Detail: Altium Reposition Selected Components with cross-select order. OrCAD X cross-placement (place parts selected in Capture). KiCad selects synced items and grabs them via move.
- Found in: KiCad partial; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: [A-ADV]; [C-XSEL]; https://www.ema-eda.com/how-to-page/how-to-place-components-on-the-pcb-from-the-schematic/

### Select by sheet / hierarchy
- Statement: The editor shall select all components belonging to a schematic sheet, hierarchical block or component class for collective placement.
- Detail: KiCad `InteractiveSelection.SelectOnSheet`, `SelectSameSheet`. Altium component classes per sheet, select by room/class. Allegro Quickplace / Find by schematic page or property.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: pcbnew/tools/pcb_actions.cpp

### Place from file
- Statement: The editor shall position components from an external placement (pick-and-place/XY) file and export placement files for reuse.
- Detail: Altium `Place From File`. OrCAD X/Allegro placement files (`File > Import > Placement`). KiCad exports position files but imports placement only via footprint associations/scripting.
- Found in: KiCad partial; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: [A-ADV]; https://resources.pcb.cadence.com/orcad-x-how-to-series/orcad-x-how-to-use-placement-files; pcbnew/dialogs/dialog_gen_footprint_position.cpp

### Automatic placement
- Statement: The editor shall provide constraint-aware automatic placement of selected or off-board components respecting rooms, keep-outs, sides and clustering by connectivity.
- Detail: KiCad `Autoplacer.autoplaceSelected/autoplaceOffboard` (basic). Allegro `Place > Autoplace` and Allegro X AI placement (rooms, class-to-class spacing). Altium: auto-placer removed/legacy.
- Found in: KiCad partial; Altium partial; OrCAD X yes; Allegro X yes
- Priority: could
- Sources: pcbnew/autorouter/ar_autoplacer.cpp; [C-ROOMS]

### Geographic re-annotation
- Statement: The editor shall renumber reference designators by board position (configurable direction, side, starting number) and back-annotate the schematic.
- Detail: KiCad `ReannotateTool.ShowReannotateDialog` (Geographical Reannotate). Altium `Tools » Re-Annotate`. Allegro `Logic > Auto Rename Refdes`.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: pcbnew/dialogs/dialog_board_reannotate.cpp

### Placement density / congestion visualisation
- Statement: The editor shall display a placement density or connection-congestion map to guide component spreading.
- Detail: Allegro X AI placement and density analysis; Allegro "Density" and rats congestion views. Not found in KiCad or Altium (Altium has heat map only for PDN Analyzer). Unverified for Cadence in public docs.
- Found in: KiCad no; Altium no; OrCAD X unknown; Allegro X unknown
- Priority: could
- Sources: [C-241]

### Placement statistics and board utilisation
- Statement: The editor shall report component counts by type and side, placed/unplaced counts, board area and component area utilisation.
- Detail: KiCad `InspectionTool.ShowBoardStatistics`. Altium Board Information/Report. Allegro `Tools > Reports > Placed/Unplaced Components`.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: pcbnew/dialogs/dialog_board_statistics.cpp

## Rooms, rule areas and keep-outs

### Rooms / placement areas
- Statement: The editor shall support rooms (placement areas) bound to a set of components (by sheet, class, group or property) that move their contents when moved and flag members placed outside.
- Detail: KiCad rule area "Placement" tab: place items from sheet / component class / group, with `Multichannel.generatePlacementRuleAreas`. Altium Rooms (auto-generated per sheet, Room Definition rule, Arrange Within Room). Allegro/OrCAD X Rooms (ROOM property, Quickplace by room, max height).
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: pcbnew/dialogs/panel_rule_area_properties_placement_base.cpp; pcbnew/dialogs/dialog_multichannel_generate_rule_areas.cpp; [A-ROOM]; [C-ROOMS]

### Automatic room generation
- Statement: The editor shall generate rooms automatically from schematic sheets or component classes, sized to their contents.
- Detail: KiCad `Generate Placement Rule Areas`. Altium rooms created on ECO for each schematic sheet/channel. Allegro rooms from schematic ROOM property.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: pcbnew/tools/multichannel_tool.cpp; [A-ROOM]

### Rooms with region-specific rules
- Statement: The editor shall allow design rules (clearance, width, height, via style) to be scoped to a room or area.
- Detail: KiCad custom rules with `insideArea()`/`enclosedByArea()` conditions. Altium `WithinRoom()` query. Allegro constraint regions.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: pcbnew/dialogs/panel_setup_rules_help_8expression_functions.md; [C-KO]

### Keep-out areas by object type
- Statement: The editor shall support keep-out areas on chosen layers that individually prohibit tracks, vias, pads, copper pours and footprints (courtyards).
- Detail: KiCad rule area Keepout tab: Keep out tracks, vias, pads, zone fills, footprints. Altium keep-out layer and per-layer keepouts with restrictions (Via, Track, Copper, SMD Pad, TH Pad). Allegro Route Keepout, Via Keepout, Package Keepout, Shape Keepout.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: pcbnew/dialogs/panel_rule_area_properties_keepout_base.cpp; [C-KO]

### Keep-in areas
- Statement: The editor shall support keep-in areas (package keep-in, route keep-in) restricting placement and routing to inside a boundary.
- Detail: Allegro/OrCAD X `Setup > Areas > Package Keepin / Route Keepin` (Quickplace Around Package Keepin). Altium: board outline clearance and room "Keep Objects Inside". KiCad: emulated via keep-outs and edge clearance only.
- Found in: KiCad partial; Altium partial; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: [C-QP]; [C-IDX]; [A-ROOM]

### Height-restricted areas
- Statement: The editor shall define areas with minimum/maximum component height limits per side and flag components whose height violates them.
- Detail: Altium Height rule scoped to a room (KB: restrict placement by height). Allegro Package Keepout with PACKAGE_HEIGHT_MIN/MAX; rooms with max height. KiCad has no component height property or height DRC.
- Found in: KiCad no; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: https://www.altium.com/documentation/knowledge-base/altium-designer/how-to-create-an-area-on-the-pcb-where-component-footprint-placement-is-restricted-based-upon-footprint-height; [C-HGT]

### Component height attribute
- Statement: Each footprint shall carry a component height (and optional stand-off) used for height checks, derived from the 3D model when present with manual override.
- Detail: Altium footprint Height property, falls back when no 3D body; tallest 3D body used otherwise. Allegro PACKAGE_HEIGHT_MAX/MIN on place bound. KiCad: no height property.
- Found in: KiCad no; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: [A-HGT]; [C-HGT]

### Convert shapes to rule areas
- Statement: The editor shall convert selected closed graphics into keep-out/rule areas or zones and back.
- Detail: KiCad `Convert.convertToKeepout`, `convertToZone`. Altium `Tools » Convert` (region to keepout). Allegro `Shape > Change Shape Type`.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: pcbnew/tools/convert_tool.cpp

### Footprint-embedded keep-outs
- Statement: Footprints shall be able to contain their own keep-out/rule areas that move with the component.
- Detail: KiCad footprint rule areas. Altium footprint keepouts. Allegro symbol-level route/via keepouts.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: pcbnew/footprint.h

### Side-of-board placement restrictions
- Statement: The editor shall restrict components or classes to a board side (top only / bottom only) and flag violations.
- Detail: Altium Permitted Layers rule. Allegro placement constraint (`PLACE_TOP/BOTTOM`), DFA. KiCad custom rules can assert footprint side (`assertion` with `A.Layer`).
- Found in: KiCad partial; Altium yes; OrCAD X unknown; Allegro X yes
- Priority: should
- Sources: pcbnew/drc/drc_rule_parser.cpp

### Component orientation restrictions
- Statement: The editor shall restrict allowed component rotations (e.g. 0/90 only) by class and flag violations.
- Detail: Altium Component Orientations rule. Allegro placement orientation constraint. KiCad via custom `assertion` rules on orientation.
- Found in: KiCad partial; Altium yes; OrCAD X unknown; Allegro X yes
- Priority: could
- Sources: pcbnew/drc/drc_rule_parser.cpp

## Groups, arrays and layout reuse

### Groups
- Statement: The editor shall group arbitrary items (components, tracks, graphics, zones) into named, nestable groups that select and move as one, with enter/leave group editing.
- Detail: KiCad `common.Interactive.group/ungroup/addToGroup/removeFromGroup/groupEnter/groupLeave`, group properties. Altium Unions (`Tools » Convert » Create Union`) and component groups. Allegro groups (`Edit > Group`), modules.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: common/tool/actions.cpp; pcbnew/tools/pcb_group_tool.cpp

### Rectangular array / step and repeat
- Statement: The editor shall duplicate or arrange a selection as a rectangular array with row/column counts, spacing, stagger and offsets, with configurable reference/pad renumbering.
- Detail: KiCad `Array.createArray` grid array (counts, spacing, stagger, numbering schemes, Duplicate vs Arrange selection, keep or assign unique designators). Altium `Paste Array` (linear). Allegro `Edit > Copy` with X/Y count and spacing.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: pcbnew/dialogs/dialog_create_array_base.cpp; pcbnew/tools/array_tool.cpp

### Circular array
- Statement: The editor shall duplicate or arrange a selection around a centre point with angle step, count, start angle and optional rotation of items.
- Detail: KiCad circular array (centre, angle, count, rotate items). Altium Paste Array (circular). Allegro `Place > Polar` / copy with rotation (partial).
- Found in: KiCad yes; Altium yes; OrCAD X unknown; Allegro X partial
- Priority: should
- Sources: pcbnew/dialogs/dialog_create_array_base.cpp

### Multi-channel layout replication
- Statement: For repeated channels, the editor shall copy placement, routing and other items from a reference channel to all matching channels, matching components by schematic hierarchy and anchoring by a chosen component.
- Detail: KiCad `Multichannel.repeatLayout` (reference rule area, anchor footprint, copy placement/routing/other items, group with targets, include locked items). Altium `Copy Room Formats` with channel classes. Allegro/OrCAD X `Place Replicate` (create/apply/update modules, mapping dialog).
- Found in: KiCad yes; Altium yes; OrCAD X unknown; Allegro X yes
- Priority: must
- Sources: pcbnew/tools/multichannel_tool.cpp; pcbnew/dialogs/dialog_multichannel_repeat_layout_base.cpp; [A-MC]; [C-REP]

### Manual mapping for replication
- Statement: When automatic matching between source and target circuits fails, the editor shall present a mapping dialog for manual component correspondence.
- Detail: Allegro Place Replicate Unmatched Component Interface (`plc_rep_show_matching_dialog`). Altium Confirm Channel Format Copy. KiCad reports per-target status/details only.
- Found in: KiCad partial; Altium partial; OrCAD X unknown; Allegro X yes
- Priority: should
- Sources: https://community.cadence.com/cadence_technology_forums/pcb-design/f/allegro-x-pcb-editor/59084/place-replicate-apply-force-manual-mapping; pcbnew/dialogs/dialog_multichannel_repeat_layout.cpp

### Update replicated instances
- Statement: The editor shall update all instances of a replicated block after the source is changed, preserving instance-specific nets.
- Detail: Allegro `Place Replicate Update`. KiCad re-run Repeat Layout. Altium re-run Copy Room Formats.
- Found in: KiCad yes; Altium yes; OrCAD X unknown; Allegro X yes
- Priority: should
- Sources: [C-REP]; pcbnew/tools/multichannel_tool.cpp

### Reusable layout blocks in a library
- Statement: The editor shall save a selection (components, routing, zones, graphics) as a reusable layout block in a library and place it into other designs, mapping to existing netlist components.
- Detail: KiCad design blocks (`PcbDesignBlockControl.saveSelectionAsDesignBlock`, `placeDesignBlock`, `placeLinkedDesignBlock`, `applyDesignBlockLayout`, `saveToLinkedDesignBlock`). Altium Reuse Blocks and Snippets (Design Reuse panel). Allegro module `.mdd` files (`Tools > Create Module`, Place Replicate Apply across designs).
- Found in: KiCad yes; Altium yes; OrCAD X unknown; Allegro X yes
- Priority: must
- Sources: pcbnew/tools/pcb_design_block_control.cpp; pcbnew/tools/pcb_actions.cpp; [A-REUSE]; [C-COPY]

### Linked blocks that track the source
- Statement: Placed reuse blocks shall optionally stay linked to their library source so they can be updated from it or push edits back to it.
- Detail: KiCad linked design blocks (`placeLinkedDesignBlock`, `updateDesignBlockFromSelection`, `saveToLinkedDesignBlock`). Altium managed reuse blocks with revisions in Workspace. Allegro module refresh.
- Found in: KiCad yes; Altium yes; OrCAD X unknown; Allegro X partial
- Priority: should
- Sources: pcbnew/tools/pcb_design_block_control.cpp; [A-REUSE]

### Copy layout between designs
- Statement: The editor shall copy and paste or append layout from another board file into the current design with net remapping.
- Detail: KiCad `EditorControl.appendBoard` and clipboard paste between boards. Altium snippets/paste. Allegro `File > Import > Sub-Drawing` (`clp` files).
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: pcbnew/tools/pcb_actions.cpp; https://resources.pcb.cadence.com/blog/whats-new-in-allegro-x

### Copy placement pattern to a matching set
- Statement: The editor shall apply the relative placement of one set of components to another selected set with matching footprints, without hierarchy information.
- Detail: KiCad `Repeat Layout` works on rule areas/groups; Allegro Place Replicate works on arbitrary selections. Altium requires channels/rooms.
- Found in: KiCad partial; Altium partial; OrCAD X unknown; Allegro X yes
- Priority: could
- Sources: [C-REP]; pcbnew/tools/multichannel_tool.cpp

## Footprint updates, changes and swapping

### Update footprints from library
- Statement: The editor shall update placed footprints from the library, selectable by all/selected/reference/value/library ID, preserving position, side, nets and optionally local overrides.
- Detail: KiCad `GlobalEdit.updateFootprint(s)` with options to reset text layers/sizes/positions/content, fabrication attributes, clearance overrides, 3D models, remove extra text. Altium `Tools » Update From PCB Libraries`. Allegro `Place > Update Symbols`.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: pcbnew/dialogs/dialog_exchange_footprints_base.cpp

### Change footprint
- Statement: The editor shall replace the footprint of selected components with a different library footprint while keeping reference, nets and placement, and propagate the change to the schematic.
- Detail: KiCad `GlobalEdit.changeFootprint(s)`. Altium component Footprint property / ECO. Allegro via schematic/netlist or `Edit > Change Symbol` (via Capture ECO).
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: pcbnew/dialogs/dialog_exchange_footprints.cpp

### Footprint difference from library
- Statement: The editor shall detect and show differences between a placed footprint and its library source.
- Detail: KiCad `InspectionTool.DiffFootprint` and DRC "footprint does not match library". Altium Component Links / library update check. Allegro `Tools > Database Check`.
- Found in: KiCad yes; Altium partial; OrCAD X unknown; Allegro X partial
- Priority: should
- Sources: pcbnew/tools/board_inspection_tool.cpp

### Edit footprint in place
- Statement: The editor shall open a placed footprint for editing and save it back to the board only, or to the library.
- Detail: KiCad `ModuleEditor.loadFootprintFromBoard`/`saveFootprintToBoard`. Altium `Edit Footprint` in place. Allegro `Edit Symbol` (in-design symbol edit).
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: pcbnew/tools/pcb_actions.cpp

### Pin swap
- Statement: The editor shall swap nets between electrically equivalent pins of a component during layout and back-annotate the schematic.
- Detail: KiCad `InteractiveEdit.swapPadNets`. Altium Pin/Part swapping (Enable Pin Swapping, interactive swap). Allegro `Place > Swap > Pins`.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: pcbnew/tools/pcb_actions.cpp; [A-COMP]

### Gate (part/function) swap
- Statement: The editor shall swap equivalent gates/functions within or between components and back-annotate the schematic.
- Detail: KiCad `InteractiveEdit.swapGateNets`. Altium Enable Part Swapping. Allegro `Place > Swap > Functions`.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: pcbnew/tools/pcb_actions.cpp; [A-COMP]

### Automatic pin/gate swap optimisation
- Statement: The editor shall optionally optimise pin and gate swaps automatically to minimise ratsnest length or crossings.
- Detail: Altium Automatic Pin/Part Swap (FPGA/pin swapping optimiser). Allegro `Place > Autoswap`. KiCad: manual only.
- Found in: KiCad no; Altium yes; OrCAD X unknown; Allegro X yes
- Priority: could
- Sources: [A-COMP]

### Remove unused pads and pad layers
- Statement: The editor shall remove unconnected inner-layer pads/annular rings from through-hole pads and vias, selectively.
- Detail: KiCad `GlobalEdit.removeUnusedPads` dialog. Altium Remove Unused Pad Shapes. Allegro unused pad suppression (dynamic).
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: pcbnew/dialogs/dialog_unused_pad_layers.cpp

### 3D model association and remapping
- Statement: The editor shall associate one or more 3D models with each footprint with offset/rotation/scale and allow bulk remapping of model paths.
- Detail: KiCad footprint 3D models, `GlobalEdit.migrate3DModels`, `collect3DModels`. Altium 3D bodies/STEP. Allegro 3DX Model Mapper (24.1).
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: pcbnew/tools/pcb_actions.cpp; [C-241]

## Variants and assembly options

### Assembly variants in layout
- Statement: The editor shall support named assembly variants that set per-component fitted/not-fitted state and field overrides, selectable as the active variant.
- Detail: KiCad 10 `FOOTPRINT_VARIANT` (per-variant DNP, exclusions, field overrides, synced from schematic). Altium Variant Manager (Fitted/Not Fitted/Alternate). Allegro/OrCAD X variants from Capture CIS with variant assembly outputs.
- Found in: KiCad yes; Altium yes; OrCAD X partial; Allegro X partial
- Priority: should
- Sources: pcbnew/footprint.h; https://www.altium.com/documentation/altium-designer/design-variants

### DNP display
- Statement: The editor shall visually distinguish not-fitted components on canvas and in 3D for the active variant (e.g. greyed, crossed, hidden).
- Detail: KiCad DNP attribute (`FP_DNP`) with dimmed/crossed display and 3D hide option. Altium Not Fitted components shown greyed with cross. Allegro variant display unknown.
- Found in: KiCad yes; Altium yes; OrCAD X unknown; Allegro X unknown
- Priority: should
- Sources: pcbnew/footprint.h

### Exclude from BOM and position files
- Statement: The editor shall flag components as excluded from BOM and/or excluded from pick-and-place output, independently of DNP.
- Detail: KiCad `toggleExcludeFromBOM`, `toggleExcludeFromPosFiles`, attributes FP_EXCLUDE_FROM_BOM/POS. Altium component Kind (Standard no BOM, Mechanical, Graphical). Allegro NO_BOM property.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: pcbnew/footprint.h; pcbnew/tools/pcb_actions.cpp

### Alternate footprint placement per variant
- Statement: The editor shall support alternative components occupying the same location in different variants without DRC conflicts between mutually exclusive parts.
- Detail: Altium alternate parts in variants; KiCad/Allegro: overlapping alternates require DRC exclusions or rules. 
- Found in: KiCad partial; Altium partial; OrCAD X unknown; Allegro X unknown
- Priority: could
- Sources: pcbnew/footprint.h

### Board-only components
- Statement: The editor shall allow components that exist only on the board (mechanical parts, fiducials, logos) and are preserved during netlist updates.
- Detail: KiCad `FP_BOARD_ONLY` attribute. Altium Mechanical/Graphical component kinds. Allegro mechanical symbols.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: pcbnew/footprint.h

## Placement checking

### Live courtyard collision during move
- Statement: While moving components, the editor shall highlight courtyard (or placement boundary) overlaps with other components in real time.
- Detail: KiCad `DRC_INTERACTIVE_COURTYARD_CLEARANCE` (`m_ShowCourtyardCollisions`). Altium online DRC Component Clearance during placement. Allegro online DRC for place-bound overlap and DFA circles while dragging.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: pcbnew/tools/edit_tool_move_fct.cpp; pcbnew/drc/drc_interactive_courtyard_clearance.cpp; [A-CC]; [C-DFA]

### Courtyard and component clearance rules
- Statement: The editor shall check minimum clearance between component courtyards/bodies as a design rule, scoped by class, side or area, including missing or malformed courtyards.
- Detail: KiCad `courtyard_clearance` constraint and DRC for missing/malformed courtyards. Altium Component Clearance rule (horizontal/vertical, 3D body or courtyard fallback). Allegro place-bound DRC.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: pcbnew/drc/drc_rule_parser.cpp; [A-CC]

### Design-for-assembly spacing matrix
- Statement: The editor shall check component-to-component spacing per package-type pair and orientation (side-to-side, end-to-end, side-to-end) per DFA rules, live during placement.
- Detail: Allegro/OrCAD X DFA (`Setup > Constraints > Modes > Design For Assembly`, PkgToPkg spacing matrix, DFA_BOUND, DFA circles while dragging). Altium/KiCad: single clearance values via rules only.
- Found in: KiCad partial; Altium partial; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: [C-DFA]; https://community.cadence.com/cadence_technology_forums/pcb-design/f/allegro-x-pcb-editor/59354/symbol-classifications-getting-discarded-in-dfa-pkgtopkg-spacing-symbol-browser---orcad-x/1398556

### 3D body collision checking
- Statement: The editor shall check 3D collisions between component models, and between components and imported mechanical bodies (enclosure), reporting overlaps with vertical clearance.
- Detail: Altium Component Clearance rule using 3D bodies (vertical clearance), 3D mode collision display, enclosure via MCAD. Allegro X 3DX Canvas 3D DRC (internal design; mechanical models limited). KiCad: none.
- Found in: KiCad no; Altium yes; OrCAD X unknown; Allegro X partial
- Priority: should
- Sources: [A-CC]; [C-3DX]

### Components outside board or in keep-outs
- Statement: The editor shall flag components placed outside the board outline, overlapping cut-outs, or violating placement keep-outs.
- Detail: KiCad DRC courtyard vs edge / footprint keepout. Altium Room Definition and Board Outline Clearance. Allegro package keepin/keepout DRC.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: pcbnew/dialogs/panel_rule_area_properties_keepout_base.cpp

### Component outside its room
- Statement: The editor shall flag components that are not inside the room/placement area to which they are assigned.
- Detail: KiCad placement rule areas (DRC for footprints outside their area). Altium Room Definition rule (Keep Objects Inside). Allegro room DRC.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: pcbnew/dialogs/panel_rule_area_properties_placement_base.cpp; [A-ROOM]

### Unplaced components report
- Statement: The editor shall list components not yet placed on the board and allow selecting/placing them from that list.
- Detail: KiCad off-board footprints shown via selection; Altium Components outside board; Allegro `Place > Manually` unplaced list and Unplaced report.
- Found in: KiCad partial; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: [C-QP]

### Footprint and library checks
- Statement: The editor shall check placed footprints for library mismatches, missing courtyards, malformed shapes and pads without nets or with unexpected nets.
- Detail: KiCad DRC parity and library checks, footprint checker. Altium Component Links check. Allegro DBDoctor.
- Found in: KiCad yes; Altium partial; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: pcbnew/dialogs/dialog_footprint_checker.cpp

## Mechanical items

### Mounting holes
- Statement: The editor shall place mounting holes (plated or non-plated, with optional pad ring, keep-out and net) as board-only footprints or free holes.
- Detail: KiCad mounting hole footprints (board-only, NPTH pads). Altium free pads/mechanical components. Allegro mechanical symbols / `Place > Manually > Mechanical Symbols`.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: pcbnew/footprint.h; pcbnew/padstack.h

### Fiducials
- Statement: The editor shall support global and local fiducial marks with mask opening and keep-out, flagged as fiducials for assembly output.
- Detail: KiCad pad property `FIDUCIAL_GLBL` / `FIDUCIAL_LOCAL`. Altium fiducial components (Mechanical kind). Allegro fiducial symbols, FIDUCIAL property in placement output.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: pcbnew/padstack.h

### Tooling holes
- Statement: The editor shall support non-plated tooling holes with defined diameters and positions, included in drill and panel outputs.
- Detail: KiCad NPTH pads/footprints. Altium free holes. Allegro mechanical symbols and `Manufacture > NC`.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: pcbnew/padstack.h

### Test point placement
- Statement: The editor shall place test points on nets (as pads or vias), flag pads as test points, and report test coverage and probe spacing.
- Detail: KiCad pad property `TESTPOINT` and IPC-D-356 export. Altium Testpoint styles/usage rules and Testpoint Manager. Allegro `Manufacture > Testprep` (auto testpoint generation).
- Found in: KiCad partial; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: pcbnew/padstack.h; pcbnew/tools/pcb_actions.cpp (generateD356File)

### Automatic test point generation
- Statement: The editor shall automatically assign or add test points per net under probe size, spacing and side constraints.
- Detail: Allegro Testprep Automatic. Altium Testpoint Manager (auto assign). KiCad: none.
- Found in: KiCad no; Altium yes; OrCAD X unknown; Allegro X yes
- Priority: could
- Sources: https://www.altium.com/documentation/altium-designer/pcb-testpoint-manager

### Linear dimensions
- Statement: The editor shall place associative aligned, orthogonal (horizontal/vertical) and baseline dimensions that update when the dimensioned geometry moves.
- Detail: KiCad `alignedDimension`, `orthogonalDimension` (with format/units/precision/arrow options). Altium Linear, Baseline, Datum dimensions. Allegro Dimension Environment (linear, datum, chained).
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: pcbnew/tools/pcb_actions.cpp; pcbnew/dialogs/dialog_dimension_properties_base.cpp

### Radial, angular, centre and leader dimensions
- Statement: The editor shall place radius/diameter, angular, centre-mark and leader (callout) dimensions.
- Detail: KiCad `radialDimension`, `centerDimension`, `leader`. Altium Radial, Diameter, Angular, Leader, Center dimensions. Allegro angular, radial, leader dimensions.
- Found in: KiCad partial; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: pcbnew/tools/pcb_actions.cpp

### Datum and ordinate dimensioning
- Statement: The editor shall place ordinate/datum dimensions from a chosen datum to multiple features.
- Detail: Altium Datum/Baseline dimensions. Allegro Datum dimensioning in Dimension Environment. KiCad: none.
- Found in: KiCad no; Altium yes; OrCAD X yes; Allegro X yes
- Priority: could
- Sources: pcbnew/tools/pcb_actions.cpp

### Measurement tool
- Statement: The editor shall measure distance and angle between arbitrary points and between objects (edge-to-edge, centre-to-centre).
- Detail: KiCad measure tool. Altium `Reports » Measure Distance / Measure Primitives`. Allegro `Display > Measure`.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: pcbnew/tools/pcb_viewer_tools.cpp

### Mechanical layer drawings and fabrication notes
- Statement: The editor shall support text, text boxes, tables and graphics on mechanical/documentation layers for fabrication notes and drawings.
- Detail: KiCad `text`, `textbox`, `drawTable`. Altium strings, text frames. Allegro text and drafting on Manufacturing subclasses.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: pcbnew/tools/pcb_actions.cpp

### Reference points and markers
- Statement: The editor shall place named reference points (datums) usable for snapping, dimensioning and as placement anchors.
- Detail: KiCad `InteractiveDrawing.placePoint` (PCB point objects). Allegro datum points. Altium snap points / origin markers.
- Found in: KiCad yes; Altium partial; OrCAD X unknown; Allegro X yes
- Priority: could
- Sources: pcbnew/tools/pcb_actions.cpp

### Barcodes and logos
- Statement: The editor shall place barcodes/QR codes and imported logos on silk or copper layers.
- Detail: KiCad `InteractiveDrawing.barcode`, import graphics. Altium Barcode in text objects, logo import. Allegro logo import (`File > Import > Logo`).
- Found in: KiCad yes; Altium yes; OrCAD X unknown; Allegro X partial
- Priority: could
- Sources: pcbnew/tools/pcb_actions.cpp
