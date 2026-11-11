# 06 Manufacturing outputs, documentation and release

Survey basis: KiCad 10 source at /home/tom/dev/ticad/third_party/kicad (paths below are relative to that root); Altium Designer, OrCAD X (Presto) and Allegro X public documentation, Cadence blogs/forums and training material. Where public material could not confirm a capability, the tool is marked "unknown". Cadence's public documentation is thin; several Allegro/OrCAD entries rely on Cadence datasheets, blogs and forum answers, which are weaker evidence than the Altium documentation or the KiCad source.

Common source abbreviations used below:
- [KC-PLOT] pcbnew/pcb_plot_params.h, pcbnew/dialogs/dialog_plot.cpp, common/plotters/
- [KC-JOBS] common/jobs/ (job_export_pcb_*.h, jobset.h, jobs_output_archive.h, jobs_output_folder.h, job_special_copyfiles.h, job_special_execute.h)
- [KC-CLI] kicad/cli/command_pcb_export_*.cpp, kicad/cli/command_jobset_run.cpp
- [AD-OUTJOB] https://altium.com/documentation/altium-designer/preparing-manufacturing-data-with-output-jobs
- [AD-DRAFT] https://www.altium.com/documentation/altium-designer/draftsman ; https://www.altium.com/documentation/altium-designer/quicknav/draftsman-design-objects
- [AD-ASSY] https://www.altium.com/documentation/altium-designer/preparing-for-manufacture/output-jobs/assembly-data
- [AD-REL] https://www.altium.com/documentation/altium-designer/tutorial/output-documentation-project-release
- [AD-PANEL] https://www.altium.com/documentation/altium-designer/board-panelization
- [CDN-MFGOPT] https://www.ema-eda.com/wp-content/uploads/2024/04/allegro-pcb-designer-manufacturing-option.pdf (Allegro PCB Designer Manufacturing Option datasheet: DFM Checker, Documentation Editor, Panel Editor)
- [CDN-PRESTO] https://resources.pcb.cadence.com/home/unlocking-new-features-in-orcad-x-presto-a-pcb-layout-recap-faq ; https://www.ema-eda.com/how-to-page/how-to-export-a-manufacturing-package-in-orcad/
- [CDN-MFGFILES] https://resources.pcb.cadence.com/blog/2025-pcb-manufacturing-files

## Gerber fabrication data

### Gerber RS-274X layer output
- Statement: The editor shall export every fabrication layer (copper, solder mask, paste, legend, board outline, mechanical/documentation layers) as an extended Gerber (RS-274X) file with embedded apertures.
- Detail: KiCad Plot dialog (format Gerber) and `kicad-cli pcb export gerbers`; Altium Gerber Setup (Fabrication Outputs » Gerber Files); Allegro/OrCAD Artwork Control Form (Manufacture » Artwork) driven by film records; OrCAD X Presto batch manufacturing generator.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: [KC-PLOT]; common/plotters/GERBER_plotter.cpp; [KC-CLI] command_pcb_export_gerbers.cpp; [AD-OUTJOB]; [CDN-PRESTO]; https://community.cadence.com/cadence_technology_forums/pcb-design/f/allegro-x-pcb-editor/50816/understanding-pcb-artwork-data

### Gerber X2 file and object attributes
- Statement: The editor shall optionally write Gerber X2 attributes: file attributes (.FileFunction, .FilePolarity, .Part, .SameCoordinates, .GenerationSoftware, .CreationDate, .ProjectId, .MD5) and aperture attributes (.AperFunction such as ViaPad, SMDPad, ComponentPad, Conductor, Profile).
- Detail: KiCad "Use extended X2 format" plot option writes %TF/%TA attributes; Altium "Gerber X2" output generator writes X2 with stack and pad/via functions. Allegro artwork attribute support not confirmed publicly.
- Found in: KiCad yes; Altium yes; OrCAD X unknown; Allegro X unknown
- Priority: must
- Sources: common/plotters/GERBER_plotter.cpp; common/jobs/job_export_pcb_gerbers.h (m_useX2Format); https://techdocs.altium.com/display/ADOH1/Gerber+X2+Support

### Gerber X2 netlist attributes
- Statement: The editor shall optionally write object attributes (.N net, .P pin, .C component) into copper Gerber layers so a CAM system can reconstruct the netlist.
- Detail: KiCad "Include netlist attributes" (m_includeNetlistAttributes); KiCad GerbView can highlight by net/component/attribute from these. Altium X2 includes net info.
- Found in: KiCad yes; Altium yes; OrCAD X unknown; Allegro X unknown
- Priority: should
- Sources: [KC-PLOT]; gerbview/X2_gerber_attributes.cpp; https://techdocs.altium.com/display/ADOH1/Gerber+X2+Support

### Gerber X3 component (assembly) layers
- Statement: The editor shall export per-side Gerber X3 component files carrying component reference, location, rotation, footprint, value, manufacturer part data and pin positions.
- Detail: KiCad position file in "Gerber" format writes X3 placement files with .CRot, .CMfr, .CMPN, .CFtp and ComponentPin flashes (gerber_placefile_writer.cpp).
- Found in: KiCad yes; Altium unknown; OrCAD X unknown; Allegro X unknown
- Priority: should
- Sources: pcbnew/exporters/gerber_placefile_writer.cpp; common/jobs/job_export_pcb_pos.h (FORMAT::GERBER)

### Gerber job file
- Statement: The editor shall write a Gerber job file (.gbrjob, JSON) listing every generated file with its function and polarity plus board-level data (size, layer count, finish, stackup, design rules summary).
- Detail: KiCad "Generate Gerber job file" (gerber_jobfile_writer.cpp), readable by KiCad GerbView "Open Gerber Job File".
- Found in: KiCad yes; Altium unknown; OrCAD X unknown; Allegro X unknown
- Priority: should
- Sources: pcbnew/exporters/gerber_jobfile_writer.cpp; gerbview/job_file_reader.cpp

### Gerber coordinate format and units
- Statement: The editor shall let the user select Gerber units (mm/inch) and coordinate precision (integer and decimal digits), defaulting to a precision of at least 4.6 mm.
- Detail: KiCad Gerber precision 4.5/4.6 mm; Altium Gerber Setup units and format (2:3 to 2:5 inch, 4:2 to 4:4 mm); Allegro Artwork Control Form » General Parameters » Format integer/decimal places.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: common/jobs/job_export_pcb_gerbers.h (m_precision); https://community.cadence.com/cadence_technology_forums/pcb-design/f/allegro-x-pcb-editor/51975/gerber-parameters---decimal-places-not-up-to-ucamco-standard

### Aperture macro and region control
- Statement: The editor shall emit pads and pours as regions or aperture macros and shall offer an option to disable aperture macros for downstream tools that mishandle them.
- Detail: KiCad "Disable aperture macros"; Allegro artwork options for unfilled/fill and suppress shape fill; Altium "Optimize change location commands"/"Generate DRC rules export" options.
- Found in: KiCad yes; Altium partial; OrCAD X partial; Allegro X partial
- Priority: should
- Sources: common/jobs/job_export_pcb_plot.h (m_disableApertureMacros)

### Per-file layer composition
- Statement: The editor shall let each output file combine an arbitrary set of layers (e.g. board outline added to every Gerber, a layer plotted on all layers).
- Detail: KiCad "Plot on all layers" sequence and per-layer selection; Allegro film records compose class/subclass lists per film; Altium Gerber Setup "Plot layers" plus mechanical layer "Add to all plots".
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: [KC-PLOT] (m_plotOnAllLayersSequence); [CDN-PRESTO]

### File naming conventions
- Statement: The editor shall name output files from a configurable template, including selectable conventions for layer file extensions.
- Detail: KiCad "Use Protel filename extensions" (.GTL, .GBL...) or .gbr; Altium uses Protel extensions; Allegro names files by film name.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: [KC-PLOT] (m_useGerberProtelExtensions)

### Mask/paste and legend processing at plot time
- Statement: The editor shall offer plot-time options to subtract solder-mask openings from legend, to plot or omit vias/NPTH pads on given layers, and to control via tenting on mask layers.
- Detail: KiCad "Subtract soldermask from silkscreen", "Skip NPTH pads", via tenting from board setup; Altium Gerber Setup options and mask expansion rules; Allegro film options (suppress unconnected pads, via exclusion).
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: [KC-PLOT] (m_subtractMaskFromSilk, m_skipNPTH_Pads)

### Zone refill check before output
- Statement: The editor shall verify that copper pours are up to date before generating fabrication outputs and refill them or warn if they are not.
- Detail: KiCad m_checkZonesBeforePlot; Allegro shape "out of date" checks; Altium "Repour polygons" prompts.
- Found in: KiCad yes; Altium yes; OrCAD X partial; Allegro X partial
- Priority: must
- Sources: common/jobs/job_export_pcb_plot.h (m_checkZonesBeforePlot)

### Negative plane output
- Statement: The editor shall plot planes and other layers in negative polarity when requested.
- Detail: KiCad "Negative plot"; Allegro film "Plot mode: Negative"; Altium split/internal planes plotted negative.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: [KC-PLOT] (m_negative)

## Drill and NC route data

### Excellon drill files
- Statement: The editor shall export plated and non-plated holes as Excellon NC drill files with selectable units, zero suppression (leading, trailing, keep, decimal) and coordinate format.
- Detail: KiCad Generate Drill Files dialog; Altium NC Drill Setup; Allegro/OrCAD NC Parameters + NC Drill (Manufacture » NC).
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: pcbnew/exporters/gendrill_excellon_writer.cpp; common/jobs/job_export_pcb_drill.h; [CDN-PRESTO]

### Gerber X2 drill files
- Statement: The editor shall optionally export drill and route data as Gerber X2 files with drill attributes (plated, non-plated, via, component, backdrill).
- Detail: KiCad drill format GERBER (gendrill_gerber_writer.cpp).
- Found in: KiCad yes; Altium unknown; OrCAD X unknown; Allegro X unknown
- Priority: should
- Sources: pcbnew/exporters/gendrill_gerber_writer.cpp

### PTH/NPTH and layer-pair split
- Statement: The editor shall write separate drill files per plated/non-plated class and per drill span (through, blind, buried, microvia layer pair, backdrill), with an option to merge PTH and NPTH.
- Detail: KiCad "PTH and NPTH in single file" option, separate files per layer pair; Altium per drill pair; Allegro NC drill by layer (separate files for blind/buried) and backdrill files.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: common/jobs/job_export_pcb_drill.h (m_excellonCombinePTHNPTH)

### Slots and routed holes
- Statement: The editor shall output oval holes and slots either as routed (G00/G01) paths or as G85 drilled slots, selectable by the user.
- Detail: KiCad "Oval holes drill mode: use route command / alternate"; Allegro NC Route output for slots and board routing; Altium slot hole output in NC Drill.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: common/jobs/job_export_pcb_drill.h (m_excellonOvalDrillRoute)

### NC route / profile output
- Statement: The editor shall export the board profile and internal cutouts as an NC route file.
- Detail: Allegro Manufacture » NC » NC Route; Altium NC drill can include board outline routing (limited); KiCad has no NC route for outline (Edge.Cuts Gerber instead).
- Found in: KiCad no; Altium partial; OrCAD X yes; Allegro X yes
- Priority: could
- Sources: [CDN-PRESTO]

### Drill origin
- Statement: The editor shall output drill and placement coordinates relative to either the absolute origin or a user-placed drill/place origin.
- Detail: KiCad Drill/Place File Origin tool; Altium relative origin; Allegro design origin or NC parameters offset.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: common/jobs/job_export_pcb_drill.h (DRILL_ORIGIN); pcbnew/tools/pcb_actions.cpp ("Drill/Place File Origin")

### Drill map
- Statement: The editor shall generate a drill map showing each hole with a symbol per tool size, in at least PDF, Gerber, DXF and SVG.
- Detail: KiCad drill map formats PostScript, Gerber X2, DXF, SVG, PDF; Altium Drill Drawing layer and Draftsman Drill Drawing View; Allegro drill symbols via Drill Legend.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: common/jobs/job_export_pcb_drill.h (MAP_FORMAT)

### Drill table / legend
- Statement: The editor shall generate a drill table listing per tool: symbol, finished size, tolerance, plating, quantity and span, placeable on a drawing and updating automatically.
- Detail: Allegro/OrCAD Manufacture » NC » Drill Legend (with tolerances, plated/non-plated); Altium Draftsman Drill Table (live, per layer pair, dual units); KiCad writes a drill report text file and a legend on the drill map but has no placeable live drill table.
- Found in: KiCad partial; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: common/jobs/job_export_pcb_drill.h (m_generateReport); [AD-DRAFT]; https://ema-eda.com/courses/orcad-pcb-23-1-walk-through/lessons/lesson-10-manufacturing-export-2

### Drill tolerance and finished vs drilled size
- Statement: The editor shall store per-hole tolerances and report finished hole size distinctly from tool size.
- Detail: Allegro padstack drill tolerance +/- feeds drill legend; Altium hole tolerance on pads shown in Drill Table; KiCad has no hole tolerance field.
- Found in: KiCad no; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: [AD-DRAFT]; [CDN-MFGFILES]

### Backdrill and press-fit outputs
- Statement: The editor shall export backdrill data (depth or stop layer per hole) in drill files and drill tables.
- Detail: Allegro backdrill setup and backdrill NC output; Altium back-drill pairs in Layer Stack Legend and drill files; KiCad 10 supports backdrill in pad/via definitions (verify output).
- Found in: KiCad partial; Altium yes; OrCAD X unknown; Allegro X yes
- Priority: should
- Sources: [AD-DRAFT]; [CDN-MFGOPT]

## Intelligent data formats and netlists

### ODB++ export
- Statement: The editor shall export a complete ODB++ job (layers, drills, components, nets, stackup, attributes) as a directory or compressed archive.
- Detail: KiCad File » Fabrication Outputs » ODB++ (units, precision, compression zip/tgz/none); Altium ODB++ Files output; Allegro/OrCAD via ODB++ Inside, Presto batch generator.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: common/jobs/job_export_pcb_odb.h; pcbnew/dialogs/dialog_export_odbpp.cpp; [CDN-PRESTO]

### IPC-2581 export with revision selection
- Statement: The editor shall export IPC-2581 and let the user choose the revision (at least B and C), units and precision.
- Detail: KiCad dialog_export_2581 offers rev B/C; Altium File » Fabrication Outputs » IPC-2581 (revision, units, precision); Allegro File » Export » IPC2581 (version 1/A/B/C, functional mode/level, film domain selection).
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: pcbnew/dialogs/dialog_export_2581.h; https://www.altium.com/documentation/altium-designer/ipc-2581-support; https://community.cadence.com/cadence_blogs_8/b/pcb/posts/ipc-2581-pcb

### IPC-2581 BOM and stackup content
- Statement: The IPC-2581 export shall include a BOM section with configurable property-to-field mapping (internal ID, manufacturer, MPN, distributor, distributor PN) and the full stackup with materials and impedance data.
- Detail: KiCad m_colInternalId/m_colMfg/m_colMfgPn/m_colDist/m_colDistPn, BOM revision; Allegro stackup and BOM in IPC-2581; Altium includes stackup.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: common/jobs/job_export_pcb_ipc2581.h

### Selective/IP-protected export
- Statement: The editor shall allow intelligent-format exports to be limited to a subset of data (functional mode or level, selected layers, omit netlist or BOM) to protect IP.
- Detail: Allegro IPC-2581 functional modes (USERDEF, FABRICATION, ASSEMBLY, TEST, STENCIL, DOCUMENTATION, DESIGN) and level, film domain selection; Allegro Manufacturing Option "export subset of design data".
- Found in: KiCad partial; Altium partial; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: [CDN-MFGOPT]; https://community.cadence.com/cadence_blogs_8/b/pcb/posts/ipc-2581-pcb

### IPC-D-356 netlist
- Statement: The editor shall export an IPC-D-356(A) bare-board test netlist including test access side, pad sizes, through/blind via data and midpoints.
- Detail: KiCad Fabrication Outputs » IPC-D-356 (export_d356.cpp); Altium Test Point Report / IPC-D-356A; Allegro File » Export » IPC 356.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: pcbnew/exporters/export_d356.cpp; [AD-ASSY]

### GenCAD export
- Statement: The editor shall export GenCAD 1.4 with options for unique pin names, flipping bottom footprints and using the drill origin.
- Detail: KiCad Export GenCAD dialog; Altium GenCAD output; Allegro GenCAD and Fabmaster FATF export.
- Found in: KiCad yes; Altium yes; OrCAD X unknown; Allegro X yes
- Priority: should
- Sources: pcbnew/exporters/export_gencad_writer.cpp; pcbnew/dialogs/dialog_gencad_export_options.cpp

### Other test/assembly CAD neutral formats
- Statement: The editor could export additional neutral assembly/test formats (e.g. Fabmaster FATF, generic CSV component/pin/net dumps) via pluggable exporters.
- Detail: Allegro Fabmaster out and extracta-based reports; KiCad footprint report (.rpt) and HyperLynx export; Altium report generators.
- Found in: KiCad partial; Altium partial; OrCAD X unknown; Allegro X yes
- Priority: could
- Sources: pcbnew/exporters/export_hyperlynx.cpp; pcbnew/tools/pcb_actions.cpp ("Footprint Report")

### Gerber/ODB++ import back to board
- Statement: The editor should import Gerber/Excellon data as reference graphics or convert it to board objects for legacy data recovery.
- Detail: KiCad GerbView "Export to PCB Editor"; Altium CAMtastic Export » to PCB; Allegro Gerber/IPC-2581 import.
- Found in: KiCad yes; Altium yes; OrCAD X unknown; Allegro X partial
- Priority: could
- Sources: gerbview/export_to_pcbnew.cpp

## Plots, prints and graphic exports

### PDF plot output
- Statement: The editor shall plot selected layers to vector PDF, either one file per layer or one multi-page file, with text kept searchable.
- Detail: KiCad PDF plot "Generate single PDF" (m_pdfSingle), outline font text; Altium Smart PDF and Draftsman Export to PDF; Allegro File » Export » PDF.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: common/plotters/PDF_plotter.cpp; common/jobs/job_export_pcb_pdf.h

### PDF bookmarks, metadata and interactivity
- Statement: The editor shall write PDF bookmarks per page/layer and component, document metadata, and optionally clickable component property popups.
- Detail: KiCad PDF outline nodes per page/group, property popups (m_PDFFrontFPPropertyPopups), metadata; Altium Smart PDF bookmarks for components/nets and Draftsman multi-page PDF.
- Found in: KiCad yes; Altium yes; OrCAD X unknown; Allegro X unknown
- Priority: should
- Sources: common/plotters/PDF_plotter.cpp (addOutlineNode); pcbnew/pcb_plot_params.h

### 3D PDF
- Statement: The editor could export an interactive 3D PDF of the assembled board.
- Detail: Altium Export » PDF3D; Allegro 3D PDF via 3D canvas (unverified).
- Found in: KiCad no; Altium yes; OrCAD X unknown; Allegro X unknown
- Priority: could
- Sources: https://www.altium.com/documentation/altium-designer

### SVG export
- Statement: The editor shall export layers to SVG with options for colour/monochrome, precision and fit-page-to-board.
- Detail: KiCad SVG plotter (m_svgPrecision, m_svgFitPageToBoard); Altium/Cadence via PDF/DXF only.
- Found in: KiCad yes; Altium unknown; OrCAD X unknown; Allegro X unknown
- Priority: should
- Sources: common/plotters/SVG_plotter.cpp; common/jobs/job_export_pcb_svg.h

### DXF/DWG export
- Statement: The editor shall export board layers to DXF (and should to DWG) with layer mapping, units, outline vs filled mode and polygon mode.
- Detail: KiCad DXF plot (units, polygon mode, multi-layered DXF option); Altium Export » AutoCAD DWG/DXF with layer mapping; Allegro File » Export » DXF with layer conversion file.
- Found in: KiCad partial (no DWG); Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: common/plotters/DXF_plotter.cpp; pcbnew/pcb_plot_params.h (m_DXFExportAsMultiLayeredFile)

### Legacy plotter formats
- Statement: The editor could export PostScript and HPGL plot files.
- Detail: KiCad PS and HPGL jobs (HPGL deprecated); Allegro/Altium print drivers.
- Found in: KiCad yes; Altium partial; OrCAD X unknown; Allegro X partial
- Priority: could
- Sources: common/jobs/job_export_pcb_ps.h; common/jobs/job_export_pcb_hpgl.h

### Per-plot scale, mirror and fit
- Statement: Each plot shall support scale (1:1, fit to page, custom), mirroring, fine X/Y scale correction and line-width adjustment.
- Detail: KiCad scale selection, auto-scale, fine scale adjust X/Y, width adjust, mirror; Altium printout properties; Allegro film rotation/mirror/offset.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: pcbnew/pcb_plot_params.h

### Drill marks on plots
- Statement: Plots shall offer hole display as none, small mark or actual size.
- Detail: KiCad DRILL_MARKS option; Altium Print/PDF hole options.
- Found in: KiCad yes; Altium yes; OrCAD X unknown; Allegro X unknown
- Priority: should
- Sources: pcbnew/pcb_plot_params.h (m_drillMarks)

### Plot content filters
- Statement: Plots shall allow inclusion/exclusion of reference designators, values, other footprint text, pad numbers, sketch-mode pads on fabrication layers and the drawing sheet frame.
- Detail: KiCad plot options (m_plotReference, m_plotValue, m_plotFPText, m_sketchPadsOnFabLayers, m_plotPadNumbers, m_plotDrawingSheet); Altium print layer/object filters; Allegro film class/subclass composition.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: pcbnew/pcb_plot_params.h

### Colour themes and monochrome
- Statement: Graphic exports shall be selectable as colour (using a named colour theme or the stackup's physical colours) or black-and-white, with configurable background colour.
- Detail: KiCad color theme, black-and-white, PDF background colour; Altium printout colour sets.
- Found in: KiCad yes; Altium yes; OrCAD X unknown; Allegro X yes
- Priority: should
- Sources: common/jobs/job_export_pcb_plot.h (m_colorTheme, m_blackAndWhite)

### Printing
- Statement: The editor shall print layers to a system printer with the same layer selection, scale and colour options as plots.
- Detail: KiCad Print dialog; Altium Print Preview/PCB Printout; Allegro File » Plot.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: pcbnew/dialogs/dialog_print_pcbnew.cpp

### Raster 3D render images
- Statement: The editor shall render the 3D board view to PNG/JPEG at a chosen size, side, zoom, background and quality, interactively and in batch.
- Detail: KiCad `kicad-cli pcb render` and Render job (side, perspective, quality, procedural textures, appearance preset); Altium 3D view export/Draftsman realistic views; Allegro 3D canvas image export.
- Found in: KiCad yes; Altium yes; OrCAD X partial; Allegro X partial
- Priority: should
- Sources: common/jobs/job_pcb_render.h; kicad/cli/command_pcb_render.cpp

## Assembly data

### Pick-and-place / centroid file
- Statement: The editor shall export a component placement file with reference, value, footprint, X, Y, rotation and side, in CSV and fixed-column text, per side or combined.
- Detail: KiCad position file (ASCII/CSV/Gerber; side front/back/both; units); Altium Pick and Place Setup (CSV/text, columns, units); Allegro File » Export » Placement (place_txt); OrCAD X Presto assembly outputs.
- Found in: KiCad yes; Altium yes; OrCAD X partial; Allegro X yes
- Priority: must
- Sources: pcbnew/exporters/place_file_exporter.cpp; common/jobs/job_export_pcb_pos.h; [AD-ASSY]

### Placement file configuration
- Statement: The placement export shall be configurable for column selection/order, units, origin, rotation convention, bottom-side X negation and footprint inclusion filters (SMD only, exclude through-hole, exclude no-pad items).
- Detail: KiCad m_smdOnly, m_excludeFootprintsWithTh, m_negateBottomX, m_useDrillPlaceFileOrigin; Altium column/parameter selection; vendor-specific column sets should be user-definable presets.
- Found in: KiCad yes; Altium yes; OrCAD X unknown; Allegro X partial
- Priority: must
- Sources: common/jobs/job_export_pcb_pos.h

### Per-component exclusion attributes
- Statement: Each component shall carry attributes to exclude it from placement files and from the BOM, honoured by all outputs.
- Detail: KiCad "Exclude from Position Files", "Exclude from BOM" attributes; Altium Component Type (Standard, Mechanical, Graphical, Net Tie (BOM), Standard (No BOM)); Allegro NO_LOAD-like properties.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: pcbnew/tools/pcb_actions.cpp ("Exclude from Position Files"); [AD-ASSY]

### Configurable BOM from the board
- Statement: The editor shall generate a bill of materials from board data with user-defined columns, grouping, sorting, filtering and output in CSV, XLSX, HTML and PDF.
- Detail: Altium Report » Bill of Materials and ActiveBOM output with grouping and templates; Allegro/OrCAD Bill of Material report; KiCad PCB BOM only through IPC-2581/ODB++ or schematic BOM.
- Found in: KiCad partial; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: [AD-ASSY]; [CDN-PRESTO]

### BOM templates and presets
- Statement: BOM, placement and other outputs shall support saved user presets/templates (column sets, formats) so fabricator-specific layouts are configuration, not code.
- Detail: Altium BOM templates (.xlt) and OutJob reuse; KiCad BOM presets (schematic); Allegro report templates.
- Found in: KiCad partial; Altium yes; OrCAD X partial; Allegro X partial
- Priority: must
- Sources: [AD-ASSY]

### Supply-chain data in BOM
- Statement: The BOM could include live supplier data (price, availability, lifecycle) from configurable data sources.
- Detail: Altium ActiveBOM with supplier links; OrCAD X Live BOM with pricing, availability and lead times.
- Found in: KiCad no; Altium yes; OrCAD X yes; Allegro X partial
- Priority: could
- Sources: [CDN-PRESTO]

### Assembly variants
- Statement: The editor shall support named assembly variants defining per-component fitted/not-fitted state and alternate part data, with variant selection in every output.
- Detail: Altium Variant Manager, variant selection per OutJob output; KiCad 10 variant field in plot/pos/BOM/IPC-2581/3D jobs (m_variant); Allegro Manufacture » Variants (from Capture/HDL subgroups).
- Found in: KiCad yes; Altium yes; OrCAD X partial; Allegro X partial
- Priority: must
- Sources: common/jobs/job_export_pcb_plot.h (m_variant); common/jobs/job_export_pcb_pos.h; https://community.cadence.com/cadence_technology_forums/pcb-design/f/allegro-x-pcb-editor/54126/allegro-assembly-drawing-and-pick-n-place-exportation-for-variant-excluding-not-fitted-parts

### DNP handling in fabrication-layer plots
- Statement: Assembly and fabrication plots shall render DNP components as hidden, sketched or crossed out, user-selectable.
- Detail: KiCad m_hideDNPFPsOnFabLayers, m_sketchDNPFPsOnFabLayers, m_crossoutDNPFPsOnFabLayers; Altium Draftsman variant display (Not Fitted style: cross, hidden); Allegro Create Assembly Drawing for variant (moves unpopulated outlines to separate subclass).
- Found in: KiCad yes; Altium yes; OrCAD X unknown; Allegro X yes
- Priority: must
- Sources: pcbnew/pcb_plot_params.h; [AD-DRAFT]

### DNP handling in data outputs
- Statement: Placement files, BOM, IPC-2581, ODB++ and X3 outputs shall exclude or flag DNP components per the selected variant.
- Detail: KiCad m_excludeDNP in pos; Altium variant-aware outputs; Allegro exclusion from place_txt not confirmed.
- Found in: KiCad yes; Altium yes; OrCAD X unknown; Allegro X partial
- Priority: must
- Sources: common/jobs/job_export_pcb_pos.h (m_excludeDNP)

### Component placement report
- Statement: The editor shall generate a human-readable component report listing each component's footprint, position, rotation, side, pads and attributes.
- Detail: KiCad Footprint Report (.rpt) and Board Statistics; Altium Report » Component reports; Allegro Reports » Component report / Placed component report.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: pcbnew/tools/pcb_actions.cpp ("Footprint Report"); pcbnew/dialogs/dialog_board_statistics.cpp

### Board statistics report
- Statement: The editor shall report board statistics (size, area, component counts by type/side, pad and via counts, hole counts by size, copper/board area).
- Detail: KiCad Board Statistics dialog and `kicad-cli pcb export stats` (subtract holes options); Altium Board Information; Allegro Reports.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: common/jobs/job_export_pcb_stats.h; pcbnew/dialogs/dialog_board_statistics.cpp

### Test point report
- Statement: The editor shall produce a test point report listing test points per side with net, coordinates, pad size and access, in IPC-D-356 and CSV.
- Detail: Altium Fabrication Outputs » Test Point Report (IPC-D-356A, CSV, text; Fabrication vs Assembly testpoint usage); Allegro Testprep (Manufacture » Testprep) generates test point reports and fixture data; KiCad only via IPC-D-356.
- Found in: KiCad partial; Altium yes; OrCAD X unknown; Allegro X yes
- Priority: should
- Sources: [AD-ASSY]; pcbnew/exporters/export_d356.cpp

### Flying probe / ICT fixture data
- Statement: The editor could generate in-circuit test and flying-probe data (probe locations, nail/fixture drill files, probe size rules) from designated test points.
- Detail: Allegro Testprep: auto test point assignment, probe spacing rules, fixture and testprep reports; Altium testpoint manager plus ODB++/IPC-2581 test data.
- Found in: KiCad no; Altium partial; OrCAD X unknown; Allegro X yes
- Priority: could
- Sources: [CDN-MFGOPT]; [AD-ASSY]

### Stencil/paste data
- Statement: The editor shall export paste layers suitable for stencil manufacture with per-pad paste expansion/reduction honoured, and could support step-stencil zones.
- Detail: Paste Gerber in all tools; IPC-2581 STENCIL functional mode in Allegro.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: [KC-PLOT]; https://community.cadence.com/cadence_blogs_8/b/pcb/posts/ipc-2581-pcb

### Interactive assembly guide
- Statement: The editor could export an interactive (HTML) assembly guide highlighting each BOM line on the board.
- Detail: Altium Interactive BOM / HTML BOM; KiCad via third-party plugin only; Cadence via third-party only.
- Found in: KiCad no; Altium yes; OrCAD X no; Allegro X no
- Priority: could
- Sources: https://community.cadence.com/cadence_technology_forums/pcb-design/f/allegro-x-pcb-editor/63027/does-orcad-have-an-interactive-html-bom-feature-like-kicad/1402293

## Drawings and documentation

### Documentation drawing environment
- Statement: The editor shall provide a drawing/documentation editor that produces multi-sheet fabrication and assembly drawings linked live to the board database.
- Detail: Altium Draftsman (.PCBDwf: views, tables, annotations, update from PCB); Allegro Documentation Editor (linked PCB views, details, notes, drill charts, parts lists); OrCAD X Presto LiveDoc; KiCad uses documentation layers in the board itself with a drawing sheet.
- Found in: KiCad partial; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: [AD-DRAFT]; [CDN-MFGOPT]; [CDN-PRESTO]

### Drawing update on board change
- Statement: Drawings shall detect when the board has changed and update all linked views, tables and dimensions on request, preserving manual annotations.
- Detail: Altium Draftsman "Update Board" from PCB; Allegro Documentation Editor linked views; KiCad drawings are inherently live (same database).
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: [AD-DRAFT]

### Board fabrication view
- Statement: The drawing editor shall place a scaled board fabrication view showing outline, cutouts, holes and selected layers.
- Detail: Altium Fabrication View, Board Region View; Allegro Documentation Editor PCB views.
- Found in: KiCad partial; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: [AD-DRAFT]

### Assembly views per side
- Statement: The drawing editor shall place top and bottom assembly views showing component outlines and designators, with variant-aware display and mirrored bottom view.
- Detail: Altium Board Assembly View (variant, rotated/mirrored); Allegro assembly drawing (assembly subclasses); KiCad F/B.Fab layers plotted with mirror.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: [AD-DRAFT]; pcbnew/pcb_plot_params.h

### Section and detail views
- Statement: The drawing editor shall place board cross-section views and enlarged detail views of selected regions.
- Detail: Altium Section View and Detail View; Allegro Documentation Editor drawing details.
- Found in: KiCad no; Altium yes; OrCAD X unknown; Allegro X yes
- Priority: should
- Sources: [AD-DRAFT]; [CDN-MFGOPT]

### Realistic/3D views in drawings
- Statement: The drawing editor should place realistic 2D/3D (isometric) board renders on a sheet.
- Detail: Altium Board Realistic View and 3D isometric view in Draftsman; KiCad via separate render job.
- Found in: KiCad partial; Altium yes; OrCAD X unknown; Allegro X unknown
- Priority: should
- Sources: [AD-DRAFT]

### Linear dimensions
- Statement: The editor shall provide aligned, horizontal/vertical (orthogonal) and baseline linear dimensions associated to board geometry, with configurable units, precision, tolerances, prefix/suffix and arrow/text style.
- Detail: KiCad PCB_DIM_ALIGNED, PCB_DIM_ORTHOGONAL with board-wide dimension defaults (panel_setup_dimensions); Altium Linear/Baseline dimensions; Allegro Dimension Environment (linear, datum).
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: pcbnew/pcb_dimension.h; pcbnew/dialogs/panel_setup_dimensions.cpp; [AD-DRAFT]

### Angular dimensions
- Statement: The editor shall provide angular dimensions between two lines/edges.
- Detail: Altium Angular dimension (PCB and Draftsman); Allegro Dimension Environment angular; KiCad has no angular dimension.
- Found in: KiCad no; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: pcbnew/pcb_dimension.h; [AD-DRAFT]

### Radial/diameter and center marks
- Statement: The editor shall provide radius and diameter dimensions and center marks for arcs and circles.
- Detail: KiCad PCB_DIM_RADIAL and PCB_DIM_CENTER; Altium Radial/Diametral; Allegro radial/diameter.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: pcbnew/pcb_dimension.h

### Leader and callouts
- Statement: The editor shall provide leaders/callouts that point to objects and can reference note numbers or BOM item numbers.
- Detail: KiCad PCB_DIM_LEADER; Altium Draftsman callouts linked to BOM items or note list; Allegro leaders/balloons.
- Found in: KiCad partial; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: pcbnew/pcb_dimension.h; [AD-DRAFT]

### Ordinate dimensions
- Statement: The editor shall provide ordinate dimensions measured from a chosen datum along X and Y.
- Detail: Altium ordinate dimension in PCB and Draftsman (attach to outline vertices); Allegro datum dimensioning; KiCad none.
- Found in: KiCad no; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: https://altium.com/documentation/altium-designer/draftsman-ordinate-dimension

### Dual units and tolerances on dimensions
- Statement: Dimensions and tables shall support dual-unit display and symmetric/asymmetric tolerances.
- Detail: Altium dual units on dimensions, Layer Stack Legend, Drill Table and BOM; Allegro dimension environment tolerances; KiCad single unit with suffix.
- Found in: KiCad partial; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: [AD-DRAFT]

### Drawing sheet / title block templates
- Statement: The editor shall support user-defined drawing sheets (frame, zones, title block, logos) with fields resolved from project and board variables, and an editor for them.
- Detail: KiCad Drawing Sheet Editor (pagelayout_editor, .kicad_wks) with text variables; Altium Draftsman sheet templates (.DwsDot) and document templates (.DwfDot); Allegro format symbols/title blocks.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: pagelayout_editor/; [AD-DRAFT]

### Revision block
- Statement: Drawing sheets shall support a revision history block driven by project revision data.
- Detail: Altium Draftsman revision table/title block parameters; Allegro documentation revisions (Cadence update "PCB documentation revisions"); KiCad via text variables only.
- Found in: KiCad partial; Altium yes; OrCAD X unknown; Allegro X yes
- Priority: should
- Sources: https://www.eenewseurope.com/en/cadence-updates-allegro-with-pcb-documentation-revisions/

### Fabrication and assembly notes
- Statement: The drawing editor shall support numbered note lists, reusable note libraries/templates and flagged notes referenced from callouts.
- Detail: Altium Draftsman Note/Note List with note flags; Allegro Documentation Editor document notes; KiCad text boxes.
- Found in: KiCad partial; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: [AD-DRAFT]; [CDN-MFGOPT]

### Layer stack table
- Statement: The editor shall place an auto-updating stackup table (layer name, type, material, thickness, Dk/Df, copper weight, finish) on a drawing.
- Detail: KiCad "Add Stackup Table" (board graphic table); Altium Layer Stack Table and graphical Layer Stack Legend (incl. drill/backdrill pairs); Allegro cross-section chart.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: pcbnew/tools/pcb_control.cpp ("Place Board Stackup Table"); pcbnew/board_stackup_manager/board_stackup_reporter.cpp; [AD-DRAFT]

### Placeable BOM table
- Statement: The drawing editor shall place a parts list/BOM table driven by board data and variant, with item numbers usable by callouts.
- Detail: Altium Draftsman BOM table; Allegro Documentation Editor parts list.
- Found in: KiCad no; Altium yes; OrCAD X unknown; Allegro X yes
- Priority: should
- Sources: [AD-DRAFT]; [CDN-MFGOPT]

### Generic and impedance tables
- Statement: The editor shall support user tables with free content and auto-generated tables such as transmission line/impedance tables.
- Detail: KiCad PCB tables (pcb_table.cpp, Draw Tables); Altium Draftsman generic table and Transmission Line Table.
- Found in: KiCad yes; Altium yes; OrCAD X unknown; Allegro X partial
- Priority: should
- Sources: pcbnew/pcb_table.h; [AD-DRAFT]

### Text boxes, graphics and imported DXF
- Statement: Drawings shall support text boxes, lines, shapes, images and imported DXF graphics.
- Detail: KiCad text boxes, image import, DXF import; Altium Draftsman DXF import and graphics.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: pcbnew/pcb_textbox.h; [AD-DRAFT]

### Barcodes and QR codes
- Statement: The editor could place barcodes/QR codes (static or from variables such as serial/revision) on board or drawings.
- Detail: KiCad 10 Add Barcode (pcb_barcode.cpp); Altium via fonts/scripts.
- Found in: KiCad yes; Altium partial; OrCAD X unknown; Allegro X unknown
- Priority: could
- Sources: pcbnew/pcb_barcode.h

### Drawing output
- Statement: Drawings shall export to multi-page PDF and to DXF, and print at scale.
- Detail: Altium Draftsman File » Export to PDF (DXF export not supported per Altium FAQ); Allegro Documentation Editor PDF/DXF; KiCad plot to PDF/DXF.
- Found in: KiCad yes; Altium partial; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: [AD-DRAFT]

### Drawing standards configuration
- Statement: The drawing editor shall be configurable for projection method, default text/arrow styles and dimension style per company standard.
- Detail: Altium Draftsman document options and templates; Allegro dimension environment parameters; KiCad dimension defaults in board setup.
- Found in: KiCad partial; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: pcbnew/dialogs/panel_setup_dimensions.cpp

## Panelization

### Board array / panel definition
- Statement: The editor shall build a manufacturing panel from one or more boards placed as linked step-and-repeat instances with defined spacing, rotation and mirroring.
- Detail: Altium Embedded Board Array (linked to source PCB, rows/columns/spacing, multiple different boards); Allegro Panel Editor (Manufacturing Option, driven by IPC-2581 data); KiCad has no native panelization (external tools).
- Found in: KiCad no; Altium yes; OrCAD X unknown; Allegro X yes
- Priority: should
- Sources: [AD-PANEL]; [CDN-MFGOPT]

### Linked panel updates
- Statement: Panel instances shall reference the source board so source changes propagate to the panel.
- Detail: Altium Embedded Board Array refreshes from source on reopen.
- Found in: KiCad no; Altium yes; OrCAD X unknown; Allegro X partial
- Priority: should
- Sources: [AD-PANEL]

### Rails and frame
- Statement: The panel tool shall add configurable rails/frames on chosen sides with defined width.
- Detail: Altium manual panel outline; Allegro Panel Editor panel definition.
- Found in: KiCad no; Altium partial; OrCAD X unknown; Allegro X yes
- Priority: should
- Sources: [AD-PANEL]; [CDN-MFGOPT]

### Breakaway tabs and mouse bites
- Statement: The panel tool shall generate breakaway tabs with perforation (mouse-bite) holes with configurable tab width, hole size and pitch.
- Detail: Altium mouse bites as rows of unplated pads placed manually; Allegro Panel Editor.
- Found in: KiCad no; Altium partial; OrCAD X unknown; Allegro X yes
- Priority: should
- Sources: https://resources.altium.com/p/mouse-bites-and-v-scores-how-depanelize-pcbs

### V-score lines
- Statement: The panel tool shall define edge-to-edge V-score lines with depth/angle annotation and output them on a dedicated layer.
- Detail: Altium V-score lines on mechanical layers; Allegro Panel Editor.
- Found in: KiCad no; Altium partial; OrCAD X unknown; Allegro X yes
- Priority: should
- Sources: https://resources.altium.com/p/mouse-bites-and-v-scores-how-depanelize-pcbs

### Router path / milling
- Statement: The panel tool shall generate the routing channel and mill path between boards with a configurable tool diameter.
- Detail: Allegro NC route for panels; Altium manual.
- Found in: KiCad no; Altium partial; OrCAD X unknown; Allegro X yes
- Priority: could
- Sources: [CDN-MFGOPT]

### Panel fiducials and tooling holes
- Statement: The panel tool shall place global fiducials and tooling holes on rails at configurable positions.
- Detail: Allegro Panel Editor; Altium manual placement on panel.
- Found in: KiCad no; Altium partial; OrCAD X unknown; Allegro X yes
- Priority: should
- Sources: [CDN-MFGOPT]

### Panel text and coupons
- Statement: The panel tool could add panel labels, date/serial fields and impedance test coupons.
- Detail: Allegro Panel Editor documentation; Altium manual coupons.
- Found in: KiCad no; Altium partial; OrCAD X unknown; Allegro X partial
- Priority: could
- Sources: [CDN-MFGOPT]

### Panel DRC
- Statement: The editor shall check panel spacing, tab and score clearances to components and copper.
- Detail: Altium runs DRC on the panel document; Allegro DFM checks.
- Found in: KiCad no; Altium partial; OrCAD X unknown; Allegro X partial
- Priority: should
- Sources: [AD-PANEL]

### Panel outputs
- Statement: All fabrication and assembly outputs (Gerber, drill, ODB++, IPC-2581, placement with per-instance designators) shall be generatable for the panel.
- Detail: Altium panel PCB generates its own outputs; Allegro Panel Editor panel data.
- Found in: KiCad no; Altium yes; OrCAD X unknown; Allegro X yes
- Priority: should
- Sources: [AD-PANEL]

### Panel drawing
- Statement: The drawing editor shall produce a panel fabrication drawing with array dimensions, rails, tabs and score annotation.
- Detail: Altium Draftsman panel fabrication drawing; Allegro Panel Editor documentation.
- Found in: KiCad no; Altium yes; OrCAD X unknown; Allegro X yes
- Priority: should
- Sources: https://resources.altium.com/p/how-create-pcb-panel-fabrication-drawing-draftsman

## Output management and automation

### Output job definitions
- Statement: The editor shall let users define saved output jobs, a named ordered list of output generators each with its own settings, stored in a project file that can be reused across projects.
- Detail: Altium OutJob (.OutJob) with output categories; KiCad jobsets (.kicad_jobset); OrCAD X Presto batch manufacturing generator / Export to Manufacturing; Allegro Export to Manufacturing.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: common/jobs/jobset.h; [AD-OUTJOB]; [CDN-PRESTO]

### Output destinations and containers
- Statement: Output jobs shall direct results into configurable containers: folders with templated paths, archives (zip), and combined PDFs.
- Detail: Altium Output Containers (PDF, Folder Structure, Video; output path templates); KiCad jobset outputs (folder, archive ZIP); OrCAD Export to Manufacturing archive.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: common/jobs/jobs_output_archive.h; common/jobs/jobs_output_folder.h; [AD-OUTJOB]

### Per-output variant and parameter selection
- Statement: Each output in a job shall select the variant, data source and parameters it uses independently.
- Detail: Altium variant per OutJob/output; KiCad per-job m_variant.
- Found in: KiCad yes; Altium yes; OrCAD X unknown; Allegro X unknown
- Priority: must
- Sources: common/jobs/job_export_pcb_plot.h

### Path and name variables
- Statement: Output paths and file names shall support variables (project name, revision, variant, date, layer, board title).
- Detail: KiCad text variables in output paths; Altium output path templates with parameters.
- Found in: KiCad yes; Altium yes; OrCAD X unknown; Allegro X partial
- Priority: must
- Sources: [AD-OUTJOB]; common/jobs/job.h

### Batch generation
- Statement: The editor shall generate all outputs of a job in one action and report per-output success or failure.
- Detail: Altium Generate content per container; KiCad Jobsets "Generate All Outputs" with status; OrCAD Presto batch.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: common/jobs/jobset.h; [AD-OUTJOB]

### Command-line generation
- Statement: The editor shall provide a headless command-line interface to run individual exports and whole output jobs, suitable for CI.
- Detail: `kicad-cli pcb export gerbers|drill|pos|odb|ipc2581|ipcd356|gencad|dxf|svg|pdf|3d|stats`, `kicad-cli pcb render`, `kicad-cli jobset run`; Allegro batch via scripts/Skill and command-line utilities; Altium generation is GUI or Altium 365/Enterprise server based.
- Found in: KiCad yes; Altium partial; OrCAD X partial; Allegro X partial
- Priority: must
- Sources: kicad/cli/; kicad/cli/command_jobset_run.cpp

### Validation steps in output jobs
- Statement: Output jobs shall include validation steps (DRC, design-to-netlist consistency, outputs up to date) whose failure can stop generation.
- Detail: Altium Validation Outputs (Design Rules Check, Electrical Rules Check, Differences Report, Footprint Comparison) with HTML reports; KiCad DRC job in jobset with "fail on error"; Allegro DFM checker.
- Found in: KiCad yes; Altium yes; OrCAD X unknown; Allegro X partial
- Priority: must
- Sources: common/jobs/job_pcb_drc.h; [AD-OUTJOB]

### Custom steps
- Statement: Output jobs shall support custom steps: copying files and running external commands/scripts with project variables.
- Detail: KiCad special jobs "Copy files" and "Execute command"; Altium scripts in OutJob (limited).
- Found in: KiCad yes; Altium partial; OrCAD X unknown; Allegro X partial
- Priority: should
- Sources: common/jobs/job_special_copyfiles.h; common/jobs/job_special_execute.h

### Use board plot settings or override
- Statement: Jobs shall be able to use settings stored with the board or override them per job.
- Detail: KiCad m_useBoardPlotParams.
- Found in: KiCad yes; Altium yes; OrCAD X unknown; Allegro X yes
- Priority: should
- Sources: common/jobs/job_export_pcb_gerbers.h

### Built-in Gerber/drill viewer
- Statement: The editor shall include a viewer for Gerber (X1/X2/X3), Excellon and job files with per-layer toggles, measurements and display modes.
- Detail: KiCad GerbView (open files, zip, job file; sketch/XOR/opacity modes; DCode list; flip); Altium CAMtastic; Allegro/OrCAD load artwork via File » Import » Artwork.
- Found in: KiCad yes; Altium yes; OrCAD X partial; Allegro X partial
- Priority: must
- Sources: gerbview/; gerbview/tools/gerbview_actions.cpp

### Attribute-aware viewer queries
- Statement: The viewer shall show and highlight X2/X3 attributes (net, component, pin, aperture function, D-code).
- Detail: KiCad GerbView Highlight Net/Component/Attribute/DCode.
- Found in: KiCad yes; Altium partial; OrCAD X unknown; Allegro X unknown
- Priority: should
- Sources: gerbview/tools/gerbview_actions.cpp

### Output-vs-design comparison
- Statement: The editor should compare generated fabrication data against the board database (and against a previous release) and report differences.
- Detail: Altium CAMtastic netlist compare and Altium 365 Gerber compare; Allegro artwork compare/IPC-2581 compare (unverified).
- Found in: KiCad no; Altium yes; OrCAD X unknown; Allegro X unknown
- Priority: should
- Sources: [AD-OUTJOB]

### Output preview
- Statement: The editor shall preview each output before writing it.
- Detail: Altium preview in output job/PDF; KiCad no preview in plot dialog (GerbView after); Allegro artwork preview.
- Found in: KiCad partial; Altium yes; OrCAD X partial; Allegro X partial
- Priority: should
- Sources: [AD-OUTJOB]

### Stale output detection
- Statement: The editor shall track whether generated outputs are older than the design and flag stale outputs.
- Detail: Altium Project Releaser and output status; KiCad none.
- Found in: KiCad no; Altium yes; OrCAD X unknown; Allegro X unknown
- Priority: should
- Sources: [AD-REL]

### Output configuration storage and sharing
- Statement: Output job definitions shall be human-readable text, versionable and importable between projects.
- Detail: KiCad .kicad_jobset JSON; Altium .OutJob text.
- Found in: KiCad yes; Altium yes; OrCAD X unknown; Allegro X partial
- Priority: should
- Sources: common/jobs/jobset.cpp

## Release and archiving

### Release process
- Statement: The editor shall provide a release process that validates the design, generates all configured outputs in a clean state and freezes them as a numbered release.
- Detail: Altium Project Releaser (staged: prepare, validate, review, release; to workspace with revision); Allegro X Pulse/EDM release flows; KiCad none beyond jobsets.
- Found in: KiCad no; Altium yes; OrCAD X partial; Allegro X partial
- Priority: should
- Sources: [AD-REL]; https://resources.altium.com/p/project-releaser

### Clean working copy check
- Statement: Release shall refuse or warn when the design has unsaved or uncommitted changes.
- Detail: Altium Project Releaser checks VCS state.
- Found in: KiCad no; Altium yes; OrCAD X unknown; Allegro X unknown
- Priority: should
- Sources: [AD-REL]

### Revision management
- Statement: The editor shall track project revision and propagate it to title blocks, file names, fabrication attributes and output metadata.
- Detail: Altium revision schemes/lifecycles; KiCad revision field in title block used in Gerber .ProjectId; Allegro documentation revisions.
- Found in: KiCad partial; Altium yes; OrCAD X partial; Allegro X yes
- Priority: must
- Sources: common/plotters/GERBER_plotter.cpp; [AD-REL]

### Project archive
- Statement: The editor shall archive the project with all dependencies (footprints, 3D models, drawing sheets, settings) into one file.
- Detail: KiCad File » Archive Project; Altium Project Packager; Allegro/OrCAD archive design.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: https://docs.kicad.org; https://www.altium.com/documentation/altium-designer

### Manufacturing package bundling
- Statement: The editor shall bundle the manufacturing deliverables (fab, assembly, drawings, readme/manifest with checksums) into a single package.
- Detail: OrCAD X Export to Manufacturing zips outputs; Altium release package; KiCad jobset archive output; Gerber X2 .MD5 per file.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: common/jobs/jobs_output_archive.h; https://www.ema-eda.com/how-to-page/how-to-export-a-manufacturing-package-in-orcad/

### Release comparison
- Statement: The editor could compare two releases (design and outputs) and generate a change report.
- Detail: Altium 365 compare; Allegro design compare.
- Found in: KiCad no; Altium yes; OrCAD X unknown; Allegro X partial
- Priority: could
- Sources: [AD-REL]

### Design data viewer for reviewers
- Statement: The editor could provide a free read-only viewer for released outputs and documentation.
- Detail: Cadence Manufacturing Documentation Viewer and Allegro Free Viewer; Altium Viewer / Altium 365 web viewer; KiCad itself is free.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: could
- Sources: [CDN-MFGOPT]

## Manufacturing interfaces

### Stackup report export
- Statement: The editor shall export a stackup report (layers, materials, thicknesses, Dk/Df, copper weights, finish, impedance requirements) in text/CSV and in intelligent formats.
- Detail: KiCad board_stackup_reporter and stackup in Gerber job file/IPC-2581; Altium Layer Stack Manager report and export; Allegro cross-section export.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: pcbnew/board_stackup_manager/board_stackup_reporter.cpp

### Impedance table
- Statement: The editor shall report controlled-impedance requirements per layer (target, geometry, reference planes, tolerance) for fabricator use.
- Detail: Altium Impedance Profiles and Transmission Line Table in Draftsman; Allegro cross-section with impedance; KiCad has no impedance table output.
- Found in: KiCad no; Altium yes; OrCAD X partial; Allegro X yes
- Priority: should
- Sources: [AD-DRAFT]

### Fabrication parameters
- Statement: The board shall carry fabrication parameters (finish, mask colour, legend colour, edge plating, castellation, press-fit, edge connector bevel) that flow into job files, IPC-2581/ODB++ and drawings.
- Detail: KiCad Board Setup Board Finish panel (copper finish, edge plating, castellated pads, edge connector); data in .gbrjob.
- Found in: KiCad yes; Altium partial; OrCAD X partial; Allegro X partial
- Priority: must
- Sources: pcbnew/board_stackup_manager/panel_board_finish.cpp; pcbnew/exporters/gerber_jobfile_writer.cpp

### Fab notes from templates
- Statement: The editor shall generate fabrication notes from a configurable template populated from board data (material, thickness, finish, class).
- Detail: Allegro Documentation Editor note templates; Altium Draftsman note templates; KiCad via text variables.
- Found in: KiCad partial; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: [CDN-MFGOPT]; [AD-DRAFT]

### Fabricator presets
- Statement: Output settings (formats, extensions, column layouts, required file sets) shall be storable as user-defined manufacturer presets with no built-in dependency on any specific manufacturer.
- Detail: Altium OutJob templates; KiCad jobsets and plot presets; Cadence film templates.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: common/jobs/jobset.h; [AD-OUTJOB]

### DFM rules import
- Statement: The editor shall import manufacturer capability rule sets (min track, space, drill, annular ring) as design rules.
- Detail: KiCad imports rules via board setup import; Allegro DFM Checker rule sets; Altium design rule import.
- Found in: KiCad partial; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: [CDN-MFGOPT]

### DFM check and report exchange
- Statement: The editor could run a DFM check on output data and import/export DFM findings as navigable markers.
- Detail: Allegro DFM Checker (IPC-2581 based); Altium DRC report import; KiCad none.
- Found in: KiCad no; Altium partial; OrCAD X partial; Allegro X yes
- Priority: could
- Sources: [CDN-MFGOPT]

### Mechanical exchange data (handoff)
- Statement: The editor shall export 3D mechanical models (STEP and others) for enclosure and fixture design as part of manufacturing outputs.
- Detail: KiCad Export STEP/GLB/BREP/XAO/PLY/STL and IDFv3; Altium STEP export; Allegro STEP/IDX export. (Covered in detail by the 3D/MCAD area.)
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: common/jobs/job_export_pcb_3d.h; pcbnew/exporters/export_idf.cpp
