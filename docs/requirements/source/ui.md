# Core UI and navigation

## Canvas rendering and display

### GPU-accelerated canvas rendering
- ID: REQ_UI_001
- Statement: ticad shall render the board canvas with GPU acceleration.
- Detail: KiCad offers "Accelerated Graphics" (OpenGL). Altium uses DirectX, and its 3D mode needs DirectX 9 with Shader Model 3. Allegro X and OrCAD X advertise a new graphics engine with faster 3D rendering (vendor claim: up to 40x) and faster loading.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Sources: kicad:common/widgets/gal_options_panel_base.cpp; https://www.altium.com/documentation/altium-designer/pcb/your-view-of-the-board; https://www.goengineer.com/en-us/orcad-x-presto-pcb-editor
- Was: SRV_UI_001

### Software rendering fallback
- ID: REQ_UI_002
- Statement: ticad shall render the board canvas with a software renderer when GPU acceleration is unavailable.
- Detail: The software renderer is a fallback through a software Vulkan driver such as lavapipe: the response-time and frame-rate requirements (REQ_UI_281, REQ_UI_253) apply only to GPU rendering. KiCad falls back from OpenGL to its Cairo renderer.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Sources: kicad:common/widgets/gal_options_panel_base.cpp; https://www.altium.com/documentation/altium-designer/pcb/your-view-of-the-board; https://www.goengineer.com/en-us/orcad-x-presto-pcb-editor; request:USR_016; request:USR_025
- Was: SRV_UI_001, USR_016, USR_025

### Software renderer notice
- ID: REQ_UI_285
- Statement: ticad shall tell the user at startup, and show for as long as it runs, that it is using the software renderer when it has fallen back to it.
- Detail: A message bar at startup names the reason (no Vulkan 1.2 device found, driver error) and a persistent status-bar indicator remains.
- Found in: KiCad no; Altium unknown; OrCAD X unknown; Allegro X unknown
- Sources: request:USR_016
- Was: USR_016

### Antialiasing quality setting
- ID: REQ_UI_003
- Statement: ticad shall let the user select the canvas antialiasing level, including off.
- Detail: KiCad offers "No Antialiasing", "Fast Antialiasing" and "High Quality Antialiasing". Altium sets display quality under PCB Editor - Display preferences.
- Found in: KiCad yes; Altium yes; OrCAD X unknown; Allegro X unknown
- Sources: kicad:common/widgets/gal_options_panel_base.cpp; https://altium.com/documentation/altium-designer/pcb-editor-display-preferences
- Was: SRV_UI_002

### High-DPI rendering
- ID: REQ_UI_004
- Statement: ticad shall render the canvas and icons at the native pixel resolution of high-DPI displays.
- Detail: Origin requirement: render correctly on high-DPI displays.
- Found in: KiCad yes; Altium yes; OrCAD X unknown; Allegro X unknown
- Sources: kicad:common/dialogs/panel_common_settings_base.cpp
- Was: SRV_UI_003

### Canvas and icon scale override
- ID: REQ_UI_005
- Statement: ticad shall let the user override the canvas scale and the toolbar icon scale.
- Detail: KiCad has "Canvas scale", "Apply icon scaling to fonts" and toolbar icon size settings.
- Found in: KiCad yes; Altium yes; OrCAD X unknown; Allegro X unknown
- Sources: kicad:common/dialogs/panel_common_settings_base.cpp
- Was: SRV_UI_003

### Filled and outline item display
- ID: REQ_UI_006
- Statement: ticad shall let the user switch each of track, pad, via, zone, graphic and text display independently between filled and outline modes.
- Detail: KiCad has the actions `trackDisplayMode`, `padDisplayMode`, `viaDisplayMode`, `graphicOutlines`, `textOutlines` and the zone display modes (enable, outlines, tesselation). Altium has a "Draft" checkbox per object type in View Configuration > View Options. Allegro has filled or unfilled pad and shape display options.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Sources: kicad:pcbnew/tools/pcb_actions.cpp; https://www.altium.com/documentation/altium-designer/pcb/your-view-of-the-board
- Was: SRV_UI_004

### Layer and object class opacity
- ID: REQ_UI_007
- Statement: ticad shall let the user set the opacity of each layer and of each object class.
- Detail: KiCad has per-layer opacity in the Appearance panel, per-type opacity for tracks, vias, pads, zones, images and filled shapes, and the actions `layerAlphaInc` and `layerAlphaDec`. Altium has a Transparency value per object type and the Object Visibility dialog. Allegro has global and shape transparency in the Color dialog.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Sources: kicad:pcbnew/widgets/appearance_controls.cpp; https://www.altium.com/documentation/altium-designer/pcb/object-layer-transparency; https://community.cadence.com/cadence_blogs_8/b/pcb/posts/easier-design-work-through-colors-patterns-and-visibility
- Was: SRV_UI_005

### Active layer emphasis mode
- ID: REQ_UI_008
- Statement: ticad shall provide a display mode that dims or hides every layer except the active layer.
- Detail: KiCad has `highContrastMode` with a configurable dimming factor. Altium offers "Hide Other Layers", "Gray Scale Other Layers" and "Monochrome Other Layers", and Ctrl+click on an eye icon keeps a layer visible in single-layer mode. Allegro has "Shadow mode", which dims inactive layers.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Sources: kicad:common/tool/actions.cpp; kicad:common/widgets/gal_options_panel_base.cpp; https://www.altium.com/documentation/altium-designer/pcb/your-view-of-the-board; https://community.cadence.com/cadence_blogs_8/b/pcb/posts/easier-design-work-through-colors-patterns-and-visibility
- Was: SRV_UI_006

### Layer emphasis mode hotkey
- ID: REQ_UI_009
- Statement: ticad shall cycle the layer emphasis mode between normal, dim and hide when the user presses a hotkey.
- Detail: KiCad has `highContrastModeCycle`. Altium cycles its modes with Shift+S.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Sources: kicad:common/tool/actions.cpp; https://www.altium.com/documentation/altium-designer/pcb/your-view-of-the-board
- Was: SRV_UI_006

### Board flip view
- ID: REQ_UI_010
- Statement: ticad shall display the board mirrored as seen from the bottom side when the user flips the view.
- Detail: KiCad has `pcbnew.Control.flipBoard`. Altium has View > Flip Board (Ctrl+F), which reverses the X direction. Allegro has View > Flip Design.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Sources: kicad:pcbnew/tools/pcb_actions.cpp; https://www.altium.com/documentation/altium-designer/pcb/your-view-of-the-board
- Was: SRV_UI_007, SRV_BRD_071

### Editing in the flipped view
- ID: REQ_UI_011
- Statement: ticad shall keep every editing command available while the view is flipped.
- Detail: Origin requirement: keep full editing available when flipped.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Sources: kicad:pcbnew/tools/pcb_actions.cpp; https://www.altium.com/documentation/altium-designer/pcb/your-view-of-the-board
- Was: SRV_UI_007

### Output coordinates independent of view flip
- ID: REQ_UI_012
- Statement: ticad shall write output coordinates in the top-view convention regardless of whether the view is flipped.
- Detail: Origin requirement: keep output coordinates in top-view convention.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Sources: kicad:pcbnew/tools/pcb_actions.cpp; https://www.altium.com/documentation/altium-designer/pcb/your-view-of-the-board
- Was: SRV_UI_007

### Active layer drawn on top
- ID: REQ_UI_013
- Statement: ticad shall draw the active layer above all other layers.
- Detail: KiCad raises the active layer to the top of the GAL draw order.
- Found in: KiCad yes; Altium yes; OrCAD X unknown; Allegro X unknown
- Sources: kicad:pcbnew/widgets/appearance_controls.cpp; https://www.altium.com/documentation/altium-designer/pcb/your-view-of-the-board
- Was: SRV_UI_008

### Layer draw order when flipped
- ID: REQ_UI_014
- Statement: ticad shall draw layers of the same side in a consistent order when the view is flipped.
- Detail: Altium swaps layer draw order in pairs when the board is flipped.
- Found in: KiCad yes; Altium yes; OrCAD X unknown; Allegro X unknown
- Sources: kicad:pcbnew/widgets/appearance_controls.cpp; https://www.altium.com/documentation/altium-designer/pcb/your-view-of-the-board
- Was: SRV_UI_008

### Clearance outline display
- ID: REQ_UI_015
- Statement: ticad shall let the user choose whether clearance outlines are drawn around each pad, track and via never, only while routing, while routing and editing, or always.
- Detail: KiCad offers "Show when routing", "Show when routing and editing", "Show always" and "Show when routing w/ via clearance at end".
- Found in: KiCad yes; Altium partial; OrCAD X yes; Allegro X yes
- Sources: kicad:pcbnew/dialogs/panel_display_options_base.cpp
- Was: SRV_UI_009

### Net name labels
- ID: REQ_UI_016
- Statement: ticad shall draw net names on tracks, on each pad and on vias when the label is at least 8 pixels high.
- Detail: KiCad has "Net names: Show on pads / tracks / pads & tracks". Altium has the "Pad Nets", "Via Nets" and "Repeated Net Names on Tracks" options.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Sources: kicad:pcbnew/dialogs/panel_display_options_base.cpp; https://www.altium.com/documentation/altium-designer/pcb/your-view-of-the-board
- Was: SRV_UI_010

### Pad number labels
- ID: REQ_UI_017
- Statement: ticad shall draw pad numbers on each pad when the label is at least 8 pixels high.
- Detail: KiCad has `showPadNumbers`. Altium has the "Pad Numbers" option.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Sources: kicad:pcbnew/dialogs/panel_display_options_base.cpp; https://www.altium.com/documentation/altium-designer/pcb/your-view-of-the-board
- Was: SRV_UI_010

### Via layer span labels
- ID: REQ_UI_018
- Statement: ticad shall draw the layer span of each via when the label is at least 8 pixels high.
- Detail: Altium has the "Via Span" option.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Sources: kicad:pcbnew/dialogs/panel_display_options_base.cpp; https://www.altium.com/documentation/altium-designer/pcb/your-view-of-the-board
- Was: SRV_UI_010

### Locked object indication
- ID: REQ_UI_019
- Statement: ticad shall draw locked objects in a visibly different way from unlocked objects.
- Detail: KiCad draws a lock indicator. Altium can apply a texture to locked objects, optionally only during live highlighting. Allegro shows a lock indicator for FIXED objects.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Sources: kicad:pcbnew/widgets/panel_selection_filter_base.h; https://www.altium.com/documentation/altium-designer/pcb/board-insight-system
- Was: SRV_UI_011

### Integrated 3D view
- ID: REQ_UI_020
- Statement: ticad shall provide a 3D view of the board whose selection stays synchronised with the 2D view.
- Detail: KiCad has `show3DViewer`, a separate synchronised window. Altium switches between 2D Layout and 3D Layout in place with keys 2 and 3. Allegro X has the 3DX Canvas; detailed 3D requirements belong to another area.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Sources: kicad:common/tool/actions.cpp; https://www.altium.com/documentation/altium-designer/pcb/3d-view; https://community.cadence.com/cadence_technology_forums/pcb-design/f/allegro-x-pcb-editor/65889/navigating-seamlessly-between-2d-and-3d-in-allegro-spb-25-1
- Was: SRV_UI_012

### Seamless 2D and 3D transition
- ID: REQ_UI_299
- Statement: ticad shall switch between the 2D and 3D views of the board with a continuous animated transition of at most 400 milliseconds that keeps the viewed region, selection, highlighting and cross-section plane.
- Detail: The 3D view is a camera move away from the 2D view, not a separate window. The transition is interruptible, and input during it is handled under REQ_UI_281.
- Found in: KiCad no; Altium partial; OrCAD X unknown; Allegro X unknown
- Sources: request:USR_035
- Was: USR_035

### Drawing-sheet border display
- ID: REQ_UI_021
- Statement: ticad shall let the user switch the display of the drawing-sheet border and title block on the canvas on and off.
- Detail: KiCad has "Show page limits". Altium Sheet Settings define and display a sheet area.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Sources: kicad:common/widgets/gal_options_panel_base.cpp; https://www.altium.com/documentation/altium-designer/pcb/environment-setup
- Was: SRV_UI_013

## Pan and zoom

### Zoom about cursor
- ID: REQ_UI_022
- Statement: ticad shall zoom in and out around the cursor position using the mouse wheel, keyboard shortcuts and toolbar buttons.
- Detail: KiCad has `zoomIn`, `zoomOut`, `zoomInCenter`, `zoomOutCenter` and "Center and warp cursor on zoom". Altium uses PgUp and PgDn, with Shift for finer steps.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Sources: kicad:common/tool/actions.cpp; https://www.altium.com/documentation/altium-designer/shortcut-keys/pcb-editors
- Was: SRV_UI_014

### Zoom to fit commands
- ID: REQ_UI_023
- Statement: ticad shall provide commands that zoom to fit the board outline, all objects and the current selection.
- Detail: KiCad has `zoomFitScreen`, `zoomFitObjects`, `zoomFitSelection` and `centerSelection`. Altium has Ctrl+PgDn (fit all objects) and View > Fit Board. Allegro has Zoom Fit and Zoom World.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Sources: kicad:common/tool/actions.cpp; https://www.altium.com/documentation/altium-designer/shortcut-keys/pcb-editors
- Was: SRV_UI_015

### Zoom to area
- ID: REQ_UI_024
- Statement: ticad shall zoom the view to a rectangle the user drags.
- Detail: KiCad has `common.Control.zoomTool`. Altium has View > Area. Allegro has Zoom By Points.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Sources: kicad:common/tool/actions.cpp
- Was: SRV_UI_016

### Zoom presets
- ID: REQ_UI_025
- Statement: ticad shall offer preset zoom levels selectable from a list and by hotkey.
- Detail: KiCad has `zoomPreset` with a zoom list, and a calibrated 1:1 real-size zoom via the zoom-correction control. Altium uses Ctrl+PgUp for 400% magnification.
- Found in: KiCad yes; Altium yes; OrCAD X unknown; Allegro X unknown
- Sources: kicad:common/tool/actions.cpp; kicad:common/widgets/zoom_correction_ctrl.cpp; https://www.altium.com/documentation/altium-designer/shortcut-keys/pcb-editors
- Was: SRV_UI_017

### View history navigation
- ID: REQ_UI_026
- Statement: ticad shall keep a history of view extents and provide commands to step back and forward through it.
- Detail: KiCad has `undoZoom` and `redoZoom`. Allegro has Zoom Previous.
- Found in: KiCad yes; Altium unknown; OrCAD X yes; Allegro X yes
- Sources: kicad:common/tool/actions.cpp
- Was: SRV_UI_018

### Drag panning
- ID: REQ_UI_027
- Statement: ticad shall pan the view when the user drags with a mouse button the user has assigned to panning.
- Detail: KiCad mouse settings cover middle, right and left button drag actions. Altium pans with right-drag.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Sources: kicad:common/dialogs/panel_mouse_settings_base.cpp; https://www.altium.com/documentation/altium-designer/shortcut-keys/pcb-editors
- Was: SRV_UI_019

### Keyboard panning
- ID: REQ_UI_028
- Statement: ticad shall pan the view when the user presses a pan hotkey.
- Detail: KiCad offers "Pan on mouse movement with key" and hotkey panning.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Sources: kicad:common/dialogs/panel_mouse_settings_base.cpp; https://www.altium.com/documentation/altium-designer/shortcut-keys/pcb-editors
- Was: SRV_UI_019

### Scroll-wheel panning
- ID: REQ_UI_029
- Statement: ticad shall pan the view when the user scrolls the mouse wheel with a configured modifier, in a direction the user has set.
- Detail: KiCad has "Pan left/right with horizontal movement". In Altium, Shift+wheel scrolls horizontally.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Sources: kicad:common/dialogs/panel_mouse_settings_base.cpp; https://www.altium.com/documentation/altium-designer/shortcut-keys/pcb-editors
- Was: SRV_UI_019

### Touchpad two-finger pan
- ID: REQ_UI_030
- Statement: ticad shall pan the view when the user scrolls with two fingers on a touchpad.
- Detail: KiCad pans with horizontal scroll and provides separate trackpad defaults.
- Found in: KiCad yes; Altium unknown; OrCAD X unknown; Allegro X unknown
- Sources: kicad:common/dialogs/panel_mouse_settings_base.cpp
- Was: SRV_UI_019, SRV_UI_119

### Touchpad pinch zoom
- ID: REQ_UI_031
- Statement: ticad shall zoom the view when the user pinches on a touchpad.
- Detail: KiCad supports pinch zoom.
- Found in: KiCad yes; Altium unknown; OrCAD X unknown; Allegro X unknown
- Sources: kicad:common/dialogs/panel_mouse_settings_base.cpp
- Was: SRV_UI_119

### Touchpad default settings
- ID: REQ_UI_032
- Statement: ticad shall restore a set of mouse and gesture defaults for touchpads when the user runs the touchpad defaults command.
- Detail: KiCad has "Reset to Trackpad Defaults".
- Found in: KiCad yes; Altium unknown; OrCAD X unknown; Allegro X unknown
- Sources: kicad:common/dialogs/panel_mouse_settings_base.cpp
- Was: SRV_UI_119

### Zoom speed settings
- ID: REQ_UI_033
- Statement: ticad shall let the user set the zoom speed, the zoom acceleration and the scroll direction.
- Detail: KiCad has "Zoom speed", "Pick the zoom speed automatically", "Use zoom acceleration" and "Reverse" settings.
- Found in: KiCad yes; Altium yes; OrCAD X unknown; Allegro X unknown
- Sources: kicad:common/dialogs/panel_mouse_settings_base.cpp
- Was: SRV_UI_020

### Auto-pan during edits
- ID: REQ_UI_034
- Statement: ticad shall pan the view automatically, at a user-set speed, when the cursor reaches the window edge during a move, route or draw operation.
- Detail: KiCad has "Automatically pan while moving object" and "Auto pan speed".
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Sources: kicad:common/dialogs/panel_mouse_settings_base.cpp
- Was: SRV_UI_021

### Overview pane
- ID: REQ_UI_035
- Statement: ticad shall provide an overview pane that shows the whole board and the rectangle of the current view.
- Detail: Altium PCB panel has a mini-viewer. Allegro has the World View window. KiCad has no equivalent.
- Found in: KiCad no; Altium yes; OrCAD X yes; Allegro X yes
- Sources: https://www.altium.com/documentation/altium-designer/pcb/pcb-panel
- Was: SRV_UI_022

### Overview pane panning
- ID: REQ_UI_036
- Statement: ticad shall pan the view when the user drags the view rectangle in the overview pane.
- Detail: Altium mini-viewer has a draggable view box.
- Found in: KiCad no; Altium yes; OrCAD X yes; Allegro X yes
- Sources: https://www.altium.com/documentation/altium-designer/pcb/pcb-panel
- Was: SRV_UI_022

### Overview pane zooming
- ID: REQ_UI_037
- Statement: ticad shall zoom the view when the user resizes the view rectangle in the overview pane.
- Detail: Altium mini-viewer has a resizable view box.
- Found in: KiCad no; Altium yes; OrCAD X yes; Allegro X yes
- Sources: https://www.altium.com/documentation/altium-designer/pcb/pcb-panel
- Was: SRV_UI_022

### Saved viewports
- ID: REQ_UI_038
- Statement: ticad shall let the user save named view locations with their zoom levels and restore them.
- Detail: KiCad has viewports in the Appearance panel. Allegro has named Views in the Visibility pane, which store visibility rather than location.
- Found in: KiCad yes; Altium unknown; OrCAD X unknown; Allegro X unknown
- Sources: kicad:pcbnew/widgets/appearance_controls.cpp
- Was: SRV_UI_023

### Jump to location or object
- ID: REQ_UI_039
- Statement: ticad shall move the view and cursor to a typed coordinate, a reference designator, a net, a pad or a marker chosen by the user.
- Detail: Altium has the Edit > Jump (J) submenu: Location, Component, Net, Pad, String, Error Marker and Origin. KiCad offers Find (which centres on the hit), the search pane and `findNextMarker`. Allegro has Find by Name, and its command line accepts typed coordinates.
- Found in: KiCad partial; Altium yes; OrCAD X yes; Allegro X yes
- Sources: kicad:common/tool/actions.cpp; https://www.altium.com/documentation/altium-designer/shortcut-keys/pcb-editors
- Was: SRV_UI_024

### Arrow-key cursor movement
- ID: REQ_UI_040
- Statement: ticad shall move the cursor by one grid step with each arrow key press, or by a larger step when a modifier key is held.
- Detail: KiCad has `cursorUp` and the other directions and the `cursor*Fast` variants. In Altium the arrow keys move one snap unit, or 10 units with Shift.
- Found in: KiCad yes; Altium yes; OrCAD X unknown; Allegro X unknown
- Sources: kicad:common/tool/actions.cpp; https://www.altium.com/documentation/altium-designer/shortcut-keys/pcb-editors
- Was: SRV_UI_025

### Keyboard click at cursor
- ID: REQ_UI_041
- Statement: ticad shall treat a designated key press as a click or double click at the cursor position.
- Detail: KiCad has `cursorClick` and `cursorDblClick`.
- Found in: KiCad yes; Altium yes; OrCAD X unknown; Allegro X unknown
- Sources: kicad:common/tool/actions.cpp; https://www.altium.com/documentation/altium-designer/shortcut-keys/pcb-editors
- Was: SRV_UI_025

### Optional scrollbars
- ID: REQ_UI_042
- Statement: ticad shall let the user switch the canvas scrollbars on and off.
- Detail: KiCad has "Show scrollbars in editors".
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Sources: kicad:common/dialogs/panel_common_settings_base.cpp
- Was: SRV_UI_026

## Grids, snapping and input constraints

### User-defined grid list
- ID: REQ_UI_043
- Statement: ticad shall let the user edit a list of grids.
- Detail: KiCad has `editGrids` and `gridPreset`. Altium has the Grid Manager. Allegro uses Setup > Grids.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Sources: kicad:common/tool/actions.cpp; kicad:common/dialogs/panel_grid_settings_base.h; https://www.altium.com/documentation/altium-designer/pcb/environment-setup
- Was: SRV_UI_027

### Grid stepping commands
- ID: REQ_UI_044
- Statement: ticad shall provide commands that select the next and the previous grid in the list.
- Detail: KiCad has `gridNext` and `gridPrev`. Altium uses Shift+Ctrl+G to set the global snap grid.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Sources: kicad:common/tool/actions.cpp; kicad:common/dialogs/panel_grid_settings_base.h; https://www.altium.com/documentation/altium-designer/pcb/environment-setup
- Was: SRV_UI_027

### Grid switching hotkeys
- ID: REQ_UI_045
- Statement: ticad shall switch directly to either of two user-chosen grids when the user presses the matching hotkey.
- Detail: KiCad has `gridFast1`, `gridFast2`, `gridFastCycle` and the "Fast Grid Switching" setting.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Sources: kicad:common/tool/actions.cpp; kicad:common/dialogs/panel_grid_settings_base.h; https://www.altium.com/documentation/altium-designer/pcb/environment-setup
- Was: SRV_UI_027

### Per-object-type grid overrides
- ID: REQ_UI_046
- Statement: ticad shall let the user apply a different snap grid to each of the object types connected copper, vias, text, graphics and components.
- Detail: KiCad has "Grid Overrides" for connected items, wires, vias, text and graphics. Altium grids can be limited to "Comp" or "Non Comp". Allegro sets separate grids for etch (per layer) and non-etch.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Sources: kicad:common/dialogs/panel_grid_settings_base.h; https://www.altium.com/documentation/altium-designer/pcb/environment-setup
- Was: SRV_UI_028

### Grid override toggle
- ID: REQ_UI_047
- Statement: ticad shall let the user disable and re-enable all grid overrides with one command.
- Detail: KiCad has the `toggleGridOverrides` action.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Sources: kicad:common/dialogs/panel_grid_settings_base.h; https://www.altium.com/documentation/altium-designer/pcb/environment-setup
- Was: SRV_UI_028

### Polar snap grids
- ID: REQ_UI_048
- Statement: ticad shall provide radial and angular snap grids around a user-defined centre.
- Detail: Altium has "Add Polar Grid" in the Grid Manager. KiCad has polar coordinate readout but no polar snap grid.
- Found in: KiCad partial; Altium yes; OrCAD X unknown; Allegro X unknown
- Sources: kicad:common/tool/actions.cpp; https://www.altium.com/documentation/altium-designer/pcb/environment-setup
- Was: SRV_UI_029

### Area-limited grids
- ID: REQ_UI_049
- Statement: ticad shall let the user confine a grid to a region of the board.
- Detail: In Altium each grid has an origin and a colour, and can be limited to an area.
- Found in: KiCad no; Altium yes; OrCAD X unknown; Allegro X unknown
- Sources: https://www.altium.com/documentation/altium-designer/pcb/cursor-snap-system; https://www.altium.com/documentation/altium-designer/pcb/grids-guides
- Was: SRV_UI_030

### Grid priority
- ID: REQ_UI_050
- Statement: ticad shall apply the grid with the highest user-set priority where grid regions overlap.
- Detail: In Altium each grid has a Priority, where 1 is the frontmost.
- Found in: KiCad no; Altium yes; OrCAD X unknown; Allegro X unknown
- Sources: https://www.altium.com/documentation/altium-designer/pcb/cursor-snap-system; https://www.altium.com/documentation/altium-designer/pcb/grids-guides
- Was: SRV_UI_030

### Grid display style
- ID: REQ_UI_051
- Statement: ticad shall draw the grid as dots, lines or small crosses, with a user-set line thickness and a user-set minimum on-screen spacing.
- Detail: KiCad has "Dots", "Lines" and "Small crosses", "Grid thickness" and "Minimum grid spacing".
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Sources: kicad:common/widgets/gal_options_panel_base.cpp
- Was: SRV_UI_031

### Grid visibility toggle
- ID: REQ_UI_052
- Statement: ticad shall show or hide the grid when the user runs the grid toggle command.
- Detail: KiCad has `toggleGrid`.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Sources: kicad:common/widgets/gal_options_panel_base.cpp
- Was: SRV_UI_031

### Grid origin
- ID: REQ_UI_053
- Statement: ticad shall let the user set the grid origin to a picked point and reset it to the default.
- Detail: KiCad has `gridSetOrigin`, `gridResetOrigin`, `editGridOrigin` and `drillSetOrigin`. Altium has Edit > Origin > Set/Reset, with Ctrl+Home jumping to the absolute origin. Allegro uses Setup > Change Drawing Origin.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Sources: kicad:common/tool/actions.cpp; kicad:pcbnew/dialogs/panel_pcbnew_display_origin.cpp; https://www.altium.com/documentation/altium-designer/pcb/cursor-snap-system; kicad:pcbnew/tools/pcb_actions.cpp
- Was: SRV_UI_032, SRV_BRD_041

### Relative origin
- ID: REQ_UI_054
- Statement: ticad shall let the user set a relative origin at a picked point and show coordinates relative to it.
- Detail: KiCad has `resetLocalCoords`, and the space bar sets the local origin. Altium Ctrl+End jumps to the relative origin.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Sources: kicad:common/tool/actions.cpp; kicad:pcbnew/dialogs/panel_pcbnew_display_origin.cpp; https://www.altium.com/documentation/altium-designer/pcb/cursor-snap-system; kicad:pcbnew/tools/pcb_actions.cpp
- Was: SRV_UI_032, SRV_BRD_041

### Axis direction setting
- ID: REQ_UI_055
- Statement: ticad shall let the user choose whether the displayed Y coordinate increases upward or downward.
- Detail: KiCad display origin preferences invert the X and Y axes.
- Found in: KiCad yes; Altium partial; OrCAD X unknown; Allegro X unknown
- Sources: kicad:pcbnew/dialogs/panel_pcbnew_display_origin.cpp
- Was: SRV_UI_033

### Readout origin setting
- ID: REQ_UI_056
- Statement: ticad shall let the user choose whether coordinate readouts are relative to the page origin, the auxiliary origin or the grid origin.
- Detail: KiCad display origin preferences choose page, drill/place or grid origin.
- Found in: KiCad yes; Altium partial; OrCAD X unknown; Allegro X unknown
- Sources: kicad:pcbnew/dialogs/panel_pcbnew_display_origin.cpp
- Was: SRV_UI_033

### Object hotspot snapping
- ID: REQ_UI_057
- Statement: ticad shall snap the cursor to object hotspots (pad centres, track ends and midpoints, arc centres, graphic points and intersections) within a user-set distance, on the active layer only, on all layers or not at all.
- Detail: KiCad has "Magnetic Points" and `magneticSnapActiveLayer`, `magneticSnapAllLayers` and `magneticSnapToggle`. Altium has Snapping "All Layers / Current Layer / Off" (Shift+E), "Objects for snapping" and "Snap Distance". Allegro has "Snap pick to" (Pin, Via, Segment, Intersection).
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Sources: kicad:pcbnew/dialogs/panel_edit_options_base.cpp; kicad:common/tool/actions.cpp; https://www.altium.com/documentation/altium-designer/pcb/cursor-snap-system; https://community.cadence.com/cadence_technology_forums/pcb-design/f/allegro-x-pcb-editor/64850/how-to-assign-a-hotkey-for-temp-group-in-allegro-using-env-file
- Was: SRV_UI_034

### Alignment guide display
- ID: REQ_UI_058
- Statement: ticad shall draw a dynamic guide line when the cursor lines up horizontally or vertically with a nearby object hotspot.
- Detail: Altium has an "Axes" snap option and an "Axis Snap Range" with a dynamic alignment line. KiCad shows construction-geometry snap lines that extend from snapped points.
- Found in: KiCad partial; Altium yes; OrCAD X unknown; Allegro X unknown
- Sources: https://www.altium.com/documentation/altium-designer/pcb/cursor-snap-system; kicad:pcbnew/tools/pcb_grid_helper.cpp
- Was: SRV_UI_035

### Alignment guide snapping
- ID: REQ_UI_059
- Statement: ticad shall snap the cursor onto a dynamic guide line when the cursor lines up with a nearby object hotspot.
- Detail: Altium snaps within the "Axis Snap Range".
- Found in: KiCad partial; Altium yes; OrCAD X unknown; Allegro X unknown
- Sources: https://www.altium.com/documentation/altium-designer/pcb/cursor-snap-system; kicad:pcbnew/tools/pcb_grid_helper.cpp
- Was: SRV_UI_035

### User guide lines
- ID: REQ_UI_060
- Statement: ticad shall let the user place named horizontal, vertical and 45-degree guide lines that the cursor snaps to.
- Detail: Altium Guide Manager guides have a name, X/Y and a colour, are placed interactively or by typing values, and take priority over the grid.
- Found in: KiCad no; Altium yes; OrCAD X unknown; Allegro X unknown
- Sources: https://www.altium.com/documentation/altium-designer/pcb/environment-setup
- Was: SRV_UI_036

### User snap points
- ID: REQ_UI_061
- Statement: ticad shall let the user place named snap points that the cursor snaps to.
- Detail: Altium Guide Manager supports snap points with a name, X/Y and a colour.
- Found in: KiCad no; Altium yes; OrCAD X unknown; Allegro X unknown
- Sources: https://www.altium.com/documentation/altium-designer/pcb/environment-setup
- Was: SRV_UI_036

### Temporary grid snap suspension
- ID: REQ_UI_062
- Statement: ticad shall disable grid snapping while the user holds a modifier key.
- Detail: KiCad disables grid snapping while a modifier is held (Alt by default, varying by platform). In Altium, Ctrl+Shift suspends the grid.
- Found in: KiCad yes; Altium yes; OrCAD X unknown; Allegro X unknown
- Sources: https://www.altium.com/documentation/altium-designer/shortcut-keys/pcb-editors; kicad:pcbnew/tools/pcb_grid_helper.cpp
- Was: SRV_UI_037

### Temporary object snap suspension
- ID: REQ_UI_063
- Statement: ticad shall disable object snapping while the user holds a modifier key.
- Detail: In Altium, holding Ctrl suspends object snapping.
- Found in: KiCad yes; Altium yes; OrCAD X unknown; Allegro X unknown
- Sources: https://www.altium.com/documentation/altium-designer/shortcut-keys/pcb-editors; kicad:pcbnew/tools/pcb_grid_helper.cpp
- Was: SRV_UI_037

### Angle constraint modes
- ID: REQ_UI_064
- Statement: ticad shall constrain drawing and moving to free angle, 90 degrees or 45 degrees, as selected by the user.
- Detail: KiCad has `lineModeFree`, `lineModeOrthonal`, `lineMode45` and "Constrain actions to H, V, 45 degrees". Altium cycles the corner mode.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Sources: kicad:pcbnew/tools/pcb_actions.cpp; kicad:pcbnew/dialogs/panel_edit_options_base.cpp
- Was: SRV_UI_038

### Angle constraint hotkey
- ID: REQ_UI_065
- Statement: ticad shall cycle the angle constraint mode when the user presses a hotkey.
- Detail: KiCad has `lineModeNext`. Altium uses Shift+Space.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Sources: kicad:pcbnew/tools/pcb_actions.cpp; kicad:pcbnew/dialogs/panel_edit_options_base.cpp
- Was: SRV_UI_038

### Typed coordinate entry during commands
- ID: REQ_UI_066
- Statement: ticad shall accept typed absolute, relative and polar coordinates as the next pick point while a command is active.
- Detail: Allegro command line accepts `x <x> <y>`, `ix`/`iy` increments and polar input. Altium J, L (Jump Location) moves the cursor during a command. KiCad offers "Move Exact", "Position Relative To" and the Interactive Offset tool, but no typed pick point inside every tool.
- Found in: KiCad partial; Altium partial; OrCAD X yes; Allegro X yes
- Sources: kicad:pcbnew/tools/pcb_actions.cpp; https://www.altium.com/documentation/altium-designer/shortcut-keys/pcb-editors
- Was: SRV_UI_039

### Arithmetic expressions in numeric fields
- ID: REQ_UI_067
- Statement: ticad shall evaluate arithmetic expressions typed into any numeric input.
- Detail: KiCad uses the `text_ctrl_eval` and `unit_binder` widgets. The Altium List panel accepts relative expressions such as `! + 15`.
- Found in: KiCad yes; Altium yes; OrCAD X unknown; Allegro X unknown
- Sources: kicad:common/widgets/text_ctrl_eval.cpp; kicad:common/widgets/unit_binder.cpp; https://altium.com/documentation/altium-designer/editing-multiple-design-objects
- Was: SRV_UI_040

### Unit suffixes in numeric fields
- ID: REQ_UI_068
- Statement: ticad shall accept the unit suffixes mm, mil, in, um and deg in any numeric input.
- Detail: Altium accepts mm and mil suffixes.
- Found in: KiCad yes; Altium yes; OrCAD X unknown; Allegro X unknown
- Sources: kicad:common/widgets/text_ctrl_eval.cpp; kicad:common/widgets/unit_binder.cpp; https://altium.com/documentation/altium-designer/editing-multiple-design-objects
- Was: SRV_UI_040

### Rotation step setting
- ID: REQ_UI_069
- Statement: ticad shall let the user set the angular increment of the rotate commands.
- Detail: KiCad has "Step for rotate commands". Altium has a Rotation Step preference.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Sources: kicad:pcbnew/dialogs/panel_edit_options_base.cpp
- Was: SRV_UI_041

## Units, cursor and readouts

### Unit systems
- ID: REQ_UI_070
- Statement: ticad shall display and accept lengths, including those in dialogs, in millimetres, mils or inches, as selected by the user.
- Detail: KiCad has `metricUnits`, `imperialUnits` and `mils`. Allegro sets units in Setup > Design Parameters.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Sources: kicad:common/tool/actions.cpp; https://www.altium.com/documentation/altium-designer/pcb/environment-setup
- Was: SRV_UI_042

### Unit toggle hotkey
- ID: REQ_UI_071
- Statement: ticad shall switch between the unit systems when the user presses a single hotkey.
- Detail: KiCad has `toggleUnits`. Altium toggles with Q.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Sources: kicad:common/tool/actions.cpp; https://www.altium.com/documentation/altium-designer/pcb/environment-setup
- Was: SRV_UI_042

### Status bar readouts
- ID: REQ_UI_073
- Statement: ticad shall show in the status bar the absolute cursor position, the position relative to the user origin (dx, dy and distance), the active grid, the zoom level and the active layer.
- Detail: KiCad status bar (`kistatusbar`, `msgpanel`) shows X/Y, dx/dy/dist, grid, zoom and units. Altium status bar shows the position and active snap grid.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Sources: kicad:common/widgets/kistatusbar.cpp; kicad:common/widgets/msgpanel.cpp; https://www.altium.com/documentation/altium-designer/pcb/cursor-snap-system
- Was: SRV_UI_032, SRV_UI_043

### Polar coordinate readout
- ID: REQ_UI_074
- Statement: ticad shall let the user switch the relative coordinate readout between Cartesian form and polar form as radius and angle.
- Detail: KiCad has `togglePolarCoords`.
- Found in: KiCad yes; Altium unknown; OrCAD X unknown; Allegro X unknown
- Sources: kicad:common/tool/actions.cpp
- Was: SRV_UI_044

### Heads-up display near cursor
- ID: REQ_UI_075
- Statement: ticad shall let the user switch on and off an overlay near the cursor that shows the position, the delta, the layer, the grid and details of the object under the cursor.
- Detail: Altium has the Heads Up Display (Shift+H) with a hover mode showing net, component and violation summaries. Allegro shows datatips on hover. KiCad has no HUD.
- Found in: KiCad no; Altium yes; OrCAD X partial; Allegro X partial
- Sources: https://www.altium.com/documentation/altium-designer/pcb/board-insight-system
- Was: SRV_UI_045

### Crosshair cursor styles
- ID: REQ_UI_076
- Statement: ticad shall offer small, full-window and 45-degree crosshair cursors.
- Detail: KiCad has `cursorSmallCrosshairs`, `cursorFullCrosshairs` and `cursor45Crosshairs`. Altium offers Large 90, Small 90 and Small 45 cursor types.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Sources: kicad:common/tool/actions.cpp; kicad:common/widgets/gal_options_panel_base.cpp
- Was: SRV_UI_046

### Always-visible crosshair
- ID: REQ_UI_077
- Statement: ticad shall let the user choose whether the crosshair stays visible whenever the cursor is over the canvas.
- Detail: KiCad has `toggleCursor` and "Always show crosshairs".
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Sources: kicad:common/tool/actions.cpp; kicad:common/widgets/gal_options_panel_base.cpp
- Was: SRV_UI_046

### Hotkey toggle feedback
- ID: REQ_UI_078
- Statement: ticad shall show a brief on-screen indicator of the new state when the user toggles a display mode by hotkey.
- Detail: KiCad has "Show popup indicator when toggling settings with hotkeys".
- Found in: KiCad yes; Altium unknown; OrCAD X unknown; Allegro X unknown
- Sources: kicad:common/dialogs/hotkey_cycle_popup.cpp; kicad:common/dialogs/panel_common_settings_base.cpp
- Was: SRV_UI_047

## Layer and appearance control

### Layer panel
- ID: REQ_UI_079
- Statement: ticad shall provide a dockable panel that lists every layer with a visibility toggle, a colour swatch and an active-layer selector.
- Detail: KiCad has the Appearance panel (Layers tab). Altium has the View Configuration panel (Layers & Colors tab, L key) and layer tabs along the bottom of the canvas. Allegro has the Visibility pane and the Color dialog.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Sources: kicad:pcbnew/widgets/appearance_controls.cpp; https://www.altium.com/documentation/altium-designer/pcb/your-view-of-the-board; https://resources.pcb.cadence.com/view-all/using-the-color-dialog-window-from-within-the-allegro-pcb-editor
- Was: SRV_UI_048

### Object class visibility
- ID: REQ_UI_080
- Statement: ticad shall let the user show or hide each object class independently of layers, including tracks, vias, pad objects by side, zones, text, reference and value fields, footprints by side, ratsnest, DRC markers and images.
- Detail: KiCad Appearance panel has an "Objects" tab. Altium View Options tab has object visibility. Allegro Color dialog has subclasses per class.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Sources: kicad:pcbnew/widgets/appearance_controls.cpp; https://www.altium.com/documentation/altium-designer/pcb/your-view-of-the-board
- Was: SRV_UI_049

### Direct active layer hotkeys
- ID: REQ_UI_081
- Statement: ticad shall make a named layer the active layer when the user presses the hotkey assigned to it, including top, bottom and each inner layer.
- Detail: KiCad has `layerTop`, `layerInner1..30` and `layerBottom`. Altium uses numpad keys and Ctrl+Shift+wheel.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Sources: kicad:pcbnew/tools/pcb_actions.cpp; https://www.altium.com/documentation/altium-designer/pcb/board-insight-system
- Was: SRV_UI_050

### Relative active layer switching
- ID: REQ_UI_082
- Statement: ticad shall provide commands that make the next layer, the previous layer or the other layer of the current layer pair the active layer.
- Detail: KiCad has `layerNext`, `layerPrev`, `layerToggle` and `layerPairPresetCycle`. Altium uses numpad +, - and *.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Sources: kicad:pcbnew/tools/pcb_actions.cpp; https://www.altium.com/documentation/altium-designer/pcb/board-insight-system
- Was: SRV_UI_050

### Layer visibility presets
- ID: REQ_UI_083
- Statement: ticad shall provide built-in and user-defined named presets that store layer and object visibility and apply the preset the user picks from a list.
- Detail: KiCad has built-in presets ("All Layers", "All Copper Layers", "Inner Copper Layers", "Front Layers", "Back Layers" and the assembly views) and user presets. Altium has Layer Sets (Design > Manage Layer Sets). Allegro has saved Views in the Visibility pane.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Sources: kicad:pcbnew/widgets/appearance_controls.cpp; https://www.altium.com/documentation/altium-designer/pcb/your-view-of-the-board
- Was: SRV_UI_051

### Preset switching hotkeys
- ID: REQ_UI_084
- Statement: ticad shall apply a layer visibility preset when the user presses the hotkey assigned to that preset.
- Detail: KiCad also cycles user presets in most-recently-used order.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Sources: kicad:pcbnew/widgets/appearance_controls.cpp; https://www.altium.com/documentation/altium-designer/pcb/your-view-of-the-board
- Was: SRV_UI_051

### Preset import and export
- ID: REQ_UI_085
- Statement: ticad shall import and export layer visibility presets as files.
- Detail: Altium Layer Sets import and export as .layerset files.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Sources: kicad:pcbnew/widgets/appearance_controls.cpp; https://www.altium.com/documentation/altium-designer/pcb/your-view-of-the-board
- Was: SRV_UI_051

### Save view configuration file
- ID: REQ_UI_086
- Statement: ticad shall save the full set of layer colours and visibilities to a named configuration file.
- Detail: Altium saves view configurations as .config_complex files covering both 2D and 3D. KiCad stores colour themes separately from presets. Allegro can save Views and color files.
- Found in: KiCad partial; Altium yes; OrCAD X yes; Allegro X yes
- Sources: https://www.altium.com/documentation/altium-designer/pcb/your-view-of-the-board; kicad:common/settings
- Was: SRV_UI_052

### Load view configuration file
- ID: REQ_UI_087
- Statement: ticad shall load a view configuration file into any board.
- Detail: Altium loads .config_complex files into other designs.
- Found in: KiCad partial; Altium yes; OrCAD X yes; Allegro X yes
- Sources: https://www.altium.com/documentation/altium-designer/pcb/your-view-of-the-board; kicad:common/settings
- Was: SRV_UI_052

### Built-in colour themes
- ID: REQ_UI_088
- Statement: ticad shall provide a light colour theme and a dark colour theme for the canvas.
- Detail: KiCad has colour themes in Preferences > PCB Editor > Colors. Allegro has color files and a background colour setting in the Color dialog.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Sources: kicad:pcbnew/dialogs/panel_pcbnew_color_settings.cpp; kicad:common/dialogs/panel_color_settings.cpp
- Was: SRV_UI_053

### User-defined colour themes
- ID: REQ_UI_089
- Statement: ticad shall let the user create and edit colour themes.
- Detail: KiCad stores themes as JSON. Altium has layer colour configurations.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Sources: kicad:pcbnew/dialogs/panel_pcbnew_color_settings.cpp; kicad:common/dialogs/panel_color_settings.cpp
- Was: SRV_UI_053

### Colour theme import and export
- ID: REQ_UI_090
- Statement: ticad shall import and export colour themes as files.
- Detail: KiCad themes are JSON files that users can share.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Sources: kicad:pcbnew/dialogs/panel_pcbnew_color_settings.cpp; kicad:common/dialogs/panel_color_settings.cpp
- Was: SRV_UI_053

### Application light and dark theme
- ID: REQ_UI_091
- Statement: ticad shall render its window chrome and icons in the system light or dark theme unless the user overrides the choice.
- Detail: KiCad has "Icon theme: Light/Dark/Automatically choose" and "App theme".
- Found in: KiCad yes; Altium yes; OrCAD X unknown; Allegro X unknown
- Sources: kicad:common/dialogs/panel_common_settings_base.cpp
- Was: SRV_UI_054

### Layer names in the layer panel
- ID: REQ_UI_092
- Statement: ticad shall show the user-defined layer names in the layer panel.
- Detail: KiCad uses user layer names from Board Setup. Altium lets the user double-click a layer tab name to open the Edit Layer dialog.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Sources: kicad:pcbnew/widgets/appearance_controls.cpp; https://www.altium.com/documentation/altium-designer/pcb/your-view-of-the-board
- Was: SRV_UI_055

### Layer type and side indication
- ID: REQ_UI_093
- Statement: ticad shall indicate the type and side of each layer in the layer panel.
- Detail: Origin requirement: indicate the layer type and side in the panel.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Sources: kicad:pcbnew/widgets/appearance_controls.cpp; https://www.altium.com/documentation/altium-designer/pcb/your-view-of-the-board
- Was: SRV_UI_055

### System item colours
- ID: REQ_UI_094
- Statement: ticad shall let the user set the colours of system items, including background, grid, cursor, selection, highlight, DRC markers, ratsnest and origin.
- Detail: KiCad colour theme has entries for every GAL layer. Altium Layers & Colors tab has "System Colors".
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Sources: kicad:pcbnew/dialogs/panel_pcbnew_color_settings.cpp; https://www.altium.com/documentation/altium-designer/pcb/your-view-of-the-board
- Was: SRV_UI_056

## Net and connectivity display

### Ratsnest display toggle
- ID: REQ_UI_095
- Statement: ticad shall show or hide the ratsnest when the user runs the ratsnest toggle command.
- Detail: KiCad has `showRatsnest` and `ratsnestModeCycle`. Allegro uses Display > Show/Blank Rats.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Sources: kicad:pcbnew/tools/pcb_actions.cpp; kicad:pcbnew/dialogs/panel_display_options_base.cpp; kicad:pcbnew/widgets/appearance_controls.cpp
- Was: SRV_UI_057

### Ratsnest line style
- ID: REQ_UI_096
- Statement: ticad shall draw ratsnest lines straight or curved, at a line thickness the user sets.
- Detail: KiCad has `ratsnestLineMode`, "Show ratsnest with curved lines" and "Ratsnest line thickness".
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Sources: kicad:pcbnew/tools/pcb_actions.cpp; kicad:pcbnew/dialogs/panel_display_options_base.cpp
- Was: SRV_UI_057

### Dynamic ratsnest during move
- ID: REQ_UI_098
- Statement: ticad shall draw live ratsnest lines from the moved items to their nearest connection points while objects are moved.
- Detail: KiCad has dynamic ratsnest during move, `localRatsnestTool` and `hideDynamicRatsnest`. Altium and Allegro show live connections during moves.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Sources: kicad:pcbnew/tools/pcb_actions.cpp
- Was: SRV_UI_058

### Ratsnest layer colouring
- ID: REQ_UI_099
- Statement: ticad shall let the user switch on and off colouring of each ratsnest line by the layers on which it starts and ends.
- Detail: Altium has "Use Layer Colors for Connection Drawing", which blends the start and end layer colours along each connection.
- Found in: KiCad no; Altium yes; OrCAD X unknown; Allegro X unknown
- Sources: https://www.altium.com/documentation/altium-designer/pcb/your-view-of-the-board
- Was: SRV_UI_059

### Net and net class colouring
- ID: REQ_UI_100
- Statement: ticad shall let the user assign a colour to a net or net class and apply it to the ratsnest only, to the ratsnest and copper, or not at all.
- Detail: KiCad has `netColorMode` (all, ratsnest only, off) and net and netclass colours in the Appearance Nets tab. Altium applies net colours with Net Color Override (F5) in a solid or pattern style. Allegro uses Display > Assign Color with custom colours and patterns.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Sources: kicad:pcbnew/tools/pcb_actions.cpp; https://www.altium.com/documentation/altium-designer/pcb/your-view-of-the-board; https://community.cadence.com/cadence_blogs_8/b/pcb/posts/easier-design-work-through-colors-patterns-and-visibility; kicad:pcbnew/widgets/appearance_controls.cpp
- Was: SRV_UI_060, SRV_UI_078

### Persistent net colours and patterns
- ID: REQ_UI_101
- Statement: ticad shall keep user-assigned net colours and patterns after the board is closed and reopened.
- Detail: Allegro Assign Color with patterns persists in the database, and Altium net colour overrides persist. KiCad persists net colours, but its highlight is transient.
- Found in: KiCad partial; Altium yes; OrCAD X yes; Allegro X yes
- Sources: https://community.cadence.com/cadence_blogs_8/b/pcb/posts/easier-design-work-through-colors-patterns-and-visibility; kicad:pcbnew/widgets/appearance_controls.cpp
- Was: SRV_UI_078

### Net statistics panel
- ID: REQ_UI_102
- Statement: ticad shall provide a panel that lists, for each net, the pad count, via count, unrouted connection count, routed length per layer, signal delay and die length.
- Detail: KiCad has the Net Inspector (`showNetInspector`). Altium PCB panel has a Nets mode with xSignals and differential pair editors. Allegro uses Constraint Manager worksheets and reports.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Sources: kicad:pcbnew/widgets/pcb_net_inspector_panel.cpp; https://www.altium.com/documentation/altium-designer/pcb/pcb-panel; kicad:pcbnew/tools/pcb_actions.cpp; https://www.altium.com/documentation/altium-designer/managing-xsignals
- Was: SRV_UI_062, SRV_RTE_125, SRV_RUL_135

### Net panel sorting, filtering and grouping
- ID: REQ_UI_103
- Statement: ticad shall let the user sort, filter and group the rows of the net statistics panel by any column.
- Detail: KiCad Net Inspector offers sorting, filtering and grouping.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Sources: kicad:pcbnew/widgets/pcb_net_inspector_panel.cpp; https://www.altium.com/documentation/altium-designer/pcb/pcb-panel; kicad:pcbnew/tools/pcb_actions.cpp; https://www.altium.com/documentation/altium-designer/managing-xsignals
- Was: SRV_UI_062, SRV_RTE_125

### Next unrouted connection navigation
- ID: REQ_UI_105
- Statement: ticad shall move the view to the next unrouted connection when the user runs the next-unrouted command.
- Detail: Origin requirement: step through unrouted connections.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Sources: kicad:pcbnew/widgets/search_handlers.h; kicad:pcbnew/tools/pcb_actions.cpp
- Was: SRV_UI_063, SRV_RTE_124

### Select all unconnected items
- ID: REQ_UI_106
- Statement: ticad shall select every unconnected item when the user runs the select-unconnected command.
- Detail: KiCad has `SelectUnconnected` and `GrabUnconnected`.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Sources: kicad:pcbnew/widgets/search_handlers.h; kicad:pcbnew/tools/pcb_actions.cpp
- Was: SRV_UI_063, SRV_RTE_124

## Selection

### Click selection
- ID: REQ_UI_107
- Statement: ticad shall select the most likely object under the cursor when the user clicks.
- Detail: KiCad uses a heuristic, `guessSelectionCandidates`. Allegro uses Find filter priorities.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Sources: kicad:pcbnew/tools/pcb_selection_tool.h; https://www.altium.com/documentation/altium-designer/pcb/board-insight-system
- Was: SRV_UI_064

### Selection disambiguation list
- ID: REQ_UI_108
- Statement: ticad shall offer a list of the overlapping candidates, with a hover preview of each, when more than one object lies under the click.
- Detail: KiCad has a "Clarify selection" menu (`selectionMenu`, also on long click). Altium shows a Visual Pick List on double-click. Allegro cycles candidates with Tab.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Sources: kicad:pcbnew/tools/pcb_selection_tool.h; https://www.altium.com/documentation/altium-designer/pcb/board-insight-system
- Was: SRV_UI_064

### Selection modifier keys
- ID: REQ_UI_109
- Statement: ticad shall let the user assign modifier keys for adding to, removing from and toggling the selection.
- Detail: KiCad "Left Click Mouse Commands" configure the Shift, Ctrl, Alt and Ctrl+Shift actions. Altium uses Shift+Click.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Sources: kicad:pcbnew/dialogs/panel_edit_options_base.cpp; https://www.altium.com/documentation/altium-designer/shortcut-keys/pcb-editors
- Was: SRV_UI_065

### Window and crossing rectangle selection
- ID: REQ_UI_110
- Statement: ticad shall select the objects enclosed by a left-to-right drag rectangle and the objects touched by a right-to-left drag rectangle.
- Detail: KiCad has `selectSetRect`, with drag direction setting enclosed or crossing mode. Altium selects inside on left-to-right drags and touching on right-to-left drags.
- Found in: KiCad yes; Altium yes; OrCAD X partial; Allegro X partial
- Sources: kicad:common/tool/actions.cpp; https://www.altium.com/documentation/altium-designer/shortcut-keys/pcb-editors; https://altium.com/documentation/altium-designer/editing-multiple-design-objects
- Was: SRV_UI_066

### Lasso selection
- ID: REQ_UI_111
- Statement: ticad shall select the objects enclosed by a freehand lasso the user draws.
- Detail: KiCad has `selectSetLasso`. Altium has Edit > Select > Lasso Select. OrCAD X and Allegro X offer only partial equivalents.
- Found in: KiCad yes; Altium yes; OrCAD X partial; Allegro X partial
- Sources: kicad:common/tool/actions.cpp; https://www.altium.com/documentation/altium-designer/shortcut-keys/pcb-editors; https://altium.com/documentation/altium-designer/editing-multiple-design-objects
- Was: SRV_UI_066

### Select objects crossed by a line
- ID: REQ_UI_112
- Statement: ticad shall select every object crossed by a line the user draws.
- Detail: Altium has Edit > Select > Touching Line.
- Found in: KiCad no; Altium yes; OrCAD X unknown; Allegro X unknown
- Sources: https://altium.com/documentation/altium-designer/editing-multiple-design-objects
- Was: SRV_UI_067

### Select objects outside an area
- ID: REQ_UI_113
- Statement: ticad shall select every object outside an area the user draws.
- Detail: Altium has Edit > Select > Outside Area.
- Found in: KiCad no; Altium yes; OrCAD X unknown; Allegro X unknown
- Sources: https://altium.com/documentation/altium-designer/editing-multiple-design-objects
- Was: SRV_UI_067

### Selection filter
- ID: REQ_UI_114
- Statement: ticad shall provide a persistent selection filter that restricts picking by object type: footprints, tracks, vias, pad objects, zones, rule areas, text, graphics, dimensions, points, locked items and other.
- Detail: KiCad Selection Filter panel has All, Locked, Footprints, Text, Tracks, Vias, Pads, Graphics, Zones, Keepouts, Dimensions, Points and Other. Altium has a Selection Filter in the Properties panel. Allegro has the Find pane, which sets what the active command can select.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Sources: kicad:pcbnew/widgets/panel_selection_filter_base.h; https://www.altium.com/documentation/altium-designer/pcb/environment-setup; https://community.cadence.com/cadence_technology_forums/pcb-design/f/allegro-x-pcb-editor/25683/find-filter-issue
- Was: SRV_UI_068

### Narrowing an existing selection
- ID: REQ_UI_115
- Statement: ticad shall let the user narrow the current selection by object type, layer and other attributes.
- Detail: KiCad has `FilterSelection` (DIALOG_FILTER_SELECTION). Altium does this with masking and Find Similar Objects.
- Found in: KiCad yes; Altium yes; OrCAD X unknown; Allegro X unknown
- Sources: kicad:pcbnew/dialogs/dialog_filter_selection.cpp
- Was: SRV_UI_069

### Select connected copper
- ID: REQ_UI_116
- Statement: ticad shall select the copper connected to a selected item and widen the selection on each repeated command, from segment to track, to full connection, to net.
- Detail: KiCad has `SelectConnection` (`expandConnection`), and repeated presses expand the selection. Altium uses Ctrl+H to select connected copper, and Alt+Click for a connection. Allegro selects by net in the Find pane.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Sources: kicad:pcbnew/tools/pcb_selection_tool.h; https://www.altium.com/documentation/altium-designer/shortcut-keys/pcb-editors; kicad:pcbnew/tools/pcb_actions.cpp; https://www.altium.com/documentation/altium-designer/pcb/routing/interactive
- Was: SRV_UI_070, SRV_RTE_075

### Select by net
- ID: REQ_UI_117
- Statement: ticad shall select every item of the nets of the current selection, or of a net the user names.
- Detail: KiCad has `SelectNet`. Altium has Edit > Select > Net. Allegro has Find by Name with type Net.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Sources: kicad:pcbnew/tools/pcb_actions.cpp
- Was: SRV_UI_071

### Deselect by net
- ID: REQ_UI_118
- Statement: ticad shall deselect every item of the nets of the current selection, or of a net the user names.
- Detail: KiCad has `DeselectNet`.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Sources: kicad:pcbnew/tools/pcb_actions.cpp
- Was: SRV_UI_071

### Select by footprint, group or block
- ID: REQ_UI_119
- Statement: ticad shall select all items of a footprint, of a group or of a design hierarchy block.
- Detail: KiCad has `SelectOnSheet`, `SelectSameSheet`, group enter and leave and `selectNewGroupMember`. Altium has Select > Component Connections and room selection. Allegro uses groups and Temp Group.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Sources: kicad:pcbnew/tools/pcb_actions.cpp; kicad:common/tool/actions.cpp
- Was: SRV_UI_072

### Select all variants
- ID: REQ_UI_120
- Statement: ticad shall provide commands that select all objects, all objects on the active layer and all objects inside the board outline.
- Detail: KiCad has `selectAll` and `unselectAll`. Altium has Ctrl+A, Ctrl+B (inside board shape), All on Layer and Free Objects.
- Found in: KiCad partial; Altium yes; OrCAD X yes; Allegro X yes
- Sources: kicad:common/tool/actions.cpp; https://www.altium.com/documentation/altium-designer/shortcut-keys/pcb-editors
- Was: SRV_UI_073

### Store selection in memory slots
- ID: REQ_UI_121
- Statement: ticad shall store the current selection in a numbered slot chosen by the user.
- Detail: Altium uses Ctrl+1..8 to store. Allegro has Temp Group, which is transient.
- Found in: KiCad no; Altium yes; OrCAD X partial; Allegro X partial
- Sources: https://altium.com/documentation/altium-designer/editing-multiple-design-objects; https://community.cadence.com/cadence_technology_forums/pcb-design/f/allegro-x-pcb-editor/64850/how-to-assign-a-hotkey-for-temp-group-in-allegro-using-env-file
- Was: SRV_UI_074

### Recall selection from memory slots
- ID: REQ_UI_122
- Statement: ticad shall recall, add to the selection, or filter the selection by the contents of a numbered slot.
- Detail: Altium uses Alt+1..8 to recall, Shift+n to add and Shift+Ctrl+n to filter (the Selection Memory dialog).
- Found in: KiCad no; Altium yes; OrCAD X partial; Allegro X partial
- Sources: https://altium.com/documentation/altium-designer/editing-multiple-design-objects; https://community.cadence.com/cadence_technology_forums/pcb-design/f/allegro-x-pcb-editor/64850/how-to-assign-a-hotkey-for-temp-group-in-allegro-using-env-file
- Was: SRV_UI_074

### Select-then-command editing
- ID: REQ_UI_123
- Statement: ticad shall run an editing command on the objects already selected when the user starts the command.
- Detail: KiCad mainly uses this noun-verb model. Allegro supports pre-selection with right-click commands. Altium supports both models.
- Found in: KiCad partial; Altium yes; OrCAD X yes; Allegro X yes
- Sources: kicad:pcbnew/tools/pcb_picker_tool.cpp
- Was: SRV_UI_075

### Command-then-pick editing
- ID: REQ_UI_124
- Statement: ticad shall let the user start an editing command and then pick the objects it acts on.
- Detail: KiCad offers this verb-noun model for some tools through the picker (`selectItemInteractively`). Allegro is traditionally verb-noun with the Find filter.
- Found in: KiCad partial; Altium yes; OrCAD X yes; Allegro X yes
- Sources: kicad:pcbnew/tools/pcb_picker_tool.cpp
- Was: SRV_UI_075

### Left-drag mode setting
- ID: REQ_UI_125
- Statement: ticad shall let the user choose whether a left-drag starts a selection rectangle or moves the object under the cursor.
- Detail: KiCad has "Drag selected objects; otherwise draw selection rectangle" and "Track mouse-drag mode: Move / Drag (45 degree) / Drag (free angle)".
- Found in: KiCad yes; Altium yes; OrCAD X unknown; Allegro X unknown
- Sources: kicad:common/dialogs/panel_mouse_settings_base.cpp; kicad:pcbnew/dialogs/panel_edit_options_base.cpp
- Was: SRV_UI_076

### Drag of unselected objects setting
- ID: REQ_UI_126
- Statement: ticad shall let the user choose whether dragging an unselected object moves it.
- Detail: KiCad has "Drag any object (selected or not)".
- Found in: KiCad yes; Altium yes; OrCAD X unknown; Allegro X unknown
- Sources: kicad:common/dialogs/panel_mouse_settings_base.cpp; kicad:pcbnew/dialogs/panel_edit_options_base.cpp
- Was: SRV_UI_076

## Highlighting, cross-probing and measurement

### Net highlighting
- ID: REQ_UI_127
- Statement: ticad shall highlight the nets the user chooses and dim all other objects.
- Detail: KiCad has `highlightNet` and `highlightNetSelection`. Altium uses Ctrl+Click to highlight a net and Shift+Ctrl+Click to add another. Allegro uses Display > Highlight with persistent custom colours and patterns.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Sources: kicad:pcbnew/tools/pcb_actions.cpp; https://www.altium.com/documentation/altium-designer/pcb/board-insight-system
- Was: SRV_UI_077, SRV_RTE_120

### Toggle last net highlight
- ID: REQ_UI_128
- Statement: ticad shall toggle the most recent net highlight on and off with one command.
- Detail: KiCad has `toggleLastNetHighlight`.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Sources: kicad:pcbnew/tools/pcb_actions.cpp; https://www.altium.com/documentation/altium-designer/pcb/board-insight-system
- Was: SRV_UI_077

### Clear net highlight
- ID: REQ_UI_129
- Statement: ticad shall clear the net highlight with one command.
- Detail: KiCad has `clearHighlight` and "<ESC> clears net highlighting". Altium clears it by clicking free space.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Sources: kicad:pcbnew/tools/pcb_actions.cpp; https://www.altium.com/documentation/altium-designer/pcb/board-insight-system
- Was: SRV_UI_077

### Filter result display modes
- ID: REQ_UI_130
- Statement: ticad shall display the objects that do not match a filter or query as masked (not editable), dimmed (still editable) or highlighted.
- Detail: Altium has Dimmed, Masked and Highlighted levels. KiCad high-contrast mode and net highlight dim non-matching items.
- Found in: KiCad partial; Altium yes; OrCAD X partial; Allegro X partial
- Sources: https://www.altium.com/documentation/altium-designer/pcb/your-view-of-the-board; https://www.altium.com/documentation/altium-designer/pcb/pcb-panel
- Was: SRV_UI_079

### Filter mask intensity
- ID: REQ_UI_131
- Statement: ticad shall let the user adjust the intensity of the mask or dim applied to non-matching objects.
- Detail: Altium uses ] and [ to change the mask level.
- Found in: KiCad partial; Altium yes; OrCAD X partial; Allegro X partial
- Sources: https://www.altium.com/documentation/altium-designer/pcb/your-view-of-the-board; https://www.altium.com/documentation/altium-designer/pcb/pcb-panel
- Was: SRV_UI_079

### Clear filter display
- ID: REQ_UI_132
- Statement: ticad shall remove the mask, dim or highlight of a filter result with one command.
- Detail: Altium uses Shift+C to clear.
- Found in: KiCad partial; Altium yes; OrCAD X partial; Allegro X partial
- Sources: https://www.altium.com/documentation/altium-designer/pcb/your-view-of-the-board; https://www.altium.com/documentation/altium-designer/pcb/pcb-panel
- Was: SRV_UI_079

### Hover highlighting
- ID: REQ_UI_133
- Statement: ticad shall let the user switch on and off highlighting of the object or net under the cursor before the user clicks.
- Detail: Altium has hover outline highlighting. KiCad highlights the item under the cursor in some tools (router, selection). Allegro shows datatips on hover.
- Found in: KiCad partial; Altium yes; OrCAD X partial; Allegro X partial
- Sources: https://www.altium.com/documentation/altium-designer/pcb/board-insight-system
- Was: SRV_UI_080

### Object list under cursor
- ID: REQ_UI_134
- Statement: ticad shall open a pop-up that lists all objects under the cursor, with select, zoom and inspect actions.
- Detail: Altium uses Shift+X to browse objects. KiCad has the clarify-selection menu.
- Found in: KiCad partial; Altium yes; OrCAD X unknown; Allegro X unknown
- Sources: https://www.altium.com/documentation/altium-designer/pcb/board-insight-system; kicad:pcbnew/tools/pcb_actions.cpp
- Was: SRV_UI_081

### Violation list under cursor
- ID: REQ_UI_135
- Statement: ticad shall open a pop-up that lists all rule violations under the cursor, with select, zoom and inspect actions.
- Detail: Altium uses Shift+V to browse violations. KiCad has "Inspect Clearance" and "Inspect Constraints".
- Found in: KiCad partial; Altium yes; OrCAD X unknown; Allegro X unknown
- Sources: https://www.altium.com/documentation/altium-designer/pcb/board-insight-system; kicad:pcbnew/tools/pcb_actions.cpp
- Was: SRV_UI_081

### Panel selection shown on canvas
- ID: REQ_UI_136
- Statement: ticad shall select or highlight on the canvas the item that the user selects in any list panel, including nets, components, search results and DRC markers.
- Detail: KiCad search pane, Net Inspector and DRC dialog cross-select. Altium PCB panel has Select and Zoom options. External cross-probing from other tools should be served by the same mechanism through the API.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Sources: kicad:pcbnew/dialogs/panel_display_options_base.cpp; kicad:pcbnew/widgets/pcb_search_pane.cpp; https://www.altium.com/documentation/altium-designer/pcb/pcb-panel; kicad:pcbnew/widgets/pcb_net_inspector_panel.cpp; kicad:pcbnew/tools/pcb_actions.cpp; https://www.altium.com/documentation/altium-designer/managing-xsignals
- Was: SRV_UI_082, SRV_UI_062, SRV_RTE_125, SRV_UI_090

### Zoom to panel selection
- ID: REQ_UI_137
- Statement: ticad shall let the user choose whether selecting an item in a list panel zooms the view to that item.
- Detail: KiCad has "Zoom to fit cross-probed items", "Center view on cross-probed items" and "Flash cross-probed selection".
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Sources: kicad:pcbnew/dialogs/panel_display_options_base.cpp; kicad:pcbnew/widgets/pcb_search_pane.cpp; https://www.altium.com/documentation/altium-designer/pcb/pcb-panel
- Was: SRV_UI_082

### Canvas selection shown in panels
- ID: REQ_UI_138
- Statement: ticad shall reflect the canvas selection in every list panel that lists the selected items.
- Detail: Origin requirement: canvas selection is reflected back in the panels.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Sources: kicad:pcbnew/dialogs/panel_display_options_base.cpp; kicad:pcbnew/widgets/pcb_search_pane.cpp; https://www.altium.com/documentation/altium-designer/pcb/pcb-panel
- Was: SRV_UI_082

### Point-to-point measure tool
- ID: REQ_UI_139
- Statement: ticad shall provide an interactive tool that reports the distance, dx, dy and angle between two points the user picks.
- Detail: KiCad `measureTool` draws a ruler overlay with tick marks and readouts. Altium has Reports > Measure Distance (Ctrl+M). Allegro has Display > Measure.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Sources: kicad:common/tool/actions.cpp; https://www.altium.com/documentation/altium-designer/shortcut-keys/pcb-editors; kicad:pcbnew/tools/pcb_viewer_tools.cpp
- Was: SRV_UI_095, SRV_BRD_136

### Measure tool snapping
- ID: REQ_UI_140
- Statement: ticad shall snap the measure tool to object hotspots.
- Detail: Origin requirement: the measure tool snaps to object hotspots.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Sources: kicad:common/tool/actions.cpp; https://www.altium.com/documentation/altium-designer/shortcut-keys/pcb-editors
- Was: SRV_UI_095

### Edge-to-edge measurement
- ID: REQ_UI_141
- Statement: ticad shall report the minimum edge-to-edge distance between two selected objects, taking their copper shapes into account.
- Detail: Altium has Reports > Measure Primitives and Measure Selected Objects. Allegro Display > Measure reports air gap and edge distances. KiCad has "Inspect Clearance", which reports the required versus actual clearance.
- Found in: KiCad partial; Altium yes; OrCAD X yes; Allegro X yes
- Sources: kicad:pcbnew/tools/pcb_actions.cpp; https://www.altium.com/documentation/altium-designer/shortcut-keys/pcb-editors
- Was: SRV_UI_096

### Effective rule identification
- ID: REQ_UI_142
- Statement: ticad shall identify the design rule that produced the effective clearance or constraint between selected items.
- Detail: KiCad has `InspectClearance` and `InspectConstraints`. Allegro has Show Element with constraint information. Altium has Browse Violations and violation details.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Sources: kicad:pcbnew/tools/board_inspection_tool.cpp
- Was: SRV_UI_097

### Rule resolution trace
- ID: REQ_UI_143
- Statement: ticad shall show the steps by which the effective clearance or constraint was resolved.
- Detail: KiCad `InspectConstraints` shows the rule resolution trace.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Sources: kicad:pcbnew/tools/board_inspection_tool.cpp
- Was: SRV_UI_097

### Object information report
- ID: REQ_UI_144
- Statement: ticad shall show a detailed text report for a selected object, covering geometry, layer, net, rule values and connectivity.
- Detail: Allegro has Show Element (Display > Element). KiCad message panel shows details of the selection. Altium uses the Properties panel and Board Insight hover.
- Found in: KiCad partial; Altium yes; OrCAD X yes; Allegro X yes
- Sources: kicad:common/widgets/msgpanel.cpp; https://www.altium.com/documentation/altium-designer/pcb/board-insight-system
- Was: SRV_UI_098

### Copy object information report
- ID: REQ_UI_145
- Statement: ticad shall copy the object information report to the clipboard as text.
- Detail: Origin requirement: the report can be copied.
- Found in: KiCad partial; Altium yes; OrCAD X yes; Allegro X yes
- Sources: kicad:common/widgets/msgpanel.cpp; https://www.altium.com/documentation/altium-designer/pcb/board-insight-system
- Was: SRV_UI_098

### Canvas edge rulers
- ID: REQ_UI_146
- Statement: ticad shall display rulers along the canvas edges, graduated in the current units relative to the active origin.
- Detail: None of the surveyed tools could be confirmed to show canvas-edge rulers in the PCB editor. KiCad measure tool draws an on-canvas ruler instead.
- Found in: KiCad no; Altium unknown; OrCAD X unknown; Allegro X unknown
- Sources: kicad:common/tool/actions.cpp
- Was: SRV_UI_100

## Properties, search and bulk editing

### Properties panel
- ID: REQ_UI_147
- Statement: ticad shall provide a dockable panel that shows and edits the properties of the current selection.
- Detail: KiCad has the Properties panel (`showProperties`). Altium Properties panel edits all selected objects together. Allegro uses Show Element and Edit > Properties, and OrCAD X Presto has a property panel.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Sources: kicad:pcbnew/widgets/pcb_properties_panel.cpp; https://altium.com/documentation/altium-designer/editing-multiple-design-objects; https://resources.pcb.cadence.com/blog/2024-cadence-techtalk-introducing-orcad-x-webinar-recap
- Was: SRV_UI_083

### Mixed-value multi-selection editing
- ID: REQ_UI_148
- Statement: ticad shall show a mixed-value marker for differing properties and apply an edit to every selected object when the selection holds more than one object type.
- Detail: Origin requirement: mixed-value display and editing across a multi-type selection.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Sources: kicad:pcbnew/widgets/pcb_properties_panel.cpp; https://altium.com/documentation/altium-designer/editing-multiple-design-objects; https://resources.pcb.cadence.com/blog/2024-cadence-techtalk-introducing-orcad-x-webinar-recap
- Was: SRV_UI_083

### Board-level properties panel
- ID: REQ_UI_149
- Statement: ticad shall show board-level settings and statistics, including units, grids, size and object counts, in the properties panel when nothing is selected.
- Detail: Altium Properties panel in Board mode shows the Grid Manager, Guide Manager, units, selection filter and board information. KiCad shows board statistics in a separate dialog (`ShowBoardStatistics`).
- Found in: KiCad partial; Altium yes; OrCAD X unknown; Allegro X unknown
- Sources: https://www.altium.com/documentation/altium-designer/pcb/environment-setup; kicad:pcbnew/tools/pcb_actions.cpp
- Was: SRV_UI_084

### Find similar objects
- ID: REQ_UI_150
- Statement: ticad shall select all objects whose chosen attributes are the same as, different from or any value relative to a reference object the user picks, within the whole board or the current selection.
- Detail: Altium has Find Similar Objects (Shift+F) with Any/Same/Different per attribute. KiCad has no direct equivalent: its search pane and global edit dialogs filter by net, netclass, layer and size.
- Found in: KiCad partial; Altium yes; OrCAD X unknown; Allegro X partial
- Sources: https://altium.com/documentation/altium-designer/find-similar-objects-tools; kicad:pcbnew/tools/global_edit_tool.cpp
- Was: SRV_UI_085

### Query expression language
- ID: REQ_UI_151
- Statement: ticad shall select and filter objects with a query expression that combines object type, layer, net, class and property comparisons using boolean logic.
- Detail: Altium has the PCB Filter panel and shares the query language with design rules. Allegro has Find by Query (since 17.2). KiCad DRC rule expressions exist but are not exposed for selection.
- Found in: KiCad no; Altium yes; OrCAD X yes; Allegro X yes
- Sources: https://altium.com/documentation/altium-designer/editing-multiple-design-objects; https://resources.pcb.cadence.com/pcb-design-blog/find-by-query-3; https://community.cadence.com/cadence_blogs_8/b/pcb/posts/find-by-name-or-find-by-query
- Was: SRV_UI_086

### Query builder
- ID: REQ_UI_152
- Statement: ticad shall provide a query builder that composes query expressions from menus and fields.
- Detail: Altium has the Query Helper and Builder.
- Found in: KiCad no; Altium yes; OrCAD X yes; Allegro X yes
- Sources: https://altium.com/documentation/altium-designer/editing-multiple-design-objects; https://resources.pcb.cadence.com/pcb-design-blog/find-by-query-3; https://community.cadence.com/cadence_blogs_8/b/pcb/posts/find-by-name-or-find-by-query
- Was: SRV_UI_086

### Saved queries and history
- ID: REQ_UI_153
- Statement: ticad shall keep a history of run queries and let the user save and reload queries.
- Detail: Allegro saves queries as .qfnd files.
- Found in: KiCad no; Altium yes; OrCAD X yes; Allegro X yes
- Sources: https://altium.com/documentation/altium-designer/editing-multiple-design-objects; https://resources.pcb.cadence.com/pcb-design-blog/find-by-query-3; https://community.cadence.com/cadence_blogs_8/b/pcb/posts/find-by-name-or-find-by-query
- Was: SRV_UI_086

### Object list view
- ID: REQ_UI_154
- Statement: ticad shall provide a tabular list of selected or filtered objects with sortable columns.
- Detail: Altium has the PCB List panel (View and Edit modes). KiCad search pane lists objects but is read-only.
- Found in: KiCad partial; Altium yes; OrCAD X unknown; Allegro X unknown
- Sources: https://altium.com/documentation/altium-designer/editing-multiple-design-objects; kicad:common/widgets/search_pane.cpp
- Was: SRV_UI_087

### In-cell editing in the object list
- ID: REQ_UI_155
- Statement: ticad shall let the user edit property values in the cells of the object list.
- Detail: Altium PCB List panel edits cells directly, with Smart Grid Insert.
- Found in: KiCad partial; Altium yes; OrCAD X unknown; Allegro X unknown
- Sources: https://altium.com/documentation/altium-designer/editing-multiple-design-objects; kicad:common/widgets/search_pane.cpp
- Was: SRV_UI_087

### Spreadsheet copy and paste
- ID: REQ_UI_156
- Statement: ticad shall copy object list rows to the clipboard and paste cell values from it.
- Detail: Altium offers Copy with Header and Smart Grid Paste (Shift+Ctrl+V).
- Found in: KiCad partial; Altium yes; OrCAD X unknown; Allegro X unknown
- Sources: https://altium.com/documentation/altium-designer/editing-multiple-design-objects; kicad:common/widgets/search_pane.cpp
- Was: SRV_UI_087

### Relative expressions in bulk edits
- ID: REQ_UI_157
- Statement: ticad shall accept relative expressions such as "current value + 0.1 mm" when the user edits a property across a selection.
- Detail: Altium uses `! + 15` syntax and Smart Edit (Formula tab).
- Found in: KiCad no; Altium yes; OrCAD X unknown; Allegro X unknown
- Sources: https://altium.com/documentation/altium-designer/editing-multiple-design-objects
- Was: SRV_UI_088

### Find-and-replace patterns in bulk edits
- ID: REQ_UI_158
- Statement: ticad shall apply string find-and-replace patterns to a text property across a selection.
- Detail: Altium uses `{old=new}` syntax and Smart Edit (Batch Replace tab).
- Found in: KiCad no; Altium yes; OrCAD X unknown; Allegro X unknown
- Sources: https://altium.com/documentation/altium-designer/editing-multiple-design-objects
- Was: SRV_UI_088

### Global edit of tracks and vias
- ID: REQ_UI_159
- Statement: ticad shall edit the properties of all tracks and vias in a scope the user selects by net, net class, layer or selection.
- Detail: KiCad has `editTracksAndVias`, `editTeardrops`, `globalDeletions` and `swapLayers`. Altium uses Find Similar with the Properties panel. Allegro has Edit > Change.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Sources: kicad:pcbnew/tools/pcb_actions.cpp; kicad:pcbnew/tools/global_edit_tool.cpp
- Was: SRV_UI_089

### Global edit of text and graphics
- ID: REQ_UI_160
- Statement: ticad shall edit the properties of all text and graphic items in a scope the user selects by layer or selection.
- Detail: KiCad has `editTextAndGraphics`.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Sources: kicad:pcbnew/tools/pcb_actions.cpp; kicad:pcbnew/tools/global_edit_tool.cpp
- Was: SRV_UI_089

### Global footprint update
- ID: REQ_UI_161
- Statement: ticad shall update or change the footprints of all components that match a footprint filter the user sets.
- Detail: KiCad has `updateFootprints` and `changeFootprints`. Allegro has global property editing.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Sources: kicad:pcbnew/tools/pcb_actions.cpp; kicad:pcbnew/tools/global_edit_tool.cpp
- Was: SRV_UI_089

### Search pane tabs
- ID: REQ_UI_162
- Statement: ticad shall provide a search pane with a tab for each of footprints, nets, text, zones, groups, drills and ratsnest.
- Detail: KiCad Search panel (`common.Interactive.search`) has handlers for FOOTPRINT, ZONE, TEXT, GROUP, NETS, RATSNEST and DRILL. Altium uses the PCB panel browse modes. OrCAD X Presto has a "search table" linked to the visibility and property panels.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Sources: kicad:pcbnew/widgets/search_handlers.h; https://www.altium.com/documentation/altium-designer/pcb/pcb-panel; https://resources.pcb.cadence.com/blog/2024-cadence-techtalk-introducing-orcad-x-webinar-recap
- Was: SRV_UI_090

### Search pane live filtering
- ID: REQ_UI_163
- Statement: ticad shall filter the rows of the search pane as the user types text.
- Detail: Origin requirement: live filtering by text.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Sources: kicad:pcbnew/widgets/search_handlers.h; https://www.altium.com/documentation/altium-designer/pcb/pcb-panel; https://resources.pcb.cadence.com/blog/2024-cadence-techtalk-introducing-orcad-x-webinar-recap
- Was: SRV_UI_090

### Text find
- ID: REQ_UI_164
- Statement: ticad shall find text in reference designators, values, fields and free text and step through the matches.
- Detail: KiCad has `find`, `findNext` and `findPrevious`. Allegro has Find by Name. Altium has Find Text.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Sources: kicad:common/tool/actions.cpp; kicad:pcbnew/dialogs/dialog_find.cpp
- Was: SRV_UI_091

### Text replace
- ID: REQ_UI_165
- Statement: ticad shall replace the text of the current match, or of all matches, with replacement text the user types.
- Detail: KiCad has `findAndReplace`, `replaceAndFindNext` and `replaceAll`. Altium has Replace.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Sources: kicad:common/tool/actions.cpp; kicad:pcbnew/dialogs/dialog_find.cpp
- Was: SRV_UI_091

### Copy and paste between boards
- ID: REQ_UI_166
- Statement: ticad shall copy objects from one board and paste them into another board or editor instance.
- Detail: KiCad has `copy`, `paste`, `duplicate` and copy or move with a reference point. Allegro has Copy/Paste between layouts.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Sources: kicad:common/tool/actions.cpp; kicad:pcbnew/tools/pcb_actions.cpp; https://resources.pcb.cadence.com/blog/whats-new-in-allegro-x
- Was: SRV_UI_092

### Paste special options
- ID: REQ_UI_167
- Statement: ticad shall let the user choose, when pasting, whether to keep or reset reference designators and nets.
- Detail: KiCad has `pasteSpecial`. Altium has Paste Special.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Sources: kicad:common/tool/actions.cpp; kicad:pcbnew/tools/pcb_actions.cpp; https://resources.pcb.cadence.com/blog/whats-new-in-allegro-x
- Was: SRV_UI_092

### Copy object data as text
- ID: REQ_UI_168
- Statement: ticad shall copy the data of selected objects to the clipboard as text.
- Detail: KiCad has `copyAsText`.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Sources: kicad:common/tool/actions.cpp; kicad:pcbnew/tools/pcb_actions.cpp; https://resources.pcb.cadence.com/blog/whats-new-in-allegro-x
- Was: SRV_UI_092

### Object locking
- ID: REQ_UI_169
- Statement: ticad shall let the user lock objects against editing and unlock them.
- Detail: KiCad has `toggleLock`, `lock` and `unlock`. Altium has a Locked property. Allegro uses Fix/Unfix.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Sources: kicad:pcbnew/tools/pcb_actions.cpp; kicad:pcbnew/widgets/panel_selection_filter_base.h
- Was: SRV_UI_093

### Locked object selectability
- ID: REQ_UI_170
- Statement: ticad shall let the user choose whether locked objects can be selected.
- Detail: KiCad has "Locked items" in the selection filter. Altium can optionally protect locked objects.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Sources: kicad:pcbnew/tools/pcb_actions.cpp; kicad:pcbnew/widgets/panel_selection_filter_base.h
- Was: SRV_UI_093

### Object grouping
- ID: REQ_UI_171
- Statement: ticad shall let the user group objects so that they select and move together.
- Detail: KiCad has `group`, `addToGroup`, `removeFromGroup` and `groupProperties`. Altium has unions. Allegro has groups and Temp Group.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Sources: kicad:common/tool/actions.cpp; https://www.altium.com/documentation/altium-designer/pcb/pcb-panel
- Was: SRV_UI_094

### Ungrouping
- ID: REQ_UI_173
- Statement: ticad shall let the user dissolve a group into its member objects.
- Detail: KiCad has `ungroup`.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Sources: kicad:common/tool/actions.cpp; https://www.altium.com/documentation/altium-designer/pcb/pcb-panel
- Was: SRV_UI_094

## Undo, history and recovery

### Undo and redo
- ID: REQ_UI_174
- Statement: ticad shall undo and redo every design change.
- Detail: KiCad has `undo` and `redo` with commit-based changes. Altium has Ctrl+Z / Ctrl+Y. Allegro has multi-level undo and redo.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Sources: kicad:common/tool/actions.cpp; https://www.altium.com/documentation/altium-designer/shortcut-keys/pcb-editors
- Was: SRV_UI_101

### Per-user undo while co-editing
- ID: REQ_UI_295
- Statement: ticad shall undo only the user's own changes while co-editing, refusing an undo and naming the collaborator when another user has since changed the same objects.
- Detail: Each peer keeps its own undo history over the shared board.
- Found in: KiCad no; Altium unknown; OrCAD X unknown; Allegro X unknown
- Sources: request:USR_021
- Was: USR_021

### Undo depth setting
- ID: REQ_UI_175
- Statement: ticad shall let the user set the number of undo steps retained.
- Detail: Altium has an undo stack size preference.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Sources: kicad:common/tool/actions.cpp; https://www.altium.com/documentation/altium-designer/shortcut-keys/pcb-editors
- Was: SRV_UI_101

### Atomic undo steps
- ID: REQ_UI_176
- Statement: ticad shall undo each user operation as a single step.
- Detail: KiCad groups changes in one commit (BOARD_COMMIT).
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Sources: kicad:common/tool/actions.cpp; https://www.altium.com/documentation/altium-designer/shortcut-keys/pcb-editors
- Was: SRV_UI_101

### Undo history list
- ID: REQ_UI_177
- Statement: ticad shall show the undo history as a list.
- Detail: None of the surveyed tools could be confirmed to have an undo-history panel. Both undo and redo stacks exist, but only step by step.
- Found in: KiCad no; Altium unknown; OrCAD X unknown; Allegro X unknown
- Sources: kicad:common/tool/actions.cpp
- Was: SRV_UI_102

### Jump to earlier undo state
- ID: REQ_UI_178
- Statement: ticad shall return the board to the state at any entry the user picks in the undo history list.
- Detail: Origin requirement: jump back to any earlier state.
- Found in: KiCad no; Altium unknown; OrCAD X unknown; Allegro X unknown
- Sources: kicad:common/tool/actions.cpp
- Was: SRV_UI_102

### Undo of in-progress steps
- ID: REQ_UI_179
- Statement: ticad shall remove the last point or segment of a multi-step operation without cancelling the operation.
- Detail: KiCad has `deleteLastPoint` and the router `UndoLastSegment`. Allegro uses Oops. Altium uses Backspace during placement.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Sources: kicad:pcbnew/tools/pcb_actions.cpp
- Was: SRV_UI_103

### Continuous crash-proof saving
- ID: REQ_UI_180
- Statement: ticad shall record every change, including an edit in progress such as a partly routed track, in a recovery journal on disk within 1 second of the change, without overwriting the board file.
- Detail: After a crash, power loss or forced kill, at most the last second of work is lost, however long ago the user last saved. Allegro keeps a journal (.jrl); KiCad and Altium save recovery copies at an interval.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Sources: kicad:include/settings/common_settings.h; kicad:pcbnew/tools/pcb_actions.cpp; request:USR_036
- Was: SRV_UI_104, USR_036

### Crash recovery
- ID: REQ_UI_181
- Statement: ticad shall restore the board from the recovery journal, including any edit in progress, when the user next opens the board or starts ticad after an abnormal exit.
- Detail: KiCad offers rescue from autosave files. Allegro keeps a journal (.jrl) and offers database recovery (DBDoctor). Altium restores from backup.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Sources: kicad:pcbnew/tools/pcb_actions.cpp; request:USR_036
- Was: SRV_UI_105, USR_036

### Local version history
- ID: REQ_UI_182
- Statement: ticad shall keep a timestamped local history of saved board versions without a version-control system.
- Detail: KiCad has LOCAL_HISTORY, which is git-backed, and zip project backups with a maximum total size. Altium has local history in the Storage Manager.
- Found in: KiCad yes; Altium yes; OrCAD X unknown; Allegro X unknown
- Sources: kicad:include/local_history.h; kicad:kicad/local_history_pane.cpp; kicad:common/dialogs/panel_common_settings_base.cpp
- Was: SRV_UI_106

### Autosaved versions in history
- ID: REQ_UI_183
- Statement: ticad shall let the user choose whether autosaved versions are added to the local version history.
- Detail: KiCad backup settings decide whether autosave commits to the local history.
- Found in: KiCad yes; Altium yes; OrCAD X unknown; Allegro X unknown
- Sources: kicad:include/local_history.h; kicad:kicad/local_history_pane.cpp; kicad:common/dialogs/panel_common_settings_base.cpp
- Was: SRV_UI_106

### Version history browsing
- ID: REQ_UI_184
- Statement: ticad shall let the user browse the local version history by timestamp.
- Detail: KiCad has the local history pane.
- Found in: KiCad yes; Altium yes; OrCAD X unknown; Allegro X unknown
- Sources: kicad:include/local_history.h; kicad:kicad/local_history_pane.cpp; kicad:common/dialogs/panel_common_settings_base.cpp
- Was: SRV_UI_106

### Version history restore
- ID: REQ_UI_185
- Statement: ticad shall restore the board to a version the user picks in the local version history.
- Detail: KiCad has DIALOG_RESTORE_LOCAL_HISTORY.
- Found in: KiCad yes; Altium yes; OrCAD X unknown; Allegro X unknown
- Sources: kicad:include/local_history.h; kicad:kicad/local_history_pane.cpp; kicad:common/dialogs/panel_common_settings_base.cpp
- Was: SRV_UI_106

### Revert to saved
- ID: REQ_UI_186
- Statement: ticad shall discard unsaved changes and reload the last saved file when the user runs the revert command.
- Detail: KiCad has `common.Control.revert`. Altium has File > Revert.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Sources: kicad:common/tool/actions.cpp
- Was: SRV_UI_107

### Board integrity check
- ID: REQ_UI_187
- Statement: ticad shall check the board database for inconsistencies such as duplicate IDs and orphaned items.
- Detail: KiCad has `repairBoard`. Allegro has DBDoctor (Tools > Database Check).
- Found in: KiCad yes; Altium unknown; OrCAD X yes; Allegro X yes
- Sources: kicad:pcbnew/tools/pcb_actions.cpp
- Was: SRV_UI_108

### Board integrity repair
- ID: REQ_UI_188
- Statement: ticad shall repair the inconsistencies found by the board integrity check.
- Detail: KiCad `repairBoard` fixes the inconsistencies it finds.
- Found in: KiCad yes; Altium unknown; OrCAD X yes; Allegro X yes
- Sources: kicad:pcbnew/tools/pcb_actions.cpp
- Was: SRV_UI_108

## Workspace, commands and preferences

### Dockable panels
- ID: REQ_UI_189
- Statement: ticad shall let the user dock, float, tab and hide every auxiliary panel.
- Detail: KiCad uses wxAUI. Altium docks panels through the Panels button. OrCAD X Presto has floating panels and condensed menus.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Sources: kicad:common/widgets/aui_json_serializer.cpp; https://resources.pcb.cadence.com/blog/2024-cadence-techtalk-introducing-orcad-x-webinar-recap
- Was: SRV_UI_109

### Panel layout persistence
- ID: REQ_UI_190
- Statement: ticad shall restore the panel layout at the next session.
- Detail: KiCad persists the layout with `aui_json_serializer`.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Sources: kicad:common/widgets/aui_json_serializer.cpp; https://resources.pcb.cadence.com/blog/2024-cadence-techtalk-introducing-orcad-x-webinar-recap
- Was: SRV_UI_109

### Panel layout reset
- ID: REQ_UI_191
- Statement: ticad shall reset the panel layout to its default on user command.
- Detail: Origin requirement: a reset option for the layout.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Sources: kicad:common/widgets/aui_json_serializer.cpp; https://resources.pcb.cadence.com/blog/2024-cadence-techtalk-introducing-orcad-x-webinar-recap
- Was: SRV_UI_109

### Multiple open boards
- ID: REQ_UI_192
- Statement: ticad shall keep more than one board open at the same time.
- Detail: KiCad uses one board per editor window. Altium has document tabs.
- Found in: KiCad partial; Altium yes; OrCAD X unknown; Allegro X unknown
- Sources: https://www.altium.com/documentation/altium-designer/pcb/your-view-of-the-board
- Was: SRV_UI_110

### Document window arrangement
- ID: REQ_UI_193
- Statement: ticad shall let the user arrange board views as tabs, as tiled windows or as separate top-level windows, including on separate monitors.
- Detail: Altium has Split Vertical and Horizontal, and floating document windows.
- Found in: KiCad partial; Altium yes; OrCAD X unknown; Allegro X unknown
- Sources: https://www.altium.com/documentation/altium-designer/pcb/your-view-of-the-board
- Was: SRV_UI_110

### Synchronised views of one board
- ID: REQ_UI_194
- Statement: ticad shall provide two or more synchronised views of the same board, each with its own zoom and layer settings.
- Detail: None of the surveyed tools could be confirmed to offer independent 2D views of one board, apart from separate 2D and 3D windows.
- Found in: KiCad no; Altium unknown; OrCAD X unknown; Allegro X unknown
- Sources: kicad:common/tool/actions.cpp
- Was: SRV_UI_111

### Context menus
- ID: REQ_UI_195
- Statement: ticad shall open a context menu, on right-click or a hotkey, with the commands for the object under the cursor, the current selection and the active tool.
- Detail: KiCad has `showContextMenu` and tool-specific menus. Altium and Allegro have right-click popup menus. The Allegro popup changes with the active command.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Sources: kicad:common/tool/actions.cpp
- Was: SRV_UI_112

### Customisable toolbars
- ID: REQ_UI_196
- Statement: ticad shall let the user add, remove and reorder toolbar buttons for any command.
- Detail: KiCad has a Toolbar Customization preferences panel. Altium has the Customize dialog with drag-and-drop commands. Allegro has customisable toolbars.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Sources: kicad:common/dialogs/panel_toolbar_customization.cpp
- Was: SRV_UI_113

### Customisable menus
- ID: REQ_UI_197
- Statement: ticad shall let the user add, remove and reorder menu entries for any command.
- Detail: Altium has the Customize dialog with drag-and-drop commands.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Sources: kicad:common/dialogs/panel_toolbar_customization.cpp
- Was: SRV_UI_113

### Command palette
- ID: REQ_UI_198
- Statement: ticad shall provide a command palette that finds any command by fuzzy matching the typed text against command names, descriptions and keywords, shows the hotkey of each match and runs the chosen command.
- Detail: Modelled on the VS Code command palette. Allegro X has added "Smart Search" (reported on the Cadence community, not fetched); Altium is unknown. KiCad has no command palette, although every command is a named TOOL_ACTION.
- Found in: KiCad no; Altium unknown; OrCAD X unknown; Allegro X partial
- Sources: https://community.cadence.com/cadence_technology_forums/pcb-design/f/allegro-x-pcb-editor/65708/new-feature-alert-smart-search-revolutionizes-designing-experience; request:USR_002
- Was: SRV_UI_114, USR_002

### Typed command line
- ID: REQ_UI_199
- Statement: ticad shall provide a command line that accepts typed commands and coordinates.
- Detail: Allegro has a command window that accepts any command name, coordinates and SKILL. KiCad has a Python console (`showPythonConsole`). Altium has a Command Line in its scripting system.
- Found in: KiCad partial; Altium partial; OrCAD X yes; Allegro X yes
- Sources: kicad:pcbnew/tools/pcb_actions.cpp
- Was: SRV_UI_115

### Command echo and messages
- ID: REQ_UI_200
- Statement: ticad shall echo each executed command and show command messages in the command line window.
- Detail: Allegro command window shows command echo and messages as described in the survey.
- Found in: KiCad partial; Altium partial; OrCAD X yes; Allegro X yes
- Sources: kicad:pcbnew/tools/pcb_actions.cpp
- Was: SRV_UI_115

### Hotkey binding for any command
- ID: REQ_UI_201
- Statement: ticad shall let the user bind any command to any key combination or multi-key sequence.
- Detail: KiCad has the hotkey editor (`panel_hotkeys_editor`). Altium uses the Customize dialog. Allegro uses funckey and alias in env files, and Allegro X adds a GUI for creating shortcut keys.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Sources: kicad:common/dialogs/panel_hotkeys_editor.cpp; kicad:common/tool/actions.cpp; https://community.cadence.com/cadence_technology_forums/pcb-design/f/allegro-x-pcb-editor/66211/easy-gui-for-shortcut-key-creation-in-allegro-x; request:USR_006
- Was: SRV_UI_116, USR_006

### Shortcut presets of other ECAD tools
- ID: REQ_UI_284
- Statement: ticad shall provide shortcut presets that reproduce the default board-editor shortcuts of KiCad, Altium Designer, OrCAD X and Allegro X.
- Detail: A user moving from another tool keeps the keys they know. KiCad can import and export hotkey files but ships no other tool's scheme.
- Found in: KiCad partial; Altium unknown; OrCAD X unknown; Allegro X unknown
- Sources: kicad:common/dialogs/panel_hotkeys_editor.cpp; request:USR_012
- Was: USR_012

### Hotkey editor search
- ID: REQ_UI_202
- Statement: ticad shall let the user search the hotkey editor by command name or key.
- Detail: Origin requirement: a searchable hotkey editor.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Sources: kicad:common/dialogs/panel_hotkeys_editor.cpp; kicad:common/tool/actions.cpp; https://community.cadence.com/cadence_technology_forums/pcb-design/f/allegro-x-pcb-editor/66211/easy-gui-for-shortcut-key-creation-in-allegro-x
- Was: SRV_UI_116

### Hotkey conflict detection
- ID: REQ_UI_203
- Statement: ticad shall warn the user when a hotkey assignment conflicts with an existing assignment.
- Detail: Origin requirement: conflict detection in the hotkey editor.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Sources: kicad:common/dialogs/panel_hotkeys_editor.cpp; kicad:common/tool/actions.cpp
- Was: SRV_UI_116

### Hotkey import and export
- ID: REQ_UI_204
- Statement: ticad shall import and export hotkey assignments as files.
- Detail: KiCad imports hotkey files.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Sources: kicad:common/dialogs/panel_hotkeys_editor.cpp; kicad:common/tool/actions.cpp
- Was: SRV_UI_116

### Printable hotkey reference
- ID: REQ_UI_205
- Statement: ticad shall produce a printable list of all hotkey assignments.
- Detail: KiCad has `listHotKeys`.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Sources: kicad:common/dialogs/panel_hotkeys_editor.cpp; kicad:common/tool/actions.cpp
- Was: SRV_UI_116

### Single-key hotkeys
- ID: REQ_UI_206
- Statement: ticad shall accept unmodified single keys as hotkeys.
- Detail: KiCad uses single-key hotkeys plus "First hotkey selects tool".
- Found in: KiCad partial; Altium yes; OrCAD X unknown; Allegro X unknown
- Sources: https://www.altium.com/documentation/altium-designer/pcb/your-view-of-the-board; kicad:pcbnew/dialogs/panel_edit_options_base.cpp
- Was: SRV_UI_117

### Multi-key hotkey sequences
- ID: REQ_UI_207
- Statement: ticad shall accept sequences of two or more keys as hotkeys.
- Detail: Altium uses menu-letter chains such as L, then a layer key, and J, then L.
- Found in: KiCad partial; Altium yes; OrCAD X unknown; Allegro X unknown
- Sources: https://www.altium.com/documentation/altium-designer/pcb/your-view-of-the-board; kicad:pcbnew/dialogs/panel_edit_options_base.cpp
- Was: SRV_UI_117

### Mouse stroke gestures
- ID: REQ_UI_208
- Statement: ticad shall run a command mapped to a mouse stroke gesture the user draws.
- Detail: Allegro has strokes (the Stroke Editor), for example drawing a "Z" to zoom. Not present in KiCad or Altium.
- Found in: KiCad no; Altium no; OrCAD X yes; Allegro X yes
- Sources: https://community.cadence.com/cadence_technology_forums/pcb-design/f/allegro-x-pcb-editor
- Was: SRV_UI_118

### Escape cancels operation
- ID: REQ_UI_209
- Statement: ticad shall cancel the current operation when the user presses Escape and leave the active tool when the user presses Escape again.
- Detail: KiCad has `common.Interactive.cancel` and `finish`. Altium uses Esc or right-click to exit placement. Allegro uses Done and Cancel in the popup.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Sources: kicad:common/tool/actions.cpp; https://www.altium.com/documentation/altium-designer/pcb/environment-setup
- Was: SRV_UI_120

### Selection tool as default tool
- ID: REQ_UI_210
- Statement: ticad shall return to the selection tool whenever no other tool is active.
- Detail: Origin requirement: the selection tool is the default state.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Sources: kicad:common/tool/actions.cpp; https://www.altium.com/documentation/altium-designer/pcb/environment-setup
- Was: SRV_UI_120

### Repeat last command
- ID: REQ_UI_211
- Statement: ticad shall repeat the last command when the user presses a hotkey.
- Detail: Allegro right-click popup offers repeating the last command. KiCad has no general repeat command. Altium could not be confirmed.
- Found in: KiCad no; Altium unknown; OrCAD X yes; Allegro X yes
- Sources: kicad:common/tool/actions.cpp
- Was: SRV_UI_121

### Non-modal notifications
- ID: REQ_UI_212
- Statement: ticad shall report outdated zone fills and board files changed on disk in non-modal notification bars.
- Detail: KiCad uses `wx_infobar` for messages such as "zones need refill" and for externally changed files.
- Found in: KiCad yes; Altium yes; OrCAD X unknown; Allegro X unknown
- Sources: kicad:common/widgets/wx_infobar.cpp
- Was: SRV_UI_122

### External file change detection
- ID: REQ_UI_213
- Statement: ticad shall offer to reload the board when the open board file changes on disk.
- Detail: KiCad watches the file and offers a reload. Altium does the same for version-controlled files.
- Found in: KiCad yes; Altium yes; OrCAD X unknown; Allegro X unknown
- Sources: kicad:common/widgets/wx_infobar.cpp
- Was: SRV_UI_123

### Central preferences dialog
- ID: REQ_UI_214
- Statement: ticad shall provide one preferences dialog that covers display, editing, mouse, grids, colours, hotkeys and plugins.
- Detail: KiCad Preferences has panels for common, mouse, hotkeys, toolbar, display, edit, origin, grid, colour, plugins and data collection. Altium has the Preferences dialog with System and PCB Editor pages. Allegro has the User Preferences Editor.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Sources: kicad:common/dialogs; kicad:pcbnew/dialogs
- Was: SRV_UI_124

### Preferences search
- ID: REQ_UI_215
- Statement: ticad shall let the user search the preferences dialog for a setting by name.
- Detail: Origin requirement: a searchable preferences dialog.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Sources: kicad:common/dialogs; kicad:pcbnew/dialogs
- Was: SRV_UI_124

### Per-page preferences reset
- ID: REQ_UI_216
- Statement: ticad shall reset the settings of one preferences page to their defaults on user command.
- Detail: Origin requirement: per-page "reset to defaults".
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Sources: kicad:common/dialogs; kicad:pcbnew/dialogs
- Was: SRV_UI_124

### Preferences export
- ID: REQ_UI_217
- Statement: ticad shall export all user preferences to a file.
- Detail: KiCad stores settings as JSON files. Altium has Preferences > Save. Allegro uses the env file and UPE.
- Found in: KiCad partial; Altium yes; OrCAD X yes; Allegro X yes
- Sources: kicad:common/settings
- Was: SRV_UI_125

### Preferences import
- ID: REQ_UI_218
- Statement: ticad shall import user preferences from a file written on another machine or by another version.
- Detail: KiCad imports settings from a previous version on first run. Altium has Preferences > Load.
- Found in: KiCad partial; Altium yes; OrCAD X yes; Allegro X yes
- Sources: kicad:common/settings
- Was: SRV_UI_125

### Named preference profiles
- ID: REQ_UI_219
- Statement: ticad shall let the user switch at run time between named preference profiles that hold layout, hotkeys and colours.
- Detail: OrCAD X Presto advertises "environment personalization". Not confirmed as switchable profiles in any surveyed tool.
- Found in: KiCad no; Altium partial; OrCAD X partial; Allegro X unknown
- Sources: https://resources.pcb.cadence.com/blog/2024-cadence-techtalk-introducing-orcad-x-webinar-recap
- Was: SRV_UI_126

### Design settings stored with the design
- ID: REQ_UI_220
- Statement: ticad shall store design-specific settings, including design rules, layer names, net classes, layer presets and grid choices, with the design and separately from user preferences.
- Detail: KiCad keeps project settings in .kicad_pro and local state in .kicad_prl. Altium stores PCB document settings in the document. Allegro stores them in the .brd database.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Sources: kicad:include/project.h
- Was: SRV_UI_127

### Session file restore
- ID: REQ_UI_221
- Statement: ticad shall let the user choose whether the files that were open when the previous session ended are reopened at the next start.
- Detail: KiCad has "Remember open files for next project launch" and a file history size setting.
- Found in: KiCad yes; Altium yes; OrCAD X unknown; Allegro X unknown
- Sources: kicad:common/dialogs/panel_common_settings_base.cpp
- Was: SRV_UI_128

### Session view restore
- ID: REQ_UI_222
- Statement: ticad shall let the user choose whether the view and layer state of reopened boards is restored.
- Detail: Origin requirement: restore view and layer state on launch.
- Found in: KiCad yes; Altium yes; OrCAD X unknown; Allegro X unknown
- Sources: kicad:common/dialogs/panel_common_settings_base.cpp
- Was: SRV_UI_128

### Path variables
- ID: REQ_UI_223
- Statement: ticad shall resolve user-defined path variables in library and model paths so that projects stay portable between machines.
- Detail: KiCad has `configurePaths` (environment variables such as KICAD*_FOOTPRINT_DIR).
- Found in: KiCad yes; Altium partial; OrCAD X yes; Allegro X yes
- Sources: kicad:common/tool/actions.cpp
- Was: SRV_UI_129

### Command line in the main window
- ID: REQ_UI_279
- Statement: ticad shall accept typed tl commands in a command line in the main window and run each one when the user enters it.
- Detail: Allegro has a command window that accepts typed commands; KiCad and Altium have scripting consoles but no command line for editor commands.
- Found in: KiCad no; Altium no; OrCAD X unknown; Allegro X yes
- Sources: request:USR_005
- Was: USR_005

### Interface design guide conformance
- ID: REQ_UI_280
- Statement: ticad shall lay out every window, panel, dialog and toolbar according to the ticad user interface design guide.
- Detail: The design guide, still to be written, is based on the KDE Human Interface Guidelines (develop.kde.org/hig, CC-BY-SA-4.0) and adds what they do not cover: the board canvas, layer colours, the tool and cursor model and the command palette. It defines the visual style, spacing, typography, iconography and layout patterns; conformance is checked by design review.
- Found in: KiCad unknown; Altium unknown; OrCAD X unknown; Allegro X unknown
- Sources: request:USR_004; https://develop.kde.org/hig/
- Was: USR_004

## Scripting, automation and APIs

### Embedded Python scripting
- ID: REQ_UI_224
- Statement: ticad shall embed a Python interpreter whose scripts read, create, modify and delete any object of the board data model.
- Detail: KiCad has a Python console (SWIG bindings, being deprecated) and action plugins. Altium has DelphiScript and JavaScript, Allegro has SKILL and Tcl; ticad uses the system's Python installation.
- Found in: KiCad yes; Altium yes; OrCAD X partial; Allegro X yes
- Sources: kicad:pcbnew/tools/pcb_actions.cpp; https://community.cadence.com/cadence_technology_forums/pcb-design/f/allegro-x-scripting-skill/41348/compare-keepout-shapes/1359543; request:USR_014; request:USR_022
- Was: SRV_UI_130, USR_014, USR_022

### Undoable script transactions
- ID: REQ_UI_225
- Statement: ticad shall undo all the changes of one script transaction as a single step.
- Detail: Origin requirement: script changes happen inside an undoable transaction.
- Found in: KiCad yes; Altium yes; OrCAD X partial; Allegro X yes
- Sources: kicad:pcbnew/tools/pcb_actions.cpp; https://community.cadence.com/cadence_technology_forums/pcb-design/f/allegro-x-scripting-skill/41348/compare-keepout-shapes/1359543
- Was: SRV_UI_130

### Out-of-process API server
- ID: REQ_UI_226
- Statement: ticad shall expose a language-neutral inter-process API through which external processes query and modify the open board.
- Detail: KiCad protobuf IPC API (api/proto) provides GetItems, CreateItems, UpdateItems, DeleteItems, HitTest, RefillZones, InteractiveMoveItems, SaveDocument and more. Altium and Cadence expose COM or SKILL IPC rather than a public protobuf or JSON API.
- Found in: KiCad yes; Altium partial; OrCAD X partial; Allegro X partial
- Sources: kicad:api/proto/board/board_commands.proto; kicad:api/proto/common/commands
- Was: SRV_UI_131

### API version reporting
- ID: REQ_UI_227
- Statement: ticad shall report its API version number to each API client.
- Detail: Origin requirement: a versioned API.
- Found in: KiCad yes; Altium partial; OrCAD X partial; Allegro X partial
- Sources: kicad:api/proto/board/board_commands.proto; kicad:api/proto/common/commands
- Was: SRV_UI_131

### API selection control
- ID: REQ_UI_228
- Statement: ticad shall let API clients read and change the selection.
- Detail: KiCad has GetSelection and AddToSelection.
- Found in: KiCad yes; Altium partial; OrCAD X partial; Allegro X partial
- Sources: kicad:api/proto/board/board_commands.proto; kicad:api/proto/common/commands
- Was: SRV_UI_131

### API command invocation
- ID: REQ_UI_229
- Statement: ticad shall let API clients run any interactive command by its identifier.
- Detail: KiCad has RunAction.
- Found in: KiCad yes; Altium partial; OrCAD X partial; Allegro X partial
- Sources: kicad:api/proto/board/board_commands.proto; kicad:api/proto/common/commands
- Was: SRV_UI_131

### API undoable commits
- ID: REQ_UI_230
- Statement: ticad shall group the changes made by an API client between begin and end commit calls into one undoable step.
- Detail: KiCad has BeginCommit and EndCommit.
- Found in: KiCad yes; Altium partial; OrCAD X partial; Allegro X partial
- Sources: kicad:api/proto/board/board_commands.proto; kicad:api/proto/common/commands
- Was: SRV_UI_131

### Plugin command registration
- ID: REQ_UI_231
- Statement: ticad shall let plugins register commands with names, icons, hotkeys, toolbar buttons and menu entries.
- Detail: KiCad has action plugins and the plugin settings panel. Altium has extensions and script projects. Allegro adds menus through SKILL.
- Found in: KiCad yes; Altium yes; OrCAD X partial; Allegro X yes
- Sources: kicad:pcbnew/dialogs/panel_pcbnew_action_plugins.cpp; kicad:common/dialogs/panel_plugin_settings.cpp; kicad:kicad/pcm
- Was: SRV_UI_132

### Plugin reload
- ID: REQ_UI_232
- Statement: ticad shall reload the plugin list without restarting.
- Detail: KiCad has `pluginsReload` and `pluginsShowFolder`.
- Found in: KiCad yes; Altium yes; OrCAD X partial; Allegro X yes
- Sources: kicad:pcbnew/dialogs/panel_pcbnew_action_plugins.cpp; kicad:common/dialogs/panel_plugin_settings.cpp; kicad:kicad/pcm
- Was: SRV_UI_132

### Plugin package manager
- ID: REQ_UI_233
- Statement: ticad shall provide a package manager that discovers, installs, updates and removes plugins and content from repositories.
- Detail: KiCad has the Plugin and Content Manager (PCM), with repository support.
- Found in: KiCad yes; Altium partial; OrCAD X unknown; Allegro X unknown
- Sources: kicad:kicad/pcm; kicad:common/dialogs/panel_packages_and_updates.cpp
- Was: SRV_UI_133

### Macro recording and replay
- ID: REQ_UI_234
- Statement: ticad shall record a sequence of user interactions as a script and replay it.
- Detail: Allegro has File > Script record and replay, and a journal file. KiCad and Altium have no recorder.
- Found in: KiCad no; Altium no; OrCAD X yes; Allegro X yes
- Sources: kicad:pcbnew/tools/pcb_actions.cpp
- Was: SRV_UI_134

### Command-line scripted edits
- ID: REQ_UI_235
- Statement: ticad shall run scripted board edits from the command line without opening a graphical window.
- Detail: KiCad has `kicad-cli` and a jobs runner. Allegro offers batch command-line utilities. Altium uses OutJobs inside the GUI or its automation services.
- Found in: KiCad yes; Altium partial; OrCAD X partial; Allegro X yes
- Sources: kicad:kicad/kicad_cli.cpp; kicad:kicad/jobs_runner.cpp
- Was: SRV_UI_135

### Stable command identifiers
- ID: REQ_UI_236
- Statement: ticad shall give every interactive command a stable identifier that scripts, hotkeys, menus, toolbars and the API use to invoke it.
- Detail: KiCad TOOL_ACTION names (for example `pcbnew.Control.flipBoard`) are invocable through `RunAction` in the IPC API. Allegro command names can be typed or scripted.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Sources: kicad:pcbnew/tools/pcb_actions.cpp; kicad:api/proto/common/commands
- Was: SRV_UI_136

### API access to view state
- ID: REQ_UI_237
- Statement: ticad shall let API clients read and set the visible layers, the active layer, the appearance settings, the view extents and the highlighting.
- Detail: KiCad IPC API has GetVisibleLayers/SetVisibleLayers, GetActiveLayer/SetActiveLayer, Get/SetBoardEditorAppearanceSettings and RefreshEditor.
- Found in: KiCad yes; Altium yes; OrCAD X partial; Allegro X yes
- Sources: kicad:api/proto/board/board_commands.proto
- Was: SRV_UI_137

### MCP tool for every command
- ID: REQ_UI_277
- Statement: ticad shall expose every command a user can perform as an MCP tool with the same parameters, options and effects as the interactive command.
- Detail: No surveyed tool ships a built-in MCP server; KiCad exposes part of its editor through an IPC API.
- Found in: KiCad no; Altium no; OrCAD X no; Allegro X no
- Sources: request:USR_001
- Was: USR_001

### Command-language equivalent for every command
- ID: REQ_UI_278
- Statement: ticad shall provide a tl command for every command a user can perform, with the same parameters, options and effects as the interactive command.
- Detail: tl is ticad's text command language; each command's ID is its tl long name and existing short forms stay as aliases. Allegro records interactive commands as replayable script lines; KiCad and Altium reach part of their commands through scripting APIs.
- Found in: KiCad partial; Altium partial; OrCAD X unknown; Allegro X partial
- Sources: request:USR_001; request:USR_011
- Was: USR_001, USR_011

## Project, version control, collaboration and compare

### Project context
- ID: REQ_UI_238
- Statement: ticad shall open a board in a project context that shows the related files, including board, rules, libraries and outputs.
- Detail: KiCad has the project manager with a project tree and `showProjectManager`. Altium has the Projects panel. Allegro uses Project Manager and Workflow Manager.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Sources: kicad:kicad/project_tree_pane.cpp; kicad:common/tool/actions.cpp
- Was: SRV_UI_138

### Recent projects list
- ID: REQ_UI_239
- Statement: ticad shall list recently opened projects.
- Detail: Origin requirement: recent projects.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Sources: kicad:kicad/project_tree_pane.cpp; kicad:common/tool/actions.cpp
- Was: SRV_UI_138

### Native Git operations
- ID: REQ_UI_240
- Statement: ticad shall perform the Git operations init, clone, status, stage, commit, push, pull, fetch, branch, switch, merge, rebase, tag, stash and revert on a project from within ticad.
- Detail: KiCad common/git handlers cover init, clone, add, remove, commit, push, pull, sync, branch, switch branch, revert, resolve conflict, status and compare. Altium has Git and SVN in the Storage Manager, plus Altium 365 Workspace. Allegro integrates with Pulse version control.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Sources: kicad:common/git; https://community.cadence.com/cadence_blogs_8/b/pcb/posts/team-design-with-allegro-symphony-and-allegro-pulse; request:USR_019
- Was: SRV_UI_139, USR_019

### Per-file version-control status
- ID: REQ_UI_241
- Statement: ticad shall show the version-control status of each file in the project tree.
- Detail: Origin requirement: per-file status shown in the project tree.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Sources: kicad:common/git; https://community.cadence.com/cadence_blogs_8/b/pcb/posts/team-design-with-allegro-symphony-and-allegro-pulse
- Was: SRV_UI_139

### Board-aware three-way merge
- ID: REQ_UI_291
- Statement: ticad shall merge two Git branches of a board object by object against their common ancestor and show each conflicting object on the canvas for the user to resolve.
- Detail: A text merge of the board file can produce a valid-looking but broken board; merging at object level avoids that. KiCad resolves Git conflicts per file only.
- Found in: KiCad partial; Altium unknown; OrCAD X unknown; Allegro X unknown
- Sources: kicad:common/git; request:USR_019
- Was: USR_019

### Commit history graph
- ID: REQ_UI_292
- Statement: ticad shall show the project's commit history as a branch graph and open the board comparison of REQ_RUL_203 between any two commits the user picks.
- Detail: Diffing against the working copy, a branch or a tag uses the same comparison.
- Found in: KiCad partial; Altium unknown; OrCAD X unknown; Allegro X unknown
- Sources: kicad:common/git; request:USR_019
- Was: USR_019

### Text-based board format
- ID: REQ_UI_242
- Statement: ticad shall store the board in a text-based file format.
- Detail: KiCad uses an S-expression .kicad_pcb file. Altium and Allegro formats are binary or proprietary.
- Found in: KiCad yes; Altium no; OrCAD X no; Allegro X no
- Sources: kicad:include/local_history.h; kicad:common/io/kicad
- Was: SRV_UI_140

### Deterministic board file output
- ID: REQ_UI_243
- Statement: ticad shall write byte-identical board files when the user saves an unchanged board repeatedly.
- Detail: KiCad produces prettified, deterministic output, so line-based diffs and merges are meaningful.
- Found in: KiCad yes; Altium no; OrCAD X no; Allegro X no
- Sources: kicad:include/local_history.h; kicad:common/io/kicad
- Was: SRV_UI_140

### Real-time peer-to-peer co-editing
- ID: REQ_UI_244
- Statement: ticad shall let users connect their ticad directly to a host user's ticad and edit the same board together in real time, without a central server.
- Detail: One peer hosts the session and holds the authoritative board; others join by address or invitation. Allegro's Symphony uses a shared database server and Altium merges local copies through its Workspace; this is closer to game networking. An agent session is a peer like any other.
- Found in: KiCad no; Altium partial; OrCAD X partial; Allegro X yes
- Sources: https://resources.pcb.cadence.com/team-design/getting-started-with-symphony-team-design; https://www.altium.com/documentation/altium-designer/pcb/codesign; https://www.goengineer.com/en-us/orcad-x-presto-pcb-editor; https://altium.com/documentation/altium-designer/collaborators-visualization-conflict-prevention; request:USR_018
- Was: SRV_UI_142, SRV_UI_144, USR_018

### Concurrent edit conflict handling
- ID: REQ_UI_245
- Statement: ticad shall prevent or resolve conflicts between simultaneous edits of the same object by different users.
- Detail: Allegro gives exclusive Constraint Manager access. Altium uses soft locks.
- Found in: KiCad no; Altium partial; OrCAD X partial; Allegro X yes
- Sources: https://resources.pcb.cadence.com/team-design/getting-started-with-symphony-team-design; https://www.altium.com/documentation/altium-designer/pcb/codesign; https://www.goengineer.com/en-us/orcad-x-presto-pcb-editor; https://altium.com/documentation/altium-designer/collaborators-visualization-conflict-prevention; request:USR_018
- Was: SRV_UI_142, SRV_UI_144, USR_018

### Collaborator visibility
- ID: REQ_UI_247
- Statement: ticad shall show each collaborator's name, pointer, selection, active tool and route in progress on the canvas while they edit.
- Detail: Altium has collaborator visualisation.
- Found in: KiCad no; Altium yes; OrCAD X unknown; Allegro X partial
- Sources: https://altium.com/documentation/altium-designer/collaborators-visualization-conflict-prevention; request:USR_018
- Was: SRV_UI_144, USR_018

### Immediate local edits while co-editing
- ID: REQ_UI_286
- Statement: ticad shall apply a user's own edits locally under the response limit of REQ_UI_281 while co-editing, and correct them when the host rejects or reorders them.
- Detail: Client-side prediction with host reconciliation, as in networked games: the network round trip never delays the user's own feedback.
- Found in: KiCad no; Altium unknown; OrCAD X unknown; Allegro X unknown
- Sources: request:USR_018
- Was: USR_018

### Remote edit latency
- ID: REQ_UI_287
- Statement: ticad shall show a collaborator's edit within 50 milliseconds plus the one-way network latency between the two peers.
- Detail: Measured on a local network and with injected latency; pointer and route-in-progress updates count as edits.
- Found in: KiCad no; Altium unknown; OrCAD X unknown; Allegro X unknown
- Sources: request:USR_018
- Was: USR_018

### Co-editing session size
- ID: REQ_UI_288
- Statement: ticad shall support at least 8 users co-editing one board while meeting REQ_UI_286 and REQ_UI_287.
- Detail: The number is a starting target to be revised from measurement.
- Found in: KiCad no; Altium unknown; OrCAD X unknown; Allegro X unknown
- Sources: request:USR_018
- Was: USR_018

### Secure co-editing connections
- ID: REQ_UI_289
- Statement: ticad shall encrypt co-editing traffic and admit a peer only with an invitation or a key that the host has accepted.
- Detail: Peers connect directly, so each connection is authenticated end to end rather than through a server.
- Found in: KiCad no; Altium unknown; OrCAD X unknown; Allegro X unknown
- Sources: request:USR_018
- Was: USR_018

### Rejoining a co-editing session
- ID: REQ_UI_290
- Statement: ticad shall let a peer that loses its connection rejoin the session and keep the edits it made while disconnected, reconciled with the host's board.
- Detail: Edits made offline are replayed against the host's board; those that conflict are shown for the user to resolve.
- Found in: KiCad no; Altium unknown; OrCAD X unknown; Allegro X unknown
- Sources: request:USR_018
- Was: USR_018

### Review comments
- ID: REQ_UI_249
- Statement: ticad shall let reviewers attach threaded comments to locations or objects on the board.
- Detail: Altium 365 comments appear in Altium Designer and in the web viewer. OrCAD X advertises on-design collaboration tools. KiCad has no review comments, only text and graphics on user layers.
- Found in: KiCad no; Altium yes; OrCAD X yes; Allegro X unknown
- Sources: https://resources.altium.com/p/pcb-design-review-and-collaboration-altium-concord-pro; https://www.goengineer.com/en-us/orcad-x-presto-pcb-editor
- Was: SRV_UI_145

### Comment display
- ID: REQ_UI_250
- Statement: ticad shall show comments on the canvas and in a comments panel.
- Detail: Origin requirement: comments shown on the canvas and in a comments panel.
- Found in: KiCad no; Altium yes; OrCAD X yes; Allegro X unknown
- Sources: https://resources.altium.com/p/pcb-design-review-and-collaboration-altium-concord-pro; https://www.goengineer.com/en-us/orcad-x-presto-pcb-editor
- Was: SRV_UI_145

### Comment resolve and assign states
- ID: REQ_UI_251
- Statement: ticad shall let the user mark a comment as resolved and assign it to a person.
- Detail: Origin requirement: resolve and assign states.
- Found in: KiCad no; Altium yes; OrCAD X yes; Allegro X unknown
- Sources: https://resources.altium.com/p/pcb-design-review-and-collaboration-altium-concord-pro; https://www.goengineer.com/en-us/orcad-x-presto-pcb-editor
- Was: SRV_UI_145

### Read-only viewer mode
- ID: REQ_UI_252
- Statement: ticad shall open a board in a read-only viewer mode that offers navigation, measurement, search and comments but no editing.
- Detail: Allegro has the Free Physical Viewer. Altium has the 365 Viewer. KiCad can open boards read-only.
- Found in: KiCad partial; Altium yes; OrCAD X yes; Allegro X yes
- Sources: https://community.cadence.com/cadence_technology_forums/pcb-design/f/allegro-x-pcb-editor/65230/allegro-free-physical-viewer---how-to-export-copy-search-panel/1406401
- Was: SRV_UI_146

## Performance, platform and help

### Large-board pan and zoom rate
- ID: REQ_UI_253
- Statement: ticad shall pan and zoom at 30 frames per second or more on a board of at least 20,000 components, 200,000 track segments and 50 layers when rendering on a GPU.
- Detail: Cadence advertises 20x faster load and 10x lower memory on large designs in OrCAD X. KiCad uses view caching and incremental connectivity. The thresholds are proposed targets, not vendor figures.
- Found in: KiCad partial; Altium yes; OrCAD X yes; Allegro X yes
- Sources: https://www.goengineer.com/en-us/orcad-x-presto-pcb-editor; request:USR_016
- Was: SRV_UI_147, USR_016

### Multi-core scaling of long operations
- ID: REQ_UI_293
- Statement: ticad shall run full DRC, full zone fill, a connectivity rebuild and fabrication output on the largest reference board with a serial fraction of at most 10 per cent for each operation, and with identical results at every thread count.
- Detail: The serial fraction is fitted by Amdahl's law to times at 1 thread and at each physical core count of a quiet measuring machine with at least 4 physical cores, threads pinned to separate cores. Full DRC includes building the spatial index and excludes board load (file parsing). Ten per cent serial is about 4.0 times on 6 cores, 4.7 on 8 and 6.4 on 16, so the bound does not depend on the measuring machine.
- Found in: KiCad partial; Altium unknown; OrCAD X unknown; Allegro X unknown
- Sources: kicad:include/thread_pool.h; request:USR_013; request:USR_034
- Was: USR_013, USR_034

### Worker thread limit
- ID: REQ_UI_294
- Statement: ticad shall let the user set the maximum number of CPU threads it uses for background work.
- Detail: Lets ticad share a machine with other heavy jobs. The default is every available core.
- Found in: KiCad unknown; Altium unknown; OrCAD X unknown; Allegro X unknown
- Sources: request:USR_013
- Was: USR_013

### GPU compute for heavy operations
- ID: REQ_UI_296
- Statement: ticad shall run the data-parallel stages of DRC, zone fill, connectivity rebuild, routing search, placement scoring and output rasterisation on the GPU wherever the GPU completes a stage faster than the CPU worker pool.
- Detail: Measured per stage with GPU compute on and off on the reference boards. Broad-phase pair finding, rasterisation, distance fields and cost grids gain most; exact polygon operations may stay on the CPU.
- Found in: KiCad no; Altium unknown; OrCAD X unknown; Allegro X unknown
- Sources: request:USR_028
- Was: USR_028

### Identical results on GPU and CPU
- ID: REQ_UI_297
- Statement: ticad shall produce identical DRC, zone fill, connectivity, routing and output results whether a stage runs on the GPU or on the CPU.
- Detail: The GPU finds candidates and the CPU confirms them with exact integer geometry, so results never depend on GPU floating point, the GPU model or the software renderer.
- Found in: KiCad no; Altium unknown; OrCAD X unknown; Allegro X unknown
- Sources: request:USR_028
- Was: USR_028

### Multiple GPUs
- ID: REQ_UI_298
- Statement: ticad shall use every available GPU, with canvas rendering on one GPU and compute work spread over the others, so that compute work never delays a canvas frame.
- Detail: With one GPU, rendering and compute share it and rendering has priority. The user can choose which GPU renders and which GPUs compute.
- Found in: KiCad no; Altium unknown; OrCAD X unknown; Allegro X unknown
- Sources: request:USR_029
- Was: USR_029

### Long operation progress indication
- ID: REQ_UI_255
- Statement: ticad shall show a progress indicator during zone fill, DRC, board load and connectivity update.
- Detail: KiCad has progress reporters (`wx_progress_reporters`).
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Sources: kicad:common/widgets/wx_progress_reporters.cpp
- Was: SRV_UI_148

### Long operation cancellation
- ID: REQ_UI_256
- Statement: ticad shall let the user cancel zone fill, DRC, board load and connectivity update while they run.
- Detail: Origin requirement: long operations are cancellable.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Sources: kicad:common/widgets/wx_progress_reporters.cpp
- Was: SRV_UI_148

### Portability to Windows and macOS
- ID: REQ_UI_258
- Statement: ticad shall keep operating-system-specific code behind a platform layer so that it can be built for Windows and macOS without changes elsewhere.
- Detail: Linux is the only platform built and tested (REQ_UI_282); Windows and macOS are kept possible, not supported. KiCad runs natively on all three; Altium and OrCAD X run on Windows only.
- Found in: KiCad yes; Altium no; OrCAD X no; Allegro X partial
- Sources: kicad:README.md; request:USR_015
- Was: SRV_UI_149, USR_015

### Platform-independent board files
- ID: REQ_UI_259
- Statement: ticad shall read and write identical board files on every platform it runs on.
- Detail: Origin requirement: the same file format and features on all platforms.
- Found in: KiCad yes; Altium no; OrCAD X no; Allegro X partial
- Sources: kicad:README.md
- Was: SRV_UI_149

### UI language selection
- ID: REQ_UI_260
- Statement: ticad shall let the user switch the UI language, with every UI string translatable.
- Detail: KiCad uses `_()` and `_HKI()` translated strings and has a translation/ directory with many languages. Altium is localised into several languages, including Chinese, Japanese and German.
- Found in: KiCad yes; Altium yes; OrCAD X partial; Allegro X partial
- Sources: kicad:translation; kicad:pcbnew/widgets/appearance_controls.cpp
- Was: SRV_UI_150

### Unicode text in designs
- ID: REQ_UI_261
- Statement: ticad shall store and display Unicode text in board objects.
- Detail: Origin requirement: Unicode text in designs.
- Found in: KiCad yes; Altium yes; OrCAD X partial; Allegro X partial
- Sources: kicad:translation; kicad:pcbnew/widgets/appearance_controls.cpp
- Was: SRV_UI_150

### Locale-independent number parsing
- ID: REQ_UI_262
- Statement: ticad shall parse numeric input the same way under every system locale.
- Detail: Origin requirement: locale-independent number parsing.
- Found in: KiCad yes; Altium yes; OrCAD X partial; Allegro X partial
- Sources: kicad:translation; kicad:pcbnew/widgets/appearance_controls.cpp
- Was: SRV_UI_150

### Keyboard-only operation
- ID: REQ_UI_263
- Statement: ticad shall let the user run every command and enter all of its parameters with the keyboard alone.
- Detail: KiCad partially supports this through wxWidgets native controls and alternating table row colours. No surveyed tool documents canvas accessibility.
- Found in: KiCad partial; Altium unknown; OrCAD X unknown; Allegro X unknown
- Sources: kicad:common/dialogs/panel_common_settings_base.cpp; request:USR_005
- Was: SRV_UI_151, USR_005

### Screen-reader labels
- ID: REQ_UI_264
- Statement: ticad shall give every control a label that screen readers can read.
- Detail: Origin requirement: screen-reader labels on controls.
- Found in: KiCad partial; Altium unknown; OrCAD X unknown; Allegro X unknown
- Sources: kicad:common/dialogs/panel_common_settings_base.cpp
- Was: SRV_UI_151

### Colour-blind colour presets
- ID: REQ_UI_265
- Statement: ticad shall ship a dark and a light colour preset in which every pair of layer colours remains distinguishable under protanopia, deuteranopia and tritanopia.
- Detail: The default colours follow the industry convention (REQ_UI_283) and are not colour-blind safe; these presets are the alternative. The UI design guide gives the measure (a minimum CIEDE2000 colour difference under each simulation).
- Found in: KiCad partial; Altium unknown; OrCAD X unknown; Allegro X unknown
- Sources: kicad:common/dialogs/panel_common_settings_base.cpp; request:USR_010
- Was: SRV_UI_151, USR_010

### Industry-standard default layer colours
- ID: REQ_UI_283
- Statement: ticad shall use the layer colours of the KiCad default colour theme as its default canvas colours.
- Detail: Red top copper, blue bottom copper and pale yellow top silkscreen on a dark background are the colours most ECAD users know; the exact values are tabulated in the UI design guide. The user can change every colour (REQ_UI_089).
- Found in: KiCad yes; Altium unknown; OrCAD X unknown; Allegro X unknown
- Sources: kicad:common/settings/builtin_color_themes.h; request:USR_010
- Was: USR_010

### Scalable UI fonts
- ID: REQ_UI_266
- Statement: ticad shall let the user scale the UI fonts.
- Detail: Origin requirement: scalable UI fonts.
- Found in: KiCad partial; Altium unknown; OrCAD X unknown; Allegro X unknown
- Sources: kicad:common/dialogs/panel_common_settings_base.cpp
- Was: SRV_UI_151

### Documentation links
- ID: REQ_UI_267
- Statement: ticad shall open the documentation page of a dialog or command when the user requests help for it.
- Detail: KiCad has `help` and `gettingStarted`. Altium can press F1 over any command or panel for context help.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Sources: kicad:common/tool/actions.cpp
- Was: SRV_UI_152

### Command tooltips
- ID: REQ_UI_268
- Statement: ticad shall show a tooltip with the description and hotkey of a command when the user hovers over it.
- Detail: KiCad TOOL_ACTIONs carry a tooltip, and `listHotKeys` lists hotkeys.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Sources: kicad:common/tool/actions.cpp
- Was: SRV_UI_152

### Project templates
- ID: REQ_UI_269
- Statement: ticad shall offer project templates when the user creates a project.
- Detail: KiCad has project templates (`project_template`). Altium has getting-started tutorials and example projects.
- Found in: KiCad partial; Altium yes; OrCAD X yes; Allegro X partial
- Sources: kicad:kicad/project_template.cpp; kicad:demos
- Was: SRV_UI_153

### Sample designs
- ID: REQ_UI_270
- Statement: ticad shall ship sample designs that the user can open.
- Detail: KiCad has demos.
- Found in: KiCad partial; Altium yes; OrCAD X yes; Allegro X partial
- Sources: kicad:kicad/project_template.cpp; kicad:demos
- Was: SRV_UI_153

### First-run tour
- ID: REQ_UI_271
- Statement: ticad shall offer a tour of the main panels and navigation on first launch.
- Detail: KiCad has `gettingStarted`.
- Found in: KiCad partial; Altium yes; OrCAD X yes; Allegro X partial
- Sources: kicad:kicad/project_template.cpp; kicad:demos
- Was: SRV_UI_153

### Update notification
- ID: REQ_UI_272
- Statement: ticad shall notify the user when a newer ticad release is published on the ticad GitHub releases page, and when installed plugins have updates.
- Detail: The release check reads the GitHub releases of the ticad repository; REQ_UI_273 turns it off. KiCad has update_manager.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Sources: kicad:kicad/update_manager.cpp; kicad:common/dialogs/panel_packages_and_updates.cpp; request:USR_032
- Was: SRV_UI_154, USR_032

### Update notification opt-out
- ID: REQ_UI_273
- Statement: ticad shall let the user disable update notifications.
- Detail: KiCad has "Packages and Updates" preferences.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Sources: kicad:kicad/update_manager.cpp; kicad:common/dialogs/panel_packages_and_updates.cpp
- Was: SRV_UI_154

### Crash reports as GitHub issues
- ID: REQ_UI_274
- Statement: ticad shall open, after a crash and only with the user's consent, a pre-filled issue on the ticad GitHub repository containing the crash report for the user to review and submit.
- Detail: The report (version, platform, backtrace, recent commands, no board content unless the user attaches it) is shown in full before anything leaves the machine. KiCad has a data collection panel.
- Found in: KiCad yes; Altium unknown; OrCAD X unknown; Allegro X unknown
- Sources: kicad:common/dialogs/panel_data_collection.cpp; kicad:common/tool/actions.cpp; request:USR_033
- Was: SRV_UI_155, USR_033

### Opt-in usage data
- ID: REQ_UI_275
- Statement: ticad shall send anonymous usage data only after the user opts in.
- Detail: KiCad has a "Data collection" preferences panel.
- Found in: KiCad yes; Altium unknown; OrCAD X unknown; Allegro X unknown
- Sources: kicad:common/dialogs/panel_data_collection.cpp; kicad:common/tool/actions.cpp
- Was: SRV_UI_155

### Bug report command
- ID: REQ_UI_276
- Statement: ticad shall open a bug report pre-filled with the ticad version information when the user runs the report-bug command.
- Detail: KiCad has `reportBug`.
- Found in: KiCad yes; Altium unknown; OrCAD X unknown; Allegro X unknown
- Sources: kicad:common/dialogs/panel_data_collection.cpp; kicad:common/tool/actions.cpp
- Was: SRV_UI_155

### Input response within 5 ms
- ID: REQ_UI_281
- Statement: ticad shall show a visible response to every user input within 5 milliseconds on any board when rendering on a GPU, including while a long operation runs.
- Detail: The limit is a maximum, not an average, so ticad never stalls and then catches up in a burst mid-click; a long operation shows its progress within the limit but does not have to finish within it. This replaces the survey's 100 ms targets for selection feedback and for input during long operations.
- Found in: KiCad unknown; Altium unknown; OrCAD X unknown; Allegro X unknown
- Sources: request:USR_003; request:USR_009; https://www.goengineer.com/en-us/orcad-x-presto-pcb-editor; kicad:common/widgets/wx_progress_reporters.cpp; request:USR_016
- Was: USR_003, USR_009, SRV_UI_147, SRV_UI_148, USR_016

### Linux on any current GPU
- ID: REQ_UI_282
- Statement: ticad shall run on Linux on any GPU whose driver supports Vulkan 1.2 or later.
- Detail: A current GPU is taken to mean one with a Vulkan 1.2 driver. Altium and OrCAD X run on Windows only; KiCad runs on Linux with OpenGL.
- Found in: KiCad partial; Altium no; OrCAD X no; Allegro X partial
- Sources: request:USR_008
- Was: USR_008

