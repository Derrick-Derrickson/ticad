Outputs, documentation and release
==================================

.. needtable::
   :filter: area == 'OUT'
   :columns: id, title, priority, kicad, altium, orcad, allegro
   :style: table
   :sort: id

Gerber fabrication data
-----------------------

.. req:: Gerber layer output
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

   ticad shall export each copper, solder mask, paste, legend, board outline and documentation layer as an extended Gerber (RS-274X) file with embedded apertures.

   KiCad Plot dialog (format Gerber) and 'kicad-cli pcb export gerbers'; Altium Gerber Setup; Allegro and OrCAD X Artwork Control Form driven by film records. OrCAD X also offers a batch manufacturing generator.

   Surveyed as: SRV_OUT_001.

   Sources:

   - kicad:pcbnew/pcb_plot_params.h
   - kicad:pcbnew/dialogs/dialog_plot.cpp
   - kicad:common/plotters/
   - kicad:common/plotters/GERBER_plotter.cpp
   - kicad:kicad/cli/command_pcb_export_gerbers.cpp
   - https://altium.com/documentation/altium-designer/preparing-manufacturing-data-with-output-jobs
   - https://resources.pcb.cadence.com/home/unlocking-new-features-in-orcad-x-presto-a-pcb-layout-recap-faq
   - https://www.ema-eda.com/how-to-page/how-to-export-a-manufacturing-package-in-orcad/
   - https://community.cadence.com/cadence_technology_forums/pcb-design/f/allegro-x-pcb-editor/50816/understanding-pcb-artwork-data

.. req:: Gerber X2 file and aperture attributes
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

   ticad shall write Gerber X2 file attributes and aperture attributes when the user enables X2 output.

   KiCad option Use extended X2 format writes %TF and %TA attributes; Altium Gerber X2 generator writes X2 with stack and pad and via functions. Attributes include .FileFunction, .FilePolarity, .Part, .SameCoordinates, .GenerationSoftware, .CreationDate, .ProjectId, .MD5 and .AperFunction values such as ViaPad and SMDPad; Allegro support is not confirmed publicly.

   Surveyed as: SRV_OUT_002.

   Sources:

   - kicad:common/plotters/GERBER_plotter.cpp
   - kicad:common/jobs/job_export_pcb_gerbers.h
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

   ticad shall write net, pin and component object attributes into copper Gerber layers when the user enables netlist attributes.

   KiCad option Include netlist attributes; KiCad GerbView can highlight by net, component or attribute from these. Altium X2 includes net information.

   Surveyed as: SRV_OUT_003.

   Sources:

   - kicad:pcbnew/pcb_plot_params.h
   - kicad:pcbnew/dialogs/dialog_plot.cpp
   - kicad:common/plotters/
   - kicad:gerbview/X2_gerber_attributes.cpp
   - https://techdocs.altium.com/display/ADOH1/Gerber+X2+Support

.. req:: Gerber X3 component layers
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

   ticad shall export a Gerber X3 component file for each board side carrying component reference, location, rotation, footprint, value, manufacturer part data and pin positions.

   KiCad position file in Gerber format writes X3 placement files with .CRot, .CMfr, .CMPN, .CFtp and ComponentPin flashes.

   Surveyed as: SRV_OUT_004.

   Sources:

   - kicad:pcbnew/exporters/gerber_placefile_writer.cpp
   - kicad:common/jobs/job_export_pcb_pos.h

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

   ticad shall write a Gerber job file in JSON listing every generated file with its function and polarity, and the board size, layer count, finish, layer stack and design rule summary.

   KiCad Generate Gerber job file writes a .gbrjob JSON file that KiCad GerbView opens.

   Surveyed as: SRV_OUT_005.

   Sources:

   - kicad:pcbnew/exporters/gerber_jobfile_writer.cpp
   - kicad:gerbview/job_file_reader.cpp

.. req:: Gerber units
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

   ticad shall write Gerber files in the unit, millimetre or inch, selected by the user.

   KiCad Gerber precision 4.5 or 4.6 mm; Altium Gerber Setup units and format (2:3 to 2:5 inch, 4:2 to 4:4 mm); Allegro Artwork Control Form General Parameters set integer and decimal places.

   Surveyed as: SRV_OUT_006.

   Sources:

   - kicad:common/jobs/job_export_pcb_gerbers.h
   - https://community.cadence.com/cadence_technology_forums/pcb-design/f/allegro-x-pcb-editor/51975/gerber-parameters---decimal-places-not-up-to-ucamco-standard

.. req:: Gerber coordinate precision
   :id: REQ_OUT_007
   :status: proposed
   :priority: must
   :area: OUT
   :subarea: Gerber fabrication data
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall write Gerber coordinates with the number of integer and decimal digits selected by the user, defaulting to the 4.6 format in millimetres.

   KiCad Gerber precision 4.5 or 4.6 mm; Altium Gerber Setup units and format (2:3 to 2:5 inch, 4:2 to 4:4 mm); Allegro Artwork Control Form General Parameters set integer and decimal places.

   Surveyed as: SRV_OUT_006.

   Sources:

   - kicad:common/jobs/job_export_pcb_gerbers.h
   - https://community.cadence.com/cadence_technology_forums/pcb-design/f/allegro-x-pcb-editor/51975/gerber-parameters---decimal-places-not-up-to-ucamco-standard

.. req:: Zone fills as Gerber regions
   :id: REQ_OUT_008
   :status: proposed
   :priority: should
   :area: OUT
   :subarea: Gerber fabrication data
   :kicad: yes
   :altium: partial
   :orcad: partial
   :allegro: partial
   :ticad: unassessed

   ticad shall write zone fills as Gerber regions.

   KiCad options Disable aperture macros; Allegro artwork options for unfilled shapes and suppressed shape fill; Altium output optimisation options. Pads are normally emitted as flashes or macros.

   Surveyed as: SRV_OUT_007.

   Sources:

   - kicad:common/jobs/job_export_pcb_plot.h

.. req:: Aperture macro disabling
   :id: REQ_OUT_009
   :status: proposed
   :priority: should
   :area: OUT
   :subarea: Gerber fabrication data
   :kicad: yes
   :altium: partial
   :orcad: partial
   :allegro: partial
   :ticad: unassessed

   ticad shall write Gerber files without aperture macros when the user disables them.

   KiCad options Disable aperture macros; Allegro artwork options for unfilled shapes and suppressed shape fill; Altium output optimisation options. Pads are normally emitted as flashes or macros.

   Surveyed as: SRV_OUT_007.

   Sources:

   - kicad:common/jobs/job_export_pcb_plot.h

.. req:: Per-file layer composition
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

   ticad shall let the user combine any set of layers in each output file, including a layer added to every output file.

   KiCad Plot on all layers sequence and per-layer selection; Allegro film records compose class and subclass lists per film; Altium Gerber Setup Plot layers plus mechanical layer Add to all plots.

   Surveyed as: SRV_OUT_008.

   Sources:

   - kicad:pcbnew/pcb_plot_params.h
   - kicad:pcbnew/dialogs/dialog_plot.cpp
   - kicad:common/plotters/
   - https://resources.pcb.cadence.com/home/unlocking-new-features-in-orcad-x-presto-a-pcb-layout-recap-faq
   - https://www.ema-eda.com/how-to-page/how-to-export-a-manufacturing-package-in-orcad/

.. req:: Layer file extension convention
   :id: REQ_OUT_011
   :status: proposed
   :priority: should
   :area: OUT
   :subarea: Gerber fabrication data
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall name Gerber layer files with either Protel-style or standard extensions, as selected by the user.

   KiCad Use Protel filename extensions (.GTL, .GBL) or .gbr; Altium uses Protel extensions; Allegro names files by film name.

   Surveyed as: SRV_OUT_009.

   Sources:

   - kicad:pcbnew/pcb_plot_params.h
   - kicad:pcbnew/dialogs/dialog_plot.cpp
   - kicad:common/plotters/

.. req:: Mask subtraction from legend
   :id: REQ_OUT_012
   :status: proposed
   :priority: must
   :area: OUT
   :subarea: Gerber fabrication data
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall subtract solder mask openings from legend layers in plots when the user enables the option.

   KiCad Subtract soldermask from silkscreen, Skip NPTH pads and via tenting from board setup; Altium Gerber Setup options and mask expansion rules; Allegro film options suppress unconnected pads and exclude vias.

   Surveyed as: SRV_OUT_010.

   Sources:

   - kicad:pcbnew/pcb_plot_params.h
   - kicad:pcbnew/dialogs/dialog_plot.cpp
   - kicad:common/plotters/

.. req:: Via and hole inclusion in plots
   :id: REQ_OUT_013
   :status: proposed
   :priority: must
   :area: OUT
   :subarea: Gerber fabrication data
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall let the user include or exclude vias and non-plated holes on each plotted layer.

   KiCad Subtract soldermask from silkscreen, Skip NPTH pads and via tenting from board setup; Altium Gerber Setup options and mask expansion rules; Allegro film options suppress unconnected pads and exclude vias.

   Surveyed as: SRV_OUT_010.

   Sources:

   - kicad:pcbnew/pcb_plot_params.h
   - kicad:pcbnew/dialogs/dialog_plot.cpp
   - kicad:common/plotters/

.. req:: Via tenting on mask layers
   :id: REQ_OUT_014
   :status: proposed
   :priority: must
   :area: OUT
   :subarea: Gerber fabrication data
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall plot vias on solder mask layers with or without mask openings according to the via tenting setting.

   KiCad Subtract soldermask from silkscreen, Skip NPTH pads and via tenting from board setup; Altium Gerber Setup options and mask expansion rules; Allegro film options suppress unconnected pads and exclude vias.

   Surveyed as: SRV_OUT_010.

   Sources:

   - kicad:pcbnew/pcb_plot_params.h
   - kicad:pcbnew/dialogs/dialog_plot.cpp
   - kicad:common/plotters/

.. req:: Zone refill before output
   :id: REQ_OUT_015
   :status: proposed
   :priority: must
   :area: OUT
   :subarea: Gerber fabrication data
   :kicad: yes
   :altium: yes
   :orcad: partial
   :allegro: partial
   :ticad: unassessed

   ticad shall refill out-of-date zones before generating fabrication outputs.

   KiCad m_checkZonesBeforePlot; Allegro shape out-of-date checks; Altium Repour polygons prompts.

   Surveyed as: SRV_OUT_011.

   Sources:

   - kicad:common/jobs/job_export_pcb_plot.h

.. req:: Out-of-date zone warning
   :id: REQ_OUT_016
   :status: proposed
   :priority: must
   :area: OUT
   :subarea: Gerber fabrication data
   :kicad: yes
   :altium: yes
   :orcad: partial
   :allegro: partial
   :ticad: unassessed

   ticad shall warn the user when zones are out of date at the start of fabrication output generation.

   KiCad m_checkZonesBeforePlot; Allegro shape out-of-date checks; Altium Repour polygons prompts.

   Surveyed as: SRV_OUT_011.

   Sources:

   - kicad:common/jobs/job_export_pcb_plot.h

.. req:: Negative layer output
   :id: REQ_OUT_017
   :status: proposed
   :priority: should
   :area: OUT
   :subarea: Gerber fabrication data
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall plot a layer in negative polarity when the user selects negative output for that layer.

   KiCad Negative plot; Allegro film Plot mode Negative; Altium split and internal planes plotted negative.

   Surveyed as: SRV_OUT_012.

   Sources:

   - kicad:pcbnew/pcb_plot_params.h
   - kicad:pcbnew/dialogs/dialog_plot.cpp
   - kicad:common/plotters/

Drill and NC route data
-----------------------

.. req:: Excellon drill files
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

   ticad shall export plated and non-plated holes as Excellon NC drill files with user-selected units, zero suppression and coordinate format.

   KiCad Generate Drill Files dialog; Altium NC Drill Setup; Allegro and OrCAD X NC Parameters and NC Drill.

   Surveyed as: SRV_OUT_013.

   Sources:

   - kicad:pcbnew/exporters/gendrill_excellon_writer.cpp
   - kicad:common/jobs/job_export_pcb_drill.h
   - https://resources.pcb.cadence.com/home/unlocking-new-features-in-orcad-x-presto-a-pcb-layout-recap-faq
   - https://www.ema-eda.com/how-to-page/how-to-export-a-manufacturing-package-in-orcad/

.. req:: Gerber X2 drill files
   :id: REQ_OUT_019
   :status: proposed
   :priority: should
   :area: OUT
   :subarea: Drill and NC route data
   :kicad: yes
   :altium: unknown
   :orcad: unknown
   :allegro: unknown
   :ticad: unassessed

   ticad shall export drill and route data as Gerber X2 files carrying plated, non-plated, via, component and back-drill attributes.

   KiCad drill format Gerber writes X2 drill attributes.

   Surveyed as: SRV_OUT_014.

   Sources:

   - kicad:pcbnew/exporters/gendrill_gerber_writer.cpp

.. req:: Drill files per drill span
   :id: REQ_OUT_020
   :status: proposed
   :priority: must
   :area: OUT
   :subarea: Drill and NC route data
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall write a separate drill file for each drill span (through, blind, buried, micro via and back-drilled).

   KiCad option PTH and NPTH in single file and separate files per layer pair; Altium per drill pair; Allegro NC drill by layer with separate files for blind and buried holes and for back-drill.

   Surveyed as: SRV_OUT_015.

   Sources:

   - kicad:common/jobs/job_export_pcb_drill.h

.. req:: Plated and non-plated drill separation
   :id: REQ_OUT_021
   :status: proposed
   :priority: must
   :area: OUT
   :subarea: Drill and NC route data
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall write plated holes and non-plated holes to separate drill files.

   KiCad option PTH and NPTH in single file and separate files per layer pair; Altium per drill pair; Allegro NC drill by layer with separate files for blind and buried holes and for back-drill.

   Surveyed as: SRV_OUT_015.

   Sources:

   - kicad:common/jobs/job_export_pcb_drill.h

.. req:: Merged plated and non-plated drill file
   :id: REQ_OUT_022
   :status: proposed
   :priority: must
   :area: OUT
   :subarea: Drill and NC route data
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall write plated and non-plated holes to one drill file when the user selects merging.

   KiCad option PTH and NPTH in single file and separate files per layer pair; Altium per drill pair; Allegro NC drill by layer with separate files for blind and buried holes and for back-drill.

   Surveyed as: SRV_OUT_015.

   Sources:

   - kicad:common/jobs/job_export_pcb_drill.h

.. req:: Slot output mode
   :id: REQ_OUT_023
   :status: proposed
   :priority: must
   :area: OUT
   :subarea: Drill and NC route data
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall write oval holes as routed paths or as G85 drilled slots, as selected by the user.

   KiCad Oval holes drill mode (route command or alternate); Allegro NC Route output for slots and board routing; Altium slot output in NC Drill.

   Surveyed as: SRV_OUT_016.

   Sources:

   - kicad:common/jobs/job_export_pcb_drill.h

.. req:: NC route output
   :id: REQ_OUT_024
   :status: proposed
   :priority: could
   :area: OUT
   :subarea: Drill and NC route data
   :kicad: no
   :altium: partial
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall export the board outline and internal cutouts as an NC route file.

   Allegro Manufacture NC Route; Altium NC drill can include board outline routing with limits; KiCad has no NC route for the outline and uses an Edge.Cuts Gerber instead.

   Surveyed as: SRV_OUT_017.

   Sources:

   - https://resources.pcb.cadence.com/home/unlocking-new-features-in-orcad-x-presto-a-pcb-layout-recap-faq
   - https://www.ema-eda.com/how-to-page/how-to-export-a-manufacturing-package-in-orcad/

.. req:: Output coordinate origin
   :id: REQ_OUT_025
   :status: proposed
   :priority: must
   :area: OUT
   :subarea: Drill and NC route data
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall write drill and placement coordinates relative to the absolute origin or to a user-placed origin, as selected by the user.

   KiCad Drill/Place File Origin tool; Altium relative origin; Allegro design origin or NC parameters offset. Merged from the placement file origin option.

   Surveyed as: SRV_OUT_018, SRV_OUT_044.

   Sources:

   - kicad:common/jobs/job_export_pcb_drill.h
   - kicad:common/jobs/job_export_pcb_pos.h
   - kicad:pcbnew/tools/pcb_actions.cpp

.. req:: Drill map
   :id: REQ_OUT_026
   :status: proposed
   :priority: must
   :area: OUT
   :subarea: Drill and NC route data
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall generate a drill map marking each hole with a symbol per tool size in PDF, Gerber, DXF and SVG formats.

   KiCad drill map formats PostScript, Gerber X2, DXF, SVG and PDF; Altium Drill Drawing layer and drill drawing view; Allegro drill symbols via Drill Legend.

   Surveyed as: SRV_OUT_019.

   Sources:

   - kicad:common/jobs/job_export_pcb_drill.h

.. req:: Drill report
   :id: REQ_OUT_027
   :status: proposed
   :priority: must
   :area: OUT
   :subarea: Drill and NC route data
   :kicad: partial
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall generate a drill report listing, for each tool, the symbol, finished size, tolerance, plating, quantity and span.

   Allegro and OrCAD X Drill Legend with tolerances and plating; Altium drill table (live, per layer pair, dual units); KiCad writes a drill report text file and a legend on the drill map but has no placeable live drill table.

   Surveyed as: SRV_OUT_020.

   Sources:

   - kicad:common/jobs/job_export_pcb_drill.h
   - https://www.altium.com/documentation/altium-designer/draftsman
   - https://www.altium.com/documentation/altium-designer/quicknav/draftsman-design-objects
   - https://ema-eda.com/courses/orcad-pcb-23-1-walk-through/lessons/lesson-10-manufacturing-export-2

.. req:: Drill table on drawings
   :id: REQ_OUT_028
   :status: proposed
   :priority: must
   :area: OUT
   :subarea: Drill and NC route data
   :kicad: partial
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall place a drill table on a drawing that updates automatically when the holes change.

   Allegro and OrCAD X Drill Legend with tolerances and plating; Altium drill table (live, per layer pair, dual units); KiCad writes a drill report text file and a legend on the drill map but has no placeable live drill table.

   Surveyed as: SRV_OUT_020.

   Sources:

   - kicad:common/jobs/job_export_pcb_drill.h
   - https://www.altium.com/documentation/altium-designer/draftsman
   - https://www.altium.com/documentation/altium-designer/quicknav/draftsman-design-objects
   - https://ema-eda.com/courses/orcad-pcb-23-1-walk-through/lessons/lesson-10-manufacturing-export-2

.. req:: Hole size tolerance
   :id: REQ_OUT_029
   :status: proposed
   :priority: should
   :area: OUT
   :subarea: Drill and NC route data
   :kicad: no
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall store a size tolerance for each hole.

   Allegro padstack drill tolerance feeds the drill legend; Altium hole tolerance is shown in the drill table; KiCad has no hole tolerance field.

   Surveyed as: SRV_OUT_021.

   Sources:

   - https://www.altium.com/documentation/altium-designer/draftsman
   - https://www.altium.com/documentation/altium-designer/quicknav/draftsman-design-objects
   - https://resources.pcb.cadence.com/blog/2025-pcb-manufacturing-files

.. req:: Finished hole size reporting
   :id: REQ_OUT_030
   :status: proposed
   :priority: should
   :area: OUT
   :subarea: Drill and NC route data
   :kicad: no
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall report the finished hole size separately from the tool size.

   Allegro padstack drill tolerance feeds the drill legend; Altium hole tolerance is shown in the drill table; KiCad has no hole tolerance field.

   Surveyed as: SRV_OUT_021.

   Sources:

   - https://www.altium.com/documentation/altium-designer/draftsman
   - https://www.altium.com/documentation/altium-designer/quicknav/draftsman-design-objects
   - https://resources.pcb.cadence.com/blog/2025-pcb-manufacturing-files

.. req:: Back-drill data in drill files
   :id: REQ_OUT_031
   :status: proposed
   :priority: should
   :area: OUT
   :subarea: Drill and NC route data
   :kicad: yes
   :altium: yes
   :orcad: partial
   :allegro: yes
   :ticad: unassessed

   ticad shall write the depth or stop layer of each back-drilled hole into drill files.

   Allegro backdrill setup and NC output; Altium back-drill pairs in Layer Stack Legend and drill files; KiCad 10 defines back-drill on pad and via but its output is unverified.

   Surveyed as: SRV_OUT_022, SRV_BRD_029, SRV_RTE_080.

   Sources:

   - https://www.altium.com/documentation/altium-designer/draftsman
   - https://www.altium.com/documentation/altium-designer/quicknav/draftsman-design-objects
   - https://www.ema-eda.com/wp-content/uploads/2024/04/allegro-pcb-designer-manufacturing-option.pdf
   - kicad:pcbnew/padstack.h
   - kicad:pcbnew/dialogs/dialog_track_via_properties_base.h
   - https://www.altium.com/documentation/altium-designer/pcb/defining-layer-stack

.. req:: Back-drill data in drill tables
   :id: REQ_OUT_032
   :status: proposed
   :priority: should
   :area: OUT
   :subarea: Drill and NC route data
   :kicad: partial
   :altium: yes
   :orcad: unknown
   :allegro: yes
   :ticad: unassessed

   ticad shall list the depth or stop layer of each back-drilled hole in drill tables.

   Allegro backdrill setup and NC output; Altium back-drill pairs in Layer Stack Legend and drill files; KiCad 10 defines back-drill on pad and via but its output is unverified.

   Surveyed as: SRV_OUT_022.

   Sources:

   - https://www.altium.com/documentation/altium-designer/draftsman
   - https://www.altium.com/documentation/altium-designer/quicknav/draftsman-design-objects
   - https://www.ema-eda.com/wp-content/uploads/2024/04/allegro-pcb-designer-manufacturing-option.pdf

Intelligent data formats and netlists
-------------------------------------

.. req:: ODB++ export
   :id: REQ_OUT_033
   :status: proposed
   :priority: must
   :area: OUT
   :subarea: Intelligent data formats and netlists
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall export a complete ODB++ job covering layers, drills, components, nets, layer stack and attributes as a directory or as a compressed archive.

   KiCad File, Fabrication Outputs, ODB++ (units, precision, zip, tgz or none); Altium ODB++ Files output; Allegro and OrCAD X via ODB++ Inside and the Presto batch generator.

   Surveyed as: SRV_OUT_023.

   Sources:

   - kicad:common/jobs/job_export_pcb_odb.h
   - kicad:pcbnew/dialogs/dialog_export_odbpp.cpp
   - https://resources.pcb.cadence.com/home/unlocking-new-features-in-orcad-x-presto-a-pcb-layout-recap-faq
   - https://www.ema-eda.com/how-to-page/how-to-export-a-manufacturing-package-in-orcad/

.. req:: IPC-2581 revision selection
   :id: REQ_OUT_034
   :status: proposed
   :priority: must
   :area: OUT
   :subarea: Intelligent data formats and netlists
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall export IPC-2581 files in revision B or C as selected by the user.

   KiCad dialog offers revisions B and C; Altium IPC-2581 output has revision, units and precision; Allegro Export IPC2581 offers version 1, A, B and C, functional mode and level, and film domain selection.

   Surveyed as: SRV_OUT_024.

   Sources:

   - kicad:pcbnew/dialogs/dialog_export_2581.h
   - https://www.altium.com/documentation/altium-designer/ipc-2581-support
   - https://community.cadence.com/cadence_blogs_8/b/pcb/posts/ipc-2581-pcb

.. req:: IPC-2581 units and precision
   :id: REQ_OUT_035
   :status: proposed
   :priority: must
   :area: OUT
   :subarea: Intelligent data formats and netlists
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall let the user select the units and coordinate precision of IPC-2581 exports.

   KiCad dialog offers revisions B and C; Altium IPC-2581 output has revision, units and precision; Allegro Export IPC2581 offers version 1, A, B and C, functional mode and level, and film domain selection.

   Surveyed as: SRV_OUT_024.

   Sources:

   - kicad:pcbnew/dialogs/dialog_export_2581.h
   - https://www.altium.com/documentation/altium-designer/ipc-2581-support
   - https://community.cadence.com/cadence_blogs_8/b/pcb/posts/ipc-2581-pcb

.. req:: IPC-2581 BOM section
   :id: REQ_OUT_036
   :status: proposed
   :priority: must
   :area: OUT
   :subarea: Intelligent data formats and netlists
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall write a BOM section into IPC-2581 exports using a user-defined mapping from component properties to internal ID, manufacturer, manufacturer part number, distributor and distributor part number.

   KiCad maps columns for internal ID, manufacturer, MPN, distributor and distributor PN and sets a BOM revision; Allegro writes stackup and BOM into IPC-2581; Altium includes the stackup.

   Surveyed as: SRV_OUT_025.

   Sources:

   - kicad:common/jobs/job_export_pcb_ipc2581.h

.. req:: Layer stack in intelligent formats
   :id: REQ_OUT_037
   :status: proposed
   :priority: must
   :area: OUT
   :subarea: Intelligent data formats and netlists
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall write the layer stack with materials, thicknesses and impedance data into IPC-2581 and ODB++ exports.

   KiCad stackup appears in the Gerber job file and IPC-2581; Altium Layer Stack Manager exports it; Allegro exports a cross-section. Merged from the stackup content of the IPC-2581 export and the stackup report.

   Surveyed as: SRV_OUT_025, SRV_OUT_113, SRV_BRD_033, SRV_LIB_129.

   Sources:

   - kicad:common/jobs/job_export_pcb_ipc2581.h
   - kicad:pcbnew/board_stackup_manager/board_stackup_reporter.cpp
   - kicad:pcbnew/board_stackup_manager/panel_board_stackup.cpp
   - https://www.altium.com/documentation/altium-designer/pcb/defining-layer-stack
   - https://community.cadence.com/cadence_blogs_8/b/pcb/posts/exchanging-stackup-using-ipc2581

.. req:: Restricted intelligent-format export
   :id: REQ_OUT_038
   :status: proposed
   :priority: should
   :area: OUT
   :subarea: Intelligent data formats and netlists
   :kicad: partial
   :altium: partial
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall limit ODB++ and IPC-2581 exports to the layers and data categories the user selects, so that the netlist or BOM can be omitted.

   Allegro IPC-2581 functional modes (USERDEF, FABRICATION, ASSEMBLY, TEST, STENCIL, DOCUMENTATION, DESIGN) and level, film domain selection; Allegro Manufacturing Option exports a subset of design data.

   Surveyed as: SRV_OUT_026.

   Sources:

   - https://www.ema-eda.com/wp-content/uploads/2024/04/allegro-pcb-designer-manufacturing-option.pdf
   - https://community.cadence.com/cadence_blogs_8/b/pcb/posts/ipc-2581-pcb

.. req:: IPC-D-356 netlist
   :id: REQ_OUT_039
   :status: proposed
   :priority: must
   :area: OUT
   :subarea: Intelligent data formats and netlists
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall export an IPC-D-356A bare-board test netlist with test access side, pad sizes, through and blind via data and midpoints.

   KiCad Fabrication Outputs IPC-D-356; Altium Test Point Report and IPC-D-356A; Allegro Export IPC 356. Merged from the test point report in IPC-D-356 form.

   Surveyed as: SRV_OUT_027, SRV_OUT_054.

   Sources:

   - kicad:pcbnew/exporters/export_d356.cpp
   - https://www.altium.com/documentation/altium-designer/preparing-for-manufacture/output-jobs/assembly-data

.. req:: GenCAD export
   :id: REQ_OUT_040
   :status: proposed
   :priority: should
   :area: OUT
   :subarea: Intelligent data formats and netlists
   :kicad: yes
   :altium: yes
   :orcad: unknown
   :allegro: yes
   :ticad: unassessed

   ticad shall export GenCAD 1.4 files with user-selected options for unique pin names, flipped bottom-side footprints and use of the drill origin.

   KiCad Export GenCAD dialog; Altium GenCAD output; Allegro GenCAD and Fabmaster FATF export.

   Surveyed as: SRV_OUT_028.

   Sources:

   - kicad:pcbnew/exporters/export_gencad_writer.cpp
   - kicad:pcbnew/dialogs/dialog_gencad_export_options.cpp

.. req:: Pluggable neutral format exporters
   :id: REQ_OUT_041
   :status: proposed
   :priority: could
   :area: OUT
   :subarea: Intelligent data formats and netlists
   :kicad: partial
   :altium: partial
   :orcad: unknown
   :allegro: yes
   :ticad: unassessed

   ticad shall export component, pin and net data in user-selected neutral formats through exporters that the user installs.

   Allegro Fabmaster output and extracta-based reports; KiCad footprint report (.rpt) and HyperLynx export; Altium report generators.

   Surveyed as: SRV_OUT_029.

   Sources:

   - kicad:pcbnew/exporters/export_hyperlynx.cpp
   - kicad:pcbnew/tools/pcb_actions.cpp

.. req:: Gerber import as reference graphics
   :id: REQ_OUT_042
   :status: proposed
   :priority: could
   :area: OUT
   :subarea: Intelligent data formats and netlists
   :kicad: yes
   :altium: yes
   :orcad: unknown
   :allegro: partial
   :ticad: unassessed

   ticad shall import Gerber and Excellon files as reference graphics.

   KiCad GerbView Export to PCB Editor; Altium CAMtastic Export to PCB; Allegro Gerber and IPC-2581 import.

   Surveyed as: SRV_OUT_030.

   Sources:

   - kicad:gerbview/export_to_pcbnew.cpp

.. req:: Gerber conversion to board objects
   :id: REQ_OUT_043
   :status: proposed
   :priority: could
   :area: OUT
   :subarea: Intelligent data formats and netlists
   :kicad: yes
   :altium: yes
   :orcad: unknown
   :allegro: partial
   :ticad: unassessed

   ticad shall convert imported Gerber and Excellon data to board objects.

   KiCad GerbView Export to PCB Editor; Altium CAMtastic Export to PCB; Allegro Gerber and IPC-2581 import.

   Surveyed as: SRV_OUT_030.

   Sources:

   - kicad:gerbview/export_to_pcbnew.cpp

Plots, prints and graphic exports
---------------------------------

.. req:: PDF plot output
   :id: REQ_OUT_044
   :status: proposed
   :priority: must
   :area: OUT
   :subarea: Plots, prints and graphic exports
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall plot the selected layers to vector PDF files, either one file per layer or one multi-page file.

   KiCad PDF plot Generate single PDF with outline font text; Altium Smart PDF and drawing export to PDF; Allegro File, Export, PDF.

   Surveyed as: SRV_OUT_031.

   Sources:

   - kicad:common/plotters/PDF_plotter.cpp
   - kicad:common/jobs/job_export_pcb_pdf.h

.. req:: Searchable PDF text
   :id: REQ_OUT_045
   :status: proposed
   :priority: must
   :area: OUT
   :subarea: Plots, prints and graphic exports
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall keep text in PDF plots searchable.

   KiCad PDF plot Generate single PDF with outline font text; Altium Smart PDF and drawing export to PDF; Allegro File, Export, PDF.

   Surveyed as: SRV_OUT_031.

   Sources:

   - kicad:common/plotters/PDF_plotter.cpp
   - kicad:common/jobs/job_export_pcb_pdf.h

.. req:: PDF bookmarks
   :id: REQ_OUT_046
   :status: proposed
   :priority: should
   :area: OUT
   :subarea: Plots, prints and graphic exports
   :kicad: yes
   :altium: yes
   :orcad: unknown
   :allegro: unknown
   :ticad: unassessed

   ticad shall write PDF bookmarks for each page, layer and component.

   KiCad PDF outline nodes per page and group, property popups and metadata; Altium Smart PDF bookmarks for components and nets and multi-page drawing PDF.

   Surveyed as: SRV_OUT_032.

   Sources:

   - kicad:common/plotters/PDF_plotter.cpp
   - kicad:pcbnew/pcb_plot_params.h

.. req:: PDF metadata
   :id: REQ_OUT_047
   :status: proposed
   :priority: should
   :area: OUT
   :subarea: Plots, prints and graphic exports
   :kicad: yes
   :altium: yes
   :orcad: unknown
   :allegro: unknown
   :ticad: unassessed

   ticad shall write document metadata into PDF plots.

   KiCad PDF outline nodes per page and group, property popups and metadata; Altium Smart PDF bookmarks for components and nets and multi-page drawing PDF.

   Surveyed as: SRV_OUT_032.

   Sources:

   - kicad:common/plotters/PDF_plotter.cpp
   - kicad:pcbnew/pcb_plot_params.h

.. req:: PDF component popups
   :id: REQ_OUT_048
   :status: proposed
   :priority: should
   :area: OUT
   :subarea: Plots, prints and graphic exports
   :kicad: yes
   :altium: yes
   :orcad: unknown
   :allegro: unknown
   :ticad: unassessed

   ticad shall add clickable component property popups to PDF plots when the user enables them.

   KiCad PDF outline nodes per page and group, property popups and metadata; Altium Smart PDF bookmarks for components and nets and multi-page drawing PDF.

   Surveyed as: SRV_OUT_032.

   Sources:

   - kicad:common/plotters/PDF_plotter.cpp
   - kicad:pcbnew/pcb_plot_params.h

.. req:: 3D PDF export
   :id: REQ_OUT_049
   :status: proposed
   :priority: should
   :area: OUT
   :subarea: Plots, prints and graphic exports
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: unknown
   :ticad: unassessed

   ticad shall export an interactive 3D PDF of the assembled board.

   Altium Export PDF3D; Allegro 3D PDF via the 3D canvas is unverified. Merged from a duplicate in the 3D model area.

   Surveyed as: SRV_OUT_033, SRV_LIB_101.

   Sources:

   - https://www.altium.com/documentation/altium-designer
   - kicad:pcbnew/exporters/u3d/

.. req:: SVG export
   :id: REQ_OUT_050
   :status: proposed
   :priority: should
   :area: OUT
   :subarea: Plots, prints and graphic exports
   :kicad: yes
   :altium: unknown
   :orcad: unknown
   :allegro: unknown
   :ticad: unassessed

   ticad shall export layers to SVG files with user-selected precision and an option to fit the page to the board.

   KiCad SVG plotter with precision and fit-page-to-board options; Altium and Cadence produce graphics through PDF or DXF only.

   Surveyed as: SRV_OUT_034.

   Sources:

   - kicad:common/plotters/SVG_plotter.cpp
   - kicad:common/jobs/job_export_pcb_svg.h

.. req:: DXF export
   :id: REQ_OUT_051
   :status: proposed
   :priority: must
   :area: OUT
   :subarea: Plots, prints and graphic exports
   :kicad: partial
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall export board layers to DXF files with layer mapping, units, outline or filled mode and polygon mode.

   KiCad DXF plot with units, polygon mode and multi-layered DXF option but no DWG; Altium Export AutoCAD DWG and DXF with layer mapping; Allegro Export DXF with a layer conversion file.

   Surveyed as: SRV_OUT_035.

   Sources:

   - kicad:common/plotters/DXF_plotter.cpp
   - kicad:pcbnew/pcb_plot_params.h

.. req:: DWG export
   :id: REQ_OUT_052
   :status: proposed
   :priority: should
   :area: OUT
   :subarea: Plots, prints and graphic exports
   :kicad: partial
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall export board layers to DWG files.

   KiCad DXF plot with units, polygon mode and multi-layered DXF option but no DWG; Altium Export AutoCAD DWG and DXF with layer mapping; Allegro Export DXF with a layer conversion file.

   Surveyed as: SRV_OUT_035.

   Sources:

   - kicad:common/plotters/DXF_plotter.cpp
   - kicad:pcbnew/pcb_plot_params.h

.. req:: Legacy plotter formats
   :id: REQ_OUT_053
   :status: proposed
   :priority: could
   :area: OUT
   :subarea: Plots, prints and graphic exports
   :kicad: yes
   :altium: partial
   :orcad: unknown
   :allegro: partial
   :ticad: unassessed

   ticad shall export PostScript and HPGL plot files.

   KiCad PS and HPGL jobs (HPGL deprecated); Altium and Allegro use print drivers.

   Surveyed as: SRV_OUT_036.

   Sources:

   - kicad:common/jobs/job_export_pcb_ps.h
   - kicad:common/jobs/job_export_pcb_hpgl.h

.. req:: Plot scale
   :id: REQ_OUT_054
   :status: proposed
   :priority: must
   :area: OUT
   :subarea: Plots, prints and graphic exports
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall plot at a scale of 1:1, fit to page or a custom value, as selected by the user.

   KiCad scale selection, auto-scale, fine X and Y scale adjust, width adjust and mirror; Altium printout properties; Allegro film rotation, mirror and offset.

   Surveyed as: SRV_OUT_037.

   Sources:

   - kicad:pcbnew/pcb_plot_params.h

.. req:: Plot mirroring
   :id: REQ_OUT_055
   :status: proposed
   :priority: must
   :area: OUT
   :subarea: Plots, prints and graphic exports
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall mirror a plot when the user selects mirroring.

   KiCad scale selection, auto-scale, fine X and Y scale adjust, width adjust and mirror; Altium printout properties; Allegro film rotation, mirror and offset.

   Surveyed as: SRV_OUT_037.

   Sources:

   - kicad:pcbnew/pcb_plot_params.h

.. req:: Plot scale correction
   :id: REQ_OUT_056
   :status: proposed
   :priority: must
   :area: OUT
   :subarea: Plots, prints and graphic exports
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall apply user-set X and Y scale corrections to a plot.

   KiCad scale selection, auto-scale, fine X and Y scale adjust, width adjust and mirror; Altium printout properties; Allegro film rotation, mirror and offset.

   Surveyed as: SRV_OUT_037.

   Sources:

   - kicad:pcbnew/pcb_plot_params.h

.. req:: Plot line width adjustment
   :id: REQ_OUT_057
   :status: proposed
   :priority: must
   :area: OUT
   :subarea: Plots, prints and graphic exports
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall adjust the line width of a plot by a user-set amount.

   KiCad scale selection, auto-scale, fine X and Y scale adjust, width adjust and mirror; Altium printout properties; Allegro film rotation, mirror and offset.

   Surveyed as: SRV_OUT_037.

   Sources:

   - kicad:pcbnew/pcb_plot_params.h

.. req:: Drill marks on plots
   :id: REQ_OUT_058
   :status: proposed
   :priority: should
   :area: OUT
   :subarea: Plots, prints and graphic exports
   :kicad: yes
   :altium: yes
   :orcad: unknown
   :allegro: unknown
   :ticad: unassessed

   ticad shall show holes in a plot as no mark, a small mark or the actual size, as selected by the user.

   KiCad DRILL_MARKS option; Altium Print and PDF hole options.

   Surveyed as: SRV_OUT_038.

   Sources:

   - kicad:pcbnew/pcb_plot_params.h

.. req:: Plot content filters
   :id: REQ_OUT_059
   :status: proposed
   :priority: must
   :area: OUT
   :subarea: Plots, prints and graphic exports
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall let the user include or exclude reference designators, values, other footprint text, pad numbers and the drawing sheet frame in each plot.

   KiCad plot options for reference, value, footprint text, sketch pads on fabrication layers, pad numbers and drawing sheet; Altium print layer and object filters; Allegro film class and subclass composition.

   Surveyed as: SRV_OUT_039.

   Sources:

   - kicad:pcbnew/pcb_plot_params.h

.. req:: Sketch mode pad outlines
   :id: REQ_OUT_060
   :status: proposed
   :priority: must
   :area: OUT
   :subarea: Plots, prints and graphic exports
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall draw pad outlines instead of filled shapes on fabrication layers when the user selects sketch mode.

   KiCad plot options for reference, value, footprint text, sketch pads on fabrication layers, pad numbers and drawing sheet; Altium print layer and object filters; Allegro film class and subclass composition.

   Surveyed as: SRV_OUT_039.

   Sources:

   - kicad:pcbnew/pcb_plot_params.h

.. req:: Colour and monochrome exports
   :id: REQ_OUT_061
   :status: proposed
   :priority: should
   :area: OUT
   :subarea: Plots, prints and graphic exports
   :kicad: yes
   :altium: yes
   :orcad: unknown
   :allegro: yes
   :ticad: unassessed

   ticad shall export graphics in colour, using a named colour theme or the physical colours of the layer stack, or in black and white, as selected by the user.

   KiCad color theme, black-and-white and PDF background colour; Altium printout colour sets.

   Surveyed as: SRV_OUT_040.

   Sources:

   - kicad:common/jobs/job_export_pcb_plot.h

.. req:: Export background colour
   :id: REQ_OUT_062
   :status: proposed
   :priority: should
   :area: OUT
   :subarea: Plots, prints and graphic exports
   :kicad: yes
   :altium: yes
   :orcad: unknown
   :allegro: yes
   :ticad: unassessed

   ticad shall apply a user-selected background colour to graphic exports.

   KiCad color theme, black-and-white and PDF background colour; Altium printout colour sets.

   Surveyed as: SRV_OUT_040.

   Sources:

   - kicad:common/jobs/job_export_pcb_plot.h

.. req:: Printing
   :id: REQ_OUT_063
   :status: proposed
   :priority: should
   :area: OUT
   :subarea: Plots, prints and graphic exports
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall print selected layers to a system printer with the same layer, scale and colour options as plots.

   KiCad Print dialog; Altium Print Preview and PCB Printout; Allegro File, Plot.

   Surveyed as: SRV_OUT_041.

   Sources:

   - kicad:pcbnew/dialogs/dialog_print_pcbnew.cpp

.. req:: Raster 3D render images
   :id: REQ_OUT_064
   :status: proposed
   :priority: should
   :area: OUT
   :subarea: Plots, prints and graphic exports
   :kicad: yes
   :altium: yes
   :orcad: partial
   :allegro: partial
   :ticad: unassessed

   ticad shall render the 3D board view to PNG or JPEG files at a user-selected size, side, zoom, background and quality.

   KiCad 'kicad-cli pcb render' and the Render job (side, perspective, quality, procedural textures, appearance preset); Altium 3D view export and realistic drawing views; Allegro 3D canvas image export.

   Surveyed as: SRV_OUT_042.

   Sources:

   - kicad:common/jobs/job_pcb_render.h
   - kicad:kicad/cli/command_pcb_render.cpp

.. req:: Batch 3D rendering
   :id: REQ_OUT_065
   :status: proposed
   :priority: should
   :area: OUT
   :subarea: Plots, prints and graphic exports
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: partial
   :ticad: unassessed

   ticad shall render 3D board images from the command line without the graphical interface.

   KiCad 'kicad-cli pcb render' and the Render job (side, perspective, quality, procedural textures, appearance preset); Altium 3D view export and realistic drawing views; Allegro 3D canvas image export.

   Surveyed as: SRV_OUT_042, SRV_LIB_095.

   Sources:

   - kicad:common/jobs/job_pcb_render.h
   - kicad:kicad/cli/command_pcb_render.cpp
   - https://www.altium.com/documentation/altium-designer/pcb/3d-view

Assembly data
-------------

.. req:: Component placement file
   :id: REQ_OUT_066
   :status: proposed
   :priority: must
   :area: OUT
   :subarea: Assembly data
   :kicad: yes
   :altium: yes
   :orcad: partial
   :allegro: yes
   :ticad: unassessed

   ticad shall export a component placement file with reference, value, footprint, X, Y, rotation and side in CSV and fixed-column text formats, for each side separately or both sides combined.

   KiCad position file (ASCII, CSV or Gerber; front, back or both sides; units); Altium Pick and Place Setup; Allegro Export Placement (place_txt); OrCAD X Presto assembly outputs.

   Surveyed as: SRV_OUT_043.

   Sources:

   - kicad:pcbnew/exporters/place_file_exporter.cpp
   - kicad:common/jobs/job_export_pcb_pos.h
   - https://www.altium.com/documentation/altium-designer/preparing-for-manufacture/output-jobs/assembly-data

.. req:: Placement file columns
   :id: REQ_OUT_067
   :status: proposed
   :priority: must
   :area: OUT
   :subarea: Assembly data
   :kicad: yes
   :altium: yes
   :orcad: unknown
   :allegro: partial
   :ticad: unassessed

   ticad shall let the user select and order the columns of a placement file.

   KiCad m_smdOnly, m_excludeFootprintsWithTh, m_negateBottomX, m_useDrillPlaceFileOrigin; Altium column and parameter selection; vendor-specific column sets are user-defined presets.

   Surveyed as: SRV_OUT_044.

   Sources:

   - kicad:common/jobs/job_export_pcb_pos.h

.. req:: Placement file units
   :id: REQ_OUT_068
   :status: proposed
   :priority: must
   :area: OUT
   :subarea: Assembly data
   :kicad: yes
   :altium: yes
   :orcad: unknown
   :allegro: partial
   :ticad: unassessed

   ticad shall write placement files in the unit, millimetre or inch, selected by the user.

   KiCad m_smdOnly, m_excludeFootprintsWithTh, m_negateBottomX, m_useDrillPlaceFileOrigin; Altium column and parameter selection; vendor-specific column sets are user-defined presets.

   Surveyed as: SRV_OUT_044.

   Sources:

   - kicad:common/jobs/job_export_pcb_pos.h

.. req:: Placement rotation convention
   :id: REQ_OUT_069
   :status: proposed
   :priority: must
   :area: OUT
   :subarea: Assembly data
   :kicad: yes
   :altium: yes
   :orcad: unknown
   :allegro: partial
   :ticad: unassessed

   ticad shall write placement rotation using the convention the user selects.

   KiCad m_smdOnly, m_excludeFootprintsWithTh, m_negateBottomX, m_useDrillPlaceFileOrigin; Altium column and parameter selection; vendor-specific column sets are user-defined presets.

   Surveyed as: SRV_OUT_044.

   Sources:

   - kicad:common/jobs/job_export_pcb_pos.h

.. req:: Bottom-side X negation
   :id: REQ_OUT_070
   :status: proposed
   :priority: must
   :area: OUT
   :subarea: Assembly data
   :kicad: yes
   :altium: yes
   :orcad: unknown
   :allegro: partial
   :ticad: unassessed

   ticad shall negate the X coordinate of bottom-side components in placement files when the user selects it.

   KiCad m_smdOnly, m_excludeFootprintsWithTh, m_negateBottomX, m_useDrillPlaceFileOrigin; Altium column and parameter selection; vendor-specific column sets are user-defined presets.

   Surveyed as: SRV_OUT_044.

   Sources:

   - kicad:common/jobs/job_export_pcb_pos.h

.. req:: Placement file component filters
   :id: REQ_OUT_071
   :status: proposed
   :priority: must
   :area: OUT
   :subarea: Assembly data
   :kicad: yes
   :altium: yes
   :orcad: unknown
   :allegro: partial
   :ticad: unassessed

   ticad shall let the user exclude through-hole components and components that have no pad from placement files, or limit them to surface-mount components.

   KiCad m_smdOnly, m_excludeFootprintsWithTh, m_negateBottomX, m_useDrillPlaceFileOrigin; Altium column and parameter selection; vendor-specific column sets are user-defined presets.

   Surveyed as: SRV_OUT_044.

   Sources:

   - kicad:common/jobs/job_export_pcb_pos.h

.. req:: Exclusion from placement files
   :id: REQ_OUT_072
   :status: proposed
   :priority: must
   :area: OUT
   :subarea: Assembly data
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall omit a component from placement files when its exclude-from-placement attribute is set.

   KiCad Exclude from Position Files and Exclude from BOM attributes; Altium Component Type (Standard, Mechanical, Graphical, Net Tie, Standard No BOM); Allegro NO_LOAD-like properties. All outputs honour the attributes.

   Surveyed as: SRV_OUT_045.

   Sources:

   - kicad:pcbnew/tools/pcb_actions.cpp
   - https://www.altium.com/documentation/altium-designer/preparing-for-manufacture/output-jobs/assembly-data

.. req:: Exclusion from the BOM
   :id: REQ_OUT_073
   :status: proposed
   :priority: must
   :area: OUT
   :subarea: Assembly data
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall omit a component from the bill of materials when its exclude-from-BOM attribute is set.

   KiCad Exclude from Position Files and Exclude from BOM attributes; Altium Component Type (Standard, Mechanical, Graphical, Net Tie, Standard No BOM); Allegro NO_LOAD-like properties. All outputs honour the attributes.

   Surveyed as: SRV_OUT_045.

   Sources:

   - kicad:pcbnew/tools/pcb_actions.cpp
   - https://www.altium.com/documentation/altium-designer/preparing-for-manufacture/output-jobs/assembly-data

.. req:: Configurable BOM from the board
   :id: REQ_OUT_074
   :status: proposed
   :priority: must
   :area: OUT
   :subarea: Assembly data
   :kicad: partial
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall generate a bill of materials from board data with user-defined columns, grouping, sorting and filtering.

   Altium Bill of Materials report and ActiveBOM with grouping and templates; Allegro and OrCAD X Bill of Material report; KiCad has a PCB BOM only through IPC-2581, ODB++ or the schematic BOM.

   Surveyed as: SRV_OUT_046.

   Sources:

   - https://www.altium.com/documentation/altium-designer/preparing-for-manufacture/output-jobs/assembly-data
   - https://resources.pcb.cadence.com/home/unlocking-new-features-in-orcad-x-presto-a-pcb-layout-recap-faq
   - https://www.ema-eda.com/how-to-page/how-to-export-a-manufacturing-package-in-orcad/

.. req:: BOM output formats
   :id: REQ_OUT_075
   :status: proposed
   :priority: must
   :area: OUT
   :subarea: Assembly data
   :kicad: partial
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall write the bill of materials in CSV, XLSX, HTML and PDF formats.

   Altium Bill of Materials report and ActiveBOM with grouping and templates; Allegro and OrCAD X Bill of Material report; KiCad has a PCB BOM only through IPC-2581, ODB++ or the schematic BOM.

   Surveyed as: SRV_OUT_046.

   Sources:

   - https://www.altium.com/documentation/altium-designer/preparing-for-manufacture/output-jobs/assembly-data
   - https://resources.pcb.cadence.com/home/unlocking-new-features-in-orcad-x-presto-a-pcb-layout-recap-faq
   - https://www.ema-eda.com/how-to-page/how-to-export-a-manufacturing-package-in-orcad/

.. req:: Supplier data in the BOM
   :id: REQ_OUT_076
   :status: proposed
   :priority: could
   :area: OUT
   :subarea: Assembly data
   :kicad: no
   :altium: yes
   :orcad: yes
   :allegro: partial
   :ticad: unassessed

   ticad shall add supplier price, availability and lifecycle data from user-configured data sources to the bill of materials.

   Altium ActiveBOM with supplier links; OrCAD X Live BOM with pricing, availability and lead times.

   Surveyed as: SRV_OUT_048.

   Sources:

   - https://resources.pcb.cadence.com/home/unlocking-new-features-in-orcad-x-presto-a-pcb-layout-recap-faq
   - https://www.ema-eda.com/how-to-page/how-to-export-a-manufacturing-package-in-orcad/

.. req:: Variant alternate part data
   :id: REQ_OUT_078
   :status: proposed
   :priority: must
   :area: OUT
   :subarea: Assembly data
   :kicad: yes
   :altium: yes
   :orcad: partial
   :allegro: partial
   :ticad: unassessed

   ticad shall let each assembly variant carry alternate part data for components.

   Altium Variant Manager; KiCad 10 variant field in plot, position, BOM, IPC-2581 and 3D jobs; Allegro Manufacture Variants from Capture or HDL subgroups.

   Surveyed as: SRV_OUT_049.

   Sources:

   - kicad:common/jobs/job_export_pcb_plot.h
   - kicad:common/jobs/job_export_pcb_pos.h
   - https://community.cadence.com/cadence_technology_forums/pcb-design/f/allegro-x-pcb-editor/54126/allegro-assembly-drawing-and-pick-n-place-exportation-for-variant-excluding-not-fitted-parts

.. req:: Per-output variant selection
   :id: REQ_OUT_079
   :status: proposed
   :priority: must
   :area: OUT
   :subarea: Assembly data
   :kicad: yes
   :altium: yes
   :orcad: partial
   :allegro: partial
   :ticad: unassessed

   ticad shall let each output in an output job select its own variant.

   Altium variant per OutJob and per output; KiCad per-job m_variant. Merged from the per-output variant selection of output jobs.

   Surveyed as: SRV_OUT_049, SRV_OUT_093.

   Sources:

   - kicad:common/jobs/job_export_pcb_plot.h

.. req:: Do-not-populate display in plots
   :id: REQ_OUT_080
   :status: proposed
   :priority: must
   :area: OUT
   :subarea: Assembly data
   :kicad: yes
   :altium: yes
   :orcad: unknown
   :allegro: yes
   :ticad: unassessed

   ticad shall render components marked do-not-populate as hidden, sketched or crossed out on assembly and fabrication plots, as selected by the user.

   KiCad m_hideDNPFPsOnFabLayers, m_sketchDNPFPsOnFabLayers and m_crossoutDNPFPsOnFabLayers; Altium drawing variant display (Not Fitted style: cross or hidden); Allegro assembly drawing for a variant moves unpopulated outlines to a separate subclass.

   Surveyed as: SRV_OUT_050.

   Sources:

   - kicad:pcbnew/pcb_plot_params.h
   - https://www.altium.com/documentation/altium-designer/draftsman
   - https://www.altium.com/documentation/altium-designer/quicknav/draftsman-design-objects

.. req:: Not-fitted omission in data outputs
   :id: REQ_OUT_081
   :status: proposed
   :priority: must
   :area: OUT
   :subarea: Assembly data
   :kicad: yes
   :altium: yes
   :orcad: unknown
   :allegro: partial
   :ticad: unassessed

   ticad shall omit components that the selected variant marks as not fitted from placement files, the bill of materials, IPC-2581, ODB++ and Gerber X3 outputs.

   KiCad m_excludeDNP in position files; Altium variant-aware outputs; Allegro exclusion from place_txt is not confirmed.

   Surveyed as: SRV_OUT_051.

   Sources:

   - kicad:common/jobs/job_export_pcb_pos.h

.. req:: Not-fitted flagging in data outputs
   :id: REQ_OUT_082
   :status: proposed
   :priority: must
   :area: OUT
   :subarea: Assembly data
   :kicad: yes
   :altium: yes
   :orcad: unknown
   :allegro: partial
   :ticad: unassessed

   ticad shall flag components that the selected variant marks as not fitted in placement files, the bill of materials, IPC-2581, ODB++ and Gerber X3 outputs, instead of omitting them, when the user selects flagging.

   KiCad m_excludeDNP in position files; Altium variant-aware outputs; Allegro exclusion from place_txt is not confirmed.

   Surveyed as: SRV_OUT_051.

   Sources:

   - kicad:common/jobs/job_export_pcb_pos.h

.. req:: Component report
   :id: REQ_OUT_083
   :status: proposed
   :priority: should
   :area: OUT
   :subarea: Assembly data
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall generate a human-readable report listing each component's footprint, position, rotation, side, pads and attributes.

   KiCad Footprint Report (.rpt) and Board Statistics; Altium Component reports; Allegro Component report and Placed component report.

   Surveyed as: SRV_OUT_052.

   Sources:

   - kicad:pcbnew/tools/pcb_actions.cpp
   - kicad:pcbnew/dialogs/dialog_board_statistics.cpp

.. req:: Test point report
   :id: REQ_OUT_085
   :status: proposed
   :priority: should
   :area: OUT
   :subarea: Assembly data
   :kicad: partial
   :altium: yes
   :orcad: unknown
   :allegro: yes
   :ticad: unassessed

   ticad shall write a CSV test point report listing each test point with its side, net, coordinates, pad size and access.

   Altium Test Point Report (IPC-D-356A, CSV, text; fabrication and assembly test point usage); Allegro Testprep generates test point reports and fixture data; KiCad provides it only through IPC-D-356.

   Surveyed as: SRV_OUT_054.

   Sources:

   - https://www.altium.com/documentation/altium-designer/preparing-for-manufacture/output-jobs/assembly-data
   - kicad:pcbnew/exporters/export_d356.cpp

.. req:: Probe location data
   :id: REQ_OUT_086
   :status: proposed
   :priority: could
   :area: OUT
   :subarea: Assembly data
   :kicad: no
   :altium: partial
   :orcad: unknown
   :allegro: yes
   :ticad: unassessed

   ticad shall generate in-circuit test and flying-probe probe locations from designated test points.

   Allegro Testprep: automatic test point assignment, probe spacing rules, fixture and testprep reports; Altium testpoint manager plus ODB++ and IPC-2581 test data.

   Surveyed as: SRV_OUT_055.

   Sources:

   - https://www.ema-eda.com/wp-content/uploads/2024/04/allegro-pcb-designer-manufacturing-option.pdf
   - https://www.altium.com/documentation/altium-designer/preparing-for-manufacture/output-jobs/assembly-data

.. req:: Test fixture drill files
   :id: REQ_OUT_087
   :status: proposed
   :priority: could
   :area: OUT
   :subarea: Assembly data
   :kicad: no
   :altium: partial
   :orcad: unknown
   :allegro: yes
   :ticad: unassessed

   ticad shall generate test fixture drill files from designated test points.

   Allegro Testprep: automatic test point assignment, probe spacing rules, fixture and testprep reports; Altium testpoint manager plus ODB++ and IPC-2581 test data.

   Surveyed as: SRV_OUT_055.

   Sources:

   - https://www.ema-eda.com/wp-content/uploads/2024/04/allegro-pcb-designer-manufacturing-option.pdf
   - https://www.altium.com/documentation/altium-designer/preparing-for-manufacture/output-jobs/assembly-data

.. req:: Probe size and spacing check
   :id: REQ_OUT_088
   :status: proposed
   :priority: could
   :area: OUT
   :subarea: Assembly data
   :kicad: no
   :altium: partial
   :orcad: unknown
   :allegro: yes
   :ticad: unassessed

   ticad shall check probe size and spacing rules on designated test points.

   Allegro Testprep: automatic test point assignment, probe spacing rules, fixture and testprep reports; Altium testpoint manager plus ODB++ and IPC-2581 test data.

   Surveyed as: SRV_OUT_055.

   Sources:

   - https://www.ema-eda.com/wp-content/uploads/2024/04/allegro-pcb-designer-manufacturing-option.pdf
   - https://www.altium.com/documentation/altium-designer/preparing-for-manufacture/output-jobs/assembly-data

.. req:: Stencil paste data
   :id: REQ_OUT_089
   :status: proposed
   :priority: must
   :area: OUT
   :subarea: Assembly data
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall export paste layers for stencil manufacture with the paste expansion or reduction of each pad applied.

   Paste Gerber in all tools; IPC-2581 STENCIL functional mode in Allegro.

   Surveyed as: SRV_OUT_056.

   Sources:

   - kicad:pcbnew/pcb_plot_params.h
   - kicad:pcbnew/dialogs/dialog_plot.cpp
   - kicad:common/plotters/
   - https://community.cadence.com/cadence_blogs_8/b/pcb/posts/ipc-2581-pcb

.. req:: Step stencil zones
   :id: REQ_OUT_090
   :status: proposed
   :priority: could
   :area: OUT
   :subarea: Assembly data
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall define step-stencil zones.

   Paste Gerber in all tools; IPC-2581 STENCIL functional mode in Allegro.

   Surveyed as: SRV_OUT_056.

   Sources:

   - kicad:pcbnew/pcb_plot_params.h
   - kicad:pcbnew/dialogs/dialog_plot.cpp
   - kicad:common/plotters/
   - https://community.cadence.com/cadence_blogs_8/b/pcb/posts/ipc-2581-pcb

.. req:: Interactive assembly guide
   :id: REQ_OUT_091
   :status: proposed
   :priority: could
   :area: OUT
   :subarea: Assembly data
   :kicad: no
   :altium: yes
   :orcad: no
   :allegro: no
   :ticad: unassessed

   ticad shall export an interactive HTML assembly guide that highlights each BOM line on the board.

   Altium Interactive BOM and HTML BOM; KiCad and Cadence only through third-party tools.

   Surveyed as: SRV_OUT_057.

   Sources:

   - https://community.cadence.com/cadence_technology_forums/pcb-design/f/allegro-x-pcb-editor/63027/does-orcad-have-an-interactive-html-bom-feature-like-kicad/1402293

Drawings and documentation
--------------------------

.. req:: Drawing editor
   :id: REQ_OUT_092
   :status: proposed
   :priority: must
   :area: OUT
   :subarea: Drawings and documentation
   :kicad: partial
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall provide a drawing editor for multi-sheet fabrication and assembly drawings.

   Altium Draftsman (views, tables, annotations, update from PCB); Allegro Documentation Editor; OrCAD X Presto LiveDoc; KiCad uses documentation layers in the board with a drawing sheet.

   Surveyed as: SRV_OUT_058.

   Sources:

   - https://www.altium.com/documentation/altium-designer/draftsman
   - https://www.altium.com/documentation/altium-designer/quicknav/draftsman-design-objects
   - https://www.ema-eda.com/wp-content/uploads/2024/04/allegro-pcb-designer-manufacturing-option.pdf
   - https://resources.pcb.cadence.com/home/unlocking-new-features-in-orcad-x-presto-a-pcb-layout-recap-faq
   - https://www.ema-eda.com/how-to-page/how-to-export-a-manufacturing-package-in-orcad/

.. req:: Drawing update from the board
   :id: REQ_OUT_093
   :status: proposed
   :priority: must
   :area: OUT
   :subarea: Drawings and documentation
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall update all linked views, tables and dimensions of a drawing from the board when the user requests it, keeping manual annotations.

   Altium Draftsman Update Board; Allegro Documentation Editor linked views; KiCad drawings are live because they share the board database. Merged from the live link of drawings to the board and the update request.

   Surveyed as: SRV_OUT_058, SRV_OUT_059.

   Sources:

   - https://www.altium.com/documentation/altium-designer/draftsman
   - https://www.altium.com/documentation/altium-designer/quicknav/draftsman-design-objects

.. req:: Drawing out-of-date detection
   :id: REQ_OUT_094
   :status: proposed
   :priority: must
   :area: OUT
   :subarea: Drawings and documentation
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall flag a drawing as out of date when the board has changed since the drawing was last updated.

   Altium Draftsman Update Board; Allegro Documentation Editor linked views; KiCad drawings are live because they share the board database.

   Surveyed as: SRV_OUT_059.

   Sources:

   - https://www.altium.com/documentation/altium-designer/draftsman
   - https://www.altium.com/documentation/altium-designer/quicknav/draftsman-design-objects

.. req:: Board fabrication view
   :id: REQ_OUT_095
   :status: proposed
   :priority: must
   :area: OUT
   :subarea: Drawings and documentation
   :kicad: partial
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall place a scaled board fabrication view on a drawing showing the board outline, cutouts, holes and selected layers.

   Altium Fabrication View and Board Region View; Allegro Documentation Editor PCB views.

   Surveyed as: SRV_OUT_060.

   Sources:

   - https://www.altium.com/documentation/altium-designer/draftsman
   - https://www.altium.com/documentation/altium-designer/quicknav/draftsman-design-objects

.. req:: Assembly views per side
   :id: REQ_OUT_096
   :status: proposed
   :priority: must
   :area: OUT
   :subarea: Drawings and documentation
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall place top and bottom assembly views on a drawing showing component outlines and reference designators, with the bottom view mirrored.

   Altium Board Assembly View (variant, rotated, mirrored); Allegro assembly drawing from assembly subclasses; KiCad F.Fab and B.Fab layers plotted with mirror.

   Surveyed as: SRV_OUT_061.

   Sources:

   - https://www.altium.com/documentation/altium-designer/draftsman
   - https://www.altium.com/documentation/altium-designer/quicknav/draftsman-design-objects
   - kicad:pcbnew/pcb_plot_params.h

.. req:: Variant-aware assembly views
   :id: REQ_OUT_097
   :status: proposed
   :priority: must
   :area: OUT
   :subarea: Drawings and documentation
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall show only the components fitted in the selected variant in assembly views.

   Altium Board Assembly View (variant, rotated, mirrored); Allegro assembly drawing from assembly subclasses; KiCad F.Fab and B.Fab layers plotted with mirror.

   Surveyed as: SRV_OUT_061.

   Sources:

   - https://www.altium.com/documentation/altium-designer/draftsman
   - https://www.altium.com/documentation/altium-designer/quicknav/draftsman-design-objects
   - kicad:pcbnew/pcb_plot_params.h

.. req:: Cross-section views
   :id: REQ_OUT_098
   :status: proposed
   :priority: should
   :area: OUT
   :subarea: Drawings and documentation
   :kicad: no
   :altium: yes
   :orcad: unknown
   :allegro: yes
   :ticad: unassessed

   ticad shall place board cross-section views on a drawing.

   Altium Section View and Detail View; Allegro Documentation Editor drawing details.

   Surveyed as: SRV_OUT_062.

   Sources:

   - https://www.altium.com/documentation/altium-designer/draftsman
   - https://www.altium.com/documentation/altium-designer/quicknav/draftsman-design-objects
   - https://www.ema-eda.com/wp-content/uploads/2024/04/allegro-pcb-designer-manufacturing-option.pdf

.. req:: Detail views
   :id: REQ_OUT_099
   :status: proposed
   :priority: should
   :area: OUT
   :subarea: Drawings and documentation
   :kicad: no
   :altium: yes
   :orcad: unknown
   :allegro: yes
   :ticad: unassessed

   ticad shall place enlarged detail views of selected regions on a drawing.

   Altium Section View and Detail View; Allegro Documentation Editor drawing details.

   Surveyed as: SRV_OUT_062.

   Sources:

   - https://www.altium.com/documentation/altium-designer/draftsman
   - https://www.altium.com/documentation/altium-designer/quicknav/draftsman-design-objects
   - https://www.ema-eda.com/wp-content/uploads/2024/04/allegro-pcb-designer-manufacturing-option.pdf

.. req:: Realistic views in drawings
   :id: REQ_OUT_100
   :status: proposed
   :priority: should
   :area: OUT
   :subarea: Drawings and documentation
   :kicad: partial
   :altium: yes
   :orcad: unknown
   :allegro: unknown
   :ticad: unassessed

   ticad shall place realistic isometric board renders on a drawing sheet.

   Altium Board Realistic View and 3D isometric view in Draftsman; KiCad uses a separate render job.

   Surveyed as: SRV_OUT_063.

   Sources:

   - https://www.altium.com/documentation/altium-designer/draftsman
   - https://www.altium.com/documentation/altium-designer/quicknav/draftsman-design-objects

.. req:: Aligned and orthogonal dimensions
   :id: REQ_OUT_101
   :status: proposed
   :priority: must
   :area: OUT
   :subarea: Drawings and documentation
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall provide aligned, horizontal and vertical linear dimensions that stay associated with board geometry.

   KiCad PCB_DIM_ALIGNED and PCB_DIM_ORTHOGONAL with board-wide dimension defaults; Altium Linear and Baseline dimensions; Allegro Dimension Environment (linear, datum).

   Surveyed as: SRV_OUT_064, SRV_BRD_133.

   Sources:

   - kicad:pcbnew/pcb_dimension.h
   - kicad:pcbnew/dialogs/panel_setup_dimensions.cpp
   - https://www.altium.com/documentation/altium-designer/draftsman
   - https://www.altium.com/documentation/altium-designer/quicknav/draftsman-design-objects
   - kicad:pcbnew/tools/pcb_actions.cpp
   - kicad:pcbnew/dialogs/dialog_dimension_properties_base.cpp

.. req:: Baseline dimensions
   :id: REQ_OUT_102
   :status: proposed
   :priority: must
   :area: OUT
   :subarea: Drawings and documentation
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall place associative baseline dimensions that update when the dimensioned geometry moves.

   KiCad PCB_DIM_ALIGNED and PCB_DIM_ORTHOGONAL with board-wide dimension defaults; Altium Linear and Baseline dimensions; Allegro Dimension Environment (linear, datum).

   Surveyed as: SRV_OUT_064, SRV_BRD_133.

   Sources:

   - kicad:pcbnew/pcb_dimension.h
   - kicad:pcbnew/dialogs/panel_setup_dimensions.cpp
   - https://www.altium.com/documentation/altium-designer/draftsman
   - https://www.altium.com/documentation/altium-designer/quicknav/draftsman-design-objects
   - kicad:pcbnew/tools/pcb_actions.cpp
   - kicad:pcbnew/dialogs/dialog_dimension_properties_base.cpp

.. req:: Dimension units and affixes
   :id: REQ_OUT_103
   :status: proposed
   :priority: must
   :area: OUT
   :subarea: Drawings and documentation
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall let the user set the units, precision, prefix and suffix of each dimension.

   KiCad PCB_DIM_ALIGNED and PCB_DIM_ORTHOGONAL with board-wide dimension defaults; Altium Linear and Baseline dimensions; Allegro Dimension Environment (linear, datum).

   Surveyed as: SRV_OUT_064.

   Sources:

   - kicad:pcbnew/pcb_dimension.h
   - kicad:pcbnew/dialogs/panel_setup_dimensions.cpp
   - https://www.altium.com/documentation/altium-designer/draftsman
   - https://www.altium.com/documentation/altium-designer/quicknav/draftsman-design-objects

.. req:: Dimension tolerances
   :id: REQ_OUT_104
   :status: proposed
   :priority: must
   :area: OUT
   :subarea: Drawings and documentation
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall display symmetric and asymmetric tolerances on dimensions.

   Altium dual units on dimensions, Layer Stack Legend, Drill Table and BOM; Allegro dimension environment tolerances; KiCad single unit with suffix.

   Surveyed as: SRV_OUT_064, SRV_OUT_069.

   Sources:

   - kicad:pcbnew/pcb_dimension.h
   - https://www.altium.com/documentation/altium-designer/draftsman
   - https://www.altium.com/documentation/altium-designer/quicknav/draftsman-design-objects

.. req:: Dual-unit display
   :id: REQ_OUT_105
   :status: proposed
   :priority: should
   :area: OUT
   :subarea: Drawings and documentation
   :kicad: partial
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall display dimensions and tables in two units at once.

   Altium dual units on dimensions, Layer Stack Legend, Drill Table and BOM; Allegro dimension environment tolerances; KiCad single unit with suffix.

   Surveyed as: SRV_OUT_069.

   Sources:

   - https://www.altium.com/documentation/altium-designer/draftsman
   - https://www.altium.com/documentation/altium-designer/quicknav/draftsman-design-objects

.. req:: Dimension arrow and text styles
   :id: REQ_OUT_106
   :status: proposed
   :priority: should
   :area: OUT
   :subarea: Drawings and documentation
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall let the user set default text and arrow styles for dimensions.

   Altium Draftsman document options and templates; Allegro dimension environment parameters; KiCad dimension defaults in board setup.

   Surveyed as: SRV_OUT_064, SRV_OUT_079.

   Sources:

   - kicad:pcbnew/dialogs/panel_setup_dimensions.cpp
   - https://www.altium.com/documentation/altium-designer/draftsman
   - https://www.altium.com/documentation/altium-designer/quicknav/draftsman-design-objects

.. req:: Drawing projection method
   :id: REQ_OUT_107
   :status: proposed
   :priority: should
   :area: OUT
   :subarea: Drawings and documentation
   :kicad: partial
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall let the user select the projection method of drawing views.

   Altium Draftsman document options and templates; Allegro dimension environment parameters; KiCad dimension defaults in board setup.

   Surveyed as: SRV_OUT_079.

   Sources:

   - kicad:pcbnew/dialogs/panel_setup_dimensions.cpp

.. req:: Angular dimensions
   :id: REQ_OUT_108
   :status: proposed
   :priority: should
   :area: OUT
   :subarea: Drawings and documentation
   :kicad: partial
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall provide angular dimensions between two lines or edges.

   Altium Angular dimension in PCB and drawings; Allegro Dimension Environment angular; KiCad has no angular dimension.

   Surveyed as: SRV_OUT_065, SRV_BRD_134.

   Sources:

   - kicad:pcbnew/pcb_dimension.h
   - https://www.altium.com/documentation/altium-designer/draftsman
   - https://www.altium.com/documentation/altium-designer/quicknav/draftsman-design-objects
   - kicad:pcbnew/tools/pcb_actions.cpp

.. req:: Radius and diameter dimensions
   :id: REQ_OUT_109
   :status: proposed
   :priority: must
   :area: OUT
   :subarea: Drawings and documentation
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall provide radius and diameter dimensions for arcs and circles.

   KiCad PCB_DIM_RADIAL and PCB_DIM_CENTER; Altium Radial and Diametral; Allegro radial and diameter.

   Surveyed as: SRV_OUT_066.

   Sources:

   - kicad:pcbnew/pcb_dimension.h

.. req:: Centre marks
   :id: REQ_OUT_110
   :status: proposed
   :priority: must
   :area: OUT
   :subarea: Drawings and documentation
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall place centre marks on arcs and circles.

   KiCad PCB_DIM_RADIAL and PCB_DIM_CENTER; Altium Radial and Diametral; Allegro radial and diameter.

   Surveyed as: SRV_OUT_066, SRV_BRD_134.

   Sources:

   - kicad:pcbnew/pcb_dimension.h
   - kicad:pcbnew/tools/pcb_actions.cpp

.. req:: Leaders
   :id: REQ_OUT_111
   :status: proposed
   :priority: must
   :area: OUT
   :subarea: Drawings and documentation
   :kicad: partial
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall provide leaders that point to board objects.

   KiCad PCB_DIM_LEADER; Altium callouts linked to BOM items or the note list; Allegro leaders and balloons.

   Surveyed as: SRV_OUT_067.

   Sources:

   - kicad:pcbnew/pcb_dimension.h
   - https://www.altium.com/documentation/altium-designer/draftsman
   - https://www.altium.com/documentation/altium-designer/quicknav/draftsman-design-objects

.. req:: Callouts to note numbers
   :id: REQ_OUT_112
   :status: proposed
   :priority: must
   :area: OUT
   :subarea: Drawings and documentation
   :kicad: partial
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall let a callout reference a note number.

   Altium callouts linked to the note list with note flags; Allegro document notes; KiCad text boxes. Merged from the flagged notes referenced from callouts.

   Surveyed as: SRV_OUT_067, SRV_OUT_072.

   Sources:

   - https://www.altium.com/documentation/altium-designer/draftsman
   - https://www.altium.com/documentation/altium-designer/quicknav/draftsman-design-objects
   - https://www.ema-eda.com/wp-content/uploads/2024/04/allegro-pcb-designer-manufacturing-option.pdf

.. req:: Callouts to BOM item numbers
   :id: REQ_OUT_113
   :status: proposed
   :priority: must
   :area: OUT
   :subarea: Drawings and documentation
   :kicad: partial
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall let a callout reference a BOM item number.

   Altium callouts linked to BOM items from the drawing BOM table; Allegro balloons.

   Surveyed as: SRV_OUT_067, SRV_OUT_074.

   Sources:

   - https://www.altium.com/documentation/altium-designer/draftsman
   - https://www.altium.com/documentation/altium-designer/quicknav/draftsman-design-objects
   - https://www.ema-eda.com/wp-content/uploads/2024/04/allegro-pcb-designer-manufacturing-option.pdf

.. req:: Ordinate dimensions
   :id: REQ_OUT_114
   :status: proposed
   :priority: should
   :area: OUT
   :subarea: Drawings and documentation
   :kicad: no
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall provide ordinate dimensions measured from a chosen datum along the X and Y axes.

   Altium ordinate dimension in PCB and drawings, attached to outline vertices; Allegro datum dimensioning; KiCad has none.

   Surveyed as: SRV_OUT_068, SRV_BRD_135.

   Sources:

   - https://altium.com/documentation/altium-designer/draftsman-ordinate-dimension
   - kicad:pcbnew/tools/pcb_actions.cpp

.. req:: Drawing sheet editor
   :id: REQ_OUT_115
   :status: proposed
   :priority: must
   :area: OUT
   :subarea: Drawings and documentation
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall provide an editor for user-defined drawing sheets with frame, zones, title block and logos.

   KiCad Drawing Sheet Editor (.kicad_wks) with text variables; Altium sheet templates (.DwsDot) and document templates (.DwfDot); Allegro format symbols and title blocks.

   Surveyed as: SRV_OUT_070.

   Sources:

   - kicad:pagelayout_editor/
   - https://www.altium.com/documentation/altium-designer/draftsman
   - https://www.altium.com/documentation/altium-designer/quicknav/draftsman-design-objects

.. req:: Drawing sheet variable fields
   :id: REQ_OUT_116
   :status: proposed
   :priority: must
   :area: OUT
   :subarea: Drawings and documentation
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall resolve drawing sheet fields, including the project revision, from project and board variables.

   KiCad text variables in drawing sheets and the title block revision field; Altium sheet template parameters; Allegro documentation revisions. Merged from revision propagation to title blocks.

   Surveyed as: SRV_OUT_070, SRV_OUT_108.

   Sources:

   - kicad:pagelayout_editor/
   - https://www.altium.com/documentation/altium-designer/draftsman
   - https://www.altium.com/documentation/altium-designer/quicknav/draftsman-design-objects
   - https://www.altium.com/documentation/altium-designer/tutorial/output-documentation-project-release

.. req:: Revision history block
   :id: REQ_OUT_117
   :status: proposed
   :priority: should
   :area: OUT
   :subarea: Drawings and documentation
   :kicad: partial
   :altium: yes
   :orcad: unknown
   :allegro: yes
   :ticad: unassessed

   ticad shall fill a revision history block on drawing sheets from project revision data.

   Altium drawing revision table and title block parameters; Allegro documentation revisions (Cadence update PCB documentation revisions); KiCad uses text variables only.

   Surveyed as: SRV_OUT_071.

   Sources:

   - https://www.eenewseurope.com/en/cadence-updates-allegro-with-pcb-documentation-revisions/

.. req:: Numbered note lists
   :id: REQ_OUT_118
   :status: proposed
   :priority: must
   :area: OUT
   :subarea: Drawings and documentation
   :kicad: partial
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall provide numbered note lists on drawings.

   Altium Note and Note List; Allegro Documentation Editor document notes; KiCad text boxes.

   Surveyed as: SRV_OUT_072.

   Sources:

   - https://www.altium.com/documentation/altium-designer/draftsman
   - https://www.altium.com/documentation/altium-designer/quicknav/draftsman-design-objects
   - https://www.ema-eda.com/wp-content/uploads/2024/04/allegro-pcb-designer-manufacturing-option.pdf

.. req:: Notes from templates
   :id: REQ_OUT_119
   :status: proposed
   :priority: must
   :area: OUT
   :subarea: Drawings and documentation
   :kicad: partial
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall generate drawing notes from user-defined templates populated with board data such as material, thickness, finish and class.

   Altium note templates and note library; Allegro Documentation Editor note templates; KiCad uses text variables. Merged from reusable note templates and notes generated from board data.

   Surveyed as: SRV_OUT_072, SRV_OUT_116.

   Sources:

   - https://www.ema-eda.com/wp-content/uploads/2024/04/allegro-pcb-designer-manufacturing-option.pdf
   - https://www.altium.com/documentation/altium-designer/draftsman
   - https://www.altium.com/documentation/altium-designer/quicknav/draftsman-design-objects

.. req:: Layer stack table
   :id: REQ_OUT_120
   :status: proposed
   :priority: must
   :area: OUT
   :subarea: Drawings and documentation
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall place a layer stack table listing layer name, type, material, thickness, Dk, Df, copper weight and finish on a drawing and update it automatically.

   KiCad Add Stackup Table (board graphic table); Altium Layer Stack Table and graphical Layer Stack Legend including drill and back-drill pairs; Allegro cross-section chart.

   Surveyed as: SRV_OUT_073.

   Sources:

   - kicad:pcbnew/tools/pcb_control.cpp
   - kicad:pcbnew/board_stackup_manager/board_stackup_reporter.cpp
   - https://www.altium.com/documentation/altium-designer/draftsman
   - https://www.altium.com/documentation/altium-designer/quicknav/draftsman-design-objects

.. req:: Parts list table
   :id: REQ_OUT_121
   :status: proposed
   :priority: should
   :area: OUT
   :subarea: Drawings and documentation
   :kicad: no
   :altium: yes
   :orcad: unknown
   :allegro: yes
   :ticad: unassessed

   ticad shall place a parts list table on a drawing from board data and the selected variant.

   Altium Draftsman BOM table; Allegro Documentation Editor parts list.

   Surveyed as: SRV_OUT_074.

   Sources:

   - https://www.altium.com/documentation/altium-designer/draftsman
   - https://www.altium.com/documentation/altium-designer/quicknav/draftsman-design-objects
   - https://www.ema-eda.com/wp-content/uploads/2024/04/allegro-pcb-designer-manufacturing-option.pdf

.. req:: User tables
   :id: REQ_OUT_122
   :status: proposed
   :priority: should
   :area: OUT
   :subarea: Drawings and documentation
   :kicad: yes
   :altium: yes
   :orcad: unknown
   :allegro: partial
   :ticad: unassessed

   ticad shall provide tables with user-defined content.

   KiCad PCB tables (Draw Tables); Altium generic table and Transmission Line Table.

   Surveyed as: SRV_OUT_075.

   Sources:

   - kicad:pcbnew/pcb_table.h
   - https://www.altium.com/documentation/altium-designer/draftsman
   - https://www.altium.com/documentation/altium-designer/quicknav/draftsman-design-objects

.. req:: Impedance tables on drawings
   :id: REQ_OUT_123
   :status: proposed
   :priority: should
   :area: OUT
   :subarea: Drawings and documentation
   :kicad: yes
   :altium: yes
   :orcad: unknown
   :allegro: partial
   :ticad: unassessed

   ticad shall generate a transmission line impedance table on a drawing.

   KiCad PCB tables (Draw Tables); Altium generic table and Transmission Line Table.

   Surveyed as: SRV_OUT_075.

   Sources:

   - kicad:pcbnew/pcb_table.h
   - https://www.altium.com/documentation/altium-designer/draftsman
   - https://www.altium.com/documentation/altium-designer/quicknav/draftsman-design-objects

.. req:: Drawing text and graphics
   :id: REQ_OUT_124
   :status: proposed
   :priority: should
   :area: OUT
   :subarea: Drawings and documentation
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall place text boxes, lines, shapes and images on drawings.

   KiCad text boxes, image import and DXF import; Altium DXF import and graphics in drawings.

   Surveyed as: SRV_OUT_076.

   Sources:

   - kicad:pcbnew/pcb_textbox.h
   - https://www.altium.com/documentation/altium-designer/draftsman
   - https://www.altium.com/documentation/altium-designer/quicknav/draftsman-design-objects

.. req:: DXF import into drawings
   :id: REQ_OUT_125
   :status: proposed
   :priority: should
   :area: OUT
   :subarea: Drawings and documentation
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall import DXF graphics into drawings.

   KiCad text boxes, image import and DXF import; Altium DXF import and graphics in drawings.

   Surveyed as: SRV_OUT_076.

   Sources:

   - kicad:pcbnew/pcb_textbox.h
   - https://www.altium.com/documentation/altium-designer/draftsman
   - https://www.altium.com/documentation/altium-designer/quicknav/draftsman-design-objects

.. req:: Barcodes and QR codes
   :id: REQ_OUT_126
   :status: proposed
   :priority: could
   :area: OUT
   :subarea: Drawings and documentation
   :kicad: yes
   :altium: partial
   :orcad: unknown
   :allegro: unknown
   :ticad: unassessed

   ticad shall place barcodes and QR codes whose content is fixed text or a variable such as serial number or revision.

   KiCad 10 Add Barcode; Altium uses fonts or scripts.

   Surveyed as: SRV_OUT_077.

   Sources:

   - kicad:pcbnew/pcb_barcode.h

.. req:: Drawing PDF export
   :id: REQ_OUT_127
   :status: proposed
   :priority: must
   :area: OUT
   :subarea: Drawings and documentation
   :kicad: yes
   :altium: partial
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall export drawings to multi-page PDF files.

   Altium drawing export to PDF (DXF export not supported per Altium FAQ); Allegro Documentation Editor PDF and DXF; KiCad plots to PDF and DXF.

   Surveyed as: SRV_OUT_078.

   Sources:

   - https://www.altium.com/documentation/altium-designer/draftsman
   - https://www.altium.com/documentation/altium-designer/quicknav/draftsman-design-objects

.. req:: Drawing DXF export
   :id: REQ_OUT_128
   :status: proposed
   :priority: must
   :area: OUT
   :subarea: Drawings and documentation
   :kicad: yes
   :altium: partial
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall export drawings to DXF files.

   Altium drawing export to PDF (DXF export not supported per Altium FAQ); Allegro Documentation Editor PDF and DXF; KiCad plots to PDF and DXF.

   Surveyed as: SRV_OUT_078.

   Sources:

   - https://www.altium.com/documentation/altium-designer/draftsman
   - https://www.altium.com/documentation/altium-designer/quicknav/draftsman-design-objects

.. req:: Drawing printing at scale
   :id: REQ_OUT_129
   :status: proposed
   :priority: must
   :area: OUT
   :subarea: Drawings and documentation
   :kicad: yes
   :altium: partial
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall print drawings at a user-selected scale.

   Altium drawing export to PDF (DXF export not supported per Altium FAQ); Allegro Documentation Editor PDF and DXF; KiCad plots to PDF and DXF.

   Surveyed as: SRV_OUT_078.

   Sources:

   - https://www.altium.com/documentation/altium-designer/draftsman
   - https://www.altium.com/documentation/altium-designer/quicknav/draftsman-design-objects

Panelization
------------

.. req:: Panel definition
   :id: REQ_OUT_130
   :status: proposed
   :priority: should
   :area: OUT
   :subarea: Panelization
   :kicad: no
   :altium: yes
   :orcad: unknown
   :allegro: yes
   :ticad: unassessed

   ticad shall build a manufacturing panel from one or more boards placed as step-and-repeat instances with user-defined spacing, rotation and mirroring.

   Altium Embedded Board Array (rows, columns, spacing, multiple different boards); Allegro Panel Editor in the Manufacturing Option, driven by IPC-2581 data; KiCad has no native panelization.

   Surveyed as: SRV_OUT_080.

   Sources:

   - https://www.altium.com/documentation/altium-designer/board-panelization
   - https://www.ema-eda.com/wp-content/uploads/2024/04/allegro-pcb-designer-manufacturing-option.pdf

.. req:: Linked panel updates
   :id: REQ_OUT_131
   :status: proposed
   :priority: should
   :area: OUT
   :subarea: Panelization
   :kicad: no
   :altium: yes
   :orcad: unknown
   :allegro: partial
   :ticad: unassessed

   ticad shall update panel instances from their source board when the source board changes.

   Altium Embedded Board Array refreshes from the source on reopen.

   Surveyed as: SRV_OUT_081.

   Sources:

   - https://www.altium.com/documentation/altium-designer/board-panelization

.. req:: Panel rails and frame
   :id: REQ_OUT_132
   :status: proposed
   :priority: should
   :area: OUT
   :subarea: Panelization
   :kicad: no
   :altium: partial
   :orcad: unknown
   :allegro: yes
   :ticad: unassessed

   ticad shall add rails of user-defined width on the sides of a panel that the user selects.

   Altium manual panel outline; Allegro Panel Editor panel definition.

   Surveyed as: SRV_OUT_082.

   Sources:

   - https://www.altium.com/documentation/altium-designer/board-panelization
   - https://www.ema-eda.com/wp-content/uploads/2024/04/allegro-pcb-designer-manufacturing-option.pdf

.. req:: Breakaway tabs and mouse bites
   :id: REQ_OUT_133
   :status: proposed
   :priority: should
   :area: OUT
   :subarea: Panelization
   :kicad: no
   :altium: partial
   :orcad: unknown
   :allegro: yes
   :ticad: unassessed

   ticad shall generate breakaway tabs with perforation holes of user-defined tab width, hole size and pitch.

   Altium mouse bites as rows of unplated pads placed manually; Allegro Panel Editor.

   Surveyed as: SRV_OUT_083.

   Sources:

   - https://resources.altium.com/p/mouse-bites-and-v-scores-how-depanelize-pcbs

.. req:: V-score lines
   :id: REQ_OUT_134
   :status: proposed
   :priority: should
   :area: OUT
   :subarea: Panelization
   :kicad: no
   :altium: partial
   :orcad: unknown
   :allegro: yes
   :ticad: unassessed

   ticad shall define edge-to-edge V-score lines with depth and angle annotations.

   Altium V-score lines on mechanical layers; Allegro Panel Editor.

   Surveyed as: SRV_OUT_084.

   Sources:

   - https://resources.altium.com/p/mouse-bites-and-v-scores-how-depanelize-pcbs

.. req:: V-score output layer
   :id: REQ_OUT_135
   :status: proposed
   :priority: should
   :area: OUT
   :subarea: Panelization
   :kicad: no
   :altium: partial
   :orcad: unknown
   :allegro: yes
   :ticad: unassessed

   ticad shall write V-score lines on a dedicated output layer.

   Altium V-score lines on mechanical layers; Allegro Panel Editor.

   Surveyed as: SRV_OUT_084.

   Sources:

   - https://resources.altium.com/p/mouse-bites-and-v-scores-how-depanelize-pcbs

.. req:: Panel router path
   :id: REQ_OUT_136
   :status: proposed
   :priority: could
   :area: OUT
   :subarea: Panelization
   :kicad: no
   :altium: partial
   :orcad: unknown
   :allegro: yes
   :ticad: unassessed

   ticad shall generate the routing channel and mill path between boards for a user-defined tool diameter.

   Allegro NC route for panels; Altium is manual.

   Surveyed as: SRV_OUT_085.

   Sources:

   - https://www.ema-eda.com/wp-content/uploads/2024/04/allegro-pcb-designer-manufacturing-option.pdf

.. req:: Panel fiducials
   :id: REQ_OUT_137
   :status: proposed
   :priority: should
   :area: OUT
   :subarea: Panelization
   :kicad: no
   :altium: partial
   :orcad: unknown
   :allegro: yes
   :ticad: unassessed

   ticad shall place global fiducials on panel rails at user-defined positions.

   Allegro Panel Editor; Altium manual placement on the panel.

   Surveyed as: SRV_OUT_086.

   Sources:

   - https://www.ema-eda.com/wp-content/uploads/2024/04/allegro-pcb-designer-manufacturing-option.pdf

.. req:: Panel tooling holes
   :id: REQ_OUT_138
   :status: proposed
   :priority: should
   :area: OUT
   :subarea: Panelization
   :kicad: no
   :altium: partial
   :orcad: unknown
   :allegro: yes
   :ticad: unassessed

   ticad shall place tooling holes on panel rails at user-defined positions.

   Allegro Panel Editor; Altium manual placement on the panel.

   Surveyed as: SRV_OUT_086.

   Sources:

   - https://www.ema-eda.com/wp-content/uploads/2024/04/allegro-pcb-designer-manufacturing-option.pdf

.. req:: Panel labels
   :id: REQ_OUT_139
   :status: proposed
   :priority: could
   :area: OUT
   :subarea: Panelization
   :kicad: no
   :altium: partial
   :orcad: unknown
   :allegro: partial
   :ticad: unassessed

   ticad shall add panel labels with date and serial fields to a panel.

   Allegro Panel Editor documentation; Altium manual coupons.

   Surveyed as: SRV_OUT_087.

   Sources:

   - https://www.ema-eda.com/wp-content/uploads/2024/04/allegro-pcb-designer-manufacturing-option.pdf

.. req:: Impedance test coupons
   :id: REQ_OUT_140
   :status: proposed
   :priority: could
   :area: OUT
   :subarea: Panelization
   :kicad: no
   :altium: partial
   :orcad: unknown
   :allegro: partial
   :ticad: unassessed

   ticad shall add impedance test coupons to a panel.

   Allegro Panel Editor documentation; Altium manual coupons.

   Surveyed as: SRV_OUT_087.

   Sources:

   - https://www.ema-eda.com/wp-content/uploads/2024/04/allegro-pcb-designer-manufacturing-option.pdf

.. req:: Panel design rule check
   :id: REQ_OUT_141
   :status: proposed
   :priority: should
   :area: OUT
   :subarea: Panelization
   :kicad: no
   :altium: partial
   :orcad: unknown
   :allegro: partial
   :ticad: unassessed

   ticad shall check the clearance of panel spacing, tabs and score lines to components and copper.

   Altium runs DRC on the panel document; Allegro DFM checks.

   Surveyed as: SRV_OUT_088.

   Sources:

   - https://www.altium.com/documentation/altium-designer/board-panelization

.. req:: Panel outputs
   :id: REQ_OUT_142
   :status: proposed
   :priority: should
   :area: OUT
   :subarea: Panelization
   :kicad: no
   :altium: yes
   :orcad: unknown
   :allegro: yes
   :ticad: unassessed

   ticad shall generate Gerber, drill, ODB++, IPC-2581 and placement outputs for a panel, with per-instance reference designators in placement files.

   Altium panel PCB generates its own outputs; Allegro Panel Editor panel data.

   Surveyed as: SRV_OUT_089.

   Sources:

   - https://www.altium.com/documentation/altium-designer/board-panelization

.. req:: Panel fabrication drawing
   :id: REQ_OUT_143
   :status: proposed
   :priority: should
   :area: OUT
   :subarea: Panelization
   :kicad: no
   :altium: yes
   :orcad: unknown
   :allegro: yes
   :ticad: unassessed

   ticad shall produce a panel fabrication drawing with array dimensions, rails, tabs and score annotations.

   Altium panel fabrication drawing; Allegro Panel Editor documentation.

   Surveyed as: SRV_OUT_090.

   Sources:

   - https://resources.altium.com/p/how-create-pcb-panel-fabrication-drawing-draftsman

Output management and automation
--------------------------------

.. req:: Output job definitions
   :id: REQ_OUT_144
   :status: proposed
   :priority: must
   :area: OUT
   :subarea: Output management and automation
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall let the user define an output job as a named, ordered list of output generators, each with its own variant, data source and parameters.

   Altium OutJob with output categories; KiCad jobsets; OrCAD X batch manufacturing generator and Export to Manufacturing; Allegro Export to Manufacturing. Merged from per-output data source and parameter selection.

   Surveyed as: SRV_OUT_091, SRV_OUT_093.

   Sources:

   - kicad:common/jobs/jobset.h
   - https://altium.com/documentation/altium-designer/preparing-manufacturing-data-with-output-jobs
   - https://resources.pcb.cadence.com/home/unlocking-new-features-in-orcad-x-presto-a-pcb-layout-recap-faq
   - https://www.ema-eda.com/how-to-page/how-to-export-a-manufacturing-package-in-orcad/

.. req:: Output job text storage
   :id: REQ_OUT_145
   :status: proposed
   :priority: must
   :area: OUT
   :subarea: Output management and automation
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall store output job definitions as human-readable text files in the project.

   KiCad .kicad_jobset JSON; Altium .OutJob text. Merged from the storage of output jobs in the project and their readable, versionable form.

   Surveyed as: SRV_OUT_091, SRV_OUT_105.

   Sources:

   - kicad:common/jobs/jobset.h
   - kicad:common/jobs/jobset.cpp
   - https://altium.com/documentation/altium-designer/preparing-manufacturing-data-with-output-jobs

.. req:: Output job import
   :id: REQ_OUT_146
   :status: proposed
   :priority: should
   :area: OUT
   :subarea: Output management and automation
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall import an output job definition from another project.

   KiCad .kicad_jobset JSON; Altium .OutJob text. Merged from reuse of output jobs across projects and their import between projects.

   Surveyed as: SRV_OUT_091, SRV_OUT_105.

   Sources:

   - kicad:common/jobs/jobset.cpp
   - https://altium.com/documentation/altium-designer/preparing-manufacturing-data-with-output-jobs

.. req:: Output path and name templates
   :id: REQ_OUT_147
   :status: proposed
   :priority: must
   :area: OUT
   :subarea: Output management and automation
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall build output paths and file names from a user-defined template using the project name, revision, variant, date, layer and board title.

   KiCad text variables in output paths; Altium output path templates with parameters; Allegro names files by film. Merged from the file naming template and the path and name variables.

   Surveyed as: SRV_OUT_009, SRV_OUT_094, SRV_OUT_108.

   Sources:

   - kicad:common/jobs/job.h
   - kicad:pcbnew/pcb_plot_params.h
   - kicad:pcbnew/dialogs/dialog_plot.cpp
   - kicad:common/plotters/
   - https://altium.com/documentation/altium-designer/preparing-manufacturing-data-with-output-jobs

.. req:: Output folder destination
   :id: REQ_OUT_148
   :status: proposed
   :priority: must
   :area: OUT
   :subarea: Output management and automation
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall write output job results into folders whose paths come from user-defined templates.

   Altium Output Containers (PDF, Folder Structure, Video; output path templates); KiCad jobset outputs (folder, archive); OrCAD X Export to Manufacturing archive.

   Surveyed as: SRV_OUT_092.

   Sources:

   - kicad:common/jobs/jobs_output_folder.h
   - https://altium.com/documentation/altium-designer/preparing-manufacturing-data-with-output-jobs

.. req:: Output zip archive
   :id: REQ_OUT_149
   :status: proposed
   :priority: must
   :area: OUT
   :subarea: Output management and automation
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall write output job results, including fabrication, assembly and drawing outputs, into a single zip archive.

   OrCAD X Export to Manufacturing zips outputs; Altium release package; KiCad jobset archive output. Merged from bundling the manufacturing deliverables into a single package.

   Surveyed as: SRV_OUT_092, SRV_OUT_110.

   Sources:

   - kicad:common/jobs/jobs_output_archive.h
   - https://resources.pcb.cadence.com/home/unlocking-new-features-in-orcad-x-presto-a-pcb-layout-recap-faq
   - https://www.ema-eda.com/how-to-page/how-to-export-a-manufacturing-package-in-orcad/

.. req:: Combined PDF destination
   :id: REQ_OUT_150
   :status: proposed
   :priority: must
   :area: OUT
   :subarea: Output management and automation
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall combine PDF outputs of an output job into one PDF file.

   Altium Output Containers (PDF container for combined PDFs).

   Surveyed as: SRV_OUT_092.

   Sources:

   - https://altium.com/documentation/altium-designer/preparing-manufacturing-data-with-output-jobs

.. req:: Package manifest with checksums
   :id: REQ_OUT_151
   :status: proposed
   :priority: must
   :area: OUT
   :subarea: Output management and automation
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall write a manifest with a checksum for each file into a manufacturing package.

   Gerber X2 writes an .MD5 attribute per file; OrCAD X Export to Manufacturing zips outputs with a readme; Altium release package.

   Surveyed as: SRV_OUT_110.

   Sources:

   - kicad:common/jobs/jobs_output_archive.h
   - https://resources.pcb.cadence.com/home/unlocking-new-features-in-orcad-x-presto-a-pcb-layout-recap-faq
   - https://www.ema-eda.com/how-to-page/how-to-export-a-manufacturing-package-in-orcad/

.. req:: Single-action batch generation
   :id: REQ_OUT_152
   :status: proposed
   :priority: must
   :area: OUT
   :subarea: Output management and automation
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall generate all outputs of an output job in one user action.

   Altium Generate content per container; KiCad Jobsets Generate All Outputs with status; OrCAD X Presto batch.

   Surveyed as: SRV_OUT_095.

   Sources:

   - kicad:common/jobs/jobset.h
   - https://altium.com/documentation/altium-designer/preparing-manufacturing-data-with-output-jobs

.. req:: Per-output generation status
   :id: REQ_OUT_153
   :status: proposed
   :priority: must
   :area: OUT
   :subarea: Output management and automation
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall report success or failure for each output of an output job.

   Altium Generate content per container; KiCad Jobsets Generate All Outputs with status; OrCAD X Presto batch.

   Surveyed as: SRV_OUT_095.

   Sources:

   - kicad:common/jobs/jobset.h
   - https://altium.com/documentation/altium-designer/preparing-manufacturing-data-with-output-jobs

.. req:: Command-line exports
   :id: REQ_OUT_154
   :status: proposed
   :priority: must
   :area: OUT
   :subarea: Output management and automation
   :kicad: partial
   :altium: partial
   :orcad: partial
   :allegro: partial
   :ticad: unassessed

   ticad shall run each individual export from the command line without the graphical interface.

   KiCad 'kicad-cli pcb export gerbers\|drill\|pos\|odb\|ipc2581\|ipcd356\|gencad\|dxf\|svg\|pdf\|3d\|stats', 'kicad-cli pcb render' and 'kicad-cli jobset run'; Allegro batch via scripts and command-line utilities; Altium generation is GUI or Altium 365 server based.

   Surveyed as: SRV_OUT_096.

   Sources:

   - kicad:kicad/cli/
   - kicad:kicad/cli/command_jobset_run.cpp

.. req:: Command-line output jobs
   :id: REQ_OUT_155
   :status: proposed
   :priority: must
   :area: OUT
   :subarea: Output management and automation
   :kicad: partial
   :altium: partial
   :orcad: partial
   :allegro: partial
   :ticad: unassessed

   ticad shall run a whole output job from the command line without the graphical interface.

   KiCad 'kicad-cli pcb export gerbers\|drill\|pos\|odb\|ipc2581\|ipcd356\|gencad\|dxf\|svg\|pdf\|3d\|stats', 'kicad-cli pcb render' and 'kicad-cli jobset run'; Allegro batch via scripts and command-line utilities; Altium generation is GUI or Altium 365 server based.

   Surveyed as: SRV_OUT_096.

   Sources:

   - kicad:kicad/cli/
   - kicad:kicad/cli/command_jobset_run.cpp

.. req:: DRC validation step
   :id: REQ_OUT_156
   :status: proposed
   :priority: must
   :area: OUT
   :subarea: Output management and automation
   :kicad: yes
   :altium: yes
   :orcad: unknown
   :allegro: partial
   :ticad: unassessed

   ticad shall run DRC as a validation step of an output job.

   Altium Validation Outputs (Design Rules Check, Electrical Rules Check, Differences Report, Footprint Comparison) with HTML reports; KiCad DRC job in jobsets with fail on error; Allegro DFM checker.

   Surveyed as: SRV_OUT_097.

   Sources:

   - kicad:common/jobs/job_pcb_drc.h
   - https://altium.com/documentation/altium-designer/preparing-manufacturing-data-with-output-jobs

.. req:: Netlist consistency validation step
   :id: REQ_OUT_157
   :status: proposed
   :priority: must
   :area: OUT
   :subarea: Output management and automation
   :kicad: yes
   :altium: yes
   :orcad: unknown
   :allegro: partial
   :ticad: unassessed

   ticad shall check consistency between the board and the netlist as a validation step of an output job.

   Altium Validation Outputs (Design Rules Check, Electrical Rules Check, Differences Report, Footprint Comparison) with HTML reports; KiCad DRC job in jobsets with fail on error; Allegro DFM checker.

   Surveyed as: SRV_OUT_097.

   Sources:

   - kicad:common/jobs/job_pcb_drc.h
   - https://altium.com/documentation/altium-designer/preparing-manufacturing-data-with-output-jobs

.. req:: Outputs-up-to-date validation step
   :id: REQ_OUT_158
   :status: proposed
   :priority: must
   :area: OUT
   :subarea: Output management and automation
   :kicad: yes
   :altium: yes
   :orcad: unknown
   :allegro: partial
   :ticad: unassessed

   ticad shall check that outputs are newer than the design as a validation step of an output job.

   Altium Validation Outputs (Design Rules Check, Electrical Rules Check, Differences Report, Footprint Comparison) with HTML reports; KiCad DRC job in jobsets with fail on error; Allegro DFM checker.

   Surveyed as: SRV_OUT_097.

   Sources:

   - kicad:common/jobs/job_pcb_drc.h
   - https://altium.com/documentation/altium-designer/preparing-manufacturing-data-with-output-jobs

.. req:: Generation stop on validation failure
   :id: REQ_OUT_159
   :status: proposed
   :priority: must
   :area: OUT
   :subarea: Output management and automation
   :kicad: yes
   :altium: yes
   :orcad: partial
   :allegro: partial
   :ticad: unassessed

   ticad shall stop output generation and release when a validation step of an output job fails.

   KiCad DRC job with fail on error; Altium Project Releaser validates before release. Merged from the release validation stage.

   Surveyed as: SRV_OUT_097, SRV_OUT_106.

   Sources:

   - kicad:common/jobs/job_pcb_drc.h
   - https://altium.com/documentation/altium-designer/preparing-manufacturing-data-with-output-jobs
   - https://www.altium.com/documentation/altium-designer/tutorial/output-documentation-project-release

.. req:: Custom copy step
   :id: REQ_OUT_160
   :status: proposed
   :priority: should
   :area: OUT
   :subarea: Output management and automation
   :kicad: yes
   :altium: partial
   :orcad: unknown
   :allegro: partial
   :ticad: unassessed

   ticad shall copy files as a step of an output job.

   KiCad special jobs Copy files and Execute command; Altium scripts in OutJob with limits.

   Surveyed as: SRV_OUT_098.

   Sources:

   - kicad:common/jobs/job_special_copyfiles.h
   - kicad:common/jobs/job_special_execute.h

.. req:: Custom command step
   :id: REQ_OUT_161
   :status: proposed
   :priority: should
   :area: OUT
   :subarea: Output management and automation
   :kicad: yes
   :altium: partial
   :orcad: unknown
   :allegro: partial
   :ticad: unassessed

   ticad shall run an external command with project variables as a step of an output job.

   KiCad special jobs Copy files and Execute command; Altium scripts in OutJob with limits.

   Surveyed as: SRV_OUT_098.

   Sources:

   - kicad:common/jobs/job_special_copyfiles.h
   - kicad:common/jobs/job_special_execute.h

.. req:: Board output settings in jobs
   :id: REQ_OUT_162
   :status: proposed
   :priority: should
   :area: OUT
   :subarea: Output management and automation
   :kicad: yes
   :altium: yes
   :orcad: unknown
   :allegro: yes
   :ticad: unassessed

   ticad shall let an output job use the output settings stored with the board.

   KiCad m_useBoardPlotParams.

   Surveyed as: SRV_OUT_099.

   Sources:

   - kicad:common/jobs/job_export_pcb_gerbers.h

.. req:: Per-job setting override
   :id: REQ_OUT_163
   :status: proposed
   :priority: should
   :area: OUT
   :subarea: Output management and automation
   :kicad: yes
   :altium: yes
   :orcad: unknown
   :allegro: yes
   :ticad: unassessed

   ticad shall let an output job override the output settings stored with the board.

   KiCad m_useBoardPlotParams.

   Surveyed as: SRV_OUT_099.

   Sources:

   - kicad:common/jobs/job_export_pcb_gerbers.h

.. req:: Fabrication data viewer
   :id: REQ_OUT_164
   :status: proposed
   :priority: must
   :area: OUT
   :subarea: Output management and automation
   :kicad: yes
   :altium: yes
   :orcad: partial
   :allegro: partial
   :ticad: unassessed

   ticad shall display Gerber (X1, X2 and X3), Excellon and job files with a visibility toggle for each layer.

   KiCad GerbView (open files, zip, job file; sketch, XOR and opacity modes; D-code list; flip); Altium CAMtastic; Allegro and OrCAD X load artwork through File, Import, Artwork.

   Surveyed as: SRV_OUT_100.

   Sources:

   - kicad:gerbview/
   - kicad:gerbview/tools/gerbview_actions.cpp

.. req:: Viewer measurement
   :id: REQ_OUT_165
   :status: proposed
   :priority: must
   :area: OUT
   :subarea: Output management and automation
   :kicad: yes
   :altium: yes
   :orcad: partial
   :allegro: partial
   :ticad: unassessed

   ticad shall measure distances between points in the fabrication data viewer.

   KiCad GerbView (open files, zip, job file; sketch, XOR and opacity modes; D-code list; flip); Altium CAMtastic; Allegro and OrCAD X load artwork through File, Import, Artwork.

   Surveyed as: SRV_OUT_100.

   Sources:

   - kicad:gerbview/
   - kicad:gerbview/tools/gerbview_actions.cpp

.. req:: Viewer display modes
   :id: REQ_OUT_166
   :status: proposed
   :priority: must
   :area: OUT
   :subarea: Output management and automation
   :kicad: yes
   :altium: yes
   :orcad: partial
   :allegro: partial
   :ticad: unassessed

   ticad shall display fabrication data in sketch, exclusive-or and opacity modes.

   KiCad GerbView (open files, zip, job file; sketch, XOR and opacity modes; D-code list; flip); Altium CAMtastic; Allegro and OrCAD X load artwork through File, Import, Artwork.

   Surveyed as: SRV_OUT_100.

   Sources:

   - kicad:gerbview/
   - kicad:gerbview/tools/gerbview_actions.cpp

.. req:: Viewer attribute highlighting
   :id: REQ_OUT_167
   :status: proposed
   :priority: should
   :area: OUT
   :subarea: Output management and automation
   :kicad: yes
   :altium: partial
   :orcad: unknown
   :allegro: unknown
   :ticad: unassessed

   ticad shall show and highlight the net, component, pin, aperture function and D-code attributes of X2 and X3 objects in the fabrication data viewer.

   KiCad GerbView Highlight Net, Component, Attribute and D-code.

   Surveyed as: SRV_OUT_101.

   Sources:

   - kicad:gerbview/tools/gerbview_actions.cpp

.. req:: Output comparison with the board
   :id: REQ_OUT_168
   :status: proposed
   :priority: should
   :area: OUT
   :subarea: Output management and automation
   :kicad: no
   :altium: yes
   :orcad: unknown
   :allegro: unknown
   :ticad: unassessed

   ticad shall compare generated fabrication data against the board and report the differences.

   Altium CAMtastic netlist compare and Altium 365 Gerber compare; Allegro artwork compare and IPC-2581 compare are unverified.

   Surveyed as: SRV_OUT_102.

   Sources:

   - https://altium.com/documentation/altium-designer/preparing-manufacturing-data-with-output-jobs

.. req:: Release comparison
   :id: REQ_OUT_169
   :status: proposed
   :priority: should
   :area: OUT
   :subarea: Output management and automation
   :kicad: no
   :altium: yes
   :orcad: unknown
   :allegro: partial
   :ticad: unassessed

   ticad shall compare two releases of the design and their outputs and write a change report.

   Altium 365 compare; Allegro design compare. Merged from the comparison of generated data with a previous release and the release comparison.

   Surveyed as: SRV_OUT_102, SRV_OUT_111.

   Sources:

   - https://altium.com/documentation/altium-designer/preparing-manufacturing-data-with-output-jobs
   - https://www.altium.com/documentation/altium-designer/tutorial/output-documentation-project-release

.. req:: Output preview
   :id: REQ_OUT_170
   :status: proposed
   :priority: should
   :area: OUT
   :subarea: Output management and automation
   :kicad: partial
   :altium: yes
   :orcad: partial
   :allegro: partial
   :ticad: unassessed

   ticad shall preview each output before the user writes it.

   Altium preview in output job and PDF; KiCad has no preview in the plot dialog and shows GerbView afterwards; Allegro artwork preview.

   Surveyed as: SRV_OUT_103.

   Sources:

   - https://altium.com/documentation/altium-designer/preparing-manufacturing-data-with-output-jobs

.. req:: Stale output detection
   :id: REQ_OUT_171
   :status: proposed
   :priority: should
   :area: OUT
   :subarea: Output management and automation
   :kicad: no
   :altium: yes
   :orcad: unknown
   :allegro: unknown
   :ticad: unassessed

   ticad shall flag generated outputs that are older than the design as stale.

   Altium Project Releaser and output status; KiCad has none.

   Surveyed as: SRV_OUT_104.

   Sources:

   - https://www.altium.com/documentation/altium-designer/tutorial/output-documentation-project-release

Release and archiving
---------------------

.. req:: Release output generation
   :id: REQ_OUT_172
   :status: proposed
   :priority: should
   :area: OUT
   :subarea: Release and archiving
   :kicad: no
   :altium: yes
   :orcad: partial
   :allegro: partial
   :ticad: unassessed

   ticad shall generate all configured outputs of a release into a clean output folder.

   Altium Project Releaser (prepare, validate, review, release; to a workspace with revision); Allegro X Pulse and EDM release flows; KiCad has none beyond jobsets.

   Surveyed as: SRV_OUT_106.

   Sources:

   - https://www.altium.com/documentation/altium-designer/tutorial/output-documentation-project-release
   - https://resources.altium.com/p/project-releaser

.. req:: Numbered release freeze
   :id: REQ_OUT_173
   :status: proposed
   :priority: should
   :area: OUT
   :subarea: Release and archiving
   :kicad: no
   :altium: yes
   :orcad: partial
   :allegro: partial
   :ticad: unassessed

   ticad shall freeze the generated outputs of a release under a release number.

   Altium Project Releaser (prepare, validate, review, release; to a workspace with revision); Allegro X Pulse and EDM release flows; KiCad has none beyond jobsets.

   Surveyed as: SRV_OUT_106.

   Sources:

   - https://www.altium.com/documentation/altium-designer/tutorial/output-documentation-project-release
   - https://resources.altium.com/p/project-releaser

.. req:: Release working copy check
   :id: REQ_OUT_174
   :status: proposed
   :priority: should
   :area: OUT
   :subarea: Release and archiving
   :kicad: no
   :altium: yes
   :orcad: unknown
   :allegro: unknown
   :ticad: unassessed

   ticad shall warn the user when a release starts while the design has unsaved or uncommitted changes.

   Altium Project Releaser checks version control state and can refuse the release.

   Surveyed as: SRV_OUT_107.

   Sources:

   - https://www.altium.com/documentation/altium-designer/tutorial/output-documentation-project-release

.. req:: Project revision identifier
   :id: REQ_OUT_175
   :status: proposed
   :priority: must
   :area: OUT
   :subarea: Release and archiving
   :kicad: partial
   :altium: yes
   :orcad: partial
   :allegro: yes
   :ticad: unassessed

   ticad shall store a revision identifier for the project.

   KiCad revision field in the title block used in Gerber .ProjectId; Altium revision schemes and lifecycles; Allegro documentation revisions.

   Surveyed as: SRV_OUT_108.

   Sources:

   - kicad:common/plotters/GERBER_plotter.cpp
   - https://www.altium.com/documentation/altium-designer/tutorial/output-documentation-project-release

.. req:: Revision in output metadata
   :id: REQ_OUT_176
   :status: proposed
   :priority: must
   :area: OUT
   :subarea: Release and archiving
   :kicad: partial
   :altium: yes
   :orcad: partial
   :allegro: yes
   :ticad: unassessed

   ticad shall write the project revision into the file attributes and metadata of outputs.

   KiCad revision field in the title block used in Gerber .ProjectId; Altium revision schemes and lifecycles; Allegro documentation revisions.

   Surveyed as: SRV_OUT_108.

   Sources:

   - kicad:common/plotters/GERBER_plotter.cpp
   - https://www.altium.com/documentation/altium-designer/tutorial/output-documentation-project-release

.. req:: Project archive
   :id: REQ_OUT_177
   :status: proposed
   :priority: must
   :area: OUT
   :subarea: Release and archiving
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall archive the project with its footprints, 3D models, drawing sheets and settings into one file.

   KiCad File, Archive Project; Altium Project Packager; Allegro and OrCAD X archive design.

   Surveyed as: SRV_OUT_109.

   Sources:

   - https://docs.kicad.org
   - https://www.altium.com/documentation/altium-designer

.. req:: Read-only reviewer viewer
   :id: REQ_OUT_178
   :status: proposed
   :priority: could
   :area: OUT
   :subarea: Release and archiving
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall provide a read-only viewer for released outputs and documentation.

   Cadence Manufacturing Documentation Viewer and Allegro Free Viewer; Altium Viewer and the Altium 365 web viewer; KiCad itself is free.

   Surveyed as: SRV_OUT_112.

   Sources:

   - https://www.ema-eda.com/wp-content/uploads/2024/04/allegro-pcb-designer-manufacturing-option.pdf

Manufacturing interfaces
------------------------

.. req:: Layer stack report
   :id: REQ_OUT_179
   :status: proposed
   :priority: must
   :area: OUT
   :subarea: Manufacturing interfaces
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall export a layer stack report listing layers, materials, thicknesses, Dk, Df, copper weights, finish and impedance requirements as text and CSV.

   KiCad board_stackup_reporter; Altium Layer Stack Manager report and export; Allegro cross-section export.

   Surveyed as: SRV_OUT_113.

   Sources:

   - kicad:pcbnew/board_stackup_manager/board_stackup_reporter.cpp

.. req:: Controlled impedance report
   :id: REQ_OUT_180
   :status: proposed
   :priority: should
   :area: OUT
   :subarea: Manufacturing interfaces
   :kicad: no
   :altium: yes
   :orcad: partial
   :allegro: yes
   :ticad: unassessed

   ticad shall report controlled-impedance requirements for each layer, with target, geometry, reference planes and tolerance.

   Altium Impedance Profiles and Transmission Line Table in drawings; Allegro cross-section with impedance; KiCad has no impedance table output.

   Surveyed as: SRV_OUT_114.

   Sources:

   - https://www.altium.com/documentation/altium-designer/draftsman
   - https://www.altium.com/documentation/altium-designer/quicknav/draftsman-design-objects

.. req:: Board fabrication parameters
   :id: REQ_OUT_181
   :status: proposed
   :priority: must
   :area: OUT
   :subarea: Manufacturing interfaces
   :kicad: yes
   :altium: partial
   :orcad: partial
   :allegro: partial
   :ticad: unassessed

   ticad shall store finish, mask colour, legend colour, edge plating, castellation, press-fit and edge connector bevel parameters with the board.

   KiCad Board Setup Board Finish panel (copper finish, edge plating, castellated pads, edge connector); data in .gbrjob.

   Surveyed as: SRV_OUT_115.

   Sources:

   - kicad:pcbnew/board_stackup_manager/panel_board_finish.cpp
   - kicad:pcbnew/exporters/gerber_jobfile_writer.cpp

.. req:: Fabrication parameters in outputs
   :id: REQ_OUT_182
   :status: proposed
   :priority: must
   :area: OUT
   :subarea: Manufacturing interfaces
   :kicad: yes
   :altium: partial
   :orcad: partial
   :allegro: partial
   :ticad: unassessed

   ticad shall write the board fabrication parameters into the Gerber job file, IPC-2581 and ODB++ outputs.

   KiCad Board Setup Board Finish panel (copper finish, edge plating, castellated pads, edge connector); data in .gbrjob.

   Surveyed as: SRV_OUT_115.

   Sources:

   - kicad:pcbnew/board_stackup_manager/panel_board_finish.cpp
   - kicad:pcbnew/exporters/gerber_jobfile_writer.cpp

.. req:: Fabrication parameters on drawings
   :id: REQ_OUT_183
   :status: proposed
   :priority: must
   :area: OUT
   :subarea: Manufacturing interfaces
   :kicad: yes
   :altium: partial
   :orcad: partial
   :allegro: partial
   :ticad: unassessed

   ticad shall show the board fabrication parameters on drawings.

   KiCad Board Setup Board Finish panel (copper finish, edge plating, castellated pads, edge connector); data in .gbrjob.

   Surveyed as: SRV_OUT_115.

   Sources:

   - kicad:pcbnew/board_stackup_manager/panel_board_finish.cpp
   - kicad:pcbnew/exporters/gerber_jobfile_writer.cpp

.. req:: Output presets
   :id: REQ_OUT_184
   :status: proposed
   :priority: must
   :area: OUT
   :subarea: Manufacturing interfaces
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall save output settings, including formats, extensions and column layouts, as user-defined presets.

   Altium OutJob templates; KiCad jobsets and plot presets; Cadence film templates. Merged with BOM and placement preset storage.

   Surveyed as: SRV_OUT_047, SRV_OUT_117.

   Sources:

   - kicad:common/jobs/jobset.h
   - https://altium.com/documentation/altium-designer/preparing-manufacturing-data-with-output-jobs
   - https://www.altium.com/documentation/altium-designer/preparing-for-manufacture/output-jobs/assembly-data

.. req:: No built-in manufacturer presets
   :id: REQ_OUT_185
   :status: proposed
   :priority: must
   :area: OUT
   :subarea: Manufacturing interfaces
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall not include built-in output presets for specific manufacturers.

   Altium OutJob templates; KiCad jobsets and plot presets; Cadence film templates. Merged with BOM and placement preset storage.

   Surveyed as: SRV_OUT_047, SRV_OUT_117.

   Sources:

   - kicad:common/jobs/jobset.h
   - https://altium.com/documentation/altium-designer/preparing-manufacturing-data-with-output-jobs
   - https://www.altium.com/documentation/altium-designer/preparing-for-manufacture/output-jobs/assembly-data

.. req:: Manufacturer rule set import
   :id: REQ_OUT_186
   :status: proposed
   :priority: should
   :area: OUT
   :subarea: Manufacturing interfaces
   :kicad: partial
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall import manufacturer capability rule sets covering minimum track width, spacing, drill size and annular ring as design rules.

   KiCad imports rules through board setup import; Allegro DFM Checker rule sets; Altium design rule import.

   Surveyed as: SRV_OUT_118.

   Sources:

   - https://www.ema-eda.com/wp-content/uploads/2024/04/allegro-pcb-designer-manufacturing-option.pdf

.. req:: DFM check on output data
   :id: REQ_OUT_187
   :status: proposed
   :priority: could
   :area: OUT
   :subarea: Manufacturing interfaces
   :kicad: no
   :altium: partial
   :orcad: partial
   :allegro: yes
   :ticad: unassessed

   ticad shall run a DFM check on output data.

   Allegro DFM Checker (IPC-2581 based); Altium DRC report import; KiCad has none.

   Surveyed as: SRV_OUT_119.

   Sources:

   - https://www.ema-eda.com/wp-content/uploads/2024/04/allegro-pcb-designer-manufacturing-option.pdf

.. req:: DFM findings import
   :id: REQ_OUT_188
   :status: proposed
   :priority: could
   :area: OUT
   :subarea: Manufacturing interfaces
   :kicad: no
   :altium: partial
   :orcad: partial
   :allegro: yes
   :ticad: unassessed

   ticad shall import DFM findings as navigable markers.

   Allegro DFM Checker (IPC-2581 based); Altium DRC report import; KiCad has none.

   Surveyed as: SRV_OUT_119.

   Sources:

   - https://www.ema-eda.com/wp-content/uploads/2024/04/allegro-pcb-designer-manufacturing-option.pdf

.. req:: DFM findings export
   :id: REQ_OUT_189
   :status: proposed
   :priority: could
   :area: OUT
   :subarea: Manufacturing interfaces
   :kicad: no
   :altium: partial
   :orcad: partial
   :allegro: yes
   :ticad: unassessed

   ticad shall export DFM findings as navigable markers.

   Allegro DFM Checker (IPC-2581 based); Altium DRC report import; KiCad has none.

   Surveyed as: SRV_OUT_119.

   Sources:

   - https://www.ema-eda.com/wp-content/uploads/2024/04/allegro-pcb-designer-manufacturing-option.pdf

.. req:: Mechanical model export
   :id: REQ_OUT_190
   :status: proposed
   :priority: must
   :area: OUT
   :subarea: Manufacturing interfaces
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall export 3D mechanical models of the board in STEP, GLB, BREP, XAO, PLY, STL and IDF formats.

   KiCad Export STEP, GLB, BREP, XAO, PLY, STL and IDFv3; Altium STEP export; Allegro STEP and IDX export. Covered in detail by the 3D area.

   Surveyed as: SRV_OUT_120.

   Sources:

   - kicad:common/jobs/job_export_pcb_3d.h
   - kicad:pcbnew/exporters/export_idf.cpp

