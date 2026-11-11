Outputs, documentation and release
==================================

Survey basis: KiCad 10 source at /home/tom/dev/ticad/third_party/kicad (paths below are relative to that root); Altium Designer, OrCAD X (Presto) and Allegro X public documentation, Cadence blogs/forums and training material. Where public material could not confirm a capability, the tool is marked "unknown". Cadence's public documentation is thin; several Allegro/OrCAD entries rely on Cadence datasheets, blogs and forum answers, which are weaker evidence than the Altium documentation or the KiCad source.

Common source abbreviations used below:

- [KC-PLOT] pcbnew/pcb_plot_params.h, pcbnew/dialogs/dialog_plot.cpp, common/plotters/
- [KC-JOBS] common/jobs/ (job_export_pcb\_\*.h, jobset.h, jobs_output_archive.h, jobs_output_folder.h, job_special_copyfiles.h, job_special_execute.h)
- [KC-CLI] kicad/cli/command_pcb_export\_\*.cpp, kicad/cli/command_jobset_run.cpp
- [AD-OUTJOB] https://altium.com/documentation/altium-designer/preparing-manufacturing-data-with-output-jobs
- [AD-DRAFT] https://www.altium.com/documentation/altium-designer/draftsman ; https://www.altium.com/documentation/altium-designer/quicknav/draftsman-design-objects
- [AD-ASSY] https://www.altium.com/documentation/altium-designer/preparing-for-manufacture/output-jobs/assembly-data
- [AD-REL] https://www.altium.com/documentation/altium-designer/tutorial/output-documentation-project-release
- [AD-PANEL] https://www.altium.com/documentation/altium-designer/board-panelization
- [CDN-MFGOPT] https://www.ema-eda.com/wp-content/uploads/2024/04/allegro-pcb-designer-manufacturing-option.pdf (Allegro PCB Designer Manufacturing Option datasheet: DFM Checker, Documentation Editor, Panel Editor)
- [CDN-PRESTO] https://resources.pcb.cadence.com/home/unlocking-new-features-in-orcad-x-presto-a-pcb-layout-recap-faq ; https://www.ema-eda.com/how-to-page/how-to-export-a-manufacturing-package-in-orcad/
- [CDN-MFGFILES] https://resources.pcb.cadence.com/blog/2025-pcb-manufacturing-files

.. needtable::
   :filter: area == 'OUT'
   :columns: id, title, priority, kicad, altium, orcad, allegro
   :style: table
   :sort: id

Gerber fabrication data
-----------------------

.. req:: Gerber RS-274X layer output
   :id: REQ_OUT_001
   :status: proposed
   :priority: must
   :area: OUT
   :subarea: Gerber fabrication data
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   The editor shall export every fabrication layer (copper, solder mask, paste, legend, board outline, mechanical/documentation layers) as an extended Gerber (RS-274X) file with embedded apertures.

   KiCad Plot dialog (format Gerber) and 'kicad-cli pcb export gerbers'; Altium Gerber Setup (Fabrication Outputs » Gerber Files); Allegro/OrCAD Artwork Control Form (Manufacture » Artwork) driven by film records; OrCAD X Presto batch manufacturing generator.

   Sources:

   - [KC-PLOT]
   - common/plotters/GERBER_plotter.cpp
   - [KC-CLI] command_pcb_export_gerbers.cpp
   - [AD-OUTJOB]
   - [CDN-PRESTO]
   - https://community.cadence.com/cadence_technology_forums/pcb-design/f/allegro-x-pcb-editor/50816/understanding-pcb-artwork-data

.. req:: Gerber X2 file and object attributes
   :id: REQ_OUT_002
   :status: proposed
   :priority: must
   :area: OUT
   :subarea: Gerber fabrication data
   :kicad: yes
   :altium: yes
   :orcad: unknown
   :allegro: unknown
   :ticad: unassessed

   The editor shall optionally write Gerber X2 attributes: file attributes (.FileFunction, .FilePolarity, .Part, .SameCoordinates, .GenerationSoftware, .CreationDate, .ProjectId, .MD5) and aperture attributes (.AperFunction such as ViaPad, SMDPad, ComponentPad, Conductor, Profile).

   KiCad "Use extended X2 format" plot option writes %TF/%TA attributes; Altium "Gerber X2" output generator writes X2 with stack and pad/via functions. Allegro artwork attribute support not confirmed publicly.

   Sources:

   - common/plotters/GERBER_plotter.cpp
   - common/jobs/job_export_pcb_gerbers.h (m_useX2Format)
   - https://techdocs.altium.com/display/ADOH1/Gerber+X2+Support

.. req:: Gerber X2 netlist attributes
   :id: REQ_OUT_003
   :status: proposed
   :priority: should
   :area: OUT
   :subarea: Gerber fabrication data
   :kicad: yes
   :altium: yes
   :orcad: unknown
   :allegro: unknown
   :ticad: unassessed

   The editor shall optionally write object attributes (.N net, .P pin, .C component) into copper Gerber layers so a CAM system can reconstruct the netlist.

   KiCad "Include netlist attributes" (m_includeNetlistAttributes); KiCad GerbView can highlight by net/component/attribute from these. Altium X2 includes net info.

   Sources:

   - [KC-PLOT]
   - gerbview/X2_gerber_attributes.cpp
   - https://techdocs.altium.com/display/ADOH1/Gerber+X2+Support

.. req:: Gerber X3 component (assembly) layers
   :id: REQ_OUT_004
   :status: proposed
   :priority: should
   :area: OUT
   :subarea: Gerber fabrication data
   :kicad: yes
   :altium: unknown
   :orcad: unknown
   :allegro: unknown
   :ticad: unassessed

   The editor shall export per-side Gerber X3 component files carrying component reference, location, rotation, footprint, value, manufacturer part data and pin positions.

   KiCad position file in "Gerber" format writes X3 placement files with .CRot, .CMfr, .CMPN, .CFtp and ComponentPin flashes (gerber_placefile_writer.cpp).

   Sources:

   - pcbnew/exporters/gerber_placefile_writer.cpp
   - common/jobs/job_export_pcb_pos.h (FORMAT::GERBER)

.. req:: Gerber job file
   :id: REQ_OUT_005
   :status: proposed
   :priority: should
   :area: OUT
   :subarea: Gerber fabrication data
   :kicad: yes
   :altium: unknown
   :orcad: unknown
   :allegro: unknown
   :ticad: unassessed

   The editor shall write a Gerber job file (.gbrjob, JSON) listing every generated file with its function and polarity plus board-level data (size, layer count, finish, stackup, design rules summary).

   KiCad "Generate Gerber job file" (gerber_jobfile_writer.cpp), readable by KiCad GerbView "Open Gerber Job File".

   Sources:

   - pcbnew/exporters/gerber_jobfile_writer.cpp
   - gerbview/job_file_reader.cpp

.. req:: Gerber coordinate format and units
   :id: REQ_OUT_006
   :status: proposed
   :priority: must
   :area: OUT
   :subarea: Gerber fabrication data
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   The editor shall let the user select Gerber units (mm/inch) and coordinate precision (integer and decimal digits), defaulting to a precision of at least 4.6 mm.

   KiCad Gerber precision 4.5/4.6 mm; Altium Gerber Setup units and format (2:3 to 2:5 inch, 4:2 to 4:4 mm); Allegro Artwork Control Form » General Parameters » Format integer/decimal places.

   Sources:

   - common/jobs/job_export_pcb_gerbers.h (m_precision)
   - https://community.cadence.com/cadence_technology_forums/pcb-design/f/allegro-x-pcb-editor/51975/gerber-parameters---decimal-places-not-up-to-ucamco-standard

.. req:: Aperture macro and region control
   :id: REQ_OUT_007
   :status: proposed
   :priority: should
   :area: OUT
   :subarea: Gerber fabrication data
   :kicad: yes
   :altium: partial
   :orcad: partial
   :allegro: partial
   :ticad: unassessed

   The editor shall emit pads and pours as regions or aperture macros and shall offer an option to disable aperture macros for downstream tools that mishandle them.

   KiCad "Disable aperture macros"; Allegro artwork options for unfilled/fill and suppress shape fill; Altium "Optimize change location commands"/"Generate DRC rules export" options.

   Sources:

   - common/jobs/job_export_pcb_plot.h (m_disableApertureMacros)

.. req:: Per-file layer composition
   :id: REQ_OUT_008
   :status: proposed
   :priority: must
   :area: OUT
   :subarea: Gerber fabrication data
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   The editor shall let each output file combine an arbitrary set of layers (e.g. board outline added to every Gerber, a layer plotted on all layers).

   KiCad "Plot on all layers" sequence and per-layer selection; Allegro film records compose class/subclass lists per film; Altium Gerber Setup "Plot layers" plus mechanical layer "Add to all plots".

   Sources:

   - [KC-PLOT] (m_plotOnAllLayersSequence)
   - [CDN-PRESTO]

.. req:: File naming conventions
   :id: REQ_OUT_009
   :status: proposed
   :priority: should
   :area: OUT
   :subarea: Gerber fabrication data
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   The editor shall name output files from a configurable template, including selectable conventions for layer file extensions.

   KiCad "Use Protel filename extensions" (.GTL, .GBL...) or .gbr; Altium uses Protel extensions; Allegro names files by film name.

   Sources:

   - [KC-PLOT] (m_useGerberProtelExtensions)

.. req:: Mask/paste and legend processing at plot time
   :id: REQ_OUT_010
   :status: proposed
   :priority: must
   :area: OUT
   :subarea: Gerber fabrication data
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   The editor shall offer plot-time options to subtract solder-mask openings from legend, to plot or omit vias/NPTH pads on given layers, and to control via tenting on mask layers.

   KiCad "Subtract soldermask from silkscreen", "Skip NPTH pads", via tenting from board setup; Altium Gerber Setup options and mask expansion rules; Allegro film options (suppress unconnected pads, via exclusion).

   Sources:

   - [KC-PLOT] (m_subtractMaskFromSilk
   - m_skipNPTH_Pads)

.. req:: Zone refill check before output
   :id: REQ_OUT_011
   :status: proposed
   :priority: must
   :area: OUT
   :subarea: Gerber fabrication data
   :kicad: yes
   :altium: yes
   :orcad: partial
   :allegro: partial
   :ticad: unassessed

   The editor shall verify that copper pours are up to date before generating fabrication outputs and refill them or warn if they are not.

   KiCad m_checkZonesBeforePlot; Allegro shape "out of date" checks; Altium "Repour polygons" prompts.

   Sources:

   - common/jobs/job_export_pcb_plot.h (m_checkZonesBeforePlot)

.. req:: Negative plane output
   :id: REQ_OUT_012
   :status: proposed
   :priority: should
   :area: OUT
   :subarea: Gerber fabrication data
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   The editor shall plot planes and other layers in negative polarity when requested.

   KiCad "Negative plot"; Allegro film "Plot mode: Negative"; Altium split/internal planes plotted negative.

   Sources:

   - [KC-PLOT] (m_negative)

Drill and NC route data
-----------------------

.. req:: Excellon drill files
   :id: REQ_OUT_013
   :status: proposed
   :priority: must
   :area: OUT
   :subarea: Drill and NC route data
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   The editor shall export plated and non-plated holes as Excellon NC drill files with selectable units, zero suppression (leading, trailing, keep, decimal) and coordinate format.

   KiCad Generate Drill Files dialog; Altium NC Drill Setup; Allegro/OrCAD NC Parameters + NC Drill (Manufacture » NC).

   Sources:

   - pcbnew/exporters/gendrill_excellon_writer.cpp
   - common/jobs/job_export_pcb_drill.h
   - [CDN-PRESTO]

.. req:: Gerber X2 drill files
   :id: REQ_OUT_014
   :status: proposed
   :priority: should
   :area: OUT
   :subarea: Drill and NC route data
   :kicad: yes
   :altium: unknown
   :orcad: unknown
   :allegro: unknown
   :ticad: unassessed

   The editor shall optionally export drill and route data as Gerber X2 files with drill attributes (plated, non-plated, via, component, backdrill).

   KiCad drill format GERBER (gendrill_gerber_writer.cpp).

   Sources:

   - pcbnew/exporters/gendrill_gerber_writer.cpp

.. req:: PTH/NPTH and layer-pair split
   :id: REQ_OUT_015
   :status: proposed
   :priority: must
   :area: OUT
   :subarea: Drill and NC route data
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   The editor shall write separate drill files per plated/non-plated class and per drill span (through, blind, buried, microvia layer pair, backdrill), with an option to merge PTH and NPTH.

   KiCad "PTH and NPTH in single file" option, separate files per layer pair; Altium per drill pair; Allegro NC drill by layer (separate files for blind/buried) and backdrill files.

   Sources:

   - common/jobs/job_export_pcb_drill.h (m_excellonCombinePTHNPTH)

.. req:: Slots and routed holes
   :id: REQ_OUT_016
   :status: proposed
   :priority: must
   :area: OUT
   :subarea: Drill and NC route data
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   The editor shall output oval holes and slots either as routed (G00/G01) paths or as G85 drilled slots, selectable by the user.

   KiCad "Oval holes drill mode: use route command / alternate"; Allegro NC Route output for slots and board routing; Altium slot hole output in NC Drill.

   Sources:

   - common/jobs/job_export_pcb_drill.h (m_excellonOvalDrillRoute)

.. req:: NC route / profile output
   :id: REQ_OUT_017
   :status: proposed
   :priority: could
   :area: OUT
   :subarea: Drill and NC route data
   :kicad: no
   :altium: partial
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   The editor shall export the board profile and internal cutouts as an NC route file.

   Allegro Manufacture » NC » NC Route; Altium NC drill can include board outline routing (limited); KiCad has no NC route for outline (Edge.Cuts Gerber instead).

   Sources:

   - [CDN-PRESTO]

.. req:: Drill origin
   :id: REQ_OUT_018
   :status: proposed
   :priority: must
   :area: OUT
   :subarea: Drill and NC route data
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   The editor shall output drill and placement coordinates relative to either the absolute origin or a user-placed drill/place origin.

   KiCad Drill/Place File Origin tool; Altium relative origin; Allegro design origin or NC parameters offset.

   Sources:

   - common/jobs/job_export_pcb_drill.h (DRILL_ORIGIN)
   - pcbnew/tools/pcb_actions.cpp ("Drill/Place File Origin")

.. req:: Drill map
   :id: REQ_OUT_019
   :status: proposed
   :priority: must
   :area: OUT
   :subarea: Drill and NC route data
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   The editor shall generate a drill map showing each hole with a symbol per tool size, in at least PDF, Gerber, DXF and SVG.

   KiCad drill map formats PostScript, Gerber X2, DXF, SVG, PDF; Altium Drill Drawing layer and Draftsman Drill Drawing View; Allegro drill symbols via Drill Legend.

   Sources:

   - common/jobs/job_export_pcb_drill.h (MAP_FORMAT)

.. req:: Drill table / legend
   :id: REQ_OUT_020
   :status: proposed
   :priority: must
   :area: OUT
   :subarea: Drill and NC route data
   :kicad: partial
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   The editor shall generate a drill table listing per tool: symbol, finished size, tolerance, plating, quantity and span, placeable on a drawing and updating automatically.

   Allegro/OrCAD Manufacture » NC » Drill Legend (with tolerances, plated/non-plated); Altium Draftsman Drill Table (live, per layer pair, dual units); KiCad writes a drill report text file and a legend on the drill map but has no placeable live drill table.

   Sources:

   - common/jobs/job_export_pcb_drill.h (m_generateReport)
   - [AD-DRAFT]
   - https://ema-eda.com/courses/orcad-pcb-23-1-walk-through/lessons/lesson-10-manufacturing-export-2

.. req:: Drill tolerance and finished vs drilled size
   :id: REQ_OUT_021
   :status: proposed
   :priority: should
   :area: OUT
   :subarea: Drill and NC route data
   :kicad: no
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   The editor shall store per-hole tolerances and report finished hole size distinctly from tool size.

   Allegro padstack drill tolerance +/- feeds drill legend; Altium hole tolerance on pads shown in Drill Table; KiCad has no hole tolerance field.

   Sources:

   - [AD-DRAFT]
   - [CDN-MFGFILES]

.. req:: Backdrill and press-fit outputs
   :id: REQ_OUT_022
   :status: proposed
   :priority: should
   :area: OUT
   :subarea: Drill and NC route data
   :kicad: partial
   :altium: yes
   :orcad: unknown
   :allegro: yes
   :ticad: unassessed

   The editor shall export backdrill data (depth or stop layer per hole) in drill files and drill tables.

   Allegro backdrill setup and backdrill NC output; Altium back-drill pairs in Layer Stack Legend and drill files; KiCad 10 supports backdrill in pad/via definitions (verify output).

   Sources:

   - [AD-DRAFT]
   - [CDN-MFGOPT]

Intelligent data formats and netlists
-------------------------------------

.. req:: ODB++ export
   :id: REQ_OUT_023
   :status: proposed
   :priority: must
   :area: OUT
   :subarea: Intelligent data formats and netlists
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   The editor shall export a complete ODB++ job (layers, drills, components, nets, stackup, attributes) as a directory or compressed archive.

   KiCad File » Fabrication Outputs » ODB++ (units, precision, compression zip/tgz/none); Altium ODB++ Files output; Allegro/OrCAD via ODB++ Inside, Presto batch generator.

   Sources:

   - common/jobs/job_export_pcb_odb.h
   - pcbnew/dialogs/dialog_export_odbpp.cpp
   - [CDN-PRESTO]

.. req:: IPC-2581 export with revision selection
   :id: REQ_OUT_024
   :status: proposed
   :priority: must
   :area: OUT
   :subarea: Intelligent data formats and netlists
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   The editor shall export IPC-2581 and let the user choose the revision (at least B and C), units and precision.

   KiCad dialog_export_2581 offers rev B/C; Altium File » Fabrication Outputs » IPC-2581 (revision, units, precision); Allegro File » Export » IPC2581 (version 1/A/B/C, functional mode/level, film domain selection).

   Sources:

   - pcbnew/dialogs/dialog_export_2581.h
   - https://www.altium.com/documentation/altium-designer/ipc-2581-support
   - https://community.cadence.com/cadence_blogs_8/b/pcb/posts/ipc-2581-pcb

.. req:: IPC-2581 BOM and stackup content
   :id: REQ_OUT_025
   :status: proposed
   :priority: must
   :area: OUT
   :subarea: Intelligent data formats and netlists
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   The IPC-2581 export shall include a BOM section with configurable property-to-field mapping (internal ID, manufacturer, MPN, distributor, distributor PN) and the full stackup with materials and impedance data.

   KiCad m_colInternalId/m_colMfg/m_colMfgPn/m_colDist/m_colDistPn, BOM revision; Allegro stackup and BOM in IPC-2581; Altium includes stackup.

   Sources:

   - common/jobs/job_export_pcb_ipc2581.h

.. req:: Selective/IP-protected export
   :id: REQ_OUT_026
   :status: proposed
   :priority: should
   :area: OUT
   :subarea: Intelligent data formats and netlists
   :kicad: partial
   :altium: partial
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   The editor shall allow intelligent-format exports to be limited to a subset of data (functional mode or level, selected layers, omit netlist or BOM) to protect IP.

   Allegro IPC-2581 functional modes (USERDEF, FABRICATION, ASSEMBLY, TEST, STENCIL, DOCUMENTATION, DESIGN) and level, film domain selection; Allegro Manufacturing Option "export subset of design data".

   Sources:

   - [CDN-MFGOPT]
   - https://community.cadence.com/cadence_blogs_8/b/pcb/posts/ipc-2581-pcb

.. req:: IPC-D-356 netlist
   :id: REQ_OUT_027
   :status: proposed
   :priority: must
   :area: OUT
   :subarea: Intelligent data formats and netlists
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   The editor shall export an IPC-D-356(A) bare-board test netlist including test access side, pad sizes, through/blind via data and midpoints.

   KiCad Fabrication Outputs » IPC-D-356 (export_d356.cpp); Altium Test Point Report / IPC-D-356A; Allegro File » Export » IPC 356.

   Sources:

   - pcbnew/exporters/export_d356.cpp
   - [AD-ASSY]

.. req:: GenCAD export
   :id: REQ_OUT_028
   :status: proposed
   :priority: should
   :area: OUT
   :subarea: Intelligent data formats and netlists
   :kicad: yes
   :altium: yes
   :orcad: unknown
   :allegro: yes
   :ticad: unassessed

   The editor shall export GenCAD 1.4 with options for unique pin names, flipping bottom footprints and using the drill origin.

   KiCad Export GenCAD dialog; Altium GenCAD output; Allegro GenCAD and Fabmaster FATF export.

   Sources:

   - pcbnew/exporters/export_gencad_writer.cpp
   - pcbnew/dialogs/dialog_gencad_export_options.cpp

.. req:: Other test/assembly CAD neutral formats
   :id: REQ_OUT_029
   :status: proposed
   :priority: could
   :area: OUT
   :subarea: Intelligent data formats and netlists
   :kicad: partial
   :altium: partial
   :orcad: unknown
   :allegro: yes
   :ticad: unassessed

   The editor could export additional neutral assembly/test formats (e.g. Fabmaster FATF, generic CSV component/pin/net dumps) via pluggable exporters.

   Allegro Fabmaster out and extracta-based reports; KiCad footprint report (.rpt) and HyperLynx export; Altium report generators.

   Sources:

   - pcbnew/exporters/export_hyperlynx.cpp
   - pcbnew/tools/pcb_actions.cpp ("Footprint Report")

.. req:: Gerber/ODB++ import back to board
   :id: REQ_OUT_030
   :status: proposed
   :priority: could
   :area: OUT
   :subarea: Intelligent data formats and netlists
   :kicad: yes
   :altium: yes
   :orcad: unknown
   :allegro: partial
   :ticad: unassessed

   The editor should import Gerber/Excellon data as reference graphics or convert it to board objects for legacy data recovery.

   KiCad GerbView "Export to PCB Editor"; Altium CAMtastic Export » to PCB; Allegro Gerber/IPC-2581 import.

   Sources:

   - gerbview/export_to_pcbnew.cpp

Plots, prints and graphic exports
---------------------------------

.. req:: PDF plot output
   :id: REQ_OUT_031
   :status: proposed
   :priority: must
   :area: OUT
   :subarea: Plots, prints and graphic exports
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   The editor shall plot selected layers to vector PDF, either one file per layer or one multi-page file, with text kept searchable.

   KiCad PDF plot "Generate single PDF" (m_pdfSingle), outline font text; Altium Smart PDF and Draftsman Export to PDF; Allegro File » Export » PDF.

   Sources:

   - common/plotters/PDF_plotter.cpp
   - common/jobs/job_export_pcb_pdf.h

.. req:: PDF bookmarks, metadata and interactivity
   :id: REQ_OUT_032
   :status: proposed
   :priority: should
   :area: OUT
   :subarea: Plots, prints and graphic exports
   :kicad: yes
   :altium: yes
   :orcad: unknown
   :allegro: unknown
   :ticad: unassessed

   The editor shall write PDF bookmarks per page/layer and component, document metadata, and optionally clickable component property popups.

   KiCad PDF outline nodes per page/group, property popups (m_PDFFrontFPPropertyPopups), metadata; Altium Smart PDF bookmarks for components/nets and Draftsman multi-page PDF.

   Sources:

   - common/plotters/PDF_plotter.cpp (addOutlineNode)
   - pcbnew/pcb_plot_params.h

.. req:: 3D PDF
   :id: REQ_OUT_033
   :status: proposed
   :priority: could
   :area: OUT
   :subarea: Plots, prints and graphic exports
   :kicad: no
   :altium: yes
   :orcad: unknown
   :allegro: unknown
   :ticad: unassessed

   Also covers LIB_101 (the same feature as surveyed in another area).

   The editor could export an interactive 3D PDF of the assembled board.

   Altium Export » PDF3D; Allegro 3D PDF via 3D canvas (unverified).

   Sources:

   - https://www.altium.com/documentation/altium-designer

.. req:: SVG export
   :id: REQ_OUT_034
   :status: proposed
   :priority: should
   :area: OUT
   :subarea: Plots, prints and graphic exports
   :kicad: yes
   :altium: unknown
   :orcad: unknown
   :allegro: unknown
   :ticad: unassessed

   The editor shall export layers to SVG with options for colour/monochrome, precision and fit-page-to-board.

   KiCad SVG plotter (m_svgPrecision, m_svgFitPageToBoard); Altium/Cadence via PDF/DXF only.

   Sources:

   - common/plotters/SVG_plotter.cpp
   - common/jobs/job_export_pcb_svg.h

.. req:: DXF/DWG export
   :id: REQ_OUT_035
   :status: proposed
   :priority: must
   :area: OUT
   :subarea: Plots, prints and graphic exports
   :kicad: partial
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   The editor shall export board layers to DXF (and should to DWG) with layer mapping, units, outline vs filled mode and polygon mode.

   KiCad DXF plot (units, polygon mode, multi-layered DXF option); Altium Export » AutoCAD DWG/DXF with layer mapping; Allegro File » Export » DXF with layer conversion file.

   Sources:

   - common/plotters/DXF_plotter.cpp
   - pcbnew/pcb_plot_params.h (m_DXFExportAsMultiLayeredFile)

.. req:: Legacy plotter formats
   :id: REQ_OUT_036
   :status: proposed
   :priority: could
   :area: OUT
   :subarea: Plots, prints and graphic exports
   :kicad: yes
   :altium: partial
   :orcad: unknown
   :allegro: partial
   :ticad: unassessed

   The editor could export PostScript and HPGL plot files.

   KiCad PS and HPGL jobs (HPGL deprecated); Allegro/Altium print drivers.

   Sources:

   - common/jobs/job_export_pcb_ps.h
   - common/jobs/job_export_pcb_hpgl.h

.. req:: Per-plot scale, mirror and fit
   :id: REQ_OUT_037
   :status: proposed
   :priority: must
   :area: OUT
   :subarea: Plots, prints and graphic exports
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   Each plot shall support scale (1:1, fit to page, custom), mirroring, fine X/Y scale correction and line-width adjustment.

   KiCad scale selection, auto-scale, fine scale adjust X/Y, width adjust, mirror; Altium printout properties; Allegro film rotation/mirror/offset.

   Sources:

   - pcbnew/pcb_plot_params.h

.. req:: Drill marks on plots
   :id: REQ_OUT_038
   :status: proposed
   :priority: should
   :area: OUT
   :subarea: Plots, prints and graphic exports
   :kicad: yes
   :altium: yes
   :orcad: unknown
   :allegro: unknown
   :ticad: unassessed

   Plots shall offer hole display as none, small mark or actual size.

   KiCad DRILL_MARKS option; Altium Print/PDF hole options.

   Sources:

   - pcbnew/pcb_plot_params.h (m_drillMarks)

.. req:: Plot content filters
   :id: REQ_OUT_039
   :status: proposed
   :priority: must
   :area: OUT
   :subarea: Plots, prints and graphic exports
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   Plots shall allow inclusion/exclusion of reference designators, values, other footprint text, pad numbers, sketch-mode pads on fabrication layers and the drawing sheet frame.

   KiCad plot options (m_plotReference, m_plotValue, m_plotFPText, m_sketchPadsOnFabLayers, m_plotPadNumbers, m_plotDrawingSheet); Altium print layer/object filters; Allegro film class/subclass composition.

   Sources:

   - pcbnew/pcb_plot_params.h

.. req:: Colour themes and monochrome
   :id: REQ_OUT_040
   :status: proposed
   :priority: should
   :area: OUT
   :subarea: Plots, prints and graphic exports
   :kicad: yes
   :altium: yes
   :orcad: unknown
   :allegro: yes
   :ticad: unassessed

   Graphic exports shall be selectable as colour (using a named colour theme or the stackup's physical colours) or black-and-white, with configurable background colour.

   KiCad color theme, black-and-white, PDF background colour; Altium printout colour sets.

   Sources:

   - common/jobs/job_export_pcb_plot.h (m_colorTheme
   - m_blackAndWhite)

.. req:: Printing
   :id: REQ_OUT_041
   :status: proposed
   :priority: should
   :area: OUT
   :subarea: Plots, prints and graphic exports
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   The editor shall print layers to a system printer with the same layer selection, scale and colour options as plots.

   KiCad Print dialog; Altium Print Preview/PCB Printout; Allegro File » Plot.

   Sources:

   - pcbnew/dialogs/dialog_print_pcbnew.cpp

.. req:: Raster 3D render images
   :id: REQ_OUT_042
   :status: proposed
   :priority: should
   :area: OUT
   :subarea: Plots, prints and graphic exports
   :kicad: yes
   :altium: yes
   :orcad: partial
   :allegro: partial
   :ticad: unassessed

   The editor shall render the 3D board view to PNG/JPEG at a chosen size, side, zoom, background and quality, interactively and in batch.

   KiCad 'kicad-cli pcb render' and Render job (side, perspective, quality, procedural textures, appearance preset); Altium 3D view export/Draftsman realistic views; Allegro 3D canvas image export.

   Sources:

   - common/jobs/job_pcb_render.h
   - kicad/cli/command_pcb_render.cpp

Assembly data
-------------

.. req:: Pick-and-place / centroid file
   :id: REQ_OUT_043
   :status: proposed
   :priority: must
   :area: OUT
   :subarea: Assembly data
   :kicad: yes
   :altium: yes
   :orcad: partial
   :allegro: yes
   :ticad: unassessed

   The editor shall export a component placement file with reference, value, footprint, X, Y, rotation and side, in CSV and fixed-column text, per side or combined.

   KiCad position file (ASCII/CSV/Gerber; side front/back/both; units); Altium Pick and Place Setup (CSV/text, columns, units); Allegro File » Export » Placement (place_txt); OrCAD X Presto assembly outputs.

   Sources:

   - pcbnew/exporters/place_file_exporter.cpp
   - common/jobs/job_export_pcb_pos.h
   - [AD-ASSY]

.. req:: Placement file configuration
   :id: REQ_OUT_044
   :status: proposed
   :priority: must
   :area: OUT
   :subarea: Assembly data
   :kicad: yes
   :altium: yes
   :orcad: unknown
   :allegro: partial
   :ticad: unassessed

   The placement export shall be configurable for column selection/order, units, origin, rotation convention, bottom-side X negation and footprint inclusion filters (SMD only, exclude through-hole, exclude no-pad items).

   KiCad m_smdOnly, m_excludeFootprintsWithTh, m_negateBottomX, m_useDrillPlaceFileOrigin; Altium column/parameter selection; vendor-specific column sets should be user-definable presets.

   Sources:

   - common/jobs/job_export_pcb_pos.h

.. req:: Per-component exclusion attributes
   :id: REQ_OUT_045
   :status: proposed
   :priority: must
   :area: OUT
   :subarea: Assembly data
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   Each component shall carry attributes to exclude it from placement files and from the BOM, honoured by all outputs.

   KiCad "Exclude from Position Files", "Exclude from BOM" attributes; Altium Component Type (Standard, Mechanical, Graphical, Net Tie (BOM), Standard (No BOM)); Allegro NO_LOAD-like properties.

   Sources:

   - pcbnew/tools/pcb_actions.cpp ("Exclude from Position Files")
   - [AD-ASSY]

.. req:: Configurable BOM from the board
   :id: REQ_OUT_046
   :status: proposed
   :priority: must
   :area: OUT
   :subarea: Assembly data
   :kicad: partial
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   The editor shall generate a bill of materials from board data with user-defined columns, grouping, sorting, filtering and output in CSV, XLSX, HTML and PDF.

   Altium Report » Bill of Materials and ActiveBOM output with grouping and templates; Allegro/OrCAD Bill of Material report; KiCad PCB BOM only through IPC-2581/ODB++ or schematic BOM.

   Sources:

   - [AD-ASSY]
   - [CDN-PRESTO]

.. req:: BOM templates and presets
   :id: REQ_OUT_047
   :status: proposed
   :priority: must
   :area: OUT
   :subarea: Assembly data
   :kicad: partial
   :altium: yes
   :orcad: partial
   :allegro: partial
   :ticad: unassessed

   BOM, placement and other outputs shall support saved user presets/templates (column sets, formats) so fabricator-specific layouts are configuration, not code.

   Altium BOM templates (.xlt) and OutJob reuse; KiCad BOM presets (schematic); Allegro report templates.

   Sources:

   - [AD-ASSY]

.. req:: Supply-chain data in BOM
   :id: REQ_OUT_048
   :status: proposed
   :priority: could
   :area: OUT
   :subarea: Assembly data
   :kicad: no
   :altium: yes
   :orcad: yes
   :allegro: partial
   :ticad: unassessed

   The BOM could include live supplier data (price, availability, lifecycle) from configurable data sources.

   Altium ActiveBOM with supplier links; OrCAD X Live BOM with pricing, availability and lead times.

   Sources:

   - [CDN-PRESTO]

.. req:: Assembly variants
   :id: REQ_OUT_049
   :status: proposed
   :priority: must
   :area: OUT
   :subarea: Assembly data
   :kicad: yes
   :altium: yes
   :orcad: partial
   :allegro: partial
   :ticad: unassessed

   The editor shall support named assembly variants defining per-component fitted/not-fitted state and alternate part data, with variant selection in every output.

   Altium Variant Manager, variant selection per OutJob output; KiCad 10 variant field in plot/pos/BOM/IPC-2581/3D jobs (m_variant); Allegro Manufacture » Variants (from Capture/HDL subgroups).

   Sources:

   - common/jobs/job_export_pcb_plot.h (m_variant)
   - common/jobs/job_export_pcb_pos.h
   - https://community.cadence.com/cadence_technology_forums/pcb-design/f/allegro-x-pcb-editor/54126/allegro-assembly-drawing-and-pick-n-place-exportation-for-variant-excluding-not-fitted-parts

.. req:: DNP handling in fabrication-layer plots
   :id: REQ_OUT_050
   :status: proposed
   :priority: must
   :area: OUT
   :subarea: Assembly data
   :kicad: yes
   :altium: yes
   :orcad: unknown
   :allegro: yes
   :ticad: unassessed

   Assembly and fabrication plots shall render DNP components as hidden, sketched or crossed out, user-selectable.

   KiCad m_hideDNPFPsOnFabLayers, m_sketchDNPFPsOnFabLayers, m_crossoutDNPFPsOnFabLayers; Altium Draftsman variant display (Not Fitted style: cross, hidden); Allegro Create Assembly Drawing for variant (moves unpopulated outlines to separate subclass).

   Sources:

   - pcbnew/pcb_plot_params.h
   - [AD-DRAFT]

.. req:: DNP handling in data outputs
   :id: REQ_OUT_051
   :status: proposed
   :priority: must
   :area: OUT
   :subarea: Assembly data
   :kicad: yes
   :altium: yes
   :orcad: unknown
   :allegro: partial
   :ticad: unassessed

   Placement files, BOM, IPC-2581, ODB++ and X3 outputs shall exclude or flag DNP components per the selected variant.

   KiCad m_excludeDNP in pos; Altium variant-aware outputs; Allegro exclusion from place_txt not confirmed.

   Sources:

   - common/jobs/job_export_pcb_pos.h (m_excludeDNP)

.. req:: Component placement report
   :id: REQ_OUT_052
   :status: proposed
   :priority: should
   :area: OUT
   :subarea: Assembly data
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   The editor shall generate a human-readable component report listing each component's footprint, position, rotation, side, pads and attributes.

   KiCad Footprint Report (.rpt) and Board Statistics; Altium Report » Component reports; Allegro Reports » Component report / Placed component report.

   Sources:

   - pcbnew/tools/pcb_actions.cpp ("Footprint Report")
   - pcbnew/dialogs/dialog_board_statistics.cpp

.. req:: Board statistics report
   :id: REQ_OUT_053
   :status: proposed
   :priority: should
   :area: OUT
   :subarea: Assembly data
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   The editor shall report board statistics (size, area, component counts by type/side, pad and via counts, hole counts by size, copper/board area).

   KiCad Board Statistics dialog and 'kicad-cli pcb export stats' (subtract holes options); Altium Board Information; Allegro Reports.

   Sources:

   - common/jobs/job_export_pcb_stats.h
   - pcbnew/dialogs/dialog_board_statistics.cpp

.. req:: Test point report
   :id: REQ_OUT_054
   :status: proposed
   :priority: should
   :area: OUT
   :subarea: Assembly data
   :kicad: partial
   :altium: yes
   :orcad: unknown
   :allegro: yes
   :ticad: unassessed

   The editor shall produce a test point report listing test points per side with net, coordinates, pad size and access, in IPC-D-356 and CSV.

   Altium Fabrication Outputs » Test Point Report (IPC-D-356A, CSV, text; Fabrication vs Assembly testpoint usage); Allegro Testprep (Manufacture » Testprep) generates test point reports and fixture data; KiCad only via IPC-D-356.

   Sources:

   - [AD-ASSY]
   - pcbnew/exporters/export_d356.cpp

.. req:: Flying probe / ICT fixture data
   :id: REQ_OUT_055
   :status: proposed
   :priority: could
   :area: OUT
   :subarea: Assembly data
   :kicad: no
   :altium: partial
   :orcad: unknown
   :allegro: yes
   :ticad: unassessed

   The editor could generate in-circuit test and flying-probe data (probe locations, nail/fixture drill files, probe size rules) from designated test points.

   Allegro Testprep: auto test point assignment, probe spacing rules, fixture and testprep reports; Altium testpoint manager plus ODB++/IPC-2581 test data.

   Sources:

   - [CDN-MFGOPT]
   - [AD-ASSY]

.. req:: Stencil/paste data
   :id: REQ_OUT_056
   :status: proposed
   :priority: must
   :area: OUT
   :subarea: Assembly data
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   The editor shall export paste layers suitable for stencil manufacture with per-pad paste expansion/reduction honoured, and could support step-stencil zones.

   Paste Gerber in all tools; IPC-2581 STENCIL functional mode in Allegro.

   Sources:

   - [KC-PLOT]
   - https://community.cadence.com/cadence_blogs_8/b/pcb/posts/ipc-2581-pcb

.. req:: Interactive assembly guide
   :id: REQ_OUT_057
   :status: proposed
   :priority: could
   :area: OUT
   :subarea: Assembly data
   :kicad: no
   :altium: yes
   :orcad: no
   :allegro: no
   :ticad: unassessed

   The editor could export an interactive (HTML) assembly guide highlighting each BOM line on the board.

   Altium Interactive BOM / HTML BOM; KiCad via third-party plugin only; Cadence via third-party only.

   Sources:

   - https://community.cadence.com/cadence_technology_forums/pcb-design/f/allegro-x-pcb-editor/63027/does-orcad-have-an-interactive-html-bom-feature-like-kicad/1402293

Drawings and documentation
--------------------------

.. req:: Documentation drawing environment
   :id: REQ_OUT_058
   :status: proposed
   :priority: must
   :area: OUT
   :subarea: Drawings and documentation
   :kicad: partial
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   The editor shall provide a drawing/documentation editor that produces multi-sheet fabrication and assembly drawings linked live to the board database.

   Altium Draftsman (.PCBDwf: views, tables, annotations, update from PCB); Allegro Documentation Editor (linked PCB views, details, notes, drill charts, parts lists); OrCAD X Presto LiveDoc; KiCad uses documentation layers in the board itself with a drawing sheet.

   Sources:

   - [AD-DRAFT]
   - [CDN-MFGOPT]
   - [CDN-PRESTO]

.. req:: Drawing update on board change
   :id: REQ_OUT_059
   :status: proposed
   :priority: must
   :area: OUT
   :subarea: Drawings and documentation
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   Drawings shall detect when the board has changed and update all linked views, tables and dimensions on request, preserving manual annotations.

   Altium Draftsman "Update Board" from PCB; Allegro Documentation Editor linked views; KiCad drawings are inherently live (same database).

   Sources:

   - [AD-DRAFT]

.. req:: Board fabrication view
   :id: REQ_OUT_060
   :status: proposed
   :priority: must
   :area: OUT
   :subarea: Drawings and documentation
   :kicad: partial
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   The drawing editor shall place a scaled board fabrication view showing outline, cutouts, holes and selected layers.

   Altium Fabrication View, Board Region View; Allegro Documentation Editor PCB views.

   Sources:

   - [AD-DRAFT]

.. req:: Assembly views per side
   :id: REQ_OUT_061
   :status: proposed
   :priority: must
   :area: OUT
   :subarea: Drawings and documentation
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   The drawing editor shall place top and bottom assembly views showing component outlines and designators, with variant-aware display and mirrored bottom view.

   Altium Board Assembly View (variant, rotated/mirrored); Allegro assembly drawing (assembly subclasses); KiCad F/B.Fab layers plotted with mirror.

   Sources:

   - [AD-DRAFT]
   - pcbnew/pcb_plot_params.h

.. req:: Section and detail views
   :id: REQ_OUT_062
   :status: proposed
   :priority: should
   :area: OUT
   :subarea: Drawings and documentation
   :kicad: no
   :altium: yes
   :orcad: unknown
   :allegro: yes
   :ticad: unassessed

   The drawing editor shall place board cross-section views and enlarged detail views of selected regions.

   Altium Section View and Detail View; Allegro Documentation Editor drawing details.

   Sources:

   - [AD-DRAFT]
   - [CDN-MFGOPT]

.. req:: Realistic/3D views in drawings
   :id: REQ_OUT_063
   :status: proposed
   :priority: should
   :area: OUT
   :subarea: Drawings and documentation
   :kicad: partial
   :altium: yes
   :orcad: unknown
   :allegro: unknown
   :ticad: unassessed

   The drawing editor should place realistic 2D/3D (isometric) board renders on a sheet.

   Altium Board Realistic View and 3D isometric view in Draftsman; KiCad via separate render job.

   Sources:

   - [AD-DRAFT]

.. req:: Linear dimensions
   :id: REQ_OUT_064
   :status: proposed
   :priority: must
   :area: OUT
   :subarea: Drawings and documentation
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   The editor shall provide aligned, horizontal/vertical (orthogonal) and baseline linear dimensions associated to board geometry, with configurable units, precision, tolerances, prefix/suffix and arrow/text style.

   KiCad PCB_DIM_ALIGNED, PCB_DIM_ORTHOGONAL with board-wide dimension defaults (panel_setup_dimensions); Altium Linear/Baseline dimensions; Allegro Dimension Environment (linear, datum).

   Sources:

   - pcbnew/pcb_dimension.h
   - pcbnew/dialogs/panel_setup_dimensions.cpp
   - [AD-DRAFT]

.. req:: Angular dimensions
   :id: REQ_OUT_065
   :status: proposed
   :priority: should
   :area: OUT
   :subarea: Drawings and documentation
   :kicad: no
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   The editor shall provide angular dimensions between two lines/edges.

   Altium Angular dimension (PCB and Draftsman); Allegro Dimension Environment angular; KiCad has no angular dimension.

   Sources:

   - pcbnew/pcb_dimension.h
   - [AD-DRAFT]

.. req:: Radial/diameter and center marks
   :id: REQ_OUT_066
   :status: proposed
   :priority: must
   :area: OUT
   :subarea: Drawings and documentation
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   The editor shall provide radius and diameter dimensions and center marks for arcs and circles.

   KiCad PCB_DIM_RADIAL and PCB_DIM_CENTER; Altium Radial/Diametral; Allegro radial/diameter.

   Sources:

   - pcbnew/pcb_dimension.h

.. req:: Leader and callouts
   :id: REQ_OUT_067
   :status: proposed
   :priority: must
   :area: OUT
   :subarea: Drawings and documentation
   :kicad: partial
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   The editor shall provide leaders/callouts that point to objects and can reference note numbers or BOM item numbers.

   KiCad PCB_DIM_LEADER; Altium Draftsman callouts linked to BOM items or note list; Allegro leaders/balloons.

   Sources:

   - pcbnew/pcb_dimension.h
   - [AD-DRAFT]

.. req:: Ordinate dimensions
   :id: REQ_OUT_068
   :status: proposed
   :priority: should
   :area: OUT
   :subarea: Drawings and documentation
   :kicad: no
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   The editor shall provide ordinate dimensions measured from a chosen datum along X and Y.

   Altium ordinate dimension in PCB and Draftsman (attach to outline vertices); Allegro datum dimensioning; KiCad none.

   Sources:

   - https://altium.com/documentation/altium-designer/draftsman-ordinate-dimension

.. req:: Dual units and tolerances on dimensions
   :id: REQ_OUT_069
   :status: proposed
   :priority: should
   :area: OUT
   :subarea: Drawings and documentation
   :kicad: partial
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   Dimensions and tables shall support dual-unit display and symmetric/asymmetric tolerances.

   Altium dual units on dimensions, Layer Stack Legend, Drill Table and BOM; Allegro dimension environment tolerances; KiCad single unit with suffix.

   Sources:

   - [AD-DRAFT]

.. req:: Drawing sheet / title block templates
   :id: REQ_OUT_070
   :status: proposed
   :priority: must
   :area: OUT
   :subarea: Drawings and documentation
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   The editor shall support user-defined drawing sheets (frame, zones, title block, logos) with fields resolved from project and board variables, and an editor for them.

   KiCad Drawing Sheet Editor (pagelayout_editor, .kicad_wks) with text variables; Altium Draftsman sheet templates (.DwsDot) and document templates (.DwfDot); Allegro format symbols/title blocks.

   Sources:

   - pagelayout_editor/
   - [AD-DRAFT]

.. req:: Revision block
   :id: REQ_OUT_071
   :status: proposed
   :priority: should
   :area: OUT
   :subarea: Drawings and documentation
   :kicad: partial
   :altium: yes
   :orcad: unknown
   :allegro: yes
   :ticad: unassessed

   Drawing sheets shall support a revision history block driven by project revision data.

   Altium Draftsman revision table/title block parameters; Allegro documentation revisions (Cadence update "PCB documentation revisions"); KiCad via text variables only.

   Sources:

   - https://www.eenewseurope.com/en/cadence-updates-allegro-with-pcb-documentation-revisions/

.. req:: Fabrication and assembly notes
   :id: REQ_OUT_072
   :status: proposed
   :priority: must
   :area: OUT
   :subarea: Drawings and documentation
   :kicad: partial
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   The drawing editor shall support numbered note lists, reusable note libraries/templates and flagged notes referenced from callouts.

   Altium Draftsman Note/Note List with note flags; Allegro Documentation Editor document notes; KiCad text boxes.

   Sources:

   - [AD-DRAFT]
   - [CDN-MFGOPT]

.. req:: Layer stack table
   :id: REQ_OUT_073
   :status: proposed
   :priority: must
   :area: OUT
   :subarea: Drawings and documentation
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   The editor shall place an auto-updating stackup table (layer name, type, material, thickness, Dk/Df, copper weight, finish) on a drawing.

   KiCad "Add Stackup Table" (board graphic table); Altium Layer Stack Table and graphical Layer Stack Legend (incl. drill/backdrill pairs); Allegro cross-section chart.

   Sources:

   - pcbnew/tools/pcb_control.cpp ("Place Board Stackup Table")
   - pcbnew/board_stackup_manager/board_stackup_reporter.cpp
   - [AD-DRAFT]

.. req:: Placeable BOM table
   :id: REQ_OUT_074
   :status: proposed
   :priority: should
   :area: OUT
   :subarea: Drawings and documentation
   :kicad: no
   :altium: yes
   :orcad: unknown
   :allegro: yes
   :ticad: unassessed

   The drawing editor shall place a parts list/BOM table driven by board data and variant, with item numbers usable by callouts.

   Altium Draftsman BOM table; Allegro Documentation Editor parts list.

   Sources:

   - [AD-DRAFT]
   - [CDN-MFGOPT]

.. req:: Generic and impedance tables
   :id: REQ_OUT_075
   :status: proposed
   :priority: should
   :area: OUT
   :subarea: Drawings and documentation
   :kicad: yes
   :altium: yes
   :orcad: unknown
   :allegro: partial
   :ticad: unassessed

   The editor shall support user tables with free content and auto-generated tables such as transmission line/impedance tables.

   KiCad PCB tables (pcb_table.cpp, Draw Tables); Altium Draftsman generic table and Transmission Line Table.

   Sources:

   - pcbnew/pcb_table.h
   - [AD-DRAFT]

.. req:: Text boxes, graphics and imported DXF
   :id: REQ_OUT_076
   :status: proposed
   :priority: should
   :area: OUT
   :subarea: Drawings and documentation
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   Drawings shall support text boxes, lines, shapes, images and imported DXF graphics.

   KiCad text boxes, image import, DXF import; Altium Draftsman DXF import and graphics.

   Sources:

   - pcbnew/pcb_textbox.h
   - [AD-DRAFT]

.. req:: Barcodes and QR codes
   :id: REQ_OUT_077
   :status: proposed
   :priority: could
   :area: OUT
   :subarea: Drawings and documentation
   :kicad: yes
   :altium: partial
   :orcad: unknown
   :allegro: unknown
   :ticad: unassessed

   The editor could place barcodes/QR codes (static or from variables such as serial/revision) on board or drawings.

   KiCad 10 Add Barcode (pcb_barcode.cpp); Altium via fonts/scripts.

   Sources:

   - pcbnew/pcb_barcode.h

.. req:: Drawing output
   :id: REQ_OUT_078
   :status: proposed
   :priority: must
   :area: OUT
   :subarea: Drawings and documentation
   :kicad: yes
   :altium: partial
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   Drawings shall export to multi-page PDF and to DXF, and print at scale.

   Altium Draftsman File » Export to PDF (DXF export not supported per Altium FAQ); Allegro Documentation Editor PDF/DXF; KiCad plot to PDF/DXF.

   Sources:

   - [AD-DRAFT]

.. req:: Drawing standards configuration
   :id: REQ_OUT_079
   :status: proposed
   :priority: should
   :area: OUT
   :subarea: Drawings and documentation
   :kicad: partial
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   The drawing editor shall be configurable for projection method, default text/arrow styles and dimension style per company standard.

   Altium Draftsman document options and templates; Allegro dimension environment parameters; KiCad dimension defaults in board setup.

   Sources:

   - pcbnew/dialogs/panel_setup_dimensions.cpp

Panelization
------------

.. req:: Board array / panel definition
   :id: REQ_OUT_080
   :status: proposed
   :priority: should
   :area: OUT
   :subarea: Panelization
   :kicad: no
   :altium: yes
   :orcad: unknown
   :allegro: yes
   :ticad: unassessed

   The editor shall build a manufacturing panel from one or more boards placed as linked step-and-repeat instances with defined spacing, rotation and mirroring.

   Altium Embedded Board Array (linked to source PCB, rows/columns/spacing, multiple different boards); Allegro Panel Editor (Manufacturing Option, driven by IPC-2581 data); KiCad has no native panelization (external tools).

   Sources:

   - [AD-PANEL]
   - [CDN-MFGOPT]

.. req:: Linked panel updates
   :id: REQ_OUT_081
   :status: proposed
   :priority: should
   :area: OUT
   :subarea: Panelization
   :kicad: no
   :altium: yes
   :orcad: unknown
   :allegro: partial
   :ticad: unassessed

   Panel instances shall reference the source board so source changes propagate to the panel.

   Altium Embedded Board Array refreshes from source on reopen.

   Sources:

   - [AD-PANEL]

.. req:: Rails and frame
   :id: REQ_OUT_082
   :status: proposed
   :priority: should
   :area: OUT
   :subarea: Panelization
   :kicad: no
   :altium: partial
   :orcad: unknown
   :allegro: yes
   :ticad: unassessed

   The panel tool shall add configurable rails/frames on chosen sides with defined width.

   Altium manual panel outline; Allegro Panel Editor panel definition.

   Sources:

   - [AD-PANEL]
   - [CDN-MFGOPT]

.. req:: Breakaway tabs and mouse bites
   :id: REQ_OUT_083
   :status: proposed
   :priority: should
   :area: OUT
   :subarea: Panelization
   :kicad: no
   :altium: partial
   :orcad: unknown
   :allegro: yes
   :ticad: unassessed

   The panel tool shall generate breakaway tabs with perforation (mouse-bite) holes with configurable tab width, hole size and pitch.

   Altium mouse bites as rows of unplated pads placed manually; Allegro Panel Editor.

   Sources:

   - https://resources.altium.com/p/mouse-bites-and-v-scores-how-depanelize-pcbs

.. req:: V-score lines
   :id: REQ_OUT_084
   :status: proposed
   :priority: should
   :area: OUT
   :subarea: Panelization
   :kicad: no
   :altium: partial
   :orcad: unknown
   :allegro: yes
   :ticad: unassessed

   The panel tool shall define edge-to-edge V-score lines with depth/angle annotation and output them on a dedicated layer.

   Altium V-score lines on mechanical layers; Allegro Panel Editor.

   Sources:

   - https://resources.altium.com/p/mouse-bites-and-v-scores-how-depanelize-pcbs

.. req:: Router path / milling
   :id: REQ_OUT_085
   :status: proposed
   :priority: could
   :area: OUT
   :subarea: Panelization
   :kicad: no
   :altium: partial
   :orcad: unknown
   :allegro: yes
   :ticad: unassessed

   The panel tool shall generate the routing channel and mill path between boards with a configurable tool diameter.

   Allegro NC route for panels; Altium manual.

   Sources:

   - [CDN-MFGOPT]

.. req:: Panel fiducials and tooling holes
   :id: REQ_OUT_086
   :status: proposed
   :priority: should
   :area: OUT
   :subarea: Panelization
   :kicad: no
   :altium: partial
   :orcad: unknown
   :allegro: yes
   :ticad: unassessed

   The panel tool shall place global fiducials and tooling holes on rails at configurable positions.

   Allegro Panel Editor; Altium manual placement on panel.

   Sources:

   - [CDN-MFGOPT]

.. req:: Panel text and coupons
   :id: REQ_OUT_087
   :status: proposed
   :priority: could
   :area: OUT
   :subarea: Panelization
   :kicad: no
   :altium: partial
   :orcad: unknown
   :allegro: partial
   :ticad: unassessed

   The panel tool could add panel labels, date/serial fields and impedance test coupons.

   Allegro Panel Editor documentation; Altium manual coupons.

   Sources:

   - [CDN-MFGOPT]

.. req:: Panel DRC
   :id: REQ_OUT_088
   :status: proposed
   :priority: should
   :area: OUT
   :subarea: Panelization
   :kicad: no
   :altium: partial
   :orcad: unknown
   :allegro: partial
   :ticad: unassessed

   The editor shall check panel spacing, tab and score clearances to components and copper.

   Altium runs DRC on the panel document; Allegro DFM checks.

   Sources:

   - [AD-PANEL]

.. req:: Panel outputs
   :id: REQ_OUT_089
   :status: proposed
   :priority: should
   :area: OUT
   :subarea: Panelization
   :kicad: no
   :altium: yes
   :orcad: unknown
   :allegro: yes
   :ticad: unassessed

   All fabrication and assembly outputs (Gerber, drill, ODB++, IPC-2581, placement with per-instance designators) shall be generatable for the panel.

   Altium panel PCB generates its own outputs; Allegro Panel Editor panel data.

   Sources:

   - [AD-PANEL]

.. req:: Panel drawing
   :id: REQ_OUT_090
   :status: proposed
   :priority: should
   :area: OUT
   :subarea: Panelization
   :kicad: no
   :altium: yes
   :orcad: unknown
   :allegro: yes
   :ticad: unassessed

   The drawing editor shall produce a panel fabrication drawing with array dimensions, rails, tabs and score annotation.

   Altium Draftsman panel fabrication drawing; Allegro Panel Editor documentation.

   Sources:

   - https://resources.altium.com/p/how-create-pcb-panel-fabrication-drawing-draftsman

Output management and automation
--------------------------------

.. req:: Output job definitions
   :id: REQ_OUT_091
   :status: proposed
   :priority: must
   :area: OUT
   :subarea: Output management and automation
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   The editor shall let users define saved output jobs, a named ordered list of output generators each with its own settings, stored in a project file that can be reused across projects.

   Altium OutJob (.OutJob) with output categories; KiCad jobsets (.kicad_jobset); OrCAD X Presto batch manufacturing generator / Export to Manufacturing; Allegro Export to Manufacturing.

   Sources:

   - common/jobs/jobset.h
   - [AD-OUTJOB]
   - [CDN-PRESTO]

.. req:: Output destinations and containers
   :id: REQ_OUT_092
   :status: proposed
   :priority: must
   :area: OUT
   :subarea: Output management and automation
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   Output jobs shall direct results into configurable containers: folders with templated paths, archives (zip), and combined PDFs.

   Altium Output Containers (PDF, Folder Structure, Video; output path templates); KiCad jobset outputs (folder, archive ZIP); OrCAD Export to Manufacturing archive.

   Sources:

   - common/jobs/jobs_output_archive.h
   - common/jobs/jobs_output_folder.h
   - [AD-OUTJOB]

.. req:: Per-output variant and parameter selection
   :id: REQ_OUT_093
   :status: proposed
   :priority: must
   :area: OUT
   :subarea: Output management and automation
   :kicad: yes
   :altium: yes
   :orcad: unknown
   :allegro: unknown
   :ticad: unassessed

   Each output in a job shall select the variant, data source and parameters it uses independently.

   Altium variant per OutJob/output; KiCad per-job m_variant.

   Sources:

   - common/jobs/job_export_pcb_plot.h

.. req:: Path and name variables
   :id: REQ_OUT_094
   :status: proposed
   :priority: must
   :area: OUT
   :subarea: Output management and automation
   :kicad: yes
   :altium: yes
   :orcad: unknown
   :allegro: partial
   :ticad: unassessed

   Output paths and file names shall support variables (project name, revision, variant, date, layer, board title).

   KiCad text variables in output paths; Altium output path templates with parameters.

   Sources:

   - [AD-OUTJOB]
   - common/jobs/job.h

.. req:: Batch generation
   :id: REQ_OUT_095
   :status: proposed
   :priority: must
   :area: OUT
   :subarea: Output management and automation
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   The editor shall generate all outputs of a job in one action and report per-output success or failure.

   Altium Generate content per container; KiCad Jobsets "Generate All Outputs" with status; OrCAD Presto batch.

   Sources:

   - common/jobs/jobset.h
   - [AD-OUTJOB]

.. req:: Command-line generation
   :id: REQ_OUT_096
   :status: proposed
   :priority: must
   :area: OUT
   :subarea: Output management and automation
   :kicad: yes
   :altium: partial
   :orcad: partial
   :allegro: partial
   :ticad: unassessed

   The editor shall provide a headless command-line interface to run individual exports and whole output jobs, suitable for CI.

   'kicad-cli pcb export gerbers\|drill\|pos\|odb\|ipc2581\|ipcd356\|gencad\|dxf\|svg\|pdf\|3d\|stats', 'kicad-cli pcb render', 'kicad-cli jobset run'; Allegro batch via scripts/Skill and command-line utilities; Altium generation is GUI or Altium 365/Enterprise server based.

   Sources:

   - kicad/cli/
   - kicad/cli/command_jobset_run.cpp

.. req:: Validation steps in output jobs
   :id: REQ_OUT_097
   :status: proposed
   :priority: must
   :area: OUT
   :subarea: Output management and automation
   :kicad: yes
   :altium: yes
   :orcad: unknown
   :allegro: partial
   :ticad: unassessed

   Output jobs shall include validation steps (DRC, design-to-netlist consistency, outputs up to date) whose failure can stop generation.

   Altium Validation Outputs (Design Rules Check, Electrical Rules Check, Differences Report, Footprint Comparison) with HTML reports; KiCad DRC job in jobset with "fail on error"; Allegro DFM checker.

   Sources:

   - common/jobs/job_pcb_drc.h
   - [AD-OUTJOB]

.. req:: Custom steps
   :id: REQ_OUT_098
   :status: proposed
   :priority: should
   :area: OUT
   :subarea: Output management and automation
   :kicad: yes
   :altium: partial
   :orcad: unknown
   :allegro: partial
   :ticad: unassessed

   Output jobs shall support custom steps: copying files and running external commands/scripts with project variables.

   KiCad special jobs "Copy files" and "Execute command"; Altium scripts in OutJob (limited).

   Sources:

   - common/jobs/job_special_copyfiles.h
   - common/jobs/job_special_execute.h

.. req:: Use board plot settings or override
   :id: REQ_OUT_099
   :status: proposed
   :priority: should
   :area: OUT
   :subarea: Output management and automation
   :kicad: yes
   :altium: yes
   :orcad: unknown
   :allegro: yes
   :ticad: unassessed

   Jobs shall be able to use settings stored with the board or override them per job.

   KiCad m_useBoardPlotParams.

   Sources:

   - common/jobs/job_export_pcb_gerbers.h

.. req:: Built-in Gerber/drill viewer
   :id: REQ_OUT_100
   :status: proposed
   :priority: must
   :area: OUT
   :subarea: Output management and automation
   :kicad: yes
   :altium: yes
   :orcad: partial
   :allegro: partial
   :ticad: unassessed

   The editor shall include a viewer for Gerber (X1/X2/X3), Excellon and job files with per-layer toggles, measurements and display modes.

   KiCad GerbView (open files, zip, job file; sketch/XOR/opacity modes; DCode list; flip); Altium CAMtastic; Allegro/OrCAD load artwork via File » Import » Artwork.

   Sources:

   - gerbview/
   - gerbview/tools/gerbview_actions.cpp

.. req:: Attribute-aware viewer queries
   :id: REQ_OUT_101
   :status: proposed
   :priority: should
   :area: OUT
   :subarea: Output management and automation
   :kicad: yes
   :altium: partial
   :orcad: unknown
   :allegro: unknown
   :ticad: unassessed

   The viewer shall show and highlight X2/X3 attributes (net, component, pin, aperture function, D-code).

   KiCad GerbView Highlight Net/Component/Attribute/DCode.

   Sources:

   - gerbview/tools/gerbview_actions.cpp

.. req:: Output-vs-design comparison
   :id: REQ_OUT_102
   :status: proposed
   :priority: should
   :area: OUT
   :subarea: Output management and automation
   :kicad: no
   :altium: yes
   :orcad: unknown
   :allegro: unknown
   :ticad: unassessed

   The editor should compare generated fabrication data against the board database (and against a previous release) and report differences.

   Altium CAMtastic netlist compare and Altium 365 Gerber compare; Allegro artwork compare/IPC-2581 compare (unverified).

   Sources:

   - [AD-OUTJOB]

.. req:: Output preview
   :id: REQ_OUT_103
   :status: proposed
   :priority: should
   :area: OUT
   :subarea: Output management and automation
   :kicad: partial
   :altium: yes
   :orcad: partial
   :allegro: partial
   :ticad: unassessed

   The editor shall preview each output before writing it.

   Altium preview in output job/PDF; KiCad no preview in plot dialog (GerbView after); Allegro artwork preview.

   Sources:

   - [AD-OUTJOB]

.. req:: Stale output detection
   :id: REQ_OUT_104
   :status: proposed
   :priority: should
   :area: OUT
   :subarea: Output management and automation
   :kicad: no
   :altium: yes
   :orcad: unknown
   :allegro: unknown
   :ticad: unassessed

   The editor shall track whether generated outputs are older than the design and flag stale outputs.

   Altium Project Releaser and output status; KiCad none.

   Sources:

   - [AD-REL]

.. req:: Output configuration storage and sharing
   :id: REQ_OUT_105
   :status: proposed
   :priority: should
   :area: OUT
   :subarea: Output management and automation
   :kicad: yes
   :altium: yes
   :orcad: unknown
   :allegro: partial
   :ticad: unassessed

   Output job definitions shall be human-readable text, versionable and importable between projects.

   KiCad .kicad_jobset JSON; Altium .OutJob text.

   Sources:

   - common/jobs/jobset.cpp

Release and archiving
---------------------

.. req:: Release process
   :id: REQ_OUT_106
   :status: proposed
   :priority: should
   :area: OUT
   :subarea: Release and archiving
   :kicad: no
   :altium: yes
   :orcad: partial
   :allegro: partial
   :ticad: unassessed

   The editor shall provide a release process that validates the design, generates all configured outputs in a clean state and freezes them as a numbered release.

   Altium Project Releaser (staged: prepare, validate, review, release; to workspace with revision); Allegro X Pulse/EDM release flows; KiCad none beyond jobsets.

   Sources:

   - [AD-REL]
   - https://resources.altium.com/p/project-releaser

.. req:: Clean working copy check
   :id: REQ_OUT_107
   :status: proposed
   :priority: should
   :area: OUT
   :subarea: Release and archiving
   :kicad: no
   :altium: yes
   :orcad: unknown
   :allegro: unknown
   :ticad: unassessed

   Release shall refuse or warn when the design has unsaved or uncommitted changes.

   Altium Project Releaser checks VCS state.

   Sources:

   - [AD-REL]

.. req:: Revision management
   :id: REQ_OUT_108
   :status: proposed
   :priority: must
   :area: OUT
   :subarea: Release and archiving
   :kicad: partial
   :altium: yes
   :orcad: partial
   :allegro: yes
   :ticad: unassessed

   The editor shall track project revision and propagate it to title blocks, file names, fabrication attributes and output metadata.

   Altium revision schemes/lifecycles; KiCad revision field in title block used in Gerber .ProjectId; Allegro documentation revisions.

   Sources:

   - common/plotters/GERBER_plotter.cpp
   - [AD-REL]

.. req:: Project archive
   :id: REQ_OUT_109
   :status: proposed
   :priority: must
   :area: OUT
   :subarea: Release and archiving
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   The editor shall archive the project with all dependencies (footprints, 3D models, drawing sheets, settings) into one file.

   KiCad File » Archive Project; Altium Project Packager; Allegro/OrCAD archive design.

   Sources:

   - https://docs.kicad.org
   - https://www.altium.com/documentation/altium-designer

.. req:: Manufacturing package bundling
   :id: REQ_OUT_110
   :status: proposed
   :priority: must
   :area: OUT
   :subarea: Release and archiving
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   The editor shall bundle the manufacturing deliverables (fab, assembly, drawings, readme/manifest with checksums) into a single package.

   OrCAD X Export to Manufacturing zips outputs; Altium release package; KiCad jobset archive output; Gerber X2 .MD5 per file.

   Sources:

   - common/jobs/jobs_output_archive.h
   - https://www.ema-eda.com/how-to-page/how-to-export-a-manufacturing-package-in-orcad/

.. req:: Release comparison
   :id: REQ_OUT_111
   :status: proposed
   :priority: could
   :area: OUT
   :subarea: Release and archiving
   :kicad: no
   :altium: yes
   :orcad: unknown
   :allegro: partial
   :ticad: unassessed

   The editor could compare two releases (design and outputs) and generate a change report.

   Altium 365 compare; Allegro design compare.

   Sources:

   - [AD-REL]

.. req:: Design data viewer for reviewers
   :id: REQ_OUT_112
   :status: proposed
   :priority: could
   :area: OUT
   :subarea: Release and archiving
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   The editor could provide a free read-only viewer for released outputs and documentation.

   Cadence Manufacturing Documentation Viewer and Allegro Free Viewer; Altium Viewer / Altium 365 web viewer; KiCad itself is free.

   Sources:

   - [CDN-MFGOPT]

Manufacturing interfaces
------------------------

.. req:: Stackup report export
   :id: REQ_OUT_113
   :status: proposed
   :priority: must
   :area: OUT
   :subarea: Manufacturing interfaces
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   The editor shall export a stackup report (layers, materials, thicknesses, Dk/Df, copper weights, finish, impedance requirements) in text/CSV and in intelligent formats.

   KiCad board_stackup_reporter and stackup in Gerber job file/IPC-2581; Altium Layer Stack Manager report and export; Allegro cross-section export.

   Sources:

   - pcbnew/board_stackup_manager/board_stackup_reporter.cpp

.. req:: Impedance table
   :id: REQ_OUT_114
   :status: proposed
   :priority: should
   :area: OUT
   :subarea: Manufacturing interfaces
   :kicad: no
   :altium: yes
   :orcad: partial
   :allegro: yes
   :ticad: unassessed

   The editor shall report controlled-impedance requirements per layer (target, geometry, reference planes, tolerance) for fabricator use.

   Altium Impedance Profiles and Transmission Line Table in Draftsman; Allegro cross-section with impedance; KiCad has no impedance table output.

   Sources:

   - [AD-DRAFT]

.. req:: Fabrication parameters
   :id: REQ_OUT_115
   :status: proposed
   :priority: must
   :area: OUT
   :subarea: Manufacturing interfaces
   :kicad: yes
   :altium: partial
   :orcad: partial
   :allegro: partial
   :ticad: unassessed

   The board shall carry fabrication parameters (finish, mask colour, legend colour, edge plating, castellation, press-fit, edge connector bevel) that flow into job files, IPC-2581/ODB++ and drawings.

   KiCad Board Setup Board Finish panel (copper finish, edge plating, castellated pads, edge connector); data in .gbrjob.

   Sources:

   - pcbnew/board_stackup_manager/panel_board_finish.cpp
   - pcbnew/exporters/gerber_jobfile_writer.cpp

.. req:: Fab notes from templates
   :id: REQ_OUT_116
   :status: proposed
   :priority: should
   :area: OUT
   :subarea: Manufacturing interfaces
   :kicad: partial
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   The editor shall generate fabrication notes from a configurable template populated from board data (material, thickness, finish, class).

   Allegro Documentation Editor note templates; Altium Draftsman note templates; KiCad via text variables.

   Sources:

   - [CDN-MFGOPT]
   - [AD-DRAFT]

.. req:: Fabricator presets
   :id: REQ_OUT_117
   :status: proposed
   :priority: must
   :area: OUT
   :subarea: Manufacturing interfaces
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   Output settings (formats, extensions, column layouts, required file sets) shall be storable as user-defined manufacturer presets with no built-in dependency on any specific manufacturer.

   Altium OutJob templates; KiCad jobsets and plot presets; Cadence film templates.

   Sources:

   - common/jobs/jobset.h
   - [AD-OUTJOB]

.. req:: DFM rules import
   :id: REQ_OUT_118
   :status: proposed
   :priority: should
   :area: OUT
   :subarea: Manufacturing interfaces
   :kicad: partial
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   The editor shall import manufacturer capability rule sets (min track, space, drill, annular ring) as design rules.

   KiCad imports rules via board setup import; Allegro DFM Checker rule sets; Altium design rule import.

   Sources:

   - [CDN-MFGOPT]

.. req:: DFM check and report exchange
   :id: REQ_OUT_119
   :status: proposed
   :priority: could
   :area: OUT
   :subarea: Manufacturing interfaces
   :kicad: no
   :altium: partial
   :orcad: partial
   :allegro: yes
   :ticad: unassessed

   The editor could run a DFM check on output data and import/export DFM findings as navigable markers.

   Allegro DFM Checker (IPC-2581 based); Altium DRC report import; KiCad none.

   Sources:

   - [CDN-MFGOPT]

.. req:: Mechanical exchange data (handoff)
   :id: REQ_OUT_120
   :status: proposed
   :priority: must
   :area: OUT
   :subarea: Manufacturing interfaces
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   The editor shall export 3D mechanical models (STEP and others) for enclosure and fixture design as part of manufacturing outputs.

   KiCad Export STEP/GLB/BREP/XAO/PLY/STL and IDFv3; Altium STEP export; Allegro STEP/IDX export. (Covered in detail by the 3D/MCAD area.)

   Sources:

   - common/jobs/job_export_pcb_3d.h
   - pcbnew/exporters/export_idf.cpp

