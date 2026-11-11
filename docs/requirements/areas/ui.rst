Core UI and navigation
======================

.. needtable::
   :filter: area == 'UI'
   :columns: id, title, priority, kicad, altium, orcad, allegro
   :style: table
   :sort: id

Canvas rendering and display
----------------------------

.. req:: GPU-accelerated canvas rendering
   :id: REQ_UI_001
   :status: proposed
   :priority: must
   :area: UI
   :subarea: Canvas rendering and display
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall render the board canvas with GPU acceleration.

   KiCad offers "Accelerated Graphics" (OpenGL). Altium uses DirectX, and its 3D mode needs DirectX 9 with Shader Model 3. Allegro X and OrCAD X advertise a new graphics engine with faster 3D rendering (vendor claim: up to 40x) and faster loading.

   Surveyed as: SRV_UI_001.

   Sources:

   - kicad:common/widgets/gal_options_panel_base.cpp
   - https://www.altium.com/documentation/altium-designer/pcb/your-view-of-the-board
   - https://www.goengineer.com/en-us/orcad-x-presto-pcb-editor

.. req:: Software rendering fallback
   :id: REQ_UI_002
   :status: proposed
   :priority: must
   :area: UI
   :subarea: Canvas rendering and display
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall render the board canvas with a software renderer when GPU acceleration is unavailable.

   KiCad offers "Fallback Graphics" (Cairo), selectable at run time.

   Surveyed as: SRV_UI_001.

   Sources:

   - kicad:common/widgets/gal_options_panel_base.cpp
   - https://www.altium.com/documentation/altium-designer/pcb/your-view-of-the-board
   - https://www.goengineer.com/en-us/orcad-x-presto-pcb-editor

.. req:: Antialiasing quality setting
   :id: REQ_UI_003
   :status: proposed
   :priority: should
   :area: UI
   :subarea: Canvas rendering and display
   :kicad: yes
   :altium: yes
   :orcad: unknown
   :allegro: unknown
   :ticad: unassessed

   ticad shall let the user select the canvas antialiasing level, including off.

   KiCad offers "No Antialiasing", "Fast Antialiasing" and "High Quality Antialiasing". Altium sets display quality under PCB Editor - Display preferences.

   Surveyed as: SRV_UI_002.

   Sources:

   - kicad:common/widgets/gal_options_panel_base.cpp
   - https://altium.com/documentation/altium-designer/pcb-editor-display-preferences

.. req:: High-DPI rendering
   :id: REQ_UI_004
   :status: proposed
   :priority: must
   :area: UI
   :subarea: Canvas rendering and display
   :kicad: yes
   :altium: yes
   :orcad: unknown
   :allegro: unknown
   :ticad: unassessed

   ticad shall render the canvas and icons at the native pixel resolution of high-DPI displays.

   Origin requirement: render correctly on high-DPI displays.

   Surveyed as: SRV_UI_003.

   Sources:

   - kicad:common/dialogs/panel_common_settings_base.cpp

.. req:: Canvas and icon scale override
   :id: REQ_UI_005
   :status: proposed
   :priority: must
   :area: UI
   :subarea: Canvas rendering and display
   :kicad: yes
   :altium: yes
   :orcad: unknown
   :allegro: unknown
   :ticad: unassessed

   ticad shall let the user override the canvas scale and the toolbar icon scale.

   KiCad has "Canvas scale", "Apply icon scaling to fonts" and toolbar icon size settings.

   Surveyed as: SRV_UI_003.

   Sources:

   - kicad:common/dialogs/panel_common_settings_base.cpp

.. req:: Filled and outline item display
   :id: REQ_UI_006
   :status: proposed
   :priority: must
   :area: UI
   :subarea: Canvas rendering and display
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall let the user switch each of track, pad, via, zone, graphic and text display independently between filled and outline modes.

   KiCad has the actions 'trackDisplayMode', 'padDisplayMode', 'viaDisplayMode', 'graphicOutlines', 'textOutlines' and the zone display modes (enable, outlines, tesselation). Altium has a "Draft" checkbox per object type in View Configuration > View Options. Allegro has filled or unfilled pad and shape display options.

   Surveyed as: SRV_UI_004.

   Sources:

   - kicad:pcbnew/tools/pcb_actions.cpp
   - https://www.altium.com/documentation/altium-designer/pcb/your-view-of-the-board

.. req:: Layer and object class opacity
   :id: REQ_UI_007
   :status: proposed
   :priority: should
   :area: UI
   :subarea: Canvas rendering and display
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall let the user set the opacity of each layer and of each object class.

   KiCad has per-layer opacity in the Appearance panel, per-type opacity for tracks, vias, pads, zones, images and filled shapes, and the actions 'layerAlphaInc' and 'layerAlphaDec'. Altium has a Transparency value per object type and the Object Visibility dialog. Allegro has global and shape transparency in the Color dialog.

   Surveyed as: SRV_UI_005.

   Sources:

   - kicad:pcbnew/widgets/appearance_controls.cpp
   - https://www.altium.com/documentation/altium-designer/pcb/object-layer-transparency
   - https://community.cadence.com/cadence_blogs_8/b/pcb/posts/easier-design-work-through-colors-patterns-and-visibility

.. req:: Active layer emphasis mode
   :id: REQ_UI_008
   :status: proposed
   :priority: must
   :area: UI
   :subarea: Canvas rendering and display
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall provide a display mode that dims or hides every layer except the active layer.

   KiCad has 'highContrastMode' with a configurable dimming factor. Altium offers "Hide Other Layers", "Gray Scale Other Layers" and "Monochrome Other Layers", and Ctrl+click on an eye icon keeps a layer visible in single-layer mode. Allegro has "Shadow mode", which dims inactive layers.

   Surveyed as: SRV_UI_006.

   Sources:

   - kicad:common/tool/actions.cpp
   - kicad:common/widgets/gal_options_panel_base.cpp
   - https://www.altium.com/documentation/altium-designer/pcb/your-view-of-the-board
   - https://community.cadence.com/cadence_blogs_8/b/pcb/posts/easier-design-work-through-colors-patterns-and-visibility

.. req:: Layer emphasis mode hotkey
   :id: REQ_UI_009
   :status: proposed
   :priority: must
   :area: UI
   :subarea: Canvas rendering and display
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall cycle the layer emphasis mode between normal, dim and hide when the user presses a hotkey.

   KiCad has 'highContrastModeCycle'. Altium cycles its modes with Shift+S.

   Surveyed as: SRV_UI_006.

   Sources:

   - kicad:common/tool/actions.cpp
   - https://www.altium.com/documentation/altium-designer/pcb/your-view-of-the-board

.. req:: Board flip view
   :id: REQ_UI_010
   :status: proposed
   :priority: must
   :area: UI
   :subarea: Canvas rendering and display
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall display the board mirrored as seen from the bottom side when the user flips the view.

   KiCad has 'pcbnew.Control.flipBoard'. Altium has View > Flip Board (Ctrl+F), which reverses the X direction. Allegro has View > Flip Design.

   Surveyed as: SRV_UI_007, SRV_BRD_071.

   Sources:

   - kicad:pcbnew/tools/pcb_actions.cpp
   - https://www.altium.com/documentation/altium-designer/pcb/your-view-of-the-board

.. req:: Editing in the flipped view
   :id: REQ_UI_011
   :status: proposed
   :priority: must
   :area: UI
   :subarea: Canvas rendering and display
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall keep every editing command available while the view is flipped.

   Origin requirement: keep full editing available when flipped.

   Surveyed as: SRV_UI_007.

   Sources:

   - kicad:pcbnew/tools/pcb_actions.cpp
   - https://www.altium.com/documentation/altium-designer/pcb/your-view-of-the-board

.. req:: Output coordinates independent of view flip
   :id: REQ_UI_012
   :status: proposed
   :priority: must
   :area: UI
   :subarea: Canvas rendering and display
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall write output coordinates in the top-view convention regardless of whether the view is flipped.

   Origin requirement: keep output coordinates in top-view convention.

   Surveyed as: SRV_UI_007.

   Sources:

   - kicad:pcbnew/tools/pcb_actions.cpp
   - https://www.altium.com/documentation/altium-designer/pcb/your-view-of-the-board

.. req:: Active layer drawn on top
   :id: REQ_UI_013
   :status: proposed
   :priority: must
   :area: UI
   :subarea: Canvas rendering and display
   :kicad: yes
   :altium: yes
   :orcad: unknown
   :allegro: unknown
   :ticad: unassessed

   ticad shall draw the active layer above all other layers.

   KiCad raises the active layer to the top of the GAL draw order.

   Surveyed as: SRV_UI_008.

   Sources:

   - kicad:pcbnew/widgets/appearance_controls.cpp
   - https://www.altium.com/documentation/altium-designer/pcb/your-view-of-the-board

.. req:: Layer draw order when flipped
   :id: REQ_UI_014
   :status: proposed
   :priority: must
   :area: UI
   :subarea: Canvas rendering and display
   :kicad: yes
   :altium: yes
   :orcad: unknown
   :allegro: unknown
   :ticad: unassessed

   ticad shall draw layers of the same side in a consistent order when the view is flipped.

   Altium swaps layer draw order in pairs when the board is flipped.

   Surveyed as: SRV_UI_008.

   Sources:

   - kicad:pcbnew/widgets/appearance_controls.cpp
   - https://www.altium.com/documentation/altium-designer/pcb/your-view-of-the-board

.. req:: Clearance outline display
   :id: REQ_UI_015
   :status: proposed
   :priority: should
   :area: UI
   :subarea: Canvas rendering and display
   :kicad: yes
   :altium: partial
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall let the user choose whether clearance outlines are drawn around each pad, track and via never, only while routing, while routing and editing, or always.

   KiCad offers "Show when routing", "Show when routing and editing", "Show always" and "Show when routing w/ via clearance at end".

   Surveyed as: SRV_UI_009.

   Sources:

   - kicad:pcbnew/dialogs/panel_display_options_base.cpp

.. req:: Net name labels
   :id: REQ_UI_016
   :status: proposed
   :priority: must
   :area: UI
   :subarea: Canvas rendering and display
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall draw net names on tracks, on each pad and on vias when the label is at least 8 pixels high.

   KiCad has "Net names: Show on pads / tracks / pads & tracks". Altium has the "Pad Nets", "Via Nets" and "Repeated Net Names on Tracks" options.

   Surveyed as: SRV_UI_010.

   Sources:

   - kicad:pcbnew/dialogs/panel_display_options_base.cpp
   - https://www.altium.com/documentation/altium-designer/pcb/your-view-of-the-board

.. req:: Pad number labels
   :id: REQ_UI_017
   :status: proposed
   :priority: must
   :area: UI
   :subarea: Canvas rendering and display
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall draw pad numbers on each pad when the label is at least 8 pixels high.

   KiCad has 'showPadNumbers'. Altium has the "Pad Numbers" option.

   Surveyed as: SRV_UI_010.

   Sources:

   - kicad:pcbnew/dialogs/panel_display_options_base.cpp
   - https://www.altium.com/documentation/altium-designer/pcb/your-view-of-the-board

.. req:: Via layer span labels
   :id: REQ_UI_018
   :status: proposed
   :priority: must
   :area: UI
   :subarea: Canvas rendering and display
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall draw the layer span of each via when the label is at least 8 pixels high.

   Altium has the "Via Span" option.

   Surveyed as: SRV_UI_010.

   Sources:

   - kicad:pcbnew/dialogs/panel_display_options_base.cpp
   - https://www.altium.com/documentation/altium-designer/pcb/your-view-of-the-board

.. req:: Locked object indication
   :id: REQ_UI_019
   :status: proposed
   :priority: should
   :area: UI
   :subarea: Canvas rendering and display
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall draw locked objects in a visibly different way from unlocked objects.

   KiCad draws a lock indicator. Altium can apply a texture to locked objects, optionally only during live highlighting. Allegro shows a lock indicator for FIXED objects.

   Surveyed as: SRV_UI_011.

   Sources:

   - kicad:pcbnew/widgets/panel_selection_filter_base.h
   - https://www.altium.com/documentation/altium-designer/pcb/board-insight-system

.. req:: Integrated 3D view
   :id: REQ_UI_020
   :status: proposed
   :priority: must
   :area: UI
   :subarea: Canvas rendering and display
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall provide a 3D view of the board whose selection stays synchronised with the 2D view.

   KiCad has 'show3DViewer', a separate synchronised window. Altium switches between 2D Layout and 3D Layout in place with keys 2 and 3. Allegro X has the 3DX Canvas; detailed 3D requirements belong to another area.

   Surveyed as: SRV_UI_012.

   Sources:

   - kicad:common/tool/actions.cpp
   - https://www.altium.com/documentation/altium-designer/pcb/3d-view
   - https://community.cadence.com/cadence_technology_forums/pcb-design/f/allegro-x-pcb-editor/65889/navigating-seamlessly-between-2d-and-3d-in-allegro-spb-25-1

.. req:: Drawing-sheet border display
   :id: REQ_UI_021
   :status: proposed
   :priority: could
   :area: UI
   :subarea: Canvas rendering and display
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall optionally display the drawing-sheet border and title block on the canvas.

   KiCad has "Show page limits". Altium Sheet Settings define and display a sheet area.

   Surveyed as: SRV_UI_013.

   Sources:

   - kicad:common/widgets/gal_options_panel_base.cpp
   - https://www.altium.com/documentation/altium-designer/pcb/environment-setup

Pan and zoom
------------

.. req:: Zoom about cursor
   :id: REQ_UI_022
   :status: proposed
   :priority: must
   :area: UI
   :subarea: Pan and zoom
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall zoom in and out around the cursor position using the mouse wheel, keyboard shortcuts and toolbar buttons.

   KiCad has 'zoomIn', 'zoomOut', 'zoomInCenter', 'zoomOutCenter' and "Center and warp cursor on zoom". Altium uses PgUp and PgDn, with Shift for finer steps.

   Surveyed as: SRV_UI_014.

   Sources:

   - kicad:common/tool/actions.cpp
   - https://www.altium.com/documentation/altium-designer/shortcut-keys/pcb-editors

.. req:: Zoom to fit commands
   :id: REQ_UI_023
   :status: proposed
   :priority: must
   :area: UI
   :subarea: Pan and zoom
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall provide commands that zoom to fit the board outline, all objects and the current selection.

   KiCad has 'zoomFitScreen', 'zoomFitObjects', 'zoomFitSelection' and 'centerSelection'. Altium has Ctrl+PgDn (fit all objects) and View > Fit Board. Allegro has Zoom Fit and Zoom World.

   Surveyed as: SRV_UI_015.

   Sources:

   - kicad:common/tool/actions.cpp
   - https://www.altium.com/documentation/altium-designer/shortcut-keys/pcb-editors

.. req:: Zoom to area
   :id: REQ_UI_024
   :status: proposed
   :priority: must
   :area: UI
   :subarea: Pan and zoom
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall zoom the view to a rectangle the user drags.

   KiCad has 'common.Control.zoomTool'. Altium has View > Area. Allegro has Zoom By Points.

   Surveyed as: SRV_UI_016.

   Sources:

   - kicad:common/tool/actions.cpp

.. req:: Zoom presets
   :id: REQ_UI_025
   :status: proposed
   :priority: could
   :area: UI
   :subarea: Pan and zoom
   :kicad: yes
   :altium: yes
   :orcad: unknown
   :allegro: unknown
   :ticad: unassessed

   ticad shall offer preset zoom levels selectable from a list and by hotkey.

   KiCad has 'zoomPreset' with a zoom list, and a calibrated 1:1 real-size zoom via the zoom-correction control. Altium uses Ctrl+PgUp for 400% magnification.

   Surveyed as: SRV_UI_017.

   Sources:

   - kicad:common/tool/actions.cpp
   - kicad:common/widgets/zoom_correction_ctrl.cpp
   - https://www.altium.com/documentation/altium-designer/shortcut-keys/pcb-editors

.. req:: View history navigation
   :id: REQ_UI_026
   :status: proposed
   :priority: should
   :area: UI
   :subarea: Pan and zoom
   :kicad: yes
   :altium: unknown
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall keep a history of view extents and provide commands to step back and forward through it.

   KiCad has 'undoZoom' and 'redoZoom'. Allegro has Zoom Previous.

   Surveyed as: SRV_UI_018.

   Sources:

   - kicad:common/tool/actions.cpp

.. req:: Drag panning
   :id: REQ_UI_027
   :status: proposed
   :priority: must
   :area: UI
   :subarea: Pan and zoom
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall pan the view when the user drags with a mouse button the user has assigned to panning.

   KiCad mouse settings cover middle, right and left button drag actions. Altium pans with right-drag.

   Surveyed as: SRV_UI_019.

   Sources:

   - kicad:common/dialogs/panel_mouse_settings_base.cpp
   - https://www.altium.com/documentation/altium-designer/shortcut-keys/pcb-editors

.. req:: Keyboard panning
   :id: REQ_UI_028
   :status: proposed
   :priority: must
   :area: UI
   :subarea: Pan and zoom
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall pan the view when the user presses a pan hotkey.

   KiCad offers "Pan on mouse movement with key" and hotkey panning.

   Surveyed as: SRV_UI_019.

   Sources:

   - kicad:common/dialogs/panel_mouse_settings_base.cpp
   - https://www.altium.com/documentation/altium-designer/shortcut-keys/pcb-editors

.. req:: Scroll-wheel panning
   :id: REQ_UI_029
   :status: proposed
   :priority: must
   :area: UI
   :subarea: Pan and zoom
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall pan the view when the user scrolls the mouse wheel with a configured modifier, in a direction the user has set.

   KiCad has "Pan left/right with horizontal movement". In Altium, Shift+wheel scrolls horizontally.

   Surveyed as: SRV_UI_019.

   Sources:

   - kicad:common/dialogs/panel_mouse_settings_base.cpp
   - https://www.altium.com/documentation/altium-designer/shortcut-keys/pcb-editors

.. req:: Touchpad two-finger pan
   :id: REQ_UI_030
   :status: proposed
   :priority: should
   :area: UI
   :subarea: Pan and zoom
   :kicad: yes
   :altium: unknown
   :orcad: unknown
   :allegro: unknown
   :ticad: unassessed

   ticad shall pan the view when the user scrolls with two fingers on a touchpad.

   KiCad pans with horizontal scroll and provides separate trackpad defaults.

   Surveyed as: SRV_UI_019, SRV_UI_119.

   Sources:

   - kicad:common/dialogs/panel_mouse_settings_base.cpp

.. req:: Touchpad pinch zoom
   :id: REQ_UI_031
   :status: proposed
   :priority: should
   :area: UI
   :subarea: Pan and zoom
   :kicad: yes
   :altium: unknown
   :orcad: unknown
   :allegro: unknown
   :ticad: unassessed

   ticad shall zoom the view when the user pinches on a touchpad.

   KiCad supports pinch zoom.

   Surveyed as: SRV_UI_119.

   Sources:

   - kicad:common/dialogs/panel_mouse_settings_base.cpp

.. req:: Touchpad default settings
   :id: REQ_UI_032
   :status: proposed
   :priority: should
   :area: UI
   :subarea: Pan and zoom
   :kicad: yes
   :altium: unknown
   :orcad: unknown
   :allegro: unknown
   :ticad: unassessed

   ticad shall provide a set of mouse and gesture defaults for touchpads that the user can restore.

   KiCad has "Reset to Trackpad Defaults".

   Surveyed as: SRV_UI_119.

   Sources:

   - kicad:common/dialogs/panel_mouse_settings_base.cpp

.. req:: Zoom speed settings
   :id: REQ_UI_033
   :status: proposed
   :priority: should
   :area: UI
   :subarea: Pan and zoom
   :kicad: yes
   :altium: yes
   :orcad: unknown
   :allegro: unknown
   :ticad: unassessed

   ticad shall let the user set the zoom speed, the zoom acceleration and the scroll direction.

   KiCad has "Zoom speed", "Pick the zoom speed automatically", "Use zoom acceleration" and "Reverse" settings.

   Surveyed as: SRV_UI_020.

   Sources:

   - kicad:common/dialogs/panel_mouse_settings_base.cpp

.. req:: Auto-pan during edits
   :id: REQ_UI_034
   :status: proposed
   :priority: must
   :area: UI
   :subarea: Pan and zoom
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall pan the view automatically, at a user-set speed, when the cursor reaches the window edge during a move, route or draw operation.

   KiCad has "Automatically pan while moving object" and "Auto pan speed".

   Surveyed as: SRV_UI_021.

   Sources:

   - kicad:common/dialogs/panel_mouse_settings_base.cpp

.. req:: Overview pane
   :id: REQ_UI_035
   :status: proposed
   :priority: should
   :area: UI
   :subarea: Pan and zoom
   :kicad: no
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall provide an overview pane that shows the whole board and the rectangle of the current view.

   Altium PCB panel has a mini-viewer. Allegro has the World View window. KiCad has no equivalent.

   Surveyed as: SRV_UI_022.

   Sources:

   - https://www.altium.com/documentation/altium-designer/pcb/pcb-panel

.. req:: Overview pane panning
   :id: REQ_UI_036
   :status: proposed
   :priority: should
   :area: UI
   :subarea: Pan and zoom
   :kicad: no
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall pan the view when the user drags the view rectangle in the overview pane.

   Altium mini-viewer has a draggable view box.

   Surveyed as: SRV_UI_022.

   Sources:

   - https://www.altium.com/documentation/altium-designer/pcb/pcb-panel

.. req:: Overview pane zooming
   :id: REQ_UI_037
   :status: proposed
   :priority: should
   :area: UI
   :subarea: Pan and zoom
   :kicad: no
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall zoom the view when the user resizes the view rectangle in the overview pane.

   Altium mini-viewer has a resizable view box.

   Surveyed as: SRV_UI_022.

   Sources:

   - https://www.altium.com/documentation/altium-designer/pcb/pcb-panel

.. req:: Saved viewports
   :id: REQ_UI_038
   :status: proposed
   :priority: should
   :area: UI
   :subarea: Pan and zoom
   :kicad: yes
   :altium: unknown
   :orcad: unknown
   :allegro: unknown
   :ticad: unassessed

   ticad shall let the user save named view locations with their zoom levels and restore them.

   KiCad has viewports in the Appearance panel. Allegro has named Views in the Visibility pane, which store visibility rather than location.

   Surveyed as: SRV_UI_023.

   Sources:

   - kicad:pcbnew/widgets/appearance_controls.cpp

.. req:: Jump to location or object
   :id: REQ_UI_039
   :status: proposed
   :priority: must
   :area: UI
   :subarea: Pan and zoom
   :kicad: partial
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall move the view and cursor to a typed coordinate, a reference designator, a net, a pad or a marker chosen by the user.

   Altium has the Edit > Jump (J) submenu: Location, Component, Net, Pad, String, Error Marker and Origin. KiCad offers Find (which centres on the hit), the search pane and 'findNextMarker'. Allegro has Find by Name, and its command line accepts typed coordinates.

   Surveyed as: SRV_UI_024.

   Sources:

   - kicad:common/tool/actions.cpp
   - https://www.altium.com/documentation/altium-designer/shortcut-keys/pcb-editors

.. req:: Arrow-key cursor movement
   :id: REQ_UI_040
   :status: proposed
   :priority: should
   :area: UI
   :subarea: Pan and zoom
   :kicad: yes
   :altium: yes
   :orcad: unknown
   :allegro: unknown
   :ticad: unassessed

   ticad shall move the cursor by one grid step with each arrow key press, or by a larger step when a modifier key is held.

   KiCad has 'cursorUp' and the other directions and the 'cursor\*Fast' variants. In Altium the arrow keys move one snap unit, or 10 units with Shift.

   Surveyed as: SRV_UI_025.

   Sources:

   - kicad:common/tool/actions.cpp
   - https://www.altium.com/documentation/altium-designer/shortcut-keys/pcb-editors

.. req:: Keyboard click at cursor
   :id: REQ_UI_041
   :status: proposed
   :priority: should
   :area: UI
   :subarea: Pan and zoom
   :kicad: yes
   :altium: yes
   :orcad: unknown
   :allegro: unknown
   :ticad: unassessed

   ticad shall treat a designated key press as a click or double click at the cursor position.

   KiCad has 'cursorClick' and 'cursorDblClick'.

   Surveyed as: SRV_UI_025.

   Sources:

   - kicad:common/tool/actions.cpp
   - https://www.altium.com/documentation/altium-designer/shortcut-keys/pcb-editors

.. req:: Optional scrollbars
   :id: REQ_UI_042
   :status: proposed
   :priority: could
   :area: UI
   :subarea: Pan and zoom
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall optionally show scrollbars on the canvas.

   KiCad has "Show scrollbars in editors".

   Surveyed as: SRV_UI_026.

   Sources:

   - kicad:common/dialogs/panel_common_settings_base.cpp

Grids, snapping and input constraints
-------------------------------------

.. req:: User-defined grid list
   :id: REQ_UI_043
   :status: proposed
   :priority: must
   :area: UI
   :subarea: Grids, snapping and input constraints
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall maintain a list of grids that the user can edit.

   KiCad has 'editGrids' and 'gridPreset'. Altium has the Grid Manager. Allegro uses Setup > Grids.

   Surveyed as: SRV_UI_027.

   Sources:

   - kicad:common/tool/actions.cpp
   - kicad:common/dialogs/panel_grid_settings_base.h
   - https://www.altium.com/documentation/altium-designer/pcb/environment-setup

.. req:: Grid stepping commands
   :id: REQ_UI_044
   :status: proposed
   :priority: must
   :area: UI
   :subarea: Grids, snapping and input constraints
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall provide commands that select the next and the previous grid in the list.

   KiCad has 'gridNext' and 'gridPrev'. Altium uses Shift+Ctrl+G to set the global snap grid.

   Surveyed as: SRV_UI_027.

   Sources:

   - kicad:common/tool/actions.cpp
   - kicad:common/dialogs/panel_grid_settings_base.h
   - https://www.altium.com/documentation/altium-designer/pcb/environment-setup

.. req:: Grid switching hotkeys
   :id: REQ_UI_045
   :status: proposed
   :priority: must
   :area: UI
   :subarea: Grids, snapping and input constraints
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall switch directly to either of two user-chosen grids when the user presses the matching hotkey.

   KiCad has 'gridFast1', 'gridFast2', 'gridFastCycle' and the "Fast Grid Switching" setting.

   Surveyed as: SRV_UI_027.

   Sources:

   - kicad:common/tool/actions.cpp
   - kicad:common/dialogs/panel_grid_settings_base.h
   - https://www.altium.com/documentation/altium-designer/pcb/environment-setup

.. req:: Per-object-type grid overrides
   :id: REQ_UI_046
   :status: proposed
   :priority: should
   :area: UI
   :subarea: Grids, snapping and input constraints
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall let the user apply a different snap grid to each of the object types connected copper, vias, text, graphics and components.

   KiCad has "Grid Overrides" for connected items, wires, vias, text and graphics. Altium grids can be limited to "Comp" or "Non Comp". Allegro sets separate grids for etch (per layer) and non-etch.

   Surveyed as: SRV_UI_028.

   Sources:

   - kicad:common/dialogs/panel_grid_settings_base.h
   - https://www.altium.com/documentation/altium-designer/pcb/environment-setup

.. req:: Grid override toggle
   :id: REQ_UI_047
   :status: proposed
   :priority: should
   :area: UI
   :subarea: Grids, snapping and input constraints
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall let the user disable and re-enable all grid overrides with one command.

   KiCad has the 'toggleGridOverrides' action.

   Surveyed as: SRV_UI_028.

   Sources:

   - kicad:common/dialogs/panel_grid_settings_base.h
   - https://www.altium.com/documentation/altium-designer/pcb/environment-setup

.. req:: Polar snap grids
   :id: REQ_UI_048
   :status: proposed
   :priority: should
   :area: UI
   :subarea: Grids, snapping and input constraints
   :kicad: partial
   :altium: yes
   :orcad: unknown
   :allegro: unknown
   :ticad: unassessed

   ticad shall provide radial and angular snap grids around a user-defined centre.

   Altium has "Add Polar Grid" in the Grid Manager. KiCad has polar coordinate readout but no polar snap grid.

   Surveyed as: SRV_UI_029.

   Sources:

   - kicad:common/tool/actions.cpp
   - https://www.altium.com/documentation/altium-designer/pcb/environment-setup

.. req:: Area-limited grids
   :id: REQ_UI_049
   :status: proposed
   :priority: could
   :area: UI
   :subarea: Grids, snapping and input constraints
   :kicad: no
   :altium: yes
   :orcad: unknown
   :allegro: unknown
   :ticad: unassessed

   ticad shall let the user confine a grid to a region of the board.

   In Altium each grid has an origin and a colour, and can be limited to an area.

   Surveyed as: SRV_UI_030.

   Sources:

   - https://www.altium.com/documentation/altium-designer/pcb/cursor-snap-system
   - https://www.altium.com/documentation/altium-designer/pcb/grids-guides

.. req:: Grid priority
   :id: REQ_UI_050
   :status: proposed
   :priority: could
   :area: UI
   :subarea: Grids, snapping and input constraints
   :kicad: no
   :altium: yes
   :orcad: unknown
   :allegro: unknown
   :ticad: unassessed

   ticad shall apply the grid with the highest user-set priority where grid regions overlap.

   In Altium each grid has a Priority, where 1 is the frontmost.

   Surveyed as: SRV_UI_030.

   Sources:

   - https://www.altium.com/documentation/altium-designer/pcb/cursor-snap-system
   - https://www.altium.com/documentation/altium-designer/pcb/grids-guides

.. req:: Grid display style
   :id: REQ_UI_051
   :status: proposed
   :priority: must
   :area: UI
   :subarea: Grids, snapping and input constraints
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall draw the grid as dots, lines or small crosses, with a user-set line thickness and a user-set minimum on-screen spacing.

   KiCad has "Dots", "Lines" and "Small crosses", "Grid thickness" and "Minimum grid spacing".

   Surveyed as: SRV_UI_031.

   Sources:

   - kicad:common/widgets/gal_options_panel_base.cpp

.. req:: Grid visibility toggle
   :id: REQ_UI_052
   :status: proposed
   :priority: must
   :area: UI
   :subarea: Grids, snapping and input constraints
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall show or hide the grid when the user runs the grid toggle command.

   KiCad has 'toggleGrid'.

   Surveyed as: SRV_UI_031.

   Sources:

   - kicad:common/widgets/gal_options_panel_base.cpp

.. req:: Grid origin
   :id: REQ_UI_053
   :status: proposed
   :priority: must
   :area: UI
   :subarea: Grids, snapping and input constraints
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall let the user set the grid origin to a picked point and reset it to the default.

   KiCad has 'gridSetOrigin', 'gridResetOrigin', 'editGridOrigin' and 'drillSetOrigin'. Altium has Edit > Origin > Set/Reset, with Ctrl+Home jumping to the absolute origin. Allegro uses Setup > Change Drawing Origin.

   Surveyed as: SRV_UI_032, SRV_BRD_041.

   Sources:

   - kicad:common/tool/actions.cpp
   - kicad:pcbnew/dialogs/panel_pcbnew_display_origin.cpp
   - https://www.altium.com/documentation/altium-designer/pcb/cursor-snap-system
   - kicad:pcbnew/tools/pcb_actions.cpp

.. req:: Relative origin
   :id: REQ_UI_054
   :status: proposed
   :priority: must
   :area: UI
   :subarea: Grids, snapping and input constraints
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall let the user set a relative origin at a picked point.

   KiCad has 'resetLocalCoords', and the space bar sets the local origin. Altium Ctrl+End jumps to the relative origin.

   Surveyed as: SRV_UI_032.

   Sources:

   - kicad:common/tool/actions.cpp
   - kicad:pcbnew/dialogs/panel_pcbnew_display_origin.cpp
   - https://www.altium.com/documentation/altium-designer/pcb/cursor-snap-system

.. req:: Axis direction setting
   :id: REQ_UI_055
   :status: proposed
   :priority: should
   :area: UI
   :subarea: Grids, snapping and input constraints
   :kicad: yes
   :altium: partial
   :orcad: unknown
   :allegro: unknown
   :ticad: unassessed

   ticad shall let the user choose whether the displayed Y coordinate increases upward or downward.

   KiCad display origin preferences invert the X and Y axes.

   Surveyed as: SRV_UI_033.

   Sources:

   - kicad:pcbnew/dialogs/panel_pcbnew_display_origin.cpp

.. req:: Readout origin setting
   :id: REQ_UI_056
   :status: proposed
   :priority: should
   :area: UI
   :subarea: Grids, snapping and input constraints
   :kicad: yes
   :altium: partial
   :orcad: unknown
   :allegro: unknown
   :ticad: unassessed

   ticad shall let the user choose whether coordinate readouts are relative to the page origin, the auxiliary origin or the grid origin.

   KiCad display origin preferences choose page, drill/place or grid origin.

   Surveyed as: SRV_UI_033.

   Sources:

   - kicad:pcbnew/dialogs/panel_pcbnew_display_origin.cpp

.. req:: Object hotspot snapping
   :id: REQ_UI_057
   :status: proposed
   :priority: must
   :area: UI
   :subarea: Grids, snapping and input constraints
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall snap the cursor to object hotspots (pad centres, track ends and midpoints, arc centres, graphic points and intersections) within a user-set distance, on the active layer only, on all layers or not at all.

   KiCad has "Magnetic Points" and 'magneticSnapActiveLayer', 'magneticSnapAllLayers' and 'magneticSnapToggle'. Altium has Snapping "All Layers / Current Layer / Off" (Shift+E), "Objects for snapping" and "Snap Distance". Allegro has "Snap pick to" (Pin, Via, Segment, Intersection).

   Surveyed as: SRV_UI_034.

   Sources:

   - kicad:pcbnew/dialogs/panel_edit_options_base.cpp
   - kicad:common/tool/actions.cpp
   - https://www.altium.com/documentation/altium-designer/pcb/cursor-snap-system
   - https://community.cadence.com/cadence_technology_forums/pcb-design/f/allegro-x-pcb-editor/64850/how-to-assign-a-hotkey-for-temp-group-in-allegro-using-env-file

.. req:: Alignment guide display
   :id: REQ_UI_058
   :status: proposed
   :priority: should
   :area: UI
   :subarea: Grids, snapping and input constraints
   :kicad: partial
   :altium: yes
   :orcad: unknown
   :allegro: unknown
   :ticad: unassessed

   ticad shall draw a dynamic guide line when the cursor lines up horizontally or vertically with a nearby object hotspot.

   Altium has an "Axes" snap option and an "Axis Snap Range" with a dynamic alignment line. KiCad shows construction-geometry snap lines that extend from snapped points.

   Surveyed as: SRV_UI_035.

   Sources:

   - https://www.altium.com/documentation/altium-designer/pcb/cursor-snap-system
   - kicad:pcbnew/tools/pcb_grid_helper.cpp

.. req:: Alignment guide snapping
   :id: REQ_UI_059
   :status: proposed
   :priority: should
   :area: UI
   :subarea: Grids, snapping and input constraints
   :kicad: partial
   :altium: yes
   :orcad: unknown
   :allegro: unknown
   :ticad: unassessed

   ticad shall snap the cursor onto a dynamic guide line when the cursor lines up with a nearby object hotspot.

   Altium snaps within the "Axis Snap Range".

   Surveyed as: SRV_UI_035.

   Sources:

   - https://www.altium.com/documentation/altium-designer/pcb/cursor-snap-system
   - kicad:pcbnew/tools/pcb_grid_helper.cpp

.. req:: User guide lines
   :id: REQ_UI_060
   :status: proposed
   :priority: could
   :area: UI
   :subarea: Grids, snapping and input constraints
   :kicad: no
   :altium: yes
   :orcad: unknown
   :allegro: unknown
   :ticad: unassessed

   ticad shall let the user place named horizontal, vertical and 45-degree guide lines that the cursor snaps to.

   Altium Guide Manager guides have a name, X/Y and a colour, are placed interactively or by typing values, and take priority over the grid.

   Surveyed as: SRV_UI_036.

   Sources:

   - https://www.altium.com/documentation/altium-designer/pcb/environment-setup

.. req:: User snap points
   :id: REQ_UI_061
   :status: proposed
   :priority: could
   :area: UI
   :subarea: Grids, snapping and input constraints
   :kicad: no
   :altium: yes
   :orcad: unknown
   :allegro: unknown
   :ticad: unassessed

   ticad shall let the user place named snap points that the cursor snaps to.

   Altium Guide Manager supports snap points with a name, X/Y and a colour.

   Surveyed as: SRV_UI_036.

   Sources:

   - https://www.altium.com/documentation/altium-designer/pcb/environment-setup

.. req:: Temporary grid snap suspension
   :id: REQ_UI_062
   :status: proposed
   :priority: should
   :area: UI
   :subarea: Grids, snapping and input constraints
   :kicad: yes
   :altium: yes
   :orcad: unknown
   :allegro: unknown
   :ticad: unassessed

   ticad shall disable grid snapping while the user holds a modifier key.

   KiCad disables grid snapping while a modifier is held (Alt by default, varying by platform). In Altium, Ctrl+Shift suspends the grid.

   Surveyed as: SRV_UI_037.

   Sources:

   - https://www.altium.com/documentation/altium-designer/shortcut-keys/pcb-editors
   - kicad:pcbnew/tools/pcb_grid_helper.cpp

.. req:: Temporary object snap suspension
   :id: REQ_UI_063
   :status: proposed
   :priority: should
   :area: UI
   :subarea: Grids, snapping and input constraints
   :kicad: yes
   :altium: yes
   :orcad: unknown
   :allegro: unknown
   :ticad: unassessed

   ticad shall disable object snapping while the user holds a modifier key.

   In Altium, holding Ctrl suspends object snapping.

   Surveyed as: SRV_UI_037.

   Sources:

   - https://www.altium.com/documentation/altium-designer/shortcut-keys/pcb-editors
   - kicad:pcbnew/tools/pcb_grid_helper.cpp

.. req:: Angle constraint modes
   :id: REQ_UI_064
   :status: proposed
   :priority: must
   :area: UI
   :subarea: Grids, snapping and input constraints
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall constrain drawing and moving to free angle, 90 degrees or 45 degrees, as selected by the user.

   KiCad has 'lineModeFree', 'lineModeOrthonal', 'lineMode45' and "Constrain actions to H, V, 45 degrees". Altium cycles the corner mode.

   Surveyed as: SRV_UI_038.

   Sources:

   - kicad:pcbnew/tools/pcb_actions.cpp
   - kicad:pcbnew/dialogs/panel_edit_options_base.cpp

.. req:: Angle constraint hotkey
   :id: REQ_UI_065
   :status: proposed
   :priority: must
   :area: UI
   :subarea: Grids, snapping and input constraints
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall cycle the angle constraint mode when the user presses a hotkey.

   KiCad has 'lineModeNext'. Altium uses Shift+Space.

   Surveyed as: SRV_UI_038.

   Sources:

   - kicad:pcbnew/tools/pcb_actions.cpp
   - kicad:pcbnew/dialogs/panel_edit_options_base.cpp

.. req:: Typed coordinate entry during commands
   :id: REQ_UI_066
   :status: proposed
   :priority: must
   :area: UI
   :subarea: Grids, snapping and input constraints
   :kicad: partial
   :altium: partial
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall accept typed absolute, relative and polar coordinates as the next pick point while a command is active.

   Allegro command line accepts 'x <x> <y>', 'ix'/'iy' increments and polar input. Altium J, L (Jump Location) moves the cursor during a command. KiCad offers "Move Exact", "Position Relative To" and the Interactive Offset tool, but no typed pick point inside every tool.

   Surveyed as: SRV_UI_039.

   Sources:

   - kicad:pcbnew/tools/pcb_actions.cpp
   - https://www.altium.com/documentation/altium-designer/shortcut-keys/pcb-editors

.. req:: Arithmetic expressions in numeric fields
   :id: REQ_UI_067
   :status: proposed
   :priority: must
   :area: UI
   :subarea: Grids, snapping and input constraints
   :kicad: yes
   :altium: yes
   :orcad: unknown
   :allegro: unknown
   :ticad: unassessed

   ticad shall evaluate arithmetic expressions typed into any numeric input.

   KiCad uses the 'text_ctrl_eval' and 'unit_binder' widgets. The Altium List panel accepts relative expressions such as '! + 15'.

   Surveyed as: SRV_UI_040.

   Sources:

   - kicad:common/widgets/text_ctrl_eval.cpp
   - kicad:common/widgets/unit_binder.cpp
   - https://altium.com/documentation/altium-designer/editing-multiple-design-objects

.. req:: Unit suffixes in numeric fields
   :id: REQ_UI_068
   :status: proposed
   :priority: must
   :area: UI
   :subarea: Grids, snapping and input constraints
   :kicad: yes
   :altium: yes
   :orcad: unknown
   :allegro: unknown
   :ticad: unassessed

   ticad shall accept the unit suffixes mm, mil, in, um and deg in any numeric input.

   Altium accepts mm and mil suffixes.

   Surveyed as: SRV_UI_040.

   Sources:

   - kicad:common/widgets/text_ctrl_eval.cpp
   - kicad:common/widgets/unit_binder.cpp
   - https://altium.com/documentation/altium-designer/editing-multiple-design-objects

.. req:: Rotation step setting
   :id: REQ_UI_069
   :status: proposed
   :priority: must
   :area: UI
   :subarea: Grids, snapping and input constraints
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall let the user set the angular increment of the rotate commands.

   KiCad has "Step for rotate commands". Altium has a Rotation Step preference.

   Surveyed as: SRV_UI_041.

   Sources:

   - kicad:pcbnew/dialogs/panel_edit_options_base.cpp

Units, cursor and readouts
--------------------------

.. req:: Unit systems
   :id: REQ_UI_070
   :status: proposed
   :priority: must
   :area: UI
   :subarea: Units, cursor and readouts
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall display and accept lengths in millimetres, mils or inches, as selected by the user.

   KiCad has 'metricUnits', 'imperialUnits' and 'mils'. Allegro sets units in Setup > Design Parameters.

   Surveyed as: SRV_UI_042.

   Sources:

   - kicad:common/tool/actions.cpp
   - https://www.altium.com/documentation/altium-designer/pcb/environment-setup

.. req:: Unit toggle hotkey
   :id: REQ_UI_071
   :status: proposed
   :priority: must
   :area: UI
   :subarea: Units, cursor and readouts
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall switch between the unit systems when the user presses a single hotkey.

   KiCad has 'toggleUnits'. Altium toggles with Q.

   Surveyed as: SRV_UI_042.

   Sources:

   - kicad:common/tool/actions.cpp
   - https://www.altium.com/documentation/altium-designer/pcb/environment-setup

.. req:: Dialog units follow selection
   :id: REQ_UI_072
   :status: proposed
   :priority: must
   :area: UI
   :subarea: Units, cursor and readouts
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall show dialog lengths in the unit system the user has selected.

   Altium Ctrl+Q toggles units inside dialogs only.

   Surveyed as: SRV_UI_042.

   Sources:

   - kicad:common/tool/actions.cpp
   - https://www.altium.com/documentation/altium-designer/pcb/environment-setup

.. req:: Status bar readouts
   :id: REQ_UI_073
   :status: proposed
   :priority: must
   :area: UI
   :subarea: Units, cursor and readouts
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall show in the status bar the absolute cursor position, the position relative to the user origin (dx, dy and distance), the active grid, the zoom level and the active layer.

   KiCad status bar ('kistatusbar', 'msgpanel') shows X/Y, dx/dy/dist, grid, zoom and units. Altium status bar shows the position and active snap grid.

   Surveyed as: SRV_UI_032, SRV_UI_043.

   Sources:

   - kicad:common/widgets/kistatusbar.cpp
   - kicad:common/widgets/msgpanel.cpp
   - https://www.altium.com/documentation/altium-designer/pcb/cursor-snap-system

.. req:: Polar coordinate readout
   :id: REQ_UI_074
   :status: proposed
   :priority: could
   :area: UI
   :subarea: Units, cursor and readouts
   :kicad: yes
   :altium: unknown
   :orcad: unknown
   :allegro: unknown
   :ticad: unassessed

   ticad shall optionally show relative coordinates in polar form as radius and angle.

   KiCad has 'togglePolarCoords'.

   Surveyed as: SRV_UI_044.

   Sources:

   - kicad:common/tool/actions.cpp

.. req:: Heads-up display near cursor
   :id: REQ_UI_075
   :status: proposed
   :priority: should
   :area: UI
   :subarea: Units, cursor and readouts
   :kicad: no
   :altium: yes
   :orcad: partial
   :allegro: partial
   :ticad: unassessed

   ticad shall optionally show an overlay near the cursor with the position, the delta, the layer, the grid and details of the object under the cursor.

   Altium has the Heads Up Display (Shift+H) with a hover mode showing net, component and violation summaries. Allegro shows datatips on hover. KiCad has no HUD.

   Surveyed as: SRV_UI_045.

   Sources:

   - https://www.altium.com/documentation/altium-designer/pcb/board-insight-system

.. req:: Crosshair cursor styles
   :id: REQ_UI_076
   :status: proposed
   :priority: must
   :area: UI
   :subarea: Units, cursor and readouts
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall offer small, full-window and 45-degree crosshair cursors.

   KiCad has 'cursorSmallCrosshairs', 'cursorFullCrosshairs' and 'cursor45Crosshairs'. Altium offers Large 90, Small 90 and Small 45 cursor types.

   Surveyed as: SRV_UI_046.

   Sources:

   - kicad:common/tool/actions.cpp
   - kicad:common/widgets/gal_options_panel_base.cpp

.. req:: Always-visible crosshair
   :id: REQ_UI_077
   :status: proposed
   :priority: must
   :area: UI
   :subarea: Units, cursor and readouts
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall optionally keep the crosshair visible whenever the cursor is over the canvas.

   KiCad has 'toggleCursor' and "Always show crosshairs".

   Surveyed as: SRV_UI_046.

   Sources:

   - kicad:common/tool/actions.cpp
   - kicad:common/widgets/gal_options_panel_base.cpp

.. req:: Hotkey toggle feedback
   :id: REQ_UI_078
   :status: proposed
   :priority: could
   :area: UI
   :subarea: Units, cursor and readouts
   :kicad: yes
   :altium: unknown
   :orcad: unknown
   :allegro: unknown
   :ticad: unassessed

   ticad shall show a brief on-screen indicator of the new state when the user toggles a display mode by hotkey.

   KiCad has "Show popup indicator when toggling settings with hotkeys".

   Surveyed as: SRV_UI_047.

   Sources:

   - kicad:common/dialogs/hotkey_cycle_popup.cpp
   - kicad:common/dialogs/panel_common_settings_base.cpp

Layer and appearance control
----------------------------

.. req:: Layer panel
   :id: REQ_UI_079
   :status: proposed
   :priority: must
   :area: UI
   :subarea: Layer and appearance control
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall provide a dockable panel that lists every layer with a visibility toggle, a colour swatch and an active-layer selector.

   KiCad has the Appearance panel (Layers tab). Altium has the View Configuration panel (Layers & Colors tab, L key) and layer tabs along the bottom of the canvas. Allegro has the Visibility pane and the Color dialog.

   Surveyed as: SRV_UI_048.

   Sources:

   - kicad:pcbnew/widgets/appearance_controls.cpp
   - https://www.altium.com/documentation/altium-designer/pcb/your-view-of-the-board
   - https://resources.pcb.cadence.com/view-all/using-the-color-dialog-window-from-within-the-allegro-pcb-editor

.. req:: Object class visibility
   :id: REQ_UI_080
   :status: proposed
   :priority: must
   :area: UI
   :subarea: Layer and appearance control
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall let the user show or hide each object class independently of layers, including tracks, vias, pad objects by side, zones, text, reference and value fields, footprints by side, ratsnest, DRC markers and images.

   KiCad Appearance panel has an "Objects" tab. Altium View Options tab has object visibility. Allegro Color dialog has subclasses per class.

   Surveyed as: SRV_UI_049.

   Sources:

   - kicad:pcbnew/widgets/appearance_controls.cpp
   - https://www.altium.com/documentation/altium-designer/pcb/your-view-of-the-board

.. req:: Direct active layer hotkeys
   :id: REQ_UI_081
   :status: proposed
   :priority: must
   :area: UI
   :subarea: Layer and appearance control
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall make a named layer the active layer when the user presses the hotkey assigned to it, including top, bottom and each inner layer.

   KiCad has 'layerTop', 'layerInner1..30' and 'layerBottom'. Altium uses numpad keys and Ctrl+Shift+wheel.

   Surveyed as: SRV_UI_050.

   Sources:

   - kicad:pcbnew/tools/pcb_actions.cpp
   - https://www.altium.com/documentation/altium-designer/pcb/board-insight-system

.. req:: Relative active layer switching
   :id: REQ_UI_082
   :status: proposed
   :priority: must
   :area: UI
   :subarea: Layer and appearance control
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall provide commands that make the next layer, the previous layer or the other layer of the current layer pair the active layer.

   KiCad has 'layerNext', 'layerPrev', 'layerToggle' and 'layerPairPresetCycle'. Altium uses numpad +, - and \*.

   Surveyed as: SRV_UI_050.

   Sources:

   - kicad:pcbnew/tools/pcb_actions.cpp
   - https://www.altium.com/documentation/altium-designer/pcb/board-insight-system

.. req:: Layer visibility presets
   :id: REQ_UI_083
   :status: proposed
   :priority: must
   :area: UI
   :subarea: Layer and appearance control
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall provide built-in and user-defined named presets that store layer and object visibility and can be applied from a list.

   KiCad has built-in presets ("All Layers", "All Copper Layers", "Inner Copper Layers", "Front Layers", "Back Layers" and the assembly views) and user presets. Altium has Layer Sets (Design > Manage Layer Sets). Allegro has saved Views in the Visibility pane.

   Surveyed as: SRV_UI_051.

   Sources:

   - kicad:pcbnew/widgets/appearance_controls.cpp
   - https://www.altium.com/documentation/altium-designer/pcb/your-view-of-the-board

.. req:: Preset switching hotkeys
   :id: REQ_UI_084
   :status: proposed
   :priority: must
   :area: UI
   :subarea: Layer and appearance control
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall apply a layer visibility preset when the user presses the hotkey assigned to that preset.

   KiCad also cycles user presets in most-recently-used order.

   Surveyed as: SRV_UI_051.

   Sources:

   - kicad:pcbnew/widgets/appearance_controls.cpp
   - https://www.altium.com/documentation/altium-designer/pcb/your-view-of-the-board

.. req:: Preset import and export
   :id: REQ_UI_085
   :status: proposed
   :priority: must
   :area: UI
   :subarea: Layer and appearance control
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall import and export layer visibility presets as files.

   Altium Layer Sets import and export as .layerset files.

   Surveyed as: SRV_UI_051.

   Sources:

   - kicad:pcbnew/widgets/appearance_controls.cpp
   - https://www.altium.com/documentation/altium-designer/pcb/your-view-of-the-board

.. req:: Save view configuration file
   :id: REQ_UI_086
   :status: proposed
   :priority: should
   :area: UI
   :subarea: Layer and appearance control
   :kicad: partial
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall save the full set of layer colours and visibilities to a named configuration file.

   Altium saves view configurations as .config_complex files covering both 2D and 3D. KiCad stores colour themes separately from presets. Allegro can save Views and color files.

   Surveyed as: SRV_UI_052.

   Sources:

   - https://www.altium.com/documentation/altium-designer/pcb/your-view-of-the-board
   - kicad:common/settings

.. req:: Load view configuration file
   :id: REQ_UI_087
   :status: proposed
   :priority: should
   :area: UI
   :subarea: Layer and appearance control
   :kicad: partial
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall load a view configuration file into any board.

   Altium loads .config_complex files into other designs.

   Surveyed as: SRV_UI_052.

   Sources:

   - https://www.altium.com/documentation/altium-designer/pcb/your-view-of-the-board
   - kicad:common/settings

.. req:: Built-in colour themes
   :id: REQ_UI_088
   :status: proposed
   :priority: must
   :area: UI
   :subarea: Layer and appearance control
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall provide a light colour theme and a dark colour theme for the canvas.

   KiCad has colour themes in Preferences > PCB Editor > Colors. Allegro has color files and a background colour setting in the Color dialog.

   Surveyed as: SRV_UI_053.

   Sources:

   - kicad:pcbnew/dialogs/panel_pcbnew_color_settings.cpp
   - kicad:common/dialogs/panel_color_settings.cpp

.. req:: User-defined colour themes
   :id: REQ_UI_089
   :status: proposed
   :priority: must
   :area: UI
   :subarea: Layer and appearance control
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall let the user create and edit colour themes.

   KiCad stores themes as JSON. Altium has layer colour configurations.

   Surveyed as: SRV_UI_053.

   Sources:

   - kicad:pcbnew/dialogs/panel_pcbnew_color_settings.cpp
   - kicad:common/dialogs/panel_color_settings.cpp

.. req:: Colour theme import and export
   :id: REQ_UI_090
   :status: proposed
   :priority: must
   :area: UI
   :subarea: Layer and appearance control
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall import and export colour themes as files.

   KiCad themes are JSON files that users can share.

   Surveyed as: SRV_UI_053.

   Sources:

   - kicad:pcbnew/dialogs/panel_pcbnew_color_settings.cpp
   - kicad:common/dialogs/panel_color_settings.cpp

.. req:: Application light and dark theme
   :id: REQ_UI_091
   :status: proposed
   :priority: should
   :area: UI
   :subarea: Layer and appearance control
   :kicad: yes
   :altium: yes
   :orcad: unknown
   :allegro: unknown
   :ticad: unassessed

   ticad shall render its window chrome and icons in the system light or dark theme unless the user overrides the choice.

   KiCad has "Icon theme: Light/Dark/Automatically choose" and "App theme".

   Surveyed as: SRV_UI_054.

   Sources:

   - kicad:common/dialogs/panel_common_settings_base.cpp

.. req:: Layer names in the layer panel
   :id: REQ_UI_092
   :status: proposed
   :priority: must
   :area: UI
   :subarea: Layer and appearance control
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall show the user-defined layer names in the layer panel.

   KiCad uses user layer names from Board Setup. Altium lets the user double-click a layer tab name to open the Edit Layer dialog.

   Surveyed as: SRV_UI_055.

   Sources:

   - kicad:pcbnew/widgets/appearance_controls.cpp
   - https://www.altium.com/documentation/altium-designer/pcb/your-view-of-the-board

.. req:: Layer type and side indication
   :id: REQ_UI_093
   :status: proposed
   :priority: must
   :area: UI
   :subarea: Layer and appearance control
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall indicate the type and side of each layer in the layer panel.

   Origin requirement: indicate the layer type and side in the panel.

   Surveyed as: SRV_UI_055.

   Sources:

   - kicad:pcbnew/widgets/appearance_controls.cpp
   - https://www.altium.com/documentation/altium-designer/pcb/your-view-of-the-board

.. req:: System item colours
   :id: REQ_UI_094
   :status: proposed
   :priority: must
   :area: UI
   :subarea: Layer and appearance control
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall let the user set the colours of system items, including background, grid, cursor, selection, highlight, DRC markers, ratsnest and origin.

   KiCad colour theme has entries for every GAL layer. Altium Layers & Colors tab has "System Colors".

   Surveyed as: SRV_UI_056.

   Sources:

   - kicad:pcbnew/dialogs/panel_pcbnew_color_settings.cpp
   - https://www.altium.com/documentation/altium-designer/pcb/your-view-of-the-board

Net and connectivity display
----------------------------

.. req:: Ratsnest display toggle
   :id: REQ_UI_095
   :status: proposed
   :priority: must
   :area: UI
   :subarea: Net and connectivity display
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall show or hide the ratsnest when the user runs the ratsnest toggle command.

   KiCad has 'showRatsnest' and 'ratsnestModeCycle'. Allegro uses Display > Show/Blank Rats.

   Surveyed as: SRV_UI_057.

   Sources:

   - kicad:pcbnew/tools/pcb_actions.cpp
   - kicad:pcbnew/dialogs/panel_display_options_base.cpp
   - kicad:pcbnew/widgets/appearance_controls.cpp

.. req:: Ratsnest line style
   :id: REQ_UI_096
   :status: proposed
   :priority: must
   :area: UI
   :subarea: Net and connectivity display
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall draw ratsnest lines straight or curved, at a line thickness the user sets.

   KiCad has 'ratsnestLineMode', "Show ratsnest with curved lines" and "Ratsnest line thickness".

   Surveyed as: SRV_UI_057.

   Sources:

   - kicad:pcbnew/tools/pcb_actions.cpp
   - kicad:pcbnew/dialogs/panel_display_options_base.cpp

.. req:: Per-net ratsnest visibility
   :id: REQ_UI_097
   :status: proposed
   :priority: must
   :area: UI
   :subarea: Net and connectivity display
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall let the user hide and show the ratsnest of selected nets and net classes.

   KiCad has the 'hideNet' and 'showNet' actions and per-net and per-netclass visibility in the Appearance Nets tab. Altium shows connection lines per net in the PCB panel.

   Surveyed as: SRV_UI_057, SRV_UI_061.

   Sources:

   - kicad:pcbnew/tools/pcb_actions.cpp
   - kicad:pcbnew/widgets/appearance_controls.cpp

.. req:: Dynamic ratsnest during move
   :id: REQ_UI_098
   :status: proposed
   :priority: must
   :area: UI
   :subarea: Net and connectivity display
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall draw live ratsnest lines from the moved items to their nearest connection points while objects are moved.

   KiCad has dynamic ratsnest during move, 'localRatsnestTool' and 'hideDynamicRatsnest'. Altium and Allegro show live connections during moves.

   Surveyed as: SRV_UI_058.

   Sources:

   - kicad:pcbnew/tools/pcb_actions.cpp

.. req:: Ratsnest layer colouring
   :id: REQ_UI_099
   :status: proposed
   :priority: could
   :area: UI
   :subarea: Net and connectivity display
   :kicad: no
   :altium: yes
   :orcad: unknown
   :allegro: unknown
   :ticad: unassessed

   ticad shall optionally colour each ratsnest line by the layers on which it starts and ends.

   Altium has "Use Layer Colors for Connection Drawing", which blends the start and end layer colours along each connection.

   Surveyed as: SRV_UI_059.

   Sources:

   - https://www.altium.com/documentation/altium-designer/pcb/your-view-of-the-board

.. req:: Net and net class colouring
   :id: REQ_UI_100
   :status: proposed
   :priority: must
   :area: UI
   :subarea: Net and connectivity display
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall let the user assign a colour to a net or net class and apply it to the ratsnest only, to the ratsnest and copper, or not at all.

   KiCad has 'netColorMode' (all, ratsnest only, off) and net and netclass colours in the Appearance Nets tab. Altium applies net colours with Net Color Override (F5) in a solid or pattern style. Allegro uses Display > Assign Color with custom colours and patterns.

   Surveyed as: SRV_UI_060, SRV_UI_078.

   Sources:

   - kicad:pcbnew/tools/pcb_actions.cpp
   - https://www.altium.com/documentation/altium-designer/pcb/your-view-of-the-board
   - https://community.cadence.com/cadence_blogs_8/b/pcb/posts/easier-design-work-through-colors-patterns-and-visibility
   - kicad:pcbnew/widgets/appearance_controls.cpp

.. req:: Persistent net colours and patterns
   :id: REQ_UI_101
   :status: proposed
   :priority: should
   :area: UI
   :subarea: Net and connectivity display
   :kicad: partial
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall keep user-assigned net colours and patterns after the board is closed and reopened.

   Allegro Assign Color with patterns persists in the database, and Altium net colour overrides persist. KiCad persists net colours, but its highlight is transient.

   Surveyed as: SRV_UI_078.

   Sources:

   - https://community.cadence.com/cadence_blogs_8/b/pcb/posts/easier-design-work-through-colors-patterns-and-visibility
   - kicad:pcbnew/widgets/appearance_controls.cpp

.. req:: Net statistics panel
   :id: REQ_UI_102
   :status: proposed
   :priority: must
   :area: UI
   :subarea: Net and connectivity display
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall provide a panel that lists, for each net, the pad count, via count, unrouted connection count, routed length per layer, signal delay and die length.

   KiCad has the Net Inspector ('showNetInspector'). Altium PCB panel has a Nets mode with xSignals and differential pair editors. Allegro uses Constraint Manager worksheets and reports.

   Surveyed as: SRV_UI_062, SRV_RTE_125, SRV_RUL_135.

   Sources:

   - kicad:pcbnew/widgets/pcb_net_inspector_panel.cpp
   - https://www.altium.com/documentation/altium-designer/pcb/pcb-panel
   - kicad:pcbnew/tools/pcb_actions.cpp
   - https://www.altium.com/documentation/altium-designer/managing-xsignals

.. req:: Net panel sorting, filtering and grouping
   :id: REQ_UI_103
   :status: proposed
   :priority: must
   :area: UI
   :subarea: Net and connectivity display
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall let the user sort, filter and group the rows of the net statistics panel by any column.

   KiCad Net Inspector offers sorting, filtering and grouping.

   Surveyed as: SRV_UI_062, SRV_RTE_125.

   Sources:

   - kicad:pcbnew/widgets/pcb_net_inspector_panel.cpp
   - https://www.altium.com/documentation/altium-designer/pcb/pcb-panel
   - kicad:pcbnew/tools/pcb_actions.cpp
   - https://www.altium.com/documentation/altium-designer/managing-xsignals

.. req:: Unrouted connection list
   :id: REQ_UI_104
   :status: proposed
   :priority: should
   :area: UI
   :subarea: Net and connectivity display
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall list the unrouted connections with their count.

   KiCad search pane has a Ratsnest tab. Altium PCB panel and Board Report show routing completion.

   Surveyed as: SRV_UI_063, SRV_RTE_124.

   Sources:

   - kicad:pcbnew/widgets/search_handlers.h
   - kicad:pcbnew/tools/pcb_actions.cpp

.. req:: Next unrouted connection navigation
   :id: REQ_UI_105
   :status: proposed
   :priority: should
   :area: UI
   :subarea: Net and connectivity display
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall move the view to the next unrouted connection when the user runs the next-unrouted command.

   Origin requirement: step through unrouted connections.

   Surveyed as: SRV_UI_063, SRV_RTE_124.

   Sources:

   - kicad:pcbnew/widgets/search_handlers.h
   - kicad:pcbnew/tools/pcb_actions.cpp

.. req:: Select all unconnected items
   :id: REQ_UI_106
   :status: proposed
   :priority: should
   :area: UI
   :subarea: Net and connectivity display
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall select every unconnected item when the user runs the select-unconnected command.

   KiCad has 'SelectUnconnected' and 'GrabUnconnected'.

   Surveyed as: SRV_UI_063, SRV_RTE_124.

   Sources:

   - kicad:pcbnew/widgets/search_handlers.h
   - kicad:pcbnew/tools/pcb_actions.cpp

Selection
---------

.. req:: Click selection
   :id: REQ_UI_107
   :status: proposed
   :priority: must
   :area: UI
   :subarea: Selection
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall select the most likely object under the cursor when the user clicks.

   KiCad uses a heuristic, 'guessSelectionCandidates'. Allegro uses Find filter priorities.

   Surveyed as: SRV_UI_064.

   Sources:

   - kicad:pcbnew/tools/pcb_selection_tool.h
   - https://www.altium.com/documentation/altium-designer/pcb/board-insight-system

.. req:: Selection disambiguation list
   :id: REQ_UI_108
   :status: proposed
   :priority: must
   :area: UI
   :subarea: Selection
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall offer a list of the overlapping candidates, with a hover preview of each, when more than one object lies under the click.

   KiCad has a "Clarify selection" menu ('selectionMenu', also on long click). Altium shows a Visual Pick List on double-click. Allegro cycles candidates with Tab.

   Surveyed as: SRV_UI_064.

   Sources:

   - kicad:pcbnew/tools/pcb_selection_tool.h
   - https://www.altium.com/documentation/altium-designer/pcb/board-insight-system

.. req:: Selection modifier keys
   :id: REQ_UI_109
   :status: proposed
   :priority: must
   :area: UI
   :subarea: Selection
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall let the user assign modifier keys for adding to, removing from and toggling the selection.

   KiCad "Left Click Mouse Commands" configure the Shift, Ctrl, Alt and Ctrl+Shift actions. Altium uses Shift+Click.

   Surveyed as: SRV_UI_065.

   Sources:

   - kicad:pcbnew/dialogs/panel_edit_options_base.cpp
   - https://www.altium.com/documentation/altium-designer/shortcut-keys/pcb-editors

.. req:: Window and crossing rectangle selection
   :id: REQ_UI_110
   :status: proposed
   :priority: must
   :area: UI
   :subarea: Selection
   :kicad: yes
   :altium: yes
   :orcad: partial
   :allegro: partial
   :ticad: unassessed

   ticad shall select the objects enclosed by a left-to-right drag rectangle and the objects touched by a right-to-left drag rectangle.

   KiCad has 'selectSetRect', with drag direction setting enclosed or crossing mode. Altium selects inside on left-to-right drags and touching on right-to-left drags.

   Surveyed as: SRV_UI_066.

   Sources:

   - kicad:common/tool/actions.cpp
   - https://www.altium.com/documentation/altium-designer/shortcut-keys/pcb-editors
   - https://altium.com/documentation/altium-designer/editing-multiple-design-objects

.. req:: Lasso selection
   :id: REQ_UI_111
   :status: proposed
   :priority: must
   :area: UI
   :subarea: Selection
   :kicad: yes
   :altium: yes
   :orcad: partial
   :allegro: partial
   :ticad: unassessed

   ticad shall select the objects enclosed by a freehand lasso the user draws.

   KiCad has 'selectSetLasso'. Altium has Edit > Select > Lasso Select. OrCAD X and Allegro X offer only partial equivalents.

   Surveyed as: SRV_UI_066.

   Sources:

   - kicad:common/tool/actions.cpp
   - https://www.altium.com/documentation/altium-designer/shortcut-keys/pcb-editors
   - https://altium.com/documentation/altium-designer/editing-multiple-design-objects

.. req:: Select objects crossed by a line
   :id: REQ_UI_112
   :status: proposed
   :priority: could
   :area: UI
   :subarea: Selection
   :kicad: no
   :altium: yes
   :orcad: unknown
   :allegro: unknown
   :ticad: unassessed

   ticad shall select every object crossed by a line the user draws.

   Altium has Edit > Select > Touching Line.

   Surveyed as: SRV_UI_067.

   Sources:

   - https://altium.com/documentation/altium-designer/editing-multiple-design-objects

.. req:: Select objects outside an area
   :id: REQ_UI_113
   :status: proposed
   :priority: could
   :area: UI
   :subarea: Selection
   :kicad: no
   :altium: yes
   :orcad: unknown
   :allegro: unknown
   :ticad: unassessed

   ticad shall select every object outside an area the user draws.

   Altium has Edit > Select > Outside Area.

   Surveyed as: SRV_UI_067.

   Sources:

   - https://altium.com/documentation/altium-designer/editing-multiple-design-objects

.. req:: Selection filter
   :id: REQ_UI_114
   :status: proposed
   :priority: must
   :area: UI
   :subarea: Selection
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall provide a persistent selection filter that restricts picking by object type: footprints, tracks, vias, pad objects, zones, rule areas, text, graphics, dimensions, points, locked items and other.

   KiCad Selection Filter panel has All, Locked, Footprints, Text, Tracks, Vias, Pads, Graphics, Zones, Keepouts, Dimensions, Points and Other. Altium has a Selection Filter in the Properties panel. Allegro has the Find pane, which sets what the active command can select.

   Surveyed as: SRV_UI_068.

   Sources:

   - kicad:pcbnew/widgets/panel_selection_filter_base.h
   - https://www.altium.com/documentation/altium-designer/pcb/environment-setup
   - https://community.cadence.com/cadence_technology_forums/pcb-design/f/allegro-x-pcb-editor/25683/find-filter-issue

.. req:: Narrowing an existing selection
   :id: REQ_UI_115
   :status: proposed
   :priority: should
   :area: UI
   :subarea: Selection
   :kicad: yes
   :altium: yes
   :orcad: unknown
   :allegro: unknown
   :ticad: unassessed

   ticad shall let the user narrow the current selection by object type, layer and other attributes.

   KiCad has 'FilterSelection' (DIALOG_FILTER_SELECTION). Altium does this with masking and Find Similar Objects.

   Surveyed as: SRV_UI_069.

   Sources:

   - kicad:pcbnew/dialogs/dialog_filter_selection.cpp

.. req:: Select connected copper
   :id: REQ_UI_116
   :status: proposed
   :priority: must
   :area: UI
   :subarea: Selection
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall select the copper connected to a selected item and widen the selection on each repeated command, from segment to track, to full connection, to net.

   KiCad has 'SelectConnection' ('expandConnection'), and repeated presses expand the selection. Altium uses Ctrl+H to select connected copper, and Alt+Click for a connection. Allegro selects by net in the Find pane.

   Surveyed as: SRV_UI_070, SRV_RTE_075.

   Sources:

   - kicad:pcbnew/tools/pcb_selection_tool.h
   - https://www.altium.com/documentation/altium-designer/shortcut-keys/pcb-editors
   - kicad:pcbnew/tools/pcb_actions.cpp
   - https://www.altium.com/documentation/altium-designer/pcb/routing/interactive

.. req:: Select by net
   :id: REQ_UI_117
   :status: proposed
   :priority: must
   :area: UI
   :subarea: Selection
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall select every item of the nets of the current selection, or of a net the user names.

   KiCad has 'SelectNet'. Altium has Edit > Select > Net. Allegro has Find by Name with type Net.

   Surveyed as: SRV_UI_071.

   Sources:

   - kicad:pcbnew/tools/pcb_actions.cpp

.. req:: Deselect by net
   :id: REQ_UI_118
   :status: proposed
   :priority: must
   :area: UI
   :subarea: Selection
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall deselect every item of the nets of the current selection, or of a net the user names.

   KiCad has 'DeselectNet'.

   Surveyed as: SRV_UI_071.

   Sources:

   - kicad:pcbnew/tools/pcb_actions.cpp

.. req:: Select by footprint, group or block
   :id: REQ_UI_119
   :status: proposed
   :priority: should
   :area: UI
   :subarea: Selection
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall select all items of a footprint, of a group or of a design hierarchy block.

   KiCad has 'SelectOnSheet', 'SelectSameSheet', group enter and leave and 'selectNewGroupMember'. Altium has Select > Component Connections and room selection. Allegro uses groups and Temp Group.

   Surveyed as: SRV_UI_072.

   Sources:

   - kicad:pcbnew/tools/pcb_actions.cpp
   - kicad:common/tool/actions.cpp

.. req:: Select all variants
   :id: REQ_UI_120
   :status: proposed
   :priority: should
   :area: UI
   :subarea: Selection
   :kicad: partial
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall provide commands that select all objects, all objects on the active layer and all objects inside the board outline.

   KiCad has 'selectAll' and 'unselectAll'. Altium has Ctrl+A, Ctrl+B (inside board shape), All on Layer and Free Objects.

   Surveyed as: SRV_UI_073.

   Sources:

   - kicad:common/tool/actions.cpp
   - https://www.altium.com/documentation/altium-designer/shortcut-keys/pcb-editors

.. req:: Store selection in memory slots
   :id: REQ_UI_121
   :status: proposed
   :priority: could
   :area: UI
   :subarea: Selection
   :kicad: no
   :altium: yes
   :orcad: partial
   :allegro: partial
   :ticad: unassessed

   ticad shall store the current selection in a numbered slot chosen by the user.

   Altium uses Ctrl+1..8 to store. Allegro has Temp Group, which is transient.

   Surveyed as: SRV_UI_074.

   Sources:

   - https://altium.com/documentation/altium-designer/editing-multiple-design-objects
   - https://community.cadence.com/cadence_technology_forums/pcb-design/f/allegro-x-pcb-editor/64850/how-to-assign-a-hotkey-for-temp-group-in-allegro-using-env-file

.. req:: Recall selection from memory slots
   :id: REQ_UI_122
   :status: proposed
   :priority: could
   :area: UI
   :subarea: Selection
   :kicad: no
   :altium: yes
   :orcad: partial
   :allegro: partial
   :ticad: unassessed

   ticad shall recall, add to the selection, or filter the selection by the contents of a numbered slot.

   Altium uses Alt+1..8 to recall, Shift+n to add and Shift+Ctrl+n to filter (the Selection Memory dialog).

   Surveyed as: SRV_UI_074.

   Sources:

   - https://altium.com/documentation/altium-designer/editing-multiple-design-objects
   - https://community.cadence.com/cadence_technology_forums/pcb-design/f/allegro-x-pcb-editor/64850/how-to-assign-a-hotkey-for-temp-group-in-allegro-using-env-file

.. req:: Select-then-command editing
   :id: REQ_UI_123
   :status: proposed
   :priority: should
   :area: UI
   :subarea: Selection
   :kicad: partial
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall run an editing command on the objects already selected when the user starts the command.

   KiCad mainly uses this noun-verb model. Allegro supports pre-selection with right-click commands. Altium supports both models.

   Surveyed as: SRV_UI_075.

   Sources:

   - kicad:pcbnew/tools/pcb_picker_tool.cpp

.. req:: Command-then-pick editing
   :id: REQ_UI_124
   :status: proposed
   :priority: should
   :area: UI
   :subarea: Selection
   :kicad: partial
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall let the user start an editing command and then pick the objects it acts on.

   KiCad offers this verb-noun model for some tools through the picker ('selectItemInteractively'). Allegro is traditionally verb-noun with the Find filter.

   Surveyed as: SRV_UI_075.

   Sources:

   - kicad:pcbnew/tools/pcb_picker_tool.cpp

.. req:: Left-drag mode setting
   :id: REQ_UI_125
   :status: proposed
   :priority: should
   :area: UI
   :subarea: Selection
   :kicad: yes
   :altium: yes
   :orcad: unknown
   :allegro: unknown
   :ticad: unassessed

   ticad shall let the user choose whether a left-drag starts a selection rectangle or moves the object under the cursor.

   KiCad has "Drag selected objects; otherwise draw selection rectangle" and "Track mouse-drag mode: Move / Drag (45 degree) / Drag (free angle)".

   Surveyed as: SRV_UI_076.

   Sources:

   - kicad:common/dialogs/panel_mouse_settings_base.cpp
   - kicad:pcbnew/dialogs/panel_edit_options_base.cpp

.. req:: Drag of unselected objects setting
   :id: REQ_UI_126
   :status: proposed
   :priority: should
   :area: UI
   :subarea: Selection
   :kicad: yes
   :altium: yes
   :orcad: unknown
   :allegro: unknown
   :ticad: unassessed

   ticad shall let the user choose whether dragging an unselected object moves it.

   KiCad has "Drag any object (selected or not)".

   Surveyed as: SRV_UI_076.

   Sources:

   - kicad:common/dialogs/panel_mouse_settings_base.cpp
   - kicad:pcbnew/dialogs/panel_edit_options_base.cpp

Highlighting, cross-probing and measurement
-------------------------------------------

.. req:: Net highlighting
   :id: REQ_UI_127
   :status: proposed
   :priority: must
   :area: UI
   :subarea: Highlighting, cross-probing and measurement
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall highlight the nets the user chooses and dim all other objects.

   KiCad has 'highlightNet' and 'highlightNetSelection'. Altium uses Ctrl+Click to highlight a net and Shift+Ctrl+Click to add another. Allegro uses Display > Highlight with persistent custom colours and patterns.

   Surveyed as: SRV_UI_077, SRV_RTE_120.

   Sources:

   - kicad:pcbnew/tools/pcb_actions.cpp
   - https://www.altium.com/documentation/altium-designer/pcb/board-insight-system

.. req:: Toggle last net highlight
   :id: REQ_UI_128
   :status: proposed
   :priority: must
   :area: UI
   :subarea: Highlighting, cross-probing and measurement
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall toggle the most recent net highlight on and off with one command.

   KiCad has 'toggleLastNetHighlight'.

   Surveyed as: SRV_UI_077.

   Sources:

   - kicad:pcbnew/tools/pcb_actions.cpp
   - https://www.altium.com/documentation/altium-designer/pcb/board-insight-system

.. req:: Clear net highlight
   :id: REQ_UI_129
   :status: proposed
   :priority: must
   :area: UI
   :subarea: Highlighting, cross-probing and measurement
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall clear the net highlight with one command.

   KiCad has 'clearHighlight' and "<ESC> clears net highlighting". Altium clears it by clicking free space.

   Surveyed as: SRV_UI_077.

   Sources:

   - kicad:pcbnew/tools/pcb_actions.cpp
   - https://www.altium.com/documentation/altium-designer/pcb/board-insight-system

.. req:: Filter result display modes
   :id: REQ_UI_130
   :status: proposed
   :priority: should
   :area: UI
   :subarea: Highlighting, cross-probing and measurement
   :kicad: partial
   :altium: yes
   :orcad: partial
   :allegro: partial
   :ticad: unassessed

   ticad shall display the objects that do not match a filter or query as masked (not editable), dimmed (still editable) or highlighted.

   Altium has Dimmed, Masked and Highlighted levels. KiCad high-contrast mode and net highlight dim non-matching items.

   Surveyed as: SRV_UI_079.

   Sources:

   - https://www.altium.com/documentation/altium-designer/pcb/your-view-of-the-board
   - https://www.altium.com/documentation/altium-designer/pcb/pcb-panel

.. req:: Filter mask intensity
   :id: REQ_UI_131
   :status: proposed
   :priority: should
   :area: UI
   :subarea: Highlighting, cross-probing and measurement
   :kicad: partial
   :altium: yes
   :orcad: partial
   :allegro: partial
   :ticad: unassessed

   ticad shall let the user adjust the intensity of the mask or dim applied to non-matching objects.

   Altium uses ] and [ to change the mask level.

   Surveyed as: SRV_UI_079.

   Sources:

   - https://www.altium.com/documentation/altium-designer/pcb/your-view-of-the-board
   - https://www.altium.com/documentation/altium-designer/pcb/pcb-panel

.. req:: Clear filter display
   :id: REQ_UI_132
   :status: proposed
   :priority: should
   :area: UI
   :subarea: Highlighting, cross-probing and measurement
   :kicad: partial
   :altium: yes
   :orcad: partial
   :allegro: partial
   :ticad: unassessed

   ticad shall remove the mask, dim or highlight of a filter result with one command.

   Altium uses Shift+C to clear.

   Surveyed as: SRV_UI_079.

   Sources:

   - https://www.altium.com/documentation/altium-designer/pcb/your-view-of-the-board
   - https://www.altium.com/documentation/altium-designer/pcb/pcb-panel

.. req:: Hover highlighting
   :id: REQ_UI_133
   :status: proposed
   :priority: should
   :area: UI
   :subarea: Highlighting, cross-probing and measurement
   :kicad: partial
   :altium: yes
   :orcad: partial
   :allegro: partial
   :ticad: unassessed

   ticad shall optionally highlight the object or net under the cursor before the user clicks.

   Altium has hover outline highlighting. KiCad highlights the item under the cursor in some tools (router, selection). Allegro shows datatips on hover.

   Surveyed as: SRV_UI_080.

   Sources:

   - https://www.altium.com/documentation/altium-designer/pcb/board-insight-system

.. req:: Object list under cursor
   :id: REQ_UI_134
   :status: proposed
   :priority: should
   :area: UI
   :subarea: Highlighting, cross-probing and measurement
   :kicad: partial
   :altium: yes
   :orcad: unknown
   :allegro: unknown
   :ticad: unassessed

   ticad shall open a pop-up that lists all objects under the cursor, with select, zoom and inspect actions.

   Altium uses Shift+X to browse objects. KiCad has the clarify-selection menu.

   Surveyed as: SRV_UI_081.

   Sources:

   - https://www.altium.com/documentation/altium-designer/pcb/board-insight-system
   - kicad:pcbnew/tools/pcb_actions.cpp

.. req:: Violation list under cursor
   :id: REQ_UI_135
   :status: proposed
   :priority: should
   :area: UI
   :subarea: Highlighting, cross-probing and measurement
   :kicad: partial
   :altium: yes
   :orcad: unknown
   :allegro: unknown
   :ticad: unassessed

   ticad shall open a pop-up that lists all rule violations under the cursor, with select, zoom and inspect actions.

   Altium uses Shift+V to browse violations. KiCad has "Inspect Clearance" and "Inspect Constraints".

   Surveyed as: SRV_UI_081.

   Sources:

   - https://www.altium.com/documentation/altium-designer/pcb/board-insight-system
   - kicad:pcbnew/tools/pcb_actions.cpp

.. req:: Panel selection shown on canvas
   :id: REQ_UI_136
   :status: proposed
   :priority: must
   :area: UI
   :subarea: Highlighting, cross-probing and measurement
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall select or highlight on the canvas the item that the user selects in any list panel, including nets, components, search results and DRC markers.

   KiCad search pane, Net Inspector and DRC dialog cross-select. Altium PCB panel has Select and Zoom options. External cross-probing from other tools should be served by the same mechanism through the API.

   Surveyed as: SRV_UI_082, SRV_UI_062, SRV_RTE_125, SRV_UI_090.

   Sources:

   - kicad:pcbnew/dialogs/panel_display_options_base.cpp
   - kicad:pcbnew/widgets/pcb_search_pane.cpp
   - https://www.altium.com/documentation/altium-designer/pcb/pcb-panel
   - kicad:pcbnew/widgets/pcb_net_inspector_panel.cpp
   - kicad:pcbnew/tools/pcb_actions.cpp
   - https://www.altium.com/documentation/altium-designer/managing-xsignals

.. req:: Zoom to panel selection
   :id: REQ_UI_137
   :status: proposed
   :priority: must
   :area: UI
   :subarea: Highlighting, cross-probing and measurement
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall optionally zoom the view to the item that the user selects in a list panel.

   KiCad has "Zoom to fit cross-probed items", "Center view on cross-probed items" and "Flash cross-probed selection".

   Surveyed as: SRV_UI_082.

   Sources:

   - kicad:pcbnew/dialogs/panel_display_options_base.cpp
   - kicad:pcbnew/widgets/pcb_search_pane.cpp
   - https://www.altium.com/documentation/altium-designer/pcb/pcb-panel

.. req:: Canvas selection shown in panels
   :id: REQ_UI_138
   :status: proposed
   :priority: must
   :area: UI
   :subarea: Highlighting, cross-probing and measurement
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall reflect the canvas selection in every list panel that lists the selected items.

   Origin requirement: canvas selection is reflected back in the panels.

   Surveyed as: SRV_UI_082.

   Sources:

   - kicad:pcbnew/dialogs/panel_display_options_base.cpp
   - kicad:pcbnew/widgets/pcb_search_pane.cpp
   - https://www.altium.com/documentation/altium-designer/pcb/pcb-panel

.. req:: Point-to-point measure tool
   :id: REQ_UI_139
   :status: proposed
   :priority: must
   :area: UI
   :subarea: Highlighting, cross-probing and measurement
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall provide an interactive tool that reports the distance, dx, dy and angle between two points the user picks.

   KiCad 'measureTool' draws a ruler overlay with tick marks and readouts. Altium has Reports > Measure Distance (Ctrl+M). Allegro has Display > Measure.

   Surveyed as: SRV_UI_095, SRV_BRD_136.

   Sources:

   - kicad:common/tool/actions.cpp
   - https://www.altium.com/documentation/altium-designer/shortcut-keys/pcb-editors
   - kicad:pcbnew/tools/pcb_viewer_tools.cpp

.. req:: Measure tool snapping
   :id: REQ_UI_140
   :status: proposed
   :priority: must
   :area: UI
   :subarea: Highlighting, cross-probing and measurement
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall snap the measure tool to object hotspots.

   Origin requirement: the measure tool snaps to object hotspots.

   Surveyed as: SRV_UI_095.

   Sources:

   - kicad:common/tool/actions.cpp
   - https://www.altium.com/documentation/altium-designer/shortcut-keys/pcb-editors

.. req:: Edge-to-edge measurement
   :id: REQ_UI_141
   :status: proposed
   :priority: must
   :area: UI
   :subarea: Highlighting, cross-probing and measurement
   :kicad: partial
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall report the minimum edge-to-edge distance between two selected objects, taking their copper shapes into account.

   Altium has Reports > Measure Primitives and Measure Selected Objects. Allegro Display > Measure reports air gap and edge distances. KiCad has "Inspect Clearance", which reports the required versus actual clearance.

   Surveyed as: SRV_UI_096.

   Sources:

   - kicad:pcbnew/tools/pcb_actions.cpp
   - https://www.altium.com/documentation/altium-designer/shortcut-keys/pcb-editors

.. req:: Effective rule identification
   :id: REQ_UI_142
   :status: proposed
   :priority: must
   :area: UI
   :subarea: Highlighting, cross-probing and measurement
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall identify the design rule that produced the effective clearance or constraint between selected items.

   KiCad has 'InspectClearance' and 'InspectConstraints'. Allegro has Show Element with constraint information. Altium has Browse Violations and violation details.

   Surveyed as: SRV_UI_097.

   Sources:

   - kicad:pcbnew/tools/board_inspection_tool.cpp

.. req:: Rule resolution trace
   :id: REQ_UI_143
   :status: proposed
   :priority: must
   :area: UI
   :subarea: Highlighting, cross-probing and measurement
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall show the steps by which the effective clearance or constraint was resolved.

   KiCad 'InspectConstraints' shows the rule resolution trace.

   Surveyed as: SRV_UI_097.

   Sources:

   - kicad:pcbnew/tools/board_inspection_tool.cpp

.. req:: Object information report
   :id: REQ_UI_144
   :status: proposed
   :priority: should
   :area: UI
   :subarea: Highlighting, cross-probing and measurement
   :kicad: partial
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall show a detailed text report for a selected object, covering geometry, layer, net, rule values and connectivity.

   Allegro has Show Element (Display > Element). KiCad message panel shows details of the selection. Altium uses the Properties panel and Board Insight hover.

   Surveyed as: SRV_UI_098.

   Sources:

   - kicad:common/widgets/msgpanel.cpp
   - https://www.altium.com/documentation/altium-designer/pcb/board-insight-system

.. req:: Copy object information report
   :id: REQ_UI_145
   :status: proposed
   :priority: should
   :area: UI
   :subarea: Highlighting, cross-probing and measurement
   :kicad: partial
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall copy the object information report to the clipboard as text.

   Origin requirement: the report can be copied.

   Surveyed as: SRV_UI_098.

   Sources:

   - kicad:common/widgets/msgpanel.cpp
   - https://www.altium.com/documentation/altium-designer/pcb/board-insight-system

.. req:: Canvas edge rulers
   :id: REQ_UI_146
   :status: proposed
   :priority: could
   :area: UI
   :subarea: Highlighting, cross-probing and measurement
   :kicad: no
   :altium: unknown
   :orcad: unknown
   :allegro: unknown
   :ticad: unassessed

   ticad shall display rulers along the canvas edges, graduated in the current units relative to the active origin.

   None of the surveyed tools could be confirmed to show canvas-edge rulers in the PCB editor. KiCad measure tool draws an on-canvas ruler instead.

   Surveyed as: SRV_UI_100.

   Sources:

   - kicad:common/tool/actions.cpp

Properties, search and bulk editing
-----------------------------------

.. req:: Properties panel
   :id: REQ_UI_147
   :status: proposed
   :priority: must
   :area: UI
   :subarea: Properties, search and bulk editing
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall provide a dockable panel that shows and edits the properties of the current selection.

   KiCad has the Properties panel ('showProperties'). Altium Properties panel edits all selected objects together. Allegro uses Show Element and Edit > Properties, and OrCAD X Presto has a property panel.

   Surveyed as: SRV_UI_083.

   Sources:

   - kicad:pcbnew/widgets/pcb_properties_panel.cpp
   - https://altium.com/documentation/altium-designer/editing-multiple-design-objects
   - https://resources.pcb.cadence.com/blog/2024-cadence-techtalk-introducing-orcad-x-webinar-recap

.. req:: Mixed-value multi-selection editing
   :id: REQ_UI_148
   :status: proposed
   :priority: must
   :area: UI
   :subarea: Properties, search and bulk editing
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall show a mixed-value marker for differing properties and apply an edit to every selected object when the selection holds more than one object type.

   Origin requirement: mixed-value display and editing across a multi-type selection.

   Surveyed as: SRV_UI_083.

   Sources:

   - kicad:pcbnew/widgets/pcb_properties_panel.cpp
   - https://altium.com/documentation/altium-designer/editing-multiple-design-objects
   - https://resources.pcb.cadence.com/blog/2024-cadence-techtalk-introducing-orcad-x-webinar-recap

.. req:: Board-level properties panel
   :id: REQ_UI_149
   :status: proposed
   :priority: should
   :area: UI
   :subarea: Properties, search and bulk editing
   :kicad: partial
   :altium: yes
   :orcad: unknown
   :allegro: unknown
   :ticad: unassessed

   ticad shall show board-level settings and statistics, including units, grids, size and object counts, in the properties panel when nothing is selected.

   Altium Properties panel in Board mode shows the Grid Manager, Guide Manager, units, selection filter and board information. KiCad shows board statistics in a separate dialog ('ShowBoardStatistics').

   Surveyed as: SRV_UI_084.

   Sources:

   - https://www.altium.com/documentation/altium-designer/pcb/environment-setup
   - kicad:pcbnew/tools/pcb_actions.cpp

.. req:: Find similar objects
   :id: REQ_UI_150
   :status: proposed
   :priority: must
   :area: UI
   :subarea: Properties, search and bulk editing
   :kicad: partial
   :altium: yes
   :orcad: unknown
   :allegro: partial
   :ticad: unassessed

   ticad shall select all objects whose chosen attributes are the same as, different from or any value relative to a reference object the user picks, within the whole board or the current selection.

   Altium has Find Similar Objects (Shift+F) with Any/Same/Different per attribute. KiCad has no direct equivalent: its search pane and global edit dialogs filter by net, netclass, layer and size.

   Surveyed as: SRV_UI_085.

   Sources:

   - https://altium.com/documentation/altium-designer/find-similar-objects-tools
   - kicad:pcbnew/tools/global_edit_tool.cpp

.. req:: Query expression language
   :id: REQ_UI_151
   :status: proposed
   :priority: should
   :area: UI
   :subarea: Properties, search and bulk editing
   :kicad: no
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall select and filter objects with a query expression that combines object type, layer, net, class and property comparisons using boolean logic.

   Altium has the PCB Filter panel and shares the query language with design rules. Allegro has Find by Query (since 17.2). KiCad DRC rule expressions exist but are not exposed for selection.

   Surveyed as: SRV_UI_086.

   Sources:

   - https://altium.com/documentation/altium-designer/editing-multiple-design-objects
   - https://resources.pcb.cadence.com/pcb-design-blog/find-by-query-3
   - https://community.cadence.com/cadence_blogs_8/b/pcb/posts/find-by-name-or-find-by-query

.. req:: Query builder
   :id: REQ_UI_152
   :status: proposed
   :priority: should
   :area: UI
   :subarea: Properties, search and bulk editing
   :kicad: no
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall provide a query builder that composes query expressions from menus and fields.

   Altium has the Query Helper and Builder.

   Surveyed as: SRV_UI_086.

   Sources:

   - https://altium.com/documentation/altium-designer/editing-multiple-design-objects
   - https://resources.pcb.cadence.com/pcb-design-blog/find-by-query-3
   - https://community.cadence.com/cadence_blogs_8/b/pcb/posts/find-by-name-or-find-by-query

.. req:: Saved queries and history
   :id: REQ_UI_153
   :status: proposed
   :priority: should
   :area: UI
   :subarea: Properties, search and bulk editing
   :kicad: no
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall keep a history of run queries and let the user save and reload queries.

   Allegro saves queries as .qfnd files.

   Surveyed as: SRV_UI_086.

   Sources:

   - https://altium.com/documentation/altium-designer/editing-multiple-design-objects
   - https://resources.pcb.cadence.com/pcb-design-blog/find-by-query-3
   - https://community.cadence.com/cadence_blogs_8/b/pcb/posts/find-by-name-or-find-by-query

.. req:: Object list view
   :id: REQ_UI_154
   :status: proposed
   :priority: should
   :area: UI
   :subarea: Properties, search and bulk editing
   :kicad: partial
   :altium: yes
   :orcad: unknown
   :allegro: unknown
   :ticad: unassessed

   ticad shall provide a tabular list of selected or filtered objects with sortable columns.

   Altium has the PCB List panel (View and Edit modes). KiCad search pane lists objects but is read-only.

   Surveyed as: SRV_UI_087.

   Sources:

   - https://altium.com/documentation/altium-designer/editing-multiple-design-objects
   - kicad:common/widgets/search_pane.cpp

.. req:: In-cell editing in the object list
   :id: REQ_UI_155
   :status: proposed
   :priority: should
   :area: UI
   :subarea: Properties, search and bulk editing
   :kicad: partial
   :altium: yes
   :orcad: unknown
   :allegro: unknown
   :ticad: unassessed

   ticad shall let the user edit property values in the cells of the object list.

   Altium PCB List panel edits cells directly, with Smart Grid Insert.

   Surveyed as: SRV_UI_087.

   Sources:

   - https://altium.com/documentation/altium-designer/editing-multiple-design-objects
   - kicad:common/widgets/search_pane.cpp

.. req:: Spreadsheet copy and paste
   :id: REQ_UI_156
   :status: proposed
   :priority: should
   :area: UI
   :subarea: Properties, search and bulk editing
   :kicad: partial
   :altium: yes
   :orcad: unknown
   :allegro: unknown
   :ticad: unassessed

   ticad shall copy object list rows to the clipboard and paste cell values from it.

   Altium offers Copy with Header and Smart Grid Paste (Shift+Ctrl+V).

   Surveyed as: SRV_UI_087.

   Sources:

   - https://altium.com/documentation/altium-designer/editing-multiple-design-objects
   - kicad:common/widgets/search_pane.cpp

.. req:: Relative expressions in bulk edits
   :id: REQ_UI_157
   :status: proposed
   :priority: could
   :area: UI
   :subarea: Properties, search and bulk editing
   :kicad: no
   :altium: yes
   :orcad: unknown
   :allegro: unknown
   :ticad: unassessed

   ticad shall accept relative expressions such as "current value + 0.1 mm" when the user edits a property across a selection.

   Altium uses '! + 15' syntax and Smart Edit (Formula tab).

   Surveyed as: SRV_UI_088.

   Sources:

   - https://altium.com/documentation/altium-designer/editing-multiple-design-objects

.. req:: Find-and-replace patterns in bulk edits
   :id: REQ_UI_158
   :status: proposed
   :priority: could
   :area: UI
   :subarea: Properties, search and bulk editing
   :kicad: no
   :altium: yes
   :orcad: unknown
   :allegro: unknown
   :ticad: unassessed

   ticad shall apply string find-and-replace patterns to a text property across a selection.

   Altium uses '{old=new}' syntax and Smart Edit (Batch Replace tab).

   Surveyed as: SRV_UI_088.

   Sources:

   - https://altium.com/documentation/altium-designer/editing-multiple-design-objects

.. req:: Global edit of tracks and vias
   :id: REQ_UI_159
   :status: proposed
   :priority: must
   :area: UI
   :subarea: Properties, search and bulk editing
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall edit the properties of all tracks and vias in a scope the user selects by net, net class, layer or selection.

   KiCad has 'editTracksAndVias', 'editTeardrops', 'globalDeletions' and 'swapLayers'. Altium uses Find Similar with the Properties panel. Allegro has Edit > Change.

   Surveyed as: SRV_UI_089.

   Sources:

   - kicad:pcbnew/tools/pcb_actions.cpp
   - kicad:pcbnew/tools/global_edit_tool.cpp

.. req:: Global edit of text and graphics
   :id: REQ_UI_160
   :status: proposed
   :priority: must
   :area: UI
   :subarea: Properties, search and bulk editing
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall edit the properties of all text and graphic items in a scope the user selects by layer or selection.

   KiCad has 'editTextAndGraphics'.

   Surveyed as: SRV_UI_089.

   Sources:

   - kicad:pcbnew/tools/pcb_actions.cpp
   - kicad:pcbnew/tools/global_edit_tool.cpp

.. req:: Global footprint update
   :id: REQ_UI_161
   :status: proposed
   :priority: must
   :area: UI
   :subarea: Properties, search and bulk editing
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall update or change the footprints of all components that match a footprint filter the user sets.

   KiCad has 'updateFootprints' and 'changeFootprints'. Allegro has global property editing.

   Surveyed as: SRV_UI_089.

   Sources:

   - kicad:pcbnew/tools/pcb_actions.cpp
   - kicad:pcbnew/tools/global_edit_tool.cpp

.. req:: Search pane tabs
   :id: REQ_UI_162
   :status: proposed
   :priority: must
   :area: UI
   :subarea: Properties, search and bulk editing
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall provide a search pane with a tab for each of footprints, nets, text, zones, groups, drills and ratsnest.

   KiCad Search panel ('common.Interactive.search') has handlers for FOOTPRINT, ZONE, TEXT, GROUP, NETS, RATSNEST and DRILL. Altium uses the PCB panel browse modes. OrCAD X Presto has a "search table" linked to the visibility and property panels.

   Surveyed as: SRV_UI_090.

   Sources:

   - kicad:pcbnew/widgets/search_handlers.h
   - https://www.altium.com/documentation/altium-designer/pcb/pcb-panel
   - https://resources.pcb.cadence.com/blog/2024-cadence-techtalk-introducing-orcad-x-webinar-recap

.. req:: Search pane live filtering
   :id: REQ_UI_163
   :status: proposed
   :priority: must
   :area: UI
   :subarea: Properties, search and bulk editing
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall filter the rows of the search pane as the user types text.

   Origin requirement: live filtering by text.

   Surveyed as: SRV_UI_090.

   Sources:

   - kicad:pcbnew/widgets/search_handlers.h
   - https://www.altium.com/documentation/altium-designer/pcb/pcb-panel
   - https://resources.pcb.cadence.com/blog/2024-cadence-techtalk-introducing-orcad-x-webinar-recap

.. req:: Text find
   :id: REQ_UI_164
   :status: proposed
   :priority: must
   :area: UI
   :subarea: Properties, search and bulk editing
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall find text in reference designators, values, fields and free text and step through the matches.

   KiCad has 'find', 'findNext' and 'findPrevious'. Allegro has Find by Name. Altium has Find Text.

   Surveyed as: SRV_UI_091.

   Sources:

   - kicad:common/tool/actions.cpp
   - kicad:pcbnew/dialogs/dialog_find.cpp

.. req:: Text replace
   :id: REQ_UI_165
   :status: proposed
   :priority: must
   :area: UI
   :subarea: Properties, search and bulk editing
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall replace the text of the current match, or of all matches, with replacement text the user types.

   KiCad has 'findAndReplace', 'replaceAndFindNext' and 'replaceAll'. Altium has Replace.

   Surveyed as: SRV_UI_091.

   Sources:

   - kicad:common/tool/actions.cpp
   - kicad:pcbnew/dialogs/dialog_find.cpp

.. req:: Copy and paste between boards
   :id: REQ_UI_166
   :status: proposed
   :priority: must
   :area: UI
   :subarea: Properties, search and bulk editing
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall copy objects from one board and paste them into another board or editor instance.

   KiCad has 'copy', 'paste', 'duplicate' and copy or move with a reference point. Allegro has Copy/Paste between layouts.

   Surveyed as: SRV_UI_092.

   Sources:

   - kicad:common/tool/actions.cpp
   - kicad:pcbnew/tools/pcb_actions.cpp
   - https://resources.pcb.cadence.com/blog/whats-new-in-allegro-x

.. req:: Paste special options
   :id: REQ_UI_167
   :status: proposed
   :priority: must
   :area: UI
   :subarea: Properties, search and bulk editing
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall let the user choose, when pasting, whether to keep or reset reference designators and nets.

   KiCad has 'pasteSpecial'. Altium has Paste Special.

   Surveyed as: SRV_UI_092.

   Sources:

   - kicad:common/tool/actions.cpp
   - kicad:pcbnew/tools/pcb_actions.cpp
   - https://resources.pcb.cadence.com/blog/whats-new-in-allegro-x

.. req:: Copy object data as text
   :id: REQ_UI_168
   :status: proposed
   :priority: must
   :area: UI
   :subarea: Properties, search and bulk editing
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall copy the data of selected objects to the clipboard as text.

   KiCad has 'copyAsText'.

   Surveyed as: SRV_UI_092.

   Sources:

   - kicad:common/tool/actions.cpp
   - kicad:pcbnew/tools/pcb_actions.cpp
   - https://resources.pcb.cadence.com/blog/whats-new-in-allegro-x

.. req:: Object locking
   :id: REQ_UI_169
   :status: proposed
   :priority: must
   :area: UI
   :subarea: Properties, search and bulk editing
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall let the user lock objects against editing and unlock them.

   KiCad has 'toggleLock', 'lock' and 'unlock'. Altium has a Locked property. Allegro uses Fix/Unfix.

   Surveyed as: SRV_UI_093.

   Sources:

   - kicad:pcbnew/tools/pcb_actions.cpp
   - kicad:pcbnew/widgets/panel_selection_filter_base.h

.. req:: Locked object selectability
   :id: REQ_UI_170
   :status: proposed
   :priority: must
   :area: UI
   :subarea: Properties, search and bulk editing
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall let the user choose whether locked objects can be selected.

   KiCad has "Locked items" in the selection filter. Altium can optionally protect locked objects.

   Surveyed as: SRV_UI_093.

   Sources:

   - kicad:pcbnew/tools/pcb_actions.cpp
   - kicad:pcbnew/widgets/panel_selection_filter_base.h

.. req:: Object grouping
   :id: REQ_UI_171
   :status: proposed
   :priority: must
   :area: UI
   :subarea: Properties, search and bulk editing
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall let the user group objects so that they select and move together.

   KiCad has 'group', 'addToGroup', 'removeFromGroup' and 'groupProperties'. Altium has unions. Allegro has groups and Temp Group.

   Surveyed as: SRV_UI_094.

   Sources:

   - kicad:common/tool/actions.cpp
   - https://www.altium.com/documentation/altium-designer/pcb/pcb-panel

.. req:: Ungrouping
   :id: REQ_UI_173
   :status: proposed
   :priority: must
   :area: UI
   :subarea: Properties, search and bulk editing
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall let the user dissolve a group into its member objects.

   KiCad has 'ungroup'.

   Surveyed as: SRV_UI_094.

   Sources:

   - kicad:common/tool/actions.cpp
   - https://www.altium.com/documentation/altium-designer/pcb/pcb-panel

Undo, history and recovery
--------------------------

.. req:: Undo and redo
   :id: REQ_UI_174
   :status: proposed
   :priority: must
   :area: UI
   :subarea: Undo, history and recovery
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall undo and redo every design change.

   KiCad has 'undo' and 'redo' with commit-based changes. Altium has Ctrl+Z / Ctrl+Y. Allegro has multi-level undo and redo.

   Surveyed as: SRV_UI_101.

   Sources:

   - kicad:common/tool/actions.cpp
   - https://www.altium.com/documentation/altium-designer/shortcut-keys/pcb-editors

.. req:: Undo depth setting
   :id: REQ_UI_175
   :status: proposed
   :priority: must
   :area: UI
   :subarea: Undo, history and recovery
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall let the user set the number of undo steps retained.

   Altium has an undo stack size preference.

   Surveyed as: SRV_UI_101.

   Sources:

   - kicad:common/tool/actions.cpp
   - https://www.altium.com/documentation/altium-designer/shortcut-keys/pcb-editors

.. req:: Atomic undo steps
   :id: REQ_UI_176
   :status: proposed
   :priority: must
   :area: UI
   :subarea: Undo, history and recovery
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall undo each user operation as a single step.

   KiCad groups changes in one commit (BOARD_COMMIT).

   Surveyed as: SRV_UI_101.

   Sources:

   - kicad:common/tool/actions.cpp
   - https://www.altium.com/documentation/altium-designer/shortcut-keys/pcb-editors

.. req:: Undo history list
   :id: REQ_UI_177
   :status: proposed
   :priority: could
   :area: UI
   :subarea: Undo, history and recovery
   :kicad: no
   :altium: unknown
   :orcad: unknown
   :allegro: unknown
   :ticad: unassessed

   ticad shall show the undo history as a list.

   None of the surveyed tools could be confirmed to have an undo-history panel. Both undo and redo stacks exist, but only step by step.

   Surveyed as: SRV_UI_102.

   Sources:

   - kicad:common/tool/actions.cpp

.. req:: Jump to earlier undo state
   :id: REQ_UI_178
   :status: proposed
   :priority: could
   :area: UI
   :subarea: Undo, history and recovery
   :kicad: no
   :altium: unknown
   :orcad: unknown
   :allegro: unknown
   :ticad: unassessed

   ticad shall return the board to the state at any entry the user picks in the undo history list.

   Origin requirement: jump back to any earlier state.

   Surveyed as: SRV_UI_102.

   Sources:

   - kicad:common/tool/actions.cpp

.. req:: Undo of in-progress steps
   :id: REQ_UI_179
   :status: proposed
   :priority: must
   :area: UI
   :subarea: Undo, history and recovery
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall remove the last point or segment of a multi-step operation without cancelling the operation.

   KiCad has 'deleteLastPoint' and the router 'UndoLastSegment'. Allegro uses Oops. Altium uses Backspace during placement.

   Surveyed as: SRV_UI_103.

   Sources:

   - kicad:pcbnew/tools/pcb_actions.cpp

.. req:: Autosave
   :id: REQ_UI_180
   :status: proposed
   :priority: must
   :area: UI
   :subarea: Undo, history and recovery
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall save recovery copies at a user-set interval without overwriting the board file.

   KiCad has autosave recovery files and 'rescueAutosave'. Altium auto-saves every N minutes with a number of versions. Allegro has the 'autosave' and 'autosave_time' environment settings.

   Surveyed as: SRV_UI_104.

   Sources:

   - kicad:include/settings/common_settings.h
   - kicad:pcbnew/tools/pcb_actions.cpp

.. req:: Crash recovery
   :id: REQ_UI_181
   :status: proposed
   :priority: must
   :area: UI
   :subarea: Undo, history and recovery
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall offer to restore recovery data when the user opens a board after an abnormal exit.

   KiCad offers rescue from autosave files. Allegro keeps a journal (.jrl) and offers database recovery (DBDoctor). Altium restores from backup.

   Surveyed as: SRV_UI_105.

   Sources:

   - kicad:pcbnew/tools/pcb_actions.cpp

.. req:: Local version history
   :id: REQ_UI_182
   :status: proposed
   :priority: should
   :area: UI
   :subarea: Undo, history and recovery
   :kicad: yes
   :altium: yes
   :orcad: unknown
   :allegro: unknown
   :ticad: unassessed

   ticad shall keep a timestamped local history of saved board versions without a version-control system.

   KiCad has LOCAL_HISTORY, which is git-backed, and zip project backups with a maximum total size. Altium has local history in the Storage Manager.

   Surveyed as: SRV_UI_106.

   Sources:

   - kicad:include/local_history.h
   - kicad:kicad/local_history_pane.cpp
   - kicad:common/dialogs/panel_common_settings_base.cpp

.. req:: Autosaved versions in history
   :id: REQ_UI_183
   :status: proposed
   :priority: should
   :area: UI
   :subarea: Undo, history and recovery
   :kicad: yes
   :altium: yes
   :orcad: unknown
   :allegro: unknown
   :ticad: unassessed

   ticad shall optionally add autosaved versions to the local version history.

   KiCad backup settings decide whether autosave commits to the local history.

   Surveyed as: SRV_UI_106.

   Sources:

   - kicad:include/local_history.h
   - kicad:kicad/local_history_pane.cpp
   - kicad:common/dialogs/panel_common_settings_base.cpp

.. req:: Version history browsing
   :id: REQ_UI_184
   :status: proposed
   :priority: should
   :area: UI
   :subarea: Undo, history and recovery
   :kicad: yes
   :altium: yes
   :orcad: unknown
   :allegro: unknown
   :ticad: unassessed

   ticad shall let the user browse the local version history by timestamp.

   KiCad has the local history pane.

   Surveyed as: SRV_UI_106.

   Sources:

   - kicad:include/local_history.h
   - kicad:kicad/local_history_pane.cpp
   - kicad:common/dialogs/panel_common_settings_base.cpp

.. req:: Version history restore
   :id: REQ_UI_185
   :status: proposed
   :priority: should
   :area: UI
   :subarea: Undo, history and recovery
   :kicad: yes
   :altium: yes
   :orcad: unknown
   :allegro: unknown
   :ticad: unassessed

   ticad shall restore the board to a version the user picks in the local version history.

   KiCad has DIALOG_RESTORE_LOCAL_HISTORY.

   Surveyed as: SRV_UI_106.

   Sources:

   - kicad:include/local_history.h
   - kicad:kicad/local_history_pane.cpp
   - kicad:common/dialogs/panel_common_settings_base.cpp

.. req:: Revert to saved
   :id: REQ_UI_186
   :status: proposed
   :priority: must
   :area: UI
   :subarea: Undo, history and recovery
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall discard unsaved changes and reload the last saved file when the user runs the revert command.

   KiCad has 'common.Control.revert'. Altium has File > Revert.

   Surveyed as: SRV_UI_107.

   Sources:

   - kicad:common/tool/actions.cpp

.. req:: Board integrity check
   :id: REQ_UI_187
   :status: proposed
   :priority: should
   :area: UI
   :subarea: Undo, history and recovery
   :kicad: yes
   :altium: unknown
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall check the board database for inconsistencies such as duplicate IDs and orphaned items.

   KiCad has 'repairBoard'. Allegro has DBDoctor (Tools > Database Check).

   Surveyed as: SRV_UI_108.

   Sources:

   - kicad:pcbnew/tools/pcb_actions.cpp

.. req:: Board integrity repair
   :id: REQ_UI_188
   :status: proposed
   :priority: should
   :area: UI
   :subarea: Undo, history and recovery
   :kicad: yes
   :altium: unknown
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall repair the inconsistencies found by the board integrity check.

   KiCad 'repairBoard' fixes the inconsistencies it finds.

   Surveyed as: SRV_UI_108.

   Sources:

   - kicad:pcbnew/tools/pcb_actions.cpp

Workspace, commands and preferences
-----------------------------------

.. req:: Dockable panels
   :id: REQ_UI_189
   :status: proposed
   :priority: must
   :area: UI
   :subarea: Workspace, commands and preferences
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall let the user dock, float, tab and hide every auxiliary panel.

   KiCad uses wxAUI. Altium docks panels through the Panels button. OrCAD X Presto has floating panels and condensed menus.

   Surveyed as: SRV_UI_109.

   Sources:

   - kicad:common/widgets/aui_json_serializer.cpp
   - https://resources.pcb.cadence.com/blog/2024-cadence-techtalk-introducing-orcad-x-webinar-recap

.. req:: Panel layout persistence
   :id: REQ_UI_190
   :status: proposed
   :priority: must
   :area: UI
   :subarea: Workspace, commands and preferences
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall restore the panel layout at the next session.

   KiCad persists the layout with 'aui_json_serializer'.

   Surveyed as: SRV_UI_109.

   Sources:

   - kicad:common/widgets/aui_json_serializer.cpp
   - https://resources.pcb.cadence.com/blog/2024-cadence-techtalk-introducing-orcad-x-webinar-recap

.. req:: Panel layout reset
   :id: REQ_UI_191
   :status: proposed
   :priority: must
   :area: UI
   :subarea: Workspace, commands and preferences
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall reset the panel layout to its default on user command.

   Origin requirement: a reset option for the layout.

   Surveyed as: SRV_UI_109.

   Sources:

   - kicad:common/widgets/aui_json_serializer.cpp
   - https://resources.pcb.cadence.com/blog/2024-cadence-techtalk-introducing-orcad-x-webinar-recap

.. req:: Multiple open boards
   :id: REQ_UI_192
   :status: proposed
   :priority: should
   :area: UI
   :subarea: Workspace, commands and preferences
   :kicad: partial
   :altium: yes
   :orcad: unknown
   :allegro: unknown
   :ticad: unassessed

   ticad shall keep more than one board open at the same time.

   KiCad uses one board per editor window. Altium has document tabs.

   Surveyed as: SRV_UI_110.

   Sources:

   - https://www.altium.com/documentation/altium-designer/pcb/your-view-of-the-board

.. req:: Document window arrangement
   :id: REQ_UI_193
   :status: proposed
   :priority: should
   :area: UI
   :subarea: Workspace, commands and preferences
   :kicad: partial
   :altium: yes
   :orcad: unknown
   :allegro: unknown
   :ticad: unassessed

   ticad shall let the user arrange board views as tabs, as tiled windows or as separate top-level windows, including on separate monitors.

   Altium has Split Vertical and Horizontal, and floating document windows.

   Surveyed as: SRV_UI_110.

   Sources:

   - https://www.altium.com/documentation/altium-designer/pcb/your-view-of-the-board

.. req:: Synchronised views of one board
   :id: REQ_UI_194
   :status: proposed
   :priority: could
   :area: UI
   :subarea: Workspace, commands and preferences
   :kicad: no
   :altium: unknown
   :orcad: unknown
   :allegro: unknown
   :ticad: unassessed

   ticad shall provide two or more synchronised views of the same board, each with its own zoom and layer settings.

   None of the surveyed tools could be confirmed to offer independent 2D views of one board, apart from separate 2D and 3D windows.

   Surveyed as: SRV_UI_111.

   Sources:

   - kicad:common/tool/actions.cpp

.. req:: Context menus
   :id: REQ_UI_195
   :status: proposed
   :priority: must
   :area: UI
   :subarea: Workspace, commands and preferences
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall open a context menu, on right-click or a hotkey, with the commands for the object under the cursor, the current selection and the active tool.

   KiCad has 'showContextMenu' and tool-specific menus. Altium and Allegro have right-click popup menus. The Allegro popup changes with the active command.

   Surveyed as: SRV_UI_112.

   Sources:

   - kicad:common/tool/actions.cpp

.. req:: Customisable toolbars
   :id: REQ_UI_196
   :status: proposed
   :priority: should
   :area: UI
   :subarea: Workspace, commands and preferences
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall let the user add, remove and reorder toolbar buttons for any command.

   KiCad has a Toolbar Customization preferences panel. Altium has the Customize dialog with drag-and-drop commands. Allegro has customisable toolbars.

   Surveyed as: SRV_UI_113.

   Sources:

   - kicad:common/dialogs/panel_toolbar_customization.cpp

.. req:: Customisable menus
   :id: REQ_UI_197
   :status: proposed
   :priority: should
   :area: UI
   :subarea: Workspace, commands and preferences
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall let the user add, remove and reorder menu entries for any command.

   Altium has the Customize dialog with drag-and-drop commands.

   Surveyed as: SRV_UI_113.

   Sources:

   - kicad:common/dialogs/panel_toolbar_customization.cpp

.. req:: Command palette
   :id: REQ_UI_198
   :status: proposed
   :priority: should
   :area: UI
   :subarea: Workspace, commands and preferences
   :kicad: no
   :altium: unknown
   :orcad: unknown
   :allegro: partial
   :ticad: unassessed

   ticad shall provide a searchable command palette that finds and runs any command by name and shows its hotkey.

   Allegro X has added "Smart Search" (reported on the Cadence community, not fetched). KiCad has no command palette, although every command is a named TOOL_ACTION. Altium is unknown.

   Surveyed as: SRV_UI_114.

   Sources:

   - https://community.cadence.com/cadence_technology_forums/pcb-design/f/allegro-x-pcb-editor/65708/new-feature-alert-smart-search-revolutionizes-designing-experience

.. req:: Typed command line
   :id: REQ_UI_199
   :status: proposed
   :priority: should
   :area: UI
   :subarea: Workspace, commands and preferences
   :kicad: partial
   :altium: partial
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall provide a command line in which the user can type commands and coordinates.

   Allegro has a command window that accepts any command name, coordinates and SKILL. KiCad has a Python console ('showPythonConsole'). Altium has a Command Line in its scripting system.

   Surveyed as: SRV_UI_115.

   Sources:

   - kicad:pcbnew/tools/pcb_actions.cpp

.. req:: Command echo and messages
   :id: REQ_UI_200
   :status: proposed
   :priority: should
   :area: UI
   :subarea: Workspace, commands and preferences
   :kicad: partial
   :altium: partial
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall echo each executed command and show command messages in the command line window.

   Allegro command window shows command echo and messages as described in the survey.

   Surveyed as: SRV_UI_115.

   Sources:

   - kicad:pcbnew/tools/pcb_actions.cpp

.. req:: Hotkey binding for any command
   :id: REQ_UI_201
   :status: proposed
   :priority: must
   :area: UI
   :subarea: Workspace, commands and preferences
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall let the user bind any command to a hotkey.

   KiCad has the hotkey editor ('panel_hotkeys_editor'). Altium uses the Customize dialog. Allegro uses funckey and alias in env files, and Allegro X adds a GUI for creating shortcut keys.

   Surveyed as: SRV_UI_116.

   Sources:

   - kicad:common/dialogs/panel_hotkeys_editor.cpp
   - kicad:common/tool/actions.cpp
   - https://community.cadence.com/cadence_technology_forums/pcb-design/f/allegro-x-pcb-editor/66211/easy-gui-for-shortcut-key-creation-in-allegro-x

.. req:: Hotkey editor search
   :id: REQ_UI_202
   :status: proposed
   :priority: must
   :area: UI
   :subarea: Workspace, commands and preferences
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall let the user search the hotkey editor by command name or key.

   Origin requirement: a searchable hotkey editor.

   Surveyed as: SRV_UI_116.

   Sources:

   - kicad:common/dialogs/panel_hotkeys_editor.cpp
   - kicad:common/tool/actions.cpp
   - https://community.cadence.com/cadence_technology_forums/pcb-design/f/allegro-x-pcb-editor/66211/easy-gui-for-shortcut-key-creation-in-allegro-x

.. req:: Hotkey conflict detection
   :id: REQ_UI_203
   :status: proposed
   :priority: must
   :area: UI
   :subarea: Workspace, commands and preferences
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall warn the user when a hotkey assignment conflicts with an existing assignment.

   Origin requirement: conflict detection in the hotkey editor.

   Surveyed as: SRV_UI_116.

   Sources:

   - kicad:common/dialogs/panel_hotkeys_editor.cpp
   - kicad:common/tool/actions.cpp

.. req:: Hotkey import and export
   :id: REQ_UI_204
   :status: proposed
   :priority: must
   :area: UI
   :subarea: Workspace, commands and preferences
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall import and export hotkey assignments as files.

   KiCad imports hotkey files.

   Surveyed as: SRV_UI_116.

   Sources:

   - kicad:common/dialogs/panel_hotkeys_editor.cpp
   - kicad:common/tool/actions.cpp

.. req:: Printable hotkey reference
   :id: REQ_UI_205
   :status: proposed
   :priority: must
   :area: UI
   :subarea: Workspace, commands and preferences
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall produce a printable list of all hotkey assignments.

   KiCad has 'listHotKeys'.

   Surveyed as: SRV_UI_116.

   Sources:

   - kicad:common/dialogs/panel_hotkeys_editor.cpp
   - kicad:common/tool/actions.cpp

.. req:: Single-key hotkeys
   :id: REQ_UI_206
   :status: proposed
   :priority: could
   :area: UI
   :subarea: Workspace, commands and preferences
   :kicad: partial
   :altium: yes
   :orcad: unknown
   :allegro: unknown
   :ticad: unassessed

   ticad shall accept unmodified single keys as hotkeys.

   KiCad uses single-key hotkeys plus "First hotkey selects tool".

   Surveyed as: SRV_UI_117.

   Sources:

   - https://www.altium.com/documentation/altium-designer/pcb/your-view-of-the-board
   - kicad:pcbnew/dialogs/panel_edit_options_base.cpp

.. req:: Multi-key hotkey sequences
   :id: REQ_UI_207
   :status: proposed
   :priority: could
   :area: UI
   :subarea: Workspace, commands and preferences
   :kicad: partial
   :altium: yes
   :orcad: unknown
   :allegro: unknown
   :ticad: unassessed

   ticad shall accept sequences of two or more keys as hotkeys.

   Altium uses menu-letter chains such as L, then a layer key, and J, then L.

   Surveyed as: SRV_UI_117.

   Sources:

   - https://www.altium.com/documentation/altium-designer/pcb/your-view-of-the-board
   - kicad:pcbnew/dialogs/panel_edit_options_base.cpp

.. req:: Mouse stroke gestures
   :id: REQ_UI_208
   :status: proposed
   :priority: could
   :area: UI
   :subarea: Workspace, commands and preferences
   :kicad: no
   :altium: no
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall run a command mapped to a mouse stroke gesture the user draws.

   Allegro has strokes (the Stroke Editor), for example drawing a "Z" to zoom. Not present in KiCad or Altium.

   Surveyed as: SRV_UI_118.

   Sources:

   - https://community.cadence.com/cadence_technology_forums/pcb-design/f/allegro-x-pcb-editor

.. req:: Escape cancels operation
   :id: REQ_UI_209
   :status: proposed
   :priority: must
   :area: UI
   :subarea: Workspace, commands and preferences
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall cancel the current operation when the user presses Escape and leave the active tool when the user presses Escape again.

   KiCad has 'common.Interactive.cancel' and 'finish'. Altium uses Esc or right-click to exit placement. Allegro uses Done and Cancel in the popup.

   Surveyed as: SRV_UI_120.

   Sources:

   - kicad:common/tool/actions.cpp
   - https://www.altium.com/documentation/altium-designer/pcb/environment-setup

.. req:: Selection tool as default tool
   :id: REQ_UI_210
   :status: proposed
   :priority: must
   :area: UI
   :subarea: Workspace, commands and preferences
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall return to the selection tool whenever no other tool is active.

   Origin requirement: the selection tool is the default state.

   Surveyed as: SRV_UI_120.

   Sources:

   - kicad:common/tool/actions.cpp
   - https://www.altium.com/documentation/altium-designer/pcb/environment-setup

.. req:: Repeat last command
   :id: REQ_UI_211
   :status: proposed
   :priority: could
   :area: UI
   :subarea: Workspace, commands and preferences
   :kicad: no
   :altium: unknown
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall repeat the last command when the user presses a hotkey.

   Allegro right-click popup offers repeating the last command. KiCad has no general repeat command. Altium could not be confirmed.

   Surveyed as: SRV_UI_121.

   Sources:

   - kicad:common/tool/actions.cpp

.. req:: Non-modal notifications
   :id: REQ_UI_212
   :status: proposed
   :priority: should
   :area: UI
   :subarea: Workspace, commands and preferences
   :kicad: yes
   :altium: yes
   :orcad: unknown
   :allegro: unknown
   :ticad: unassessed

   ticad shall report outdated zone fills and board files changed on disk in non-modal notification bars.

   KiCad uses 'wx_infobar' for messages such as "zones need refill" and for externally changed files.

   Surveyed as: SRV_UI_122.

   Sources:

   - kicad:common/widgets/wx_infobar.cpp

.. req:: External file change detection
   :id: REQ_UI_213
   :status: proposed
   :priority: should
   :area: UI
   :subarea: Workspace, commands and preferences
   :kicad: yes
   :altium: yes
   :orcad: unknown
   :allegro: unknown
   :ticad: unassessed

   ticad shall offer to reload the board when the open board file changes on disk.

   KiCad watches the file and offers a reload. Altium does the same for version-controlled files.

   Surveyed as: SRV_UI_123.

   Sources:

   - kicad:common/widgets/wx_infobar.cpp

.. req:: Central preferences dialog
   :id: REQ_UI_214
   :status: proposed
   :priority: must
   :area: UI
   :subarea: Workspace, commands and preferences
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall provide one preferences dialog that covers display, editing, mouse, grids, colours, hotkeys and plugins.

   KiCad Preferences has panels for common, mouse, hotkeys, toolbar, display, edit, origin, grid, colour, plugins and data collection. Altium has the Preferences dialog with System and PCB Editor pages. Allegro has the User Preferences Editor.

   Surveyed as: SRV_UI_124.

   Sources:

   - kicad:common/dialogs
   - kicad:pcbnew/dialogs

.. req:: Preferences search
   :id: REQ_UI_215
   :status: proposed
   :priority: must
   :area: UI
   :subarea: Workspace, commands and preferences
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall let the user search the preferences dialog for a setting by name.

   Origin requirement: a searchable preferences dialog.

   Surveyed as: SRV_UI_124.

   Sources:

   - kicad:common/dialogs
   - kicad:pcbnew/dialogs

.. req:: Per-page preferences reset
   :id: REQ_UI_216
   :status: proposed
   :priority: must
   :area: UI
   :subarea: Workspace, commands and preferences
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall reset the settings of one preferences page to their defaults on user command.

   Origin requirement: per-page "reset to defaults".

   Surveyed as: SRV_UI_124.

   Sources:

   - kicad:common/dialogs
   - kicad:pcbnew/dialogs

.. req:: Preferences export
   :id: REQ_UI_217
   :status: proposed
   :priority: should
   :area: UI
   :subarea: Workspace, commands and preferences
   :kicad: partial
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall export all user preferences to a file.

   KiCad stores settings as JSON files. Altium has Preferences > Save. Allegro uses the env file and UPE.

   Surveyed as: SRV_UI_125.

   Sources:

   - kicad:common/settings

.. req:: Preferences import
   :id: REQ_UI_218
   :status: proposed
   :priority: should
   :area: UI
   :subarea: Workspace, commands and preferences
   :kicad: partial
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall import user preferences from a file written on another machine or by another version.

   KiCad imports settings from a previous version on first run. Altium has Preferences > Load.

   Surveyed as: SRV_UI_125.

   Sources:

   - kicad:common/settings

.. req:: Named preference profiles
   :id: REQ_UI_219
   :status: proposed
   :priority: could
   :area: UI
   :subarea: Workspace, commands and preferences
   :kicad: no
   :altium: partial
   :orcad: partial
   :allegro: unknown
   :ticad: unassessed

   ticad shall let the user switch at run time between named preference profiles that hold layout, hotkeys and colours.

   OrCAD X Presto advertises "environment personalization". Not confirmed as switchable profiles in any surveyed tool.

   Surveyed as: SRV_UI_126.

   Sources:

   - https://resources.pcb.cadence.com/blog/2024-cadence-techtalk-introducing-orcad-x-webinar-recap

.. req:: Design settings stored with the design
   :id: REQ_UI_220
   :status: proposed
   :priority: must
   :area: UI
   :subarea: Workspace, commands and preferences
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall store design-specific settings, including design rules, layer names, net classes, layer presets and grid choices, with the design and separately from user preferences.

   KiCad keeps project settings in .kicad_pro and local state in .kicad_prl. Altium stores PCB document settings in the document. Allegro stores them in the .brd database.

   Surveyed as: SRV_UI_127.

   Sources:

   - kicad:include/project.h

.. req:: Session file restore
   :id: REQ_UI_221
   :status: proposed
   :priority: should
   :area: UI
   :subarea: Workspace, commands and preferences
   :kicad: yes
   :altium: yes
   :orcad: unknown
   :allegro: unknown
   :ticad: unassessed

   ticad shall optionally reopen the files that were open when the previous session ended.

   KiCad has "Remember open files for next project launch" and a file history size setting.

   Surveyed as: SRV_UI_128.

   Sources:

   - kicad:common/dialogs/panel_common_settings_base.cpp

.. req:: Session view restore
   :id: REQ_UI_222
   :status: proposed
   :priority: should
   :area: UI
   :subarea: Workspace, commands and preferences
   :kicad: yes
   :altium: yes
   :orcad: unknown
   :allegro: unknown
   :ticad: unassessed

   ticad shall optionally restore the view and layer state of reopened boards.

   Origin requirement: restore view and layer state on launch.

   Surveyed as: SRV_UI_128.

   Sources:

   - kicad:common/dialogs/panel_common_settings_base.cpp

.. req:: Path variables
   :id: REQ_UI_223
   :status: proposed
   :priority: should
   :area: UI
   :subarea: Workspace, commands and preferences
   :kicad: yes
   :altium: partial
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall resolve user-defined path variables in library and model paths so that projects stay portable between machines.

   KiCad has 'configurePaths' (environment variables such as KICAD\*_FOOTPRINT_DIR).

   Surveyed as: SRV_UI_129.

   Sources:

   - kicad:common/tool/actions.cpp

Scripting, automation and APIs
------------------------------

.. req:: Embedded scripting language
   :id: REQ_UI_224
   :status: proposed
   :priority: must
   :area: UI
   :subarea: Scripting, automation and APIs
   :kicad: yes
   :altium: yes
   :orcad: partial
   :allegro: yes
   :ticad: unassessed

   ticad shall embed a scripting language that reads, creates, modifies and deletes any object of the board data model.

   KiCad has a Python console (SWIG bindings, being deprecated) and action plugins. Altium has the Scripting System (DelphiScript, JavaScript) with the PCB API. Allegro has SKILL (axl functions) and Tcl; in OrCAD X, SKILL is limited to higher tiers.

   Surveyed as: SRV_UI_130.

   Sources:

   - kicad:pcbnew/tools/pcb_actions.cpp
   - https://community.cadence.com/cadence_technology_forums/pcb-design/f/allegro-x-scripting-skill/41348/compare-keepout-shapes/1359543

.. req:: Undoable script transactions
   :id: REQ_UI_225
   :status: proposed
   :priority: must
   :area: UI
   :subarea: Scripting, automation and APIs
   :kicad: yes
   :altium: yes
   :orcad: partial
   :allegro: yes
   :ticad: unassessed

   ticad shall undo all the changes of one script transaction as a single step.

   Origin requirement: script changes happen inside an undoable transaction.

   Surveyed as: SRV_UI_130.

   Sources:

   - kicad:pcbnew/tools/pcb_actions.cpp
   - https://community.cadence.com/cadence_technology_forums/pcb-design/f/allegro-x-scripting-skill/41348/compare-keepout-shapes/1359543

.. req:: Out-of-process API server
   :id: REQ_UI_226
   :status: proposed
   :priority: must
   :area: UI
   :subarea: Scripting, automation and APIs
   :kicad: yes
   :altium: partial
   :orcad: partial
   :allegro: partial
   :ticad: unassessed

   ticad shall expose a language-neutral inter-process API through which external processes query and modify the open board.

   KiCad protobuf IPC API (api/proto) provides GetItems, CreateItems, UpdateItems, DeleteItems, HitTest, RefillZones, InteractiveMoveItems, SaveDocument and more. Altium and Cadence expose COM or SKILL IPC rather than a public protobuf or JSON API.

   Surveyed as: SRV_UI_131.

   Sources:

   - kicad:api/proto/board/board_commands.proto
   - kicad:api/proto/common/commands

.. req:: API version reporting
   :id: REQ_UI_227
   :status: proposed
   :priority: must
   :area: UI
   :subarea: Scripting, automation and APIs
   :kicad: yes
   :altium: partial
   :orcad: partial
   :allegro: partial
   :ticad: unassessed

   ticad shall report its API version number to each API client.

   Origin requirement: a versioned API.

   Surveyed as: SRV_UI_131.

   Sources:

   - kicad:api/proto/board/board_commands.proto
   - kicad:api/proto/common/commands

.. req:: API selection control
   :id: REQ_UI_228
   :status: proposed
   :priority: must
   :area: UI
   :subarea: Scripting, automation and APIs
   :kicad: yes
   :altium: partial
   :orcad: partial
   :allegro: partial
   :ticad: unassessed

   ticad shall let API clients read and change the selection.

   KiCad has GetSelection and AddToSelection.

   Surveyed as: SRV_UI_131.

   Sources:

   - kicad:api/proto/board/board_commands.proto
   - kicad:api/proto/common/commands

.. req:: API command invocation
   :id: REQ_UI_229
   :status: proposed
   :priority: must
   :area: UI
   :subarea: Scripting, automation and APIs
   :kicad: yes
   :altium: partial
   :orcad: partial
   :allegro: partial
   :ticad: unassessed

   ticad shall let API clients run any interactive command by its identifier.

   KiCad has RunAction.

   Surveyed as: SRV_UI_131.

   Sources:

   - kicad:api/proto/board/board_commands.proto
   - kicad:api/proto/common/commands

.. req:: API undoable commits
   :id: REQ_UI_230
   :status: proposed
   :priority: must
   :area: UI
   :subarea: Scripting, automation and APIs
   :kicad: yes
   :altium: partial
   :orcad: partial
   :allegro: partial
   :ticad: unassessed

   ticad shall group the changes made by an API client between begin and end commit calls into one undoable step.

   KiCad has BeginCommit and EndCommit.

   Surveyed as: SRV_UI_131.

   Sources:

   - kicad:api/proto/board/board_commands.proto
   - kicad:api/proto/common/commands

.. req:: Plugin command registration
   :id: REQ_UI_231
   :status: proposed
   :priority: must
   :area: UI
   :subarea: Scripting, automation and APIs
   :kicad: yes
   :altium: yes
   :orcad: partial
   :allegro: yes
   :ticad: unassessed

   ticad shall let plugins register commands with names, icons, hotkeys, toolbar buttons and menu entries.

   KiCad has action plugins and the plugin settings panel. Altium has extensions and script projects. Allegro adds menus through SKILL.

   Surveyed as: SRV_UI_132.

   Sources:

   - kicad:pcbnew/dialogs/panel_pcbnew_action_plugins.cpp
   - kicad:common/dialogs/panel_plugin_settings.cpp
   - kicad:kicad/pcm

.. req:: Plugin reload
   :id: REQ_UI_232
   :status: proposed
   :priority: must
   :area: UI
   :subarea: Scripting, automation and APIs
   :kicad: yes
   :altium: yes
   :orcad: partial
   :allegro: yes
   :ticad: unassessed

   ticad shall reload the plugin list without restarting.

   KiCad has 'pluginsReload' and 'pluginsShowFolder'.

   Surveyed as: SRV_UI_132.

   Sources:

   - kicad:pcbnew/dialogs/panel_pcbnew_action_plugins.cpp
   - kicad:common/dialogs/panel_plugin_settings.cpp
   - kicad:kicad/pcm

.. req:: Plugin package manager
   :id: REQ_UI_233
   :status: proposed
   :priority: should
   :area: UI
   :subarea: Scripting, automation and APIs
   :kicad: yes
   :altium: partial
   :orcad: unknown
   :allegro: unknown
   :ticad: unassessed

   ticad shall provide a package manager that discovers, installs, updates and removes plugins and content from repositories.

   KiCad has the Plugin and Content Manager (PCM), with repository support.

   Surveyed as: SRV_UI_133.

   Sources:

   - kicad:kicad/pcm
   - kicad:common/dialogs/panel_packages_and_updates.cpp

.. req:: Macro recording and replay
   :id: REQ_UI_234
   :status: proposed
   :priority: could
   :area: UI
   :subarea: Scripting, automation and APIs
   :kicad: no
   :altium: no
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall record a sequence of user interactions as a script and replay it.

   Allegro has File > Script record and replay, and a journal file. KiCad and Altium have no recorder.

   Surveyed as: SRV_UI_134.

   Sources:

   - kicad:pcbnew/tools/pcb_actions.cpp

.. req:: Command-line scripted edits
   :id: REQ_UI_235
   :status: proposed
   :priority: must
   :area: UI
   :subarea: Scripting, automation and APIs
   :kicad: yes
   :altium: partial
   :orcad: partial
   :allegro: yes
   :ticad: unassessed

   ticad shall run scripted board edits from the command line without opening a graphical window.

   KiCad has 'kicad-cli' and a jobs runner. Allegro offers batch command-line utilities. Altium uses OutJobs inside the GUI or its automation services.

   Surveyed as: SRV_UI_135.

   Sources:

   - kicad:kicad/kicad_cli.cpp
   - kicad:kicad/jobs_runner.cpp

.. req:: Stable command identifiers
   :id: REQ_UI_236
   :status: proposed
   :priority: must
   :area: UI
   :subarea: Scripting, automation and APIs
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall give every interactive command a stable identifier that scripts, hotkeys, menus, toolbars and the API use to invoke it.

   KiCad TOOL_ACTION names (for example 'pcbnew.Control.flipBoard') are invocable through 'RunAction' in the IPC API. Allegro command names can be typed or scripted.

   Surveyed as: SRV_UI_136.

   Sources:

   - kicad:pcbnew/tools/pcb_actions.cpp
   - kicad:api/proto/common/commands

.. req:: API access to view state
   :id: REQ_UI_237
   :status: proposed
   :priority: should
   :area: UI
   :subarea: Scripting, automation and APIs
   :kicad: yes
   :altium: yes
   :orcad: partial
   :allegro: yes
   :ticad: unassessed

   ticad shall let API clients read and set the visible layers, the active layer, the appearance settings, the view extents and the highlighting.

   KiCad IPC API has GetVisibleLayers/SetVisibleLayers, GetActiveLayer/SetActiveLayer, Get/SetBoardEditorAppearanceSettings and RefreshEditor.

   Surveyed as: SRV_UI_137.

   Sources:

   - kicad:api/proto/board/board_commands.proto

Project, version control, collaboration and compare
---------------------------------------------------

.. req:: Project context
   :id: REQ_UI_238
   :status: proposed
   :priority: must
   :area: UI
   :subarea: Project, version control, collaboration and compare
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall open a board in a project context that shows the related files, including board, rules, libraries and outputs.

   KiCad has the project manager with a project tree and 'showProjectManager'. Altium has the Projects panel. Allegro uses Project Manager and Workflow Manager.

   Surveyed as: SRV_UI_138.

   Sources:

   - kicad:kicad/project_tree_pane.cpp
   - kicad:common/tool/actions.cpp

.. req:: Recent projects list
   :id: REQ_UI_239
   :status: proposed
   :priority: must
   :area: UI
   :subarea: Project, version control, collaboration and compare
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall list recently opened projects.

   Origin requirement: recent projects.

   Surveyed as: SRV_UI_138.

   Sources:

   - kicad:kicad/project_tree_pane.cpp
   - kicad:common/tool/actions.cpp

.. req:: Built-in Git operations
   :id: REQ_UI_240
   :status: proposed
   :priority: should
   :area: UI
   :subarea: Project, version control, collaboration and compare
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall perform the version-control operations init, clone, status, commit, push, pull, branch, switch, revert and conflict resolution on a project.

   KiCad common/git handlers cover init, clone, add, remove, commit, push, pull, sync, branch, switch branch, revert, resolve conflict, status and compare. Altium has Git and SVN in the Storage Manager, plus Altium 365 Workspace. Allegro integrates with Pulse version control.

   Surveyed as: SRV_UI_139.

   Sources:

   - kicad:common/git
   - https://community.cadence.com/cadence_blogs_8/b/pcb/posts/team-design-with-allegro-symphony-and-allegro-pulse

.. req:: Per-file version-control status
   :id: REQ_UI_241
   :status: proposed
   :priority: should
   :area: UI
   :subarea: Project, version control, collaboration and compare
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall show the version-control status of each file in the project tree.

   Origin requirement: per-file status shown in the project tree.

   Surveyed as: SRV_UI_139.

   Sources:

   - kicad:common/git
   - https://community.cadence.com/cadence_blogs_8/b/pcb/posts/team-design-with-allegro-symphony-and-allegro-pulse

.. req:: Text-based board format
   :id: REQ_UI_242
   :status: proposed
   :priority: should
   :area: UI
   :subarea: Project, version control, collaboration and compare
   :kicad: yes
   :altium: no
   :orcad: no
   :allegro: no
   :ticad: unassessed

   ticad shall store the board in a text-based file format.

   KiCad uses an S-expression .kicad_pcb file. Altium and Allegro formats are binary or proprietary.

   Surveyed as: SRV_UI_140.

   Sources:

   - kicad:include/local_history.h
   - kicad:common/io/kicad

.. req:: Deterministic board file output
   :id: REQ_UI_243
   :status: proposed
   :priority: should
   :area: UI
   :subarea: Project, version control, collaboration and compare
   :kicad: yes
   :altium: no
   :orcad: no
   :allegro: no
   :ticad: unassessed

   ticad shall write byte-identical board files when the user saves an unchanged board repeatedly.

   KiCad produces prettified, deterministic output, so line-based diffs and merges are meaningful.

   Surveyed as: SRV_UI_140.

   Sources:

   - kicad:include/local_history.h
   - kicad:common/io/kicad

.. req:: Concurrent multi-user editing
   :id: REQ_UI_244
   :status: proposed
   :priority: could
   :area: UI
   :subarea: Project, version control, collaboration and compare
   :kicad: no
   :altium: partial
   :orcad: partial
   :allegro: yes
   :ticad: unassessed

   ticad shall let more than one user edit the same board at the same time and propagate each user's changes to the others.

   Allegro has Symphony Team Design (since 17.4): a shared database served over TCP. Altium has PCB CoDesign, with local copies merged through the Workspace. GoEngineer reports real-time concurrent editing for OrCAD X Presto.

   Surveyed as: SRV_UI_142.

   Sources:

   - https://resources.pcb.cadence.com/team-design/getting-started-with-symphony-team-design
   - https://www.altium.com/documentation/altium-designer/pcb/codesign
   - https://www.goengineer.com/en-us/orcad-x-presto-pcb-editor

.. req:: Concurrent edit conflict handling
   :id: REQ_UI_245
   :status: proposed
   :priority: could
   :area: UI
   :subarea: Project, version control, collaboration and compare
   :kicad: no
   :altium: partial
   :orcad: partial
   :allegro: yes
   :ticad: unassessed

   ticad shall prevent or resolve conflicts between simultaneous edits of the same object by different users.

   Allegro gives exclusive Constraint Manager access. Altium uses soft locks.

   Surveyed as: SRV_UI_142.

   Sources:

   - https://resources.pcb.cadence.com/team-design/getting-started-with-symphony-team-design
   - https://www.altium.com/documentation/altium-designer/pcb/codesign
   - https://www.goengineer.com/en-us/orcad-x-presto-pcb-editor

.. req:: Design partitioning
   :id: REQ_UI_246
   :status: proposed
   :priority: could
   :area: UI
   :subarea: Project, version control, collaboration and compare
   :kicad: no
   :altium: partial
   :orcad: no
   :allegro: yes
   :ticad: unassessed

   ticad shall let the user split a board into partitions that are checked out, edited separately and merged back.

   Allegro has Design Partitioning (asynchronous team design).

   Surveyed as: SRV_UI_143.

   Sources:

   - https://resources.pcb.cadence.com/i/1180266/4

.. req:: Collaborator visibility
   :id: REQ_UI_247
   :status: proposed
   :priority: could
   :area: UI
   :subarea: Project, version control, collaboration and compare
   :kicad: no
   :altium: yes
   :orcad: unknown
   :allegro: partial
   :ticad: unassessed

   ticad shall show who else is editing a shared design.

   Altium has collaborator visualisation.

   Surveyed as: SRV_UI_144.

   Sources:

   - https://altium.com/documentation/altium-designer/collaborators-visualization-conflict-prevention

.. req:: Conflicting edit warning
   :id: REQ_UI_248
   :status: proposed
   :priority: could
   :area: UI
   :subarea: Project, version control, collaboration and compare
   :kicad: no
   :altium: yes
   :orcad: unknown
   :allegro: partial
   :ticad: unassessed

   ticad shall warn the user before an edit conflicts with another user's edit of a shared design.

   Altium soft locks can be overridden with "Ignore Lock" or "Revert My Edits".

   Surveyed as: SRV_UI_144.

   Sources:

   - https://altium.com/documentation/altium-designer/collaborators-visualization-conflict-prevention

.. req:: Review comments
   :id: REQ_UI_249
   :status: proposed
   :priority: should
   :area: UI
   :subarea: Project, version control, collaboration and compare
   :kicad: no
   :altium: yes
   :orcad: yes
   :allegro: unknown
   :ticad: unassessed

   ticad shall let reviewers attach threaded comments to locations or objects on the board.

   Altium 365 comments appear in Altium Designer and in the web viewer. OrCAD X advertises on-design collaboration tools. KiCad has no review comments, only text and graphics on user layers.

   Surveyed as: SRV_UI_145.

   Sources:

   - https://resources.altium.com/p/pcb-design-review-and-collaboration-altium-concord-pro
   - https://www.goengineer.com/en-us/orcad-x-presto-pcb-editor

.. req:: Comment display
   :id: REQ_UI_250
   :status: proposed
   :priority: should
   :area: UI
   :subarea: Project, version control, collaboration and compare
   :kicad: no
   :altium: yes
   :orcad: yes
   :allegro: unknown
   :ticad: unassessed

   ticad shall show comments on the canvas and in a comments panel.

   Origin requirement: comments shown on the canvas and in a comments panel.

   Surveyed as: SRV_UI_145.

   Sources:

   - https://resources.altium.com/p/pcb-design-review-and-collaboration-altium-concord-pro
   - https://www.goengineer.com/en-us/orcad-x-presto-pcb-editor

.. req:: Comment resolve and assign states
   :id: REQ_UI_251
   :status: proposed
   :priority: should
   :area: UI
   :subarea: Project, version control, collaboration and compare
   :kicad: no
   :altium: yes
   :orcad: yes
   :allegro: unknown
   :ticad: unassessed

   ticad shall let the user mark a comment as resolved and assign it to a person.

   Origin requirement: resolve and assign states.

   Surveyed as: SRV_UI_145.

   Sources:

   - https://resources.altium.com/p/pcb-design-review-and-collaboration-altium-concord-pro
   - https://www.goengineer.com/en-us/orcad-x-presto-pcb-editor

.. req:: Read-only viewer mode
   :id: REQ_UI_252
   :status: proposed
   :priority: could
   :area: UI
   :subarea: Project, version control, collaboration and compare
   :kicad: partial
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall open a board in a read-only viewer mode that offers navigation, measurement, search and comments but no editing.

   Allegro has the Free Physical Viewer. Altium has the 365 Viewer. KiCad can open boards read-only.

   Surveyed as: SRV_UI_146.

   Sources:

   - https://community.cadence.com/cadence_technology_forums/pcb-design/f/allegro-x-pcb-editor/65230/allegro-free-physical-viewer---how-to-export-copy-search-panel/1406401

Performance, platform and help
------------------------------

.. req:: Large-board pan and zoom rate
   :id: REQ_UI_253
   :status: proposed
   :priority: must
   :area: UI
   :subarea: Performance, platform and help
   :kicad: partial
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall pan and zoom at 30 frames per second or more on a board of at least 20,000 components, 200,000 track segments and 50 layers.

   Cadence advertises 20x faster load and 10x lower memory on large designs in OrCAD X. KiCad uses view caching and incremental connectivity. The thresholds are proposed targets, not vendor figures.

   Surveyed as: SRV_UI_147.

   Sources:

   - https://www.goengineer.com/en-us/orcad-x-presto-pcb-editor

.. req:: Large-board selection latency
   :id: REQ_UI_254
   :status: proposed
   :priority: must
   :area: UI
   :subarea: Performance, platform and help
   :kicad: partial
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall show selection feedback within 100 milliseconds on a board of at least 20,000 components, 200,000 track segments and 50 layers.

   The thresholds are proposed targets, not vendor figures.

   Surveyed as: SRV_UI_147.

   Sources:

   - https://www.goengineer.com/en-us/orcad-x-presto-pcb-editor

.. req:: Long operation progress indication
   :id: REQ_UI_255
   :status: proposed
   :priority: must
   :area: UI
   :subarea: Performance, platform and help
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall show a progress indicator during zone fill, DRC, board load and connectivity update.

   KiCad has progress reporters ('wx_progress_reporters').

   Surveyed as: SRV_UI_148.

   Sources:

   - kicad:common/widgets/wx_progress_reporters.cpp

.. req:: Long operation cancellation
   :id: REQ_UI_256
   :status: proposed
   :priority: must
   :area: UI
   :subarea: Performance, platform and help
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall let the user cancel zone fill, DRC, board load and connectivity update while they run.

   Origin requirement: long operations are cancellable.

   Surveyed as: SRV_UI_148.

   Sources:

   - kicad:common/widgets/wx_progress_reporters.cpp

.. req:: Responsive interface during long operations
   :id: REQ_UI_257
   :status: proposed
   :priority: must
   :area: UI
   :subarea: Performance, platform and help
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall handle user input within 100 milliseconds while a long operation runs.

   KiCad runs zone filling and DRC off the UI thread.

   Surveyed as: SRV_UI_148.

   Sources:

   - kicad:common/widgets/wx_progress_reporters.cpp

.. req:: Native operation on three platforms
   :id: REQ_UI_258
   :status: proposed
   :priority: must
   :area: UI
   :subarea: Performance, platform and help
   :kicad: yes
   :altium: no
   :orcad: no
   :allegro: partial
   :ticad: unassessed

   ticad shall run natively on Windows, macOS and Linux.

   KiCad runs on Windows, macOS and Linux. Altium Designer is Windows only. OrCAD X and Allegro X target Windows, with Linux for Allegro on some platforms (unconfirmed for 25.1).

   Surveyed as: SRV_UI_149.

   Sources:

   - kicad:README.md

.. req:: Platform-independent board files
   :id: REQ_UI_259
   :status: proposed
   :priority: must
   :area: UI
   :subarea: Performance, platform and help
   :kicad: yes
   :altium: no
   :orcad: no
   :allegro: partial
   :ticad: unassessed

   ticad shall read and write identical board files on every platform it runs on.

   Origin requirement: the same file format and features on all platforms.

   Surveyed as: SRV_UI_149.

   Sources:

   - kicad:README.md

.. req:: UI language selection
   :id: REQ_UI_260
   :status: proposed
   :priority: must
   :area: UI
   :subarea: Performance, platform and help
   :kicad: yes
   :altium: yes
   :orcad: partial
   :allegro: partial
   :ticad: unassessed

   ticad shall let the user switch the UI language, with every UI string translatable.

   KiCad uses '_()' and '_HKI()' translated strings and has a translation/ directory with many languages. Altium is localised into several languages, including Chinese, Japanese and German.

   Surveyed as: SRV_UI_150.

   Sources:

   - kicad:translation
   - kicad:pcbnew/widgets/appearance_controls.cpp

.. req:: Unicode text in designs
   :id: REQ_UI_261
   :status: proposed
   :priority: must
   :area: UI
   :subarea: Performance, platform and help
   :kicad: yes
   :altium: yes
   :orcad: partial
   :allegro: partial
   :ticad: unassessed

   ticad shall store and display Unicode text in board objects.

   Origin requirement: Unicode text in designs.

   Surveyed as: SRV_UI_150.

   Sources:

   - kicad:translation
   - kicad:pcbnew/widgets/appearance_controls.cpp

.. req:: Locale-independent number parsing
   :id: REQ_UI_262
   :status: proposed
   :priority: must
   :area: UI
   :subarea: Performance, platform and help
   :kicad: yes
   :altium: yes
   :orcad: partial
   :allegro: partial
   :ticad: unassessed

   ticad shall parse numeric input the same way under every system locale.

   Origin requirement: locale-independent number parsing.

   Surveyed as: SRV_UI_150.

   Sources:

   - kicad:translation
   - kicad:pcbnew/widgets/appearance_controls.cpp

.. req:: Keyboard-only operation
   :id: REQ_UI_263
   :status: proposed
   :priority: should
   :area: UI
   :subarea: Performance, platform and help
   :kicad: partial
   :altium: unknown
   :orcad: unknown
   :allegro: unknown
   :ticad: unassessed

   ticad shall let the user operate every dialog and panel with the keyboard alone.

   KiCad partially supports this through wxWidgets native controls and alternating table row colours. No surveyed tool documents canvas accessibility.

   Surveyed as: SRV_UI_151.

   Sources:

   - kicad:common/dialogs/panel_common_settings_base.cpp

.. req:: Screen-reader labels
   :id: REQ_UI_264
   :status: proposed
   :priority: should
   :area: UI
   :subarea: Performance, platform and help
   :kicad: partial
   :altium: unknown
   :orcad: unknown
   :allegro: unknown
   :ticad: unassessed

   ticad shall give every control a label that screen readers can read.

   Origin requirement: screen-reader labels on controls.

   Surveyed as: SRV_UI_151.

   Sources:

   - kicad:common/dialogs/panel_common_settings_base.cpp

.. req:: Colour-blind-safe default themes
   :id: REQ_UI_265
   :status: proposed
   :priority: should
   :area: UI
   :subarea: Performance, platform and help
   :kicad: partial
   :altium: unknown
   :orcad: unknown
   :allegro: unknown
   :ticad: unassessed

   ticad shall ship default colour themes in which every layer colour pair remains distinguishable under protanopia, deuteranopia and tritanopia.

   Origin requirement: colour-blind-safe default themes.

   Surveyed as: SRV_UI_151.

   Sources:

   - kicad:common/dialogs/panel_common_settings_base.cpp

.. req:: Scalable UI fonts
   :id: REQ_UI_266
   :status: proposed
   :priority: should
   :area: UI
   :subarea: Performance, platform and help
   :kicad: partial
   :altium: unknown
   :orcad: unknown
   :allegro: unknown
   :ticad: unassessed

   ticad shall let the user scale the UI fonts.

   Origin requirement: scalable UI fonts.

   Surveyed as: SRV_UI_151.

   Sources:

   - kicad:common/dialogs/panel_common_settings_base.cpp

.. req:: Documentation links
   :id: REQ_UI_267
   :status: proposed
   :priority: must
   :area: UI
   :subarea: Performance, platform and help
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall open the documentation page of a dialog or command when the user requests help for it.

   KiCad has 'help' and 'gettingStarted'. Altium can press F1 over any command or panel for context help.

   Surveyed as: SRV_UI_152.

   Sources:

   - kicad:common/tool/actions.cpp

.. req:: Command tooltips
   :id: REQ_UI_268
   :status: proposed
   :priority: must
   :area: UI
   :subarea: Performance, platform and help
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall show a tooltip with the description and hotkey of a command when the user hovers over it.

   KiCad TOOL_ACTIONs carry a tooltip, and 'listHotKeys' lists hotkeys.

   Surveyed as: SRV_UI_152.

   Sources:

   - kicad:common/tool/actions.cpp

.. req:: Project templates
   :id: REQ_UI_269
   :status: proposed
   :priority: should
   :area: UI
   :subarea: Performance, platform and help
   :kicad: partial
   :altium: yes
   :orcad: yes
   :allegro: partial
   :ticad: unassessed

   ticad shall offer project templates when the user creates a project.

   KiCad has project templates ('project_template'). Altium has getting-started tutorials and example projects.

   Surveyed as: SRV_UI_153.

   Sources:

   - kicad:kicad/project_template.cpp
   - kicad:demos

.. req:: Sample designs
   :id: REQ_UI_270
   :status: proposed
   :priority: should
   :area: UI
   :subarea: Performance, platform and help
   :kicad: partial
   :altium: yes
   :orcad: yes
   :allegro: partial
   :ticad: unassessed

   ticad shall ship sample designs that the user can open.

   KiCad has demos.

   Surveyed as: SRV_UI_153.

   Sources:

   - kicad:kicad/project_template.cpp
   - kicad:demos

.. req:: First-run tour
   :id: REQ_UI_271
   :status: proposed
   :priority: should
   :area: UI
   :subarea: Performance, platform and help
   :kicad: partial
   :altium: yes
   :orcad: yes
   :allegro: partial
   :ticad: unassessed

   ticad shall offer a tour of the main panels and navigation on first launch.

   KiCad has 'gettingStarted'.

   Surveyed as: SRV_UI_153.

   Sources:

   - kicad:kicad/project_template.cpp
   - kicad:demos

.. req:: Update notification
   :id: REQ_UI_272
   :status: proposed
   :priority: could
   :area: UI
   :subarea: Performance, platform and help
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall notify the user of new versions and plugin updates.

   KiCad has 'update_manager'.

   Surveyed as: SRV_UI_154.

   Sources:

   - kicad:kicad/update_manager.cpp
   - kicad:common/dialogs/panel_packages_and_updates.cpp

.. req:: Update notification opt-out
   :id: REQ_UI_273
   :status: proposed
   :priority: could
   :area: UI
   :subarea: Performance, platform and help
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall let the user disable update notifications.

   KiCad has "Packages and Updates" preferences.

   Surveyed as: SRV_UI_154.

   Sources:

   - kicad:kicad/update_manager.cpp
   - kicad:common/dialogs/panel_packages_and_updates.cpp

.. req:: Opt-in crash reporting
   :id: REQ_UI_274
   :status: proposed
   :priority: could
   :area: UI
   :subarea: Performance, platform and help
   :kicad: yes
   :altium: unknown
   :orcad: unknown
   :allegro: unknown
   :ticad: unassessed

   ticad shall send crash reports only after the user opts in.

   KiCad has a "Data collection" preferences panel.

   Surveyed as: SRV_UI_155.

   Sources:

   - kicad:common/dialogs/panel_data_collection.cpp
   - kicad:common/tool/actions.cpp

.. req:: Opt-in usage data
   :id: REQ_UI_275
   :status: proposed
   :priority: could
   :area: UI
   :subarea: Performance, platform and help
   :kicad: yes
   :altium: unknown
   :orcad: unknown
   :allegro: unknown
   :ticad: unassessed

   ticad shall send anonymous usage data only after the user opts in.

   KiCad has a "Data collection" preferences panel.

   Surveyed as: SRV_UI_155.

   Sources:

   - kicad:common/dialogs/panel_data_collection.cpp
   - kicad:common/tool/actions.cpp

.. req:: Bug report command
   :id: REQ_UI_276
   :status: proposed
   :priority: could
   :area: UI
   :subarea: Performance, platform and help
   :kicad: yes
   :altium: unknown
   :orcad: unknown
   :allegro: unknown
   :ticad: unassessed

   ticad shall open a bug report pre-filled with the ticad version information when the user runs the report-bug command.

   KiCad has 'reportBug'.

   Surveyed as: SRV_UI_155.

   Sources:

   - kicad:common/dialogs/panel_data_collection.cpp
   - kicad:common/tool/actions.cpp

