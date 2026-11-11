Board setup and placement
=========================

Scope: board outline and mechanical definition, rigid-flex, layer stack, board/design setup, component placement and placement automation, rooms and keep-outs, groups/arrays/reuse, footprint update and swapping, variants, placement checking, mechanical items.

Survey notes:

- KiCad paths are relative to '/home/tom/dev/ticad/third_party/kicad' (KiCad 10 development source). Action IDs are from 'pcbnew/tools/pcb_actions.cpp' ('pcbnew.<Tool>.<action>') and 'common/tool/actions.cpp' ('common.<Tool>.<action>').
- Altium Designer pages are the current unversioned altium.com documentation.
- Cadence's full OrCAD X / Allegro X user guides are login-gated or delivered as embedded flipbooks that cannot be fetched. Cadence ratings are therefore based on public Cadence blogs, community answers from Cadence staff, EMA (Cadence channel partner) how-to pages, and long-standing documented command names (e.g. 'Place > Quickplace', 'Setup > Cross-section'). Where neither confirmed, the rating is "unknown". OrCAD X is rated on OrCAD X Professional (PCB Editor plus Presto); features that are Allegro-only options (High-Speed, Miniaturization, Productivity) are marked "unknown" or "no" for OrCAD X.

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

- --

.. needtable::
   :filter: area == 'BRD'
   :columns: id, title, priority, kicad, altium, orcad, allegro
   :style: table
   :sort: id

Board outline and mechanical definition
---------------------------------------

.. req:: Draw board outline from primitives
   :id: REQ_BRD_001
   :status: proposed
   :priority: must
   :area: BRD
   :subarea: Board outline and mechanical definition
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   The editor shall let the user define the board outline by drawing lines, arcs, circles, rectangles, polygons and Bezier curves on a dedicated board-edge layer, and shall treat any closed contour set as the board shape.

   KiCad draws on the 'Edge.Cuts' layer with the normal drawing tools ('InteractiveDrawing.line/arc/rectangle/circle/graphicPolygon/bezier'). Altium uses 'Design » Board Shape » Redefine Board Shape' / Board Planning Mode. Allegro/OrCAD X use the Design_Outline (Board Geometry) class, 'Setup > Outlines > Board Outline'.

   Sources:

   - pcbnew/tools/pcb_actions.cpp
   - pcbnew/tools/drawing_tool.cpp
   - [A-SHAPE]
   - [C-DXF]

.. req:: Define outline from selected objects
   :id: REQ_BRD_002
   :status: proposed
   :priority: should
   :area: BRD
   :subarea: Board outline and mechanical definition
   :kicad: partial
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   The editor shall create or replace the board outline from a user selection of existing graphic objects that form a closed contour.

   Altium 'Design » Board Shape » Define Board Shape from Selected Objects' (traces centreline or outer edge). OrCAD X / Allegro 'Shape > Create Shape from Lines' after DXF import. KiCad achieves it by changing the layer of selected shapes to 'Edge.Cuts' (no dedicated command).

   Sources:

   - [A-SHAPE]
   - [A-RF]
   - [C-DXF]

.. req:: Edit outline vertices
   :id: REQ_BRD_003
   :status: proposed
   :priority: must
   :area: BRD
   :subarea: Board outline and mechanical definition
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   The editor shall allow interactive editing of the outline's vertices and edges (move, add, delete vertex; move edge; convert segment to arc).

   KiCad point editor ('PointEditor.removeCorner', 'InteractiveEdit.editVertices', 'moveCorner', 'moveMidpoint'). Altium 'Design » Edit Board Shape'. Allegro uses 'Edit > Vertex', 'Shape > Edit Boundary'.

   Sources:

   - pcbnew/tools/pcb_point_editor.cpp
   - pcbnew/tools/pcb_actions.cpp
   - [A-RF]

.. req:: Board outline validation
   :id: REQ_BRD_004
   :status: proposed
   :priority: must
   :area: BRD
   :subarea: Board outline and mechanical definition
   :kicad: yes
   :altium: partial
   :orcad: unknown
   :allegro: unknown
   :ticad: unassessed

   The editor shall detect and report outlines that are not closed, self-intersect, or contain overlapping/duplicate segments, and identify the offending location.

   KiCad DRC "Board outline/edge cuts malformed" with chaining epsilon ('DEFAULT_CHAINING_EPSILON_MM'), shown by DRC and 3D viewer. Altium shape definition fails when tracing cannot close; Allegro reports via DRC/outline checks.

   Sources:

   - pcbnew/board.h
   - pcbnew/drc/
   - [A-RF]

.. req:: Internal cut-outs and slots
   :id: REQ_BRD_005
   :status: proposed
   :priority: must
   :area: BRD
   :subarea: Board outline and mechanical definition
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   The editor shall support internal cut-outs of arbitrary shape and routed slots (including plated and non-plated slot holes) inside the board outline.

   KiCad treats inner closed Edge.Cuts contours as cut-outs and supports oval/slot pads. Altium uses board cutout regions (Region kind = Board Cutout) and slot holes. Allegro uses 'Setup > Outlines > Board Outline' cutout option and slotted padstacks.

   Sources:

   - pcbnew/padstack.h
   - [A-SHAPE]
   - [A-RF]

.. req:: Rounded, chamfered and dog-bone corners
   :id: REQ_BRD_006
   :status: proposed
   :priority: should
   :area: BRD
   :subarea: Board outline and mechanical definition
   :kicad: yes
   :altium: partial
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   The editor shall be able to fillet or chamfer selected outline corners with a user-specified radius or distance, and to add dog-bone relief to internal corners for routed slots.

   KiCad 'InteractiveEdit.filletLines', 'chamferLines', 'dogboneCorners'. Altium polygon edit and board shape edit support arcs; Allegro board outline dialog has corner fillet/chamfer options and 'Manufacture > Drafting > Fillet/Chamfer'.

   Sources:

   - pcbnew/tools/pcb_actions.cpp
   - pcbnew/tools/item_modification_routine.cpp

.. req:: Boolean operations on outline shapes
   :id: REQ_BRD_007
   :status: proposed
   :priority: should
   :area: BRD
   :subarea: Board outline and mechanical definition
   :kicad: yes
   :altium: partial
   :orcad: partial
   :allegro: partial
   :ticad: unassessed

   The editor shall provide union, subtraction and intersection of selected closed shapes to build complex outlines and cut-outs.

   KiCad 'InteractiveEdit.mergePolygons', 'subtractPolygons', 'intersectPolygons', 'healShapes', 'extendLines'. Altium/Allegro rely on shape editing and composite shape commands; boolean shape merge exists in Allegro shape editing ('Shape > Merge Shapes').

   Sources:

   - pcbnew/tools/pcb_actions.cpp
   - pcbnew/tools/item_modification_routine.cpp

.. req:: Import outline from DXF/DWG/SVG
   :id: REQ_BRD_008
   :status: proposed
   :priority: must
   :area: BRD
   :subarea: Board outline and mechanical definition
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   Also covers LIB_106 (the same feature as surveyed in another area).

   The editor shall import 2D mechanical drawings (DXF, DWG, SVG) with unit, scale, origin offset and source-layer to board-layer mapping, so imported geometry can become the board outline or other mechanical features.

   KiCad 'Import Graphics' dialog (DXF, SVG; layer, scale, offset, place interactively). Altium 'File » Import » DXF/DWG' with layer mapping. OrCAD X/Allegro 'File > Import > MCAD > DXF' with layer conversion file.

   Sources:

   - pcbnew/dialogs/dialog_import_graphics.cpp
   - pcbnew/import_gfx/
   - [A-DXF]
   - [C-DXF]

.. req:: Import outline and mechanical data via IDF/IDX
   :id: REQ_BRD_009
   :status: proposed
   :priority: should
   :area: BRD
   :subarea: Board outline and mechanical definition
   :kicad: no
   :altium: partial
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   The editor shall import board outline, cut-outs, keep-outs, mounting holes and fixed component positions from IDF 3.0/4.0 and IDX (ProSTEP EDMD) files.

   Allegro/OrCAD X 'File > Import > IDF/IDX' and the IDX Flow Manager (maps BoardOutline, keepins/keepouts). Altium uses MCAD CoDesigner instead of file IDF import for this flow. KiCad exports IDF/STEP but has no IDF/IDX outline import.

   Sources:

   - [C-IDX]
   - [C-MCADFMT]
   - pcbnew/exporters/ (export only)

.. req:: Bidirectional ECAD-MCAD collaboration
   :id: REQ_BRD_010
   :status: proposed
   :priority: should
   :area: BRD
   :subarea: Board outline and mechanical definition
   :kicad: no
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   The editor shall support incremental bidirectional exchange of board shape, cut-outs, component positions and keep-outs with MCAD tools, presenting changes for accept/reject.

   Altium MCAD CoDesigner (SOLIDWORKS, Creo, Inventor, NX, Fusion). Allegro X MCADx / IDX incremental exchange ('Tools > MCADX Collaboration'). KiCad has only one-way STEP export.

   Sources:

   - [C-MCADX]
   - [C-IDX]
   - [A-HGT]

.. req:: Board shape from 3D body
   :id: REQ_BRD_011
   :status: proposed
   :priority: could
   :area: BRD
   :subarea: Board outline and mechanical definition
   :kicad: no
   :altium: yes
   :orcad: unknown
   :allegro: unknown
   :ticad: unassessed

   The editor shall define the board shape from a selected face of an imported 3D (STEP) model of the board blank.

   Altium 'Design » Board Shape » Define Board Shape from 3D body'. Not found in KiCad or Cadence public docs.

   Sources:

   - [A-SHAPE]

.. req:: Multiple board outlines and sub-boards
   :id: REQ_BRD_012
   :status: proposed
   :priority: should
   :area: BRD
   :subarea: Board outline and mechanical definition
   :kicad: yes
   :altium: partial
   :orcad: unknown
   :allegro: partial
   :ticad: unassessed

   The editor shall allow more than one disjoint board region in one design and correctly treat each as a separate board body for DRC, 3D and fabrication output.

   KiCad accepts multiple disjoint Edge.Cuts outlines (used for panels). Altium supports board regions and multi-board via separate projects; Allegro supports multiple outlines in panels.

   Sources:

   - pcbnew/board.h
   - [A-RF]

.. req:: Plated board edge and edge connector options
   :id: REQ_BRD_013
   :status: proposed
   :priority: should
   :area: BRD
   :subarea: Board outline and mechanical definition
   :kicad: yes
   :altium: partial
   :orcad: unknown
   :allegro: partial
   :ticad: unassessed

   The editor shall record board-finish attributes including plated board edges/castellations and edge-card connector bevelling, and pass them to fabrication outputs.

   KiCad Board Setup 'Board Finish' panel: plated board edge, copper finish, edge card connectors (None/Yes/Yes, bevelled). Castellated pad property. Altium uses layer stack surface finish and edge plating via board region properties.

   Sources:

   - pcbnew/board_stackup_manager/panel_board_finish.cpp
   - pcbnew/padstack.h (PAD_PROP::CASTELLATED)

.. req:: Board outline to 3D and outline clearance
   :id: REQ_BRD_014
   :status: proposed
   :priority: must
   :area: BRD
   :subarea: Board outline and mechanical definition
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   The editor shall enforce a user-defined minimum copper-to-board-edge clearance against the outline, cut-outs and slots.

   KiCad 'edge_clearance' constraint (Board Setup Constraints). Altium Board Outline Clearance rule. Allegro route keepin / 'Setup > Areas > Route Keepin' and DFM outline checks.

   Sources:

   - pcbnew/drc/drc_rule_parser.cpp
   - pcbnew/dialogs/panel_setup_constraints.cpp

.. req:: Reference images for tracing
   :id: REQ_BRD_015
   :status: proposed
   :priority: could
   :area: BRD
   :subarea: Board outline and mechanical definition
   :kicad: yes
   :altium: unknown
   :orcad: unknown
   :allegro: unknown
   :ticad: unassessed

   The editor shall allow placing a scaled, positioned reference image (bitmap) as a non-plotting underlay to trace mechanical outlines.

   KiCad 'InteractiveDrawing.placeReferenceImage'. Altium/Cadence: no equivalent found in public docs.

   Sources:

   - pcbnew/tools/pcb_actions.cpp

Rigid-flex
----------

.. req:: Board regions with per-region stackups
   :id: REQ_BRD_016
   :status: proposed
   :priority: should
   :area: BRD
   :subarea: Rigid-flex
   :kicad: no
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   The editor shall let the user split the board into named regions (zones) and assign each region its own layer substack (rigid or flex).

   Altium Rigid-Flex: substacks in Layer Stack Manager ('Is Flex'), 'Design » Define Split Line' in Board Planning Mode; Advanced Rigid-Flex mode (regions defined by adjacent edges, branches). Allegro/OrCAD X: zones with per-zone cross-sections, dynamic zone-aware placement; Presto chapter "Creating Zones and Bends". KiCad has no rigid-flex support.

   Sources:

   - [A-RF]
   - [A-LSM]
   - [C-FLEX]
   - [C-PRESTO08]

.. req:: Bend lines with radius, angle and fold order
   :id: REQ_BRD_017
   :status: proposed
   :priority: should
   :area: BRD
   :subarea: Rigid-flex
   :kicad: no
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   The editor shall support bend lines in flex regions with bend angle, bend radius and fold sequence, and fold/unfold the board in 3D.

   Altium 'Design » Define Bending Line' (Bending Angle, Radius, Fold Index) and 3D fold. Allegro Bend Editor defines bend line as centre of the bend zone arc and bend area keepouts. Presto: bends chapter.

   Sources:

   - [A-RF]
   - [C-BEND]
   - [C-PRESTO08]

.. req:: Coverlay, stiffener and flex-specific layers
   :id: REQ_BRD_018
   :status: proposed
   :priority: should
   :area: BRD
   :subarea: Rigid-flex
   :kicad: no
   :altium: yes
   :orcad: unknown
   :allegro: yes
   :ticad: unassessed

   The editor shall support flex-specific materials and layer types (coverlay, stiffener, adhesive, bend-area, PSA) defined per region and output to fabrication.

   Altium Solder Mask/Coverlay layer type and coverlay on flex regions. Allegro: coverlay, stiffener and bend area classes with inter-layer checks (coverlay-to-pad, stiffener-to-bend).

   Sources:

   - [A-LSM]
   - [C-FLEX]

.. req:: Rigid-flex inter-layer and bend-area checks
   :id: REQ_BRD_019
   :status: proposed
   :priority: could
   :area: BRD
   :subarea: Rigid-flex
   :kicad: no
   :altium: partial
   :orcad: unknown
   :allegro: yes
   :ticad: unassessed

   The editor shall check flex-specific rules such as vias/components in bend areas, coverlay-to-pad, stiffener-to-bend, and track-direction across bends.

   Allegro in-design inter-layer checks (bend area to via/component, stiffener to bend area, coverlay to pad). Altium has rigid-flex region checks in 3D and DRC for components in bend areas via rules.

   Sources:

   - https://iconnect007.com/article/97787/cadence-paper-automating-interlayer-indesign-checks-in-rigidflex-pcbs/97790/pcb?page=1
   - [C-FLEX]

.. req:: Zone-aware placement in rigid-flex
   :id: REQ_BRD_020
   :status: proposed
   :priority: could
   :area: BRD
   :subarea: Rigid-flex
   :kicad: no
   :altium: partial
   :orcad: unknown
   :allegro: yes
   :ticad: unassessed

   When a component is moved between rigid and flex regions, the editor shall automatically map it to the correct physical outer layer of the destination region.

   Allegro "dynamic zone-aware placement" moves parts to the database layer that is the flex outer layer; zone adherence check for placement.

   Sources:

   - [C-FLEX]
   - [C-ZONE]

Layer stack manager
-------------------

.. req:: Copper layer count and layer types
   :id: REQ_BRD_021
   :status: proposed
   :priority: must
   :area: BRD
   :subarea: Layer stack manager
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   The editor shall support configurable copper layer counts from 1 to at least 32 and allow each copper layer to be typed (signal, plane, mixed, jumper).

   KiCad stackup panel: 1-32 copper layers; layer types 'LT_SIGNAL/POWER/MIXED/JUMPER'. Altium: up to 128 signal and 16 plane layers; types Signal, Internal Plane. Allegro cross-section: Conductor/Plane.

   Sources:

   - pcbnew/board.h (LAYER_T)
   - pcbnew/board_stackup_manager/panel_board_stackup.cpp
   - [A-LSM]

.. req:: User layer naming
   :id: REQ_BRD_022
   :status: proposed
   :priority: must
   :area: BRD
   :subarea: Layer stack manager
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   The editor shall allow user names for every layer while keeping stable internal IDs, and use the names throughout UI and outputs.

   KiCad Board Setup 'Board Editor Layers' panel (rename copper and user layers). Altium Layer Name. Allegro subclass names.

   Sources:

   - pcbnew/dialogs/panel_setup_layers.cpp
   - [A-LSM]

.. req:: Dielectric and non-copper layers in stackup
   :id: REQ_BRD_023
   :status: proposed
   :priority: must
   :area: BRD
   :subarea: Layer stack manager
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   The stackup shall model dielectric (core, prepreg), solder mask, silkscreen, paste and surface finish layers with thickness, material, colour, Dk and loss tangent.

   KiCad stackup columns Layer, Type, Material, Thickness, Color, Epsilon R, Loss Tan; add/remove dielectric sublayers. Altium: Dk, Df, frequency, resin, Tg, roughness model. Allegro Cross-section Editor columns.

   Sources:

   - pcbnew/board_stackup_manager/panel_board_stackup_base.cpp
   - [A-LSM]
   - [C-XSEC]

.. req:: Materials library
   :id: REQ_BRD_024
   :status: proposed
   :priority: should
   :area: BRD
   :subarea: Layer stack manager
   :kicad: partial
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   The editor shall provide an editable materials library (dielectrics, copper weights, mask) with frequency-dependent properties that can be selected into the stackup.

   KiCad 'Dielectric list manager' with predefined materials (FR4, PTFE, polyimide, etc.). Altium 'Tools » Material Library' with manufacturer data. Allegro Material Editor ('material.cmx', replaces materials.dat), shared with Sigrity.

   Sources:

   - pcbnew/board_stackup_manager/dialog_dielectric_list_manager.cpp
   - pcbnew/board_stackup_manager/stackup_predefined_prms.cpp
   - [A-LSM]
   - [C-MAT]

.. req:: Board thickness calculation and adjustment
   :id: REQ_BRD_025
   :status: proposed
   :priority: must
   :area: BRD
   :subarea: Layer stack manager
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   The editor shall compute total board thickness from the stackup and offer to adjust dielectric thicknesses to meet a target thickness.

   KiCad "Board thickness from stackup" and 'Adjust Dielectric Thickness'. Altium shows total thickness and '.Total_Thickness' special string. Allegro cross-section totals.

   Sources:

   - pcbnew/board_stackup_manager/panel_board_stackup.cpp
   - [A-LSM]

.. req:: Stack symmetry
   :id: REQ_BRD_026
   :status: proposed
   :priority: could
   :area: BRD
   :subarea: Layer stack manager
   :kicad: no
   :altium: yes
   :orcad: unknown
   :allegro: unknown
   :ticad: unassessed

   The editor shall be able to enforce or check stackup symmetry about the centre and mirror edits to the symmetric layer.

   Altium 'Stack Symmetry' option with mirror. KiCad and Cadence: not found.

   Sources:

   - [A-LSM]

.. req:: Impedance profiles in the stackup
   :id: REQ_BRD_027
   :status: proposed
   :priority: should
   :area: BRD
   :subarea: Layer stack manager
   :kicad: partial
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed
   :links: REQ_RUL_142

   The stackup editor shall define named impedance profiles (single-ended, differential, microstrip, stripline, coplanar) per layer with reference layers, and calculate the required trace width/gap with a field solver.

   Altium Impedance tab (Top Ref/Bottom Ref, Etch, Trace Gap), profiles selectable in width rules. Allegro cross-section editor has a 2D field solver and impedance columns. KiCad has an "Impedance controlled" flag and a standalone calculator only; KiCad 10 adds tuning profiles in Board Setup but not stackup-coupled impedance solving.

   Sources:

   - pcbnew/board_stackup_manager/panel_board_stackup_base.cpp
   - pcbnew/dialogs/panel_setup_tuning_profiles.cpp
   - [A-LSM]
   - [C-XSEC]

.. req:: Via spans (blind, buried, micro, skip)
   :id: REQ_BRD_028
   :status: proposed
   :priority: must
   :area: BRD
   :subarea: Layer stack manager
   :kicad: partial
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   The stackup editor shall define the allowed via layer spans, including through, blind, buried, microvia and stacked/staggered microvia spans, and restrict via placement to them.

   Altium 'Via Types' tab (Thru/Blind/Buried, µVia, mirror). KiCad supports through, blind/buried and microvia via types with any start/end layer (no span table). Allegro defines via spans through padstacks and 'Setup > B/B Via Definitions'.

   Sources:

   - pcbnew/pcb_track.h
   - [A-LSM]

.. req:: Back-drill definition
   :id: REQ_BRD_029
   :status: proposed
   :priority: should
   :area: BRD
   :subarea: Layer stack manager
   :kicad: yes
   :altium: yes
   :orcad: unknown
   :allegro: yes
   :ticad: unassessed

   The editor shall support back-drilling of via and pad stubs, with spans or per-object settings (from top, bottom or both, must-not-cut layer, depth), and generate back-drill outputs.

   KiCad 10 padstack 'BACKDRILL_MODE' (NO/BOTTOM/TOP/BOTH) and 'POST_MACHINING_PROPS' (counterbore/countersink). Altium 'Back Drills' tab (first/last layer, mirror). Allegro 'Manufacture > NC > Backdrill Setup and Analysis' (High-Speed option).

   Sources:

   - pcbnew/padstack.h
   - pcbnew/dialogs/dialog_track_via_properties_base.h
   - [A-LSM]

.. req:: Counterbore and countersink holes
   :id: REQ_BRD_030
   :status: proposed
   :priority: could
   :area: BRD
   :subarea: Layer stack manager
   :kicad: yes
   :altium: yes
   :orcad: unknown
   :allegro: unknown
   :ticad: unassessed

   The editor shall support counterbored and countersunk holes with diameter, depth and angle, and include them in drill/fabrication output and 3D.

   KiCad 10 'PAD_DRILL_POST_MACHINING_MODE' (counterbore/countersink). Altium pad countersink/counterbore properties. Allegro: unknown.

   Sources:

   - pcbnew/padstack.h

.. req:: Embedded components and cavities
   :id: REQ_BRD_031
   :status: proposed
   :priority: could
   :area: BRD
   :subarea: Layer stack manager
   :kicad: no
   :altium: yes
   :orcad: unknown
   :allegro: yes
   :ticad: unassessed

   The editor shall allow components to be placed on internal layers in cavities, with cavity height, orientation (up/down) per layer, and corresponding fabrication data.

   Altium: cavity regions in footprint (Kind=Cavity, Cavity Height), layer Orientation in LSM, managed stacks. Allegro embedded component support (Miniaturization option) with DRC. KiCad: not supported.

   Sources:

   - [A-EMB]
   - https://community.cadence.com/cadence_blogs_8/b/pcb/posts/whats-new-in-allegro-x-pcb-editor-in-release-231

.. req:: Copper weight, roughness and plating parameters
   :id: REQ_BRD_032
   :status: proposed
   :priority: should
   :area: BRD
   :subarea: Layer stack manager
   :kicad: partial
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   The stackup shall record per-layer copper weight/thickness, surface roughness model and via plating thickness for use by impedance and analysis tools.

   Altium: Weight, Surface Roughness (model type, factor), Copper Resistance, Via Plating Thickness. Allegro: conductivity, roughness in cross-section. KiCad: thickness only.

   Sources:

   - [A-LSM]
   - pcbnew/board_stackup_manager/board_stackup.h

.. req:: Stackup templates, import and export
   :id: REQ_BRD_033
   :status: proposed
   :priority: should
   :area: BRD
   :subarea: Layer stack manager
   :kicad: partial
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   The editor shall save and load stackups as templates/files and export the stackup as a table (CSV/clipboard) and to fabrication formats (IPC-2581, ODB++).

   Altium Presets, Stackup Templates, Load/Save '.stackup', Export CSV, Simbeor export. KiCad 'Export to Clipboard', stackup in IPC-2581/ODB++ and Gerber job file. Allegro cross-section import/export (XML) and IPC-2581.

   Sources:

   - pcbnew/board_stackup_manager/panel_board_stackup.cpp
   - [A-LSM]

.. req:: Stackup table on the board
   :id: REQ_BRD_034
   :status: proposed
   :priority: should
   :area: BRD
   :subarea: Layer stack manager
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   The editor shall place an auto-updating stackup table and board characteristics table as drawing objects on the board.

   KiCad 'InteractiveDrawing.placeStackup', 'placeCharacteristics'. Altium Layer Stack Table object and Drill Table. Allegro cross-section chart ('Manufacture > Cross Section Chart').

   Sources:

   - pcbnew/tools/pcb_actions.cpp
   - [A-LSM]
   - https://community.cadence.com/cadence_technology_forums/pcb-design/f/allegro-x-pcb-editor/51537/cross-section-chart-and-table

.. req:: Stackup visualisation
   :id: REQ_BRD_035
   :status: proposed
   :priority: could
   :area: BRD
   :subarea: Layer stack manager
   :kicad: no
   :altium: yes
   :orcad: unknown
   :allegro: partial
   :ticad: unassessed

   The stackup editor shall show a 2D/3D cross-section preview of the stack including via spans.

   Altium Layerstack Visualizer (2D/3D). Allegro cross-section preview. KiCad: tabular only.

   Sources:

   - [A-LSM]

.. req:: Mechanical/user layers with types and pairs
   :id: REQ_BRD_036
   :status: proposed
   :priority: must
   :area: BRD
   :subarea: Layer stack manager
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   The editor shall provide an extensible set of named mechanical/user layers with assignable functions (assembly, courtyard, fabrication, dimensions, keep-out, board outline) and front/back layer pairing that swaps on flip.

   KiCad 'Add User Defined Layer...', User.1..n with types (front/back/auxiliary), F./B. layer pairs. Altium unlimited mechanical layers with Layer Type and layer pairs. Allegro classes/subclasses.

   Sources:

   - pcbnew/dialogs/panel_setup_layers.cpp
   - [A-LSM]

.. req:: Swap/remap layers
   :id: REQ_BRD_037
   :status: proposed
   :priority: should
   :area: BRD
   :subarea: Layer stack manager
   :kicad: yes
   :altium: partial
   :orcad: unknown
   :allegro: partial
   :ticad: unassessed
   :links: REQ_RTE_073

   The editor shall move all content from one layer to another, or swap content between layers, in one operation.

   KiCad 'GlobalEdit.swapLayers' (Swap Layers dialog). Altium layer move in LSM retains objects. Allegro 'Edit > Change' by subclass / 'Tools > Layer Swap'.

   Sources:

   - pcbnew/dialogs/dialog_swap_layers.cpp

.. req:: Single-sided and odd-layer boards
   :id: REQ_BRD_038
   :status: proposed
   :priority: should
   :area: BRD
   :subarea: Layer stack manager
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   The editor shall support single-layer boards (copper on one side only), including correct mask/silk handling and output.

   KiCad 1-layer option (9+). Altium single-layer stack by removing top or bottom. Allegro supports single-layer boards.

   Sources:

   - pcbnew/board_stackup_manager/panel_board_stackup_base.cpp
   - [A-LSM]

Board and design setup
----------------------

.. req:: Central board setup dialog
   :id: REQ_BRD_039
   :status: proposed
   :priority: must
   :area: BRD
   :subarea: Board and design setup
   :kicad: yes
   :altium: partial
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   The editor shall provide a single board setup dialog covering stackup, layers, text/graphics defaults, constraints, net classes, mask/paste, track/via presets, design rules and formatting.

   KiCad 'EditorControl.boardSetup' (Board Setup with panels: Layers, Stackup, Board Finish, Mask & Paste, Text & Graphics, Dimensions, Zones, Constraints, Pre-defined Sizes, Teardrops, Tuning, Net Classes, Custom Rules, Violation Severity). Altium Board Options + Properties panel + LSM + Rules editor. Allegro 'Setup > Design Parameters' plus Constraint Manager and Cross-section.

   Sources:

   - pcbnew/dialogs/dialog_board_setup.cpp
   - [A-GRID]

.. req:: Board extents and units
   :id: REQ_BRD_040
   :status: proposed
   :priority: must
   :area: BRD
   :subarea: Board and design setup
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   The editor shall define drawing extents/sheet size, display units (mm, mil, inch) and precision, switchable at any time without changing stored geometry.

   KiCad page settings and units toggle. Altium Properties panel (units, sheet). Allegro 'Setup > Design Parameters > Design' (user units, accuracy, extents).

   Sources:

   - pcbnew/dialogs/dialog_board_setup.cpp

.. req:: Origins (absolute, user, drill/placement)
   :id: REQ_BRD_041
   :status: proposed
   :priority: must
   :area: BRD
   :subarea: Board and design setup
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   The editor shall support a fixed absolute origin plus user-settable grid origin, local/relative origin and drill/place (auxiliary) origin used for outputs.

   KiCad 'common.Control.gridSetOrigin/gridResetOrigin', 'EditorControl.drillSetOrigin/drillResetOrigin', local origin (space bar). Altium 'Edit » Origin » Set'. Allegro 'Setup > Change Drawing Origin', datums.

   Sources:

   - common/tool/actions.cpp
   - pcbnew/tools/pcb_actions.cpp
   - pcbnew/dialogs/panel_pcbnew_display_origin.cpp

.. req:: Multiple grids and grid presets
   :id: REQ_BRD_042
   :status: proposed
   :priority: must
   :area: BRD
   :subarea: Board and design setup
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   The editor shall offer user-defined grid presets with fast switching, independent X/Y spacing, and separate grids per object type (components, routing, vias, text, graphics).

   KiCad grid list, fast grid 1/2, grid overrides for connected items, wires, vias, text, graphics ('common.Control.gridPreset', 'toggleGridOverrides'). Altium Grid Manager with object-purpose (Comp) grids and priorities, '.PCBGrid' export. Allegro 'Setup > Grids' per-layer etch/non-etch grids.

   Sources:

   - common/dialogs/panel_grid_settings.cpp
   - common/tool/actions.cpp
   - [A-GRID]

.. req:: Local and polar grids
   :id: REQ_BRD_043
   :status: proposed
   :priority: could
   :area: BRD
   :subarea: Board and design setup
   :kicad: partial
   :altium: yes
   :orcad: unknown
   :allegro: partial
   :ticad: unassessed

   The editor shall support local Cartesian grids over a region (with rotation) and polar grids with origin, angular step and radial step.

   Altium Grid Manager: local Cartesian and Polar Grid Editor (origin, angular range). Allegro supports angular placement via 'Place > Polar'/datum; KiCad has no polar grid (polar coordinates in dialogs only).

   Sources:

   - [A-GRID]
   - pcbnew/dialogs/dialog_position_relative_base.cpp

.. req:: Default track widths, via sizes and diff pair presets
   :id: REQ_BRD_044
   :status: proposed
   :priority: must
   :area: BRD
   :subarea: Board and design setup
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   The editor shall store lists of predefined track widths, via sizes and differential-pair dimensions selectable during routing.

   KiCad Board Setup 'Pre-defined Sizes' (tracks, vias, diff pairs). Altium width/via rules preferred values and favourite widths. Allegro Constraint Manager physical CSets.

   Sources:

   - pcbnew/dialogs/panel_setup_tracks_and_vias.cpp

.. req:: Text and graphics defaults per layer class
   :id: REQ_BRD_045
   :status: proposed
   :priority: must
   :area: BRD
   :subarea: Board and design setup
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   The editor shall define default line width, text size, thickness, italic and keep-upright per layer class (silk, copper, edge, courtyard, fab, other).

   KiCad 'Text & Graphics' panel per layer class. Altium Preferences PCB Defaults. Allegro 'Setup > Design Parameters > Text' (text blocks).

   Sources:

   - pcbnew/dialogs/panel_setup_text_and_graphics.cpp

.. req:: Dimension defaults
   :id: REQ_BRD_046
   :status: proposed
   :priority: should
   :area: BRD
   :subarea: Board and design setup
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   The editor shall define default dimension styles (units, precision, prefix/suffix, arrow size, text position, extension line offsets).

   KiCad 'Dimensions' setup panel. Altium dimension defaults in Preferences. Allegro Dimension Environment parameters.

   Sources:

   - pcbnew/dialogs/panel_setup_dimensions.cpp

.. req:: Solder mask and paste global settings
   :id: REQ_BRD_047
   :status: proposed
   :priority: must
   :area: BRD
   :subarea: Board and design setup
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   The editor shall set board-level solder mask expansion, minimum mask web, mask-to-copper clearance, paste absolute/relative clearance and via tenting (front/back), overridable per footprint and pad.

   KiCad 'Mask & Paste' panel (expansion, min web width, mask-to-copper clearance, bridged apertures, tent vias front/back, paste clearance/relative). Altium Solder Mask Expansion and Paste Mask Expansion rules, tenting. Allegro padstack mask/paste definitions and DFM rules.

   Sources:

   - pcbnew/dialogs/panel_setup_mask_and_paste.cpp

.. req:: Zone/plane defaults
   :id: REQ_BRD_048
   :status: proposed
   :priority: should
   :area: BRD
   :subarea: Board and design setup
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   The editor shall define default copper zone properties (clearance, minimum width, thermal relief, fill mode, hatch) applied to new zones.

   KiCad 'Zones' setup panel and hatch offset panel. Altium Polygon defaults and Plane rules. Allegro 'Shape > Global Dynamic Params'.

   Sources:

   - pcbnew/dialogs/panel_setup_zones.cpp
   - pcbnew/dialogs/panel_setup_zone_hatch_offsets.cpp

.. req:: Board and project text variables
   :id: REQ_BRD_049
   :status: proposed
   :priority: should
   :area: BRD
   :subarea: Board and design setup
   :kicad: yes
   :altium: yes
   :orcad: partial
   :allegro: partial
   :ticad: unassessed
   :links: REQ_OUT_094

   The editor shall support board-level text variables/special strings (title, revision, date, board thickness, layer name) substituted in text on the board.

   KiCad text variables (project) and '${LAYER}' etc. Altium special strings ('.Total_Thickness', '.Layer_Name'). Allegro uses text parameters and drawing title blocks.

   Sources:

   - pcbnew/dialogs/panel_setup_formatting.cpp
   - [A-LSM]

.. req:: Import settings from another board
   :id: REQ_BRD_050
   :status: proposed
   :priority: should
   :area: BRD
   :subarea: Board and design setup
   :kicad: yes
   :altium: partial
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   Also covers LIB_124 (the same feature as surveyed in another area).

   The editor shall import selected setup categories (layers, stackup, rules, net classes, defaults) from another design file.

   KiCad 'Import Settings from Another Board' dialog. Altium imports rules and stackup separately. Allegro 'File > Import > Techfile' and 'Tools > Technology File'.

   Sources:

   - pcbnew/dialogs/dialog_import_settings.cpp

.. req:: Board templates
   :id: REQ_BRD_051
   :status: proposed
   :priority: should
   :area: BRD
   :subarea: Board and design setup
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   The editor shall create new boards from templates containing outline, stackup, layers, rules, title block and mechanical features.

   KiCad project templates. Altium Board templates/Workspace templates. Allegro '.brd' seed files and technology files.

   Sources:

   - https://docs.kicad.org/ (project templates)
   - [A-LSM]

.. req:: Angle snap and placement rotation step
   :id: REQ_BRD_052
   :status: proposed
   :priority: must
   :area: BRD
   :subarea: Board and design setup
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   The editor shall let the user set the default rotation increment and angle-snapping mode for placement and graphics.

   KiCad rotation angle setting and 'EditorControl.angleSnapModeChanged'. Altium Rotation Step in Preferences. Allegro 'Setup > Design Parameters > Mirror/Rotation'.

   Sources:

   - pcbnew/tools/pcb_actions.cpp

Interactive component placement
-------------------------------

.. req:: Place component from library or netlist
   :id: REQ_BRD_053
   :status: proposed
   :priority: must
   :area: BRD
   :subarea: Interactive component placement
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   The editor shall place footprints from the library, from a pending netlist/ECO list, or by reference designator search, attaching them to the cursor for interactive positioning.

   KiCad 'EditorControl.placeFootprint', footprint chooser, 'InteractiveEdit.FindMove' (find and move by reference). Altium Components panel drag, 'Edit » Move » Component' (Choose Component dialog: Jump to/Move to cursor). Allegro 'Place > Manually' (Placement List by refdes/part/symbol). Presto ECO placement.

   Sources:

   - pcbnew/tools/pcb_actions.cpp
   - [A-ADV]
   - [C-QP]

.. req:: Move with reference point and exact move
   :id: REQ_BRD_054
   :status: proposed
   :priority: must
   :area: BRD
   :subarea: Interactive component placement
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   The editor shall move selections by dragging (with choice of anchor/reference point) or by an exact absolute or relative offset entered numerically (Cartesian or polar).

   KiCad 'InteractiveMove.move', 'moveWithReference', 'InteractiveEdit.moveExact', 'PositionRelative.positionRelative' (relative to item, grid or local origin, polar). Altium Properties panel X/Y and 'Edit » Move » Move Selection by X, Y'. Allegro 'Move' with point options and 'ix/iy' command-line coordinates.

   Sources:

   - pcbnew/tools/pcb_actions.cpp
   - pcbnew/tools/position_relative_tool.cpp
   - [A-COMP]

.. req:: Move individually
   :id: REQ_BRD_055
   :status: proposed
   :priority: should
   :area: BRD
   :subarea: Interactive component placement
   :kicad: yes
   :altium: yes
   :orcad: partial
   :allegro: yes
   :ticad: unassessed

   The editor shall move each item of a multi-selection one after another in a single command.

   KiCad 'InteractiveMove.moveIndividually'. Altium Reposition Selected Components (in selection order). Allegro 'Place > Manually' sequential placement.

   Sources:

   - pcbnew/tools/pcb_actions.cpp
   - [A-ADV]

.. req:: Rotate by any angle
   :id: REQ_BRD_056
   :status: proposed
   :priority: must
   :area: BRD
   :subarea: Interactive component placement
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   The editor shall rotate selected components by the configured increment or an arbitrary entered angle, about the component origin or a selection centre.

   KiCad 'rotateCw/rotateCcw', properties dialog angle. Altium Spacebar/Shift+Spacebar and Rotation field; 'Tools » Optimize Component Rotation'. Allegro 'Edit > Spin', rotation in Placement mode.

   Sources:

   - pcbnew/tools/pcb_actions.cpp
   - [A-COMP]

.. req:: Flip component to the opposite side
   :id: REQ_BRD_057
   :status: proposed
   :priority: must
   :area: BRD
   :subarea: Interactive component placement
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   The editor shall flip components to the opposite board side, mirroring geometry and remapping all paired layers, with a configurable flip axis.

   KiCad 'InteractiveEdit.flip' (left/right or top/bottom flip preference). Altium Layer property / L key while dragging. Allegro 'Edit > Mirror' / 'Place > Mirror'.

   Sources:

   - pcbnew/tools/pcb_actions.cpp
   - [A-COMP]

.. req:: Swap positions of components
   :id: REQ_BRD_058
   :status: proposed
   :priority: should
   :area: BRD
   :subarea: Interactive component placement
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   The editor shall swap the positions (and orientations, sides) of two or more selected components.

   KiCad 'InteractiveEdit.swap'. Altium 'Swap Components'. Allegro 'Place > Swap > Components'.

   Sources:

   - pcbnew/tools/pcb_actions.cpp
   - [A-ADV]

.. req:: Align and distribute
   :id: REQ_BRD_059
   :status: proposed
   :priority: must
   :area: BRD
   :subarea: Interactive component placement
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   The editor shall align selected components on left/right/top/bottom/centre lines and distribute them by equal centre spacing or equal gaps, horizontally and vertically.

   KiCad 'AlignAndDistribute.alignTop/Bottom/Left/Right/CenterX/CenterY', 'distributeHorizontallyCenters/Gaps', 'distributeVerticallyCenters/Gaps'. Altium 'Align' submenu (align, distribute, increase/decrease spacing). OrCAD X / Allegro Align Components in Properties panel / Placement Edit (needs 3+ for distribute).

   Sources:

   - pcbnew/tools/align_distribute_tool.cpp
   - [C-ALIGN]
   - https://www.altium.com/documentation/altium-designer/pcb-placement-editing-techniques

.. req:: Align to reference component or pad
   :id: REQ_BRD_060
   :status: proposed
   :priority: should
   :area: BRD
   :subarea: Interactive component placement
   :kicad: partial
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   The editor shall align a selection to a chosen anchor item (e.g. the first selected or a locked part) rather than the selection extremes, including pad-to-pad alignment.

   KiCad aligns to the locked item or the item under the cursor. Altium 'Align To Grid' and align to selection anchor; Shift-alignment to pads. Allegro alignment to a reference component in Placement Edit mode.

   Sources:

   - pcbnew/tools/align_distribute_tool.cpp
   - [A-ADV]
   - [C-ALIGN]

.. req:: Interactive alignment guides during move
   :id: REQ_BRD_061
   :status: proposed
   :priority: should
   :area: BRD
   :subarea: Interactive component placement
   :kicad: partial
   :altium: yes
   :orcad: unknown
   :allegro: unknown
   :ticad: unassessed

   While moving components, the editor shall display dynamic alignment guides to edges, centres and pads of nearby components and snap to them.

   Altium Smart Component Alignment (Ctrl: component boundaries; Shift: pads). KiCad construction-geometry snapping and snap lines ('construction_manager') for points/lines of nearby items. Cadence: alignment guides not confirmed.

   Sources:

   - common/tool/construction_manager.cpp
   - pcbnew/tools/pcb_grid_helper.cpp
   - [A-ADV]

.. req:: Snap to grid, pads and object geometry
   :id: REQ_BRD_062
   :status: proposed
   :priority: must
   :area: BRD
   :subarea: Interactive component placement
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   The editor shall snap cursor and moved objects to the active grid and to object features (pad centres, component origins, line ends, midpoints, centres, intersections), with snap types individually switchable.

   KiCad grid helper with magnetic pads/graphics and snap to anchors. Altium Snap Options (Snap to Board Shape, object hotspots) and Smart Component Snap to nearest pad. Allegro 'Snap Pick To' (pin, segment vertex, intersection).

   Sources:

   - pcbnew/tools/pcb_grid_helper.cpp
   - [A-ADV]
   - [A-GRID]

.. req:: Move to grid
   :id: REQ_BRD_063
   :status: proposed
   :priority: could
   :area: BRD
   :subarea: Interactive component placement
   :kicad: no
   :altium: yes
   :orcad: unknown
   :allegro: unknown
   :ticad: unassessed

   The editor shall snap off-grid component origins of a selection onto the current placement grid in one command.

   Altium 'Move Components to Grid' (Tools » Component Placement / Align to Grid). KiCad: no single command (move snaps). Allegro: 'Place > Move to grid' not confirmed.

   Sources:

   - https://www.altium.com/documentation/altium-designer/pcb-placement-editing-techniques

.. req:: Push placement (shove components)
   :id: REQ_BRD_064
   :status: proposed
   :priority: should
   :area: BRD
   :subarea: Interactive component placement
   :kicad: no
   :altium: yes
   :orcad: unknown
   :allegro: unknown
   :ticad: unassessed

   The editor shall offer a placement mode in which the moved component pushes neighbouring unlocked components aside to maintain component clearance, and an avoid mode that stops at the nearest legal position.

   Altium placement modes cycled with R: Ignore Obstacles, Push Obstacles, Avoid Obstacles (locked parts not pushed). KiCad: no component shove (only courtyard collision display). Cadence: not confirmed.

   Sources:

   - [A-ADV]

.. req:: Drag with attached routing
   :id: REQ_BRD_065
   :status: proposed
   :priority: should
   :area: BRD
   :subarea: Interactive component placement
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   When a placed component is moved, the editor shall keep connected tracks attached, either stretching them or re-routing them, according to a user choice.

   KiCad drag ('InteractiveRouter.InlineDrag' / drag footprints with tracks). Altium drag with connected tracks option. Presto moves components and dynamically adjusts routed traces; Allegro 'Slide' / move with stretch etch option.

   Sources:

   - pcbnew/tools/pcb_actions.cpp
   - https://community.cadence.com/cadence_technology_forums/orcadx/f/orcad-x-presto-pcb/62979/how-to-move-or-align-components-objects-in-orcad-x-presto

.. req:: Ratsnest and placement guidance during move
   :id: REQ_BRD_066
   :status: proposed
   :priority: should
   :area: BRD
   :subarea: Interactive component placement
   :kicad: partial
   :altium: yes
   :orcad: partial
   :allegro: partial
   :ticad: unassessed

   The editor shall update ratsnest connections live while moving and optionally show the optimal-position vector (centroid of connections) for the moved component.

   KiCad dynamic ratsnest ('Control.updateLocalRatsnest', hide dynamic ratsnest). Altium Optimal Placement Vector / Component Positioning Guide. Allegro rats display and placement "rats" options.

   Sources:

   - pcbnew/tools/pcb_actions.cpp
   - [A-ADV]

.. req:: Lock and unlock placement
   :id: REQ_BRD_067
   :status: proposed
   :priority: must
   :area: BRD
   :subarea: Interactive component placement
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   The editor shall lock components (and other items) so they cannot be moved accidentally, with lock state visible and bulk-editable.

   KiCad 'EditorControl.lock/unlock/toggleLock'. Altium Locked property, Primitives/Strings locks. Allegro 'Edit > Fix/Unfix' (FIXED property).

   Sources:

   - pcbnew/tools/pcb_actions.cpp
   - [A-COMP]

.. req:: Duplicate and paste special
   :id: REQ_BRD_068
   :status: proposed
   :priority: must
   :area: BRD
   :subarea: Interactive component placement
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   The editor shall duplicate selections with optional reference-designator increment and paste with options (keep net names, place at original location, array).

   KiCad duplicate / duplicate-increment, 'copyWithReference', paste special. Altium 'Edit » Paste Special' (Paste Array, keep net name, duplicate designator). Allegro 'Edit > Copy', Presto Paste Special.

   Sources:

   - pcbnew/tools/pcb_actions.cpp
   - [A-COMP]
   - https://community.cadence.com/cadence_technology_forums/orcadx/f/orcad-x-presto-pcb/58546/how-to-create-keepout-shapes-and-define-constraint-regions

.. req:: Component text handling
   :id: REQ_BRD_069
   :status: proposed
   :priority: must
   :area: BRD
   :subarea: Interactive component placement
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   The editor shall move, rotate, resize and hide reference/value texts independently of the component and reset them to library positions.

   KiCad footprint text editing and "Update/reset text positions" in exchange footprints. Altium designator/comment handles, Hide/Show Designator, 'Component Text Autoposition'. Allegro refdes text on silk and assembly subclasses.

   Sources:

   - pcbnew/dialogs/dialog_exchange_footprints_base.cpp
   - [A-COMP]

.. req:: Assembly designator layer
   :id: REQ_BRD_070
   :status: proposed
   :priority: should
   :area: BRD
   :subarea: Interactive component placement
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   The editor shall maintain separate reference-designator text on assembly layers in addition to silkscreen, auto-placed at component centre.

   KiCad '${REFERENCE}' on F.Fab/B.Fab. Altium 'Tools » Add Designators for Assembly Drawing'. Allegro RefDes/Assembly_Top subclasses.

   Sources:

   - [A-COMP]

.. req:: Flip board view
   :id: REQ_BRD_071
   :status: proposed
   :priority: should
   :area: BRD
   :subarea: Interactive component placement
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   The editor shall display the board as viewed from the bottom (mirrored) for placing and editing back-side components.

   KiCad 'Control.flipBoard'. Altium 'View » Flip Board'. Allegro/Presto bottom view ('View > Flip Design').

   Sources:

   - pcbnew/tools/pcb_actions.cpp

.. req:: Selection filters for placement
   :id: REQ_BRD_072
   :status: proposed
   :priority: must
   :area: BRD
   :subarea: Interactive component placement
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   The editor shall filter selections by object type, side, locked state and layer so only components (or only specific items) are picked during placement.

   KiCad selection filter panel ('InteractiveSelection.FilterSelection'). Altium Selection Filter. Allegro Find filter / Placement Edit application mode.

   Sources:

   - pcbnew/tools/pcb_selection_tool.cpp

.. req:: Placement application mode
   :id: REQ_BRD_073
   :status: proposed
   :priority: could
   :area: BRD
   :subarea: Interactive component placement
   :kicad: partial
   :altium: partial
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   The editor shall provide a placement-focused editing mode where single-click selects and drags components, context menus show placement commands and routing objects are ignored.

   Allegro/OrCAD X 'Placement Edit' application mode. Altium/KiCad achieve this with selection filters.

   Sources:

   - [C-REP]

.. req:: Explode / add primitives to component
   :id: REQ_BRD_074
   :status: proposed
   :priority: could
   :area: BRD
   :subarea: Interactive component placement
   :kicad: partial
   :altium: yes
   :orcad: unknown
   :allegro: partial
   :ticad: unassessed

   The editor shall convert a placed component into free primitives and add free primitives to a placed component.

   Altium 'Explode Component to Free Primitives', 'Add Selected Primitives to Component'. KiCad: edit footprint in place and save to board ('ModuleEditor.loadFootprintFromBoard/saveFootprintToBoard'). Allegro: 'Refresh Symbol'/symbol edit.

   Sources:

   - pcbnew/tools/pcb_actions.cpp
   - [A-COMP]

Placement automation and cross-probing
--------------------------------------

.. req:: Initial spread of unplaced components
   :id: REQ_BRD_075
   :status: proposed
   :priority: must
   :area: BRD
   :subarea: Placement automation and cross-probing
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   On netlist import, the editor shall place new components off-board or in a defined area in a compact, grouped arrangement (by sheet, room or value) rather than stacked.

   KiCad spreads new footprints ('spread_footprints') and 'packAndMoveFootprints'. Altium places new components to the right of the board grouped by room. OrCAD X Quickplace (by room, net name, refdes; Around Package Keepin), Presto 'ECO > Quickplace Components'.

   Sources:

   - pcbnew/autorouter/spread_footprints.cpp
   - [C-QP]

.. req:: Pack and arrange selected components
   :id: REQ_BRD_076
   :status: proposed
   :priority: should
   :area: BRD
   :subarea: Placement automation and cross-probing
   :kicad: partial
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   The editor shall arrange a selection of components compactly inside a user-drawn rectangle, inside their room, or outside the board.

   Altium 'Arrange Within Room', 'Arrange Within Rectangle', 'Arrange Outside Board'. KiCad 'InteractiveEdit.packAndMoveFootprints'. Allegro Quickplace by room / 'Place > Autoplace'.

   Sources:

   - pcbnew/tools/pcb_actions.cpp
   - [A-ADV]
   - [C-QP]

.. req:: Cross-placement from schematic selection
   :id: REQ_BRD_078
   :status: proposed
   :priority: should
   :area: BRD
   :subarea: Placement automation and cross-probing
   :kicad: partial
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   The editor shall place, one after another or as a cluster, the components selected in the schematic, attaching them to the cursor in the board editor.

   Altium Reposition Selected Components with cross-select order. OrCAD X cross-placement (place parts selected in Capture). KiCad selects synced items and grabs them via move.

   Sources:

   - [A-ADV]
   - [C-XSEL]
   - https://www.ema-eda.com/how-to-page/how-to-place-components-on-the-pcb-from-the-schematic/

.. req:: Select by sheet / hierarchy
   :id: REQ_BRD_079
   :status: proposed
   :priority: must
   :area: BRD
   :subarea: Placement automation and cross-probing
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   The editor shall select all components belonging to a schematic sheet, hierarchical block or component class for collective placement.

   KiCad 'InteractiveSelection.SelectOnSheet', 'SelectSameSheet'. Altium component classes per sheet, select by room/class. Allegro Quickplace / Find by schematic page or property.

   Sources:

   - pcbnew/tools/pcb_actions.cpp

.. req:: Place from file
   :id: REQ_BRD_080
   :status: proposed
   :priority: should
   :area: BRD
   :subarea: Placement automation and cross-probing
   :kicad: partial
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   The editor shall position components from an external placement (pick-and-place/XY) file and export placement files for reuse.

   Altium 'Place From File'. OrCAD X/Allegro placement files ('File > Import > Placement'). KiCad exports position files but imports placement only via footprint associations/scripting.

   Sources:

   - [A-ADV]
   - https://resources.pcb.cadence.com/orcad-x-how-to-series/orcad-x-how-to-use-placement-files
   - pcbnew/dialogs/dialog_gen_footprint_position.cpp

.. req:: Automatic placement
   :id: REQ_BRD_081
   :status: proposed
   :priority: could
   :area: BRD
   :subarea: Placement automation and cross-probing
   :kicad: partial
   :altium: partial
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   The editor shall provide constraint-aware automatic placement of selected or off-board components respecting rooms, keep-outs, sides and clustering by connectivity.

   KiCad 'Autoplacer.autoplaceSelected/autoplaceOffboard' (basic). Allegro 'Place > Autoplace' and Allegro X AI placement (rooms, class-to-class spacing). Altium: auto-placer removed/legacy.

   Sources:

   - pcbnew/autorouter/ar_autoplacer.cpp
   - [C-ROOMS]

.. req:: Geographic re-annotation
   :id: REQ_BRD_082
   :status: proposed
   :priority: should
   :area: BRD
   :subarea: Placement automation and cross-probing
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   Also covers LIB_115 (the same feature as surveyed in another area).

   The editor shall renumber reference designators by board position (configurable direction, side, starting number) and back-annotate the schematic.

   KiCad 'ReannotateTool.ShowReannotateDialog' (Geographical Reannotate). Altium 'Tools » Re-Annotate'. Allegro 'Logic > Auto Rename Refdes'.

   Sources:

   - pcbnew/dialogs/dialog_board_reannotate.cpp

.. req:: Placement density / congestion visualisation
   :id: REQ_BRD_083
   :status: proposed
   :priority: could
   :area: BRD
   :subarea: Placement automation and cross-probing
   :kicad: no
   :altium: no
   :orcad: unknown
   :allegro: unknown
   :ticad: unassessed

   The editor shall display a placement density or connection-congestion map to guide component spreading.

   Allegro X AI placement and density analysis; Allegro "Density" and rats congestion views. Not found in KiCad or Altium (Altium has heat map only for PDN Analyzer). Unverified for Cadence in public docs.

   Sources:

   - [C-241]

.. req:: Placement statistics and board utilisation
   :id: REQ_BRD_084
   :status: proposed
   :priority: should
   :area: BRD
   :subarea: Placement automation and cross-probing
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed
   :links: REQ_RUL_137

   The editor shall report component counts by type and side, placed/unplaced counts, board area and component area utilisation.

   KiCad 'InspectionTool.ShowBoardStatistics'. Altium Board Information/Report. Allegro 'Tools > Reports > Placed/Unplaced Components'.

   Sources:

   - pcbnew/dialogs/dialog_board_statistics.cpp

Rooms, rule areas and keep-outs
-------------------------------

.. req:: Rooms / placement areas
   :id: REQ_BRD_085
   :status: proposed
   :priority: must
   :area: BRD
   :subarea: Rooms, rule areas and keep-outs
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   The editor shall support rooms (placement areas) bound to a set of components (by sheet, class, group or property) that move their contents when moved and flag members placed outside.

   KiCad rule area "Placement" tab: place items from sheet / component class / group, with 'Multichannel.generatePlacementRuleAreas'. Altium Rooms (auto-generated per sheet, Room Definition rule, Arrange Within Room). Allegro/OrCAD X Rooms (ROOM property, Quickplace by room, max height).

   Sources:

   - pcbnew/dialogs/panel_rule_area_properties_placement_base.cpp
   - pcbnew/dialogs/dialog_multichannel_generate_rule_areas.cpp
   - [A-ROOM]
   - [C-ROOMS]

.. req:: Automatic room generation
   :id: REQ_BRD_086
   :status: proposed
   :priority: should
   :area: BRD
   :subarea: Rooms, rule areas and keep-outs
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   The editor shall generate rooms automatically from schematic sheets or component classes, sized to their contents.

   KiCad 'Generate Placement Rule Areas'. Altium rooms created on ECO for each schematic sheet/channel. Allegro rooms from schematic ROOM property.

   Sources:

   - pcbnew/tools/multichannel_tool.cpp
   - [A-ROOM]

.. req:: Rooms with region-specific rules
   :id: REQ_BRD_087
   :status: proposed
   :priority: must
   :area: BRD
   :subarea: Rooms, rule areas and keep-outs
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   The editor shall allow design rules (clearance, width, height, via style) to be scoped to a room or area.

   KiCad custom rules with 'insideArea()'/'enclosedByArea()' conditions. Altium 'WithinRoom()' query. Allegro constraint regions.

   Sources:

   - pcbnew/dialogs/panel_setup_rules_help_8expression_functions.md
   - [C-KO]

.. req:: Keep-out areas by object type
   :id: REQ_BRD_088
   :status: proposed
   :priority: must
   :area: BRD
   :subarea: Rooms, rule areas and keep-outs
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   The editor shall support keep-out areas on chosen layers that individually prohibit tracks, vias, pads, copper pours and footprints (courtyards).

   KiCad rule area Keepout tab: Keep out tracks, vias, pads, zone fills, footprints. Altium keep-out layer and per-layer keepouts with restrictions (Via, Track, Copper, SMD Pad, TH Pad). Allegro Route Keepout, Via Keepout, Package Keepout, Shape Keepout.

   Sources:

   - pcbnew/dialogs/panel_rule_area_properties_keepout_base.cpp
   - [C-KO]

.. req:: Keep-in areas
   :id: REQ_BRD_089
   :status: proposed
   :priority: should
   :area: BRD
   :subarea: Rooms, rule areas and keep-outs
   :kicad: partial
   :altium: partial
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   The editor shall support keep-in areas (package keep-in, route keep-in) restricting placement and routing to inside a boundary.

   Allegro/OrCAD X 'Setup > Areas > Package Keepin / Route Keepin' (Quickplace Around Package Keepin). Altium: board outline clearance and room "Keep Objects Inside". KiCad: emulated via keep-outs and edge clearance only.

   Sources:

   - [C-QP]
   - [C-IDX]
   - [A-ROOM]

.. req:: Height-restricted areas
   :id: REQ_BRD_090
   :status: proposed
   :priority: should
   :area: BRD
   :subarea: Rooms, rule areas and keep-outs
   :kicad: no
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   The editor shall define areas with minimum/maximum component height limits per side and flag components whose height violates them.

   Altium Height rule scoped to a room (KB: restrict placement by height). Allegro Package Keepout with PACKAGE_HEIGHT_MIN/MAX; rooms with max height. KiCad has no component height property or height DRC.

   Sources:

   - https://www.altium.com/documentation/knowledge-base/altium-designer/how-to-create-an-area-on-the-pcb-where-component-footprint-placement-is-restricted-based-upon-footprint-height
   - [C-HGT]

.. req:: Component height attribute
   :id: REQ_BRD_091
   :status: proposed
   :priority: should
   :area: BRD
   :subarea: Rooms, rule areas and keep-outs
   :kicad: no
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   Each footprint shall carry a component height (and optional stand-off) used for height checks, derived from the 3D model when present with manual override.

   Altium footprint Height property, falls back when no 3D body; tallest 3D body used otherwise. Allegro PACKAGE_HEIGHT_MAX/MIN on place bound. KiCad: no height property.

   Sources:

   - [A-HGT]
   - [C-HGT]

.. req:: Convert shapes to rule areas
   :id: REQ_BRD_092
   :status: proposed
   :priority: should
   :area: BRD
   :subarea: Rooms, rule areas and keep-outs
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   The editor shall convert selected closed graphics into keep-out/rule areas or zones and back.

   KiCad 'Convert.convertToKeepout', 'convertToZone'. Altium 'Tools » Convert' (region to keepout). Allegro 'Shape > Change Shape Type'.

   Sources:

   - pcbnew/tools/convert_tool.cpp

.. req:: Footprint-embedded keep-outs
   :id: REQ_BRD_093
   :status: proposed
   :priority: should
   :area: BRD
   :subarea: Rooms, rule areas and keep-outs
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   Footprints shall be able to contain their own keep-out/rule areas that move with the component.

   KiCad footprint rule areas. Altium footprint keepouts. Allegro symbol-level route/via keepouts.

   Sources:

   - pcbnew/footprint.h

.. req:: Side-of-board placement restrictions
   :id: REQ_BRD_094
   :status: proposed
   :priority: should
   :area: BRD
   :subarea: Rooms, rule areas and keep-outs
   :kicad: partial
   :altium: yes
   :orcad: unknown
   :allegro: yes
   :ticad: unassessed

   The editor shall restrict components or classes to a board side (top only / bottom only) and flag violations.

   Altium Permitted Layers rule. Allegro placement constraint ('PLACE_TOP/BOTTOM'), DFA. KiCad custom rules can assert footprint side ('assertion' with 'A.Layer').

   Sources:

   - pcbnew/drc/drc_rule_parser.cpp

.. req:: Component orientation restrictions
   :id: REQ_BRD_095
   :status: proposed
   :priority: could
   :area: BRD
   :subarea: Rooms, rule areas and keep-outs
   :kicad: partial
   :altium: yes
   :orcad: unknown
   :allegro: yes
   :ticad: unassessed

   The editor shall restrict allowed component rotations (e.g. 0/90 only) by class and flag violations.

   Altium Component Orientations rule. Allegro placement orientation constraint. KiCad via custom 'assertion' rules on orientation.

   Sources:

   - pcbnew/drc/drc_rule_parser.cpp

Groups, arrays and layout reuse
-------------------------------

.. req:: Groups
   :id: REQ_BRD_096
   :status: proposed
   :priority: must
   :area: BRD
   :subarea: Groups, arrays and layout reuse
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   The editor shall group arbitrary items (components, tracks, graphics, zones) into named, nestable groups that select and move as one, with enter/leave group editing.

   KiCad 'common.Interactive.group/ungroup/addToGroup/removeFromGroup/groupEnter/groupLeave', group properties. Altium Unions ('Tools » Convert » Create Union') and component groups. Allegro groups ('Edit > Group'), modules.

   Sources:

   - common/tool/actions.cpp
   - pcbnew/tools/pcb_group_tool.cpp

.. req:: Rectangular array / step and repeat
   :id: REQ_BRD_097
   :status: proposed
   :priority: must
   :area: BRD
   :subarea: Groups, arrays and layout reuse
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   The editor shall duplicate or arrange a selection as a rectangular array with row/column counts, spacing, stagger and offsets, with configurable reference/pad renumbering.

   KiCad 'Array.createArray' grid array (counts, spacing, stagger, numbering schemes, Duplicate vs Arrange selection, keep or assign unique designators). Altium 'Paste Array' (linear). Allegro 'Edit > Copy' with X/Y count and spacing.

   Sources:

   - pcbnew/dialogs/dialog_create_array_base.cpp
   - pcbnew/tools/array_tool.cpp

.. req:: Circular array
   :id: REQ_BRD_098
   :status: proposed
   :priority: should
   :area: BRD
   :subarea: Groups, arrays and layout reuse
   :kicad: yes
   :altium: yes
   :orcad: unknown
   :allegro: partial
   :ticad: unassessed

   The editor shall duplicate or arrange a selection around a centre point with angle step, count, start angle and optional rotation of items.

   KiCad circular array (centre, angle, count, rotate items). Altium Paste Array (circular). Allegro 'Place > Polar' / copy with rotation (partial).

   Sources:

   - pcbnew/dialogs/dialog_create_array_base.cpp

.. req:: Multi-channel layout replication
   :id: REQ_BRD_099
   :status: proposed
   :priority: must
   :area: BRD
   :subarea: Groups, arrays and layout reuse
   :kicad: yes
   :altium: yes
   :orcad: unknown
   :allegro: yes
   :ticad: unassessed

   For repeated channels, the editor shall copy placement, routing and other items from a reference channel to all matching channels, matching components by schematic hierarchy and anchoring by a chosen component.

   KiCad 'Multichannel.repeatLayout' (reference rule area, anchor footprint, copy placement/routing/other items, group with targets, include locked items). Altium 'Copy Room Formats' with channel classes. Allegro/OrCAD X 'Place Replicate' (create/apply/update modules, mapping dialog).

   Sources:

   - pcbnew/tools/multichannel_tool.cpp
   - pcbnew/dialogs/dialog_multichannel_repeat_layout_base.cpp
   - [A-MC]
   - [C-REP]

.. req:: Manual mapping for replication
   :id: REQ_BRD_100
   :status: proposed
   :priority: should
   :area: BRD
   :subarea: Groups, arrays and layout reuse
   :kicad: partial
   :altium: partial
   :orcad: unknown
   :allegro: yes
   :ticad: unassessed

   When automatic matching between source and target circuits fails, the editor shall present a mapping dialog for manual component correspondence.

   Allegro Place Replicate Unmatched Component Interface ('plc_rep_show_matching_dialog'). Altium Confirm Channel Format Copy. KiCad reports per-target status/details only.

   Sources:

   - https://community.cadence.com/cadence_technology_forums/pcb-design/f/allegro-x-pcb-editor/59084/place-replicate-apply-force-manual-mapping
   - pcbnew/dialogs/dialog_multichannel_repeat_layout.cpp

.. req:: Update replicated instances
   :id: REQ_BRD_101
   :status: proposed
   :priority: should
   :area: BRD
   :subarea: Groups, arrays and layout reuse
   :kicad: yes
   :altium: yes
   :orcad: unknown
   :allegro: yes
   :ticad: unassessed

   The editor shall update all instances of a replicated block after the source is changed, preserving instance-specific nets.

   Allegro 'Place Replicate Update'. KiCad re-run Repeat Layout. Altium re-run Copy Room Formats.

   Sources:

   - [C-REP]
   - pcbnew/tools/multichannel_tool.cpp

.. req:: Reusable layout blocks in a library
   :id: REQ_BRD_102
   :status: proposed
   :priority: must
   :area: BRD
   :subarea: Groups, arrays and layout reuse
   :kicad: yes
   :altium: yes
   :orcad: unknown
   :allegro: yes
   :ticad: unassessed

   The editor shall save a selection (components, routing, zones, graphics) as a reusable layout block in a library and place it into other designs, mapping to existing netlist components.

   KiCad design blocks ('PcbDesignBlockControl.saveSelectionAsDesignBlock', 'placeDesignBlock', 'placeLinkedDesignBlock', 'applyDesignBlockLayout', 'saveToLinkedDesignBlock'). Altium Reuse Blocks and Snippets (Design Reuse panel). Allegro module '.mdd' files ('Tools > Create Module', Place Replicate Apply across designs).

   Sources:

   - pcbnew/tools/pcb_design_block_control.cpp
   - pcbnew/tools/pcb_actions.cpp
   - [A-REUSE]
   - [C-COPY]

.. req:: Linked blocks that track the source
   :id: REQ_BRD_103
   :status: proposed
   :priority: should
   :area: BRD
   :subarea: Groups, arrays and layout reuse
   :kicad: yes
   :altium: yes
   :orcad: unknown
   :allegro: partial
   :ticad: unassessed

   Placed reuse blocks shall optionally stay linked to their library source so they can be updated from it or push edits back to it.

   KiCad linked design blocks ('placeLinkedDesignBlock', 'updateDesignBlockFromSelection', 'saveToLinkedDesignBlock'). Altium managed reuse blocks with revisions in Workspace. Allegro module refresh.

   Sources:

   - pcbnew/tools/pcb_design_block_control.cpp
   - [A-REUSE]

.. req:: Copy layout between designs
   :id: REQ_BRD_104
   :status: proposed
   :priority: should
   :area: BRD
   :subarea: Groups, arrays and layout reuse
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   The editor shall copy and paste or append layout from another board file into the current design with net remapping.

   KiCad 'EditorControl.appendBoard' and clipboard paste between boards. Altium snippets/paste. Allegro 'File > Import > Sub-Drawing' ('clp' files).

   Sources:

   - pcbnew/tools/pcb_actions.cpp
   - https://resources.pcb.cadence.com/blog/whats-new-in-allegro-x

.. req:: Copy placement pattern to a matching set
   :id: REQ_BRD_105
   :status: proposed
   :priority: could
   :area: BRD
   :subarea: Groups, arrays and layout reuse
   :kicad: partial
   :altium: partial
   :orcad: unknown
   :allegro: yes
   :ticad: unassessed

   The editor shall apply the relative placement of one set of components to another selected set with matching footprints, without hierarchy information.

   KiCad 'Repeat Layout' works on rule areas/groups; Allegro Place Replicate works on arbitrary selections. Altium requires channels/rooms.

   Sources:

   - [C-REP]
   - pcbnew/tools/multichannel_tool.cpp

Footprint updates, changes and swapping
---------------------------------------

.. req:: Update footprints from library
   :id: REQ_BRD_106
   :status: proposed
   :priority: must
   :area: BRD
   :subarea: Footprint updates, changes and swapping
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   The editor shall update placed footprints from the library, selectable by all/selected/reference/value/library ID, preserving position, side, nets and optionally local overrides.

   KiCad 'GlobalEdit.updateFootprint(s)' with options to reset text layers/sizes/positions/content, fabrication attributes, clearance overrides, 3D models, remove extra text. Altium 'Tools » Update From PCB Libraries'. Allegro 'Place > Update Symbols'.

   Sources:

   - pcbnew/dialogs/dialog_exchange_footprints_base.cpp

.. req:: Change footprint
   :id: REQ_BRD_107
   :status: proposed
   :priority: must
   :area: BRD
   :subarea: Footprint updates, changes and swapping
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   The editor shall replace the footprint of selected components with a different library footprint while keeping reference, nets and placement, and propagate the change to the schematic.

   KiCad 'GlobalEdit.changeFootprint(s)'. Altium component Footprint property / ECO. Allegro via schematic/netlist or 'Edit > Change Symbol' (via Capture ECO).

   Sources:

   - pcbnew/dialogs/dialog_exchange_footprints.cpp

.. req:: Footprint difference from library
   :id: REQ_BRD_108
   :status: proposed
   :priority: should
   :area: BRD
   :subarea: Footprint updates, changes and swapping
   :kicad: yes
   :altium: partial
   :orcad: unknown
   :allegro: partial
   :ticad: unassessed

   The editor shall detect and show differences between a placed footprint and its library source.

   KiCad 'InspectionTool.DiffFootprint' and DRC "footprint does not match library". Altium Component Links / library update check. Allegro 'Tools > Database Check'.

   Sources:

   - pcbnew/tools/board_inspection_tool.cpp

.. req:: Edit footprint in place
   :id: REQ_BRD_109
   :status: proposed
   :priority: should
   :area: BRD
   :subarea: Footprint updates, changes and swapping
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed
   :links: REQ_LIB_061

   The editor shall open a placed footprint for editing and save it back to the board only, or to the library.

   KiCad 'ModuleEditor.loadFootprintFromBoard'/'saveFootprintToBoard'. Altium 'Edit Footprint' in place. Allegro 'Edit Symbol' (in-design symbol edit).

   Sources:

   - pcbnew/tools/pcb_actions.cpp

.. req:: Pin swap
   :id: REQ_BRD_110
   :status: proposed
   :priority: should
   :area: BRD
   :subarea: Footprint updates, changes and swapping
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   The editor shall swap nets between electrically equivalent pins of a component during layout and back-annotate the schematic.

   KiCad 'InteractiveEdit.swapPadNets'. Altium Pin/Part swapping (Enable Pin Swapping, interactive swap). Allegro 'Place > Swap > Pins'.

   Sources:

   - pcbnew/tools/pcb_actions.cpp
   - [A-COMP]

.. req:: Gate (part/function) swap
   :id: REQ_BRD_111
   :status: proposed
   :priority: should
   :area: BRD
   :subarea: Footprint updates, changes and swapping
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   The editor shall swap equivalent gates/functions within or between components and back-annotate the schematic.

   KiCad 'InteractiveEdit.swapGateNets'. Altium Enable Part Swapping. Allegro 'Place > Swap > Functions'.

   Sources:

   - pcbnew/tools/pcb_actions.cpp
   - [A-COMP]

.. req:: Automatic pin/gate swap optimisation
   :id: REQ_BRD_112
   :status: proposed
   :priority: could
   :area: BRD
   :subarea: Footprint updates, changes and swapping
   :kicad: no
   :altium: yes
   :orcad: unknown
   :allegro: yes
   :ticad: unassessed

   The editor shall optionally optimise pin and gate swaps automatically to minimise ratsnest length or crossings.

   Altium Automatic Pin/Part Swap (FPGA/pin swapping optimiser). Allegro 'Place > Autoswap'. KiCad: manual only.

   Sources:

   - [A-COMP]

.. req:: 3D model association and remapping
   :id: REQ_BRD_114
   :status: proposed
   :priority: must
   :area: BRD
   :subarea: Footprint updates, changes and swapping
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   The editor shall associate one or more 3D models with each footprint with offset/rotation/scale and allow bulk remapping of model paths.

   KiCad footprint 3D models, 'GlobalEdit.migrate3DModels', 'collect3DModels'. Altium 3D bodies/STEP. Allegro 3DX Model Mapper (24.1).

   Sources:

   - pcbnew/tools/pcb_actions.cpp
   - [C-241]

Variants and assembly options
-----------------------------

.. req:: Assembly variants in layout
   :id: REQ_BRD_115
   :status: proposed
   :priority: should
   :area: BRD
   :subarea: Variants and assembly options
   :kicad: yes
   :altium: yes
   :orcad: partial
   :allegro: partial
   :ticad: unassessed

   The editor shall support named assembly variants that set per-component fitted/not-fitted state and field overrides, selectable as the active variant.

   KiCad 10 'FOOTPRINT_VARIANT' (per-variant DNP, exclusions, field overrides, synced from schematic). Altium Variant Manager (Fitted/Not Fitted/Alternate). Allegro/OrCAD X variants from Capture CIS with variant assembly outputs.

   Sources:

   - pcbnew/footprint.h
   - https://www.altium.com/documentation/altium-designer/design-variants

.. req:: DNP display
   :id: REQ_BRD_116
   :status: proposed
   :priority: should
   :area: BRD
   :subarea: Variants and assembly options
   :kicad: yes
   :altium: yes
   :orcad: unknown
   :allegro: unknown
   :ticad: unassessed

   The editor shall visually distinguish not-fitted components on canvas and in 3D for the active variant (e.g. greyed, crossed, hidden).

   KiCad DNP attribute ('FP_DNP') with dimmed/crossed display and 3D hide option. Altium Not Fitted components shown greyed with cross. Allegro variant display unknown.

   Sources:

   - pcbnew/footprint.h

.. req:: Exclude from BOM and position files
   :id: REQ_BRD_117
   :status: proposed
   :priority: must
   :area: BRD
   :subarea: Variants and assembly options
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   The editor shall flag components as excluded from BOM and/or excluded from pick-and-place output, independently of DNP.

   KiCad 'toggleExcludeFromBOM', 'toggleExcludeFromPosFiles', attributes FP_EXCLUDE_FROM_BOM/POS. Altium component Kind (Standard no BOM, Mechanical, Graphical). Allegro NO_BOM property.

   Sources:

   - pcbnew/footprint.h
   - pcbnew/tools/pcb_actions.cpp

.. req:: Alternate footprint placement per variant
   :id: REQ_BRD_118
   :status: proposed
   :priority: could
   :area: BRD
   :subarea: Variants and assembly options
   :kicad: partial
   :altium: partial
   :orcad: unknown
   :allegro: unknown
   :ticad: unassessed

   The editor shall support alternative components occupying the same location in different variants without DRC conflicts between mutually exclusive parts.

   Altium alternate parts in variants; KiCad/Allegro: overlapping alternates require DRC exclusions or rules.

   Sources:

   - pcbnew/footprint.h

.. req:: Board-only components
   :id: REQ_BRD_119
   :status: proposed
   :priority: must
   :area: BRD
   :subarea: Variants and assembly options
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   The editor shall allow components that exist only on the board (mechanical parts, fiducials, logos) and are preserved during netlist updates.

   KiCad 'FP_BOARD_ONLY' attribute. Altium Mechanical/Graphical component kinds. Allegro mechanical symbols.

   Sources:

   - pcbnew/footprint.h

Placement checking
------------------

.. req:: Live courtyard collision during move
   :id: REQ_BRD_120
   :status: proposed
   :priority: must
   :area: BRD
   :subarea: Placement checking
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   While moving components, the editor shall highlight courtyard (or placement boundary) overlaps with other components in real time.

   KiCad 'DRC_INTERACTIVE_COURTYARD_CLEARANCE' ('m_ShowCourtyardCollisions'). Altium online DRC Component Clearance during placement. Allegro online DRC for place-bound overlap and DFA circles while dragging.

   Sources:

   - pcbnew/tools/edit_tool_move_fct.cpp
   - pcbnew/drc/drc_interactive_courtyard_clearance.cpp
   - [A-CC]
   - [C-DFA]

.. req:: Courtyard and component clearance rules
   :id: REQ_BRD_121
   :status: proposed
   :priority: must
   :area: BRD
   :subarea: Placement checking
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   The editor shall check minimum clearance between component courtyards/bodies as a design rule, scoped by class, side or area, including missing or malformed courtyards.

   KiCad 'courtyard_clearance' constraint and DRC for missing/malformed courtyards. Altium Component Clearance rule (horizontal/vertical, 3D body or courtyard fallback). Allegro place-bound DRC.

   Sources:

   - pcbnew/drc/drc_rule_parser.cpp
   - [A-CC]

.. req:: 3D body collision checking
   :id: REQ_BRD_123
   :status: proposed
   :priority: should
   :area: BRD
   :subarea: Placement checking
   :kicad: no
   :altium: yes
   :orcad: unknown
   :allegro: partial
   :ticad: unassessed

   The editor shall check 3D collisions between component models, and between components and imported mechanical bodies (enclosure), reporting overlaps with vertical clearance.

   Altium Component Clearance rule using 3D bodies (vertical clearance), 3D mode collision display, enclosure via MCAD. Allegro X 3DX Canvas 3D DRC (internal design; mechanical models limited). KiCad: none.

   Sources:

   - [A-CC]
   - [C-3DX]

.. req:: Components outside board or in keep-outs
   :id: REQ_BRD_124
   :status: proposed
   :priority: must
   :area: BRD
   :subarea: Placement checking
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   The editor shall flag components placed outside the board outline, overlapping cut-outs, or violating placement keep-outs.

   KiCad DRC courtyard vs edge / footprint keepout. Altium Room Definition and Board Outline Clearance. Allegro package keepin/keepout DRC.

   Sources:

   - pcbnew/dialogs/panel_rule_area_properties_keepout_base.cpp

.. req:: Component outside its room
   :id: REQ_BRD_125
   :status: proposed
   :priority: should
   :area: BRD
   :subarea: Placement checking
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   The editor shall flag components that are not inside the room/placement area to which they are assigned.

   KiCad placement rule areas (DRC for footprints outside their area). Altium Room Definition rule (Keep Objects Inside). Allegro room DRC.

   Sources:

   - pcbnew/dialogs/panel_rule_area_properties_placement_base.cpp
   - [A-ROOM]

.. req:: Unplaced components report
   :id: REQ_BRD_126
   :status: proposed
   :priority: should
   :area: BRD
   :subarea: Placement checking
   :kicad: partial
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   The editor shall list components not yet placed on the board and allow selecting/placing them from that list.

   KiCad off-board footprints shown via selection; Altium Components outside board; Allegro 'Place > Manually' unplaced list and Unplaced report.

   Sources:

   - [C-QP]

.. req:: Footprint and library checks
   :id: REQ_BRD_127
   :status: proposed
   :priority: should
   :area: BRD
   :subarea: Placement checking
   :kicad: yes
   :altium: partial
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   The editor shall check placed footprints for library mismatches, missing courtyards, malformed shapes and pads without nets or with unexpected nets.

   KiCad DRC parity and library checks, footprint checker. Altium Component Links check. Allegro DBDoctor.

   Sources:

   - pcbnew/dialogs/dialog_footprint_checker.cpp

Mechanical items
----------------

.. req:: Mounting holes
   :id: REQ_BRD_128
   :status: proposed
   :priority: must
   :area: BRD
   :subarea: Mechanical items
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   The editor shall place mounting holes (plated or non-plated, with optional pad ring, keep-out and net) as board-only footprints or free holes.

   KiCad mounting hole footprints (board-only, NPTH pads). Altium free pads/mechanical components. Allegro mechanical symbols / 'Place > Manually > Mechanical Symbols'.

   Sources:

   - pcbnew/footprint.h
   - pcbnew/padstack.h

.. req:: Fiducials
   :id: REQ_BRD_129
   :status: proposed
   :priority: must
   :area: BRD
   :subarea: Mechanical items
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   The editor shall support global and local fiducial marks with mask opening and keep-out, flagged as fiducials for assembly output.

   KiCad pad property 'FIDUCIAL_GLBL' / 'FIDUCIAL_LOCAL'. Altium fiducial components (Mechanical kind). Allegro fiducial symbols, FIDUCIAL property in placement output.

   Sources:

   - pcbnew/padstack.h

.. req:: Tooling holes
   :id: REQ_BRD_130
   :status: proposed
   :priority: must
   :area: BRD
   :subarea: Mechanical items
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   The editor shall support non-plated tooling holes with defined diameters and positions, included in drill and panel outputs.

   KiCad NPTH pads/footprints. Altium free holes. Allegro mechanical symbols and 'Manufacture > NC'.

   Sources:

   - pcbnew/padstack.h

.. req:: Test point placement
   :id: REQ_BRD_131
   :status: proposed
   :priority: should
   :area: BRD
   :subarea: Mechanical items
   :kicad: partial
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   The editor shall place test points on nets (as pads or vias), flag pads as test points, and report test coverage and probe spacing.

   KiCad pad property 'TESTPOINT' and IPC-D-356 export. Altium Testpoint styles/usage rules and Testpoint Manager. Allegro 'Manufacture > Testprep' (auto testpoint generation).

   Sources:

   - pcbnew/padstack.h
   - pcbnew/tools/pcb_actions.cpp (generateD356File)

.. req:: Automatic test point generation
   :id: REQ_BRD_132
   :status: proposed
   :priority: could
   :area: BRD
   :subarea: Mechanical items
   :kicad: no
   :altium: yes
   :orcad: unknown
   :allegro: yes
   :ticad: unassessed

   The editor shall automatically assign or add test points per net under probe size, spacing and side constraints.

   Allegro Testprep Automatic. Altium Testpoint Manager (auto assign). KiCad: none.

   Sources:

   - https://www.altium.com/documentation/altium-designer/pcb-testpoint-manager

.. req:: Linear dimensions
   :id: REQ_BRD_133
   :status: proposed
   :priority: must
   :area: BRD
   :subarea: Mechanical items
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   The editor shall place associative aligned, orthogonal (horizontal/vertical) and baseline dimensions that update when the dimensioned geometry moves.

   KiCad 'alignedDimension', 'orthogonalDimension' (with format/units/precision/arrow options). Altium Linear, Baseline, Datum dimensions. Allegro Dimension Environment (linear, datum, chained).

   Sources:

   - pcbnew/tools/pcb_actions.cpp
   - pcbnew/dialogs/dialog_dimension_properties_base.cpp

.. req:: Radial, angular, centre and leader dimensions
   :id: REQ_BRD_134
   :status: proposed
   :priority: should
   :area: BRD
   :subarea: Mechanical items
   :kicad: partial
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   The editor shall place radius/diameter, angular, centre-mark and leader (callout) dimensions.

   KiCad 'radialDimension', 'centerDimension', 'leader'. Altium Radial, Diameter, Angular, Leader, Center dimensions. Allegro angular, radial, leader dimensions.

   Sources:

   - pcbnew/tools/pcb_actions.cpp

.. req:: Datum and ordinate dimensioning
   :id: REQ_BRD_135
   :status: proposed
   :priority: could
   :area: BRD
   :subarea: Mechanical items
   :kicad: no
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   The editor shall place ordinate/datum dimensions from a chosen datum to multiple features.

   Altium Datum/Baseline dimensions. Allegro Datum dimensioning in Dimension Environment. KiCad: none.

   Sources:

   - pcbnew/tools/pcb_actions.cpp

.. req:: Measurement tool
   :id: REQ_BRD_136
   :status: proposed
   :priority: must
   :area: BRD
   :subarea: Mechanical items
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   The editor shall measure distance and angle between arbitrary points and between objects (edge-to-edge, centre-to-centre).

   KiCad measure tool. Altium 'Reports » Measure Distance / Measure Primitives'. Allegro 'Display > Measure'.

   Sources:

   - pcbnew/tools/pcb_viewer_tools.cpp

.. req:: Mechanical layer drawings and fabrication notes
   :id: REQ_BRD_137
   :status: proposed
   :priority: should
   :area: BRD
   :subarea: Mechanical items
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   The editor shall support text, text boxes, tables and graphics on mechanical/documentation layers for fabrication notes and drawings.

   KiCad 'text', 'textbox', 'drawTable'. Altium strings, text frames. Allegro text and drafting on Manufacturing subclasses.

   Sources:

   - pcbnew/tools/pcb_actions.cpp

.. req:: Reference points and markers
   :id: REQ_BRD_138
   :status: proposed
   :priority: could
   :area: BRD
   :subarea: Mechanical items
   :kicad: yes
   :altium: partial
   :orcad: unknown
   :allegro: yes
   :ticad: unassessed

   The editor shall place named reference points (datums) usable for snapping, dimensioning and as placement anchors.

   KiCad 'InteractiveDrawing.placePoint' (PCB point objects). Allegro datum points. Altium snap points / origin markers.

   Sources:

   - pcbnew/tools/pcb_actions.cpp

.. req:: Barcodes and logos
   :id: REQ_BRD_139
   :status: proposed
   :priority: could
   :area: BRD
   :subarea: Mechanical items
   :kicad: yes
   :altium: yes
   :orcad: unknown
   :allegro: partial
   :ticad: unassessed

   The editor shall place barcodes/QR codes and imported logos on silk or copper layers.

   KiCad 'InteractiveDrawing.barcode', import graphics. Altium Barcode in text objects, logo import. Allegro logo import ('File > Import > Logo').

   Sources:

   - pcbnew/tools/pcb_actions.cpp

