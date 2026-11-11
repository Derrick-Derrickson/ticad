Board setup and placement
=========================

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

   ticad shall let the user define the board outline by drawing lines, arcs, circles, rectangles, polygons and Bezier curves on a board outline layer.

   KiCad draws on the 'Edge.Cuts' layer with the normal drawing tools ('InteractiveDrawing.line/arc/rectangle/circle/graphicPolygon/bezier'). Altium uses 'Design » Board Shape » Redefine Board Shape' / Board Planning Mode. Allegro/OrCAD X use the Design_Outline (Board Geometry) class, 'Setup > Outlines > Board Outline'.

   Surveyed as: SRV_BRD_001.

   Sources:

   - kicad:pcbnew/tools/pcb_actions.cpp
   - kicad:pcbnew/tools/drawing_tool.cpp
   - https://www.altium.com/documentation/altium-designer/defining-board-shape
   - https://www.ema-eda.com/how-to-page/how-to-create-a-board-outline-from-a-dxf-in-orcad-x/

.. req:: Closed contours as board outline
   :id: REQ_BRD_002
   :status: proposed
   :priority: must
   :area: BRD
   :subarea: Board outline and mechanical definition
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall treat every set of closed contours on the board outline layer as the board outline.

   KiCad draws on the 'Edge.Cuts' layer with the normal drawing tools ('InteractiveDrawing.line/arc/rectangle/circle/graphicPolygon/bezier'). Altium uses 'Design » Board Shape » Redefine Board Shape' / Board Planning Mode. Allegro/OrCAD X use the Design_Outline (Board Geometry) class, 'Setup > Outlines > Board Outline'.

   Surveyed as: SRV_BRD_001.

   Sources:

   - kicad:pcbnew/tools/pcb_actions.cpp
   - kicad:pcbnew/tools/drawing_tool.cpp
   - https://www.altium.com/documentation/altium-designer/defining-board-shape
   - https://www.ema-eda.com/how-to-page/how-to-create-a-board-outline-from-a-dxf-in-orcad-x/

.. req:: Define outline from selected objects
   :id: REQ_BRD_003
   :status: proposed
   :priority: should
   :area: BRD
   :subarea: Board outline and mechanical definition
   :kicad: partial
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall set the board outline from a user selection of graphic objects that form a closed contour.

   Altium 'Design » Board Shape » Define Board Shape from Selected Objects' (traces centreline or outer edge). OrCAD X / Allegro 'Shape > Create Shape from Lines' after DXF import. KiCad achieves it by changing the layer of selected shapes to 'Edge.Cuts' (no dedicated command).

   Surveyed as: SRV_BRD_002.

   Sources:

   - https://www.altium.com/documentation/altium-designer/defining-board-shape
   - https://www.altium.com/documentation/altium-designer/pcb/rigid-flex-design/standard
   - https://www.ema-eda.com/how-to-page/how-to-create-a-board-outline-from-a-dxf-in-orcad-x/

.. req:: Edit outline vertices and edges
   :id: REQ_BRD_004
   :status: proposed
   :priority: must
   :area: BRD
   :subarea: Board outline and mechanical definition
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall let the user move, add and delete board outline vertices, move board outline edges and convert board outline segments to arcs interactively.

   KiCad point editor ('PointEditor.removeCorner', 'InteractiveEdit.editVertices', 'moveCorner', 'moveMidpoint'). Altium 'Design » Edit Board Shape'. Allegro uses 'Edit > Vertex', 'Shape > Edit Boundary'.

   Surveyed as: SRV_BRD_003.

   Sources:

   - kicad:pcbnew/tools/pcb_point_editor.cpp
   - kicad:pcbnew/tools/pcb_actions.cpp
   - https://www.altium.com/documentation/altium-designer/pcb/rigid-flex-design/standard

.. req:: Board outline validation
   :id: REQ_BRD_005
   :status: proposed
   :priority: must
   :area: BRD
   :subarea: Board outline and mechanical definition
   :kicad: yes
   :altium: partial
   :orcad: unknown
   :allegro: unknown
   :ticad: unassessed

   ticad shall report a board outline that is not closed, intersects itself or contains overlapping segments, identifying the location of each defect.

   KiCad DRC "Board outline/edge cuts malformed" with chaining epsilon ('DEFAULT_CHAINING_EPSILON_MM'), shown by DRC and 3D viewer. Altium shape definition fails when tracing cannot close; Allegro reports via DRC/outline checks.

   Surveyed as: SRV_BRD_004.

   Sources:

   - kicad:pcbnew/board.h
   - kicad:pcbnew/drc/
   - https://www.altium.com/documentation/altium-designer/pcb/rigid-flex-design/standard

.. req:: Internal cut-outs
   :id: REQ_BRD_006
   :status: proposed
   :priority: must
   :area: BRD
   :subarea: Board outline and mechanical definition
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall support internal cut-outs of arbitrary shape inside the board outline.

   KiCad treats inner closed Edge.Cuts contours as cut-outs and supports oval/slot pads. Altium uses board cutout regions (Region kind = Board Cutout) and slot holes. Allegro uses 'Setup > Outlines > Board Outline' cutout option and slotted padstacks.

   Surveyed as: SRV_BRD_005.

   Sources:

   - kicad:pcbnew/padstack.h
   - https://www.altium.com/documentation/altium-designer/defining-board-shape
   - https://www.altium.com/documentation/altium-designer/pcb/rigid-flex-design/standard

.. req:: Routed slots
   :id: REQ_BRD_007
   :status: proposed
   :priority: must
   :area: BRD
   :subarea: Board outline and mechanical definition
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall support plated and non-plated routed slots inside the board outline.

   KiCad treats inner closed Edge.Cuts contours as cut-outs and supports oval/slot pads. Altium uses board cutout regions (Region kind = Board Cutout) and slot holes. Allegro uses 'Setup > Outlines > Board Outline' cutout option and slotted padstacks.

   Surveyed as: SRV_BRD_005.

   Sources:

   - kicad:pcbnew/padstack.h
   - https://www.altium.com/documentation/altium-designer/defining-board-shape
   - https://www.altium.com/documentation/altium-designer/pcb/rigid-flex-design/standard

.. req:: Outline corner fillets
   :id: REQ_BRD_008
   :status: proposed
   :priority: should
   :area: BRD
   :subarea: Board outline and mechanical definition
   :kicad: yes
   :altium: partial
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall fillet selected board outline corners with a user-specified radius.

   KiCad 'InteractiveEdit.filletLines', 'chamferLines', 'dogboneCorners'. Altium polygon edit and board shape edit support arcs; Allegro board outline dialog has corner fillet/chamfer options and 'Manufacture > Drafting > Fillet/Chamfer'.

   Surveyed as: SRV_BRD_006.

   Sources:

   - kicad:pcbnew/tools/pcb_actions.cpp
   - kicad:pcbnew/tools/item_modification_routine.cpp

.. req:: Outline corner chamfers
   :id: REQ_BRD_009
   :status: proposed
   :priority: should
   :area: BRD
   :subarea: Board outline and mechanical definition
   :kicad: yes
   :altium: partial
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall chamfer selected board outline corners with a user-specified distance.

   KiCad 'InteractiveEdit.filletLines', 'chamferLines', 'dogboneCorners'. Altium polygon edit and board shape edit support arcs; Allegro board outline dialog has corner fillet/chamfer options and 'Manufacture > Drafting > Fillet/Chamfer'.

   Surveyed as: SRV_BRD_006.

   Sources:

   - kicad:pcbnew/tools/pcb_actions.cpp
   - kicad:pcbnew/tools/item_modification_routine.cpp

.. req:: Dog-bone relief for internal corners
   :id: REQ_BRD_010
   :status: proposed
   :priority: should
   :area: BRD
   :subarea: Board outline and mechanical definition
   :kicad: yes
   :altium: partial
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall add dog-bone relief to internal corners of routed slots.

   KiCad 'InteractiveEdit.filletLines', 'chamferLines', 'dogboneCorners'. Altium polygon edit and board shape edit support arcs; Allegro board outline dialog has corner fillet/chamfer options and 'Manufacture > Drafting > Fillet/Chamfer'.

   Surveyed as: SRV_BRD_006.

   Sources:

   - kicad:pcbnew/tools/pcb_actions.cpp
   - kicad:pcbnew/tools/item_modification_routine.cpp

.. req:: Boolean operations on outline shapes
   :id: REQ_BRD_011
   :status: proposed
   :priority: should
   :area: BRD
   :subarea: Board outline and mechanical definition
   :kicad: yes
   :altium: partial
   :orcad: partial
   :allegro: partial
   :ticad: unassessed

   ticad shall merge, subtract and intersect selected closed shapes to build board outlines and cut-outs.

   KiCad 'InteractiveEdit.mergePolygons', 'subtractPolygons', 'intersectPolygons', 'healShapes', 'extendLines'. Altium/Allegro rely on shape editing and composite shape commands; boolean shape merge exists in Allegro shape editing ('Shape > Merge Shapes').

   Surveyed as: SRV_BRD_007.

   Sources:

   - kicad:pcbnew/tools/pcb_actions.cpp
   - kicad:pcbnew/tools/item_modification_routine.cpp

.. req:: Import mechanical drawings
   :id: REQ_BRD_012
   :status: proposed
   :priority: must
   :area: BRD
   :subarea: Board outline and mechanical definition
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall import DXF, DWG and SVG files with a user-set unit, scale, origin offset and source-layer to board-layer mapping.

   KiCad 'Import Graphics' dialog (DXF, SVG; layer, scale, offset, place interactively). Altium 'File » Import » DXF/DWG' with layer mapping. OrCAD X/Allegro 'File > Import > MCAD > DXF' with layer conversion file.

   Surveyed as: SRV_BRD_008, SRV_LIB_106.

   Sources:

   - kicad:pcbnew/import_gfx/dialog_import_graphics.cpp
   - kicad:pcbnew/import_gfx/
   - https://www.altium.com/documentation/knowledge-base/altium-designer/import-a-mechanical-outline-to-pcb
   - https://www.ema-eda.com/how-to-page/how-to-create-a-board-outline-from-a-dxf-in-orcad-x/
   - kicad:pcbnew/import_gfx/dialog_import_graphics.cpp
   - kicad:kicad/cli/command_pcb_export_dxf.cpp
   - https://www.ema-eda.com/how-to-page/how-to-create-a-board-outline-from-a-dxf-in-orcad-x-presto/

.. req:: Export outline to DXF
   :id: REQ_BRD_013
   :status: proposed
   :priority: should
   :area: BRD
   :subarea: Board outline and mechanical definition
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall export the board outline and other layers as DXF files.

   KiCad 'Import Graphics' dialog (DXF, SVG; layer, scale, offset, place interactively). Altium 'File » Import » DXF/DWG' with layer mapping. OrCAD X/Allegro 'File > Import > MCAD > DXF' with layer conversion file.

   Surveyed as: SRV_BRD_008, SRV_LIB_106.

   Sources:

   - kicad:pcbnew/import_gfx/dialog_import_graphics.cpp
   - kicad:kicad/cli/command_pcb_export_dxf.cpp
   - https://www.ema-eda.com/how-to-page/how-to-create-a-board-outline-from-a-dxf-in-orcad-x-presto/

.. req:: Import mechanical data from IDF and IDX
   :id: REQ_BRD_014
   :status: proposed
   :priority: should
   :area: BRD
   :subarea: Board outline and mechanical definition
   :kicad: no
   :altium: partial
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall import board outline, cut-outs, rule areas, mounting holes and fixed component positions from IDF 3.0, IDF 4.0 and IDX files.

   Allegro/OrCAD X 'File > Import > IDF/IDX' and the IDX Flow Manager (maps BoardOutline, keepins/keepouts). Altium uses MCAD CoDesigner instead of file IDF import for this flow. KiCad exports IDF/STEP but has no IDF/IDX outline import.

   Surveyed as: SRV_BRD_009.

   Sources:

   - https://www.ema-eda.com/how-to-page/how-to-import-a-board-outline-from-an-idx-file-with-orcad-x-presto/
   - https://community.cadence.com/cadence_technology_forums/pcb-design/f/allegro-x-pcb-editor/57937/understanding-mechanical-data-exchange-formats
   - kicad:pcbnew/exporters/

.. req:: Bidirectional ECAD-MCAD exchange
   :id: REQ_BRD_015
   :status: proposed
   :priority: should
   :area: BRD
   :subarea: Board outline and mechanical definition
   :kicad: no
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall exchange board outline, cut-outs, component positions and rule areas incrementally in both directions with MCAD tools, presenting each change to the user for acceptance.

   Altium MCAD CoDesigner (SOLIDWORKS, Creo, Inventor, NX, Fusion). Allegro X MCADx / IDX incremental exchange ('Tools > MCADX Collaboration'). KiCad has only one-way STEP export.

   Surveyed as: SRV_BRD_010.

   Sources:

   - https://www.ema-eda.com/how-to-page/how-to-seamlessly-collaborate-between-mcad-and-ecad-with-mcadx/
   - https://www.ema-eda.com/how-to-page/how-to-import-a-board-outline-from-an-idx-file-with-orcad-x-presto/
   - https://www.altium.com/documentation/knowledge-base/altium-designer/understanding-component-height-vs-3d-body-height-in-altium-designer

.. req:: Board outline from 3D body
   :id: REQ_BRD_016
   :status: proposed
   :priority: could
   :area: BRD
   :subarea: Board outline and mechanical definition
   :kicad: no
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall derive the board outline from a user-selected face of an imported mechanical CAD model of the board.

   Altium 'Design » Board Shape » Define Board Shape from 3D body'. Not found in KiCad or Cadence public docs.

   Surveyed as: SRV_BRD_011, SRV_LIB_107.

   Sources:

   - https://www.altium.com/documentation/altium-designer/defining-board-shape
   - https://www.altium.com/documentation/altium-designer/design-tools-interfacing/mechanical-data-import-export
   - https://www.ema-eda.com/how-to-page/how-to-import-a-board-outline-from-an-idx-file-with-orcad-x-presto/

.. req:: Multiple board outlines
   :id: REQ_BRD_017
   :status: proposed
   :priority: should
   :area: BRD
   :subarea: Board outline and mechanical definition
   :kicad: yes
   :altium: partial
   :orcad: unknown
   :allegro: partial
   :ticad: unassessed

   ticad shall hold more than one disjoint board outline in one board and treat each as a separate board body in DRC, the 3D view and fabrication outputs.

   KiCad accepts multiple disjoint Edge.Cuts outlines (used for panels). Altium supports board regions and multi-board via separate projects; Allegro supports multiple outlines in panels.

   Surveyed as: SRV_BRD_012.

   Sources:

   - kicad:pcbnew/board.h
   - https://www.altium.com/documentation/altium-designer/pcb/rigid-flex-design/standard

.. req:: Plated board edge attribute
   :id: REQ_BRD_018
   :status: proposed
   :priority: should
   :area: BRD
   :subarea: Board outline and mechanical definition
   :kicad: yes
   :altium: partial
   :orcad: unknown
   :allegro: partial
   :ticad: unassessed

   ticad shall store a plated board edge attribute for the board and include it in fabrication outputs.

   KiCad Board Setup 'Board Finish' panel: plated board edge, copper finish, edge card connectors (None/Yes/Yes, bevelled). Castellated pad property. Altium uses layer stack surface finish and edge plating via board region properties.

   Surveyed as: SRV_BRD_013.

   Sources:

   - kicad:pcbnew/board_stackup_manager/panel_board_finish.cpp
   - kicad:pcbnew/padstack.h

.. req:: Castellated pad attribute
   :id: REQ_BRD_019
   :status: proposed
   :priority: should
   :area: BRD
   :subarea: Board outline and mechanical definition
   :kicad: yes
   :altium: partial
   :orcad: unknown
   :allegro: partial
   :ticad: unassessed

   ticad shall store a castellated attribute on a pad and include it in fabrication outputs.

   KiCad Board Setup 'Board Finish' panel: plated board edge, copper finish, edge card connectors (None/Yes/Yes, bevelled). Castellated pad property. Altium uses layer stack surface finish and edge plating via board region properties.

   Surveyed as: SRV_BRD_013.

   Sources:

   - kicad:pcbnew/board_stackup_manager/panel_board_finish.cpp
   - kicad:pcbnew/padstack.h

.. req:: Edge-card connector bevel attribute
   :id: REQ_BRD_020
   :status: proposed
   :priority: should
   :area: BRD
   :subarea: Board outline and mechanical definition
   :kicad: yes
   :altium: partial
   :orcad: unknown
   :allegro: partial
   :ticad: unassessed

   ticad shall store an edge-card connector bevel attribute for the board and include it in fabrication outputs.

   KiCad Board Setup 'Board Finish' panel: plated board edge, copper finish, edge card connectors (None/Yes/Yes, bevelled). Castellated pad property. Altium uses layer stack surface finish and edge plating via board region properties.

   Surveyed as: SRV_BRD_013.

   Sources:

   - kicad:pcbnew/board_stackup_manager/panel_board_finish.cpp
   - kicad:pcbnew/padstack.h

.. req:: Copper to board edge clearance
   :id: REQ_BRD_021
   :status: proposed
   :priority: must
   :area: BRD
   :subarea: Board outline and mechanical definition
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall check a user-defined minimum clearance between copper and the board outline, cut-outs and slots.

   KiCad 'edge_clearance' constraint (Board Setup Constraints). Altium Board Outline Clearance rule. Allegro route keepin / 'Setup > Areas > Route Keepin' and DFM outline checks.

   Surveyed as: SRV_BRD_014.

   Sources:

   - kicad:pcbnew/drc/drc_rule_parser.cpp
   - kicad:pcbnew/dialogs/panel_setup_constraints.cpp

.. req:: Reference images for tracing
   :id: REQ_BRD_022
   :status: proposed
   :priority: could
   :area: BRD
   :subarea: Board outline and mechanical definition
   :kicad: yes
   :altium: unknown
   :orcad: unknown
   :allegro: unknown
   :ticad: unassessed

   ticad shall place a scaled and positioned bitmap reference image that is excluded from outputs, for tracing mechanical outlines.

   KiCad 'InteractiveDrawing.placeReferenceImage'. Altium/Cadence: no equivalent found in public docs.

   Surveyed as: SRV_BRD_015.

   Sources:

   - kicad:pcbnew/tools/pcb_actions.cpp

Rigid-flex
----------

.. req:: Board regions with own layer stacks
   :id: REQ_BRD_023
   :status: proposed
   :priority: should
   :area: BRD
   :subarea: Rigid-flex
   :kicad: no
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall let the user divide the board into named regions and assign each region its own layer stack of rigid or flex type.

   Altium Rigid-Flex: substacks in Layer Stack Manager ('Is Flex'), 'Design » Define Split Line' in Board Planning Mode; Advanced Rigid-Flex mode (regions defined by adjacent edges, branches). Allegro/OrCAD X: zones with per-zone cross-sections, dynamic zone-aware placement; Presto chapter "Creating Zones and Bends". KiCad has no rigid-flex support.

   Surveyed as: SRV_BRD_016.

   Sources:

   - https://www.altium.com/documentation/altium-designer/pcb/rigid-flex-design/standard
   - https://www.altium.com/documentation/altium-designer/pcb/defining-layer-stack
   - https://community.cadence.com/cadence_blogs_8/b/pcb/posts/understanding-advanced-flex-and-rigid-flex-design-support-in-allegro-17-2-2016
   - https://resources.pcb.cadence.com/orcad-x-presto-user-guide/08-creating-zones-and-bends-for-rigid-flex-design-in-orcad-x-presto

.. req:: Bend lines with angle and radius
   :id: REQ_BRD_024
   :status: proposed
   :priority: should
   :area: BRD
   :subarea: Rigid-flex
   :kicad: no
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall define bend lines in flex regions with a bend angle, bend radius and fold sequence.

   Altium 'Design » Define Bending Line' (Bending Angle, Radius, Fold Index) and 3D fold. Allegro Bend Editor defines bend line as centre of the bend zone arc and bend area keepouts. Presto: bends chapter.

   Surveyed as: SRV_BRD_017.

   Sources:

   - https://www.altium.com/documentation/altium-designer/pcb/rigid-flex-design/standard
   - https://community.cadence.com/cadence_blogs_8/b/pcb/posts/bend-flex-boards
   - https://resources.pcb.cadence.com/orcad-x-presto-user-guide/08-creating-zones-and-bends-for-rigid-flex-design-in-orcad-x-presto

.. req:: Fold and unfold in 3D
   :id: REQ_BRD_025
   :status: proposed
   :priority: should
   :area: BRD
   :subarea: Rigid-flex
   :kicad: no
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall fold and unfold the board in the 3D view according to its bend lines.

   Altium 'Design » Define Bending Line' (Bending Angle, Radius, Fold Index) and 3D fold. Allegro Bend Editor defines bend line as centre of the bend zone arc and bend area keepouts. Presto: bends chapter.

   Surveyed as: SRV_BRD_017.

   Sources:

   - https://www.altium.com/documentation/altium-designer/pcb/rigid-flex-design/standard
   - https://community.cadence.com/cadence_blogs_8/b/pcb/posts/bend-flex-boards
   - https://resources.pcb.cadence.com/orcad-x-presto-user-guide/08-creating-zones-and-bends-for-rigid-flex-design-in-orcad-x-presto

.. req:: Flex-specific layer types
   :id: REQ_BRD_026
   :status: proposed
   :priority: should
   :area: BRD
   :subarea: Rigid-flex
   :kicad: no
   :altium: yes
   :orcad: unknown
   :allegro: yes
   :ticad: unassessed

   ticad shall provide flex-specific layer types (coverlay, stiffener, adhesive, bend area and pressure-sensitive adhesive) per region and write them to fabrication outputs.

   Altium Solder Mask/Coverlay layer type and coverlay on flex regions. Allegro: coverlay, stiffener and bend area classes with inter-layer checks (coverlay-to-pad, stiffener-to-bend).

   Surveyed as: SRV_BRD_018.

   Sources:

   - https://www.altium.com/documentation/altium-designer/pcb/defining-layer-stack
   - https://community.cadence.com/cadence_blogs_8/b/pcb/posts/understanding-advanced-flex-and-rigid-flex-design-support-in-allegro-17-2-2016

.. req:: Rigid-flex inter-layer and bend-area checks
   :id: REQ_BRD_027
   :status: proposed
   :priority: could
   :area: BRD
   :subarea: Rigid-flex
   :kicad: no
   :altium: partial
   :orcad: unknown
   :allegro: yes
   :ticad: unassessed

   ticad shall check that no via or component lies in a bend area, coverlay-to-pad and stiffener-to-bend clearances, and track direction across bends.

   Allegro in-design inter-layer checks (bend area to via/component, stiffener to bend area, coverlay to pad). Altium has rigid-flex region checks in 3D and DRC for components in bend areas via rules.

   Surveyed as: SRV_BRD_019.

   Sources:

   - https://iconnect007.com/article/97787/cadence-paper-automating-interlayer-indesign-checks-in-rigidflex-pcbs/97790/pcb?page=1
   - https://community.cadence.com/cadence_blogs_8/b/pcb/posts/understanding-advanced-flex-and-rigid-flex-design-support-in-allegro-17-2-2016

.. req:: Zone-aware placement in rigid-flex
   :id: REQ_BRD_028
   :status: proposed
   :priority: could
   :area: BRD
   :subarea: Rigid-flex
   :kicad: no
   :altium: partial
   :orcad: unknown
   :allegro: yes
   :ticad: unassessed

   ticad shall map a component moved between rigid and flex regions to the outer layer of the destination region.

   Allegro "dynamic zone-aware placement" moves parts to the database layer that is the flex outer layer; zone adherence check for placement.

   Surveyed as: SRV_BRD_020.

   Sources:

   - https://community.cadence.com/cadence_blogs_8/b/pcb/posts/understanding-advanced-flex-and-rigid-flex-design-support-in-allegro-17-2-2016
   - https://community.cadence.com/cadence_technology_forums/pcb-design/f/allegro-x-pcb-editor/58662/how-to-enable-the-zone-adherence-checks-for-component-placement

Layer stack
-----------

.. req:: Copper layer count
   :id: REQ_BRD_029
   :status: proposed
   :priority: must
   :area: BRD
   :subarea: Layer stack
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall allow a board to have from 1 to 32 copper layers.

   KiCad stackup panel: 1-32 copper layers; layer types 'LT_SIGNAL/POWER/MIXED/JUMPER'. Altium: up to 128 signal and 16 plane layers; types Signal, Internal Plane. Allegro cross-section: Conductor/Plane.

   Surveyed as: SRV_BRD_021.

   Sources:

   - kicad:pcbnew/board.h
   - kicad:pcbnew/board_stackup_manager/panel_board_stackup.cpp
   - https://www.altium.com/documentation/altium-designer/pcb/defining-layer-stack

.. req:: Copper layer types
   :id: REQ_BRD_030
   :status: proposed
   :priority: must
   :area: BRD
   :subarea: Layer stack
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall let the user set each copper layer to signal, plane, mixed or jumper type.

   KiCad stackup panel: 1-32 copper layers; layer types 'LT_SIGNAL/POWER/MIXED/JUMPER'. Altium: up to 128 signal and 16 plane layers; types Signal, Internal Plane. Allegro cross-section: Conductor/Plane.

   Surveyed as: SRV_BRD_021.

   Sources:

   - kicad:pcbnew/board.h
   - kicad:pcbnew/board_stackup_manager/panel_board_stackup.cpp
   - https://www.altium.com/documentation/altium-designer/pcb/defining-layer-stack

.. req:: User layer naming
   :id: REQ_BRD_031
   :status: proposed
   :priority: must
   :area: BRD
   :subarea: Layer stack
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall let the user name every layer and show the name in the user interface and in outputs.

   KiCad Board Setup 'Board Editor Layers' panel (rename copper and user layers). Altium Layer Name. Allegro subclass names.

   Surveyed as: SRV_BRD_022.

   Sources:

   - kicad:pcbnew/dialogs/panel_setup_layers.cpp
   - https://www.altium.com/documentation/altium-designer/pcb/defining-layer-stack

.. req:: Dielectric and non-copper layers
   :id: REQ_BRD_032
   :status: proposed
   :priority: must
   :area: BRD
   :subarea: Layer stack
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall model dielectric, solder mask, silkscreen, paste and surface finish layers in the layer stack, each with thickness, material, colour, dielectric constant and loss tangent.

   KiCad stackup columns Layer, Type, Material, Thickness, Color, Epsilon R, Loss Tan; add/remove dielectric sublayers. Altium: Dk, Df, frequency, resin, Tg, roughness model. Allegro Cross-section Editor columns.

   Surveyed as: SRV_BRD_023.

   Sources:

   - kicad:pcbnew/board_stackup_manager/panel_board_stackup_base.cpp
   - https://www.altium.com/documentation/altium-designer/pcb/defining-layer-stack
   - https://community.cadence.com/cadence_blogs_8/b/pcb/posts/why-move-up-to-allegro-17-2-2016-so-how-does-your-design-stack-up-reason-5-of-10

.. req:: Materials library
   :id: REQ_BRD_033
   :status: proposed
   :priority: should
   :area: BRD
   :subarea: Layer stack
   :kicad: partial
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall provide a user-editable materials library of dielectrics, copper weights and solder masks with frequency-dependent properties for selection into the layer stack.

   KiCad 'Dielectric list manager' with predefined materials (FR4, PTFE, polyimide, etc.). Altium 'Tools » Material Library' with manufacturer data. Allegro Material Editor ('material.cmx', replaces materials.dat), shared with Sigrity.

   Surveyed as: SRV_BRD_024.

   Sources:

   - kicad:pcbnew/board_stackup_manager/dialog_dielectric_list_manager.cpp
   - kicad:pcbnew/board_stackup_manager/stackup_predefined_prms.cpp
   - https://www.altium.com/documentation/altium-designer/pcb/defining-layer-stack
   - https://community.cadence.com/cadence_blogs_8/b/pcb/posts/single-material-file

.. req:: Board thickness calculation
   :id: REQ_BRD_034
   :status: proposed
   :priority: must
   :area: BRD
   :subarea: Layer stack
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall calculate the total board thickness from the layer stack.

   KiCad "Board thickness from stackup" and 'Adjust Dielectric Thickness'. Altium shows total thickness and '.Total_Thickness' special string. Allegro cross-section totals.

   Surveyed as: SRV_BRD_025.

   Sources:

   - kicad:pcbnew/board_stackup_manager/panel_board_stackup.cpp
   - https://www.altium.com/documentation/altium-designer/pcb/defining-layer-stack

.. req:: Dielectric thickness adjustment
   :id: REQ_BRD_035
   :status: proposed
   :priority: must
   :area: BRD
   :subarea: Layer stack
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall adjust dielectric thicknesses so that the total board thickness meets a user-entered target.

   KiCad "Board thickness from stackup" and 'Adjust Dielectric Thickness'. Altium shows total thickness and '.Total_Thickness' special string. Allegro cross-section totals.

   Surveyed as: SRV_BRD_025.

   Sources:

   - kicad:pcbnew/board_stackup_manager/panel_board_stackup.cpp
   - https://www.altium.com/documentation/altium-designer/pcb/defining-layer-stack

.. req:: Layer stack symmetry check
   :id: REQ_BRD_036
   :status: proposed
   :priority: could
   :area: BRD
   :subarea: Layer stack
   :kicad: no
   :altium: yes
   :orcad: unknown
   :allegro: unknown
   :ticad: unassessed

   ticad shall check that the layer stack is symmetric about its centre.

   Altium 'Stack Symmetry' option with mirror. KiCad and Cadence: not found.

   Surveyed as: SRV_BRD_026.

   Sources:

   - https://www.altium.com/documentation/altium-designer/pcb/defining-layer-stack

.. req:: Symmetric layer stack editing
   :id: REQ_BRD_037
   :status: proposed
   :priority: could
   :area: BRD
   :subarea: Layer stack
   :kicad: no
   :altium: yes
   :orcad: unknown
   :allegro: unknown
   :ticad: unassessed

   ticad shall mirror a layer stack edit to the symmetric layer when the user enables symmetry.

   Altium 'Stack Symmetry' option with mirror. KiCad and Cadence: not found.

   Surveyed as: SRV_BRD_026.

   Sources:

   - https://www.altium.com/documentation/altium-designer/pcb/defining-layer-stack

.. req:: Impedance profiles
   :id: REQ_BRD_038
   :status: proposed
   :priority: should
   :area: BRD
   :subarea: Layer stack
   :kicad: partial
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall let the user define named impedance profiles (single-ended, differential, microstrip, stripline and coplanar) per layer with reference layers.

   Altium Impedance tab (Top Ref/Bottom Ref, Etch, Trace Gap), profiles selectable in width rules. Allegro cross-section editor has a 2D field solver and impedance columns. KiCad has an "Impedance controlled" flag and a standalone calculator only; KiCad 10 adds tuning profiles in Board Setup but not stackup-coupled impedance solving.

   Surveyed as: SRV_BRD_027.

   Sources:

   - kicad:pcbnew/board_stackup_manager/panel_board_stackup_base.cpp
   - kicad:pcbnew/dialogs/panel_setup_tuning_profiles.cpp
   - https://www.altium.com/documentation/altium-designer/pcb/defining-layer-stack
   - https://community.cadence.com/cadence_blogs_8/b/pcb/posts/why-move-up-to-allegro-17-2-2016-so-how-does-your-design-stack-up-reason-5-of-10

.. req:: Impedance-driven track geometry
   :id: REQ_BRD_039
   :status: proposed
   :priority: should
   :area: BRD
   :subarea: Layer stack
   :kicad: partial
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall calculate the track width and gap that give the target impedance of an impedance profile.

   Altium Impedance tab (Top Ref/Bottom Ref, Etch, Trace Gap), profiles selectable in width rules. Allegro cross-section editor has a 2D field solver and impedance columns. KiCad has an "Impedance controlled" flag and a standalone calculator only; KiCad 10 adds tuning profiles in Board Setup but not stackup-coupled impedance solving.

   Surveyed as: SRV_BRD_027.

   Sources:

   - kicad:pcbnew/board_stackup_manager/panel_board_stackup_base.cpp
   - kicad:pcbnew/dialogs/panel_setup_tuning_profiles.cpp
   - https://www.altium.com/documentation/altium-designer/pcb/defining-layer-stack
   - https://community.cadence.com/cadence_blogs_8/b/pcb/posts/why-move-up-to-allegro-17-2-2016-so-how-does-your-design-stack-up-reason-5-of-10

.. req:: Via span definition
   :id: REQ_BRD_040
   :status: proposed
   :priority: must
   :area: BRD
   :subarea: Layer stack
   :kicad: partial
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall let the user define the permitted via layer spans, including through, blind, buried, micro and stacked or staggered micro spans.

   Altium 'Via Types' tab (Thru/Blind/Buried, µVia, mirror). KiCad supports through, blind/buried and microvia via types with any start/end layer (no span table). Allegro defines via spans through padstacks and 'Setup > B/B Via Definitions'.

   Surveyed as: SRV_BRD_028.

   Sources:

   - kicad:pcbnew/pcb_track.h
   - https://www.altium.com/documentation/altium-designer/pcb/defining-layer-stack

.. req:: Via placement restricted to spans
   :id: REQ_BRD_041
   :status: proposed
   :priority: must
   :area: BRD
   :subarea: Layer stack
   :kicad: partial
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall restrict via placement to the permitted via spans.

   Altium 'Via Types' tab (Thru/Blind/Buried, µVia, mirror). KiCad supports through, blind/buried and microvia via types with any start/end layer (no span table). Allegro defines via spans through padstacks and 'Setup > B/B Via Definitions'.

   Surveyed as: SRV_BRD_028.

   Sources:

   - kicad:pcbnew/pcb_track.h
   - https://www.altium.com/documentation/altium-designer/pcb/defining-layer-stack

.. req:: Counterbore and countersink holes
   :id: REQ_BRD_044
   :status: proposed
   :priority: could
   :area: BRD
   :subarea: Layer stack
   :kicad: yes
   :altium: yes
   :orcad: unknown
   :allegro: unknown
   :ticad: unassessed

   ticad shall define counterbored and countersunk holes with diameter, depth and angle.

   KiCad 10 'PAD_DRILL_POST_MACHINING_MODE' (counterbore/countersink). Altium pad countersink/counterbore properties. Allegro: unknown.

   Surveyed as: SRV_BRD_030.

   Sources:

   - kicad:pcbnew/padstack.h

.. req:: Counterbore and countersink outputs
   :id: REQ_BRD_045
   :status: proposed
   :priority: could
   :area: BRD
   :subarea: Layer stack
   :kicad: yes
   :altium: yes
   :orcad: unknown
   :allegro: unknown
   :ticad: unassessed

   ticad shall include counterbored and countersunk holes in drill outputs and the 3D view.

   KiCad 10 'PAD_DRILL_POST_MACHINING_MODE' (counterbore/countersink). Altium pad countersink/counterbore properties. Allegro: unknown.

   Surveyed as: SRV_BRD_030.

   Sources:

   - kicad:pcbnew/padstack.h

.. req:: Embedded components in cavities
   :id: REQ_BRD_046
   :status: proposed
   :priority: could
   :area: BRD
   :subarea: Layer stack
   :kicad: no
   :altium: yes
   :orcad: unknown
   :allegro: yes
   :ticad: unassessed

   ticad shall place a component on an internal layer within a cavity of user-defined height and up or down orientation per layer.

   Altium: cavity regions in footprint (Kind=Cavity, Cavity Height), layer Orientation in LSM, managed stacks. Allegro embedded component support (Miniaturization option) with DRC. KiCad: not supported.

   Surveyed as: SRV_BRD_031.

   Sources:

   - https://www.altium.com/documentation/altium-designer/pcb/embedded-components
   - https://community.cadence.com/cadence_blogs_8/b/pcb/posts/whats-new-in-allegro-x-pcb-editor-in-release-231

.. req:: Cavity fabrication data
   :id: REQ_BRD_047
   :status: proposed
   :priority: could
   :area: BRD
   :subarea: Layer stack
   :kicad: no
   :altium: yes
   :orcad: unknown
   :allegro: yes
   :ticad: unassessed

   ticad shall write cavity geometry and height to fabrication outputs.

   Altium: cavity regions in footprint (Kind=Cavity, Cavity Height), layer Orientation in LSM, managed stacks. Allegro embedded component support (Miniaturization option) with DRC. KiCad: not supported.

   Surveyed as: SRV_BRD_031.

   Sources:

   - https://www.altium.com/documentation/altium-designer/pcb/embedded-components
   - https://community.cadence.com/cadence_blogs_8/b/pcb/posts/whats-new-in-allegro-x-pcb-editor-in-release-231

.. req:: Copper weight and plating parameters
   :id: REQ_BRD_048
   :status: proposed
   :priority: should
   :area: BRD
   :subarea: Layer stack
   :kicad: partial
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall record per-layer copper weight, surface roughness model and via plating thickness in the layer stack.

   Altium: Weight, Surface Roughness (model type, factor), Copper Resistance, Via Plating Thickness. Allegro: conductivity, roughness in cross-section. KiCad: thickness only.

   Surveyed as: SRV_BRD_032.

   Sources:

   - https://www.altium.com/documentation/altium-designer/pcb/defining-layer-stack
   - kicad:pcbnew/board_stackup_manager/board_stackup.h

.. req:: Layer stack templates
   :id: REQ_BRD_049
   :status: proposed
   :priority: should
   :area: BRD
   :subarea: Layer stack
   :kicad: partial
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall save and load a layer stack as a template file.

   Altium Presets, Stackup Templates, Load/Save '.stackup', Export CSV, Simbeor export. KiCad 'Export to Clipboard', stackup in IPC-2581/ODB++ and Gerber job file. Allegro cross-section import/export (XML) and IPC-2581.

   Surveyed as: SRV_BRD_033.

   Sources:

   - kicad:pcbnew/board_stackup_manager/panel_board_stackup.cpp
   - https://www.altium.com/documentation/altium-designer/pcb/defining-layer-stack

.. req:: Layer stack table export
   :id: REQ_BRD_050
   :status: proposed
   :priority: should
   :area: BRD
   :subarea: Layer stack
   :kicad: partial
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall export the layer stack as a table in CSV format or to the clipboard.

   Altium Presets, Stackup Templates, Load/Save '.stackup', Export CSV, Simbeor export. KiCad 'Export to Clipboard', stackup in IPC-2581/ODB++ and Gerber job file. Allegro cross-section import/export (XML) and IPC-2581.

   Surveyed as: SRV_BRD_033.

   Sources:

   - kicad:pcbnew/board_stackup_manager/panel_board_stackup.cpp
   - https://www.altium.com/documentation/altium-designer/pcb/defining-layer-stack

.. req:: Layer stack table on the board
   :id: REQ_BRD_052
   :status: proposed
   :priority: should
   :area: BRD
   :subarea: Layer stack
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall place a layer stack table on the board that updates when the layer stack changes.

   KiCad 'InteractiveDrawing.placeStackup', 'placeCharacteristics'. Altium Layer Stack Table object and Drill Table. Allegro cross-section chart ('Manufacture > Cross Section Chart').

   Surveyed as: SRV_BRD_034.

   Sources:

   - kicad:pcbnew/tools/pcb_actions.cpp
   - https://www.altium.com/documentation/altium-designer/pcb/defining-layer-stack
   - https://community.cadence.com/cadence_technology_forums/pcb-design/f/allegro-x-pcb-editor/51537/cross-section-chart-and-table

.. req:: Board characteristics table
   :id: REQ_BRD_053
   :status: proposed
   :priority: should
   :area: BRD
   :subarea: Layer stack
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall place a board characteristics table on the board that updates when the board changes.

   KiCad 'InteractiveDrawing.placeStackup', 'placeCharacteristics'. Altium Layer Stack Table object and Drill Table. Allegro cross-section chart ('Manufacture > Cross Section Chart').

   Surveyed as: SRV_BRD_034.

   Sources:

   - kicad:pcbnew/tools/pcb_actions.cpp
   - https://www.altium.com/documentation/altium-designer/pcb/defining-layer-stack
   - https://community.cadence.com/cadence_technology_forums/pcb-design/f/allegro-x-pcb-editor/51537/cross-section-chart-and-table

.. req:: Layer stack cross-section preview
   :id: REQ_BRD_054
   :status: proposed
   :priority: could
   :area: BRD
   :subarea: Layer stack
   :kicad: no
   :altium: yes
   :orcad: unknown
   :allegro: partial
   :ticad: unassessed

   ticad shall show a 2D and a 3D cross-section preview of the layer stack, including via spans.

   Altium Layerstack Visualizer (2D/3D). Allegro cross-section preview. KiCad: tabular only.

   Surveyed as: SRV_BRD_035.

   Sources:

   - https://www.altium.com/documentation/altium-designer/pcb/defining-layer-stack

.. req:: User-defined mechanical layers
   :id: REQ_BRD_055
   :status: proposed
   :priority: must
   :area: BRD
   :subarea: Layer stack
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall provide an extensible set of named mechanical and user layers, each with a user-assigned function.

   KiCad adds user-defined layers (User 1 to User n) with front, back or auxiliary type and keeps front and back layer pairs. Altium has unlimited mechanical layers with layer types and layer pairs. Allegro uses classes and subclasses.

   Surveyed as: SRV_BRD_036.

   Sources:

   - kicad:pcbnew/dialogs/panel_setup_layers.cpp
   - https://www.altium.com/documentation/altium-designer/pcb/defining-layer-stack

.. req:: Front and back layer pairing
   :id: REQ_BRD_056
   :status: proposed
   :priority: must
   :area: BRD
   :subarea: Layer stack
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall pair front and back layers and swap the pair when a component is flipped.

   KiCad adds user-defined layers (User 1 to User n) with front, back or auxiliary type and keeps front and back layer pairs. Altium has unlimited mechanical layers with layer types and layer pairs. Allegro uses classes and subclasses.

   Surveyed as: SRV_BRD_036.

   Sources:

   - kicad:pcbnew/dialogs/panel_setup_layers.cpp
   - https://www.altium.com/documentation/altium-designer/pcb/defining-layer-stack

.. req:: Move layer content
   :id: REQ_BRD_057
   :status: proposed
   :priority: should
   :area: BRD
   :subarea: Layer stack
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall move all content from one layer to another layer in one operation.

   KiCad 'GlobalEdit.swapLayers' (Swap Layers dialog). Altium layer move in LSM retains objects. Allegro 'Edit > Change' by subclass / 'Tools > Layer Swap'.

   Surveyed as: SRV_BRD_037, SRV_RTE_073.

   Sources:

   - kicad:pcbnew/dialogs/dialog_swap_layers.cpp
   - kicad:pcbnew/tools/pcb_actions.cpp

.. req:: Swap layer content
   :id: REQ_BRD_058
   :status: proposed
   :priority: should
   :area: BRD
   :subarea: Layer stack
   :kicad: yes
   :altium: partial
   :orcad: unknown
   :allegro: partial
   :ticad: unassessed

   ticad shall swap all content between two layers in one operation.

   KiCad 'GlobalEdit.swapLayers' (Swap Layers dialog). Altium layer move in LSM retains objects. Allegro 'Edit > Change' by subclass / 'Tools > Layer Swap'.

   Surveyed as: SRV_BRD_037.

   Sources:

   - kicad:pcbnew/dialogs/dialog_swap_layers.cpp

.. req:: Single-layer board outputs
   :id: REQ_BRD_059
   :status: proposed
   :priority: should
   :area: BRD
   :subarea: Layer stack
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall generate correct solder mask and silkscreen outputs for a board with one copper layer.

   KiCad 1-layer option (9+). Altium single-layer stack by removing top or bottom. Allegro supports single-layer boards.

   Surveyed as: SRV_BRD_038.

   Sources:

   - kicad:pcbnew/board_stackup_manager/panel_board_stackup_base.cpp
   - https://www.altium.com/documentation/altium-designer/pcb/defining-layer-stack

Board and design setup
----------------------

.. req:: Central board setup dialog
   :id: REQ_BRD_060
   :status: proposed
   :priority: must
   :area: BRD
   :subarea: Board and design setup
   :kicad: yes
   :altium: partial
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall provide a single board setup dialog for the layer stack, layers, text and graphics defaults, design rules, net classes, mask and paste settings, predefined sizes and formatting.

   KiCad 'EditorControl.boardSetup' (Board Setup with panels: Layers, Stackup, Board Finish, Mask & Paste, Text & Graphics, Dimensions, Zones, Constraints, Pre-defined Sizes, Teardrops, Tuning, Net Classes, Custom Rules, Violation Severity). Altium Board Options + Properties panel + LSM + Rules editor. Allegro 'Setup > Design Parameters' plus Constraint Manager and Cross-section.

   Surveyed as: SRV_BRD_039.

   Sources:

   - kicad:pcbnew/dialogs/dialog_board_setup.cpp
   - https://www.altium.com/documentation/altium-designer/pcb/grids-guides

.. req:: Drawing sheet size
   :id: REQ_BRD_061
   :status: proposed
   :priority: must
   :area: BRD
   :subarea: Board and design setup
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall let the user set the drawing sheet size and extents of the board.

   KiCad page settings and units toggle. Altium Properties panel (units, sheet). Allegro 'Setup > Design Parameters > Design' (user units, accuracy, extents).

   Surveyed as: SRV_BRD_040.

   Sources:

   - kicad:pcbnew/dialogs/dialog_board_setup.cpp

.. req:: Display units and precision
   :id: REQ_BRD_062
   :status: proposed
   :priority: must
   :area: BRD
   :subarea: Board and design setup
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall display coordinates in millimetres, mils or inches at a user-set precision, switchable at any time without changing stored geometry.

   KiCad page settings and units toggle. Altium Properties panel (units, sheet). Allegro 'Setup > Design Parameters > Design' (user units, accuracy, extents).

   Surveyed as: SRV_BRD_040.

   Sources:

   - kicad:pcbnew/dialogs/dialog_board_setup.cpp

.. req:: Fixed absolute origin
   :id: REQ_BRD_063
   :status: proposed
   :priority: must
   :area: BRD
   :subarea: Board and design setup
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall keep a fixed absolute origin that the user cannot move.

   KiCad 'common.Control.gridSetOrigin/gridResetOrigin', 'EditorControl.drillSetOrigin/drillResetOrigin', local origin (space bar). Altium 'Edit » Origin » Set'. Allegro 'Setup > Change Drawing Origin', datums.

   Surveyed as: SRV_BRD_041.

   Sources:

   - kicad:common/tool/actions.cpp
   - kicad:pcbnew/tools/pcb_actions.cpp
   - kicad:pcbnew/dialogs/panel_pcbnew_display_origin.cpp

.. req:: Local relative origin
   :id: REQ_BRD_065
   :status: proposed
   :priority: must
   :area: BRD
   :subarea: Board and design setup
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall let the user set a local origin from which coordinates are shown relative.

   KiCad 'common.Control.gridSetOrigin/gridResetOrigin', 'EditorControl.drillSetOrigin/drillResetOrigin', local origin (space bar). Altium 'Edit » Origin » Set'. Allegro 'Setup > Change Drawing Origin', datums.

   Surveyed as: SRV_BRD_041.

   Sources:

   - kicad:common/tool/actions.cpp
   - kicad:pcbnew/tools/pcb_actions.cpp
   - kicad:pcbnew/dialogs/panel_pcbnew_display_origin.cpp

.. req:: Drill and placement origin setting
   :id: REQ_BRD_066
   :status: proposed
   :priority: must
   :area: BRD
   :subarea: Board and design setup
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall let the user set a drill and placement origin used by outputs.

   KiCad 'common.Control.gridSetOrigin/gridResetOrigin', 'EditorControl.drillSetOrigin/drillResetOrigin', local origin (space bar). Altium 'Edit » Origin » Set'. Allegro 'Setup > Change Drawing Origin', datums.

   Surveyed as: SRV_BRD_041.

   Sources:

   - kicad:common/tool/actions.cpp
   - kicad:pcbnew/tools/pcb_actions.cpp
   - kicad:pcbnew/dialogs/panel_pcbnew_display_origin.cpp

.. req:: Grid presets
   :id: REQ_BRD_067
   :status: proposed
   :priority: must
   :area: BRD
   :subarea: Board and design setup
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall store user-defined grid presets and switch between them with a single shortcut.

   KiCad grid list, fast grid 1/2, grid overrides for connected items, wires, vias, text, graphics ('common.Control.gridPreset', 'toggleGridOverrides'). Altium Grid Manager with object-purpose (Comp) grids and priorities, '.PCBGrid' export. Allegro 'Setup > Grids' per-layer etch/non-etch grids.

   Surveyed as: SRV_BRD_042.

   Sources:

   - kicad:common/dialogs/panel_grid_settings.cpp
   - kicad:common/tool/actions.cpp
   - https://www.altium.com/documentation/altium-designer/pcb/grids-guides

.. req:: Independent X and Y grid spacing
   :id: REQ_BRD_068
   :status: proposed
   :priority: must
   :area: BRD
   :subarea: Board and design setup
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall allow different X and Y spacing in one grid.

   KiCad grid list, fast grid 1/2, grid overrides for connected items, wires, vias, text, graphics ('common.Control.gridPreset', 'toggleGridOverrides'). Altium Grid Manager with object-purpose (Comp) grids and priorities, '.PCBGrid' export. Allegro 'Setup > Grids' per-layer etch/non-etch grids.

   Surveyed as: SRV_BRD_042.

   Sources:

   - kicad:common/dialogs/panel_grid_settings.cpp
   - kicad:common/tool/actions.cpp
   - https://www.altium.com/documentation/altium-designer/pcb/grids-guides

.. req:: Grids per object type
   :id: REQ_BRD_069
   :status: proposed
   :priority: must
   :area: BRD
   :subarea: Board and design setup
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall use separate grids for components, routing, vias, text and graphics.

   KiCad grid list, fast grid 1/2, grid overrides for connected items, wires, vias, text, graphics ('common.Control.gridPreset', 'toggleGridOverrides'). Altium Grid Manager with object-purpose (Comp) grids and priorities, '.PCBGrid' export. Allegro 'Setup > Grids' per-layer etch/non-etch grids.

   Surveyed as: SRV_BRD_042.

   Sources:

   - kicad:common/dialogs/panel_grid_settings.cpp
   - kicad:common/tool/actions.cpp
   - https://www.altium.com/documentation/altium-designer/pcb/grids-guides

.. req:: Local Cartesian grids
   :id: REQ_BRD_070
   :status: proposed
   :priority: could
   :area: BRD
   :subarea: Board and design setup
   :kicad: partial
   :altium: yes
   :orcad: unknown
   :allegro: partial
   :ticad: unassessed

   ticad shall provide a local Cartesian grid, with user-set rotation, over a user-defined region.

   Altium Grid Manager: local Cartesian and Polar Grid Editor (origin, angular range). Allegro supports angular placement via 'Place > Polar'/datum; KiCad has no polar grid (polar coordinates in dialogs only).

   Surveyed as: SRV_BRD_043.

   Sources:

   - https://www.altium.com/documentation/altium-designer/pcb/grids-guides
   - kicad:pcbnew/dialogs/dialog_position_relative_base.cpp

.. req:: Polar grids
   :id: REQ_BRD_071
   :status: proposed
   :priority: could
   :area: BRD
   :subarea: Board and design setup
   :kicad: partial
   :altium: yes
   :orcad: unknown
   :allegro: partial
   :ticad: unassessed

   ticad shall provide a polar grid with a user-set origin, angular step and radial step.

   Altium Grid Manager: local Cartesian and Polar Grid Editor (origin, angular range). Allegro supports angular placement via 'Place > Polar'/datum; KiCad has no polar grid (polar coordinates in dialogs only).

   Surveyed as: SRV_BRD_043.

   Sources:

   - https://www.altium.com/documentation/altium-designer/pcb/grids-guides
   - kicad:pcbnew/dialogs/dialog_position_relative_base.cpp

.. req:: Predefined track and via sizes
   :id: REQ_BRD_072
   :status: proposed
   :priority: must
   :area: BRD
   :subarea: Board and design setup
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall store user-defined lists of track widths, via sizes and differential-pair dimensions for selection during routing.

   KiCad Board Setup 'Pre-defined Sizes' (tracks, vias, diff pairs). Altium width/via rules preferred values and favourite widths. Allegro Constraint Manager physical CSets.

   Surveyed as: SRV_BRD_044.

   Sources:

   - kicad:pcbnew/dialogs/panel_setup_tracks_and_vias.cpp

.. req:: Text and graphics defaults per layer class
   :id: REQ_BRD_073
   :status: proposed
   :priority: must
   :area: BRD
   :subarea: Board and design setup
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall let the user define the default line width, text size, text thickness, italic setting and keep-upright setting per layer class.

   KiCad 'Text & Graphics' panel per layer class. Altium Preferences PCB Defaults. Allegro 'Setup > Design Parameters > Text' (text blocks).

   Surveyed as: SRV_BRD_045.

   Sources:

   - kicad:pcbnew/dialogs/panel_setup_text_and_graphics.cpp

.. req:: Dimension defaults
   :id: REQ_BRD_074
   :status: proposed
   :priority: should
   :area: BRD
   :subarea: Board and design setup
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall let the user define default dimension styles: units, precision, prefix, suffix, arrow size, text position and extension line offsets.

   KiCad 'Dimensions' setup panel. Altium dimension defaults in Preferences. Allegro Dimension Environment parameters.

   Surveyed as: SRV_BRD_046.

   Sources:

   - kicad:pcbnew/dialogs/panel_setup_dimensions.cpp

.. req:: Solder mask global settings
   :id: REQ_BRD_075
   :status: proposed
   :priority: must
   :area: BRD
   :subarea: Board and design setup
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall let the user set the board-level solder mask expansion, minimum mask web and mask-to-copper clearance.

   KiCad 'Mask & Paste' panel (expansion, min web width, mask-to-copper clearance, bridged apertures, tent vias front/back, paste clearance/relative). Altium Solder Mask Expansion and Paste Mask Expansion rules, tenting. Allegro padstack mask/paste definitions and DFM rules.

   Surveyed as: SRV_BRD_047.

   Sources:

   - kicad:pcbnew/dialogs/panel_setup_mask_and_paste.cpp

.. req:: Paste global settings
   :id: REQ_BRD_076
   :status: proposed
   :priority: must
   :area: BRD
   :subarea: Board and design setup
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall let the user set the board-level paste clearance as an absolute and as a relative value.

   KiCad 'Mask & Paste' panel (expansion, min web width, mask-to-copper clearance, bridged apertures, tent vias front/back, paste clearance/relative). Altium Solder Mask Expansion and Paste Mask Expansion rules, tenting. Allegro padstack mask/paste definitions and DFM rules.

   Surveyed as: SRV_BRD_047.

   Sources:

   - kicad:pcbnew/dialogs/panel_setup_mask_and_paste.cpp

.. req:: Via tenting
   :id: REQ_BRD_077
   :status: proposed
   :priority: must
   :area: BRD
   :subarea: Board and design setup
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall let the user set via tenting separately for the front and the back of the board.

   KiCad 'Mask & Paste' panel (expansion, min web width, mask-to-copper clearance, bridged apertures, tent vias front/back, paste clearance/relative). Altium Solder Mask Expansion and Paste Mask Expansion rules, tenting. Allegro padstack mask/paste definitions and DFM rules.

   Surveyed as: SRV_BRD_047.

   Sources:

   - kicad:pcbnew/dialogs/panel_setup_mask_and_paste.cpp

.. req:: Per-footprint and per-pad mask overrides
   :id: REQ_BRD_078
   :status: proposed
   :priority: must
   :area: BRD
   :subarea: Board and design setup
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall let the user override the board-level solder mask and paste settings per footprint and per pad.

   KiCad 'Mask & Paste' panel (expansion, min web width, mask-to-copper clearance, bridged apertures, tent vias front/back, paste clearance/relative). Altium Solder Mask Expansion and Paste Mask Expansion rules, tenting. Allegro padstack mask/paste definitions and DFM rules.

   Surveyed as: SRV_BRD_047.

   Sources:

   - kicad:pcbnew/dialogs/panel_setup_mask_and_paste.cpp

.. req:: Zone defaults
   :id: REQ_BRD_079
   :status: proposed
   :priority: should
   :area: BRD
   :subarea: Board and design setup
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall apply user-defined default zone properties (clearance, minimum width, thermal relief, fill mode and hatch) to each new zone.

   KiCad 'Zones' setup panel and hatch offset panel. Altium Polygon defaults and Plane rules. Allegro 'Shape > Global Dynamic Params'.

   Surveyed as: SRV_BRD_048.

   Sources:

   - kicad:pcbnew/dialogs/panel_setup_zones.cpp
   - kicad:pcbnew/dialogs/panel_setup_zone_hatch_offsets.cpp

.. req:: Board text variables
   :id: REQ_BRD_080
   :status: proposed
   :priority: should
   :area: BRD
   :subarea: Board and design setup
   :kicad: yes
   :altium: yes
   :orcad: partial
   :allegro: partial
   :ticad: unassessed

   ticad shall substitute board-level text variables (title, revision, date, board thickness and layer name) in text placed on the board.

   KiCad text variables (project) and '${LAYER}' etc. Altium special strings ('.Total_Thickness', '.Layer_Name'). Allegro uses text parameters and drawing title blocks.

   Surveyed as: SRV_BRD_049.

   Sources:

   - kicad:pcbnew/dialogs/panel_setup_formatting.cpp
   - https://www.altium.com/documentation/altium-designer/pcb/defining-layer-stack

.. req:: Import settings from another board
   :id: REQ_BRD_081
   :status: proposed
   :priority: should
   :area: BRD
   :subarea: Board and design setup
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall import user-selected setup categories (layers, layer stack, design rules, net classes and text and graphics defaults) from another board file.

   KiCad 'Import Settings from Another Board' dialog. Altium imports rules and stackup separately. Allegro 'File > Import > Techfile' and 'Tools > Technology File'.

   Surveyed as: SRV_BRD_050, SRV_LIB_124.

   Sources:

   - kicad:pcbnew/dialogs/dialog_import_settings.cpp

.. req:: Board templates
   :id: REQ_BRD_082
   :status: proposed
   :priority: should
   :area: BRD
   :subarea: Board and design setup
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall create a new board from a template holding a board outline, layer stack, layers, design rules, title block and mechanical features.

   KiCad project templates. Altium Board templates/Workspace templates. Allegro '.brd' seed files and technology files.

   Surveyed as: SRV_BRD_051.

   Sources:

   - https://docs.kicad.org/
   - https://www.altium.com/documentation/altium-designer/pcb/defining-layer-stack

.. req:: Rotation increment
   :id: REQ_BRD_083
   :status: proposed
   :priority: must
   :area: BRD
   :subarea: Board and design setup
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall let the user set the default rotation increment for placement and graphics.

   KiCad rotation angle setting and 'EditorControl.angleSnapModeChanged'. Altium Rotation Step in Preferences. Allegro 'Setup > Design Parameters > Mirror/Rotation'.

   Surveyed as: SRV_BRD_052.

   Sources:

   - kicad:pcbnew/tools/pcb_actions.cpp

.. req:: Angle snapping mode
   :id: REQ_BRD_084
   :status: proposed
   :priority: must
   :area: BRD
   :subarea: Board and design setup
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall let the user set the angle snapping mode for placement and graphics.

   KiCad rotation angle setting and 'EditorControl.angleSnapModeChanged'. Altium Rotation Step in Preferences. Allegro 'Setup > Design Parameters > Mirror/Rotation'.

   Surveyed as: SRV_BRD_052.

   Sources:

   - kicad:pcbnew/tools/pcb_actions.cpp

Interactive component placement
-------------------------------

.. req:: Place footprint from library
   :id: REQ_BRD_085
   :status: proposed
   :priority: must
   :area: BRD
   :subarea: Interactive component placement
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall attach a footprint chosen from the library to the cursor for interactive positioning.

   KiCad has a footprint chooser, a place-footprint action and a find-and-move action that finds an item by reference. Altium drags from the Components panel or moves a component chosen by designator to the cursor. Allegro places manually from a placement list by reference designator, part or symbol, and OrCAD X places from engineering change orders.

   Surveyed as: SRV_BRD_053.

   Sources:

   - kicad:pcbnew/tools/pcb_actions.cpp
   - https://www.altium.com/documentation/altium-designer/pcb/placing-components/advanced-tools
   - https://www.ema-eda.com/how-to-page/how-to-quick-place-components-on-the-pcb-with-orcad-x/

.. req:: Place from unplaced component list
   :id: REQ_BRD_086
   :status: proposed
   :priority: must
   :area: BRD
   :subarea: Interactive component placement
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall attach a component chosen from the list of unplaced components or pending netlist changes to the cursor for interactive positioning.

   KiCad has a footprint chooser, a place-footprint action and a find-and-move action that finds an item by reference. Altium drags from the Components panel or moves a component chosen by designator to the cursor. Allegro places manually from a placement list by reference designator, part or symbol, and OrCAD X places from engineering change orders.

   Surveyed as: SRV_BRD_053.

   Sources:

   - kicad:pcbnew/tools/pcb_actions.cpp
   - https://www.altium.com/documentation/altium-designer/pcb/placing-components/advanced-tools
   - https://www.ema-eda.com/how-to-page/how-to-quick-place-components-on-the-pcb-with-orcad-x/

.. req:: Find and move by reference designator
   :id: REQ_BRD_087
   :status: proposed
   :priority: must
   :area: BRD
   :subarea: Interactive component placement
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall find a component by reference designator and move it to the cursor.

   KiCad has a footprint chooser, a place-footprint action and a find-and-move action that finds an item by reference. Altium drags from the Components panel or moves a component chosen by designator to the cursor. Allegro places manually from a placement list by reference designator, part or symbol, and OrCAD X places from engineering change orders.

   Surveyed as: SRV_BRD_053.

   Sources:

   - kicad:pcbnew/tools/pcb_actions.cpp
   - https://www.altium.com/documentation/altium-designer/pcb/placing-components/advanced-tools
   - https://www.ema-eda.com/how-to-page/how-to-quick-place-components-on-the-pcb-with-orcad-x/

.. req:: Move with reference point
   :id: REQ_BRD_088
   :status: proposed
   :priority: must
   :area: BRD
   :subarea: Interactive component placement
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall move a selection by dragging with a user-chosen anchor point.

   KiCad 'InteractiveMove.move', 'moveWithReference', 'InteractiveEdit.moveExact', 'PositionRelative.positionRelative' (relative to item, grid or local origin, polar). Altium Properties panel X/Y and 'Edit » Move » Move Selection by X, Y'. Allegro 'Move' with point options and 'ix/iy' command-line coordinates.

   Surveyed as: SRV_BRD_054.

   Sources:

   - kicad:pcbnew/tools/pcb_actions.cpp
   - kicad:pcbnew/tools/position_relative_tool.cpp
   - https://www.altium.com/documentation/altium-designer/pcb/placing-components

.. req:: Exact numeric move
   :id: REQ_BRD_089
   :status: proposed
   :priority: must
   :area: BRD
   :subarea: Interactive component placement
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall move a selection by an absolute or relative offset entered numerically in Cartesian or polar coordinates.

   KiCad 'InteractiveMove.move', 'moveWithReference', 'InteractiveEdit.moveExact', 'PositionRelative.positionRelative' (relative to item, grid or local origin, polar). Altium Properties panel X/Y and 'Edit » Move » Move Selection by X, Y'. Allegro 'Move' with point options and 'ix/iy' command-line coordinates.

   Surveyed as: SRV_BRD_054.

   Sources:

   - kicad:pcbnew/tools/pcb_actions.cpp
   - kicad:pcbnew/tools/position_relative_tool.cpp
   - https://www.altium.com/documentation/altium-designer/pcb/placing-components

.. req:: Move individually
   :id: REQ_BRD_090
   :status: proposed
   :priority: should
   :area: BRD
   :subarea: Interactive component placement
   :kicad: yes
   :altium: yes
   :orcad: partial
   :allegro: yes
   :ticad: unassessed

   ticad shall move each item of a multi-item selection one after another in a single command.

   KiCad 'InteractiveMove.moveIndividually'. Altium Reposition Selected Components (in selection order). Allegro 'Place > Manually' sequential placement.

   Surveyed as: SRV_BRD_055.

   Sources:

   - kicad:pcbnew/tools/pcb_actions.cpp
   - https://www.altium.com/documentation/altium-designer/pcb/placing-components/advanced-tools

.. req:: Rotate by increment
   :id: REQ_BRD_091
   :status: proposed
   :priority: must
   :area: BRD
   :subarea: Interactive component placement
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall rotate selected components by the configured rotation increment on a single command.

   KiCad 'rotateCw/rotateCcw', properties dialog angle. Altium Spacebar/Shift+Spacebar and Rotation field; 'Tools » Optimize Component Rotation'. Allegro 'Edit > Spin', rotation in Placement mode.

   Surveyed as: SRV_BRD_056.

   Sources:

   - kicad:pcbnew/tools/pcb_actions.cpp
   - https://www.altium.com/documentation/altium-designer/pcb/placing-components

.. req:: Rotate by entered angle
   :id: REQ_BRD_092
   :status: proposed
   :priority: must
   :area: BRD
   :subarea: Interactive component placement
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall rotate selected components by a user-entered angle about the component origin or the selection centre.

   KiCad 'rotateCw/rotateCcw', properties dialog angle. Altium Spacebar/Shift+Spacebar and Rotation field; 'Tools » Optimize Component Rotation'. Allegro 'Edit > Spin', rotation in Placement mode.

   Surveyed as: SRV_BRD_056.

   Sources:

   - kicad:pcbnew/tools/pcb_actions.cpp
   - https://www.altium.com/documentation/altium-designer/pcb/placing-components

.. req:: Flip component to opposite side
   :id: REQ_BRD_093
   :status: proposed
   :priority: must
   :area: BRD
   :subarea: Interactive component placement
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall flip a component to the opposite board side, mirroring its geometry and swapping its paired layers about a user-selected flip axis.

   KiCad 'InteractiveEdit.flip' (left/right or top/bottom flip preference). Altium Layer property / L key while dragging. Allegro 'Edit > Mirror' / 'Place > Mirror'.

   Surveyed as: SRV_BRD_057.

   Sources:

   - kicad:pcbnew/tools/pcb_actions.cpp
   - https://www.altium.com/documentation/altium-designer/pcb/placing-components

.. req:: Swap component positions
   :id: REQ_BRD_094
   :status: proposed
   :priority: should
   :area: BRD
   :subarea: Interactive component placement
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall swap the positions, orientations and sides of two selected components.

   KiCad 'InteractiveEdit.swap'. Altium 'Swap Components'. Allegro 'Place > Swap > Components'.

   Surveyed as: SRV_BRD_058.

   Sources:

   - kicad:pcbnew/tools/pcb_actions.cpp
   - https://www.altium.com/documentation/altium-designer/pcb/placing-components/advanced-tools

.. req:: Align components
   :id: REQ_BRD_095
   :status: proposed
   :priority: must
   :area: BRD
   :subarea: Interactive component placement
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall align selected components on their left, right, top, bottom or centre lines.

   KiCad 'AlignAndDistribute.alignTop/Bottom/Left/Right/CenterX/CenterY', 'distributeHorizontallyCenters/Gaps', 'distributeVerticallyCenters/Gaps'. Altium 'Align' submenu (align, distribute, increase/decrease spacing). OrCAD X / Allegro Align Components in Properties panel / Placement Edit (needs 3+ for distribute).

   Surveyed as: SRV_BRD_059.

   Sources:

   - kicad:pcbnew/tools/align_distribute_tool.cpp
   - https://resources.pcb.cadence.com/blog/2024-use-the-orcad-x-align-components-feature-for-better-assemblies
   - https://www.altium.com/documentation/altium-designer/pcb-placement-editing-techniques

.. req:: Distribute components
   :id: REQ_BRD_096
   :status: proposed
   :priority: must
   :area: BRD
   :subarea: Interactive component placement
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall distribute three or more selected components horizontally or vertically with equal centre spacing or equal gaps.

   KiCad 'AlignAndDistribute.alignTop/Bottom/Left/Right/CenterX/CenterY', 'distributeHorizontallyCenters/Gaps', 'distributeVerticallyCenters/Gaps'. Altium 'Align' submenu (align, distribute, increase/decrease spacing). OrCAD X / Allegro Align Components in Properties panel / Placement Edit (needs 3+ for distribute).

   Surveyed as: SRV_BRD_059.

   Sources:

   - kicad:pcbnew/tools/align_distribute_tool.cpp
   - https://resources.pcb.cadence.com/blog/2024-use-the-orcad-x-align-components-feature-for-better-assemblies
   - https://www.altium.com/documentation/altium-designer/pcb-placement-editing-techniques

.. req:: Align to anchor item
   :id: REQ_BRD_097
   :status: proposed
   :priority: should
   :area: BRD
   :subarea: Interactive component placement
   :kicad: partial
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall align a selection to a user-chosen anchor item rather than to the selection extremes.

   KiCad aligns to the locked item or the item under the cursor. Altium 'Align To Grid' and align to selection anchor; Shift-alignment to pads. Allegro alignment to a reference component in Placement Edit mode.

   Surveyed as: SRV_BRD_060.

   Sources:

   - kicad:pcbnew/tools/align_distribute_tool.cpp
   - https://www.altium.com/documentation/altium-designer/pcb/placing-components/advanced-tools
   - https://resources.pcb.cadence.com/blog/2024-use-the-orcad-x-align-components-feature-for-better-assemblies

.. req:: Alignment guides during move
   :id: REQ_BRD_098
   :status: proposed
   :priority: should
   :area: BRD
   :subarea: Interactive component placement
   :kicad: partial
   :altium: yes
   :orcad: unknown
   :allegro: unknown
   :ticad: unassessed

   ticad shall show alignment guides to the edges, centres and pad centres of nearby components while the user moves a component, and snap the moved component to them.

   Altium Smart Component Alignment (Ctrl: component boundaries; Shift: pads). KiCad construction-geometry snapping and snap lines ('construction_manager') for points/lines of nearby items. Cadence: alignment guides not confirmed.

   Surveyed as: SRV_BRD_061.

   Sources:

   - kicad:common/tool/construction_manager.cpp
   - kicad:pcbnew/tools/pcb_grid_helper.cpp
   - https://www.altium.com/documentation/altium-designer/pcb/placing-components/advanced-tools

.. req:: Snap to grid
   :id: REQ_BRD_099
   :status: proposed
   :priority: must
   :area: BRD
   :subarea: Interactive component placement
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall snap the cursor and moved objects to the active grid.

   KiCad grid helper with magnetic pads/graphics and snap to anchors. Altium Snap Options (Snap to Board Shape, object hotspots) and Smart Component Snap to nearest pad. Allegro 'Snap Pick To' (pin, segment vertex, intersection).

   Surveyed as: SRV_BRD_062.

   Sources:

   - kicad:pcbnew/tools/pcb_grid_helper.cpp
   - https://www.altium.com/documentation/altium-designer/pcb/placing-components/advanced-tools
   - https://www.altium.com/documentation/altium-designer/pcb/grids-guides

.. req:: Snap to object features
   :id: REQ_BRD_100
   :status: proposed
   :priority: must
   :area: BRD
   :subarea: Interactive component placement
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall snap the cursor to pad centres, component origins, line ends, midpoints, centres and intersections, with each snap type individually switchable.

   KiCad grid helper with magnetic pads/graphics and snap to anchors. Altium Snap Options (Snap to Board Shape, object hotspots) and Smart Component Snap to nearest pad. Allegro 'Snap Pick To' (pin, segment vertex, intersection).

   Surveyed as: SRV_BRD_062.

   Sources:

   - kicad:pcbnew/tools/pcb_grid_helper.cpp
   - https://www.altium.com/documentation/altium-designer/pcb/placing-components/advanced-tools
   - https://www.altium.com/documentation/altium-designer/pcb/grids-guides

.. req:: Move to grid
   :id: REQ_BRD_101
   :status: proposed
   :priority: could
   :area: BRD
   :subarea: Interactive component placement
   :kicad: no
   :altium: yes
   :orcad: unknown
   :allegro: unknown
   :ticad: unassessed

   ticad shall snap the origins of all selected components onto the placement grid in one command.

   Altium 'Move Components to Grid' (Tools » Component Placement / Align to Grid). KiCad: no single command (move snaps). Allegro: 'Place > Move to grid' not confirmed.

   Surveyed as: SRV_BRD_063.

   Sources:

   - https://www.altium.com/documentation/altium-designer/pcb-placement-editing-techniques

.. req:: Push placement mode
   :id: REQ_BRD_102
   :status: proposed
   :priority: should
   :area: BRD
   :subarea: Interactive component placement
   :kicad: no
   :altium: yes
   :orcad: unknown
   :allegro: unknown
   :ticad: unassessed

   ticad shall provide a placement mode in which a moved component pushes neighbouring unlocked components aside to keep component clearance.

   Altium placement modes cycled with R: Ignore Obstacles, Push Obstacles, Avoid Obstacles (locked parts not pushed). KiCad: no component shove (only courtyard collision display). Cadence: not confirmed.

   Surveyed as: SRV_BRD_064.

   Sources:

   - https://www.altium.com/documentation/altium-designer/pcb/placing-components/advanced-tools

.. req:: Avoid placement mode
   :id: REQ_BRD_103
   :status: proposed
   :priority: should
   :area: BRD
   :subarea: Interactive component placement
   :kicad: no
   :altium: yes
   :orcad: unknown
   :allegro: unknown
   :ticad: unassessed

   ticad shall provide a placement mode in which a moved component stops at the nearest position that meets component clearance.

   Altium placement modes cycled with R: Ignore Obstacles, Push Obstacles, Avoid Obstacles (locked parts not pushed). KiCad: no component shove (only courtyard collision display). Cadence: not confirmed.

   Surveyed as: SRV_BRD_064.

   Sources:

   - https://www.altium.com/documentation/altium-designer/pcb/placing-components/advanced-tools

.. req:: Stretch tracks when moving a component
   :id: REQ_BRD_104
   :status: proposed
   :priority: should
   :area: BRD
   :subarea: Interactive component placement
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall keep the tracks of a moved component attached by stretching them when the user selects stretch mode.

   KiCad drag ('InteractiveRouter.InlineDrag' / drag footprints with tracks). Altium drag with connected tracks option. Presto moves components and dynamically adjusts routed traces; Allegro 'Slide' / move with stretch etch option.

   Surveyed as: SRV_BRD_065.

   Sources:

   - kicad:pcbnew/tools/pcb_actions.cpp
   - https://community.cadence.com/cadence_technology_forums/orcadx/f/orcad-x-presto-pcb/62979/how-to-move-or-align-components-objects-in-orcad-x-presto

.. req:: Re-route tracks when moving a component
   :id: REQ_BRD_105
   :status: proposed
   :priority: should
   :area: BRD
   :subarea: Interactive component placement
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall keep the tracks of a moved component attached by re-routing them when the user selects re-route mode.

   KiCad drag ('InteractiveRouter.InlineDrag' / drag footprints with tracks). Altium drag with connected tracks option. Presto moves components and dynamically adjusts routed traces; Allegro 'Slide' / move with stretch etch option.

   Surveyed as: SRV_BRD_065.

   Sources:

   - kicad:pcbnew/tools/pcb_actions.cpp
   - https://community.cadence.com/cadence_technology_forums/orcadx/f/orcad-x-presto-pcb/62979/how-to-move-or-align-components-objects-in-orcad-x-presto

.. req:: Live ratsnest during move
   :id: REQ_BRD_106
   :status: proposed
   :priority: should
   :area: BRD
   :subarea: Interactive component placement
   :kicad: partial
   :altium: yes
   :orcad: partial
   :allegro: partial
   :ticad: unassessed

   ticad shall update the ratsnest live while the user moves a component.

   KiCad dynamic ratsnest ('Control.updateLocalRatsnest', hide dynamic ratsnest). Altium Optimal Placement Vector / Component Positioning Guide. Allegro rats display and placement "rats" options.

   Surveyed as: SRV_BRD_066.

   Sources:

   - kicad:pcbnew/tools/pcb_actions.cpp
   - https://www.altium.com/documentation/altium-designer/pcb/placing-components/advanced-tools

.. req:: Optimal position vector
   :id: REQ_BRD_107
   :status: proposed
   :priority: should
   :area: BRD
   :subarea: Interactive component placement
   :kicad: partial
   :altium: yes
   :orcad: partial
   :allegro: partial
   :ticad: unassessed

   ticad shall show the optimal-position vector, pointing at the centroid of the component's connections, while the user moves a component.

   KiCad dynamic ratsnest ('Control.updateLocalRatsnest', hide dynamic ratsnest). Altium Optimal Placement Vector / Component Positioning Guide. Allegro rats display and placement "rats" options.

   Surveyed as: SRV_BRD_066.

   Sources:

   - kicad:pcbnew/tools/pcb_actions.cpp
   - https://www.altium.com/documentation/altium-designer/pcb/placing-components/advanced-tools

.. req:: Lock and unlock items
   :id: REQ_BRD_108
   :status: proposed
   :priority: must
   :area: BRD
   :subarea: Interactive component placement
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall lock components and other items so that interactive edits do not move them.

   KiCad 'EditorControl.lock/unlock/toggleLock'. Altium Locked property, Primitives/Strings locks. Allegro 'Edit > Fix/Unfix' (FIXED property).

   Surveyed as: SRV_BRD_067.

   Sources:

   - kicad:pcbnew/tools/pcb_actions.cpp
   - https://www.altium.com/documentation/altium-designer/pcb/placing-components

.. req:: Lock state display
   :id: REQ_BRD_109
   :status: proposed
   :priority: must
   :area: BRD
   :subarea: Interactive component placement
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall show the lock state of each item on the canvas.

   KiCad 'EditorControl.lock/unlock/toggleLock'. Altium Locked property, Primitives/Strings locks. Allegro 'Edit > Fix/Unfix' (FIXED property).

   Surveyed as: SRV_BRD_067.

   Sources:

   - kicad:pcbnew/tools/pcb_actions.cpp
   - https://www.altium.com/documentation/altium-designer/pcb/placing-components

.. req:: Bulk lock editing
   :id: REQ_BRD_110
   :status: proposed
   :priority: must
   :area: BRD
   :subarea: Interactive component placement
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall set or clear the lock of all selected items in one command.

   KiCad 'EditorControl.lock/unlock/toggleLock'. Altium Locked property, Primitives/Strings locks. Allegro 'Edit > Fix/Unfix' (FIXED property).

   Surveyed as: SRV_BRD_067.

   Sources:

   - kicad:pcbnew/tools/pcb_actions.cpp
   - https://www.altium.com/documentation/altium-designer/pcb/placing-components

.. req:: Duplicate with designator increment
   :id: REQ_BRD_111
   :status: proposed
   :priority: must
   :area: BRD
   :subarea: Interactive component placement
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall duplicate a selection and increment the reference designators of the copies.

   KiCad duplicate / duplicate-increment, 'copyWithReference', paste special. Altium 'Edit » Paste Special' (Paste Array, keep net name, duplicate designator). Allegro 'Edit > Copy', Presto Paste Special.

   Surveyed as: SRV_BRD_068.

   Sources:

   - kicad:pcbnew/tools/pcb_actions.cpp
   - https://www.altium.com/documentation/altium-designer/pcb/placing-components
   - https://community.cadence.com/cadence_technology_forums/orcadx/f/orcad-x-presto-pcb/58546/how-to-create-keepout-shapes-and-define-constraint-regions

.. req:: Paste keeping net names
   :id: REQ_BRD_112
   :status: proposed
   :priority: must
   :area: BRD
   :subarea: Interactive component placement
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall paste copied items with their net names kept when the user selects that option.

   KiCad duplicate / duplicate-increment, 'copyWithReference', paste special. Altium 'Edit » Paste Special' (Paste Array, keep net name, duplicate designator). Allegro 'Edit > Copy', Presto Paste Special.

   Surveyed as: SRV_BRD_068.

   Sources:

   - kicad:pcbnew/tools/pcb_actions.cpp
   - https://www.altium.com/documentation/altium-designer/pcb/placing-components
   - https://community.cadence.com/cadence_technology_forums/orcadx/f/orcad-x-presto-pcb/58546/how-to-create-keepout-shapes-and-define-constraint-regions

.. req:: Paste at original location
   :id: REQ_BRD_113
   :status: proposed
   :priority: must
   :area: BRD
   :subarea: Interactive component placement
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall paste copied items at their original location when the user selects that option.

   KiCad duplicate / duplicate-increment, 'copyWithReference', paste special. Altium 'Edit » Paste Special' (Paste Array, keep net name, duplicate designator). Allegro 'Edit > Copy', Presto Paste Special.

   Surveyed as: SRV_BRD_068.

   Sources:

   - kicad:pcbnew/tools/pcb_actions.cpp
   - https://www.altium.com/documentation/altium-designer/pcb/placing-components
   - https://community.cadence.com/cadence_technology_forums/orcadx/f/orcad-x-presto-pcb/58546/how-to-create-keepout-shapes-and-define-constraint-regions

.. req:: Component text positioning
   :id: REQ_BRD_114
   :status: proposed
   :priority: must
   :area: BRD
   :subarea: Interactive component placement
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall move, rotate and resize the reference and value texts of a component independently of the component.

   KiCad footprint text editing and "Update/reset text positions" in exchange footprints. Altium designator/comment handles, Hide/Show Designator, 'Component Text Autoposition'. Allegro refdes text on silk and assembly subclasses.

   Surveyed as: SRV_BRD_069.

   Sources:

   - kicad:pcbnew/dialogs/dialog_exchange_footprints_base.cpp
   - https://www.altium.com/documentation/altium-designer/pcb/placing-components

.. req:: Component text visibility
   :id: REQ_BRD_115
   :status: proposed
   :priority: must
   :area: BRD
   :subarea: Interactive component placement
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall hide and show the reference and value texts of a component independently of the component.

   KiCad footprint text editing and "Update/reset text positions" in exchange footprints. Altium designator/comment handles, Hide/Show Designator, 'Component Text Autoposition'. Allegro refdes text on silk and assembly subclasses.

   Surveyed as: SRV_BRD_069.

   Sources:

   - kicad:pcbnew/dialogs/dialog_exchange_footprints_base.cpp
   - https://www.altium.com/documentation/altium-designer/pcb/placing-components

.. req:: Reset component text to library
   :id: REQ_BRD_116
   :status: proposed
   :priority: must
   :area: BRD
   :subarea: Interactive component placement
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall reset the reference and value texts of a component to their library positions.

   KiCad footprint text editing and "Update/reset text positions" in exchange footprints. Altium designator/comment handles, Hide/Show Designator, 'Component Text Autoposition'. Allegro refdes text on silk and assembly subclasses.

   Surveyed as: SRV_BRD_069.

   Sources:

   - kicad:pcbnew/dialogs/dialog_exchange_footprints_base.cpp
   - https://www.altium.com/documentation/altium-designer/pcb/placing-components

.. req:: Assembly designator layer
   :id: REQ_BRD_117
   :status: proposed
   :priority: should
   :area: BRD
   :subarea: Interactive component placement
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall maintain reference designator text on assembly layers separately from silkscreen, placed at the component centre.

   KiCad '${REFERENCE}' on F.Fab/B.Fab. Altium 'Tools » Add Designators for Assembly Drawing'. Allegro RefDes/Assembly_Top subclasses.

   Surveyed as: SRV_BRD_070.

   Sources:

   - https://www.altium.com/documentation/altium-designer/pcb/placing-components

.. req:: Selection filters
   :id: REQ_BRD_119
   :status: proposed
   :priority: must
   :area: BRD
   :subarea: Interactive component placement
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall filter selections by object type, side, locked state and layer.

   KiCad selection filter panel ('InteractiveSelection.FilterSelection'). Altium Selection Filter. Allegro Find filter / Placement Edit application mode.

   Surveyed as: SRV_BRD_072.

   Sources:

   - kicad:pcbnew/tools/pcb_selection_tool.cpp

.. req:: Placement editing mode
   :id: REQ_BRD_120
   :status: proposed
   :priority: could
   :area: BRD
   :subarea: Interactive component placement
   :kicad: partial
   :altium: partial
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall provide an editing mode in which a single click selects and drags components, the context menu shows placement commands and tracks are ignored.

   Allegro/OrCAD X 'Placement Edit' application mode. Altium/KiCad achieve this with selection filters.

   Surveyed as: SRV_BRD_073.

   Sources:

   - https://community.cadence.com/cadence_blogs_8/b/pcb/posts/place-replicate-to-increase-ip-reuse-and-decrease-design-time

.. req:: Explode component to primitives
   :id: REQ_BRD_121
   :status: proposed
   :priority: could
   :area: BRD
   :subarea: Interactive component placement
   :kicad: partial
   :altium: yes
   :orcad: unknown
   :allegro: partial
   :ticad: unassessed

   ticad shall convert a placed component into free primitives.

   Altium 'Explode Component to Free Primitives', 'Add Selected Primitives to Component'. KiCad: edit footprint in place and save to board ('ModuleEditor.loadFootprintFromBoard/saveFootprintToBoard'). Allegro: 'Refresh Symbol'/symbol edit.

   Surveyed as: SRV_BRD_074.

   Sources:

   - kicad:pcbnew/tools/pcb_actions.cpp
   - https://www.altium.com/documentation/altium-designer/pcb/placing-components

.. req:: Add primitives to component
   :id: REQ_BRD_122
   :status: proposed
   :priority: could
   :area: BRD
   :subarea: Interactive component placement
   :kicad: partial
   :altium: yes
   :orcad: unknown
   :allegro: partial
   :ticad: unassessed

   ticad shall add free primitives to a placed component.

   Altium 'Explode Component to Free Primitives', 'Add Selected Primitives to Component'. KiCad: edit footprint in place and save to board ('ModuleEditor.loadFootprintFromBoard/saveFootprintToBoard'). Allegro: 'Refresh Symbol'/symbol edit.

   Surveyed as: SRV_BRD_074.

   Sources:

   - kicad:pcbnew/tools/pcb_actions.cpp
   - https://www.altium.com/documentation/altium-designer/pcb/placing-components

Placement automation
--------------------

.. req:: Initial spread of unplaced components
   :id: REQ_BRD_123
   :status: proposed
   :priority: must
   :area: BRD
   :subarea: Placement automation
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall place new components outside the board outline in a compact arrangement grouped by schematic sheet, room or value when the user imports a netlist.

   KiCad spreads new footprints ('spread_footprints') and 'packAndMoveFootprints'. Altium places new components to the right of the board grouped by room. OrCAD X Quickplace (by room, net name, refdes; Around Package Keepin), Presto 'ECO > Quickplace Components'.

   Surveyed as: SRV_BRD_075.

   Sources:

   - kicad:pcbnew/autorouter/spread_footprints.cpp
   - https://www.ema-eda.com/how-to-page/how-to-quick-place-components-on-the-pcb-with-orcad-x/

.. req:: Arrange within rectangle
   :id: REQ_BRD_124
   :status: proposed
   :priority: should
   :area: BRD
   :subarea: Placement automation
   :kicad: partial
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall arrange selected components compactly inside a user-drawn rectangle.

   Altium 'Arrange Within Room', 'Arrange Within Rectangle', 'Arrange Outside Board'. KiCad 'InteractiveEdit.packAndMoveFootprints'. Allegro Quickplace by room / 'Place > Autoplace'.

   Surveyed as: SRV_BRD_076.

   Sources:

   - kicad:pcbnew/tools/pcb_actions.cpp
   - https://www.altium.com/documentation/altium-designer/pcb/placing-components/advanced-tools
   - https://www.ema-eda.com/how-to-page/how-to-quick-place-components-on-the-pcb-with-orcad-x/

.. req:: Arrange within room
   :id: REQ_BRD_125
   :status: proposed
   :priority: should
   :area: BRD
   :subarea: Placement automation
   :kicad: partial
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall arrange selected components compactly inside their room.

   Altium 'Arrange Within Room', 'Arrange Within Rectangle', 'Arrange Outside Board'. KiCad 'InteractiveEdit.packAndMoveFootprints'. Allegro Quickplace by room / 'Place > Autoplace'.

   Surveyed as: SRV_BRD_076.

   Sources:

   - kicad:pcbnew/tools/pcb_actions.cpp
   - https://www.altium.com/documentation/altium-designer/pcb/placing-components/advanced-tools
   - https://www.ema-eda.com/how-to-page/how-to-quick-place-components-on-the-pcb-with-orcad-x/

.. req:: Arrange outside board
   :id: REQ_BRD_126
   :status: proposed
   :priority: should
   :area: BRD
   :subarea: Placement automation
   :kicad: partial
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall arrange selected components compactly outside the board outline.

   Altium 'Arrange Within Room', 'Arrange Within Rectangle', 'Arrange Outside Board'. KiCad 'InteractiveEdit.packAndMoveFootprints'. Allegro Quickplace by room / 'Place > Autoplace'.

   Surveyed as: SRV_BRD_076.

   Sources:

   - kicad:pcbnew/tools/pcb_actions.cpp
   - https://www.altium.com/documentation/altium-designer/pcb/placing-components/advanced-tools
   - https://www.ema-eda.com/how-to-page/how-to-quick-place-components-on-the-pcb-with-orcad-x/

.. req:: Cross-placement one by one
   :id: REQ_BRD_127
   :status: proposed
   :priority: should
   :area: BRD
   :subarea: Placement automation
   :kicad: partial
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall attach the components selected in the schematic to the cursor one after another in the board editor.

   Altium Reposition Selected Components with cross-select order. OrCAD X cross-placement (place parts selected in Capture). KiCad selects synced items and grabs them via move.

   Surveyed as: SRV_BRD_078.

   Sources:

   - https://www.altium.com/documentation/altium-designer/pcb/placing-components/advanced-tools
   - https://resources.pcb.cadence.com/blog/2024-cross-select-components-in-orcad-x
   - https://www.ema-eda.com/how-to-page/how-to-place-components-on-the-pcb-from-the-schematic/

.. req:: Cross-placement as cluster
   :id: REQ_BRD_128
   :status: proposed
   :priority: should
   :area: BRD
   :subarea: Placement automation
   :kicad: partial
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall attach the components selected in the schematic to the cursor as one cluster in the board editor.

   Altium Reposition Selected Components with cross-select order. OrCAD X cross-placement (place parts selected in Capture). KiCad selects synced items and grabs them via move.

   Surveyed as: SRV_BRD_078.

   Sources:

   - https://www.altium.com/documentation/altium-designer/pcb/placing-components/advanced-tools
   - https://resources.pcb.cadence.com/blog/2024-cross-select-components-in-orcad-x
   - https://www.ema-eda.com/how-to-page/how-to-place-components-on-the-pcb-from-the-schematic/

.. req:: Select by schematic sheet
   :id: REQ_BRD_129
   :status: proposed
   :priority: must
   :area: BRD
   :subarea: Placement automation
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall select all components that belong to a chosen schematic sheet.

   KiCad 'InteractiveSelection.SelectOnSheet', 'SelectSameSheet'. Altium component classes per sheet, select by room/class. Allegro Quickplace / Find by schematic page or property.

   Surveyed as: SRV_BRD_079.

   Sources:

   - kicad:pcbnew/tools/pcb_actions.cpp

.. req:: Select by hierarchical block
   :id: REQ_BRD_130
   :status: proposed
   :priority: must
   :area: BRD
   :subarea: Placement automation
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall select all components that belong to a chosen hierarchical block.

   KiCad 'InteractiveSelection.SelectOnSheet', 'SelectSameSheet'. Altium component classes per sheet, select by room/class. Allegro Quickplace / Find by schematic page or property.

   Surveyed as: SRV_BRD_079.

   Sources:

   - kicad:pcbnew/tools/pcb_actions.cpp

.. req:: Select by component class
   :id: REQ_BRD_131
   :status: proposed
   :priority: must
   :area: BRD
   :subarea: Placement automation
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall select all components that belong to a chosen component class.

   KiCad 'InteractiveSelection.SelectOnSheet', 'SelectSameSheet'. Altium component classes per sheet, select by room/class. Allegro Quickplace / Find by schematic page or property.

   Surveyed as: SRV_BRD_079.

   Sources:

   - kicad:pcbnew/tools/pcb_actions.cpp

.. req:: Place from file
   :id: REQ_BRD_132
   :status: proposed
   :priority: should
   :area: BRD
   :subarea: Placement automation
   :kicad: partial
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall position components from an external placement file.

   Altium 'Place From File'. OrCAD X/Allegro placement files ('File > Import > Placement'). KiCad exports position files but imports placement only via footprint associations/scripting.

   Surveyed as: SRV_BRD_080.

   Sources:

   - https://www.altium.com/documentation/altium-designer/pcb/placing-components/advanced-tools
   - https://resources.pcb.cadence.com/orcad-x-how-to-series/orcad-x-how-to-use-placement-files
   - kicad:pcbnew/dialogs/dialog_gen_footprint_position.cpp

.. req:: Export placement file
   :id: REQ_BRD_133
   :status: proposed
   :priority: should
   :area: BRD
   :subarea: Placement automation
   :kicad: partial
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall export component positions as a placement file that the user can reuse.

   Altium 'Place From File'. OrCAD X/Allegro placement files ('File > Import > Placement'). KiCad exports position files but imports placement only via footprint associations/scripting.

   Surveyed as: SRV_BRD_080.

   Sources:

   - https://www.altium.com/documentation/altium-designer/pcb/placing-components/advanced-tools
   - https://resources.pcb.cadence.com/orcad-x-how-to-series/orcad-x-how-to-use-placement-files
   - kicad:pcbnew/dialogs/dialog_gen_footprint_position.cpp

.. req:: Automatic placement
   :id: REQ_BRD_134
   :status: proposed
   :priority: could
   :area: BRD
   :subarea: Placement automation
   :kicad: partial
   :altium: partial
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall place selected or off-board components automatically while respecting rooms, rule areas, board sides and clustering by connectivity.

   KiCad 'Autoplacer.autoplaceSelected/autoplaceOffboard' (basic). Allegro 'Place > Autoplace' and Allegro X AI placement (rooms, class-to-class spacing). Altium: auto-placer removed/legacy.

   Surveyed as: SRV_BRD_081.

   Sources:

   - kicad:pcbnew/autorouter/ar_autoplacer.cpp
   - https://www.ema-eda.com/ema-resources/how-to-page/how-to-configure-constraints-for-x-ai/

.. req:: Geographic re-annotation
   :id: REQ_BRD_135
   :status: proposed
   :priority: should
   :area: BRD
   :subarea: Placement automation
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall renumber reference designators by board position using a user-selected direction, board side and starting number.

   KiCad 'ReannotateTool.ShowReannotateDialog' (Geographical Reannotate). Altium 'Tools » Re-Annotate'. Allegro 'Logic > Auto Rename Refdes'.

   Surveyed as: SRV_BRD_082, SRV_LIB_115.

   Sources:

   - kicad:pcbnew/dialogs/dialog_board_reannotate.cpp

.. req:: Reference change back-annotation
   :id: REQ_BRD_136
   :status: proposed
   :priority: should
   :area: BRD
   :subarea: Placement automation
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall back-annotate re-annotated reference designators to the schematic.

   KiCad 'ReannotateTool.ShowReannotateDialog' (Geographical Reannotate). Altium 'Tools » Re-Annotate'. Allegro 'Logic > Auto Rename Refdes'.

   Surveyed as: SRV_BRD_082, SRV_LIB_115.

   Sources:

   - kicad:pcbnew/dialogs/dialog_board_reannotate.cpp

.. req:: Placement density map
   :id: REQ_BRD_137
   :status: proposed
   :priority: could
   :area: BRD
   :subarea: Placement automation
   :kicad: no
   :altium: no
   :orcad: unknown
   :allegro: unknown
   :ticad: unassessed

   ticad shall display a placement density or connection congestion map.

   Allegro X AI placement and density analysis; Allegro "Density" and rats congestion views. Not found in KiCad or Altium (Altium has heat map only for PDN Analyzer). Unverified for Cadence in public docs.

   Surveyed as: SRV_BRD_083.

   Sources:

   - https://community.cadence.com/cadence_blogs_8/b/pcb/posts/cadence-orcad-x-and-allegro-x-24-1-is-now-available

.. req:: Placement statistics
   :id: REQ_BRD_138
   :status: proposed
   :priority: should
   :area: BRD
   :subarea: Placement automation
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall report component counts by type and side, and the numbers of placed and unplaced components.

   KiCad 'InspectionTool.ShowBoardStatistics'. Altium Board Information/Report. Allegro 'Tools > Reports > Placed/Unplaced Components'.

   Surveyed as: SRV_BRD_084.

   Sources:

   - kicad:pcbnew/dialogs/dialog_board_statistics.cpp

.. req:: Board utilisation
   :id: REQ_BRD_139
   :status: proposed
   :priority: should
   :area: BRD
   :subarea: Placement automation
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall report the board area and the share of it covered by component area.

   KiCad 'InspectionTool.ShowBoardStatistics'. Altium Board Information/Report. Allegro 'Tools > Reports > Placed/Unplaced Components'.

   Surveyed as: SRV_BRD_084.

   Sources:

   - kicad:pcbnew/dialogs/dialog_board_statistics.cpp

Rooms, rule areas and keep-outs
-------------------------------

.. req:: Rooms bound to components
   :id: REQ_BRD_140
   :status: proposed
   :priority: must
   :area: BRD
   :subarea: Rooms, rule areas and keep-outs
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall let the user define a room bound to the components of a schematic sheet, component class or group.

   KiCad rule area "Placement" tab: place items from sheet / component class / group, with 'Multichannel.generatePlacementRuleAreas'. Altium Rooms (auto-generated per sheet, Room Definition rule, Arrange Within Room). Allegro/OrCAD X Rooms (ROOM property, Quickplace by room, max height).

   Surveyed as: SRV_BRD_085, SRV_BRD_125.

   Sources:

   - kicad:pcbnew/dialogs/panel_rule_area_properties_placement_base.cpp
   - kicad:pcbnew/dialogs/dialog_multichannel_generate_rule_areas.cpp
   - https://www.altium.com/documentation/altium-designer/working-with-rooms
   - https://www.ema-eda.com/ema-resources/how-to-page/how-to-configure-constraints-for-x-ai/

.. req:: Room moves its contents
   :id: REQ_BRD_141
   :status: proposed
   :priority: must
   :area: BRD
   :subarea: Rooms, rule areas and keep-outs
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall move the components of a room together with the room when the user moves it.

   KiCad rule area "Placement" tab: place items from sheet / component class / group, with 'Multichannel.generatePlacementRuleAreas'. Altium Rooms (auto-generated per sheet, Room Definition rule, Arrange Within Room). Allegro/OrCAD X Rooms (ROOM property, Quickplace by room, max height).

   Surveyed as: SRV_BRD_085.

   Sources:

   - kicad:pcbnew/dialogs/panel_rule_area_properties_placement_base.cpp
   - kicad:pcbnew/dialogs/dialog_multichannel_generate_rule_areas.cpp
   - https://www.altium.com/documentation/altium-designer/working-with-rooms
   - https://www.ema-eda.com/ema-resources/how-to-page/how-to-configure-constraints-for-x-ai/

.. req:: Component outside its room
   :id: REQ_BRD_142
   :status: proposed
   :priority: must
   :area: BRD
   :subarea: Rooms, rule areas and keep-outs
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall flag a component that lies outside the room to which it is assigned.

   KiCad rule area "Placement" tab: place items from sheet / component class / group, with 'Multichannel.generatePlacementRuleAreas'. Altium Rooms (auto-generated per sheet, Room Definition rule, Arrange Within Room). Allegro/OrCAD X Rooms (ROOM property, Quickplace by room, max height).

   Surveyed as: SRV_BRD_085, SRV_BRD_125.

   Sources:

   - kicad:pcbnew/dialogs/panel_rule_area_properties_placement_base.cpp
   - kicad:pcbnew/dialogs/dialog_multichannel_generate_rule_areas.cpp
   - https://www.altium.com/documentation/altium-designer/working-with-rooms
   - https://www.ema-eda.com/ema-resources/how-to-page/how-to-configure-constraints-for-x-ai/

.. req:: Automatic room generation
   :id: REQ_BRD_143
   :status: proposed
   :priority: should
   :area: BRD
   :subarea: Rooms, rule areas and keep-outs
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall generate rooms from schematic sheets or component classes, sized to their contents.

   KiCad 'Generate Placement Rule Areas'. Altium rooms created on ECO for each schematic sheet/channel. Allegro rooms from schematic ROOM property.

   Surveyed as: SRV_BRD_086.

   Sources:

   - kicad:pcbnew/tools/multichannel_tool.cpp
   - https://www.altium.com/documentation/altium-designer/working-with-rooms

.. req:: Rules scoped to a rule area
   :id: REQ_BRD_144
   :status: proposed
   :priority: must
   :area: BRD
   :subarea: Rooms, rule areas and keep-outs
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall let the user scope design rules for clearance, track width, component height and via style to a rule area.

   KiCad custom rules with 'insideArea()'/'enclosedByArea()' conditions. Altium 'WithinRoom()' query. Allegro constraint regions.

   Surveyed as: SRV_BRD_087.

   Sources:

   - kicad:pcbnew/dialogs/panel_setup_rules_help_8expression_functions.md
   - https://community.cadence.com/cadence_technology_forums/orcadx/f/orcad-x-presto-pcb/58546/how-to-create-keepout-shapes-and-define-constraint-regions

.. req:: Keep-out rule areas by object type
   :id: REQ_BRD_145
   :status: proposed
   :priority: must
   :area: BRD
   :subarea: Rooms, rule areas and keep-outs
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall provide rule areas on user-chosen layers that each forbid the object types the user selects from track, via, pad, zone and footprint.

   KiCad rule area Keepout tab: Keep out tracks, vias, pads, zone fills, footprints. Altium keep-out layer and per-layer keepouts with restrictions (Via, Track, Copper, SMD Pad, TH Pad). Allegro Route Keepout, Via Keepout, Package Keepout, Shape Keepout.

   Surveyed as: SRV_BRD_088.

   Sources:

   - kicad:pcbnew/dialogs/panel_rule_area_properties_keepout_base.cpp
   - https://community.cadence.com/cadence_technology_forums/orcadx/f/orcad-x-presto-pcb/58546/how-to-create-keepout-shapes-and-define-constraint-regions

.. req:: Package keep-in areas
   :id: REQ_BRD_146
   :status: proposed
   :priority: should
   :area: BRD
   :subarea: Rooms, rule areas and keep-outs
   :kicad: partial
   :altium: partial
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall provide keep-in rule areas that restrict component placement to inside a boundary.

   Allegro/OrCAD X 'Setup > Areas > Package Keepin / Route Keepin' (Quickplace Around Package Keepin). Altium: board outline clearance and room "Keep Objects Inside". KiCad: emulated via keep-outs and edge clearance only.

   Surveyed as: SRV_BRD_089.

   Sources:

   - https://www.ema-eda.com/how-to-page/how-to-quick-place-components-on-the-pcb-with-orcad-x/
   - https://www.ema-eda.com/how-to-page/how-to-import-a-board-outline-from-an-idx-file-with-orcad-x-presto/
   - https://www.altium.com/documentation/altium-designer/working-with-rooms

.. req:: Route keep-in areas
   :id: REQ_BRD_147
   :status: proposed
   :priority: should
   :area: BRD
   :subarea: Rooms, rule areas and keep-outs
   :kicad: partial
   :altium: partial
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall provide keep-in rule areas that restrict routing to inside a boundary.

   Allegro/OrCAD X 'Setup > Areas > Package Keepin / Route Keepin' (Quickplace Around Package Keepin). Altium: board outline clearance and room "Keep Objects Inside". KiCad: emulated via keep-outs and edge clearance only.

   Surveyed as: SRV_BRD_089.

   Sources:

   - https://www.ema-eda.com/how-to-page/how-to-quick-place-components-on-the-pcb-with-orcad-x/
   - https://www.ema-eda.com/how-to-page/how-to-import-a-board-outline-from-an-idx-file-with-orcad-x-presto/
   - https://www.altium.com/documentation/altium-designer/working-with-rooms

.. req:: Height-restricted areas
   :id: REQ_BRD_148
   :status: proposed
   :priority: should
   :area: BRD
   :subarea: Rooms, rule areas and keep-outs
   :kicad: no
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall let the user define areas with minimum and maximum component heights per board side.

   Altium Height rule scoped to a room (KB: restrict placement by height). Allegro Package Keepout with PACKAGE_HEIGHT_MIN/MAX; rooms with max height. KiCad has no component height property or height DRC.

   Surveyed as: SRV_BRD_090.

   Sources:

   - https://www.altium.com/documentation/knowledge-base/altium-designer/how-to-create-an-area-on-the-pcb-where-component-footprint-placement-is-restricted-based-upon-footprint-height
   - https://community.cadence.com/cadence_technology_forums/pcb-design/f/allegro-x-pcb-editor/63473/height-zone-check

.. req:: Component height from 3D model
   :id: REQ_BRD_151
   :status: proposed
   :priority: should
   :area: BRD
   :subarea: Rooms, rule areas and keep-outs
   :kicad: no
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall derive the component height from the 3D model of the footprint, with a manual override.

   Altium footprint Height property, falls back when no 3D body; tallest 3D body used otherwise. Allegro PACKAGE_HEIGHT_MAX/MIN on place bound. KiCad: no height property.

   Surveyed as: SRV_BRD_091.

   Sources:

   - https://www.altium.com/documentation/knowledge-base/altium-designer/understanding-component-height-vs-3d-body-height-in-altium-designer
   - https://community.cadence.com/cadence_technology_forums/pcb-design/f/allegro-x-pcb-editor/63473/height-zone-check

.. req:: Convert graphics to rule areas
   :id: REQ_BRD_152
   :status: proposed
   :priority: should
   :area: BRD
   :subarea: Rooms, rule areas and keep-outs
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall convert selected closed graphics into rule areas.

   KiCad 'Convert.convertToKeepout', 'convertToZone'. Altium 'Tools » Convert' (region to keepout). Allegro 'Shape > Change Shape Type'.

   Surveyed as: SRV_BRD_092.

   Sources:

   - kicad:pcbnew/tools/convert_tool.cpp

.. req:: Convert graphics to zones
   :id: REQ_BRD_153
   :status: proposed
   :priority: should
   :area: BRD
   :subarea: Rooms, rule areas and keep-outs
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall convert selected closed graphics into zones.

   KiCad 'Convert.convertToKeepout', 'convertToZone'. Altium 'Tools » Convert' (region to keepout). Allegro 'Shape > Change Shape Type'.

   Surveyed as: SRV_BRD_092.

   Sources:

   - kicad:pcbnew/tools/convert_tool.cpp

.. req:: Convert rule areas and zones to graphics
   :id: REQ_BRD_154
   :status: proposed
   :priority: should
   :area: BRD
   :subarea: Rooms, rule areas and keep-outs
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall convert rule areas and zones back into closed graphics.

   KiCad 'Convert.convertToKeepout', 'convertToZone'. Altium 'Tools » Convert' (region to keepout). Allegro 'Shape > Change Shape Type'.

   Surveyed as: SRV_BRD_092.

   Sources:

   - kicad:pcbnew/tools/convert_tool.cpp

.. req:: Board side restriction
   :id: REQ_BRD_156
   :status: proposed
   :priority: should
   :area: BRD
   :subarea: Rooms, rule areas and keep-outs
   :kicad: partial
   :altium: yes
   :orcad: unknown
   :allegro: yes
   :ticad: unassessed

   ticad shall let the user restrict a component or component class to the top side or the bottom side of the board.

   Altium Permitted Layers rule. Allegro placement constraint ('PLACE_TOP/BOTTOM'), DFA. KiCad custom rules can assert footprint side ('assertion' with 'A.Layer').

   Surveyed as: SRV_BRD_094.

   Sources:

   - kicad:pcbnew/drc/drc_rule_parser.cpp

.. req:: Board side violation check
   :id: REQ_BRD_157
   :status: proposed
   :priority: should
   :area: BRD
   :subarea: Rooms, rule areas and keep-outs
   :kicad: partial
   :altium: yes
   :orcad: unknown
   :allegro: yes
   :ticad: unassessed

   ticad shall flag a component placed on a board side that is forbidden for it.

   Altium Permitted Layers rule. Allegro placement constraint ('PLACE_TOP/BOTTOM'), DFA. KiCad custom rules can assert footprint side ('assertion' with 'A.Layer').

   Surveyed as: SRV_BRD_094.

   Sources:

   - kicad:pcbnew/drc/drc_rule_parser.cpp

.. req:: Component orientation restriction
   :id: REQ_BRD_158
   :status: proposed
   :priority: could
   :area: BRD
   :subarea: Rooms, rule areas and keep-outs
   :kicad: partial
   :altium: yes
   :orcad: unknown
   :allegro: yes
   :ticad: unassessed

   ticad shall let the user restrict the allowed rotations of a component class.

   Altium Component Orientations rule. Allegro placement orientation constraint. KiCad via custom 'assertion' rules on orientation.

   Surveyed as: SRV_BRD_095.

   Sources:

   - kicad:pcbnew/drc/drc_rule_parser.cpp

.. req:: Component orientation violation check
   :id: REQ_BRD_159
   :status: proposed
   :priority: could
   :area: BRD
   :subarea: Rooms, rule areas and keep-outs
   :kicad: partial
   :altium: yes
   :orcad: unknown
   :allegro: yes
   :ticad: unassessed

   ticad shall flag a component whose rotation is not allowed for its class.

   Altium Component Orientations rule. Allegro placement orientation constraint. KiCad via custom 'assertion' rules on orientation.

   Surveyed as: SRV_BRD_095.

   Sources:

   - kicad:pcbnew/drc/drc_rule_parser.cpp

Groups, arrays and layout reuse
-------------------------------

.. req:: Groups
   :id: REQ_BRD_160
   :status: proposed
   :priority: must
   :area: BRD
   :subarea: Groups, arrays and layout reuse
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall group components, tracks, graphics and zones into named, nestable groups that are selected and moved as one.

   KiCad 'common.Interactive.group/ungroup/addToGroup/removeFromGroup/groupEnter/groupLeave', group properties. Altium Unions ('Tools » Convert » Create Union') and component groups. Allegro groups ('Edit > Group'), modules.

   Surveyed as: SRV_BRD_096.

   Sources:

   - kicad:common/tool/actions.cpp
   - kicad:pcbnew/tools/pcb_group_tool.cpp

.. req:: Group editing
   :id: REQ_BRD_161
   :status: proposed
   :priority: must
   :area: BRD
   :subarea: Groups, arrays and layout reuse
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall let the user enter and leave a group to edit its members.

   KiCad 'common.Interactive.group/ungroup/addToGroup/removeFromGroup/groupEnter/groupLeave', group properties. Altium Unions ('Tools » Convert » Create Union') and component groups. Allegro groups ('Edit > Group'), modules.

   Surveyed as: SRV_BRD_096, SRV_UI_094.

   Sources:

   - kicad:common/tool/actions.cpp
   - kicad:pcbnew/tools/pcb_group_tool.cpp
   - https://www.altium.com/documentation/altium-designer/pcb/pcb-panel

.. req:: Rectangular array duplication
   :id: REQ_BRD_162
   :status: proposed
   :priority: must
   :area: BRD
   :subarea: Groups, arrays and layout reuse
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall duplicate a selection as a rectangular array with user-set row and column counts, spacing, stagger and offsets.

   KiCad 'Array.createArray' grid array (counts, spacing, stagger, numbering schemes, Duplicate vs Arrange selection, keep or assign unique designators). Altium 'Paste Array' (linear). Allegro 'Edit > Copy' with X/Y count and spacing.

   Surveyed as: SRV_BRD_097, SRV_BRD_068.

   Sources:

   - kicad:pcbnew/dialogs/dialog_create_array_base.cpp
   - kicad:pcbnew/tools/array_tool.cpp
   - kicad:pcbnew/tools/pcb_actions.cpp
   - https://www.altium.com/documentation/altium-designer/pcb/placing-components
   - https://community.cadence.com/cadence_technology_forums/orcadx/f/orcad-x-presto-pcb/58546/how-to-create-keepout-shapes-and-define-constraint-regions

.. req:: Rectangular array arrangement
   :id: REQ_BRD_163
   :status: proposed
   :priority: must
   :area: BRD
   :subarea: Groups, arrays and layout reuse
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall arrange the items of a selection into a rectangular array with user-set row and column counts, spacing, stagger and offsets.

   KiCad 'Array.createArray' grid array (counts, spacing, stagger, numbering schemes, Duplicate vs Arrange selection, keep or assign unique designators). Altium 'Paste Array' (linear). Allegro 'Edit > Copy' with X/Y count and spacing.

   Surveyed as: SRV_BRD_097.

   Sources:

   - kicad:pcbnew/dialogs/dialog_create_array_base.cpp
   - kicad:pcbnew/tools/array_tool.cpp

.. req:: Array reference renumbering
   :id: REQ_BRD_164
   :status: proposed
   :priority: must
   :area: BRD
   :subarea: Groups, arrays and layout reuse
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall renumber reference designators and pad numbers of array copies by a user-selected numbering scheme.

   KiCad 'Array.createArray' grid array (counts, spacing, stagger, numbering schemes, Duplicate vs Arrange selection, keep or assign unique designators). Altium 'Paste Array' (linear). Allegro 'Edit > Copy' with X/Y count and spacing.

   Surveyed as: SRV_BRD_097.

   Sources:

   - kicad:pcbnew/dialogs/dialog_create_array_base.cpp
   - kicad:pcbnew/tools/array_tool.cpp

.. req:: Circular array duplication
   :id: REQ_BRD_165
   :status: proposed
   :priority: should
   :area: BRD
   :subarea: Groups, arrays and layout reuse
   :kicad: yes
   :altium: yes
   :orcad: unknown
   :allegro: partial
   :ticad: unassessed

   ticad shall duplicate a selection around a centre point with a user-set angle step, count and start angle.

   KiCad circular array (centre, angle, count, rotate items). Altium Paste Array (circular). Allegro 'Place > Polar' / copy with rotation (partial).

   Surveyed as: SRV_BRD_098.

   Sources:

   - kicad:pcbnew/dialogs/dialog_create_array_base.cpp

.. req:: Circular array arrangement
   :id: REQ_BRD_166
   :status: proposed
   :priority: should
   :area: BRD
   :subarea: Groups, arrays and layout reuse
   :kicad: yes
   :altium: yes
   :orcad: unknown
   :allegro: partial
   :ticad: unassessed

   ticad shall arrange the items of a selection around a centre point with a user-set angle step, count and start angle, rotating the items when the user selects that option.

   KiCad circular array (centre, angle, count, rotate items). Altium Paste Array (circular). Allegro 'Place > Polar' / copy with rotation (partial).

   Surveyed as: SRV_BRD_098.

   Sources:

   - kicad:pcbnew/dialogs/dialog_create_array_base.cpp

.. req:: Multi-channel placement replication
   :id: REQ_BRD_167
   :status: proposed
   :priority: must
   :area: BRD
   :subarea: Groups, arrays and layout reuse
   :kicad: yes
   :altium: yes
   :orcad: unknown
   :allegro: yes
   :ticad: unassessed

   ticad shall copy the placement of a reference channel to each matching channel, matching components by schematic hierarchy and anchoring on a user-chosen component.

   KiCad 'Multichannel.repeatLayout' (reference rule area, anchor footprint, copy placement/routing/other items, group with targets, include locked items). Altium 'Copy Room Formats' with channel classes. Allegro/OrCAD X 'Place Replicate' (create/apply/update modules, mapping dialog).

   Surveyed as: SRV_BRD_099.

   Sources:

   - kicad:pcbnew/tools/multichannel_tool.cpp
   - kicad:pcbnew/dialogs/dialog_multichannel_repeat_layout_base.cpp
   - https://resources.altium.com/p/how-to-simplify-your-circuit-replication-with-multi-channel-design
   - https://community.cadence.com/cadence_blogs_8/b/pcb/posts/place-replicate-to-increase-ip-reuse-and-decrease-design-time

.. req:: Multi-channel routing replication
   :id: REQ_BRD_168
   :status: proposed
   :priority: must
   :area: BRD
   :subarea: Groups, arrays and layout reuse
   :kicad: yes
   :altium: yes
   :orcad: unknown
   :allegro: yes
   :ticad: unassessed

   ticad shall copy the tracks, vias and zones of a reference channel to each matching channel.

   KiCad 'Multichannel.repeatLayout' (reference rule area, anchor footprint, copy placement/routing/other items, group with targets, include locked items). Altium 'Copy Room Formats' with channel classes. Allegro/OrCAD X 'Place Replicate' (create/apply/update modules, mapping dialog).

   Surveyed as: SRV_BRD_099.

   Sources:

   - kicad:pcbnew/tools/multichannel_tool.cpp
   - kicad:pcbnew/dialogs/dialog_multichannel_repeat_layout_base.cpp
   - https://resources.altium.com/p/how-to-simplify-your-circuit-replication-with-multi-channel-design
   - https://community.cadence.com/cadence_blogs_8/b/pcb/posts/place-replicate-to-increase-ip-reuse-and-decrease-design-time

.. req:: Manual mapping for replication
   :id: REQ_BRD_169
   :status: proposed
   :priority: should
   :area: BRD
   :subarea: Groups, arrays and layout reuse
   :kicad: partial
   :altium: partial
   :orcad: unknown
   :allegro: yes
   :ticad: unassessed

   ticad shall present a mapping dialog for manual component correspondence when automatic matching between source and target circuits fails.

   Allegro Place Replicate Unmatched Component Interface ('plc_rep_show_matching_dialog'). Altium Confirm Channel Format Copy. KiCad reports per-target status/details only.

   Surveyed as: SRV_BRD_100.

   Sources:

   - https://community.cadence.com/cadence_technology_forums/pcb-design/f/allegro-x-pcb-editor/59084/place-replicate-apply-force-manual-mapping
   - kicad:pcbnew/dialogs/dialog_multichannel_repeat_layout.cpp

.. req:: Update replicated instances
   :id: REQ_BRD_170
   :status: proposed
   :priority: should
   :area: BRD
   :subarea: Groups, arrays and layout reuse
   :kicad: yes
   :altium: yes
   :orcad: unknown
   :allegro: yes
   :ticad: unassessed

   ticad shall update all instances of a replicated block after the source changes, preserving the nets of each instance.

   Allegro 'Place Replicate Update'. KiCad re-run Repeat Layout. Altium re-run Copy Room Formats.

   Surveyed as: SRV_BRD_101.

   Sources:

   - https://community.cadence.com/cadence_blogs_8/b/pcb/posts/place-replicate-to-increase-ip-reuse-and-decrease-design-time
   - kicad:pcbnew/tools/multichannel_tool.cpp

.. req:: Reusable layout blocks in a library
   :id: REQ_BRD_171
   :status: proposed
   :priority: must
   :area: BRD
   :subarea: Groups, arrays and layout reuse
   :kicad: yes
   :altium: yes
   :orcad: unknown
   :allegro: yes
   :ticad: unassessed

   ticad shall save a selection of components, tracks, zones and graphics as a design block in a library.

   KiCad design blocks ('PcbDesignBlockControl.saveSelectionAsDesignBlock', 'placeDesignBlock', 'placeLinkedDesignBlock', 'applyDesignBlockLayout', 'saveToLinkedDesignBlock'). Altium Reuse Blocks and Snippets (Design Reuse panel). Allegro module '.mdd' files ('Tools > Create Module', Place Replicate Apply across designs).

   Surveyed as: SRV_BRD_102.

   Sources:

   - kicad:pcbnew/tools/pcb_design_block_control.cpp
   - kicad:pcbnew/tools/pcb_actions.cpp
   - https://www.altium.com/documentation/altium-designer/snippets-panel
   - https://community.cadence.com/cadence_technology_forums/pcb-design/f/allegro-x-pcb-editor/64662/how-to-copy-a-part-of-design

.. req:: Place design block in a board
   :id: REQ_BRD_172
   :status: proposed
   :priority: must
   :area: BRD
   :subarea: Groups, arrays and layout reuse
   :kicad: yes
   :altium: yes
   :orcad: unknown
   :allegro: yes
   :ticad: unassessed

   ticad shall place a design block from a library into a board, mapping it to the existing netlist components.

   KiCad design blocks ('PcbDesignBlockControl.saveSelectionAsDesignBlock', 'placeDesignBlock', 'placeLinkedDesignBlock', 'applyDesignBlockLayout', 'saveToLinkedDesignBlock'). Altium Reuse Blocks and Snippets (Design Reuse panel). Allegro module '.mdd' files ('Tools > Create Module', Place Replicate Apply across designs).

   Surveyed as: SRV_BRD_102.

   Sources:

   - kicad:pcbnew/tools/pcb_design_block_control.cpp
   - kicad:pcbnew/tools/pcb_actions.cpp
   - https://www.altium.com/documentation/altium-designer/snippets-panel
   - https://community.cadence.com/cadence_technology_forums/pcb-design/f/allegro-x-pcb-editor/64662/how-to-copy-a-part-of-design

.. req:: Update design block from source
   :id: REQ_BRD_173
   :status: proposed
   :priority: should
   :area: BRD
   :subarea: Groups, arrays and layout reuse
   :kicad: yes
   :altium: yes
   :orcad: unknown
   :allegro: partial
   :ticad: unassessed

   ticad shall update a placed design block from its library source when the user requests it.

   KiCad linked design blocks ('placeLinkedDesignBlock', 'updateDesignBlockFromSelection', 'saveToLinkedDesignBlock'). Altium managed reuse blocks with revisions in Workspace. Allegro module refresh.

   Surveyed as: SRV_BRD_103.

   Sources:

   - kicad:pcbnew/tools/pcb_design_block_control.cpp
   - https://www.altium.com/documentation/altium-designer/snippets-panel

.. req:: Push design block edits to source
   :id: REQ_BRD_174
   :status: proposed
   :priority: should
   :area: BRD
   :subarea: Groups, arrays and layout reuse
   :kicad: yes
   :altium: yes
   :orcad: unknown
   :allegro: partial
   :ticad: unassessed

   ticad shall write edits made to a placed design block back to its library source.

   KiCad linked design blocks ('placeLinkedDesignBlock', 'updateDesignBlockFromSelection', 'saveToLinkedDesignBlock'). Altium managed reuse blocks with revisions in Workspace. Allegro module refresh.

   Surveyed as: SRV_BRD_103.

   Sources:

   - kicad:pcbnew/tools/pcb_design_block_control.cpp
   - https://www.altium.com/documentation/altium-designer/snippets-panel

.. req:: Append layout from another board
   :id: REQ_BRD_175
   :status: proposed
   :priority: should
   :area: BRD
   :subarea: Groups, arrays and layout reuse
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall append the layout of another board file to the current board, remapping nets.

   KiCad 'EditorControl.appendBoard' and clipboard paste between boards. Altium snippets/paste. Allegro 'File > Import > Sub-Drawing' ('clp' files).

   Surveyed as: SRV_BRD_104.

   Sources:

   - kicad:pcbnew/tools/pcb_actions.cpp
   - https://resources.pcb.cadence.com/blog/whats-new-in-allegro-x

.. req:: Paste layout between boards
   :id: REQ_BRD_176
   :status: proposed
   :priority: should
   :area: BRD
   :subarea: Groups, arrays and layout reuse
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall paste items copied from another board into the current board, remapping nets.

   KiCad 'EditorControl.appendBoard' and clipboard paste between boards. Altium snippets/paste. Allegro 'File > Import > Sub-Drawing' ('clp' files).

   Surveyed as: SRV_BRD_104.

   Sources:

   - kicad:pcbnew/tools/pcb_actions.cpp
   - https://resources.pcb.cadence.com/blog/whats-new-in-allegro-x

.. req:: Copy placement pattern to a matching set
   :id: REQ_BRD_177
   :status: proposed
   :priority: could
   :area: BRD
   :subarea: Groups, arrays and layout reuse
   :kicad: partial
   :altium: partial
   :orcad: unknown
   :allegro: yes
   :ticad: unassessed

   ticad shall apply the relative placement of one set of components to another selected set with matching footprints, without hierarchy information.

   KiCad 'Repeat Layout' works on rule areas/groups; Allegro Place Replicate works on arbitrary selections. Altium requires channels/rooms.

   Surveyed as: SRV_BRD_105.

   Sources:

   - https://community.cadence.com/cadence_blogs_8/b/pcb/posts/place-replicate-to-increase-ip-reuse-and-decrease-design-time
   - kicad:pcbnew/tools/multichannel_tool.cpp

Footprint updates, changes and swapping
---------------------------------------

.. req:: Update footprints from library
   :id: REQ_BRD_178
   :status: proposed
   :priority: must
   :area: BRD
   :subarea: Footprint updates, changes and swapping
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall update placed footprints from the library, preserving position, side and nets.

   KiCad 'GlobalEdit.updateFootprint(s)' with options to reset text layers/sizes/positions/content, fabrication attributes, clearance overrides, 3D models, remove extra text. Altium 'Tools » Update From PCB Libraries'. Allegro 'Place > Update Symbols'.

   Surveyed as: SRV_BRD_106.

   Sources:

   - kicad:pcbnew/dialogs/dialog_exchange_footprints_base.cpp

.. req:: Footprint update scope
   :id: REQ_BRD_179
   :status: proposed
   :priority: must
   :area: BRD
   :subarea: Footprint updates, changes and swapping
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall let the user choose the footprints to update by all, selection, reference, value or library ID.

   KiCad 'GlobalEdit.updateFootprint(s)' with options to reset text layers/sizes/positions/content, fabrication attributes, clearance overrides, 3D models, remove extra text. Altium 'Tools » Update From PCB Libraries'. Allegro 'Place > Update Symbols'.

   Surveyed as: SRV_BRD_106.

   Sources:

   - kicad:pcbnew/dialogs/dialog_exchange_footprints_base.cpp

.. req:: Keep local overrides on update
   :id: REQ_BRD_180
   :status: proposed
   :priority: must
   :area: BRD
   :subarea: Footprint updates, changes and swapping
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall keep local overrides of a footprint during an update when the user selects that option.

   KiCad 'GlobalEdit.updateFootprint(s)' with options to reset text layers/sizes/positions/content, fabrication attributes, clearance overrides, 3D models, remove extra text. Altium 'Tools » Update From PCB Libraries'. Allegro 'Place > Update Symbols'.

   Surveyed as: SRV_BRD_106.

   Sources:

   - kicad:pcbnew/dialogs/dialog_exchange_footprints_base.cpp

.. req:: Change footprint
   :id: REQ_BRD_181
   :status: proposed
   :priority: must
   :area: BRD
   :subarea: Footprint updates, changes and swapping
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall replace the footprint of a selected component with a different library footprint while keeping its reference designator, nets and placement.

   KiCad 'GlobalEdit.changeFootprint(s)'. Altium component Footprint property / ECO. Allegro via schematic/netlist or 'Edit > Change Symbol' (via Capture ECO).

   Surveyed as: SRV_BRD_107.

   Sources:

   - kicad:pcbnew/dialogs/dialog_exchange_footprints.cpp

.. req:: Footprint change back-annotation
   :id: REQ_BRD_182
   :status: proposed
   :priority: must
   :area: BRD
   :subarea: Footprint updates, changes and swapping
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall back-annotate a footprint change to the schematic.

   KiCad 'GlobalEdit.changeFootprint(s)'. Altium component Footprint property / ECO. Allegro via schematic/netlist or 'Edit > Change Symbol' (via Capture ECO).

   Surveyed as: SRV_BRD_107.

   Sources:

   - kicad:pcbnew/dialogs/dialog_exchange_footprints.cpp

.. req:: Footprint difference from library
   :id: REQ_BRD_183
   :status: proposed
   :priority: should
   :area: BRD
   :subarea: Footprint updates, changes and swapping
   :kicad: yes
   :altium: partial
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall report each placed footprint that differs from its library source and show the differences.

   KiCad 'InspectionTool.DiffFootprint' and DRC "footprint does not match library". Altium Component Links / library update check. Allegro 'Tools > Database Check'.

   Surveyed as: SRV_BRD_108, SRV_BRD_127, SRV_RUL_090.

   Sources:

   - kicad:pcbnew/tools/board_inspection_tool.cpp
   - kicad:pcbnew/dialogs/dialog_footprint_checker.cpp
   - kicad:pcbnew/drc/drc_test_provider_library_parity.cpp

.. req:: Edit footprint in place
   :id: REQ_BRD_184
   :status: proposed
   :priority: should
   :area: BRD
   :subarea: Footprint updates, changes and swapping
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall open a placed footprint for editing and save it back to the board only.

   KiCad 'ModuleEditor.loadFootprintFromBoard'/'saveFootprintToBoard'. Altium 'Edit Footprint' in place. Allegro 'Edit Symbol' (in-design symbol edit).

   Surveyed as: SRV_BRD_109.

   Sources:

   - kicad:pcbnew/tools/pcb_actions.cpp

.. req:: Save edited footprint to library
   :id: REQ_BRD_185
   :status: proposed
   :priority: should
   :area: BRD
   :subarea: Footprint updates, changes and swapping
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall save a footprint edited in place to the library.

   KiCad 'ModuleEditor.loadFootprintFromBoard'/'saveFootprintToBoard'. Altium 'Edit Footprint' in place. Allegro 'Edit Symbol' (in-design symbol edit).

   Surveyed as: SRV_BRD_109.

   Sources:

   - kicad:pcbnew/tools/pcb_actions.cpp

.. req:: Automatic pin and gate swap optimisation
   :id: REQ_BRD_190
   :status: proposed
   :priority: could
   :area: BRD
   :subarea: Footprint updates, changes and swapping
   :kicad: no
   :altium: yes
   :orcad: unknown
   :allegro: yes
   :ticad: unassessed

   ticad shall swap equivalent pins and gates automatically to minimise ratsnest length.

   Altium Automatic Pin/Part Swap (FPGA/pin swapping optimiser). Allegro 'Place > Autoswap'. KiCad: manual only.

   Surveyed as: SRV_BRD_112.

   Sources:

   - https://www.altium.com/documentation/altium-designer/pcb/placing-components

.. req:: 3D model path remapping
   :id: REQ_BRD_192
   :status: proposed
   :priority: must
   :area: BRD
   :subarea: Footprint updates, changes and swapping
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall remap the 3D model paths of footprints in bulk.

   KiCad footprint 3D models, 'GlobalEdit.migrate3DModels', 'collect3DModels'. Altium 3D bodies/STEP. Allegro 3DX Model Mapper (24.1).

   Surveyed as: SRV_BRD_114.

   Sources:

   - kicad:pcbnew/tools/pcb_actions.cpp
   - https://community.cadence.com/cadence_blogs_8/b/pcb/posts/cadence-orcad-x-and-allegro-x-24-1-is-now-available

Variants and assembly options
-----------------------------

.. req:: Assembly variants
   :id: REQ_BRD_193
   :status: proposed
   :priority: must
   :area: BRD
   :subarea: Variants and assembly options
   :kicad: yes
   :altium: yes
   :orcad: partial
   :allegro: partial
   :ticad: unassessed

   ticad shall let the user define named assembly variants that set the fitted or not-fitted state of each component.

   KiCad 10 'FOOTPRINT_VARIANT' (per-variant DNP, exclusions, field overrides, synced from schematic). Altium Variant Manager (Fitted/Not Fitted/Alternate). Allegro/OrCAD X variants from Capture CIS with variant assembly outputs.

   Surveyed as: SRV_BRD_115, SRV_OUT_049.

   Sources:

   - kicad:pcbnew/footprint.h
   - https://www.altium.com/documentation/altium-designer/design-variants
   - kicad:common/jobs/job_export_pcb_plot.h
   - kicad:common/jobs/job_export_pcb_pos.h
   - https://community.cadence.com/cadence_technology_forums/pcb-design/f/allegro-x-pcb-editor/54126/allegro-assembly-drawing-and-pick-n-place-exportation-for-variant-excluding-not-fitted-parts

.. req:: Variant field overrides
   :id: REQ_BRD_194
   :status: proposed
   :priority: should
   :area: BRD
   :subarea: Variants and assembly options
   :kicad: yes
   :altium: yes
   :orcad: partial
   :allegro: partial
   :ticad: unassessed

   ticad shall let the user override component field values per assembly variant.

   KiCad 10 'FOOTPRINT_VARIANT' (per-variant DNP, exclusions, field overrides, synced from schematic). Altium Variant Manager (Fitted/Not Fitted/Alternate). Allegro/OrCAD X variants from Capture CIS with variant assembly outputs.

   Surveyed as: SRV_BRD_115.

   Sources:

   - kicad:pcbnew/footprint.h
   - https://www.altium.com/documentation/altium-designer/design-variants

.. req:: Active variant selection
   :id: REQ_BRD_195
   :status: proposed
   :priority: should
   :area: BRD
   :subarea: Variants and assembly options
   :kicad: yes
   :altium: yes
   :orcad: partial
   :allegro: partial
   :ticad: unassessed

   ticad shall let the user select the active assembly variant.

   KiCad 10 'FOOTPRINT_VARIANT' (per-variant DNP, exclusions, field overrides, synced from schematic). Altium Variant Manager (Fitted/Not Fitted/Alternate). Allegro/OrCAD X variants from Capture CIS with variant assembly outputs.

   Surveyed as: SRV_BRD_115.

   Sources:

   - kicad:pcbnew/footprint.h
   - https://www.altium.com/documentation/altium-designer/design-variants

.. req:: Not-fitted display on canvas
   :id: REQ_BRD_196
   :status: proposed
   :priority: should
   :area: BRD
   :subarea: Variants and assembly options
   :kicad: yes
   :altium: yes
   :orcad: unknown
   :allegro: unknown
   :ticad: unassessed

   ticad shall visually distinguish the not-fitted components of the active variant on the canvas.

   KiCad DNP attribute ('FP_DNP') with dimmed/crossed display and 3D hide option. Altium Not Fitted components shown greyed with cross. Allegro variant display unknown.

   Surveyed as: SRV_BRD_116.

   Sources:

   - kicad:pcbnew/footprint.h

.. req:: Not-fitted display in 3D
   :id: REQ_BRD_197
   :status: proposed
   :priority: should
   :area: BRD
   :subarea: Variants and assembly options
   :kicad: yes
   :altium: yes
   :orcad: unknown
   :allegro: unknown
   :ticad: unassessed

   ticad shall visually distinguish the not-fitted components of the active variant in the 3D view.

   KiCad DNP attribute ('FP_DNP') with dimmed/crossed display and 3D hide option. Altium Not Fitted components shown greyed with cross. Allegro variant display unknown.

   Surveyed as: SRV_BRD_116.

   Sources:

   - kicad:pcbnew/footprint.h

.. req:: Exclude from BOM
   :id: REQ_BRD_198
   :status: proposed
   :priority: must
   :area: BRD
   :subarea: Variants and assembly options
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall let the user flag a component as excluded from the bill of materials independently of its fitted state.

   KiCad 'toggleExcludeFromBOM', 'toggleExcludeFromPosFiles', attributes FP_EXCLUDE_FROM_BOM/POS. Altium component Kind (Standard no BOM, Mechanical, Graphical). Allegro NO_BOM property.

   Surveyed as: SRV_BRD_117.

   Sources:

   - kicad:pcbnew/footprint.h
   - kicad:pcbnew/tools/pcb_actions.cpp

.. req:: Exclude from placement output
   :id: REQ_BRD_199
   :status: proposed
   :priority: must
   :area: BRD
   :subarea: Variants and assembly options
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall let the user flag a component as excluded from the pick-and-place output independently of its fitted state.

   KiCad 'toggleExcludeFromBOM', 'toggleExcludeFromPosFiles', attributes FP_EXCLUDE_FROM_BOM/POS. Altium component Kind (Standard no BOM, Mechanical, Graphical). Allegro NO_BOM property.

   Surveyed as: SRV_BRD_117.

   Sources:

   - kicad:pcbnew/footprint.h
   - kicad:pcbnew/tools/pcb_actions.cpp

.. req:: Alternate components per variant
   :id: REQ_BRD_200
   :status: proposed
   :priority: could
   :area: BRD
   :subarea: Variants and assembly options
   :kicad: partial
   :altium: partial
   :orcad: unknown
   :allegro: unknown
   :ticad: unassessed

   ticad shall allow alternative components to occupy the same location in different variants without reporting DRC conflicts between them.

   Altium alternate parts in variants; KiCad/Allegro: overlapping alternates require DRC exclusions or rules.

   Surveyed as: SRV_BRD_118.

   Sources:

   - kicad:pcbnew/footprint.h

.. req:: Board-only components
   :id: REQ_BRD_201
   :status: proposed
   :priority: must
   :area: BRD
   :subarea: Variants and assembly options
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall preserve components that exist only on the board, such as mechanical parts, fiducials and logos, when the user updates the board from the netlist.

   KiCad 'FP_BOARD_ONLY' attribute. Altium Mechanical/Graphical component kinds. Allegro mechanical symbols.

   Surveyed as: SRV_BRD_119.

   Sources:

   - kicad:pcbnew/footprint.h

Placement checking
------------------

.. req:: Live courtyard collision during move
   :id: REQ_BRD_202
   :status: proposed
   :priority: must
   :area: BRD
   :subarea: Placement checking
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall highlight overlaps between component courtyards in real time while the user moves a component.

   KiCad 'DRC_INTERACTIVE_COURTYARD_CLEARANCE' ('m_ShowCourtyardCollisions'). Altium online DRC Component Clearance during placement. Allegro online DRC for place-bound overlap and DFA circles while dragging.

   Surveyed as: SRV_BRD_120.

   Sources:

   - kicad:pcbnew/tools/edit_tool_move_fct.cpp
   - kicad:pcbnew/drc/drc_interactive_courtyard_clearance.cpp
   - https://www.altium.com/documentation/altium-designer/pcb-placement-rule-component-clearance
   - https://community.cadence.com/cadence_technology_forums/pcb-design/f/allegro-x-pcb-editor/37828/package-to-package-spacing

.. req:: Component clearance rule
   :id: REQ_BRD_203
   :status: proposed
   :priority: must
   :area: BRD
   :subarea: Placement checking
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall check a user-defined minimum clearance between component courtyards, scoped by component class, board side or rule area.

   KiCad 'courtyard_clearance' constraint and DRC for missing/malformed courtyards. Altium Component Clearance rule (horizontal/vertical, 3D body or courtyard fallback). Allegro place-bound DRC.

   Surveyed as: SRV_BRD_121.

   Sources:

   - kicad:pcbnew/drc/drc_rule_parser.cpp
   - https://www.altium.com/documentation/altium-designer/pcb-placement-rule-component-clearance

.. req:: Courtyard validity check
   :id: REQ_BRD_204
   :status: proposed
   :priority: must
   :area: BRD
   :subarea: Placement checking
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall report footprints with a missing or malformed courtyard.

   KiCad 'courtyard_clearance' constraint and DRC for missing/malformed courtyards. Altium Component Clearance rule (horizontal/vertical, 3D body or courtyard fallback). Allegro place-bound DRC.

   Surveyed as: SRV_BRD_121, SRV_BRD_127.

   Sources:

   - kicad:pcbnew/drc/drc_rule_parser.cpp
   - https://www.altium.com/documentation/altium-designer/pcb-placement-rule-component-clearance
   - kicad:pcbnew/dialogs/dialog_footprint_checker.cpp

.. req:: Component 3D collision check
   :id: REQ_BRD_205
   :status: proposed
   :priority: should
   :area: BRD
   :subarea: Placement checking
   :kicad: partial
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall report overlaps between the 3D models of components together with their vertical clearance.

   Altium Component Clearance rule using 3D bodies (vertical clearance), 3D mode collision display, enclosure via MCAD. Allegro X 3DX Canvas 3D DRC (internal design; mechanical models limited). KiCad: none.

   Surveyed as: SRV_BRD_123, SRV_LIB_096.

   Sources:

   - https://www.altium.com/documentation/altium-designer/pcb-placement-rule-component-clearance
   - https://community.cadence.com/cadence_technology_forums/pcb-design/f/allegro-x-pcb-editor/66142/add-collision-detection-and-ability-to-xy-snap-to-faces-to-3dx
   - https://ema-eda.com/how-to-page/how-to-use-3d-functionality-in-orcad-x
   - kicad:pcbnew/drc/drc_test_provider_courtyard_clearance.cpp

.. req:: Mechanical body collision check
   :id: REQ_BRD_206
   :status: proposed
   :priority: should
   :area: BRD
   :subarea: Placement checking
   :kicad: no
   :altium: yes
   :orcad: yes
   :allegro: partial
   :ticad: unassessed

   ticad shall report overlaps between component 3D models and imported mechanical bodies together with their vertical clearance.

   Altium Component Clearance rule using 3D bodies (vertical clearance), 3D mode collision display, enclosure via MCAD. Allegro X 3DX Canvas 3D DRC (internal design; mechanical models limited). KiCad: none.

   Surveyed as: SRV_BRD_123, SRV_LIB_098.

   Sources:

   - https://www.altium.com/documentation/altium-designer/pcb-placement-rule-component-clearance
   - https://community.cadence.com/cadence_technology_forums/pcb-design/f/allegro-x-pcb-editor/66142/add-collision-detection-and-ability-to-xy-snap-to-faces-to-3dx
   - https://www.altium.com/documentation/altium-designer/design-tools-interfacing/mechanical-data-import-export
   - https://ema-eda.com/how-to-page/how-to-use-3d-functionality-in-orcad-x

.. req:: Component outside board check
   :id: REQ_BRD_207
   :status: proposed
   :priority: must
   :area: BRD
   :subarea: Placement checking
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall flag components placed outside the board outline.

   KiCad DRC courtyard vs edge / footprint keepout. Altium Room Definition and Board Outline Clearance. Allegro package keepin/keepout DRC.

   Surveyed as: SRV_BRD_124.

   Sources:

   - kicad:pcbnew/dialogs/panel_rule_area_properties_keepout_base.cpp

.. req:: Component over cut-out check
   :id: REQ_BRD_208
   :status: proposed
   :priority: must
   :area: BRD
   :subarea: Placement checking
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall flag components that overlap a cut-out.

   KiCad DRC courtyard vs edge / footprint keepout. Altium Room Definition and Board Outline Clearance. Allegro package keepin/keepout DRC.

   Surveyed as: SRV_BRD_124.

   Sources:

   - kicad:pcbnew/dialogs/panel_rule_area_properties_keepout_base.cpp

.. req:: Component in keep-out check
   :id: REQ_BRD_209
   :status: proposed
   :priority: must
   :area: BRD
   :subarea: Placement checking
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall flag components that violate a placement rule area.

   KiCad DRC courtyard vs edge / footprint keepout. Altium Room Definition and Board Outline Clearance. Allegro package keepin/keepout DRC.

   Surveyed as: SRV_BRD_124.

   Sources:

   - kicad:pcbnew/dialogs/panel_rule_area_properties_keepout_base.cpp

.. req:: Unplaced components report
   :id: REQ_BRD_210
   :status: proposed
   :priority: should
   :area: BRD
   :subarea: Placement checking
   :kicad: partial
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall list the components that are not yet placed on the board.

   KiCad off-board footprints shown via selection; Altium Components outside board; Allegro 'Place > Manually' unplaced list and Unplaced report.

   Surveyed as: SRV_BRD_126.

   Sources:

   - https://www.ema-eda.com/how-to-page/how-to-quick-place-components-on-the-pcb-with-orcad-x/

.. req:: Placement from unplaced list
   :id: REQ_BRD_211
   :status: proposed
   :priority: should
   :area: BRD
   :subarea: Placement checking
   :kicad: partial
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall let the user select and place components directly from the unplaced components list.

   KiCad off-board footprints shown via selection; Altium Components outside board; Allegro 'Place > Manually' unplaced list and Unplaced report.

   Surveyed as: SRV_BRD_126.

   Sources:

   - https://www.ema-eda.com/how-to-page/how-to-quick-place-components-on-the-pcb-with-orcad-x/

.. req:: Footprint net check
   :id: REQ_BRD_212
   :status: proposed
   :priority: should
   :area: BRD
   :subarea: Placement checking
   :kicad: yes
   :altium: partial
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall report each pad without a net and each pad with an unexpected net on placed footprints.

   KiCad DRC parity and library checks, footprint checker. Altium Component Links check. Allegro DBDoctor.

   Surveyed as: SRV_BRD_127.

   Sources:

   - kicad:pcbnew/dialogs/dialog_footprint_checker.cpp

Mechanical items
----------------

.. req:: Mounting holes
   :id: REQ_BRD_213
   :status: proposed
   :priority: must
   :area: BRD
   :subarea: Mechanical items
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall place mounting holes, plated or non-plated, with optional pad ring, rule area and net.

   KiCad mounting hole footprints (board-only, NPTH pads). Altium free pads/mechanical components. Allegro mechanical symbols / 'Place > Manually > Mechanical Symbols'.

   Surveyed as: SRV_BRD_128.

   Sources:

   - kicad:pcbnew/footprint.h
   - kicad:pcbnew/padstack.h

.. req:: Fiducials
   :id: REQ_BRD_214
   :status: proposed
   :priority: must
   :area: BRD
   :subarea: Mechanical items
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall place global and local fiducials, each with a solder mask opening and a rule area.

   KiCad pad property 'FIDUCIAL_GLBL' / 'FIDUCIAL_LOCAL'. Altium fiducial components (Mechanical kind). Allegro fiducial symbols, FIDUCIAL property in placement output.

   Surveyed as: SRV_BRD_129.

   Sources:

   - kicad:pcbnew/padstack.h

.. req:: Fiducial flagging for assembly
   :id: REQ_BRD_215
   :status: proposed
   :priority: must
   :area: BRD
   :subarea: Mechanical items
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall flag fiducials in assembly outputs.

   KiCad pad property 'FIDUCIAL_GLBL' / 'FIDUCIAL_LOCAL'. Altium fiducial components (Mechanical kind). Allegro fiducial symbols, FIDUCIAL property in placement output.

   Surveyed as: SRV_BRD_129.

   Sources:

   - kicad:pcbnew/padstack.h

.. req:: Tooling holes
   :id: REQ_BRD_216
   :status: proposed
   :priority: must
   :area: BRD
   :subarea: Mechanical items
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall place non-plated tooling holes with defined diameters and positions and include them in drill and panel outputs.

   KiCad NPTH pads/footprints. Altium free holes. Allegro mechanical symbols and 'Manufacture > NC'.

   Surveyed as: SRV_BRD_130.

   Sources:

   - kicad:pcbnew/padstack.h

.. req:: Test point placement
   :id: REQ_BRD_217
   :status: proposed
   :priority: should
   :area: BRD
   :subarea: Mechanical items
   :kicad: partial
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall place test points on nets as a pad or a via.

   KiCad pad property 'TESTPOINT' and IPC-D-356 export. Altium Testpoint styles/usage rules and Testpoint Manager. Allegro 'Manufacture > Testprep' (auto testpoint generation).

   Surveyed as: SRV_BRD_131.

   Sources:

   - kicad:pcbnew/padstack.h
   - kicad:pcbnew/tools/pcb_actions.cpp

.. req:: Test point flagging
   :id: REQ_BRD_218
   :status: proposed
   :priority: should
   :area: BRD
   :subarea: Mechanical items
   :kicad: partial
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall let the user flag a pad as a test point.

   KiCad pad property 'TESTPOINT' and IPC-D-356 export. Altium Testpoint styles/usage rules and Testpoint Manager. Allegro 'Manufacture > Testprep' (auto testpoint generation).

   Surveyed as: SRV_BRD_131.

   Sources:

   - kicad:pcbnew/padstack.h
   - kicad:pcbnew/tools/pcb_actions.cpp

.. req:: Test coverage and probe spacing report
   :id: REQ_BRD_219
   :status: proposed
   :priority: should
   :area: BRD
   :subarea: Mechanical items
   :kicad: partial
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall report test point coverage and probe spacing.

   KiCad pad property 'TESTPOINT' and IPC-D-356 export. Altium Testpoint styles/usage rules and Testpoint Manager. Allegro 'Manufacture > Testprep' (auto testpoint generation).

   Surveyed as: SRV_BRD_131.

   Sources:

   - kicad:pcbnew/padstack.h
   - kicad:pcbnew/tools/pcb_actions.cpp

.. req:: Automatic test point generation
   :id: REQ_BRD_220
   :status: proposed
   :priority: could
   :area: BRD
   :subarea: Mechanical items
   :kicad: no
   :altium: yes
   :orcad: unknown
   :allegro: yes
   :ticad: unassessed

   ticad shall assign or add a test point to each net automatically under user-set probe size, spacing and side constraints.

   Allegro Testprep Automatic. Altium Testpoint Manager (auto assign). KiCad: none.

   Surveyed as: SRV_BRD_132.

   Sources:

   - https://www.altium.com/documentation/altium-designer/pcb-testpoint-manager

.. req:: Radial and diameter dimensions
   :id: REQ_BRD_223
   :status: proposed
   :priority: should
   :area: BRD
   :subarea: Mechanical items
   :kicad: partial
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall place radius and diameter dimensions.

   KiCad 'radialDimension', 'centerDimension', 'leader'. Altium Radial, Diameter, Angular, Leader, Center dimensions. Allegro angular, radial, leader dimensions.

   Surveyed as: SRV_BRD_134.

   Sources:

   - kicad:pcbnew/tools/pcb_actions.cpp

.. req:: Leader callouts
   :id: REQ_BRD_226
   :status: proposed
   :priority: should
   :area: BRD
   :subarea: Mechanical items
   :kicad: partial
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall place leader dimensions with callout text.

   KiCad 'radialDimension', 'centerDimension', 'leader'. Altium Radial, Diameter, Angular, Leader, Center dimensions. Allegro angular, radial, leader dimensions.

   Surveyed as: SRV_BRD_134.

   Sources:

   - kicad:pcbnew/tools/pcb_actions.cpp

.. req:: Object-to-object measurement
   :id: REQ_BRD_229
   :status: proposed
   :priority: must
   :area: BRD
   :subarea: Mechanical items
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall measure the distance between two objects edge-to-edge and centre-to-centre.

   KiCad measure tool. Altium 'Reports » Measure Distance / Measure Primitives'. Allegro 'Display > Measure'.

   Surveyed as: SRV_BRD_136.

   Sources:

   - kicad:pcbnew/tools/pcb_viewer_tools.cpp

.. req:: Fabrication notes and drawings
   :id: REQ_BRD_230
   :status: proposed
   :priority: should
   :area: BRD
   :subarea: Mechanical items
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall place text, text boxes, tables and graphics on mechanical and documentation layers.

   KiCad 'text', 'textbox', 'drawTable'. Altium strings, text frames. Allegro text and drafting on Manufacturing subclasses.

   Surveyed as: SRV_BRD_137.

   Sources:

   - kicad:pcbnew/tools/pcb_actions.cpp

.. req:: Reference points
   :id: REQ_BRD_231
   :status: proposed
   :priority: could
   :area: BRD
   :subarea: Mechanical items
   :kicad: yes
   :altium: partial
   :orcad: unknown
   :allegro: yes
   :ticad: unassessed

   ticad shall place named reference points usable for snapping, dimensioning and as placement anchors.

   KiCad 'InteractiveDrawing.placePoint' (PCB point objects). Allegro datum points. Altium snap points / origin markers.

   Surveyed as: SRV_BRD_138.

   Sources:

   - kicad:pcbnew/tools/pcb_actions.cpp

.. req:: Barcodes
   :id: REQ_BRD_232
   :status: proposed
   :priority: could
   :area: BRD
   :subarea: Mechanical items
   :kicad: yes
   :altium: yes
   :orcad: unknown
   :allegro: partial
   :ticad: unassessed

   ticad shall place barcodes and QR codes on silkscreen or copper layers.

   KiCad 'InteractiveDrawing.barcode', import graphics. Altium Barcode in text objects, logo import. Allegro logo import ('File > Import > Logo').

   Surveyed as: SRV_BRD_139.

   Sources:

   - kicad:pcbnew/tools/pcb_actions.cpp

.. req:: Logo import
   :id: REQ_BRD_233
   :status: proposed
   :priority: could
   :area: BRD
   :subarea: Mechanical items
   :kicad: yes
   :altium: yes
   :orcad: unknown
   :allegro: partial
   :ticad: unassessed

   ticad shall place imported logos on silkscreen or copper layers.

   KiCad 'InteractiveDrawing.barcode', import graphics. Altium Barcode in text objects, logo import. Allegro logo import ('File > Import > Logo').

   Surveyed as: SRV_BRD_139.

   Sources:

   - kicad:pcbnew/tools/pcb_actions.cpp

