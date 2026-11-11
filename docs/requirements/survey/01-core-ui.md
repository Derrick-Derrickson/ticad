# 01 Core user interface, navigation and editing framework

Scope: PCB editor canvas, navigation, grids and snapping, layer and net display, selection, inspection and bulk editing, measurement, undo and recovery, workspace, customisation, automation, collaboration, and platform qualities.

Notes on evidence:
- KiCad paths are relative to `/home/tom/dev/ticad/third_party/kicad` (KiCad 10 source). The action IDs quoted (for example `common.Control.zoomFitScreen`) come from `common/tool/actions.cpp` and `pcbnew/tools/pcb_actions.cpp`.
- Altium items come from the public Altium Designer documentation (current version pages).
- Cadence's community and docs portals block automated fetching, and the full user guides sit behind a login. Where a Cadence item is marked "yes" without a fetched page, it rests on long-standing, publicly documented behaviour of the Allegro PCB Editor. OrCAD X PCB Designer uses the same editor engine and .brd database as Allegro X (see the Cadence FAQ cited below). OrCAD X Presto is a simplified UI on top of that engine. Use "unknown" where neither could be confirmed.

## Canvas and rendering

### Hardware-accelerated canvas
- Statement: The editor shall render the board canvas with GPU acceleration and fall back to a software renderer when acceleration is unavailable.
- Detail: KiCad offers "Accelerated Graphics" (OpenGL) and "Fallback Graphics" (Cairo), selectable at run time. Altium uses DirectX, and its 3D mode needs DirectX 9 with Shader Model 3. Allegro X / OrCAD X advertise a new graphics engine with faster 3D rendering (the vendor claims up to 40x) and faster loading.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: common/widgets/gal_options_panel_base.cpp; https://www.altium.com/documentation/altium-designer/pcb/your-view-of-the-board; https://www.goengineer.com/en-us/orcad-x-presto-pcb-editor

### Antialiasing and rendering quality settings
- Statement: The editor shall let the user choose the antialiasing quality, including turning it off, to trade quality against speed.
- Detail: KiCad's choices are "No Antialiasing", "Fast Antialiasing" and "High Quality Antialiasing". Altium sets display quality under PCB Editor – Display preferences.
- Found in: KiCad yes; Altium yes; OrCAD X unknown; Allegro X unknown
- Priority: should
- Sources: common/widgets/gal_options_panel_base.cpp; https://altium.com/documentation/altium-designer/pcb-editor-display-preferences

### HiDPI and canvas scaling
- Statement: The editor shall render correctly on high-DPI displays and let the user override canvas and icon scale.
- Detail: KiCad has "Canvas scale", "Apply icon scaling to fonts" and toolbar icon size settings.
- Found in: KiCad yes; Altium yes; OrCAD X unknown; Allegro X unknown
- Priority: must
- Sources: common/dialogs/panel_common_settings_base.cpp

### Item display modes (filled, outline, sketch)
- Statement: The editor shall let the user switch tracks, pads, vias, zones, graphics and text independently between filled and outline (sketch) display.
- Detail: KiCad has the actions `trackDisplayMode`, `padDisplayMode`, `viaDisplayMode`, `graphicOutlines`, `textOutlines`, and the zone display modes `zoneDisplayEnable`, `zoneDisplayOutlines` and `zoneDisplayTesselation`. Altium has a "Draft" checkbox per object type in View Configuration > View Options. Allegro has filled or unfilled pad and shape display options (Setup > Design Parameters > Display).
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: pcbnew/tools/pcb_actions.cpp; https://www.altium.com/documentation/altium-designer/pcb/your-view-of-the-board

### Per-object-type and per-layer transparency
- Statement: The editor shall support adjustable opacity per layer and per object class.
- Detail: KiCad has a per-layer opacity in the Appearance panel and per-type opacity for tracks, vias, pads, zones, images and filled shapes, plus the actions `layerAlphaInc` and `layerAlphaDec`. Altium has a Transparency value per object type and the Object Visibility dialog for per-layer or per-object transparency. Allegro has global and shape transparency in the Color dialog.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: pcbnew/widgets/appearance_controls.cpp; https://www.altium.com/documentation/altium-designer/pcb/object-layer-transparency; https://community.cadence.com/cadence_blogs_8/b/pcb/posts/easier-design-work-through-colors-patterns-and-visibility

### High-contrast / single-layer mode
- Statement: The editor shall provide a mode that emphasises the active layer and either dims or hides the other layers, with a hotkey to cycle the modes.
- Detail: KiCad has `highContrastMode` and `highContrastModeCycle` (normal, dim, hide) and a configurable "High-contrast mode dimming factor". Altium's Shift+S cycles "Hide Other Layers", "Gray Scale Other Layers" and "Monochrome Other Layers", and Ctrl+click on an eye icon keeps a layer visible in single-layer mode. Allegro's "Shadow mode" dims inactive layers.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: common/tool/actions.cpp; common/widgets/gal_options_panel_base.cpp; https://www.altium.com/documentation/altium-designer/pcb/your-view-of-the-board; https://community.cadence.com/cadence_blogs_8/b/pcb/posts/easier-design-work-through-colors-patterns-and-visibility

### Flip-board (view from bottom)
- Statement: The editor shall display the board mirrored as seen from the bottom side, keep full editing available, and keep output coordinates in top-view convention.
- Detail: KiCad has `pcbnew.Control.flipBoard`. Altium has View » Flip Board (Ctrl+F): the X direction reverses and layer draw order swaps in pairs. Allegro has View > Flip Design.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: pcbnew/tools/pcb_actions.cpp; https://www.altium.com/documentation/altium-designer/pcb/your-view-of-the-board

### Layer draw order follows the active layer
- Statement: The editor shall draw the active layer above all others, and draw same-side layers in a consistent order when flipped.
- Detail: KiCad raises the active layer to the top of the GAL draw order. Altium swaps layer draw order in pairs when the board is flipped.
- Found in: KiCad yes; Altium yes; OrCAD X unknown; Allegro X unknown
- Priority: must
- Sources: pcbnew/widgets/appearance_controls.cpp; https://www.altium.com/documentation/altium-designer/pcb/your-view-of-the-board

### Clearance outline display
- Statement: The editor shall optionally draw clearance outlines around pads, tracks and vias, during routing and editing or always.
- Detail: KiCad's options include "Show pad clearance", "Show when routing", "Show when routing and editing", "Show always" and "Show when routing w/ via clearance at end".
- Found in: KiCad yes; Altium partial; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: pcbnew/dialogs/panel_display_options_base.cpp

### In-canvas labels for nets, pads and vias
- Statement: The editor shall show net names on tracks, pads and vias, pad numbers, and via layer spans when zoomed in far enough to read them.
- Detail: KiCad has "Net names: Show on pads / tracks / pads & tracks" and `showPadNumbers`. Altium has the "Pad Nets", "Pad Numbers", "Via Nets", "Via Span", "Repeated Net Names on Tracks" and "Test Points" options.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: pcbnew/dialogs/panel_display_options_base.cpp; https://www.altium.com/documentation/altium-designer/pcb/your-view-of-the-board

### Locked-object indication
- Statement: The editor shall visually distinguish locked objects from unlocked ones.
- Detail: KiCad draws a lock indicator and uses separate selection-filter handling for "Locked items". Altium can apply a texture to locked objects, optionally only during live highlighting. Allegro shows a lock indicator for FIXED objects.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: pcbnew/widgets/panel_selection_filter_base.h; https://www.altium.com/documentation/altium-designer/pcb/board-insight-system

### Integrated 3D view
- Statement: The editor shall provide a 3D view of the board that is either synchronised with the 2D view or switchable from it, sharing its selection.
- Detail: KiCad has `show3DViewer`, a separate synchronised window. Altium switches 2D Layout and 3D Layout in place with keys 2 and 3. Allegro X has the 3DX Canvas, and release 25.1 improved navigation between 2D and 3D. (Detailed 3D requirements belong to another area.)
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: common/tool/actions.cpp; https://www.altium.com/documentation/altium-designer/pcb/3d-view; https://community.cadence.com/cadence_technology_forums/pcb-design/f/allegro-x-pcb-editor/65889/navigating-seamlessly-between-2d-and-3d-in-allegro-spb-25-1

### Page/drawing-sheet border display
- Statement: The editor shall optionally display the drawing-sheet border and title block on the canvas.
- Detail: KiCad has "Show page limits". Altium's Sheet Settings define and display a sheet area.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: could
- Sources: common/widgets/gal_options_panel_base.cpp; https://www.altium.com/documentation/altium-designer/pcb/environment-setup

## Navigation (pan and zoom)

### Zoom about cursor
- Statement: The editor shall zoom in and out around the cursor position with the mouse wheel, keyboard and toolbar.
- Detail: KiCad has `zoomIn`, `zoomOut`, `zoomInCenter`, `zoomOutCenter` and "Center and warp cursor on zoom". Altium uses PgUp and PgDn, with Shift for finer steps.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: common/tool/actions.cpp; https://www.altium.com/documentation/altium-designer/shortcut-keys/pcb-editors

### Zoom to fit board, objects or selection
- Statement: The editor shall provide commands to zoom to fit the board outline, all objects, and the current selection.
- Detail: KiCad has `zoomFitScreen`, `zoomFitObjects`, `zoomFitSelection` and `centerSelection`. Altium has Ctrl+PgDn (fit all objects) and View » Fit Board. Allegro has Zoom Fit and Zoom World.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: common/tool/actions.cpp; https://www.altium.com/documentation/altium-designer/shortcut-keys/pcb-editors

### Zoom to area
- Statement: The editor shall let the user drag a rectangle to zoom into that area.
- Detail: KiCad has `common.Control.zoomTool`. Altium has View » Area. Allegro has Zoom By Points.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: common/tool/actions.cpp

### Zoom presets and fixed magnifications
- Statement: The editor shall offer preset zoom levels selectable from a list or by hotkey.
- Detail: KiCad has `zoomPreset` with a zoom list and supports a calibrated 1:1 real-size zoom via the zoom-correction control. Altium uses Ctrl+PgUp for 400% magnification.
- Found in: KiCad yes; Altium yes; OrCAD X unknown; Allegro X unknown
- Priority: could
- Sources: common/tool/actions.cpp; common/widgets/zoom_correction_ctrl.cpp; https://www.altium.com/documentation/altium-designer/shortcut-keys/pcb-editors

### View history (previous/next view)
- Statement: The editor shall keep a history of view extents and provide commands to step back and forward through it.
- Detail: KiCad has `undoZoom` and `redoZoom`. Allegro has Zoom Previous.
- Found in: KiCad yes; Altium unknown; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: common/tool/actions.cpp

### Configurable pan gestures
- Statement: The editor shall support panning with the middle or right mouse drag, keyboard pan, and scroll-wheel or touchpad scrolling, each configurable.
- Detail: KiCad's mouse settings cover middle, right and left button drag actions, "Pan on mouse movement with key", "Pan left/right with horizontal movement", and separate mouse and trackpad defaults. Altium pans with right-drag, and Shift+wheel scrolls horizontally.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: common/dialogs/panel_mouse_settings_base.cpp; https://www.altium.com/documentation/altium-designer/shortcut-keys/pcb-editors

### Zoom speed and acceleration
- Statement: The editor shall let the user set zoom speed, zoom acceleration and scroll direction.
- Detail: KiCad has "Zoom speed", "Pick the zoom speed automatically", "Use zoom acceleration" and "Reverse" settings.
- Found in: KiCad yes; Altium yes; OrCAD X unknown; Allegro X unknown
- Priority: should
- Sources: common/dialogs/panel_mouse_settings_base.cpp

### Auto-pan during edits
- Statement: The editor shall pan automatically, at a configurable speed, when the cursor reaches the window edge during a move, route or draw operation.
- Detail: KiCad has "Automatically pan while moving object" and "Auto pan speed".
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: common/dialogs/panel_mouse_settings_base.cpp

### Overview / mini-map navigator
- Statement: The editor shall provide an overview pane showing the whole board with the current view rectangle, which can be dragged or resized to pan and zoom.
- Detail: Altium's PCB panel has a mini-viewer with a draggable, resizable view box. Allegro has the World View window. KiCad has no equivalent.
- Found in: KiCad no; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: https://www.altium.com/documentation/altium-designer/pcb/pcb-panel

### Saved viewports (bookmarks)
- Statement: The editor shall let the user save named view locations and zoom levels and restore them.
- Detail: KiCad has viewports in the Appearance panel ("Save and restore view location and zoom"). Allegro has named Views in the Visibility pane, which store visibility rather than location.
- Found in: KiCad yes; Altium unknown; OrCAD X unknown; Allegro X unknown
- Priority: should
- Sources: pcbnew/widgets/appearance_controls.cpp

### Jump to location or object
- Statement: The editor shall let the user jump the view and cursor to a typed coordinate, a reference designator, a net, a pad or a marker.
- Detail: Altium has the Edit » Jump (J) submenu: Location, Component, Net, Pad, String, Error Marker and Origin. KiCad offers Find (centres on hit), `cursorClick`, the search pane, and `findNextMarker`. Allegro has Find by Name, and its command line accepts typed coordinates.
- Found in: KiCad partial; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: common/tool/actions.cpp; https://www.altium.com/documentation/altium-designer/shortcut-keys/pcb-editors

### Keyboard cursor movement
- Statement: The editor shall move the cursor by one grid step, or a larger step with a modifier, using the arrow keys, and accept a key as a click at the cursor.
- Detail: KiCad has `cursorUp` and the other directions, the `cursor*Fast` variants, `cursorClick` and `cursorDblClick`. In Altium the arrow keys move one snap unit, or 10 units with Shift.
- Found in: KiCad yes; Altium yes; OrCAD X unknown; Allegro X unknown
- Priority: should
- Sources: common/tool/actions.cpp; https://www.altium.com/documentation/altium-designer/shortcut-keys/pcb-editors

### Optional scrollbars
- Statement: The editor shall optionally show canvas scrollbars.
- Detail: KiCad has "Show scrollbars in editors".
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: could
- Sources: common/dialogs/panel_common_settings_base.cpp

## Grids, snapping and coordinates

### Multiple named grids with quick switching
- Statement: The editor shall maintain a user-editable list of grids, provide commands to step through them, and provide at least two "fast" grid hotkeys.
- Detail: KiCad has `gridNext`, `gridPrev`, `gridPreset`, `gridFast1`, `gridFast2`, `gridFastCycle`, `editGrids` and the "Fast Grid Switching" setting. Altium has the Grid Manager, plus Shift+Ctrl+G to set the global snap grid. Allegro uses Setup > Grids.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: common/tool/actions.cpp; common/dialogs/panel_grid_settings_base.h; https://www.altium.com/documentation/altium-designer/pcb/environment-setup

### Per-object-type grid overrides
- Statement: The editor shall let a different snap grid apply to particular object types (for example connected copper, vias, text, graphics, components), with a toggle to disable the overrides.
- Detail: KiCad has "Grid Overrides" for connected items, wires, vias, text and graphics, and the `toggleGridOverrides` action. Altium's grids can be limited to "Comp" or "Non Comp". Allegro sets separate grids for etch (per layer) and non-etch.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: common/dialogs/panel_grid_settings_base.h; https://www.altium.com/documentation/altium-designer/pcb/environment-setup

### Polar grids
- Statement: The editor shall support polar (radial and angular) snap grids with a user-defined centre.
- Detail: Altium has "Add Polar Grid" in the Grid Manager. KiCad supports polar coordinate readout (`togglePolarCoords`) but not polar snap grids.
- Found in: KiCad partial; Altium yes; OrCAD X unknown; Allegro X unknown
- Priority: should
- Sources: common/tool/actions.cpp; https://www.altium.com/documentation/altium-designer/pcb/environment-setup

### Area-limited and prioritised grids
- Statement: The editor shall allow grids confined to a region of the board, with a priority that decides which grid applies where regions overlap.
- Detail: In Altium each grid has a Priority (1 is the frontmost), a colour and an origin, and grids can be limited to an area.
- Found in: KiCad no; Altium yes; OrCAD X unknown; Allegro X unknown
- Priority: could
- Sources: https://www.altium.com/documentation/altium-designer/pcb/cursor-snap-system; https://www.altium.com/documentation/altium-designer/pcb/grids-guides

### Grid display style
- Statement: The editor shall render the grid as dots, lines or small crosses, with adjustable thickness, a minimum on-screen spacing, and a toggle.
- Detail: KiCad has "Dots", "Lines" and "Small crosses", "Grid thickness", "Minimum grid spacing" and `toggleGrid`.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: common/widgets/gal_options_panel_base.cpp

### Grid origin and user (relative) origin
- Statement: The editor shall let the user set and reset the grid origin, set a relative origin, and display coordinates relative to it.
- Detail: KiCad has `gridSetOrigin`, `gridResetOrigin`, `editGridOrigin`, `resetLocalCoords` (space bar sets the local origin) and `drillSetOrigin`, plus a display-origin choice in preferences. Altium has Edit » Origin » Set/Reset, with Ctrl+Home and Ctrl+End jumping to the absolute and relative origins. Allegro uses Setup > Change Drawing Origin.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: common/tool/actions.cpp; pcbnew/dialogs/panel_pcbnew_display_origin.cpp; https://www.altium.com/documentation/altium-designer/pcb/cursor-snap-system

### Configurable axis direction for display
- Statement: The editor shall let the user choose whether displayed Y increases up or down, and which origin (page, auxiliary or grid) the readouts use.
- Detail: KiCad's display origin preferences choose page, drill/place or grid origin and invert the X/Y axes.
- Found in: KiCad yes; Altium partial; OrCAD X unknown; Allegro X unknown
- Priority: should
- Sources: pcbnew/dialogs/panel_pcbnew_display_origin.cpp

### Object (magnetic) snapping
- Statement: The editor shall snap the cursor to object hotspots (pad centres, track ends and midpoints, arc centres, graphic points, intersections) within a configurable distance, limited to the active layer, all layers, or off.
- Detail: KiCad has "Magnetic Points" (snap to pads, tracks/vias, graphics) and `magneticSnapActiveLayer`, `magneticSnapAllLayers` and `magneticSnapToggle`. Altium has Snapping "All Layers / Current Layer / Off" (Shift+E), "Objects for snapping", "Snap Distance", and Ctrl to suspend snapping. Allegro has "Snap pick to" (Pin, Via, Segment, Intersection and so on).
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: pcbnew/dialogs/panel_edit_options_base.cpp; common/tool/actions.cpp; https://www.altium.com/documentation/altium-designer/pcb/cursor-snap-system; https://community.cadence.com/cadence_technology_forums/pcb-design/f/allegro-x-pcb-editor/64850/how-to-assign-a-hotkey-for-temp-group-in-allegro-using-env-file

### Axis alignment guides
- Statement: The editor shall show dynamic alignment guides and snap the cursor when it lines up horizontally or vertically with a nearby object hotspot.
- Detail: Altium has an "Axes" snap option and an "Axis Snap Range" with a dynamic alignment line. KiCad shows construction-geometry snap lines that extend from snapped points.
- Found in: KiCad partial; Altium yes; OrCAD X unknown; Allegro X unknown
- Priority: should
- Sources: https://www.altium.com/documentation/altium-designer/pcb/cursor-snap-system; pcbnew/tools/pcb_grid_helper.cpp

### User guides and snap points
- Statement: The editor shall let the user place named horizontal, vertical and 45-degree guide lines and snap points that the cursor snaps to.
- Detail: Altium's Guide Manager supports horizontal, vertical, +45 and −45 guides and snap points, each with name, X/Y and colour, placed interactively or by typing values. Guides take priority over the grid.
- Found in: KiCad no; Altium yes; OrCAD X unknown; Allegro X unknown
- Priority: could
- Sources: https://www.altium.com/documentation/altium-designer/pcb/environment-setup

### Temporary snap suspension
- Statement: The editor shall let the user hold a modifier key to temporarily disable grid snapping or object snapping.
- Detail: In Altium, holding Ctrl suspends object snapping and Ctrl+Shift suspends the grid. KiCad disables grid snapping while a modifier is held (Alt by default, varying by platform).
- Found in: KiCad yes; Altium yes; OrCAD X unknown; Allegro X unknown
- Priority: should
- Sources: https://www.altium.com/documentation/altium-designer/shortcut-keys/pcb-editors; pcbnew/tools/pcb_grid_helper.cpp

### Angle constraint modes
- Statement: The editor shall constrain drawing and moving to free angle, 90 degrees or 45 degrees, switchable by hotkey.
- Detail: KiCad has `lineModeFree`, `lineModeOrthonal`, `lineMode45`, `lineModeNext` and "Constrain actions to H, V, 45 degrees". Altium uses Shift+Space to cycle the corner mode.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: pcbnew/tools/pcb_actions.cpp; pcbnew/dialogs/panel_edit_options_base.cpp

### Typed coordinate entry during commands
- Statement: While a command is active, the editor shall accept typed absolute, relative and polar coordinates as the next pick point.
- Detail: Allegro's command line accepts `x <x> <y>`, `ix`/`iy` increments and polar input. Altium's J, L (Jump Location) moves the cursor during a command. KiCad offers "Move Exact", "Position Relative To", the Interactive Offset tool and exact-entry dialogs, but no typed pick point inside every tool.
- Found in: KiCad partial; Altium partial; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: pcbnew/tools/pcb_actions.cpp (moveExact, positionRelative, interactiveOffsetTool); https://www.altium.com/documentation/altium-designer/shortcut-keys/pcb-editors

### Expression evaluation in numeric fields
- Statement: Every numeric input shall accept arithmetic expressions and unit suffixes (mm, mil, in, um, deg).
- Detail: KiCad uses the `text_ctrl_eval` / `unit_binder` widgets. Altium accepts mm and mil suffixes, and the List panel accepts relative expressions such as `! + 15`.
- Found in: KiCad yes; Altium yes; OrCAD X unknown; Allegro X unknown
- Priority: must
- Sources: common/widgets/text_ctrl_eval.cpp; common/widgets/unit_binder.cpp; https://altium.com/documentation/altium-designer/editing-multiple-design-objects

### Rotation step setting
- Statement: The editor shall let the user set the angular increment used by the rotate commands.
- Detail: KiCad has "Step for rotate commands". Altium has a Rotation Step preference.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: pcbnew/dialogs/panel_edit_options_base.cpp

## Units, cursor and readouts

### Unit systems and toggle
- Statement: The editor shall support millimetres, mils and inches, switchable by a single hotkey, with dialogs following the selected units.
- Detail: KiCad has `metricUnits`, `imperialUnits`, `mils` and `toggleUnits`. Altium toggles with Q, and Ctrl+Q toggles units inside dialogs only. Allegro sets units in Setup > Design Parameters.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: common/tool/actions.cpp; https://www.altium.com/documentation/altium-designer/pcb/environment-setup

### Status-bar coordinate readout
- Statement: The status bar shall show the absolute cursor position, the position relative to the user origin (dx, dy, distance), the grid, the zoom and the active layer.
- Detail: KiCad's status bar (`kistatusbar`, `msgpanel`) shows X/Y, dx/dy/dist, grid, zoom and units. Altium's status bar shows the position and active snap grid.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: common/widgets/kistatusbar.cpp; common/widgets/msgpanel.cpp; https://www.altium.com/documentation/altium-designer/pcb/cursor-snap-system

### Polar coordinate readout
- Statement: The editor shall optionally show relative coordinates in polar form (radius, angle).
- Detail: KiCad has `togglePolarCoords`.
- Found in: KiCad yes; Altium unknown; OrCAD X unknown; Allegro X unknown
- Priority: could
- Sources: common/tool/actions.cpp

### Heads-up display near the cursor
- Statement: The editor shall optionally show a heads-up overlay near the cursor with position, delta, layer, grid and hover details of the object under the cursor.
- Detail: Altium has the Heads Up Display (Shift+H), with Shift+G to follow or pin it, Shift+D for the delta origin, and a hover mode showing net, component and violation summaries. Allegro shows datatips on hover. KiCad has no HUD.
- Found in: KiCad no; Altium yes; OrCAD X partial; Allegro X partial
- Priority: should
- Sources: https://www.altium.com/documentation/altium-designer/pcb/board-insight-system

### Cursor and crosshair styles
- Statement: The editor shall offer small, full-window and 45-degree crosshair cursors, and optionally always show the crosshair.
- Detail: KiCad has `cursorSmallCrosshairs`, `cursorFullCrosshairs`, `cursor45Crosshairs`, `toggleCursor`, "Always show crosshairs" and "Disable custom cursors". Altium's preferences offer Large 90, Small 90 and Small 45 cursor types.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: common/tool/actions.cpp; common/widgets/gal_options_panel_base.cpp

### Hotkey toggle feedback
- Statement: When a display mode is toggled by hotkey, the editor shall show a brief on-screen indicator of the new state.
- Detail: KiCad has "Show popup indicator when toggling settings with hotkeys" (hotkey cycle popup).
- Found in: KiCad yes; Altium unknown; OrCAD X unknown; Allegro X unknown
- Priority: could
- Sources: common/dialogs/hotkey_cycle_popup.cpp; common/dialogs/panel_common_settings_base.cpp

## Layer and appearance control

### Layer visibility and colour panel
- Statement: The editor shall provide a dockable panel listing every layer with a visibility toggle, a colour swatch, and a way to set the active layer.
- Detail: KiCad has the Appearance panel (Layers tab). Altium has the View Configuration panel (Layers & Colors tab, L key) and layer tabs along the bottom of the canvas. Allegro has the Visibility pane and the Color dialog (Display > Color/Visibility).
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: pcbnew/widgets/appearance_controls.cpp; https://www.altium.com/documentation/altium-designer/pcb/your-view-of-the-board; https://resources.pcb.cadence.com/view-all/using-the-color-dialog-window-from-within-the-allegro-pcb-editor

### Object-class visibility
- Statement: The editor shall let the user show or hide object classes (tracks, vias by type, pads by side, zones, text, reference/value fields, footprints by side, ratsnest, DRC markers, images and so on) independently of layers.
- Detail: KiCad's Appearance panel has an "Objects" tab. Altium's View Options tab has object visibility. Allegro's Color dialog has subclasses per class.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: pcbnew/widgets/appearance_controls.cpp; https://www.altium.com/documentation/altium-designer/pcb/your-view-of-the-board

### Active layer switching by hotkey
- Statement: The editor shall switch the active layer by direct hotkeys (top, bottom, inner n), next/previous layer, and toggling within the current layer pair.
- Detail: KiCad has `layerTop`, `layerInner1..30`, `layerBottom`, `layerNext`, `layerPrev`, `layerToggle` and `layerPairPresetCycle`. Altium uses numpad +, − and * and Ctrl+Shift+wheel.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: pcbnew/tools/pcb_actions.cpp; https://www.altium.com/documentation/altium-designer/pcb/board-insight-system

### Layer presets / layer sets
- Statement: The editor shall provide built-in and user-defined named layer presets that store layer and object visibility, can be switched quickly from a list or by hotkey, and can be imported and exported.
- Detail: KiCad has built-in presets ("All Layers", "All Copper Layers", "Inner Copper Layers", "Front Layers", "Front Assembly View", "Back Layers", "Back Assembly View") and user presets with an MRU cycle. Altium has Layer Sets (Design » Manage Layer Sets) with .layerset import and export. Allegro has saved Views in the Visibility pane.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: pcbnew/widgets/appearance_controls.cpp; https://www.altium.com/documentation/altium-designer/pcb/your-view-of-the-board

### Saved view configurations (colour + visibility)
- Statement: The editor shall let the user save the full set of layer colours and visibilities as a named configuration file and load it into other designs.
- Detail: Altium saves view configurations as .config_complex files covering both 2D and 3D. KiCad stores colour themes separately from presets. Allegro can save Views and color files.
- Found in: KiCad partial; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: https://www.altium.com/documentation/altium-designer/pcb/your-view-of-the-board; common/settings (color themes)

### Colour themes
- Statement: The editor shall ship light and dark colour themes and let users create, edit, import and share themes.
- Detail: KiCad has colour themes in Preferences > PCB Editor > Colors, stored as JSON. Altium has UI themes plus layer colour configurations. Allegro has color files and a background colour setting in the Color dialog.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: pcbnew/dialogs/panel_pcbnew_color_settings.cpp; common/dialogs/panel_color_settings.cpp

### Application UI theme (light/dark)
- Statement: The editor's window chrome and icons shall follow the system light or dark theme, with a manual override.
- Detail: KiCad has "Icon theme: Light/Dark/Automatically choose" and "App theme".
- Found in: KiCad yes; Altium yes; OrCAD X unknown; Allegro X unknown
- Priority: should
- Sources: common/dialogs/panel_common_settings_base.cpp

### Layer display name and type in the panel
- Statement: The layer panel shall show user-defined layer names and indicate the layer type and side.
- Detail: KiCad uses user layer names from Board Setup. Altium lets the user double-click a layer tab name to open the Edit Layer dialog.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: pcbnew/widgets/appearance_controls.cpp; https://www.altium.com/documentation/altium-designer/pcb/your-view-of-the-board

### Configurable colour for system items
- Statement: The editor shall let the user set colours for system items (background, grid, cursor, selection, highlight, DRC markers, ratsnest, origin and so on).
- Detail: KiCad's colour theme has entries for every GAL layer. Altium's Layers & Colors tab has "System Colors".
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: pcbnew/dialogs/panel_pcbnew_color_settings.cpp; https://www.altium.com/documentation/altium-designer/pcb/your-view-of-the-board

## Net and connectivity display

### Ratsnest display
- Statement: The editor shall display unrouted connections as a ratsnest, with toggles for global display, per-net visibility, straight or curved lines, and line thickness.
- Detail: KiCad has `showRatsnest`, `ratsnestLineMode`, `ratsnestModeCycle`, "Show ratsnest with curved lines", "Ratsnest line thickness", and per-net and per-netclass ratsnest visibility in the Appearance Nets tab. Altium shows connection lines per net in the PCB panel. Allegro uses Display > Show/Blank Rats.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: pcbnew/tools/pcb_actions.cpp; pcbnew/dialogs/panel_display_options_base.cpp; pcbnew/widgets/appearance_controls.cpp

### Dynamic (local) ratsnest during move
- Statement: While objects are moved, the editor shall show live ratsnest lines from the moved items to their nearest connection points.
- Detail: KiCad has dynamic ratsnest during move, `localRatsnestTool` and `hideDynamicRatsnest`. Altium and Allegro show live connections during moves.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: pcbnew/tools/pcb_actions.cpp

### Ratsnest layer colouring
- Statement: The editor shall optionally colour ratsnest lines by the layers they start and end on.
- Detail: Altium has "Use Layer Colors for Connection Drawing", which blends the start and end layer colours along each connection.
- Found in: KiCad no; Altium yes; OrCAD X unknown; Allegro X unknown
- Priority: could
- Sources: https://www.altium.com/documentation/altium-designer/pcb/your-view-of-the-board

### Net and net-class colouring
- Statement: The editor shall let the user assign colours to nets and net classes and apply them to the ratsnest only or to copper as well.
- Detail: KiCad has `netColorMode` (all, ratsnest only, off) and net and netclass colours in the Appearance Nets tab. Altium has net colours from the PCB panel, applied to routing with Net Color Override (F5) in a configurable solid or pattern style. Allegro uses Display > Assign Color with custom colours and patterns.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: pcbnew/tools/pcb_actions.cpp; https://www.altium.com/documentation/altium-designer/pcb/your-view-of-the-board; https://community.cadence.com/cadence_blogs_8/b/pcb/posts/easier-design-work-through-colors-patterns-and-visibility

### Hide/show individual nets
- Statement: The editor shall let the user hide and show the ratsnest of selected nets and net classes.
- Detail: KiCad has the `hideNet` and `showNet` actions.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: pcbnew/tools/pcb_actions.cpp

### Net inspector panel
- Statement: The editor shall provide a sortable, filterable, groupable panel listing nets with statistics (pad count, routed length per layer, via count, die length), linked to canvas highlighting and selection.
- Detail: KiCad has the Net Inspector (`showNetInspector`). Altium's PCB panel has a Nets mode (with xSignals and differential pair editors). Allegro uses Constraint Manager worksheets and reports.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: pcbnew/widgets/pcb_net_inspector_panel.cpp; https://www.altium.com/documentation/altium-designer/pcb/pcb-panel

### Unrouted-connection navigation
- Statement: The editor shall let the user list unrouted connections and step through them.
- Detail: KiCad's search pane has a Ratsnest tab, and the selection tool has `SelectUnconnected` and `GrabUnconnected`. Altium's PCB panel and Board Report show routing completion.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: pcbnew/widgets/search_handlers.h; pcbnew/tools/pcb_actions.cpp

## Selection

### Click selection with disambiguation
- Statement: Clicking shall select the most likely object under the cursor, and when several candidates overlap the editor shall offer a disambiguation list with hover preview.
- Detail: KiCad has a "Clarify selection" menu (`selectionMenu`, also on long click) with a heuristic `guessSelectionCandidates`. Altium shows a Visual Pick List on double-click. Allegro uses the Find filter priorities and cycles with Tab.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: pcbnew/tools/pcb_selection_tool.h; https://www.altium.com/documentation/altium-designer/pcb/board-insight-system

### Add, remove and toggle modifiers
- Statement: The editor shall support configurable modifier keys for adding to, removing from and toggling the selection.
- Detail: KiCad's "Left Click Mouse Commands" configure the Shift, Ctrl, Alt and Ctrl+Shift actions (select, add, remove, toggle, highlight net). Altium uses Shift+Click.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: pcbnew/dialogs/panel_edit_options_base.cpp; https://www.altium.com/documentation/altium-designer/shortcut-keys/pcb-editors

### Window, crossing and lasso selection
- Statement: The editor shall support rectangle selection in enclosed mode (left-to-right drag) and crossing mode (right-to-left drag), and freehand lasso selection.
- Detail: KiCad has `selectSetRect` and `selectSetLasso`, with drag direction setting enclosed or crossing mode. Altium has left-to-right inside, right-to-left touching, and Edit » Select » Lasso Select, Touching Line and Outside Area.
- Found in: KiCad yes; Altium yes; OrCAD X partial; Allegro X partial
- Priority: must
- Sources: common/tool/actions.cpp; https://www.altium.com/documentation/altium-designer/shortcut-keys/pcb-editors; https://altium.com/documentation/altium-designer/editing-multiple-design-objects

### Select touching line and outside area
- Statement: The editor shall support selecting all objects crossed by a drawn line and all objects outside a drawn area.
- Detail: Altium has Edit » Select » Touching Line and Outside Area.
- Found in: KiCad no; Altium yes; OrCAD X unknown; Allegro X unknown
- Priority: could
- Sources: https://altium.com/documentation/altium-designer/editing-multiple-design-objects

### Selection filter
- Statement: The editor shall provide a persistent selection filter that restricts what can be picked by object type (footprints, tracks, vias, pads, zones, rule areas, text, graphics, dimensions, points, locked items, other).
- Detail: KiCad's Selection Filter panel has All, Locked, Footprints, Text, Tracks, Vias, Pads, Graphics, Zones, Keepouts, Dimensions, Points and Other. Altium has a Selection Filter in the Properties panel. Allegro has the Find pane, which sets what the active command can select.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: pcbnew/widgets/panel_selection_filter_base.h; https://www.altium.com/documentation/altium-designer/pcb/environment-setup; https://community.cadence.com/cadence_technology_forums/pcb-design/f/allegro-x-pcb-editor/25683/find-filter-issue

### Selection filter dialog for an existing selection
- Statement: The editor shall let the user narrow an existing selection by object type, layer, and other attributes.
- Detail: KiCad has `FilterSelection` (DIALOG_FILTER_SELECTION). Altium does this with masking and Find Similar Objects.
- Found in: KiCad yes; Altium yes; OrCAD X unknown; Allegro X unknown
- Priority: should
- Sources: pcbnew/dialogs/dialog_filter_selection.cpp

### Select connected copper / expand connection
- Statement: The editor shall select the connected copper of a selected item, with repeated invocation expanding the scope (segment, then track to the next junction, then the full connection, then the net).
- Detail: KiCad has `SelectConnection` (`expandConnection`), and repeated presses expand the selection. Altium uses Ctrl+H to select connected copper, and Alt+Click for a connection. Allegro selects by net in the Find pane.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: pcbnew/tools/pcb_selection_tool.h; https://www.altium.com/documentation/altium-designer/shortcut-keys/pcb-editors

### Select by net / deselect net
- Statement: The editor shall select or deselect every item of the net or nets of the current selection, or of a named net.
- Detail: KiCad has `SelectNet` and `DeselectNet`. Altium has Edit » Select » Net. Allegro has Find by Name with type Net.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: pcbnew/tools/pcb_actions.cpp

### Select by footprint, group or sheet / channel
- Statement: The editor shall select all items of a footprint, a group, or a design hierarchy block (sheet or channel).
- Detail: KiCad has `SelectOnSheet`, `SelectSameSheet`, group enter and leave, and `selectNewGroupMember`. Altium has Select » Component Connections and room selection. Allegro uses groups and Temp Group.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: pcbnew/tools/pcb_actions.cpp; common/tool/actions.cpp

### Select all, select inside board, select free objects
- Statement: The editor shall provide select all, select all on the active layer, and select objects inside the board outline.
- Detail: KiCad has `selectAll` and `unselectAll`. Altium has Ctrl+A, Ctrl+B (inside board shape), All on Layer, and Free Objects.
- Found in: KiCad partial; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: common/tool/actions.cpp; https://www.altium.com/documentation/altium-designer/shortcut-keys/pcb-editors

### Selection memory sets
- Statement: The editor shall let the user store the current selection in numbered or named slots and later recall, add to or filter by them.
- Detail: Altium uses Ctrl+1..8 to store, Alt+1..8 to recall, Shift+n to add, and Shift+Ctrl+n to filter (the Selection Memory dialog). Allegro has Temp Group, which is transient.
- Found in: KiCad no; Altium yes; OrCAD X partial; Allegro X partial
- Priority: could
- Sources: https://altium.com/documentation/altium-designer/editing-multiple-design-objects; https://community.cadence.com/cadence_technology_forums/pcb-design/f/allegro-x-pcb-editor/64850/how-to-assign-a-hotkey-for-temp-group-in-allegro-using-env-file

### Pre-select and post-select editing models
- Statement: The editor shall support both noun-verb editing (select, then run a command) and verb-noun editing (run a command, then pick objects).
- Detail: KiCad mainly uses noun-verb, with verb-noun for some tools via the picker (`selectItemInteractively`). Allegro is traditionally verb-noun with the Find filter, and also supports pre-selection with right-click commands. Altium supports both.
- Found in: KiCad partial; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: pcbnew/tools/pcb_picker_tool.cpp

### Drag behaviour configuration
- Statement: The editor shall let the user choose whether left-drag on an object moves it or starts a selection rectangle, and whether dragging an unselected object moves it.
- Detail: KiCad has "Drag selected objects; otherwise draw selection rectangle", "Drag any object (selected or not)", and "Track mouse-drag mode: Move / Drag (45 degree) / Drag (free angle)".
- Found in: KiCad yes; Altium yes; OrCAD X unknown; Allegro X unknown
- Priority: should
- Sources: common/dialogs/panel_mouse_settings_base.cpp; pcbnew/dialogs/panel_edit_options_base.cpp

## Highlighting and cross-probing

### Net highlighting
- Statement: The editor shall highlight one or more nets on demand, dimming everything else, with commands to toggle the last highlight and clear it.
- Detail: KiCad has `highlightNet`, `toggleLastNetHighlight`, `clearHighlight`, `highlightNetSelection` and "<ESC> clears net highlighting". Altium uses Ctrl+Click to highlight a net, Shift+Ctrl+Click to add another, and clicking free space to clear. Allegro uses Display > Highlight with persistent custom colours and patterns.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: pcbnew/tools/pcb_actions.cpp; https://www.altium.com/documentation/altium-designer/pcb/board-insight-system

### Persistent coloured highlights
- Statement: The editor shall let the user apply persistent highlight colours or patterns to nets or objects that survive across sessions.
- Detail: Allegro's Assign Color with patterns persists in the database. Altium's net colour overrides persist. KiCad persists net colours, but its highlight is transient.
- Found in: KiCad partial; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: https://community.cadence.com/cadence_blogs_8/b/pcb/posts/easier-design-work-through-colors-patterns-and-visibility; pcbnew/widgets/appearance_controls.cpp

### Mask, dim and highlight filtered objects
- Statement: The editor shall display the result of a filter or query by masking (not editable), dimming (still editable) or highlighting the non-matching objects, with adjustable intensity and a clear command.
- Detail: Altium has Dimmed, Masked and Highlighted levels, ] and [ to change the mask level, and Shift+C to clear. KiCad's high-contrast and net highlight dim non-matching items.
- Found in: KiCad partial; Altium yes; OrCAD X partial; Allegro X partial
- Priority: should
- Sources: https://www.altium.com/documentation/altium-designer/pcb/your-view-of-the-board; https://www.altium.com/documentation/altium-designer/pcb/pcb-panel

### Hover highlighting
- Statement: The editor shall optionally pre-highlight the object or net under the cursor before it is clicked.
- Detail: Altium has hover outline highlighting. KiCad highlights the item under the cursor in some tools (router, selection). Allegro shows datatips on hover.
- Found in: KiCad partial; Altium yes; OrCAD X partial; Allegro X partial
- Priority: should
- Sources: https://www.altium.com/documentation/altium-designer/pcb/board-insight-system

### Browse objects and violations under the cursor
- Statement: The editor shall provide a pop-up listing all objects, and all rule violations, under the cursor, with select, zoom and inspect actions.
- Detail: Altium has Shift+X to browse objects and Shift+V to browse violations. KiCad has the clarify-selection menu and "Inspect Clearance" / "Inspect Constraints".
- Found in: KiCad partial; Altium yes; OrCAD X unknown; Allegro X unknown
- Priority: should
- Sources: https://www.altium.com/documentation/altium-designer/pcb/board-insight-system; pcbnew/tools/pcb_actions.cpp

### Cross-highlighting between panels and canvas
- Statement: Selecting an item in any list panel (nets, components, search results, DRC markers) shall select or highlight it on the canvas and optionally zoom to it, and canvas selection shall be reflected back in the panels.
- Detail: KiCad's search pane, Net Inspector and DRC dialog cross-select, with "Zoom to fit cross-probed items", "Center view on cross-probed items" and "Flash cross-probed selection". Altium's PCB panel has Select and Zoom options. External (schematic) cross-probing is out of scope for a layout-only tool, but the same mechanism should serve external tools through the API.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: pcbnew/dialogs/panel_display_options_base.cpp; pcbnew/widgets/pcb_search_pane.cpp; https://www.altium.com/documentation/altium-designer/pcb/pcb-panel

## Properties, find and bulk editing

### Properties inspector panel
- Statement: The editor shall provide a dockable properties panel that shows and edits the properties of the current selection, including mixed-value display and editing across a multi-type selection.
- Detail: KiCad has the Properties panel (`showProperties`, pcb_properties_panel). In Altium, the Properties panel shows Board settings with nothing selected and edits all selected objects together. Allegro uses Show Element and Edit > Properties, and Presto has a property panel.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: pcbnew/widgets/pcb_properties_panel.cpp; https://altium.com/documentation/altium-designer/editing-multiple-design-objects; https://resources.pcb.cadence.com/blog/2024-cadence-techtalk-introducing-orcad-x-webinar-recap

### Board-level properties when nothing is selected
- Statement: With nothing selected, the properties panel shall show board-level settings and statistics (units, grids, size, counts).
- Detail: Altium's Properties panel in Board mode shows the Grid Manager, Guide Manager, units, selection filter and board information. KiCad shows board statistics in a separate dialog (`ShowBoardStatistics`).
- Found in: KiCad partial; Altium yes; OrCAD X unknown; Allegro X unknown
- Priority: should
- Sources: https://www.altium.com/documentation/altium-designer/pcb/environment-setup; pcbnew/tools/pcb_actions.cpp

### Find similar objects
- Statement: The editor shall let the user pick a reference object and select all objects matching chosen attributes (same, different or any), within the whole design or the current selection.
- Detail: Altium has Find Similar Objects (Shift+F), with Any/Same/Different per attribute, "Select Matched" and "Create Expression". KiCad has no direct equivalent: its search pane and global edit dialogs filter by net, netclass, layer and size.
- Found in: KiCad partial; Altium yes; OrCAD X unknown; Allegro X partial
- Priority: must
- Sources: https://altium.com/documentation/altium-designer/find-similar-objects-tools; pcbnew/tools/global_edit_tool.cpp

### Query-based selection
- Statement: The editor shall support selecting and filtering objects with a query expression language (object type, layer, net, class, property comparisons, boolean logic), with a query builder, history and saved queries.
- Detail: Altium has the PCB Filter panel and Query Helper/Builder, sharing the query language with design rules. Allegro has Find by Query (since 17.2), with queries saved as .qfnd files. KiCad's DRC rule expressions exist but are not exposed for selection.
- Found in: KiCad no; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: https://altium.com/documentation/altium-designer/editing-multiple-design-objects; https://resources.pcb.cadence.com/pcb-design-blog/find-by-query-3; https://community.cadence.com/cadence_blogs_8/b/pcb/posts/find-by-name-or-find-by-query

### Spreadsheet (list) view of objects
- Statement: The editor shall provide a tabular list of selected or filtered objects with sortable columns and in-cell editing, including copy and paste to and from spreadsheets.
- Detail: Altium has the PCB List panel (View/Edit mode, Copy with Header, Smart Grid Paste Shift+Ctrl+V, Smart Grid Insert). KiCad's search pane lists objects but is read-only.
- Found in: KiCad partial; Altium yes; OrCAD X unknown; Allegro X unknown
- Priority: should
- Sources: https://altium.com/documentation/altium-designer/editing-multiple-design-objects; common/widgets/search_pane.cpp

### Relative and formula edits in bulk
- Statement: Bulk edits shall accept relative expressions (for example "current + 0.1 mm") and string find-and-replace patterns across the selection.
- Detail: Altium uses `! + 15` and `{old=new}` syntax and Smart Edit (Batch Replace and Formula tabs).
- Found in: KiCad no; Altium yes; OrCAD X unknown; Allegro X unknown
- Priority: could
- Sources: https://altium.com/documentation/altium-designer/editing-multiple-design-objects

### Global edit dialogs
- Statement: The editor shall provide global edit operations for tracks and vias, text and graphics, and footprint updates, scoped by net, netclass, layer, footprint filter or selection.
- Detail: KiCad has `editTracksAndVias`, `editTextAndGraphics`, `editTeardrops`, `globalDeletions`, `swapLayers`, `updateFootprints` and `changeFootprints`. Altium uses Find Similar with the Properties panel. Allegro has Edit > Change and global property editing.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: pcbnew/tools/pcb_actions.cpp; pcbnew/tools/global_edit_tool.cpp

### Search pane
- Statement: The editor shall provide a search pane with tabs for footprints, nets, text, zones, groups, drills and ratsnest, live filtering by text, and click-to-select.
- Detail: KiCad's Search panel (`common.Interactive.search`) has these handlers: FOOTPRINT, ZONE, TEXT, GROUP, NETS, RATSNEST and DRILL. Altium uses the PCB panel browse modes (Nets, Components, Polygons, Hole Size Editor, 3D Models and so on). OrCAD X Presto has a "search table" linked to the visibility and property panels.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: pcbnew/widgets/search_handlers.h; https://www.altium.com/documentation/altium-designer/pcb/pcb-panel; https://resources.pcb.cadence.com/blog/2024-cadence-techtalk-introducing-orcad-x-webinar-recap

### Find and replace text
- Statement: The editor shall find text in reference designators, values, fields and free text, step through matches, and replace one or all.
- Detail: KiCad has `find`, `findAndReplace`, `findNext`, `findPrevious`, `replaceAndFindNext` and `replaceAll`. Allegro has Find by Name. Altium has Find Text and Replace.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: common/tool/actions.cpp; pcbnew/dialogs/dialog_find.cpp

### Copy and paste as text and between designs
- Statement: The editor shall copy and paste objects between boards and editor instances, offer paste-special options (keep or reset references and nets), and copy object data as text.
- Detail: KiCad has `copy`, `copyAsText`, `paste`, `pasteSpecial`, `duplicate`, and copy or move with a reference point. Altium has Paste Special. Allegro has Copy/Paste between layouts (a Cadence blog topic).
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: common/tool/actions.cpp; pcbnew/tools/pcb_actions.cpp; https://resources.pcb.cadence.com/blog/whats-new-in-allegro-x

### Locking and unlocking
- Statement: The editor shall let the user lock objects against accidental edit and choose whether locked objects can be selected.
- Detail: KiCad has `toggleLock`, `lock`, `unlock`, and "Locked items" in the selection filter. Altium has a Locked property, with locked objects optionally protected. Allegro uses Fix/Unfix.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: pcbnew/tools/pcb_actions.cpp; pcbnew/widgets/panel_selection_filter_base.h

### Grouping
- Statement: The editor shall let the user group objects so they select and move together, enter a group to edit its members, and ungroup.
- Detail: KiCad has `group`, `ungroup`, `addToGroup`, `removeFromGroup`, `groupEnter`, `groupLeave` and `groupProperties`. Altium has unions. Allegro has groups and Temp Group.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: common/tool/actions.cpp; https://www.altium.com/documentation/altium-designer/pcb/pcb-panel

## Measurement and inspection

### Interactive measure tool
- Statement: The editor shall provide an interactive point-to-point measuring tool that reports distance, dx, dy and angle, snapping to object hotspots.
- Detail: KiCad's `measureTool` draws a ruler overlay with tick marks and readouts. Altium has Reports » Measure Distance (Ctrl+M). Allegro has Display > Measure.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: common/tool/actions.cpp; https://www.altium.com/documentation/altium-designer/shortcut-keys/pcb-editors

### Measure between objects (edge-to-edge)
- Statement: The editor shall measure the minimum edge-to-edge distance between two selected objects, taking their copper shapes into account.
- Detail: Altium has Reports » Measure Primitives and Measure Selected Objects. Allegro's Display > Measure reports air gap and edge distances between selected elements. KiCad has "Inspect Clearance", which reports the required versus actual clearance.
- Found in: KiCad partial; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: pcbnew/tools/pcb_actions.cpp (InspectClearance); https://www.altium.com/documentation/altium-designer/shortcut-keys/pcb-editors

### Constraint and clearance inspection
- Statement: The editor shall explain which rule produced the effective clearance or constraint between selected items, and show how it was resolved.
- Detail: KiCad has `InspectClearance` and `InspectConstraints`, which show the rule resolution trace. Allegro has Show Element with constraint information. Altium has Browse Violations and violation details.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: pcbnew/tools/board_inspection_tool.cpp

### Object information report
- Statement: The editor shall show a detailed text report for any selected object (geometry, layer, net, rule values, connectivity) that can be copied.
- Detail: Allegro has Show Element (Display > Element). KiCad's message panel shows details of the selection. Altium uses the Properties panel and Board Insight hover.
- Found in: KiCad partial; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: common/widgets/msgpanel.cpp; https://www.altium.com/documentation/altium-designer/pcb/board-insight-system

### Board statistics
- Statement: The editor shall report board statistics (size, area, component, pad, via, net and hole counts, routing completion), optionally for the selection only.
- Detail: KiCad has `ShowBoardStatistics`. Altium has the Properties Board Information and Reports » Board Information, output as TXT or HTML, with a "Selected objects only" option.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: pcbnew/tools/pcb_actions.cpp; https://www.altium.com/documentation/altium-designer/pcb/environment-setup

### Rulers along canvas edges
- Statement: The editor shall display rulers along the canvas edges, graduated in the current units relative to the active origin.
- Detail: None of the surveyed tools could be confirmed to show canvas-edge rulers in the PCB editor. KiCad's measure tool draws an on-canvas ruler instead.
- Found in: KiCad no; Altium unknown; OrCAD X unknown; Allegro X unknown
- Priority: could
- Sources: common/tool/actions.cpp (measureTool)

## Undo, history and recovery

### Multi-level undo and redo
- Statement: The editor shall provide undo and redo for every design change, with a configurable depth, grouping each user operation into one atomic step.
- Detail: KiCad has `undo` and `redo` with commit-based changes (BOARD_COMMIT). Altium has Ctrl+Z / Ctrl+Y and an undo stack size preference. Allegro has multi-level undo and redo.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: common/tool/actions.cpp; https://www.altium.com/documentation/altium-designer/shortcut-keys/pcb-editors

### Undo history list
- Statement: The editor shall show the undo history as a list and let the user jump back to any earlier state.
- Detail: None of the surveyed tools could be confirmed to have an undo-history panel. Both undo and redo stacks exist, but only step by step.
- Found in: KiCad no; Altium unknown; OrCAD X unknown; Allegro X unknown
- Priority: could
- Sources: common/tool/actions.cpp

### Undo in-progress steps
- Statement: During multi-step operations (routing, drawing polygons) the editor shall let the user remove the last point or segment without cancelling the whole operation.
- Detail: KiCad has `deleteLastPoint` and the router's `UndoLastSegment`. Allegro uses Oops. Altium uses Backspace during placement.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: pcbnew/tools/pcb_actions.cpp

### Autosave
- Statement: The editor shall save recovery copies automatically at a configurable interval without overwriting the user's file.
- Detail: KiCad has autosave recovery files and `rescueAutosave`, and its backup settings decide whether autosave commits to the local history. Altium has auto-save every N minutes with a number of versions (Preferences > System > Backup). Allegro has the `autosave` and `autosave_time` environment settings.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: include/settings/common_settings.h; pcbnew/tools/pcb_actions.cpp

### Crash recovery
- Statement: After an abnormal exit, the editor shall detect recovery data on the next open and offer to restore it.
- Detail: KiCad offers rescue from autosave files. Allegro keeps a journal (.jrl) and offers database recovery (DBDoctor). Altium restores from backup.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: pcbnew/tools/pcb_actions.cpp (rescueAutosave)

### Local version history
- Statement: The editor shall keep a local, timestamped history of saved (and optionally autosaved) versions, which the user can browse and restore without a version-control system.
- Detail: KiCad has LOCAL_HISTORY, which is git-backed, plus the local history pane and DIALOG_RESTORE_LOCAL_HISTORY. KiCad also has zip project backups ("Automatically backup projects", "Maximum total backup size"). Altium has local history in the Storage Manager.
- Found in: KiCad yes; Altium yes; OrCAD X unknown; Allegro X unknown
- Priority: should
- Sources: include/local_history.h; kicad/local_history_pane.cpp; common/dialogs/panel_common_settings_base.cpp

### Revert to saved
- Statement: The editor shall provide a command to discard unsaved changes and reload the last saved file.
- Detail: KiCad has `common.Control.revert`. Altium has File » Revert.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: common/tool/actions.cpp

### Board repair / integrity check
- Statement: The editor shall provide a command to check and repair database inconsistencies (duplicate IDs, orphaned items).
- Detail: KiCad has `repairBoard`. Allegro has DBDoctor (Tools > Database Check).
- Found in: KiCad yes; Altium unknown; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: pcbnew/tools/pcb_actions.cpp

## Workspace, commands and interaction

### Dockable, persistent panels
- Statement: All auxiliary panels shall be dockable, floatable, tabbable and hideable, and the layout shall persist between sessions with a reset option.
- Detail: KiCad uses wxAUI with a persisted layout (`aui_json_serializer`). Altium docks panels through the Panels button. OrCAD X Presto has floating panels and condensed menus.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: common/widgets/aui_json_serializer.cpp; https://resources.pcb.cadence.com/blog/2024-cadence-techtalk-introducing-orcad-x-webinar-recap

### Multiple documents and windows
- Statement: The editor shall open several boards at once and let the user arrange their views in tabs, tiled windows or separate top-level windows (including across monitors).
- Detail: Altium has document tabs, Split Vertical and Horizontal, and floating document windows. KiCad uses one board per editor window, though the footprint editor, viewer and 3D view open as separate windows.
- Found in: KiCad partial; Altium yes; OrCAD X unknown; Allegro X unknown
- Priority: should
- Sources: https://www.altium.com/documentation/altium-designer/pcb/your-view-of-the-board

### Split / multiple views of the same board
- Statement: The editor shall allow two or more synchronised views of the same board with independent zoom and layer settings.
- Detail: None of the surveyed tools could be confirmed to offer independent 2D views of one board, apart from separate 2D and 3D windows.
- Found in: KiCad no; Altium unknown; OrCAD X unknown; Allegro X unknown
- Priority: could
- Sources: common/tool/actions.cpp

### Context menus
- Statement: Right-click (or a hotkey) shall open a context menu with the commands relevant to the object under the cursor or the current selection, and to the active tool.
- Detail: KiCad has `showContextMenu` and tool-specific menus. Altium and Allegro have right-click popup menus. Allegro's popup changes with the active command.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: common/tool/actions.cpp

### Customisable toolbars and menus
- Statement: The user shall be able to add, remove and reorder toolbar buttons and menu entries for any command.
- Detail: KiCad has a Toolbar Customization preferences panel. Altium has the Customize dialog with drag-and-drop commands. Allegro has customisable toolbars.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: common/dialogs/panel_toolbar_customization.cpp

### Command palette / command search
- Statement: The editor shall provide a searchable command palette that finds and runs any command by name, showing its hotkey.
- Detail: Allegro X has added "Smart Search" (reported on Cadence community, not fetched). KiCad has no command palette, although every command is a named TOOL_ACTION. Altium is unknown.
- Found in: KiCad no; Altium unknown; OrCAD X unknown; Allegro X partial
- Priority: should
- Sources: https://community.cadence.com/cadence_technology_forums/pcb-design/f/allegro-x-pcb-editor/65708/new-feature-alert-smart-search-revolutionizes-designing-experience

### Typed command line / console
- Statement: The editor shall provide a command line where commands and coordinates can be typed and where command echo and messages appear.
- Detail: Allegro has a command window that accepts any command name, coordinates and SKILL. KiCad has a Python console (`showPythonConsole`). Altium has a Command Line in its scripting system.
- Found in: KiCad partial; Altium partial; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: pcbnew/tools/pcb_actions.cpp

### Fully remappable hotkeys
- Statement: Every command shall be bindable to a hotkey, with a searchable hotkey editor, conflict detection, import and export, and a printable reference list.
- Detail: KiCad has the hotkey editor (`panel_hotkeys_editor`), import of hotkey files, and `listHotKeys`. Altium uses the Customize dialog. Allegro uses funckey and alias in env files, and Allegro X adds a GUI for creating shortcut keys.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: common/dialogs/panel_hotkeys_editor.cpp; common/tool/actions.cpp; https://community.cadence.com/cadence_technology_forums/pcb-design/f/allegro-x-pcb-editor/66211/easy-gui-for-shortcut-key-creation-in-allegro-x

### Multi-key and single-key accelerators
- Statement: The editor shall support single-key (unmodified) hotkeys and multi-key sequences, such as menu accelerator chains.
- Detail: Altium uses menu-letter chains such as L, then a layer key, and J, then L. KiCad uses single-key hotkeys plus "First hotkey selects tool".
- Found in: KiCad partial; Altium yes; OrCAD X unknown; Allegro X unknown
- Priority: could
- Sources: https://www.altium.com/documentation/altium-designer/pcb/your-view-of-the-board; pcbnew/dialogs/panel_edit_options_base.cpp

### Mouse gestures (strokes)
- Statement: The editor shall support mouse-stroke gestures mapped to commands.
- Detail: Allegro has strokes (the Stroke Editor), for example drawing a "Z" to zoom. Not present in KiCad or Altium.
- Found in: KiCad no; Altium no; OrCAD X yes; Allegro X yes
- Priority: could
- Sources: https://community.cadence.com/cadence_technology_forums/pcb-design/f/allegro-x-pcb-editor

### Touchpad conventions
- Statement: The editor shall support touchpad pinch-to-zoom and two-finger pan, with separate trackpad defaults.
- Detail: KiCad has "Reset to Trackpad Defaults", pans with horizontal scroll, and supports pinch zoom.
- Found in: KiCad yes; Altium unknown; OrCAD X unknown; Allegro X unknown
- Priority: should
- Sources: common/dialogs/panel_mouse_settings_base.cpp

### Tool modality and cancel semantics
- Statement: Escape shall cancel the current operation, a second Escape shall exit the tool, and the selection tool shall be the default state.
- Detail: KiCad has `common.Interactive.cancel` and `finish`. Altium uses Esc or right-click to exit placement. Allegro uses Done and Cancel in the popup.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: common/tool/actions.cpp; https://www.altium.com/documentation/altium-designer/pcb/environment-setup

### Repeat last command
- Statement: The editor shall let the user repeat the last command with a hotkey.
- Detail: Allegro's right-click popup offers repeating the last command. KiCad has no general repeat command. Altium could not be confirmed.
- Found in: KiCad no; Altium unknown; OrCAD X yes; Allegro X yes
- Priority: could
- Sources: common/tool/actions.cpp

### Non-modal message and infobar notifications
- Statement: The editor shall report warnings and status (such as an outdated zone fill or a file changed on disk) in non-blocking infobars rather than modal dialogs where possible.
- Detail: KiCad uses `wx_infobar` for messages such as "zones need refill" and for files changed externally.
- Found in: KiCad yes; Altium yes; OrCAD X unknown; Allegro X unknown
- Priority: should
- Sources: common/widgets/wx_infobar.cpp

### External file change detection
- Statement: The editor shall detect when the open board file has been changed on disk and offer to reload it.
- Detail: KiCad watches the file and offers a reload. Altium does the same for version-controlled files.
- Found in: KiCad yes; Altium yes; OrCAD X unknown; Allegro X unknown
- Priority: should
- Sources: common/widgets/wx_infobar.cpp

## Preferences and profiles

### Central preferences dialog
- Statement: The editor shall provide one searchable preferences dialog covering display, editing, mouse, grids, colours, hotkeys and plugins, with a per-page "reset to defaults".
- Detail: KiCad's Preferences has panels for common, mouse, hotkeys, toolbar, display, edit, origin, grid, colour, plugins and data collection. Altium has the Preferences dialog with System and PCB Editor pages. Allegro has the User Preferences Editor.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: common/dialogs/ (panel_*); pcbnew/dialogs/ (panel_display_options, panel_edit_options)

### Import and export of preferences
- Statement: The user shall be able to export all preferences to a file and import them on another machine or into another version.
- Detail: KiCad imports settings from a previous version on first run and stores them as JSON files. Altium has Preferences » Save/Load. Allegro uses the env file and UPE.
- Found in: KiCad partial; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: common/settings

### Named profiles / workspaces
- Statement: The editor shall support named preference profiles (layout, hotkeys, colours) that can be switched at run time.
- Detail: OrCAD X Presto advertises "environment personalization". Not confirmed as switchable profiles in any surveyed tool.
- Found in: KiCad no; Altium partial; OrCAD X partial; Allegro X unknown
- Priority: could
- Sources: https://resources.pcb.cadence.com/blog/2024-cadence-techtalk-introducing-orcad-x-webinar-recap

### Project- and board-level settings separate from user preferences
- Statement: Design-specific settings (rules, layer names, net classes, presets, grid choices) shall be stored with the design, separately from per-user application preferences.
- Detail: KiCad keeps project settings in .kicad_pro and local state in .kicad_prl. Altium stores PCB document settings in the document. Allegro stores them in the .brd database.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: include/project.h

### Session restore
- Statement: The editor shall optionally reopen previously open files and restore the view and layer state on launch.
- Detail: KiCad has "Remember open files for next project launch" and a file history size setting.
- Found in: KiCad yes; Altium yes; OrCAD X unknown; Allegro X unknown
- Priority: should
- Sources: common/dialogs/panel_common_settings_base.cpp

### Path variables
- Statement: The editor shall support user-defined path variables for libraries and models, so that projects stay portable between machines.
- Detail: KiCad has `configurePaths` (environment variables such as KICAD*_FOOTPRINT_DIR).
- Found in: KiCad yes; Altium partial; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: common/tool/actions.cpp

## Scripting, automation and APIs

### Embedded scripting language
- Statement: The editor shall embed a scripting language with access to the full board data model, able to read, create, modify and delete objects inside an undoable transaction.
- Detail: KiCad has a Python console (SWIG bindings, being deprecated) and action plugins. Altium has the Scripting System (DelphiScript, JavaScript) with the PCB API. Allegro has SKILL (axl functions) and Tcl. In OrCAD X, SKILL is limited to higher tiers.
- Found in: KiCad yes; Altium yes; OrCAD X partial; Allegro X yes
- Priority: must
- Sources: pcbnew/tools/pcb_actions.cpp (showPythonConsole); https://community.cadence.com/cadence_technology_forums/pcb-design/f/allegro-x-scripting-skill/41348/compare-keepout-shapes/1359543

### Out-of-process API server
- Statement: The editor shall expose a versioned, language-neutral IPC API so that external processes can query and modify the open board, manage selection, run actions, and group changes into undoable commits.
- Detail: KiCad's protobuf IPC API (api/proto) provides GetItems, CreateItems, UpdateItems, DeleteItems, BeginCommit/EndCommit, GetSelection, AddToSelection, HitTest, RunAction, GetVisibleLayers, SetActiveLayer, RefillZones, InteractiveMoveItems, SaveDocument and more. Altium and Cadence expose COM or SKILL IPC rather than a public protobuf/JSON API.
- Found in: KiCad yes; Altium partial; OrCAD X partial; Allegro X partial
- Priority: must
- Sources: api/proto/board/board_commands.proto; api/proto/common/commands/

### Plugin system with UI integration
- Statement: Plugins shall be able to register commands with names, icons, hotkeys, toolbar buttons and menu entries, and the plugin list shall be reloadable without restarting.
- Detail: KiCad has action plugins, `pluginsReload`, `pluginsShowFolder`, the plugin settings panel, and the Plugin and Content Manager (PCM). Altium has extensions and script projects. Allegro adds menus through SKILL.
- Found in: KiCad yes; Altium yes; OrCAD X partial; Allegro X yes
- Priority: must
- Sources: pcbnew/dialogs/panel_pcbnew_action_plugins.cpp; common/dialogs/panel_plugin_settings.cpp; kicad/pcm

### Plugin package manager
- Statement: The editor shall provide a package manager to discover, install, update and remove plugins and content from repositories.
- Detail: KiCad has the Plugin and Content Manager (PCM), with repository support.
- Found in: KiCad yes; Altium partial; OrCAD X unknown; Allegro X unknown
- Priority: should
- Sources: kicad/pcm; common/dialogs/panel_packages_and_updates.cpp

### Macro recording and replay
- Statement: The editor shall record a sequence of user interactions as a replayable script.
- Detail: Allegro has File > Script record and replay, and a journal file. KiCad and Altium have no recorder.
- Found in: KiCad no; Altium no; OrCAD X yes; Allegro X yes
- Priority: could
- Sources: pcbnew/tools/pcb_actions.cpp

### Headless command-line interface
- Statement: The editor's core shall be usable headless from a command line for batch jobs (DRC, exports, scripted edits) without opening the GUI.
- Detail: KiCad has `kicad-cli` and a jobs runner. Allegro offers batch command-line utilities. Altium uses OutJobs inside the GUI or its automation services.
- Found in: KiCad yes; Altium partial; OrCAD X partial; Allegro X yes
- Priority: must
- Sources: kicad/kicad_cli.cpp; kicad/jobs_runner.cpp

### Every command addressable by name
- Statement: Every interactive command shall have a stable identifier that scripts, hotkeys, menus, toolbars and the API can invoke.
- Detail: KiCad's TOOL_ACTION names (for example `pcbnew.Control.flipBoard`) are invocable through `RunAction` in the IPC API. Allegro command names can be typed or scripted.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: pcbnew/tools/pcb_actions.cpp; api/proto/common/commands/

### API access to view state
- Statement: The API shall expose and control view state: visible layers, active layer, appearance settings, view extents and highlighting.
- Detail: KiCad's IPC API has GetVisibleLayers/SetVisibleLayers, GetActiveLayer/SetActiveLayer, Get/SetBoardEditorAppearanceSettings and RefreshEditor.
- Found in: KiCad yes; Altium yes; OrCAD X partial; Allegro X yes
- Priority: should
- Sources: api/proto/board/board_commands.proto

## Project, version control, collaboration and compare

### Project manager integration
- Statement: The editor shall open designs in a project context showing related files (board, rules, libraries, outputs) and recent projects.
- Detail: KiCad has the project manager with a project tree and `showProjectManager`. Altium has the Projects panel. Allegro uses Project Manager / Workflow Manager.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad/project_tree_pane.cpp; common/tool/actions.cpp

### Built-in Git support
- Statement: The editor shall provide built-in version control operations (init, clone, status, commit, push, pull, branch, switch, revert, conflict resolution) with per-file status shown in the project tree.
- Detail: KiCad's common/git handlers cover init, clone, add, remove, commit, push, pull, sync, branch, switch branch, revert, resolve conflict, status and compare. Altium has Git and SVN in the Storage Manager and projects, plus Altium 365 Workspace. Allegro integrates with Pulse version control.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: common/git/; https://community.cadence.com/cadence_blogs_8/b/pcb/posts/team-design-with-allegro-symphony-and-allegro-pulse

### Diff-friendly file format
- Statement: The native board format shall be text-based, deterministic in ordering, and stable across saves, so that line-based diffs and merges are meaningful.
- Detail: KiCad's S-expression .kicad_pcb has prettified, deterministic output. Altium's and Allegro's formats are binary or proprietary.
- Found in: KiCad yes; Altium no; OrCAD X no; Allegro X no
- Priority: should
- Sources: include/local_history.h (KICAD_FORMAT); common/io/kicad

### Visual design compare
- Statement: The editor shall compare two versions of a board and show added, removed and changed objects graphically and as a list, with navigation between differences.
- Detail: KiCad has a footprint diff (`DiffFootprint`, footprint_diff_widget) and a git compare handler, but no full board visual diff. Altium 365 offers visual compare of PCB revisions. Allegro's Design Compare compares netlist XML rather than layouts.
- Found in: KiCad partial; Altium yes; OrCAD X partial; Allegro X partial
- Priority: should
- Sources: common/widgets/footprint_diff_widget.cpp; common/git/git_compare_handler.cpp; https://community.cadence.com/cadence_technology_forums/pcb-design/f/allegro-x-pcb-editor/51378/comparing-two-pcb-layout-databases-in-allegro-pcb-editor

### Real-time concurrent multi-user editing
- Statement: The editor shall allow several designers to edit the same board at the same time, with each user's changes propagating to the others and conflicts prevented or resolved.
- Detail: Allegro has Symphony Team Design (since 17.4): a shared database served over TCP, no partitioning, and exclusive Constraint Manager access. Altium has PCB CoDesign: local copies with changes merged through the Workspace, plus collaborator visualisation and soft locks. GoEngineer reports real-time concurrent editing for OrCAD X Presto. KiCad has none.
- Found in: KiCad no; Altium partial; OrCAD X partial; Allegro X yes
- Priority: could
- Sources: https://resources.pcb.cadence.com/team-design/getting-started-with-symphony-team-design; https://www.altium.com/documentation/altium-designer/pcb/codesign; https://www.goengineer.com/en-us/orcad-x-presto-pcb-editor

### Design partitioning
- Statement: The editor shall let a board be split into partitions that are checked out, edited separately and merged back.
- Detail: Allegro has Design Partitioning (asynchronous team design).
- Found in: KiCad no; Altium partial; OrCAD X no; Allegro X yes
- Priority: could
- Sources: https://resources.pcb.cadence.com/i/1180266/4

### Edit locks and collaborator visibility
- Statement: When a design is shared, the editor shall show who else is editing it and warn before conflicting edits.
- Detail: Altium has collaborator visualisation and soft locks, which can be overridden with "Ignore Lock" or "Revert My Edits".
- Found in: KiCad no; Altium yes; OrCAD X unknown; Allegro X partial
- Priority: could
- Sources: https://altium.com/documentation/altium-designer/collaborators-visualization-conflict-prevention

### Review comments and markup
- Statement: The editor shall let reviewers attach threaded comments to locations or objects on the board, shown in the canvas and a comments panel, with resolve and assign states.
- Detail: Altium 365 comments appear in Altium Designer and in the web viewer. OrCAD X advertises on-design collaboration tools. KiCad has no review comments, only text and graphics on user layers.
- Found in: KiCad no; Altium yes; OrCAD X yes; Allegro X unknown
- Priority: should
- Sources: https://resources.altium.com/p/pcb-design-review-and-collaboration-altium-concord-pro; https://www.goengineer.com/en-us/orcad-x-presto-pcb-editor

### Read-only viewer mode
- Statement: The editor shall open designs in a read-only viewer mode with navigation, measure, search and comments but no editing.
- Detail: Allegro has the Free Physical Viewer. Altium has the 365 Viewer. KiCad can open boards read-only.
- Found in: KiCad partial; Altium yes; OrCAD X yes; Allegro X yes
- Priority: could
- Sources: https://community.cadence.com/cadence_technology_forums/pcb-design/f/allegro-x-pcb-editor/65230/allegro-free-physical-viewer---how-to-export-copy-search-panel/1406401

## Performance, platform, accessibility and help

### Large-board interactivity
- Statement: The editor shall stay interactive (pan and zoom above 30 fps, selection feedback under 100 ms) on boards with at least 20,000 components, 200,000 track segments and 50 layers.
- Detail: Cadence advertises 20x faster load and 10x lower memory on large designs in OrCAD X. KiCad uses view caching and incremental connectivity. The thresholds are proposed targets, not vendor figures.
- Found in: KiCad partial; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: https://www.goengineer.com/en-us/orcad-x-presto-pcb-editor

### Background processing with progress and cancel
- Statement: Long operations (zone fill, DRC, load, connectivity) shall run with a progress indicator and be cancellable, and shall run off the UI thread.
- Detail: KiCad has progress reporters (`wx_progress_reporters`) and multithreaded zone filling and DRC.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: common/widgets/wx_progress_reporters.cpp

### Cross-platform support
- Statement: The editor shall run natively on Windows, macOS and Linux with the same file format and features.
- Detail: KiCad runs on Windows, macOS and Linux. Altium Designer is Windows only. OrCAD X and Allegro X target Windows, with Linux for Allegro on some platforms (unconfirmed for 25.1).
- Found in: KiCad yes; Altium no; OrCAD X no; Allegro X partial
- Priority: must
- Sources: README.md

### Internationalisation
- Statement: All UI strings shall be translatable, and the editor shall support switching the UI language, Unicode text in designs, and locale-independent number parsing.
- Detail: KiCad uses `_()` and `_HKI()` translated strings and has a translation/ directory with many languages. Altium is localised into several languages, including Chinese, Japanese and German.
- Found in: KiCad yes; Altium yes; OrCAD X partial; Allegro X partial
- Priority: must
- Sources: translation/; pcbnew/widgets/appearance_controls.cpp

### Accessibility
- Statement: The editor shall support keyboard-only operation of all dialogs and panels, screen-reader labels on controls, colour-blind-safe default themes, and scalable UI fonts.
- Detail: KiCad partially supports this through wxWidgets native controls and alternating table row colours. No surveyed tool documents canvas accessibility.
- Found in: KiCad partial; Altium unknown; OrCAD X unknown; Allegro X unknown
- Priority: should
- Sources: common/dialogs/panel_common_settings_base.cpp

### Integrated help and command documentation
- Statement: The editor shall link each dialog and command to its documentation and show a tooltip with each command's description and hotkey.
- Detail: KiCad has `help`, `gettingStarted` and `listHotKeys`, and every TOOL_ACTION carries a tooltip. Altium can press F1 over any command or panel for context help.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: common/tool/actions.cpp

### Onboarding and templates
- Statement: The editor shall offer a getting-started experience: project templates, sample designs, and a first-run tour of the main panels and navigation.
- Detail: KiCad has project templates (`project_template`), demos and `gettingStarted`. Altium has getting-started tutorials and example projects.
- Found in: KiCad partial; Altium yes; OrCAD X yes; Allegro X partial
- Priority: should
- Sources: kicad/project_template.cpp; demos/

### Software update notification
- Statement: The editor shall check for and announce new versions and plugin updates, with the option to disable it.
- Detail: KiCad has `update_manager` and "Packages and Updates" preferences.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: could
- Sources: kicad/update_manager.cpp; common/dialogs/panel_packages_and_updates.cpp

### Opt-in diagnostics and crash reporting
- Statement: The editor shall offer opt-in crash reporting and anonymous usage data, with a report-bug command that pre-fills version information.
- Detail: KiCad has a "Data collection" preferences panel and `reportBug`.
- Found in: KiCad yes; Altium unknown; OrCAD X unknown; Allegro X unknown
- Priority: could
- Sources: common/dialogs/panel_data_collection.cpp; common/tool/actions.cpp
