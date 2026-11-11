# Outputs, documentation and release

## Gerber fabrication data

### Gerber layer output
- ID: REQ_OUT_001
- Statement: ticad shall export each copper, solder mask, paste, legend, board outline and documentation layer as an extended Gerber (RS-274X) file with embedded apertures.
- Detail: KiCad Plot dialog (format Gerber) and `kicad-cli pcb export gerbers`; Altium Gerber Setup; Allegro and OrCAD X Artwork Control Form driven by film records. OrCAD X also offers a batch manufacturing generator.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/pcb_plot_params.h; kicad:pcbnew/dialogs/dialog_plot.cpp; kicad:common/plotters/; kicad:common/plotters/GERBER_plotter.cpp; kicad:kicad/cli/command_pcb_export_gerbers.cpp; https://altium.com/documentation/altium-designer/preparing-manufacturing-data-with-output-jobs; https://resources.pcb.cadence.com/home/unlocking-new-features-in-orcad-x-presto-a-pcb-layout-recap-faq; https://www.ema-eda.com/how-to-page/how-to-export-a-manufacturing-package-in-orcad/; https://community.cadence.com/cadence_technology_forums/pcb-design/f/allegro-x-pcb-editor/50816/understanding-pcb-artwork-data
- Was: SRV_OUT_001

### Gerber X2 file and aperture attributes
- ID: REQ_OUT_002
- Statement: ticad shall write Gerber X2 file attributes and aperture attributes when the user enables X2 output.
- Detail: KiCad option Use extended X2 format writes %TF and %TA attributes; Altium Gerber X2 generator writes X2 with stack and pad and via functions. Attributes include .FileFunction, .FilePolarity, .Part, .SameCoordinates, .GenerationSoftware, .CreationDate, .ProjectId, .MD5 and .AperFunction values such as ViaPad and SMDPad; Allegro support is not confirmed publicly.
- Found in: KiCad yes; Altium yes; OrCAD X unknown; Allegro X unknown
- Priority: must
- Sources: kicad:common/plotters/GERBER_plotter.cpp; kicad:common/jobs/job_export_pcb_gerbers.h; https://techdocs.altium.com/display/ADOH1/Gerber+X2+Support
- Was: SRV_OUT_002

### Gerber X2 netlist attributes
- ID: REQ_OUT_003
- Statement: ticad shall write net, pin and component object attributes into copper Gerber layers when the user enables netlist attributes.
- Detail: KiCad option Include netlist attributes; KiCad GerbView can highlight by net, component or attribute from these. Altium X2 includes net information.
- Found in: KiCad yes; Altium yes; OrCAD X unknown; Allegro X unknown
- Priority: should
- Sources: kicad:pcbnew/pcb_plot_params.h; kicad:pcbnew/dialogs/dialog_plot.cpp; kicad:common/plotters/; kicad:gerbview/X2_gerber_attributes.cpp; https://techdocs.altium.com/display/ADOH1/Gerber+X2+Support
- Was: SRV_OUT_003

### Gerber X3 component layers
- ID: REQ_OUT_004
- Statement: ticad shall export a Gerber X3 component file for each board side carrying component reference, location, rotation, footprint, value, manufacturer part data and pin positions.
- Detail: KiCad position file in Gerber format writes X3 placement files with .CRot, .CMfr, .CMPN, .CFtp and ComponentPin flashes.
- Found in: KiCad yes; Altium unknown; OrCAD X unknown; Allegro X unknown
- Priority: should
- Sources: kicad:pcbnew/exporters/gerber_placefile_writer.cpp; kicad:common/jobs/job_export_pcb_pos.h
- Was: SRV_OUT_004

### Gerber job file
- ID: REQ_OUT_005
- Statement: ticad shall write a Gerber job file in JSON listing every generated file with its function and polarity, and the board size, layer count, finish, layer stack and design rule summary.
- Detail: KiCad Generate Gerber job file writes a .gbrjob JSON file that KiCad GerbView opens.
- Found in: KiCad yes; Altium unknown; OrCAD X unknown; Allegro X unknown
- Priority: should
- Sources: kicad:pcbnew/exporters/gerber_jobfile_writer.cpp; kicad:gerbview/job_file_reader.cpp
- Was: SRV_OUT_005

### Gerber units
- ID: REQ_OUT_006
- Statement: ticad shall write Gerber files in the unit, millimetre or inch, selected by the user.
- Detail: KiCad Gerber precision 4.5 or 4.6 mm; Altium Gerber Setup units and format (2:3 to 2:5 inch, 4:2 to 4:4 mm); Allegro Artwork Control Form General Parameters set integer and decimal places.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:common/jobs/job_export_pcb_gerbers.h; https://community.cadence.com/cadence_technology_forums/pcb-design/f/allegro-x-pcb-editor/51975/gerber-parameters---decimal-places-not-up-to-ucamco-standard
- Was: SRV_OUT_006

### Gerber coordinate precision
- ID: REQ_OUT_007
- Statement: ticad shall write Gerber coordinates with the number of integer and decimal digits selected by the user, defaulting to the 4.6 format in millimetres.
- Detail: KiCad Gerber precision 4.5 or 4.6 mm; Altium Gerber Setup units and format (2:3 to 2:5 inch, 4:2 to 4:4 mm); Allegro Artwork Control Form General Parameters set integer and decimal places.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:common/jobs/job_export_pcb_gerbers.h; https://community.cadence.com/cadence_technology_forums/pcb-design/f/allegro-x-pcb-editor/51975/gerber-parameters---decimal-places-not-up-to-ucamco-standard
- Was: SRV_OUT_006

### Zone fills as Gerber regions
- ID: REQ_OUT_008
- Statement: ticad shall write zone fills as Gerber regions.
- Detail: KiCad options Disable aperture macros; Allegro artwork options for unfilled shapes and suppressed shape fill; Altium output optimisation options. Pads are normally emitted as flashes or macros.
- Found in: KiCad yes; Altium partial; OrCAD X partial; Allegro X partial
- Priority: should
- Sources: kicad:common/jobs/job_export_pcb_plot.h
- Was: SRV_OUT_007

### Aperture macro disabling
- ID: REQ_OUT_009
- Statement: ticad shall write Gerber files without aperture macros when the user disables them.
- Detail: KiCad options Disable aperture macros; Allegro artwork options for unfilled shapes and suppressed shape fill; Altium output optimisation options. Pads are normally emitted as flashes or macros.
- Found in: KiCad yes; Altium partial; OrCAD X partial; Allegro X partial
- Priority: should
- Sources: kicad:common/jobs/job_export_pcb_plot.h
- Was: SRV_OUT_007

### Per-file layer composition
- ID: REQ_OUT_010
- Statement: ticad shall let the user combine any set of layers in each output file, including a layer added to every output file.
- Detail: KiCad Plot on all layers sequence and per-layer selection; Allegro film records compose class and subclass lists per film; Altium Gerber Setup Plot layers plus mechanical layer Add to all plots.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/pcb_plot_params.h; kicad:pcbnew/dialogs/dialog_plot.cpp; kicad:common/plotters/; https://resources.pcb.cadence.com/home/unlocking-new-features-in-orcad-x-presto-a-pcb-layout-recap-faq; https://www.ema-eda.com/how-to-page/how-to-export-a-manufacturing-package-in-orcad/
- Was: SRV_OUT_008

### Layer file extension convention
- ID: REQ_OUT_011
- Statement: ticad shall name Gerber layer files with either Protel-style or standard extensions, as selected by the user.
- Detail: KiCad Use Protel filename extensions (.GTL, .GBL) or .gbr; Altium uses Protel extensions; Allegro names files by film name.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: kicad:pcbnew/pcb_plot_params.h; kicad:pcbnew/dialogs/dialog_plot.cpp; kicad:common/plotters/
- Was: SRV_OUT_009

### Mask subtraction from legend
- ID: REQ_OUT_012
- Statement: ticad shall subtract solder mask openings from legend layers in plots when the user enables the option.
- Detail: KiCad Subtract soldermask from silkscreen, Skip NPTH pads and via tenting from board setup; Altium Gerber Setup options and mask expansion rules; Allegro film options suppress unconnected pads and exclude vias.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/pcb_plot_params.h; kicad:pcbnew/dialogs/dialog_plot.cpp; kicad:common/plotters/
- Was: SRV_OUT_010

### Via and hole inclusion in plots
- ID: REQ_OUT_013
- Statement: ticad shall let the user include or exclude vias and non-plated holes on each plotted layer.
- Detail: KiCad Subtract soldermask from silkscreen, Skip NPTH pads and via tenting from board setup; Altium Gerber Setup options and mask expansion rules; Allegro film options suppress unconnected pads and exclude vias.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/pcb_plot_params.h; kicad:pcbnew/dialogs/dialog_plot.cpp; kicad:common/plotters/
- Was: SRV_OUT_010

### Via tenting on mask layers
- ID: REQ_OUT_014
- Statement: ticad shall plot vias on solder mask layers with or without mask openings according to the via tenting setting.
- Detail: KiCad Subtract soldermask from silkscreen, Skip NPTH pads and via tenting from board setup; Altium Gerber Setup options and mask expansion rules; Allegro film options suppress unconnected pads and exclude vias.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/pcb_plot_params.h; kicad:pcbnew/dialogs/dialog_plot.cpp; kicad:common/plotters/
- Was: SRV_OUT_010

### Zone refill before output
- ID: REQ_OUT_015
- Statement: ticad shall refill out-of-date zones before generating fabrication outputs.
- Detail: KiCad m_checkZonesBeforePlot; Allegro shape out-of-date checks; Altium Repour polygons prompts.
- Found in: KiCad yes; Altium yes; OrCAD X partial; Allegro X partial
- Priority: must
- Sources: kicad:common/jobs/job_export_pcb_plot.h
- Was: SRV_OUT_011

### Out-of-date zone warning
- ID: REQ_OUT_016
- Statement: ticad shall warn the user when zones are out of date at the start of fabrication output generation.
- Detail: KiCad m_checkZonesBeforePlot; Allegro shape out-of-date checks; Altium Repour polygons prompts.
- Found in: KiCad yes; Altium yes; OrCAD X partial; Allegro X partial
- Priority: must
- Sources: kicad:common/jobs/job_export_pcb_plot.h
- Was: SRV_OUT_011

### Negative layer output
- ID: REQ_OUT_017
- Statement: ticad shall plot a layer in negative polarity when the user selects negative output for that layer.
- Detail: KiCad Negative plot; Allegro film Plot mode Negative; Altium split and internal planes plotted negative.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: kicad:pcbnew/pcb_plot_params.h; kicad:pcbnew/dialogs/dialog_plot.cpp; kicad:common/plotters/
- Was: SRV_OUT_012

## Drill and NC route data

### Excellon drill files
- ID: REQ_OUT_018
- Statement: ticad shall export plated and non-plated holes as Excellon NC drill files with user-selected units, zero suppression and coordinate format.
- Detail: KiCad Generate Drill Files dialog; Altium NC Drill Setup; Allegro and OrCAD X NC Parameters and NC Drill.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/exporters/gendrill_excellon_writer.cpp; kicad:common/jobs/job_export_pcb_drill.h; https://resources.pcb.cadence.com/home/unlocking-new-features-in-orcad-x-presto-a-pcb-layout-recap-faq; https://www.ema-eda.com/how-to-page/how-to-export-a-manufacturing-package-in-orcad/
- Was: SRV_OUT_013

### Gerber X2 drill files
- ID: REQ_OUT_019
- Statement: ticad shall export drill and route data as Gerber X2 files carrying plated, non-plated, via, component and back-drill attributes.
- Detail: KiCad drill format Gerber writes X2 drill attributes.
- Found in: KiCad yes; Altium unknown; OrCAD X unknown; Allegro X unknown
- Priority: should
- Sources: kicad:pcbnew/exporters/gendrill_gerber_writer.cpp
- Was: SRV_OUT_014

### Drill files per drill span
- ID: REQ_OUT_020
- Statement: ticad shall write a separate drill file for each drill span (through, blind, buried, micro via and back-drilled).
- Detail: KiCad option PTH and NPTH in single file and separate files per layer pair; Altium per drill pair; Allegro NC drill by layer with separate files for blind and buried holes and for back-drill.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:common/jobs/job_export_pcb_drill.h
- Was: SRV_OUT_015

### Plated and non-plated drill separation
- ID: REQ_OUT_021
- Statement: ticad shall write plated holes and non-plated holes to separate drill files.
- Detail: KiCad option PTH and NPTH in single file and separate files per layer pair; Altium per drill pair; Allegro NC drill by layer with separate files for blind and buried holes and for back-drill.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:common/jobs/job_export_pcb_drill.h
- Was: SRV_OUT_015

### Merged plated and non-plated drill file
- ID: REQ_OUT_022
- Statement: ticad shall write plated and non-plated holes to one drill file when the user selects merging.
- Detail: KiCad option PTH and NPTH in single file and separate files per layer pair; Altium per drill pair; Allegro NC drill by layer with separate files for blind and buried holes and for back-drill.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:common/jobs/job_export_pcb_drill.h
- Was: SRV_OUT_015

### Slot output mode
- ID: REQ_OUT_023
- Statement: ticad shall write oval holes as routed paths or as G85 drilled slots, as selected by the user.
- Detail: KiCad Oval holes drill mode (route command or alternate); Allegro NC Route output for slots and board routing; Altium slot output in NC Drill.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:common/jobs/job_export_pcb_drill.h
- Was: SRV_OUT_016

### NC route output
- ID: REQ_OUT_024
- Statement: ticad shall export the board outline and internal cutouts as an NC route file.
- Detail: Allegro Manufacture NC Route; Altium NC drill can include board outline routing with limits; KiCad has no NC route for the outline and uses an Edge.Cuts Gerber instead.
- Found in: KiCad no; Altium partial; OrCAD X yes; Allegro X yes
- Priority: could
- Sources: https://resources.pcb.cadence.com/home/unlocking-new-features-in-orcad-x-presto-a-pcb-layout-recap-faq; https://www.ema-eda.com/how-to-page/how-to-export-a-manufacturing-package-in-orcad/
- Was: SRV_OUT_017

### Output coordinate origin
- ID: REQ_OUT_025
- Statement: ticad shall write drill and placement coordinates relative to the absolute origin or to a user-placed origin, as selected by the user.
- Detail: KiCad Drill/Place File Origin tool; Altium relative origin; Allegro design origin or NC parameters offset. Merged from the placement file origin option.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:common/jobs/job_export_pcb_drill.h; kicad:common/jobs/job_export_pcb_pos.h; kicad:pcbnew/tools/pcb_actions.cpp
- Was: SRV_OUT_018, SRV_OUT_044

### Drill map
- ID: REQ_OUT_026
- Statement: ticad shall generate a drill map marking each hole with a symbol per tool size in PDF, Gerber, DXF and SVG formats.
- Detail: KiCad drill map formats PostScript, Gerber X2, DXF, SVG and PDF; Altium Drill Drawing layer and drill drawing view; Allegro drill symbols via Drill Legend.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:common/jobs/job_export_pcb_drill.h
- Was: SRV_OUT_019

### Drill report
- ID: REQ_OUT_027
- Statement: ticad shall generate a drill report listing, for each tool, the symbol, finished size, tolerance, plating, quantity and span.
- Detail: Allegro and OrCAD X Drill Legend with tolerances and plating; Altium drill table (live, per layer pair, dual units); KiCad writes a drill report text file and a legend on the drill map but has no placeable live drill table.
- Found in: KiCad partial; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:common/jobs/job_export_pcb_drill.h; https://www.altium.com/documentation/altium-designer/draftsman; https://www.altium.com/documentation/altium-designer/quicknav/draftsman-design-objects; https://ema-eda.com/courses/orcad-pcb-23-1-walk-through/lessons/lesson-10-manufacturing-export-2
- Was: SRV_OUT_020

### Drill table on drawings
- ID: REQ_OUT_028
- Statement: ticad shall place a drill table on a drawing that updates automatically when the holes change.
- Detail: Allegro and OrCAD X Drill Legend with tolerances and plating; Altium drill table (live, per layer pair, dual units); KiCad writes a drill report text file and a legend on the drill map but has no placeable live drill table.
- Found in: KiCad partial; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:common/jobs/job_export_pcb_drill.h; https://www.altium.com/documentation/altium-designer/draftsman; https://www.altium.com/documentation/altium-designer/quicknav/draftsman-design-objects; https://ema-eda.com/courses/orcad-pcb-23-1-walk-through/lessons/lesson-10-manufacturing-export-2
- Was: SRV_OUT_020

### Hole size tolerance
- ID: REQ_OUT_029
- Statement: ticad shall store a size tolerance for each hole.
- Detail: Allegro padstack drill tolerance feeds the drill legend; Altium hole tolerance is shown in the drill table; KiCad has no hole tolerance field.
- Found in: KiCad no; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: https://www.altium.com/documentation/altium-designer/draftsman; https://www.altium.com/documentation/altium-designer/quicknav/draftsman-design-objects; https://resources.pcb.cadence.com/blog/2025-pcb-manufacturing-files
- Was: SRV_OUT_021

### Finished hole size reporting
- ID: REQ_OUT_030
- Statement: ticad shall report the finished hole size separately from the tool size.
- Detail: Allegro padstack drill tolerance feeds the drill legend; Altium hole tolerance is shown in the drill table; KiCad has no hole tolerance field.
- Found in: KiCad no; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: https://www.altium.com/documentation/altium-designer/draftsman; https://www.altium.com/documentation/altium-designer/quicknav/draftsman-design-objects; https://resources.pcb.cadence.com/blog/2025-pcb-manufacturing-files
- Was: SRV_OUT_021

### Back-drill data in drill files
- ID: REQ_OUT_031
- Statement: ticad shall write the depth or stop layer of each back-drilled hole into drill files.
- Detail: Allegro backdrill setup and NC output; Altium back-drill pairs in Layer Stack Legend and drill files; KiCad 10 defines back-drill on pad and via but its output is unverified.
- Found in: KiCad yes; Altium yes; OrCAD X partial; Allegro X yes
- Priority: should
- Sources: https://www.altium.com/documentation/altium-designer/draftsman; https://www.altium.com/documentation/altium-designer/quicknav/draftsman-design-objects; https://www.ema-eda.com/wp-content/uploads/2024/04/allegro-pcb-designer-manufacturing-option.pdf; kicad:pcbnew/padstack.h; kicad:pcbnew/dialogs/dialog_track_via_properties_base.h; https://www.altium.com/documentation/altium-designer/pcb/defining-layer-stack
- Was: SRV_OUT_022, SRV_BRD_029, SRV_RTE_080

### Back-drill data in drill tables
- ID: REQ_OUT_032
- Statement: ticad shall list the depth or stop layer of each back-drilled hole in drill tables.
- Detail: Allegro backdrill setup and NC output; Altium back-drill pairs in Layer Stack Legend and drill files; KiCad 10 defines back-drill on pad and via but its output is unverified.
- Found in: KiCad partial; Altium yes; OrCAD X unknown; Allegro X yes
- Priority: should
- Sources: https://www.altium.com/documentation/altium-designer/draftsman; https://www.altium.com/documentation/altium-designer/quicknav/draftsman-design-objects; https://www.ema-eda.com/wp-content/uploads/2024/04/allegro-pcb-designer-manufacturing-option.pdf
- Was: SRV_OUT_022

## Intelligent data formats and netlists

### ODB++ export
- ID: REQ_OUT_033
- Statement: ticad shall export a complete ODB++ job covering layers, drills, components, nets, layer stack and attributes as a directory or as a compressed archive.
- Detail: KiCad File, Fabrication Outputs, ODB++ (units, precision, zip, tgz or none); Altium ODB++ Files output; Allegro and OrCAD X via ODB++ Inside and the Presto batch generator.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:common/jobs/job_export_pcb_odb.h; kicad:pcbnew/dialogs/dialog_export_odbpp.cpp; https://resources.pcb.cadence.com/home/unlocking-new-features-in-orcad-x-presto-a-pcb-layout-recap-faq; https://www.ema-eda.com/how-to-page/how-to-export-a-manufacturing-package-in-orcad/
- Was: SRV_OUT_023

### IPC-2581 revision selection
- ID: REQ_OUT_034
- Statement: ticad shall export IPC-2581 files in revision B or C as selected by the user.
- Detail: KiCad dialog offers revisions B and C; Altium IPC-2581 output has revision, units and precision; Allegro Export IPC2581 offers version 1, A, B and C, functional mode and level, and film domain selection.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/dialogs/dialog_export_2581.h; https://www.altium.com/documentation/altium-designer/ipc-2581-support; https://community.cadence.com/cadence_blogs_8/b/pcb/posts/ipc-2581-pcb
- Was: SRV_OUT_024

### IPC-2581 units and precision
- ID: REQ_OUT_035
- Statement: ticad shall let the user select the units and coordinate precision of IPC-2581 exports.
- Detail: KiCad dialog offers revisions B and C; Altium IPC-2581 output has revision, units and precision; Allegro Export IPC2581 offers version 1, A, B and C, functional mode and level, and film domain selection.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/dialogs/dialog_export_2581.h; https://www.altium.com/documentation/altium-designer/ipc-2581-support; https://community.cadence.com/cadence_blogs_8/b/pcb/posts/ipc-2581-pcb
- Was: SRV_OUT_024

### IPC-2581 BOM section
- ID: REQ_OUT_036
- Statement: ticad shall write a BOM section into IPC-2581 exports using a user-defined mapping from component properties to internal ID, manufacturer, manufacturer part number, distributor and distributor part number.
- Detail: KiCad maps columns for internal ID, manufacturer, MPN, distributor and distributor PN and sets a BOM revision; Allegro writes stackup and BOM into IPC-2581; Altium includes the stackup.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:common/jobs/job_export_pcb_ipc2581.h
- Was: SRV_OUT_025

### Layer stack in intelligent formats
- ID: REQ_OUT_037
- Statement: ticad shall write the layer stack with materials, thicknesses and impedance data into IPC-2581 and ODB++ exports.
- Detail: KiCad stackup appears in the Gerber job file and IPC-2581; Altium Layer Stack Manager exports it; Allegro exports a cross-section. Merged from the stackup content of the IPC-2581 export and the stackup report.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:common/jobs/job_export_pcb_ipc2581.h; kicad:pcbnew/board_stackup_manager/board_stackup_reporter.cpp; kicad:pcbnew/board_stackup_manager/panel_board_stackup.cpp; https://www.altium.com/documentation/altium-designer/pcb/defining-layer-stack; https://community.cadence.com/cadence_blogs_8/b/pcb/posts/exchanging-stackup-using-ipc2581
- Was: SRV_OUT_025, SRV_OUT_113, SRV_BRD_033, SRV_LIB_129

### Restricted intelligent-format export
- ID: REQ_OUT_038
- Statement: ticad shall limit ODB++ and IPC-2581 exports to the layers and data categories the user selects, so that the netlist or BOM can be omitted.
- Detail: Allegro IPC-2581 functional modes (USERDEF, FABRICATION, ASSEMBLY, TEST, STENCIL, DOCUMENTATION, DESIGN) and level, film domain selection; Allegro Manufacturing Option exports a subset of design data.
- Found in: KiCad partial; Altium partial; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: https://www.ema-eda.com/wp-content/uploads/2024/04/allegro-pcb-designer-manufacturing-option.pdf; https://community.cadence.com/cadence_blogs_8/b/pcb/posts/ipc-2581-pcb
- Was: SRV_OUT_026

### IPC-D-356 netlist
- ID: REQ_OUT_039
- Statement: ticad shall export an IPC-D-356A bare-board test netlist with test access side, pad sizes, through and blind via data and midpoints.
- Detail: KiCad Fabrication Outputs IPC-D-356; Altium Test Point Report and IPC-D-356A; Allegro Export IPC 356. Merged from the test point report in IPC-D-356 form.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/exporters/export_d356.cpp; https://www.altium.com/documentation/altium-designer/preparing-for-manufacture/output-jobs/assembly-data
- Was: SRV_OUT_027, SRV_OUT_054

### GenCAD export
- ID: REQ_OUT_040
- Statement: ticad shall export GenCAD 1.4 files with user-selected options for unique pin names, flipped bottom-side footprints and use of the drill origin.
- Detail: KiCad Export GenCAD dialog; Altium GenCAD output; Allegro GenCAD and Fabmaster FATF export.
- Found in: KiCad yes; Altium yes; OrCAD X unknown; Allegro X yes
- Priority: should
- Sources: kicad:pcbnew/exporters/export_gencad_writer.cpp; kicad:pcbnew/dialogs/dialog_gencad_export_options.cpp
- Was: SRV_OUT_028

### Pluggable neutral format exporters
- ID: REQ_OUT_041
- Statement: ticad shall export component, pin and net data in user-selected neutral formats through exporters that the user installs.
- Detail: Allegro Fabmaster output and extracta-based reports; KiCad footprint report (.rpt) and HyperLynx export; Altium report generators.
- Found in: KiCad partial; Altium partial; OrCAD X unknown; Allegro X yes
- Priority: could
- Sources: kicad:pcbnew/exporters/export_hyperlynx.cpp; kicad:pcbnew/tools/pcb_actions.cpp
- Was: SRV_OUT_029

### Gerber import as reference graphics
- ID: REQ_OUT_042
- Statement: ticad shall import Gerber and Excellon files as reference graphics.
- Detail: KiCad GerbView Export to PCB Editor; Altium CAMtastic Export to PCB; Allegro Gerber and IPC-2581 import.
- Found in: KiCad yes; Altium yes; OrCAD X unknown; Allegro X partial
- Priority: could
- Sources: kicad:gerbview/export_to_pcbnew.cpp
- Was: SRV_OUT_030

### Gerber conversion to board objects
- ID: REQ_OUT_043
- Statement: ticad shall convert imported Gerber and Excellon data to board objects.
- Detail: KiCad GerbView Export to PCB Editor; Altium CAMtastic Export to PCB; Allegro Gerber and IPC-2581 import.
- Found in: KiCad yes; Altium yes; OrCAD X unknown; Allegro X partial
- Priority: could
- Sources: kicad:gerbview/export_to_pcbnew.cpp
- Was: SRV_OUT_030

## Plots, prints and graphic exports

### PDF plot output
- ID: REQ_OUT_044
- Statement: ticad shall plot the selected layers to vector PDF files, either one file per layer or one multi-page file.
- Detail: KiCad PDF plot Generate single PDF with outline font text; Altium Smart PDF and drawing export to PDF; Allegro File, Export, PDF.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:common/plotters/PDF_plotter.cpp; kicad:common/jobs/job_export_pcb_pdf.h
- Was: SRV_OUT_031

### Searchable PDF text
- ID: REQ_OUT_045
- Statement: ticad shall keep text in PDF plots searchable.
- Detail: KiCad PDF plot Generate single PDF with outline font text; Altium Smart PDF and drawing export to PDF; Allegro File, Export, PDF.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:common/plotters/PDF_plotter.cpp; kicad:common/jobs/job_export_pcb_pdf.h
- Was: SRV_OUT_031

### PDF bookmarks
- ID: REQ_OUT_046
- Statement: ticad shall write PDF bookmarks for each page, layer and component.
- Detail: KiCad PDF outline nodes per page and group, property popups and metadata; Altium Smart PDF bookmarks for components and nets and multi-page drawing PDF.
- Found in: KiCad yes; Altium yes; OrCAD X unknown; Allegro X unknown
- Priority: should
- Sources: kicad:common/plotters/PDF_plotter.cpp; kicad:pcbnew/pcb_plot_params.h
- Was: SRV_OUT_032

### PDF metadata
- ID: REQ_OUT_047
- Statement: ticad shall write document metadata into PDF plots.
- Detail: KiCad PDF outline nodes per page and group, property popups and metadata; Altium Smart PDF bookmarks for components and nets and multi-page drawing PDF.
- Found in: KiCad yes; Altium yes; OrCAD X unknown; Allegro X unknown
- Priority: should
- Sources: kicad:common/plotters/PDF_plotter.cpp; kicad:pcbnew/pcb_plot_params.h
- Was: SRV_OUT_032

### PDF component popups
- ID: REQ_OUT_048
- Statement: ticad shall add clickable component property popups to PDF plots when the user enables them.
- Detail: KiCad PDF outline nodes per page and group, property popups and metadata; Altium Smart PDF bookmarks for components and nets and multi-page drawing PDF.
- Found in: KiCad yes; Altium yes; OrCAD X unknown; Allegro X unknown
- Priority: should
- Sources: kicad:common/plotters/PDF_plotter.cpp; kicad:pcbnew/pcb_plot_params.h
- Was: SRV_OUT_032

### 3D PDF export
- ID: REQ_OUT_049
- Statement: ticad shall export an interactive 3D PDF of the assembled board.
- Detail: Altium Export PDF3D; Allegro 3D PDF via the 3D canvas is unverified. Merged from a duplicate in the 3D model area.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X unknown
- Priority: should
- Sources: https://www.altium.com/documentation/altium-designer; kicad:pcbnew/exporters/u3d/
- Was: SRV_OUT_033, SRV_LIB_101

### SVG export
- ID: REQ_OUT_050
- Statement: ticad shall export layers to SVG files with user-selected precision and an option to fit the page to the board.
- Detail: KiCad SVG plotter with precision and fit-page-to-board options; Altium and Cadence produce graphics through PDF or DXF only.
- Found in: KiCad yes; Altium unknown; OrCAD X unknown; Allegro X unknown
- Priority: should
- Sources: kicad:common/plotters/SVG_plotter.cpp; kicad:common/jobs/job_export_pcb_svg.h
- Was: SRV_OUT_034

### DXF export
- ID: REQ_OUT_051
- Statement: ticad shall export board layers to DXF files with layer mapping, units, outline or filled mode and polygon mode.
- Detail: KiCad DXF plot with units, polygon mode and multi-layered DXF option but no DWG; Altium Export AutoCAD DWG and DXF with layer mapping; Allegro Export DXF with a layer conversion file.
- Found in: KiCad partial; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:common/plotters/DXF_plotter.cpp; kicad:pcbnew/pcb_plot_params.h
- Was: SRV_OUT_035

### DWG export
- ID: REQ_OUT_052
- Statement: ticad shall export board layers to DWG files.
- Detail: KiCad DXF plot with units, polygon mode and multi-layered DXF option but no DWG; Altium Export AutoCAD DWG and DXF with layer mapping; Allegro Export DXF with a layer conversion file.
- Found in: KiCad partial; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: kicad:common/plotters/DXF_plotter.cpp; kicad:pcbnew/pcb_plot_params.h
- Was: SRV_OUT_035

### Legacy plotter formats
- ID: REQ_OUT_053
- Statement: ticad shall export PostScript and HPGL plot files.
- Detail: KiCad PS and HPGL jobs (HPGL deprecated); Altium and Allegro use print drivers.
- Found in: KiCad yes; Altium partial; OrCAD X unknown; Allegro X partial
- Priority: could
- Sources: kicad:common/jobs/job_export_pcb_ps.h; kicad:common/jobs/job_export_pcb_hpgl.h
- Was: SRV_OUT_036

### Plot scale
- ID: REQ_OUT_054
- Statement: ticad shall plot at a scale of 1:1, fit to page or a custom value, as selected by the user.
- Detail: KiCad scale selection, auto-scale, fine X and Y scale adjust, width adjust and mirror; Altium printout properties; Allegro film rotation, mirror and offset.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/pcb_plot_params.h
- Was: SRV_OUT_037

### Plot mirroring
- ID: REQ_OUT_055
- Statement: ticad shall mirror a plot when the user selects mirroring.
- Detail: KiCad scale selection, auto-scale, fine X and Y scale adjust, width adjust and mirror; Altium printout properties; Allegro film rotation, mirror and offset.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/pcb_plot_params.h
- Was: SRV_OUT_037

### Plot scale correction
- ID: REQ_OUT_056
- Statement: ticad shall apply user-set X and Y scale corrections to a plot.
- Detail: KiCad scale selection, auto-scale, fine X and Y scale adjust, width adjust and mirror; Altium printout properties; Allegro film rotation, mirror and offset.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/pcb_plot_params.h
- Was: SRV_OUT_037

### Plot line width adjustment
- ID: REQ_OUT_057
- Statement: ticad shall adjust the line width of a plot by a user-set amount.
- Detail: KiCad scale selection, auto-scale, fine X and Y scale adjust, width adjust and mirror; Altium printout properties; Allegro film rotation, mirror and offset.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/pcb_plot_params.h
- Was: SRV_OUT_037

### Drill marks on plots
- ID: REQ_OUT_058
- Statement: ticad shall show holes in a plot as no mark, a small mark or the actual size, as selected by the user.
- Detail: KiCad DRILL_MARKS option; Altium Print and PDF hole options.
- Found in: KiCad yes; Altium yes; OrCAD X unknown; Allegro X unknown
- Priority: should
- Sources: kicad:pcbnew/pcb_plot_params.h
- Was: SRV_OUT_038

### Plot content filters
- ID: REQ_OUT_059
- Statement: ticad shall let the user include or exclude reference designators, values, other footprint text, pad numbers and the drawing sheet frame in each plot.
- Detail: KiCad plot options for reference, value, footprint text, sketch pads on fabrication layers, pad numbers and drawing sheet; Altium print layer and object filters; Allegro film class and subclass composition.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/pcb_plot_params.h
- Was: SRV_OUT_039

### Sketch mode pad outlines
- ID: REQ_OUT_060
- Statement: ticad shall draw pad outlines instead of filled shapes on fabrication layers when the user selects sketch mode.
- Detail: KiCad plot options for reference, value, footprint text, sketch pads on fabrication layers, pad numbers and drawing sheet; Altium print layer and object filters; Allegro film class and subclass composition.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/pcb_plot_params.h
- Was: SRV_OUT_039

### Colour and monochrome exports
- ID: REQ_OUT_061
- Statement: ticad shall export graphics in colour, using a named colour theme or the physical colours of the layer stack, or in black and white, as selected by the user.
- Detail: KiCad color theme, black-and-white and PDF background colour; Altium printout colour sets.
- Found in: KiCad yes; Altium yes; OrCAD X unknown; Allegro X yes
- Priority: should
- Sources: kicad:common/jobs/job_export_pcb_plot.h
- Was: SRV_OUT_040

### Export background colour
- ID: REQ_OUT_062
- Statement: ticad shall apply a user-selected background colour to graphic exports.
- Detail: KiCad color theme, black-and-white and PDF background colour; Altium printout colour sets.
- Found in: KiCad yes; Altium yes; OrCAD X unknown; Allegro X yes
- Priority: should
- Sources: kicad:common/jobs/job_export_pcb_plot.h
- Was: SRV_OUT_040

### Printing
- ID: REQ_OUT_063
- Statement: ticad shall print selected layers to a system printer with the same layer, scale and colour options as plots.
- Detail: KiCad Print dialog; Altium Print Preview and PCB Printout; Allegro File, Plot.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: kicad:pcbnew/dialogs/dialog_print_pcbnew.cpp
- Was: SRV_OUT_041

### Raster 3D render images
- ID: REQ_OUT_064
- Statement: ticad shall render the 3D board view to PNG or JPEG files at a user-selected size, side, zoom, background and quality.
- Detail: KiCad `kicad-cli pcb render` and the Render job (side, perspective, quality, procedural textures, appearance preset); Altium 3D view export and realistic drawing views; Allegro 3D canvas image export.
- Found in: KiCad yes; Altium yes; OrCAD X partial; Allegro X partial
- Priority: should
- Sources: kicad:common/jobs/job_pcb_render.h; kicad:kicad/cli/command_pcb_render.cpp
- Was: SRV_OUT_042

### Batch 3D rendering
- ID: REQ_OUT_065
- Statement: ticad shall render 3D board images from the command line without the graphical interface.
- Detail: KiCad `kicad-cli pcb render` and the Render job (side, perspective, quality, procedural textures, appearance preset); Altium 3D view export and realistic drawing views; Allegro 3D canvas image export.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X partial
- Priority: should
- Sources: kicad:common/jobs/job_pcb_render.h; kicad:kicad/cli/command_pcb_render.cpp; https://www.altium.com/documentation/altium-designer/pcb/3d-view
- Was: SRV_OUT_042, SRV_LIB_095

## Assembly data

### Component placement file
- ID: REQ_OUT_066
- Statement: ticad shall export a component placement file with reference, value, footprint, X, Y, rotation and side in CSV and fixed-column text formats, for each side separately or both sides combined.
- Detail: KiCad position file (ASCII, CSV or Gerber; front, back or both sides; units); Altium Pick and Place Setup; Allegro Export Placement (place_txt); OrCAD X Presto assembly outputs.
- Found in: KiCad yes; Altium yes; OrCAD X partial; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/exporters/place_file_exporter.cpp; kicad:common/jobs/job_export_pcb_pos.h; https://www.altium.com/documentation/altium-designer/preparing-for-manufacture/output-jobs/assembly-data
- Was: SRV_OUT_043

### Placement file columns
- ID: REQ_OUT_067
- Statement: ticad shall let the user select and order the columns of a placement file.
- Detail: KiCad m_smdOnly, m_excludeFootprintsWithTh, m_negateBottomX, m_useDrillPlaceFileOrigin; Altium column and parameter selection; vendor-specific column sets are user-defined presets.
- Found in: KiCad yes; Altium yes; OrCAD X unknown; Allegro X partial
- Priority: must
- Sources: kicad:common/jobs/job_export_pcb_pos.h
- Was: SRV_OUT_044

### Placement file units
- ID: REQ_OUT_068
- Statement: ticad shall write placement files in the unit, millimetre or inch, selected by the user.
- Detail: KiCad m_smdOnly, m_excludeFootprintsWithTh, m_negateBottomX, m_useDrillPlaceFileOrigin; Altium column and parameter selection; vendor-specific column sets are user-defined presets.
- Found in: KiCad yes; Altium yes; OrCAD X unknown; Allegro X partial
- Priority: must
- Sources: kicad:common/jobs/job_export_pcb_pos.h
- Was: SRV_OUT_044

### Placement rotation convention
- ID: REQ_OUT_069
- Statement: ticad shall write placement rotation using the convention the user selects.
- Detail: KiCad m_smdOnly, m_excludeFootprintsWithTh, m_negateBottomX, m_useDrillPlaceFileOrigin; Altium column and parameter selection; vendor-specific column sets are user-defined presets.
- Found in: KiCad yes; Altium yes; OrCAD X unknown; Allegro X partial
- Priority: must
- Sources: kicad:common/jobs/job_export_pcb_pos.h
- Was: SRV_OUT_044

### Bottom-side X negation
- ID: REQ_OUT_070
- Statement: ticad shall negate the X coordinate of bottom-side components in placement files when the user selects it.
- Detail: KiCad m_smdOnly, m_excludeFootprintsWithTh, m_negateBottomX, m_useDrillPlaceFileOrigin; Altium column and parameter selection; vendor-specific column sets are user-defined presets.
- Found in: KiCad yes; Altium yes; OrCAD X unknown; Allegro X partial
- Priority: must
- Sources: kicad:common/jobs/job_export_pcb_pos.h
- Was: SRV_OUT_044

### Placement file component filters
- ID: REQ_OUT_071
- Statement: ticad shall let the user exclude through-hole components and components that have no pad from placement files, or limit them to surface-mount components.
- Detail: KiCad m_smdOnly, m_excludeFootprintsWithTh, m_negateBottomX, m_useDrillPlaceFileOrigin; Altium column and parameter selection; vendor-specific column sets are user-defined presets.
- Found in: KiCad yes; Altium yes; OrCAD X unknown; Allegro X partial
- Priority: must
- Sources: kicad:common/jobs/job_export_pcb_pos.h
- Was: SRV_OUT_044

### Exclusion from placement files
- ID: REQ_OUT_072
- Statement: ticad shall omit a component from placement files when its exclude-from-placement attribute is set.
- Detail: KiCad Exclude from Position Files and Exclude from BOM attributes; Altium Component Type (Standard, Mechanical, Graphical, Net Tie, Standard No BOM); Allegro NO_LOAD-like properties. All outputs honour the attributes.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/tools/pcb_actions.cpp; https://www.altium.com/documentation/altium-designer/preparing-for-manufacture/output-jobs/assembly-data
- Was: SRV_OUT_045

### Exclusion from the BOM
- ID: REQ_OUT_073
- Statement: ticad shall omit a component from the bill of materials when its exclude-from-BOM attribute is set.
- Detail: KiCad Exclude from Position Files and Exclude from BOM attributes; Altium Component Type (Standard, Mechanical, Graphical, Net Tie, Standard No BOM); Allegro NO_LOAD-like properties. All outputs honour the attributes.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/tools/pcb_actions.cpp; https://www.altium.com/documentation/altium-designer/preparing-for-manufacture/output-jobs/assembly-data
- Was: SRV_OUT_045

### Configurable BOM from the board
- ID: REQ_OUT_074
- Statement: ticad shall generate a bill of materials from board data with user-defined columns, grouping, sorting and filtering.
- Detail: Altium Bill of Materials report and ActiveBOM with grouping and templates; Allegro and OrCAD X Bill of Material report; KiCad has a PCB BOM only through IPC-2581, ODB++ or the schematic BOM.
- Found in: KiCad partial; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: https://www.altium.com/documentation/altium-designer/preparing-for-manufacture/output-jobs/assembly-data; https://resources.pcb.cadence.com/home/unlocking-new-features-in-orcad-x-presto-a-pcb-layout-recap-faq; https://www.ema-eda.com/how-to-page/how-to-export-a-manufacturing-package-in-orcad/
- Was: SRV_OUT_046

### BOM output formats
- ID: REQ_OUT_075
- Statement: ticad shall write the bill of materials in CSV, XLSX, HTML and PDF formats.
- Detail: Altium Bill of Materials report and ActiveBOM with grouping and templates; Allegro and OrCAD X Bill of Material report; KiCad has a PCB BOM only through IPC-2581, ODB++ or the schematic BOM.
- Found in: KiCad partial; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: https://www.altium.com/documentation/altium-designer/preparing-for-manufacture/output-jobs/assembly-data; https://resources.pcb.cadence.com/home/unlocking-new-features-in-orcad-x-presto-a-pcb-layout-recap-faq; https://www.ema-eda.com/how-to-page/how-to-export-a-manufacturing-package-in-orcad/
- Was: SRV_OUT_046

### Supplier data in the BOM
- ID: REQ_OUT_076
- Statement: ticad shall add supplier price, availability and lifecycle data from user-configured data sources to the bill of materials.
- Detail: Altium ActiveBOM with supplier links; OrCAD X Live BOM with pricing, availability and lead times.
- Found in: KiCad no; Altium yes; OrCAD X yes; Allegro X partial
- Priority: could
- Sources: https://resources.pcb.cadence.com/home/unlocking-new-features-in-orcad-x-presto-a-pcb-layout-recap-faq; https://www.ema-eda.com/how-to-page/how-to-export-a-manufacturing-package-in-orcad/
- Was: SRV_OUT_048

### Variant alternate part data
- ID: REQ_OUT_078
- Statement: ticad shall let each assembly variant carry alternate part data for components.
- Detail: Altium Variant Manager; KiCad 10 variant field in plot, position, BOM, IPC-2581 and 3D jobs; Allegro Manufacture Variants from Capture or HDL subgroups.
- Found in: KiCad yes; Altium yes; OrCAD X partial; Allegro X partial
- Priority: must
- Sources: kicad:common/jobs/job_export_pcb_plot.h; kicad:common/jobs/job_export_pcb_pos.h; https://community.cadence.com/cadence_technology_forums/pcb-design/f/allegro-x-pcb-editor/54126/allegro-assembly-drawing-and-pick-n-place-exportation-for-variant-excluding-not-fitted-parts
- Was: SRV_OUT_049

### Per-output variant selection
- ID: REQ_OUT_079
- Statement: ticad shall let each output in an output job select its own variant.
- Detail: Altium variant per OutJob and per output; KiCad per-job m_variant. Merged from the per-output variant selection of output jobs.
- Found in: KiCad yes; Altium yes; OrCAD X partial; Allegro X partial
- Priority: must
- Sources: kicad:common/jobs/job_export_pcb_plot.h
- Was: SRV_OUT_049, SRV_OUT_093

### Do-not-populate display in plots
- ID: REQ_OUT_080
- Statement: ticad shall render components marked do-not-populate as hidden, sketched or crossed out on assembly and fabrication plots, as selected by the user.
- Detail: KiCad m_hideDNPFPsOnFabLayers, m_sketchDNPFPsOnFabLayers and m_crossoutDNPFPsOnFabLayers; Altium drawing variant display (Not Fitted style: cross or hidden); Allegro assembly drawing for a variant moves unpopulated outlines to a separate subclass.
- Found in: KiCad yes; Altium yes; OrCAD X unknown; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/pcb_plot_params.h; https://www.altium.com/documentation/altium-designer/draftsman; https://www.altium.com/documentation/altium-designer/quicknav/draftsman-design-objects
- Was: SRV_OUT_050

### Not-fitted omission in data outputs
- ID: REQ_OUT_081
- Statement: ticad shall omit components that the selected variant marks as not fitted from placement files, the bill of materials, IPC-2581, ODB++ and Gerber X3 outputs.
- Detail: KiCad m_excludeDNP in position files; Altium variant-aware outputs; Allegro exclusion from place_txt is not confirmed.
- Found in: KiCad yes; Altium yes; OrCAD X unknown; Allegro X partial
- Priority: must
- Sources: kicad:common/jobs/job_export_pcb_pos.h
- Was: SRV_OUT_051

### Not-fitted flagging in data outputs
- ID: REQ_OUT_082
- Statement: ticad shall flag components that the selected variant marks as not fitted in placement files, the bill of materials, IPC-2581, ODB++ and Gerber X3 outputs, instead of omitting them, when the user selects flagging.
- Detail: KiCad m_excludeDNP in position files; Altium variant-aware outputs; Allegro exclusion from place_txt is not confirmed.
- Found in: KiCad yes; Altium yes; OrCAD X unknown; Allegro X partial
- Priority: must
- Sources: kicad:common/jobs/job_export_pcb_pos.h
- Was: SRV_OUT_051

### Component report
- ID: REQ_OUT_083
- Statement: ticad shall generate a human-readable report listing each component's footprint, position, rotation, side, pads and attributes.
- Detail: KiCad Footprint Report (.rpt) and Board Statistics; Altium Component reports; Allegro Component report and Placed component report.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: kicad:pcbnew/tools/pcb_actions.cpp; kicad:pcbnew/dialogs/dialog_board_statistics.cpp
- Was: SRV_OUT_052

### Test point report
- ID: REQ_OUT_085
- Statement: ticad shall write a CSV test point report listing each test point with its side, net, coordinates, pad size and access.
- Detail: Altium Test Point Report (IPC-D-356A, CSV, text; fabrication and assembly test point usage); Allegro Testprep generates test point reports and fixture data; KiCad provides it only through IPC-D-356.
- Found in: KiCad partial; Altium yes; OrCAD X unknown; Allegro X yes
- Priority: should
- Sources: https://www.altium.com/documentation/altium-designer/preparing-for-manufacture/output-jobs/assembly-data; kicad:pcbnew/exporters/export_d356.cpp
- Was: SRV_OUT_054

### Probe location data
- ID: REQ_OUT_086
- Statement: ticad shall generate in-circuit test and flying-probe probe locations from designated test points.
- Detail: Allegro Testprep: automatic test point assignment, probe spacing rules, fixture and testprep reports; Altium testpoint manager plus ODB++ and IPC-2581 test data.
- Found in: KiCad no; Altium partial; OrCAD X unknown; Allegro X yes
- Priority: could
- Sources: https://www.ema-eda.com/wp-content/uploads/2024/04/allegro-pcb-designer-manufacturing-option.pdf; https://www.altium.com/documentation/altium-designer/preparing-for-manufacture/output-jobs/assembly-data
- Was: SRV_OUT_055

### Test fixture drill files
- ID: REQ_OUT_087
- Statement: ticad shall generate test fixture drill files from designated test points.
- Detail: Allegro Testprep: automatic test point assignment, probe spacing rules, fixture and testprep reports; Altium testpoint manager plus ODB++ and IPC-2581 test data.
- Found in: KiCad no; Altium partial; OrCAD X unknown; Allegro X yes
- Priority: could
- Sources: https://www.ema-eda.com/wp-content/uploads/2024/04/allegro-pcb-designer-manufacturing-option.pdf; https://www.altium.com/documentation/altium-designer/preparing-for-manufacture/output-jobs/assembly-data
- Was: SRV_OUT_055

### Probe size and spacing check
- ID: REQ_OUT_088
- Statement: ticad shall check probe size and spacing rules on designated test points.
- Detail: Allegro Testprep: automatic test point assignment, probe spacing rules, fixture and testprep reports; Altium testpoint manager plus ODB++ and IPC-2581 test data.
- Found in: KiCad no; Altium partial; OrCAD X unknown; Allegro X yes
- Priority: could
- Sources: https://www.ema-eda.com/wp-content/uploads/2024/04/allegro-pcb-designer-manufacturing-option.pdf; https://www.altium.com/documentation/altium-designer/preparing-for-manufacture/output-jobs/assembly-data
- Was: SRV_OUT_055

### Stencil paste data
- ID: REQ_OUT_089
- Statement: ticad shall export paste layers for stencil manufacture with the paste expansion or reduction of each pad applied.
- Detail: Paste Gerber in all tools; IPC-2581 STENCIL functional mode in Allegro.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/pcb_plot_params.h; kicad:pcbnew/dialogs/dialog_plot.cpp; kicad:common/plotters/; https://community.cadence.com/cadence_blogs_8/b/pcb/posts/ipc-2581-pcb
- Was: SRV_OUT_056

### Step stencil zones
- ID: REQ_OUT_090
- Statement: ticad shall define step-stencil zones.
- Detail: Paste Gerber in all tools; IPC-2581 STENCIL functional mode in Allegro.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: could
- Sources: kicad:pcbnew/pcb_plot_params.h; kicad:pcbnew/dialogs/dialog_plot.cpp; kicad:common/plotters/; https://community.cadence.com/cadence_blogs_8/b/pcb/posts/ipc-2581-pcb
- Was: SRV_OUT_056

### Interactive assembly guide
- ID: REQ_OUT_091
- Statement: ticad shall export an interactive HTML assembly guide that highlights each BOM line on the board.
- Detail: Altium Interactive BOM and HTML BOM; KiCad and Cadence only through third-party tools.
- Found in: KiCad no; Altium yes; OrCAD X no; Allegro X no
- Priority: could
- Sources: https://community.cadence.com/cadence_technology_forums/pcb-design/f/allegro-x-pcb-editor/63027/does-orcad-have-an-interactive-html-bom-feature-like-kicad/1402293
- Was: SRV_OUT_057

## Drawings and documentation

### Drawing editor
- ID: REQ_OUT_092
- Statement: ticad shall provide a drawing editor for multi-sheet fabrication and assembly drawings.
- Detail: Altium Draftsman (views, tables, annotations, update from PCB); Allegro Documentation Editor; OrCAD X Presto LiveDoc; KiCad uses documentation layers in the board with a drawing sheet.
- Found in: KiCad partial; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: https://www.altium.com/documentation/altium-designer/draftsman; https://www.altium.com/documentation/altium-designer/quicknav/draftsman-design-objects; https://www.ema-eda.com/wp-content/uploads/2024/04/allegro-pcb-designer-manufacturing-option.pdf; https://resources.pcb.cadence.com/home/unlocking-new-features-in-orcad-x-presto-a-pcb-layout-recap-faq; https://www.ema-eda.com/how-to-page/how-to-export-a-manufacturing-package-in-orcad/
- Was: SRV_OUT_058

### Drawing update from the board
- ID: REQ_OUT_093
- Statement: ticad shall update all linked views, tables and dimensions of a drawing from the board when the user requests it, keeping manual annotations.
- Detail: Altium Draftsman Update Board; Allegro Documentation Editor linked views; KiCad drawings are live because they share the board database. Merged from the live link of drawings to the board and the update request.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: https://www.altium.com/documentation/altium-designer/draftsman; https://www.altium.com/documentation/altium-designer/quicknav/draftsman-design-objects
- Was: SRV_OUT_058, SRV_OUT_059

### Drawing out-of-date detection
- ID: REQ_OUT_094
- Statement: ticad shall flag a drawing as out of date when the board has changed since the drawing was last updated.
- Detail: Altium Draftsman Update Board; Allegro Documentation Editor linked views; KiCad drawings are live because they share the board database.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: https://www.altium.com/documentation/altium-designer/draftsman; https://www.altium.com/documentation/altium-designer/quicknav/draftsman-design-objects
- Was: SRV_OUT_059

### Board fabrication view
- ID: REQ_OUT_095
- Statement: ticad shall place a scaled board fabrication view on a drawing showing the board outline, cutouts, holes and selected layers.
- Detail: Altium Fabrication View and Board Region View; Allegro Documentation Editor PCB views.
- Found in: KiCad partial; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: https://www.altium.com/documentation/altium-designer/draftsman; https://www.altium.com/documentation/altium-designer/quicknav/draftsman-design-objects
- Was: SRV_OUT_060

### Assembly views per side
- ID: REQ_OUT_096
- Statement: ticad shall place top and bottom assembly views on a drawing showing component outlines and reference designators, with the bottom view mirrored.
- Detail: Altium Board Assembly View (variant, rotated, mirrored); Allegro assembly drawing from assembly subclasses; KiCad F.Fab and B.Fab layers plotted with mirror.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: https://www.altium.com/documentation/altium-designer/draftsman; https://www.altium.com/documentation/altium-designer/quicknav/draftsman-design-objects; kicad:pcbnew/pcb_plot_params.h
- Was: SRV_OUT_061

### Variant-aware assembly views
- ID: REQ_OUT_097
- Statement: ticad shall show only the components fitted in the selected variant in assembly views.
- Detail: Altium Board Assembly View (variant, rotated, mirrored); Allegro assembly drawing from assembly subclasses; KiCad F.Fab and B.Fab layers plotted with mirror.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: https://www.altium.com/documentation/altium-designer/draftsman; https://www.altium.com/documentation/altium-designer/quicknav/draftsman-design-objects; kicad:pcbnew/pcb_plot_params.h
- Was: SRV_OUT_061

### Cross-section views
- ID: REQ_OUT_098
- Statement: ticad shall place board cross-section views on a drawing.
- Detail: Altium Section View and Detail View; Allegro Documentation Editor drawing details.
- Found in: KiCad no; Altium yes; OrCAD X unknown; Allegro X yes
- Priority: should
- Sources: https://www.altium.com/documentation/altium-designer/draftsman; https://www.altium.com/documentation/altium-designer/quicknav/draftsman-design-objects; https://www.ema-eda.com/wp-content/uploads/2024/04/allegro-pcb-designer-manufacturing-option.pdf
- Was: SRV_OUT_062

### Detail views
- ID: REQ_OUT_099
- Statement: ticad shall place enlarged detail views of selected regions on a drawing.
- Detail: Altium Section View and Detail View; Allegro Documentation Editor drawing details.
- Found in: KiCad no; Altium yes; OrCAD X unknown; Allegro X yes
- Priority: should
- Sources: https://www.altium.com/documentation/altium-designer/draftsman; https://www.altium.com/documentation/altium-designer/quicknav/draftsman-design-objects; https://www.ema-eda.com/wp-content/uploads/2024/04/allegro-pcb-designer-manufacturing-option.pdf
- Was: SRV_OUT_062

### Realistic views in drawings
- ID: REQ_OUT_100
- Statement: ticad shall place realistic isometric board renders on a drawing sheet.
- Detail: Altium Board Realistic View and 3D isometric view in Draftsman; KiCad uses a separate render job.
- Found in: KiCad partial; Altium yes; OrCAD X unknown; Allegro X unknown
- Priority: should
- Sources: https://www.altium.com/documentation/altium-designer/draftsman; https://www.altium.com/documentation/altium-designer/quicknav/draftsman-design-objects
- Was: SRV_OUT_063

### Aligned and orthogonal dimensions
- ID: REQ_OUT_101
- Statement: ticad shall provide aligned, horizontal and vertical linear dimensions that stay associated with board geometry.
- Detail: KiCad PCB_DIM_ALIGNED and PCB_DIM_ORTHOGONAL with board-wide dimension defaults; Altium Linear and Baseline dimensions; Allegro Dimension Environment (linear, datum).
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/pcb_dimension.h; kicad:pcbnew/dialogs/panel_setup_dimensions.cpp; https://www.altium.com/documentation/altium-designer/draftsman; https://www.altium.com/documentation/altium-designer/quicknav/draftsman-design-objects; kicad:pcbnew/tools/pcb_actions.cpp; kicad:pcbnew/dialogs/dialog_dimension_properties_base.cpp
- Was: SRV_OUT_064, SRV_BRD_133

### Baseline dimensions
- ID: REQ_OUT_102
- Statement: ticad shall place associative baseline dimensions that update when the dimensioned geometry moves.
- Detail: KiCad PCB_DIM_ALIGNED and PCB_DIM_ORTHOGONAL with board-wide dimension defaults; Altium Linear and Baseline dimensions; Allegro Dimension Environment (linear, datum).
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/pcb_dimension.h; kicad:pcbnew/dialogs/panel_setup_dimensions.cpp; https://www.altium.com/documentation/altium-designer/draftsman; https://www.altium.com/documentation/altium-designer/quicknav/draftsman-design-objects; kicad:pcbnew/tools/pcb_actions.cpp; kicad:pcbnew/dialogs/dialog_dimension_properties_base.cpp
- Was: SRV_OUT_064, SRV_BRD_133

### Dimension units and affixes
- ID: REQ_OUT_103
- Statement: ticad shall let the user set the units, precision, prefix and suffix of each dimension.
- Detail: KiCad PCB_DIM_ALIGNED and PCB_DIM_ORTHOGONAL with board-wide dimension defaults; Altium Linear and Baseline dimensions; Allegro Dimension Environment (linear, datum).
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/pcb_dimension.h; kicad:pcbnew/dialogs/panel_setup_dimensions.cpp; https://www.altium.com/documentation/altium-designer/draftsman; https://www.altium.com/documentation/altium-designer/quicknav/draftsman-design-objects
- Was: SRV_OUT_064

### Dimension tolerances
- ID: REQ_OUT_104
- Statement: ticad shall display symmetric and asymmetric tolerances on dimensions.
- Detail: Altium dual units on dimensions, Layer Stack Legend, Drill Table and BOM; Allegro dimension environment tolerances; KiCad single unit with suffix.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/pcb_dimension.h; https://www.altium.com/documentation/altium-designer/draftsman; https://www.altium.com/documentation/altium-designer/quicknav/draftsman-design-objects
- Was: SRV_OUT_064, SRV_OUT_069

### Dual-unit display
- ID: REQ_OUT_105
- Statement: ticad shall display dimensions and tables in two units at once.
- Detail: Altium dual units on dimensions, Layer Stack Legend, Drill Table and BOM; Allegro dimension environment tolerances; KiCad single unit with suffix.
- Found in: KiCad partial; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: https://www.altium.com/documentation/altium-designer/draftsman; https://www.altium.com/documentation/altium-designer/quicknav/draftsman-design-objects
- Was: SRV_OUT_069

### Dimension arrow and text styles
- ID: REQ_OUT_106
- Statement: ticad shall let the user set default text and arrow styles for dimensions.
- Detail: Altium Draftsman document options and templates; Allegro dimension environment parameters; KiCad dimension defaults in board setup.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: kicad:pcbnew/dialogs/panel_setup_dimensions.cpp; https://www.altium.com/documentation/altium-designer/draftsman; https://www.altium.com/documentation/altium-designer/quicknav/draftsman-design-objects
- Was: SRV_OUT_064, SRV_OUT_079

### Drawing projection method
- ID: REQ_OUT_107
- Statement: ticad shall let the user select the projection method of drawing views.
- Detail: Altium Draftsman document options and templates; Allegro dimension environment parameters; KiCad dimension defaults in board setup.
- Found in: KiCad partial; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: kicad:pcbnew/dialogs/panel_setup_dimensions.cpp
- Was: SRV_OUT_079

### Angular dimensions
- ID: REQ_OUT_108
- Statement: ticad shall provide angular dimensions between two lines or edges.
- Detail: Altium Angular dimension in PCB and drawings; Allegro Dimension Environment angular; KiCad has no angular dimension.
- Found in: KiCad partial; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: kicad:pcbnew/pcb_dimension.h; https://www.altium.com/documentation/altium-designer/draftsman; https://www.altium.com/documentation/altium-designer/quicknav/draftsman-design-objects; kicad:pcbnew/tools/pcb_actions.cpp
- Was: SRV_OUT_065, SRV_BRD_134

### Radius and diameter dimensions
- ID: REQ_OUT_109
- Statement: ticad shall provide radius and diameter dimensions for arcs and circles.
- Detail: KiCad PCB_DIM_RADIAL and PCB_DIM_CENTER; Altium Radial and Diametral; Allegro radial and diameter.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/pcb_dimension.h
- Was: SRV_OUT_066

### Centre marks
- ID: REQ_OUT_110
- Statement: ticad shall place centre marks on arcs and circles.
- Detail: KiCad PCB_DIM_RADIAL and PCB_DIM_CENTER; Altium Radial and Diametral; Allegro radial and diameter.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/pcb_dimension.h; kicad:pcbnew/tools/pcb_actions.cpp
- Was: SRV_OUT_066, SRV_BRD_134

### Leaders
- ID: REQ_OUT_111
- Statement: ticad shall provide leaders that point to board objects.
- Detail: KiCad PCB_DIM_LEADER; Altium callouts linked to BOM items or the note list; Allegro leaders and balloons.
- Found in: KiCad partial; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/pcb_dimension.h; https://www.altium.com/documentation/altium-designer/draftsman; https://www.altium.com/documentation/altium-designer/quicknav/draftsman-design-objects
- Was: SRV_OUT_067

### Callouts to note numbers
- ID: REQ_OUT_112
- Statement: ticad shall let a callout reference a note number.
- Detail: Altium callouts linked to the note list with note flags; Allegro document notes; KiCad text boxes. Merged from the flagged notes referenced from callouts.
- Found in: KiCad partial; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: https://www.altium.com/documentation/altium-designer/draftsman; https://www.altium.com/documentation/altium-designer/quicknav/draftsman-design-objects; https://www.ema-eda.com/wp-content/uploads/2024/04/allegro-pcb-designer-manufacturing-option.pdf
- Was: SRV_OUT_067, SRV_OUT_072

### Callouts to BOM item numbers
- ID: REQ_OUT_113
- Statement: ticad shall let a callout reference a BOM item number.
- Detail: Altium callouts linked to BOM items from the drawing BOM table; Allegro balloons.
- Found in: KiCad partial; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: https://www.altium.com/documentation/altium-designer/draftsman; https://www.altium.com/documentation/altium-designer/quicknav/draftsman-design-objects; https://www.ema-eda.com/wp-content/uploads/2024/04/allegro-pcb-designer-manufacturing-option.pdf
- Was: SRV_OUT_067, SRV_OUT_074

### Ordinate dimensions
- ID: REQ_OUT_114
- Statement: ticad shall provide ordinate dimensions measured from a chosen datum along the X and Y axes.
- Detail: Altium ordinate dimension in PCB and drawings, attached to outline vertices; Allegro datum dimensioning; KiCad has none.
- Found in: KiCad no; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: https://altium.com/documentation/altium-designer/draftsman-ordinate-dimension; kicad:pcbnew/tools/pcb_actions.cpp
- Was: SRV_OUT_068, SRV_BRD_135

### Drawing sheet editor
- ID: REQ_OUT_115
- Statement: ticad shall provide an editor for user-defined drawing sheets with frame, zones, title block and logos.
- Detail: KiCad Drawing Sheet Editor (.kicad_wks) with text variables; Altium sheet templates (.DwsDot) and document templates (.DwfDot); Allegro format symbols and title blocks.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pagelayout_editor/; https://www.altium.com/documentation/altium-designer/draftsman; https://www.altium.com/documentation/altium-designer/quicknav/draftsman-design-objects
- Was: SRV_OUT_070

### Drawing sheet variable fields
- ID: REQ_OUT_116
- Statement: ticad shall resolve drawing sheet fields, including the project revision, from project and board variables.
- Detail: KiCad text variables in drawing sheets and the title block revision field; Altium sheet template parameters; Allegro documentation revisions. Merged from revision propagation to title blocks.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pagelayout_editor/; https://www.altium.com/documentation/altium-designer/draftsman; https://www.altium.com/documentation/altium-designer/quicknav/draftsman-design-objects; https://www.altium.com/documentation/altium-designer/tutorial/output-documentation-project-release
- Was: SRV_OUT_070, SRV_OUT_108

### Revision history block
- ID: REQ_OUT_117
- Statement: ticad shall fill a revision history block on drawing sheets from project revision data.
- Detail: Altium drawing revision table and title block parameters; Allegro documentation revisions (Cadence update PCB documentation revisions); KiCad uses text variables only.
- Found in: KiCad partial; Altium yes; OrCAD X unknown; Allegro X yes
- Priority: should
- Sources: https://www.eenewseurope.com/en/cadence-updates-allegro-with-pcb-documentation-revisions/
- Was: SRV_OUT_071

### Numbered note lists
- ID: REQ_OUT_118
- Statement: ticad shall provide numbered note lists on drawings.
- Detail: Altium Note and Note List; Allegro Documentation Editor document notes; KiCad text boxes.
- Found in: KiCad partial; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: https://www.altium.com/documentation/altium-designer/draftsman; https://www.altium.com/documentation/altium-designer/quicknav/draftsman-design-objects; https://www.ema-eda.com/wp-content/uploads/2024/04/allegro-pcb-designer-manufacturing-option.pdf
- Was: SRV_OUT_072

### Notes from templates
- ID: REQ_OUT_119
- Statement: ticad shall generate drawing notes from user-defined templates populated with board data such as material, thickness, finish and class.
- Detail: Altium note templates and note library; Allegro Documentation Editor note templates; KiCad uses text variables. Merged from reusable note templates and notes generated from board data.
- Found in: KiCad partial; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: https://www.ema-eda.com/wp-content/uploads/2024/04/allegro-pcb-designer-manufacturing-option.pdf; https://www.altium.com/documentation/altium-designer/draftsman; https://www.altium.com/documentation/altium-designer/quicknav/draftsman-design-objects
- Was: SRV_OUT_072, SRV_OUT_116

### Layer stack table
- ID: REQ_OUT_120
- Statement: ticad shall place a layer stack table listing layer name, type, material, thickness, Dk, Df, copper weight and finish on a drawing and update it automatically.
- Detail: KiCad Add Stackup Table (board graphic table); Altium Layer Stack Table and graphical Layer Stack Legend including drill and back-drill pairs; Allegro cross-section chart.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/tools/pcb_control.cpp; kicad:pcbnew/board_stackup_manager/board_stackup_reporter.cpp; https://www.altium.com/documentation/altium-designer/draftsman; https://www.altium.com/documentation/altium-designer/quicknav/draftsman-design-objects
- Was: SRV_OUT_073

### Parts list table
- ID: REQ_OUT_121
- Statement: ticad shall place a parts list table on a drawing from board data and the selected variant.
- Detail: Altium Draftsman BOM table; Allegro Documentation Editor parts list.
- Found in: KiCad no; Altium yes; OrCAD X unknown; Allegro X yes
- Priority: should
- Sources: https://www.altium.com/documentation/altium-designer/draftsman; https://www.altium.com/documentation/altium-designer/quicknav/draftsman-design-objects; https://www.ema-eda.com/wp-content/uploads/2024/04/allegro-pcb-designer-manufacturing-option.pdf
- Was: SRV_OUT_074

### User tables
- ID: REQ_OUT_122
- Statement: ticad shall provide tables with user-defined content.
- Detail: KiCad PCB tables (Draw Tables); Altium generic table and Transmission Line Table.
- Found in: KiCad yes; Altium yes; OrCAD X unknown; Allegro X partial
- Priority: should
- Sources: kicad:pcbnew/pcb_table.h; https://www.altium.com/documentation/altium-designer/draftsman; https://www.altium.com/documentation/altium-designer/quicknav/draftsman-design-objects
- Was: SRV_OUT_075

### Impedance tables on drawings
- ID: REQ_OUT_123
- Statement: ticad shall generate a transmission line impedance table on a drawing.
- Detail: KiCad PCB tables (Draw Tables); Altium generic table and Transmission Line Table.
- Found in: KiCad yes; Altium yes; OrCAD X unknown; Allegro X partial
- Priority: should
- Sources: kicad:pcbnew/pcb_table.h; https://www.altium.com/documentation/altium-designer/draftsman; https://www.altium.com/documentation/altium-designer/quicknav/draftsman-design-objects
- Was: SRV_OUT_075

### Drawing text and graphics
- ID: REQ_OUT_124
- Statement: ticad shall place text boxes, lines, shapes and images on drawings.
- Detail: KiCad text boxes, image import and DXF import; Altium DXF import and graphics in drawings.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: kicad:pcbnew/pcb_textbox.h; https://www.altium.com/documentation/altium-designer/draftsman; https://www.altium.com/documentation/altium-designer/quicknav/draftsman-design-objects
- Was: SRV_OUT_076

### DXF import into drawings
- ID: REQ_OUT_125
- Statement: ticad shall import DXF graphics into drawings.
- Detail: KiCad text boxes, image import and DXF import; Altium DXF import and graphics in drawings.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: kicad:pcbnew/pcb_textbox.h; https://www.altium.com/documentation/altium-designer/draftsman; https://www.altium.com/documentation/altium-designer/quicknav/draftsman-design-objects
- Was: SRV_OUT_076

### Barcodes and QR codes
- ID: REQ_OUT_126
- Statement: ticad shall place barcodes and QR codes whose content is fixed text or a variable such as serial number or revision.
- Detail: KiCad 10 Add Barcode; Altium uses fonts or scripts.
- Found in: KiCad yes; Altium partial; OrCAD X unknown; Allegro X unknown
- Priority: could
- Sources: kicad:pcbnew/pcb_barcode.h
- Was: SRV_OUT_077

### Drawing PDF export
- ID: REQ_OUT_127
- Statement: ticad shall export drawings to multi-page PDF files.
- Detail: Altium drawing export to PDF (DXF export not supported per Altium FAQ); Allegro Documentation Editor PDF and DXF; KiCad plots to PDF and DXF.
- Found in: KiCad yes; Altium partial; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: https://www.altium.com/documentation/altium-designer/draftsman; https://www.altium.com/documentation/altium-designer/quicknav/draftsman-design-objects
- Was: SRV_OUT_078

### Drawing DXF export
- ID: REQ_OUT_128
- Statement: ticad shall export drawings to DXF files.
- Detail: Altium drawing export to PDF (DXF export not supported per Altium FAQ); Allegro Documentation Editor PDF and DXF; KiCad plots to PDF and DXF.
- Found in: KiCad yes; Altium partial; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: https://www.altium.com/documentation/altium-designer/draftsman; https://www.altium.com/documentation/altium-designer/quicknav/draftsman-design-objects
- Was: SRV_OUT_078

### Drawing printing at scale
- ID: REQ_OUT_129
- Statement: ticad shall print drawings at a user-selected scale.
- Detail: Altium drawing export to PDF (DXF export not supported per Altium FAQ); Allegro Documentation Editor PDF and DXF; KiCad plots to PDF and DXF.
- Found in: KiCad yes; Altium partial; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: https://www.altium.com/documentation/altium-designer/draftsman; https://www.altium.com/documentation/altium-designer/quicknav/draftsman-design-objects
- Was: SRV_OUT_078

## Panelization

### Panel definition
- ID: REQ_OUT_130
- Statement: ticad shall build a manufacturing panel from one or more boards placed as step-and-repeat instances with user-defined spacing, rotation and mirroring.
- Detail: Altium Embedded Board Array (rows, columns, spacing, multiple different boards); Allegro Panel Editor in the Manufacturing Option, driven by IPC-2581 data; KiCad has no native panelization.
- Found in: KiCad no; Altium yes; OrCAD X unknown; Allegro X yes
- Priority: should
- Sources: https://www.altium.com/documentation/altium-designer/board-panelization; https://www.ema-eda.com/wp-content/uploads/2024/04/allegro-pcb-designer-manufacturing-option.pdf
- Was: SRV_OUT_080

### Linked panel updates
- ID: REQ_OUT_131
- Statement: ticad shall update panel instances from their source board when the source board changes.
- Detail: Altium Embedded Board Array refreshes from the source on reopen.
- Found in: KiCad no; Altium yes; OrCAD X unknown; Allegro X partial
- Priority: should
- Sources: https://www.altium.com/documentation/altium-designer/board-panelization
- Was: SRV_OUT_081

### Panel rails and frame
- ID: REQ_OUT_132
- Statement: ticad shall add rails of user-defined width on the sides of a panel that the user selects.
- Detail: Altium manual panel outline; Allegro Panel Editor panel definition.
- Found in: KiCad no; Altium partial; OrCAD X unknown; Allegro X yes
- Priority: should
- Sources: https://www.altium.com/documentation/altium-designer/board-panelization; https://www.ema-eda.com/wp-content/uploads/2024/04/allegro-pcb-designer-manufacturing-option.pdf
- Was: SRV_OUT_082

### Breakaway tabs and mouse bites
- ID: REQ_OUT_133
- Statement: ticad shall generate breakaway tabs with perforation holes of user-defined tab width, hole size and pitch.
- Detail: Altium mouse bites as rows of unplated pads placed manually; Allegro Panel Editor.
- Found in: KiCad no; Altium partial; OrCAD X unknown; Allegro X yes
- Priority: should
- Sources: https://resources.altium.com/p/mouse-bites-and-v-scores-how-depanelize-pcbs
- Was: SRV_OUT_083

### V-score lines
- ID: REQ_OUT_134
- Statement: ticad shall define edge-to-edge V-score lines with depth and angle annotations.
- Detail: Altium V-score lines on mechanical layers; Allegro Panel Editor.
- Found in: KiCad no; Altium partial; OrCAD X unknown; Allegro X yes
- Priority: should
- Sources: https://resources.altium.com/p/mouse-bites-and-v-scores-how-depanelize-pcbs
- Was: SRV_OUT_084

### V-score output layer
- ID: REQ_OUT_135
- Statement: ticad shall write V-score lines on a dedicated output layer.
- Detail: Altium V-score lines on mechanical layers; Allegro Panel Editor.
- Found in: KiCad no; Altium partial; OrCAD X unknown; Allegro X yes
- Priority: should
- Sources: https://resources.altium.com/p/mouse-bites-and-v-scores-how-depanelize-pcbs
- Was: SRV_OUT_084

### Panel router path
- ID: REQ_OUT_136
- Statement: ticad shall generate the routing channel and mill path between boards for a user-defined tool diameter.
- Detail: Allegro NC route for panels; Altium is manual.
- Found in: KiCad no; Altium partial; OrCAD X unknown; Allegro X yes
- Priority: could
- Sources: https://www.ema-eda.com/wp-content/uploads/2024/04/allegro-pcb-designer-manufacturing-option.pdf
- Was: SRV_OUT_085

### Panel fiducials
- ID: REQ_OUT_137
- Statement: ticad shall place global fiducials on panel rails at user-defined positions.
- Detail: Allegro Panel Editor; Altium manual placement on the panel.
- Found in: KiCad no; Altium partial; OrCAD X unknown; Allegro X yes
- Priority: should
- Sources: https://www.ema-eda.com/wp-content/uploads/2024/04/allegro-pcb-designer-manufacturing-option.pdf
- Was: SRV_OUT_086

### Panel tooling holes
- ID: REQ_OUT_138
- Statement: ticad shall place tooling holes on panel rails at user-defined positions.
- Detail: Allegro Panel Editor; Altium manual placement on the panel.
- Found in: KiCad no; Altium partial; OrCAD X unknown; Allegro X yes
- Priority: should
- Sources: https://www.ema-eda.com/wp-content/uploads/2024/04/allegro-pcb-designer-manufacturing-option.pdf
- Was: SRV_OUT_086

### Panel labels
- ID: REQ_OUT_139
- Statement: ticad shall add panel labels with date and serial fields to a panel.
- Detail: Allegro Panel Editor documentation; Altium manual coupons.
- Found in: KiCad no; Altium partial; OrCAD X unknown; Allegro X partial
- Priority: could
- Sources: https://www.ema-eda.com/wp-content/uploads/2024/04/allegro-pcb-designer-manufacturing-option.pdf
- Was: SRV_OUT_087

### Impedance test coupons
- ID: REQ_OUT_140
- Statement: ticad shall add impedance test coupons to a panel.
- Detail: Allegro Panel Editor documentation; Altium manual coupons.
- Found in: KiCad no; Altium partial; OrCAD X unknown; Allegro X partial
- Priority: could
- Sources: https://www.ema-eda.com/wp-content/uploads/2024/04/allegro-pcb-designer-manufacturing-option.pdf
- Was: SRV_OUT_087

### Panel design rule check
- ID: REQ_OUT_141
- Statement: ticad shall check the clearance of panel spacing, tabs and score lines to components and copper.
- Detail: Altium runs DRC on the panel document; Allegro DFM checks.
- Found in: KiCad no; Altium partial; OrCAD X unknown; Allegro X partial
- Priority: should
- Sources: https://www.altium.com/documentation/altium-designer/board-panelization
- Was: SRV_OUT_088

### Panel outputs
- ID: REQ_OUT_142
- Statement: ticad shall generate Gerber, drill, ODB++, IPC-2581 and placement outputs for a panel, with per-instance reference designators in placement files.
- Detail: Altium panel PCB generates its own outputs; Allegro Panel Editor panel data.
- Found in: KiCad no; Altium yes; OrCAD X unknown; Allegro X yes
- Priority: should
- Sources: https://www.altium.com/documentation/altium-designer/board-panelization
- Was: SRV_OUT_089

### Panel fabrication drawing
- ID: REQ_OUT_143
- Statement: ticad shall produce a panel fabrication drawing with array dimensions, rails, tabs and score annotations.
- Detail: Altium panel fabrication drawing; Allegro Panel Editor documentation.
- Found in: KiCad no; Altium yes; OrCAD X unknown; Allegro X yes
- Priority: should
- Sources: https://resources.altium.com/p/how-create-pcb-panel-fabrication-drawing-draftsman
- Was: SRV_OUT_090

## Output management and automation

### Output job definitions
- ID: REQ_OUT_144
- Statement: ticad shall let the user define an output job as a named, ordered list of output generators, each with its own variant, data source and parameters.
- Detail: Altium OutJob with output categories; KiCad jobsets; OrCAD X batch manufacturing generator and Export to Manufacturing; Allegro Export to Manufacturing. Merged from per-output data source and parameter selection.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:common/jobs/jobset.h; https://altium.com/documentation/altium-designer/preparing-manufacturing-data-with-output-jobs; https://resources.pcb.cadence.com/home/unlocking-new-features-in-orcad-x-presto-a-pcb-layout-recap-faq; https://www.ema-eda.com/how-to-page/how-to-export-a-manufacturing-package-in-orcad/
- Was: SRV_OUT_091, SRV_OUT_093

### Output job text storage
- ID: REQ_OUT_145
- Statement: ticad shall store output job definitions as human-readable text files in the project.
- Detail: KiCad .kicad_jobset JSON; Altium .OutJob text. Merged from the storage of output jobs in the project and their readable, versionable form.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:common/jobs/jobset.h; kicad:common/jobs/jobset.cpp; https://altium.com/documentation/altium-designer/preparing-manufacturing-data-with-output-jobs
- Was: SRV_OUT_091, SRV_OUT_105

### Output job import
- ID: REQ_OUT_146
- Statement: ticad shall import an output job definition from another project.
- Detail: KiCad .kicad_jobset JSON; Altium .OutJob text. Merged from reuse of output jobs across projects and their import between projects.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: kicad:common/jobs/jobset.cpp; https://altium.com/documentation/altium-designer/preparing-manufacturing-data-with-output-jobs
- Was: SRV_OUT_091, SRV_OUT_105

### Output path and name templates
- ID: REQ_OUT_147
- Statement: ticad shall build output paths and file names from a user-defined template using the project name, revision, variant, date, layer and board title.
- Detail: KiCad text variables in output paths; Altium output path templates with parameters; Allegro names files by film. Merged from the file naming template and the path and name variables.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:common/jobs/job.h; kicad:pcbnew/pcb_plot_params.h; kicad:pcbnew/dialogs/dialog_plot.cpp; kicad:common/plotters/; https://altium.com/documentation/altium-designer/preparing-manufacturing-data-with-output-jobs
- Was: SRV_OUT_009, SRV_OUT_094, SRV_OUT_108

### Output folder destination
- ID: REQ_OUT_148
- Statement: ticad shall write output job results into folders whose paths come from user-defined templates.
- Detail: Altium Output Containers (PDF, Folder Structure, Video; output path templates); KiCad jobset outputs (folder, archive); OrCAD X Export to Manufacturing archive.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:common/jobs/jobs_output_folder.h; https://altium.com/documentation/altium-designer/preparing-manufacturing-data-with-output-jobs
- Was: SRV_OUT_092

### Output zip archive
- ID: REQ_OUT_149
- Statement: ticad shall write output job results, including fabrication, assembly and drawing outputs, into a single zip archive.
- Detail: OrCAD X Export to Manufacturing zips outputs; Altium release package; KiCad jobset archive output. Merged from bundling the manufacturing deliverables into a single package.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:common/jobs/jobs_output_archive.h; https://resources.pcb.cadence.com/home/unlocking-new-features-in-orcad-x-presto-a-pcb-layout-recap-faq; https://www.ema-eda.com/how-to-page/how-to-export-a-manufacturing-package-in-orcad/
- Was: SRV_OUT_092, SRV_OUT_110

### Combined PDF destination
- ID: REQ_OUT_150
- Statement: ticad shall combine PDF outputs of an output job into one PDF file.
- Detail: Altium Output Containers (PDF container for combined PDFs).
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: https://altium.com/documentation/altium-designer/preparing-manufacturing-data-with-output-jobs
- Was: SRV_OUT_092

### Package manifest with checksums
- ID: REQ_OUT_151
- Statement: ticad shall write a manifest with a checksum for each file into a manufacturing package.
- Detail: Gerber X2 writes an .MD5 attribute per file; OrCAD X Export to Manufacturing zips outputs with a readme; Altium release package.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:common/jobs/jobs_output_archive.h; https://resources.pcb.cadence.com/home/unlocking-new-features-in-orcad-x-presto-a-pcb-layout-recap-faq; https://www.ema-eda.com/how-to-page/how-to-export-a-manufacturing-package-in-orcad/
- Was: SRV_OUT_110

### Single-action batch generation
- ID: REQ_OUT_152
- Statement: ticad shall generate all outputs of an output job in one user action.
- Detail: Altium Generate content per container; KiCad Jobsets Generate All Outputs with status; OrCAD X Presto batch.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:common/jobs/jobset.h; https://altium.com/documentation/altium-designer/preparing-manufacturing-data-with-output-jobs
- Was: SRV_OUT_095

### Per-output generation status
- ID: REQ_OUT_153
- Statement: ticad shall report success or failure for each output of an output job.
- Detail: Altium Generate content per container; KiCad Jobsets Generate All Outputs with status; OrCAD X Presto batch.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:common/jobs/jobset.h; https://altium.com/documentation/altium-designer/preparing-manufacturing-data-with-output-jobs
- Was: SRV_OUT_095

### Command-line exports
- ID: REQ_OUT_154
- Statement: ticad shall run each individual export from the command line without the graphical interface.
- Detail: KiCad `kicad-cli pcb export gerbers|drill|pos|odb|ipc2581|ipcd356|gencad|dxf|svg|pdf|3d|stats`, `kicad-cli pcb render` and `kicad-cli jobset run`; Allegro batch via scripts and command-line utilities; Altium generation is GUI or Altium 365 server based.
- Found in: KiCad partial; Altium partial; OrCAD X partial; Allegro X partial
- Priority: must
- Sources: kicad:kicad/cli/; kicad:kicad/cli/command_jobset_run.cpp
- Was: SRV_OUT_096

### Command-line output jobs
- ID: REQ_OUT_155
- Statement: ticad shall run a whole output job from the command line without the graphical interface.
- Detail: KiCad `kicad-cli pcb export gerbers|drill|pos|odb|ipc2581|ipcd356|gencad|dxf|svg|pdf|3d|stats`, `kicad-cli pcb render` and `kicad-cli jobset run`; Allegro batch via scripts and command-line utilities; Altium generation is GUI or Altium 365 server based.
- Found in: KiCad partial; Altium partial; OrCAD X partial; Allegro X partial
- Priority: must
- Sources: kicad:kicad/cli/; kicad:kicad/cli/command_jobset_run.cpp
- Was: SRV_OUT_096

### DRC validation step
- ID: REQ_OUT_156
- Statement: ticad shall run DRC as a validation step of an output job.
- Detail: Altium Validation Outputs (Design Rules Check, Electrical Rules Check, Differences Report, Footprint Comparison) with HTML reports; KiCad DRC job in jobsets with fail on error; Allegro DFM checker.
- Found in: KiCad yes; Altium yes; OrCAD X unknown; Allegro X partial
- Priority: must
- Sources: kicad:common/jobs/job_pcb_drc.h; https://altium.com/documentation/altium-designer/preparing-manufacturing-data-with-output-jobs
- Was: SRV_OUT_097

### Netlist consistency validation step
- ID: REQ_OUT_157
- Statement: ticad shall check consistency between the board and the netlist as a validation step of an output job.
- Detail: Altium Validation Outputs (Design Rules Check, Electrical Rules Check, Differences Report, Footprint Comparison) with HTML reports; KiCad DRC job in jobsets with fail on error; Allegro DFM checker.
- Found in: KiCad yes; Altium yes; OrCAD X unknown; Allegro X partial
- Priority: must
- Sources: kicad:common/jobs/job_pcb_drc.h; https://altium.com/documentation/altium-designer/preparing-manufacturing-data-with-output-jobs
- Was: SRV_OUT_097

### Outputs-up-to-date validation step
- ID: REQ_OUT_158
- Statement: ticad shall check that outputs are newer than the design as a validation step of an output job.
- Detail: Altium Validation Outputs (Design Rules Check, Electrical Rules Check, Differences Report, Footprint Comparison) with HTML reports; KiCad DRC job in jobsets with fail on error; Allegro DFM checker.
- Found in: KiCad yes; Altium yes; OrCAD X unknown; Allegro X partial
- Priority: must
- Sources: kicad:common/jobs/job_pcb_drc.h; https://altium.com/documentation/altium-designer/preparing-manufacturing-data-with-output-jobs
- Was: SRV_OUT_097

### Generation stop on validation failure
- ID: REQ_OUT_159
- Statement: ticad shall stop output generation and release when a validation step of an output job fails.
- Detail: KiCad DRC job with fail on error; Altium Project Releaser validates before release. Merged from the release validation stage.
- Found in: KiCad yes; Altium yes; OrCAD X partial; Allegro X partial
- Priority: must
- Sources: kicad:common/jobs/job_pcb_drc.h; https://altium.com/documentation/altium-designer/preparing-manufacturing-data-with-output-jobs; https://www.altium.com/documentation/altium-designer/tutorial/output-documentation-project-release
- Was: SRV_OUT_097, SRV_OUT_106

### Custom copy step
- ID: REQ_OUT_160
- Statement: ticad shall copy files as a step of an output job.
- Detail: KiCad special jobs Copy files and Execute command; Altium scripts in OutJob with limits.
- Found in: KiCad yes; Altium partial; OrCAD X unknown; Allegro X partial
- Priority: should
- Sources: kicad:common/jobs/job_special_copyfiles.h; kicad:common/jobs/job_special_execute.h
- Was: SRV_OUT_098

### Custom command step
- ID: REQ_OUT_161
- Statement: ticad shall run an external command with project variables as a step of an output job.
- Detail: KiCad special jobs Copy files and Execute command; Altium scripts in OutJob with limits.
- Found in: KiCad yes; Altium partial; OrCAD X unknown; Allegro X partial
- Priority: should
- Sources: kicad:common/jobs/job_special_copyfiles.h; kicad:common/jobs/job_special_execute.h
- Was: SRV_OUT_098

### Board output settings in jobs
- ID: REQ_OUT_162
- Statement: ticad shall let an output job use the output settings stored with the board.
- Detail: KiCad m_useBoardPlotParams.
- Found in: KiCad yes; Altium yes; OrCAD X unknown; Allegro X yes
- Priority: should
- Sources: kicad:common/jobs/job_export_pcb_gerbers.h
- Was: SRV_OUT_099

### Per-job setting override
- ID: REQ_OUT_163
- Statement: ticad shall let an output job override the output settings stored with the board.
- Detail: KiCad m_useBoardPlotParams.
- Found in: KiCad yes; Altium yes; OrCAD X unknown; Allegro X yes
- Priority: should
- Sources: kicad:common/jobs/job_export_pcb_gerbers.h
- Was: SRV_OUT_099

### Fabrication data viewer
- ID: REQ_OUT_164
- Statement: ticad shall display Gerber (X1, X2 and X3), Excellon and job files with a visibility toggle for each layer.
- Detail: KiCad GerbView (open files, zip, job file; sketch, XOR and opacity modes; D-code list; flip); Altium CAMtastic; Allegro and OrCAD X load artwork through File, Import, Artwork.
- Found in: KiCad yes; Altium yes; OrCAD X partial; Allegro X partial
- Priority: must
- Sources: kicad:gerbview/; kicad:gerbview/tools/gerbview_actions.cpp
- Was: SRV_OUT_100

### Viewer measurement
- ID: REQ_OUT_165
- Statement: ticad shall measure distances between points in the fabrication data viewer.
- Detail: KiCad GerbView (open files, zip, job file; sketch, XOR and opacity modes; D-code list; flip); Altium CAMtastic; Allegro and OrCAD X load artwork through File, Import, Artwork.
- Found in: KiCad yes; Altium yes; OrCAD X partial; Allegro X partial
- Priority: must
- Sources: kicad:gerbview/; kicad:gerbview/tools/gerbview_actions.cpp
- Was: SRV_OUT_100

### Viewer display modes
- ID: REQ_OUT_166
- Statement: ticad shall display fabrication data in sketch, exclusive-or and opacity modes.
- Detail: KiCad GerbView (open files, zip, job file; sketch, XOR and opacity modes; D-code list; flip); Altium CAMtastic; Allegro and OrCAD X load artwork through File, Import, Artwork.
- Found in: KiCad yes; Altium yes; OrCAD X partial; Allegro X partial
- Priority: must
- Sources: kicad:gerbview/; kicad:gerbview/tools/gerbview_actions.cpp
- Was: SRV_OUT_100

### Viewer attribute highlighting
- ID: REQ_OUT_167
- Statement: ticad shall show and highlight the net, component, pin, aperture function and D-code attributes of X2 and X3 objects in the fabrication data viewer.
- Detail: KiCad GerbView Highlight Net, Component, Attribute and D-code.
- Found in: KiCad yes; Altium partial; OrCAD X unknown; Allegro X unknown
- Priority: should
- Sources: kicad:gerbview/tools/gerbview_actions.cpp
- Was: SRV_OUT_101

### Output comparison with the board
- ID: REQ_OUT_168
- Statement: ticad shall compare generated fabrication data against the board and report the differences.
- Detail: Altium CAMtastic netlist compare and Altium 365 Gerber compare; Allegro artwork compare and IPC-2581 compare are unverified.
- Found in: KiCad no; Altium yes; OrCAD X unknown; Allegro X unknown
- Priority: should
- Sources: https://altium.com/documentation/altium-designer/preparing-manufacturing-data-with-output-jobs
- Was: SRV_OUT_102

### Release comparison
- ID: REQ_OUT_169
- Statement: ticad shall compare two releases of the design and their outputs and write a change report.
- Detail: Altium 365 compare; Allegro design compare. Merged from the comparison of generated data with a previous release and the release comparison.
- Found in: KiCad no; Altium yes; OrCAD X unknown; Allegro X partial
- Priority: should
- Sources: https://altium.com/documentation/altium-designer/preparing-manufacturing-data-with-output-jobs; https://www.altium.com/documentation/altium-designer/tutorial/output-documentation-project-release
- Was: SRV_OUT_102, SRV_OUT_111

### Output preview
- ID: REQ_OUT_170
- Statement: ticad shall preview each output before the user writes it.
- Detail: Altium preview in output job and PDF; KiCad has no preview in the plot dialog and shows GerbView afterwards; Allegro artwork preview.
- Found in: KiCad partial; Altium yes; OrCAD X partial; Allegro X partial
- Priority: should
- Sources: https://altium.com/documentation/altium-designer/preparing-manufacturing-data-with-output-jobs
- Was: SRV_OUT_103

### Stale output detection
- ID: REQ_OUT_171
- Statement: ticad shall flag generated outputs that are older than the design as stale.
- Detail: Altium Project Releaser and output status; KiCad has none.
- Found in: KiCad no; Altium yes; OrCAD X unknown; Allegro X unknown
- Priority: should
- Sources: https://www.altium.com/documentation/altium-designer/tutorial/output-documentation-project-release
- Was: SRV_OUT_104

## Release and archiving

### Release output generation
- ID: REQ_OUT_172
- Statement: ticad shall generate all configured outputs of a release into a clean output folder.
- Detail: Altium Project Releaser (prepare, validate, review, release; to a workspace with revision); Allegro X Pulse and EDM release flows; KiCad has none beyond jobsets.
- Found in: KiCad no; Altium yes; OrCAD X partial; Allegro X partial
- Priority: should
- Sources: https://www.altium.com/documentation/altium-designer/tutorial/output-documentation-project-release; https://resources.altium.com/p/project-releaser
- Was: SRV_OUT_106

### Numbered release freeze
- ID: REQ_OUT_173
- Statement: ticad shall freeze the generated outputs of a release under a release number.
- Detail: Altium Project Releaser (prepare, validate, review, release; to a workspace with revision); Allegro X Pulse and EDM release flows; KiCad has none beyond jobsets.
- Found in: KiCad no; Altium yes; OrCAD X partial; Allegro X partial
- Priority: should
- Sources: https://www.altium.com/documentation/altium-designer/tutorial/output-documentation-project-release; https://resources.altium.com/p/project-releaser
- Was: SRV_OUT_106

### Release working copy check
- ID: REQ_OUT_174
- Statement: ticad shall warn the user when a release starts while the design has unsaved or uncommitted changes.
- Detail: Altium Project Releaser checks version control state and can refuse the release.
- Found in: KiCad no; Altium yes; OrCAD X unknown; Allegro X unknown
- Priority: should
- Sources: https://www.altium.com/documentation/altium-designer/tutorial/output-documentation-project-release
- Was: SRV_OUT_107

### Project revision identifier
- ID: REQ_OUT_175
- Statement: ticad shall store a revision identifier for the project.
- Detail: KiCad revision field in the title block used in Gerber .ProjectId; Altium revision schemes and lifecycles; Allegro documentation revisions.
- Found in: KiCad partial; Altium yes; OrCAD X partial; Allegro X yes
- Priority: must
- Sources: kicad:common/plotters/GERBER_plotter.cpp; https://www.altium.com/documentation/altium-designer/tutorial/output-documentation-project-release
- Was: SRV_OUT_108

### Revision in output metadata
- ID: REQ_OUT_176
- Statement: ticad shall write the project revision into the file attributes and metadata of outputs.
- Detail: KiCad revision field in the title block used in Gerber .ProjectId; Altium revision schemes and lifecycles; Allegro documentation revisions.
- Found in: KiCad partial; Altium yes; OrCAD X partial; Allegro X yes
- Priority: must
- Sources: kicad:common/plotters/GERBER_plotter.cpp; https://www.altium.com/documentation/altium-designer/tutorial/output-documentation-project-release
- Was: SRV_OUT_108

### Project archive
- ID: REQ_OUT_177
- Statement: ticad shall archive the project with its footprints, 3D models, drawing sheets and settings into one file.
- Detail: KiCad File, Archive Project; Altium Project Packager; Allegro and OrCAD X archive design.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: https://docs.kicad.org; https://www.altium.com/documentation/altium-designer
- Was: SRV_OUT_109

### Read-only reviewer viewer
- ID: REQ_OUT_178
- Statement: ticad shall provide a read-only viewer for released outputs and documentation.
- Detail: Cadence Manufacturing Documentation Viewer and Allegro Free Viewer; Altium Viewer and the Altium 365 web viewer; KiCad itself is free.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: could
- Sources: https://www.ema-eda.com/wp-content/uploads/2024/04/allegro-pcb-designer-manufacturing-option.pdf
- Was: SRV_OUT_112

## Manufacturing interfaces

### Layer stack report
- ID: REQ_OUT_179
- Statement: ticad shall export a layer stack report listing layers, materials, thicknesses, Dk, Df, copper weights, finish and impedance requirements as text and CSV.
- Detail: KiCad board_stackup_reporter; Altium Layer Stack Manager report and export; Allegro cross-section export.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/board_stackup_manager/board_stackup_reporter.cpp
- Was: SRV_OUT_113

### Controlled impedance report
- ID: REQ_OUT_180
- Statement: ticad shall report controlled-impedance requirements for each layer, with target, geometry, reference planes and tolerance.
- Detail: Altium Impedance Profiles and Transmission Line Table in drawings; Allegro cross-section with impedance; KiCad has no impedance table output.
- Found in: KiCad no; Altium yes; OrCAD X partial; Allegro X yes
- Priority: should
- Sources: https://www.altium.com/documentation/altium-designer/draftsman; https://www.altium.com/documentation/altium-designer/quicknav/draftsman-design-objects
- Was: SRV_OUT_114

### Board fabrication parameters
- ID: REQ_OUT_181
- Statement: ticad shall store finish, mask colour, legend colour, edge plating, castellation, press-fit and edge connector bevel parameters with the board.
- Detail: KiCad Board Setup Board Finish panel (copper finish, edge plating, castellated pads, edge connector); data in .gbrjob.
- Found in: KiCad yes; Altium partial; OrCAD X partial; Allegro X partial
- Priority: must
- Sources: kicad:pcbnew/board_stackup_manager/panel_board_finish.cpp; kicad:pcbnew/exporters/gerber_jobfile_writer.cpp
- Was: SRV_OUT_115

### Fabrication parameters in outputs
- ID: REQ_OUT_182
- Statement: ticad shall write the board fabrication parameters into the Gerber job file, IPC-2581 and ODB++ outputs.
- Detail: KiCad Board Setup Board Finish panel (copper finish, edge plating, castellated pads, edge connector); data in .gbrjob.
- Found in: KiCad yes; Altium partial; OrCAD X partial; Allegro X partial
- Priority: must
- Sources: kicad:pcbnew/board_stackup_manager/panel_board_finish.cpp; kicad:pcbnew/exporters/gerber_jobfile_writer.cpp
- Was: SRV_OUT_115

### Fabrication parameters on drawings
- ID: REQ_OUT_183
- Statement: ticad shall show the board fabrication parameters on drawings.
- Detail: KiCad Board Setup Board Finish panel (copper finish, edge plating, castellated pads, edge connector); data in .gbrjob.
- Found in: KiCad yes; Altium partial; OrCAD X partial; Allegro X partial
- Priority: must
- Sources: kicad:pcbnew/board_stackup_manager/panel_board_finish.cpp; kicad:pcbnew/exporters/gerber_jobfile_writer.cpp
- Was: SRV_OUT_115

### Output presets
- ID: REQ_OUT_184
- Statement: ticad shall save output settings, including formats, extensions and column layouts, as user-defined presets.
- Detail: Altium OutJob templates; KiCad jobsets and plot presets; Cadence film templates. Merged with BOM and placement preset storage.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:common/jobs/jobset.h; https://altium.com/documentation/altium-designer/preparing-manufacturing-data-with-output-jobs; https://www.altium.com/documentation/altium-designer/preparing-for-manufacture/output-jobs/assembly-data
- Was: SRV_OUT_047, SRV_OUT_117

### No built-in manufacturer presets
- ID: REQ_OUT_185
- Statement: ticad shall not include built-in output presets for specific manufacturers.
- Detail: Altium OutJob templates; KiCad jobsets and plot presets; Cadence film templates. Merged with BOM and placement preset storage.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:common/jobs/jobset.h; https://altium.com/documentation/altium-designer/preparing-manufacturing-data-with-output-jobs; https://www.altium.com/documentation/altium-designer/preparing-for-manufacture/output-jobs/assembly-data
- Was: SRV_OUT_047, SRV_OUT_117

### Manufacturer rule set import
- ID: REQ_OUT_186
- Statement: ticad shall import manufacturer capability rule sets covering minimum track width, spacing, drill size and annular ring as design rules.
- Detail: KiCad imports rules through board setup import; Allegro DFM Checker rule sets; Altium design rule import.
- Found in: KiCad partial; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: https://www.ema-eda.com/wp-content/uploads/2024/04/allegro-pcb-designer-manufacturing-option.pdf
- Was: SRV_OUT_118

### DFM check on output data
- ID: REQ_OUT_187
- Statement: ticad shall run a DFM check on output data.
- Detail: Allegro DFM Checker (IPC-2581 based); Altium DRC report import; KiCad has none.
- Found in: KiCad no; Altium partial; OrCAD X partial; Allegro X yes
- Priority: could
- Sources: https://www.ema-eda.com/wp-content/uploads/2024/04/allegro-pcb-designer-manufacturing-option.pdf
- Was: SRV_OUT_119

### DFM findings import
- ID: REQ_OUT_188
- Statement: ticad shall import DFM findings as navigable markers.
- Detail: Allegro DFM Checker (IPC-2581 based); Altium DRC report import; KiCad has none.
- Found in: KiCad no; Altium partial; OrCAD X partial; Allegro X yes
- Priority: could
- Sources: https://www.ema-eda.com/wp-content/uploads/2024/04/allegro-pcb-designer-manufacturing-option.pdf
- Was: SRV_OUT_119

### DFM findings export
- ID: REQ_OUT_189
- Statement: ticad shall export DFM findings as navigable markers.
- Detail: Allegro DFM Checker (IPC-2581 based); Altium DRC report import; KiCad has none.
- Found in: KiCad no; Altium partial; OrCAD X partial; Allegro X yes
- Priority: could
- Sources: https://www.ema-eda.com/wp-content/uploads/2024/04/allegro-pcb-designer-manufacturing-option.pdf
- Was: SRV_OUT_119

### Mechanical model export
- ID: REQ_OUT_190
- Statement: ticad shall export 3D mechanical models of the board in STEP, GLB, BREP, XAO, PLY, STL and IDF formats.
- Detail: KiCad Export STEP, GLB, BREP, XAO, PLY, STL and IDFv3; Altium STEP export; Allegro STEP and IDX export. Covered in detail by the 3D area.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:common/jobs/job_export_pcb_3d.h; kicad:pcbnew/exporters/export_idf.cpp
- Was: SRV_OUT_120

