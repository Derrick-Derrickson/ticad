Rules, verification and analysis
================================

.. needtable::
   :filter: area == 'RUL'
   :columns: id, title, priority, kicad, altium, orcad, allegro
   :style: table
   :sort: id

Constraint system and rule management
-------------------------------------

.. req:: Central design rule store
   :id: REQ_RUL_001
   :status: proposed
   :priority: must
   :area: RUL
   :subarea: Constraint system and rule management
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall hold every design rule (physical, spacing, electrical, manufacturing and assembly) in one model that the interactive tools, the router and DRC all read.

   KiCad's DRC_ENGINE resolves board-setup values, net-class values, local overrides and custom rules for both DRC and the PNS router. Altium's Constraint Manager (or the PCB Rules and Constraints Editor) feeds online DRC, batch DRC and interactive routing. Allegro and OrCAD X Constraint Manager is the single source for live DRC and routing.

   Surveyed as: SRV_RUL_001.

   Sources:

   - kicad:pcbnew/drc/drc_engine.cpp
   - https://www.altium.com/documentation/altium-designer/constraint-manager
   - https://resources.pcb.cadence.com/blog/2024-unlocking-new-features-in-orcad-x-presto-a-pcb-layout-recap
   - https://resources.pcb.cadence.com/blog/2024-orcad-x-constraint-manager-webinar-recap-cadence

.. req:: Spreadsheet constraint editor
   :id: REQ_RUL_002
   :status: proposed
   :priority: must
   :area: RUL
   :subarea: Constraint system and rule management
   :kicad: partial
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall provide a spreadsheet constraint editor with rows for nets, net classes, differential pairs and groups, columns for design rule values, and in-place editing of each value.

   Altium's Constraint Manager has Clearances, Physical, Electrical and All Rules views. Allegro and OrCAD X Constraint Manager have Physical, Spacing, Same Net Spacing, Electrical, Properties, DRC and Manufacturing worksheets. KiCad offers a net-class table in Board Setup > Net Classes, but has no full spreadsheet constraint manager.

   Surveyed as: SRV_RUL_002.

   Sources:

   - kicad:common/dialogs/panel_setup_netclasses.cpp
   - https://www.altium.com/documentation/altium-designer/constraint-manager
   - https://resources.pcb.cadence.com/blog/2024-unlocking-new-features-in-orcad-x-presto-a-pcb-layout-recap
   - https://resources.pcb.cadence.com/blog/2024-orcad-x-constraint-manager-webinar-recap-cadence

.. req:: Typed rule list editor
   :id: REQ_RUL_003
   :status: proposed
   :priority: must
   :area: RUL
   :subarea: Constraint system and rule management
   :kicad: yes
   :altium: yes
   :orcad: partial
   :allegro: partial
   :ticad: unassessed

   ticad shall provide a rule list editor in which each design rule has a name, type, scope, values, enable flag and priority, edited through a form specific to its rule type.

   Altium has the PCB Rules and Constraints Editor (Design » Rules) and a Rule Wizard. KiCad 10 adds a graphical DRC Rule Editor ('pcbnew/drc/rule_editor/'), with typed panels for routing width, diff pair, via style, permitted layers, allowed orientation, vias under SMD and text height/thickness, and it round-trips to the text rules file.

   Surveyed as: SRV_RUL_003.

   Sources:

   - kicad:pcbnew/drc/rule_editor/dialog_drc_rule_editor.cpp
   - kicad:pcbnew/tools/drc_rule_editor_tool.cpp
   - https://www.altium.com/documentation/altium-designer/pcb-design-rule-types

.. req:: Text rule language
   :id: REQ_RUL_004
   :status: proposed
   :priority: should
   :area: RUL
   :subarea: Constraint system and rule management
   :kicad: yes
   :altium: partial
   :orcad: no
   :allegro: partial
   :ticad: unassessed

   ticad shall read and write design rules as plain text with the same expressive power as the graphical rule editor.

   KiCad custom rules ('.kicad_dru') use '(rule name (condition "...") (constraint type (min/opt/max)) (layer ...) (severity ...))'. Altium rules can be exported and imported as '.RUL' files, and their scopes are query-language text. Allegro uses SKILL and Constraint Manager '.dcf' / technology files rather than a rule language.

   Surveyed as: SRV_RUL_004.

   Sources:

   - kicad:pcbnew/drc/drc_rule_parser.cpp
   - kicad:pcbnew/dialogs/panel_setup_rules_help_1clauses.md

.. req:: Rule scope expression language
   :id: REQ_RUL_005
   :status: proposed
   :priority: must
   :area: RUL
   :subarea: Constraint system and rule management
   :kicad: yes
   :altium: yes
   :orcad: no
   :allegro: no
   :ticad: unassessed

   ticad shall evaluate a rule scope expression that tests object type, layer, net, net class, component, footprint, reference, rule area membership, differential pair membership, via type and field values, combined with logical operators.

   KiCad conditions combine operators with functions such as intersectsArea(), inDiffPair(), memberOfFootprint(), isMicroVia(), existsOnLayer() and getField(). Altium uses query expressions (InNetClass, InComponent, WithinRoom, IsVia, OnLayer) with a Query Helper and Query Builder.

   Surveyed as: SRV_RUL_005.

   Sources:

   - kicad:pcbnew/dialogs/panel_setup_rules_help_8expression_functions.md
   - kicad:pcbnew/drc/drc_rule_condition.cpp
   - https://www.altium.com/documentation/altium-designer/pcb-design-rule-types

.. req:: Pairwise rule scoping
   :id: REQ_RUL_006
   :status: proposed
   :priority: must
   :area: RUL
   :subarea: Constraint system and rule management
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall let a spacing rule define a separate scope for each of the two objects of a pair.

   Altium Clearance has First Object and Second Object match queries. KiCad uses A and B qualifiers in conditions. Cadence uses class-to-class spacing tables.

   Surveyed as: SRV_RUL_006.

   Sources:

   - kicad:pcbnew/dialogs/panel_setup_rules_help_3items.md
   - https://www.altium.com/documentation/altium-designer/constraint-manager

.. req:: Deterministic rule precedence
   :id: REQ_RUL_007
   :status: proposed
   :priority: must
   :area: RUL
   :subarea: Constraint system and rule management
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall resolve overlapping design rules by a deterministic precedence order that the user can view.

   Altium has numbered priorities per rule type and, in Constraint Manager, automatic precedence (All < class < object). In KiCad, later rules in the file win and local (pad/footprint) overrides win over net classes. In Cadence, the order is object override > CSet assignment > default, with region constraints over global.

   Surveyed as: SRV_RUL_007.

   Sources:

   - kicad:pcbnew/drc/drc_engine.cpp
   - https://www.altium.com/documentation/altium-designer/constraint-manager

.. req:: Minimum, preferred and maximum values
   :id: REQ_RUL_008
   :status: proposed
   :priority: must
   :area: RUL
   :subarea: Constraint system and rule management
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall let a numeric design rule carry minimum, preferred and maximum values, with the router using the preferred value and DRC checking the limits.

   KiCad uses 'min/opt/max' on track_width, via_diameter, hole_size, diff_pair_gap, length and skew. Altium Width has Min/Preferred/Max. Cadence physical CSets have Min Line Width, Max Line Width and Neck values.

   Surveyed as: SRV_RUL_008.

   Sources:

   - kicad:pcbnew/dialogs/panel_setup_rules_help_2constraints.md
   - https://www.altium.com/documentation/altium-designer/pcb-design-rule-types

.. req:: Layer-specific rule values
   :id: REQ_RUL_009
   :status: proposed
   :priority: must
   :area: RUL
   :subarea: Constraint system and rule management
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall let a geometric design rule take a different value for each layer, for the outer or inner layer group, or for a layer of the layer stack.

   KiCad has the '(layer outer\|inner\|F.Cu ...)' clause. In Altium Constraint Manager, typing "5/6" sets inner and outer values, and per-layer tabs are available. Cadence Spacing and Physical CSets can be expanded by layer.

   Surveyed as: SRV_RUL_009.

   Sources:

   - kicad:pcbnew/drc/drc_rule_parser.cpp
   - https://www.altium.com/documentation/altium-designer/constraint-manager

.. req:: Named rule sets
   :id: REQ_RUL_010
   :status: proposed
   :priority: should
   :area: RUL
   :subarea: Constraint system and rule management
   :kicad: partial
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall provide named design rule sets that the user can assign to any number of nets or net classes, so that editing a set updates every assignee.

   Cadence Physical, Spacing and Electrical CSets (ECSets) are referenced from net and class rows. Altium Constraint Manager has Constraint Sets. KiCad net classes play a similar role, but there are no independent sets.

   Surveyed as: SRV_RUL_010.

   Sources:

   - https://www.altium.com/documentation/altium-designer/constraint-manager
   - https://community.cadence.com/cadence_blogs_8/b/pcb/posts/using-constraint-sets-to-manage-design-constraints

.. req:: Per-object rule overrides
   :id: REQ_RUL_011
   :status: proposed
   :priority: must
   :area: RUL
   :subarea: Constraint system and rule management
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall apply clearance, mask expansion, paste margin and thermal settings set on an individual pad, footprint, net or zone in place of the rule value, in routing and in DRC.

   KiCad has pad and footprint local clearance, mask and paste overrides, reported as Local override in clearance resolution. Allegro 26.1 adds a Net-Level Overrides mode in the Constraints panel. Altium applies object-level rules through query scope.

   Surveyed as: SRV_RUL_011.

   Sources:

   - kicad:pcbnew/drc/drc_item.cpp
   - https://www.ema-eda.com/products/allegro/whats-new

.. req:: Docked constraint panel
   :id: REQ_RUL_012
   :status: proposed
   :priority: should
   :area: RUL
   :subarea: Constraint system and rule management
   :kicad: partial
   :altium: partial
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall provide a docked panel that shows and edits the design rules applying to the current selection without leaving the board canvas.

   OrCAD X Presto and Allegro X 26.1 have a Constraints panel inside the canvas, the latter with Rule Set and Net Override modes. Altium has the PCB Rules and Violations panel and the Properties panel. KiCad has the Properties panel for local overrides only.

   Surveyed as: SRV_RUL_012.

   Sources:

   - https://resources.pcb.cadence.com/blog/2024-unlocking-new-features-in-orcad-x-presto-a-pcb-layout-recap
   - https://resources.pcb.cadence.com/blog/2024-orcad-x-constraint-manager-webinar-recap-cadence
   - https://www.ema-eda.com/products/allegro/whats-new
   - https://www.altium.com/documentation/altium-designer/pcb/drc

.. req:: Per-check enable for online and batch
   :id: REQ_RUL_013
   :status: proposed
   :priority: must
   :area: RUL
   :subarea: Constraint system and rule management
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall let the user enable or disable each design rule and each check type separately for online DRC and for batch DRC.

   The Altium Design Rule Checker dialog has Online and Batch checkboxes per rule type. Cadence has Analysis Modes in Constraint Manager (Analyze » Analysis Modes) with on/off per check, including same-net checks. KiCad uses severity "ignore" per check and per rule.

   Surveyed as: SRV_RUL_013.

   Sources:

   - https://www.altium.com/documentation/altium-designer/pcb/drc
   - kicad:pcbnew/dialogs/panel_setup_rules_help_4severity_names.md

.. req:: Per-rule severity
   :id: REQ_RUL_014
   :status: proposed
   :priority: must
   :area: RUL
   :subarea: Constraint system and rule management
   :kicad: yes
   :altium: partial
   :orcad: partial
   :allegro: partial
   :ticad: unassessed

   ticad shall let the user assign a severity of error, warning or ignore to each violation type and to each custom design rule.

   KiCad has Board Setup > Violation Severity and the '(severity error\|warning\|ignore\|exclusion)' clause on rules. The Cadence DRC worksheet allows on/off per DRC. Altium's violation reporting is per rule enable, with severity configurable in some flows.

   Surveyed as: SRV_RUL_014.

   Sources:

   - kicad:pcbnew/drc/drc_rule_parser.cpp
   - kicad:pcbnew/dialogs/dialog_drc.cpp

.. req:: Custom assertion rules
   :id: REQ_RUL_015
   :status: proposed
   :priority: could
   :area: RUL
   :subarea: Constraint system and rule management
   :kicad: yes
   :altium: partial
   :orcad: no
   :allegro: partial
   :ticad: unassessed

   ticad shall flag every object that matches the expression of a user-defined assertion rule.

   KiCad has the '(constraint assertion "expr")' constraint, which produces DRCE_ASSERTION_FAILURE. Altium can approximate this with query-scoped rules. Cadence has no direct equivalent outside SKILL.

   Surveyed as: SRV_RUL_015.

   Sources:

   - kicad:pcbnew/drc/drc_test_provider_misc.cpp

.. req:: Disallow rules and keepout areas
   :id: REQ_RUL_016
   :status: proposed
   :priority: must
   :area: RUL
   :subarea: Constraint system and rule management
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall flag tracks, vias, pads, zones, text, graphics, holes and footprints that lie within the scope of a disallow rule or inside a rule area that forbids them, per layer.

   KiCad has '(constraint disallow track\|via\|through_via\|blind_via\|buried_via\|micro_via\|pad\|zone\|text\|graphic\|hole\|footprint)' plus rule-area keepouts. Altium has keepout objects and Room rules. Cadence has route keepouts, via keepouts and package keepouts.

   Surveyed as: SRV_RUL_016, SRV_RUL_029.

   Sources:

   - kicad:pcbnew/drc/drc_test_provider_disallow.cpp

.. req:: Rule syntax validation
   :id: REQ_RUL_017
   :status: proposed
   :priority: must
   :area: RUL
   :subarea: Constraint system and rule management
   :kicad: yes
   :altium: yes
   :orcad: unknown
   :allegro: unknown
   :ticad: unassessed

   ticad shall report syntax errors, unknown properties and unit errors in a design rule when the user edits it.

   KiCad Board Setup > Custom Rules has a "Check rule syntax" button and DRC refuses to run on compile failure ("DRC incomplete: could not compile custom design rules"). Altium validates rule queries in the Query Builder and warns of rules that match no objects.

   Surveyed as: SRV_RUL_017.

   Sources:

   - kicad:pcbnew/dialogs/panel_setup_rules.cpp
   - kicad:pcbnew/dialogs/dialog_drc.cpp

.. req:: Unreachable rule detection
   :id: REQ_RUL_018
   :status: proposed
   :priority: must
   :area: RUL
   :subarea: Constraint system and rule management
   :kicad: yes
   :altium: yes
   :orcad: unknown
   :allegro: unknown
   :ticad: unassessed

   ticad shall report a design rule whose scope matches no object before DRC runs.

   KiCad Board Setup > Custom Rules has a "Check rule syntax" button and DRC refuses to run on compile failure ("DRC incomplete: could not compile custom design rules"). Altium validates rule queries in the Query Builder and warns of rules that match no objects.

   Surveyed as: SRV_RUL_017.

   Sources:

   - kicad:pcbnew/dialogs/panel_setup_rules.cpp
   - kicad:pcbnew/dialogs/dialog_drc.cpp

.. req:: Conflicting rule detection
   :id: REQ_RUL_019
   :status: proposed
   :priority: must
   :area: RUL
   :subarea: Constraint system and rule management
   :kicad: yes
   :altium: yes
   :orcad: unknown
   :allegro: unknown
   :ticad: unassessed

   ticad shall report a design rule that conflicts with another design rule before DRC runs.

   KiCad Board Setup > Custom Rules has a "Check rule syntax" button and DRC refuses to run on compile failure ("DRC incomplete: could not compile custom design rules"). Altium validates rule queries in the Query Builder and warns of rules that match no objects.

   Surveyed as: SRV_RUL_017.

   Sources:

   - kicad:pcbnew/dialogs/panel_setup_rules.cpp
   - kicad:pcbnew/dialogs/dialog_drc.cpp

.. req:: Rule scope match preview
   :id: REQ_RUL_020
   :status: proposed
   :priority: should
   :area: RUL
   :subarea: Constraint system and rule management
   :kicad: partial
   :altium: yes
   :orcad: partial
   :allegro: partial
   :ticad: unassessed

   ticad shall highlight the objects matched by a rule scope on the board and show their count.

   Altium's Query Builder / PCB Filter "Apply" selects matching objects, and the Rules panel can test a scope. The KiCad 10 rule editor highlights matched objects. Cadence Constraint Manager rows cross-probe to the canvas.

   Surveyed as: SRV_RUL_018.

   Sources:

   - kicad:pcbnew/drc/rule_editor/drc_re_condition_group_panel.cpp
   - https://www.altium.com/documentation/altium-designer/pcb-design-rule-types

.. req:: Rule set export and import
   :id: REQ_RUL_021
   :status: proposed
   :priority: must
   :area: RUL
   :subarea: Constraint system and rule management
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall write a complete design rule set or a chosen subset to a file and read it into another board.

   Altium exports and imports '.RUL' rule files, and Constraint Manager exports '.CstrDot'. Cadence exports Constraint Manager '.dcf' files and technology files (File » Import/Export » Technology File). KiCad copies board setup from another board ("Import Settings from Another Board") and supports project templates.

   Surveyed as: SRV_RUL_019.

   Sources:

   - https://www.altium.com/documentation/altium-designer/constraint-manager
   - kicad:pcbnew/dialogs/dialog_import_settings.cpp

.. req:: Rule templates for new boards
   :id: REQ_RUL_022
   :status: proposed
   :priority: must
   :area: RUL
   :subarea: Constraint system and rule management
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall start a new board from a saved design rule template.

   Altium exports and imports '.RUL' rule files, and Constraint Manager exports '.CstrDot'. Cadence exports Constraint Manager '.dcf' files and technology files (File » Import/Export » Technology File). KiCad copies board setup from another board ("Import Settings from Another Board") and supports project templates.

   Surveyed as: SRV_RUL_019.

   Sources:

   - https://www.altium.com/documentation/altium-designer/constraint-manager
   - kicad:pcbnew/dialogs/dialog_import_settings.cpp

.. req:: Fabricator capability profiles
   :id: REQ_RUL_023
   :status: proposed
   :priority: should
   :area: RUL
   :subarea: Constraint system and rule management
   :kicad: partial
   :altium: partial
   :orcad: partial
   :allegro: yes
   :ticad: unassessed

   ticad shall load a named fabricator capability profile (minimum track and space, drill, annular ring, mask web and aspect ratio) and apply its limits as design rules.

   KiCad has Board Setup > Constraints with global minimum values plus the pcb_calculator "Board Classes" (IPC classes). Allegro DesignTrue DFM uses fabricator rule libraries. Altium relies on rule templates and the Altium 365 manufacturer workflow.

   Surveyed as: SRV_RUL_020.

   Sources:

   - kicad:pcbnew/dialogs/panel_setup_constraints.cpp
   - kicad:pcb_calculator/calculator_panels/panel_board_class.cpp
   - https://www.ema-eda.com/products/allegro/whats-new

.. req:: In-context rule documentation
   :id: REQ_RUL_024
   :status: proposed
   :priority: should
   :area: RUL
   :subarea: Constraint system and rule management
   :kicad: yes
   :altium: yes
   :orcad: unknown
   :allegro: unknown
   :ticad: unassessed

   ticad shall display reference documentation for each design rule type, object property and expression function from within the rule editor.

   KiCad embeds syntax help (clauses, constraints, items, severities, properties, functions, examples) in the Custom Rules panel. Altium links each rule type to its own documentation page.

   Surveyed as: SRV_RUL_021.

   Sources:

   - kicad:pcbnew/dialogs/panel_setup_rules_help\_\*.md

.. req:: Schematic-originated rule import
   :id: REQ_RUL_025
   :status: proposed
   :priority: should
   :area: RUL
   :subarea: Constraint system and rule management
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall import net classes, differential pairs, rule directives and length groups carried in the netlist.

   Altium has schematic directives and Constraint Manager sync with orange/green mismatch bars. KiCad net classes and component classes come from the schematic. Cadence front-to-back Constraint Manager sync runs between Capture and PCB.

   Surveyed as: SRV_RUL_022.

   Sources:

   - https://www.altium.com/documentation/altium-designer/constraint-manager
   - kicad:pcbnew/netlist_reader

.. req:: Imported rule difference report
   :id: REQ_RUL_026
   :status: proposed
   :priority: should
   :area: RUL
   :subarea: Constraint system and rule management
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall report differences between the design rules imported from the netlist and the design rules held on the board.

   Altium has schematic directives and Constraint Manager sync with orange/green mismatch bars. KiCad net classes and component classes come from the schematic. Cadence front-to-back Constraint Manager sync runs between Capture and PCB.

   Surveyed as: SRV_RUL_022.

   Sources:

   - https://www.altium.com/documentation/altium-designer/constraint-manager
   - kicad:pcbnew/netlist_reader

Net classes, groups and regions
-------------------------------

.. req:: Net class parameters
   :id: REQ_RUL_027
   :status: proposed
   :priority: must
   :area: RUL
   :subarea: Net classes, groups and regions
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall give each net class a default clearance, track width, via size and drill, microvia size, differential pair width, differential pair gap and via gap.

   KiCad net classes (with multiple-class membership and pattern assignment in KiCad 9+) are in Board Setup > Net Classes. Altium has net classes in Object Class Explorer / Constraint Manager. Cadence has Net Classes and Physical/Spacing CSets.

   Surveyed as: SRV_RUL_023.

   Sources:

   - kicad:common/project/net_settings.cpp
   - https://www.altium.com/documentation/altium-designer/constraint-manager

.. req:: Multiple net class membership
   :id: REQ_RUL_028
   :status: proposed
   :priority: must
   :area: RUL
   :subarea: Net classes, groups and regions
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall let a net belong to more than one net class.

   KiCad net classes (with multiple-class membership and pattern assignment in KiCad 9+) are in Board Setup > Net Classes. Altium has net classes in Object Class Explorer / Constraint Manager. Cadence has Net Classes and Physical/Spacing CSets.

   Surveyed as: SRV_RUL_023.

   Sources:

   - kicad:common/project/net_settings.cpp
   - https://www.altium.com/documentation/altium-designer/constraint-manager

.. req:: Pattern-based net class assignment
   :id: REQ_RUL_029
   :status: proposed
   :priority: should
   :area: RUL
   :subarea: Net classes, groups and regions
   :kicad: yes
   :altium: yes
   :orcad: partial
   :allegro: partial
   :ticad: unassessed

   ticad shall assign nets to a net class by a user-defined name pattern, either wildcard or regular expression.

   KiCad has netclass assignment patterns and the "Assign Netclass" action. Altium has query-scoped classes and Create Classes from Bus/Diff Pairs. Cadence supports creating classes from net filters.

   Surveyed as: SRV_RUL_024.

   Sources:

   - kicad:pcbnew/tools/pcb_actions.cpp

.. req:: Class-to-class clearance matrix
   :id: REQ_RUL_030
   :status: proposed
   :priority: must
   :area: RUL
   :subarea: Net classes, groups and regions
   :kicad: partial
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall provide a matrix in which the user sets a clearance for each pair of net classes, optionally per object pair type and per layer.

   The Altium Constraint Manager Clearances view is a matrix with drill-down to an object-pair table. Cadence Net Class-Class spacing in the Spacing worksheet covers line, pin, via, shape, hole and test pin pairs. KiCad expresses this through custom rules on 'A.NetClass' / 'B.NetClass'.

   Surveyed as: SRV_RUL_025.

   Sources:

   - https://www.altium.com/documentation/altium-designer/constraint-manager
   - kicad:pcbnew/dialogs/panel_setup_rules_help_5examples.md

.. req:: Object-pair clearance table
   :id: REQ_RUL_031
   :status: proposed
   :priority: must
   :area: RUL
   :subarea: Net classes, groups and regions
   :kicad: partial
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall let clearance values differ by object type pair (track, SMD pad, through-hole pad, via, zone, hole, text and board outline) in a default table.

   Altium Clearance rule "Advanced" has a minimum clearance matrix (Track, SMD Pad, TH Pad, Via, Copper, Text, Hole). Cadence Spacing CSet has line/pin/via/shape/bond finger/hole columns. KiCad does this by custom rules with 'A.Type' / 'B.Type'.

   Surveyed as: SRV_RUL_026.

   Sources:

   - https://www.altium.com/documentation/altium-designer/pcb-design-rule-types
   - kicad:pcbnew/dialogs/panel_setup_rules_help_3items.md

.. req:: Component classes
   :id: REQ_RUL_032
   :status: proposed
   :priority: should
   :area: RUL
   :subarea: Net classes, groups and regions
   :kicad: yes
   :altium: yes
   :orcad: partial
   :allegro: yes
   :ticad: unassessed

   ticad shall provide component classes that rule scopes can use for placement and assembly rules.

   KiCad has component classes ('hasComponentClass()', 'assign_component_class'). Altium has component classes in Object Class Explorer. Cadence uses package classes in the DFA matrix.

   Surveyed as: SRV_RUL_027.

   Sources:

   - kicad:pcbnew/drc/drc_rule_parser.cpp

.. req:: Region-specific design rules
   :id: REQ_RUL_033
   :status: proposed
   :priority: must
   :area: RUL
   :subarea: Net classes, groups and regions
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall apply different spacing, physical and electrical design rules inside a board region, optionally for one layer only.

   Allegro constraint regions have Region worksheets that override Physical and Spacing CSets. Altium has Rooms with the WithinRoom() query and Room Definition rules. KiCad uses rule areas with 'intersectsArea()' / 'enclosedByArea()' in custom rules.

   Surveyed as: SRV_RUL_028.

   Sources:

   - kicad:pcbnew/dialogs/dialog_rule_area_properties.cpp
   - https://www.altium.com/documentation/altium-designer/constraint-manager
   - https://community.cadence.com/cadence_technology_forums/pcb-design/f/allegro-x-pcb-editor/65696/constraint-region

.. req:: Differential pair inference
   :id: REQ_RUL_034
   :status: proposed
   :priority: must
   :area: RUL
   :subarea: Net classes, groups and regions
   :kicad: partial
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall define a differential pair automatically from two nets whose names differ only by a positive and negative suffix.

   KiCad infers pairs from the '_P/_N' and '+/-' suffixes ('inDiffPair()'). Altium has Create Differential Pairs From Nets and diff pair classes. Cadence has Create » Differential Pair and auto-setup in Constraint Manager.

   Surveyed as: SRV_RUL_030.

   Sources:

   - kicad:pcbnew/dialogs/panel_setup_rules_help_8expression_functions.md
   - https://www.altium.com/documentation/altium-designer/constraint-manager

.. req:: Manual differential pair definition
   :id: REQ_RUL_035
   :status: proposed
   :priority: must
   :area: RUL
   :subarea: Net classes, groups and regions
   :kicad: partial
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall let the user define a differential pair from any two nets.

   KiCad infers pairs from the '_P/_N' and '+/-' suffixes ('inDiffPair()'). Altium has Create Differential Pairs From Nets and diff pair classes. Cadence has Create » Differential Pair and auto-setup in Constraint Manager.

   Surveyed as: SRV_RUL_030.

   Sources:

   - kicad:pcbnew/dialogs/panel_setup_rules_help_8expression_functions.md
   - https://www.altium.com/documentation/altium-designer/constraint-manager

.. req:: Differential pair rule scopes
   :id: REQ_RUL_036
   :status: proposed
   :priority: must
   :area: RUL
   :subarea: Net classes, groups and regions
   :kicad: partial
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall expose differential pairs and differential pair classes as objects that rule scopes can select.

   KiCad infers pairs from the '_P/_N' and '+/-' suffixes ('inDiffPair()'). Altium has Create Differential Pairs From Nets and diff pair classes. Cadence has Create » Differential Pair and auto-setup in Constraint Manager.

   Surveyed as: SRV_RUL_030.

   Sources:

   - kicad:pcbnew/dialogs/panel_setup_rules_help_8expression_functions.md
   - https://www.altium.com/documentation/altium-designer/constraint-manager

.. req:: Extended nets through series parts
   :id: REQ_RUL_037
   :status: proposed
   :priority: should
   :area: RUL
   :subarea: Net classes, groups and regions
   :kicad: partial
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall treat nets joined through series resistors or capacitors as one extended net, so that length, delay and topology rules apply from source to destination.

   Altium has xNets / xSignals with the xSignals panel and From-To Editor. Cadence has XNets created by assigning signal models to discretes. KiCad has 'fromTo()' length rules but no extended nets.

   Surveyed as: SRV_RUL_031.

   Sources:

   - https://www.altium.com/documentation/altium-designer/constraint-manager
   - kicad:pcbnew/dialogs/panel_setup_rules_help_8expression_functions.md

.. req:: Net groups and match groups
   :id: REQ_RUL_038
   :status: proposed
   :priority: must
   :area: RUL
   :subarea: Net classes, groups and regions
   :kicad: partial
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall let the user define groups of nets or pin pairs and target a group with length, delay and skew rules.

   Cadence has Match Groups and Net Groups (Relative Propagation Delay). Altium has Matched Lengths rule scoped to net classes or xSignal classes. KiCad uses net classes / 'skew' rules with conditions, plus Net Inspector custom groups.

   Surveyed as: SRV_RUL_032.

   Sources:

   - https://www.altium.com/documentation/altium-designer/pcb-design-rule-types
   - kicad:pcbnew/widgets/pcb_net_inspector_panel.cpp

.. req:: Pin-pair rule targets
   :id: REQ_RUL_039
   :status: proposed
   :priority: should
   :area: RUL
   :subarea: Net classes, groups and regions
   :kicad: partial
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall let a design rule target a pin pair within a net instead of the whole net.

   Cadence pin pairs are used throughout the Electrical worksheet. Altium has the From-To Editor and xSignals. KiCad has the 'fromTo()' condition function.

   Surveyed as: SRV_RUL_033.

   Sources:

   - kicad:pcbnew/dialogs/panel_setup_rules_help_8expression_functions.md
   - https://www.altium.com/documentation/altium-designer/constraint-manager

Clearance and spacing checks
----------------------------

.. req:: Copper clearance between object pairs
   :id: REQ_RUL_040
   :status: proposed
   :priority: must
   :area: RUL
   :subarea: Clearance and spacing checks
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall flag two copper objects of different nets (track, via, pad, zone fill, plane anti-pad, copper text and copper graphics) that are closer than the resolved clearance on a copper layer.

   KiCad uses 'drc_test_provider_copper_clearance' (DRCE_CLEARANCE). Altium has the Clearance rule. Cadence uses Spacing CSets (line/pin/via/shape to each other).

   Surveyed as: SRV_RUL_034, SRV_RUL_041.

   Sources:

   - kicad:pcbnew/drc/drc_test_provider_copper_clearance.cpp
   - https://www.altium.com/documentation/altium-designer/pcb-design-rule-types
   - kicad:pcbnew/drc/drc_item.h

.. req:: Crossing tracks
   :id: REQ_RUL_041
   :status: proposed
   :priority: must
   :area: RUL
   :subarea: Clearance and spacing checks
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall flag tracks of different nets that cross on one layer as a violation separate from clearance violations.

   KiCad reports DRCE_TRACKS_CROSSING. Altium reports crossings as Short-Circuit violations.

   Surveyed as: SRV_RUL_035.

   Sources:

   - kicad:pcbnew/drc/drc_item.h

.. req:: Same-net spacing
   :id: REQ_RUL_042
   :status: proposed
   :priority: should
   :area: RUL
   :subarea: Clearance and spacing checks
   :kicad: partial
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall check spacing between objects of the same net against a separate same-net rule set when the user enables the check.

   The Cadence Same Net Spacing worksheet must be enabled in Analysis Modes. Altium has the Clearance rule "Ignore same-net" option and the Same Net Clearance constraint. KiCad covers this partly through hole_to_hole and physical_clearance with 'A.Net == B.Net' conditions.

   Surveyed as: SRV_RUL_036.

   Sources:

   - https://www.altium.com/documentation/altium-designer/constraint-manager
   - https://community.cadence.com/cadence_technology_forums/pcb-design/f/allegro-x-pcb-editor/48384

.. req:: Net-agnostic physical clearance
   :id: REQ_RUL_043
   :status: proposed
   :priority: should
   :area: RUL
   :subarea: Clearance and spacing checks
   :kicad: yes
   :altium: partial
   :orcad: partial
   :allegro: partial
   :ticad: unassessed

   ticad shall check physical clearance between any two objects on any layer, including non-copper layers, regardless of net.

   KiCad has 'physical_clearance' and 'physical_hole_clearance' (with the older 'mechanical_clearance' keyword). Altium has Component Clearance and Z-Axis Clearance. Cadence uses DFA and package-to-package rules.

   Surveyed as: SRV_RUL_037.

   Sources:

   - kicad:pcbnew/drc/drc_test_provider_physical_clearance.cpp

.. req:: Hole-to-copper clearance
   :id: REQ_RUL_044
   :status: proposed
   :priority: must
   :area: RUL
   :subarea: Clearance and spacing checks
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall flag a plated or non-plated drilled hole, including a slot, that is closer than the resolved clearance to copper of another net on any layer.

   KiCad has 'hole_clearance' (DRCE_HOLE_CLEARANCE). Altium covers this in the Clearance object table (Hole column). The Cadence Spacing worksheet has Hole to line/pin/via/shape.

   Surveyed as: SRV_RUL_038.

   Sources:

   - kicad:pcbnew/drc/drc_test_provider_copper_clearance.cpp
   - https://www.altium.com/documentation/altium-designer/pcb-design-rule-types

.. req:: Hole-to-hole spacing
   :id: REQ_RUL_045
   :status: proposed
   :priority: must
   :area: RUL
   :subarea: Clearance and spacing checks
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall flag drilled holes whose spacing is below the minimum hole-to-hole spacing.

   KiCad reports DRCE_DRILLED_HOLES_TOO_CLOSE and DRCE_DRILLED_HOLES_COLOCATED. Altium has the Hole To Hole Clearance rule (with an allow-stacked-microvias option). Cadence has Hole-to-hole in Spacing and DFM.

   Surveyed as: SRV_RUL_039.

   Sources:

   - kicad:pcbnew/drc/drc_test_provider_hole_to_hole.cpp
   - https://www.altium.com/documentation/altium-designer/pcb-design-rule-types

.. req:: Co-located holes
   :id: REQ_RUL_046
   :status: proposed
   :priority: must
   :area: RUL
   :subarea: Clearance and spacing checks
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall flag drilled holes that share the same position.

   KiCad reports DRCE_DRILLED_HOLES_TOO_CLOSE and DRCE_DRILLED_HOLES_COLOCATED. Altium has the Hole To Hole Clearance rule (with an allow-stacked-microvias option). Cadence has Hole-to-hole in Spacing and DFM.

   Surveyed as: SRV_RUL_039.

   Sources:

   - kicad:pcbnew/drc/drc_test_provider_hole_to_hole.cpp
   - https://www.altium.com/documentation/altium-designer/pcb-design-rule-types

.. req:: Board outline and cutout clearance
   :id: REQ_RUL_047
   :status: proposed
   :priority: must
   :area: RUL
   :subarea: Clearance and spacing checks
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall flag copper, holes and, when enabled, silkscreen that are closer than the resolved clearance to the board outline, an internal cutout or a slot.

   KiCad has 'edge_clearance' (DRCE_EDGE_CLEARANCE) and DRCE_SILK_EDGE_CLEARANCE. Altium has the Board Outline Clearance rule. Cadence has a route keepin and a DFM Outline check.

   Surveyed as: SRV_RUL_040, SRV_RUL_072.

   Sources:

   - kicad:pcbnew/drc/drc_test_provider_edge_clearance.cpp
   - https://www.altium.com/documentation/altium-designer/pcb-design-rule-types
   - kicad:pcbnew/drc/drc_item.h

.. req:: Overlapping zone outlines
   :id: REQ_RUL_048
   :status: proposed
   :priority: must
   :area: RUL
   :subarea: Clearance and spacing checks
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall flag overlapping outlines of zones of different nets.

   KiCad reports DRCE_ZONES_INTERSECT and checks zone fills under copper clearance. Altium has Power Plane Clearance and Polygon rules. Cadence uses shape-to-\* spacing and anti-pad checking.

   Surveyed as: SRV_RUL_041.

   Sources:

   - kicad:pcbnew/drc/drc_item.h
   - https://www.altium.com/documentation/altium-designer/pcb-design-rule-types

.. req:: Inter-layer clearance
   :id: REQ_RUL_049
   :status: proposed
   :priority: could
   :area: RUL
   :subarea: Clearance and spacing checks
   :kicad: no
   :altium: partial
   :orcad: unknown
   :allegro: unknown
   :ticad: unassessed

   ticad shall check clearance through the dielectric between copper on adjacent layers where a design rule requires it.

   Altium has the Z-Axis Clearance rule (open beta, 'PCB.Rules.ZAxisClearanceRule'). Not found in KiCad.

   Surveyed as: SRV_RUL_042.

   Sources:

   - https://www.altium.com/documentation/altium-designer/constraint-manager
   - https://www.altium.com/documentation/altium-designer/pcb-design-rule-types

.. req:: Creepage distance
   :id: REQ_RUL_050
   :status: proposed
   :priority: must
   :area: RUL
   :subarea: Clearance and spacing checks
   :kicad: yes
   :altium: yes
   :orcad: unknown
   :allegro: unknown
   :ticad: unassessed

   ticad shall check the creepage distance between conductors of specified nets or net classes, taking slots, cutouts and board outline edges into account.

   KiCad has the 'creepage' constraint (DRCE_CREEPAGE, drc_creepage_utils) and an IEC 60664 calculator. Altium has the Creepage Distance rule and per-class creepage in Constraint Manager.

   Surveyed as: SRV_RUL_043.

   Sources:

   - kicad:pcbnew/drc/drc_test_provider_creepage.cpp
   - https://www.altium.com/documentation/altium-designer/pcb-design-rule-types

.. req:: Courtyard overlap
   :id: REQ_RUL_051
   :status: proposed
   :priority: must
   :area: RUL
   :subarea: Clearance and spacing checks
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall flag component courtyards that overlap or are closer than the courtyard clearance.

   KiCad reports DRCE_OVERLAPPING_FOOTPRINTS and has a courtyard_clearance constraint. Altium has Component Clearance with 3D body and courtyard modes. Cadence has place-bound overlap and DFA checks.

   Surveyed as: SRV_RUL_045.

   Sources:

   - kicad:pcbnew/drc/drc_test_provider_courtyard_clearance.cpp
   - https://www.altium.com/documentation/altium-designer/pcb-design-rule-types

.. req:: Missing courtyard
   :id: REQ_RUL_052
   :status: proposed
   :priority: must
   :area: RUL
   :subarea: Clearance and spacing checks
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall flag a footprint that has no courtyard.

   KiCad reports DRCE_MISSING_COURTYARD.

   Surveyed as: SRV_RUL_045.

   Sources:

   - kicad:pcbnew/drc/drc_test_provider_courtyard_clearance.cpp
   - https://www.altium.com/documentation/altium-designer/pcb-design-rule-types

.. req:: Malformed courtyard
   :id: REQ_RUL_053
   :status: proposed
   :priority: must
   :area: RUL
   :subarea: Clearance and spacing checks
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall flag a footprint whose courtyard is malformed.

   KiCad reports DRCE_MALFORMED_COURTYARD.

   Surveyed as: SRV_RUL_045.

   Sources:

   - kicad:pcbnew/drc/drc_test_provider_courtyard_clearance.cpp
   - https://www.altium.com/documentation/altium-designer/pcb-design-rule-types

.. req:: Holes inside courtyards
   :id: REQ_RUL_054
   :status: proposed
   :priority: could
   :area: RUL
   :subarea: Clearance and spacing checks
   :kicad: yes
   :altium: unknown
   :orcad: unknown
   :allegro: unknown
   :ticad: unassessed

   ticad shall flag a plated or non-plated hole of one footprint that lies inside the courtyard of another footprint.

   KiCad reports DRCE_PTH_IN_COURTYARD and DRCE_NPTH_IN_COURTYARD.

   Surveyed as: SRV_RUL_046.

   Sources:

   - kicad:pcbnew/drc/drc_item.h

.. req:: Assembly spacing matrix
   :id: REQ_RUL_055
   :status: proposed
   :priority: should
   :area: RUL
   :subarea: Clearance and spacing checks
   :kicad: partial
   :altium: partial
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall check component-to-component spacing that varies by package class, board side and relative orientation (side-to-side, end-to-end and side-to-end), live during placement.

   Allegro and OrCAD X have a DFA spacing matrix (Constraint Manager DFA worksheet / DFA_DEV_CLASS) checked live during placement, and it can apply in constraint regions. Altium has Component Clearance with vertical/horizontal clearance. KiCad has courtyard clearance only.

   Surveyed as: SRV_RUL_047, SRV_BRD_122.

   Sources:

   - https://community.cadence.com/cadence_technology_forums/pcb-design/f/allegro-x-pcb-editor/58471
   - https://www.altium.com/documentation/altium-designer/pcb-design-rule-types
   - https://community.cadence.com/cadence_technology_forums/pcb-design/f/allegro-x-pcb-editor/59354/symbol-classifications-getting-discarded-in-dfa-pkgtopkg-spacing-symbol-browser---orcad-x/1398556

Physical and geometry checks
----------------------------

.. req:: Track width
   :id: REQ_RUL_056
   :status: proposed
   :priority: must
   :area: RUL
   :subarea: Physical and geometry checks
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall flag a track or arc whose width lies outside the resolved minimum and maximum for its layer and scope.

   KiCad 'track_width' (DRCE_TRACK_WIDTH). Altium Width rule. Cadence Physical CSet Min/Max Line Width.

   Surveyed as: SRV_RUL_048.

   Sources:

   - kicad:pcbnew/drc/drc_test_provider_track_width.cpp
   - https://www.altium.com/documentation/altium-designer/pcb-design-rule-types

.. req:: Neck-down allowance
   :id: REQ_RUL_057
   :status: proposed
   :priority: should
   :area: RUL
   :subarea: Physical and geometry checks
   :kicad: partial
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall let a design rule set a neck-down width and a maximum neck length, so that tracks narrow for no more than the stated distance.

   Altium has Routing Neck-Down and SMD Neck-Down rules. Cadence has Min Neck Width and Max Neck Length in the Physical CSet. KiCad achieves this only through area-scoped width rules.

   Surveyed as: SRV_RUL_049.

   Sources:

   - https://www.altium.com/documentation/altium-designer/pcb-design-rule-types

.. req:: Minimum copper connection width
   :id: REQ_RUL_058
   :status: proposed
   :priority: should
   :area: RUL
   :subarea: Physical and geometry checks
   :kicad: yes
   :altium: unknown
   :orcad: unknown
   :allegro: unknown
   :ticad: unassessed

   ticad shall flag a net whose copper connection path, including a zone neck, is narrower than the minimum connection width.

   KiCad 'connection_width' (DRCE_CONNECTION_WIDTH).

   Surveyed as: SRV_RUL_050.

   Sources:

   - kicad:pcbnew/drc/drc_test_provider_connection_width.cpp

.. req:: Copper slivers and acid traps
   :id: REQ_RUL_059
   :status: proposed
   :priority: should
   :area: RUL
   :subarea: Physical and geometry checks
   :kicad: yes
   :altium: partial
   :orcad: unknown
   :allegro: yes
   :ticad: unassessed

   ticad shall flag copper slivers and acute-angle copper features narrower than the fabrication minimum.

   KiCad DRCE_COPPER_SLIVER (Board Setup sliver width/angle). Altium Acute Angle rule. Allegro DesignTrue DFM copper feature checks.

   Surveyed as: SRV_RUL_051.

   Sources:

   - kicad:pcbnew/drc/drc_test_provider_sliver_checker.cpp
   - https://www.altium.com/documentation/altium-designer/pcb-design-rule-types
   - https://www.ema-eda.com/products/allegro/whats-new

.. req:: Track angle
   :id: REQ_RUL_060
   :status: proposed
   :priority: should
   :area: RUL
   :subarea: Physical and geometry checks
   :kicad: yes
   :altium: yes
   :orcad: unknown
   :allegro: partial
   :ticad: unassessed

   ticad shall flag the angle between connected track segments when it lies outside the minimum and maximum angle.

   KiCad 'track_angle' (DRCE_TRACK_ANGLE). Altium Acute Angle rule. Allegro allows the acute-angle check through DFM.

   Surveyed as: SRV_RUL_052.

   Sources:

   - kicad:pcbnew/drc/drc_test_provider_track_angle.cpp
   - https://www.altium.com/documentation/altium-designer/pcb-design-rule-types

.. req:: Track segment length
   :id: REQ_RUL_061
   :status: proposed
   :priority: could
   :area: RUL
   :subarea: Physical and geometry checks
   :kicad: yes
   :altium: no
   :orcad: partial
   :allegro: partial
   :ticad: unassessed

   ticad shall flag a track segment whose length lies outside the minimum and maximum segment length.

   KiCad 'track_segment_length' (DRCE_TRACK_SEGMENT_LENGTH). Cadence Physical CSet min line segment / min BB via stagger.

   Surveyed as: SRV_RUL_053.

   Sources:

   - kicad:pcbnew/drc/drc_test_provider_track_segment_length.cpp

.. req:: Track not centred on via
   :id: REQ_RUL_062
   :status: proposed
   :priority: could
   :area: RUL
   :subarea: Physical and geometry checks
   :kicad: yes
   :altium: unknown
   :orcad: unknown
   :allegro: unknown
   :ticad: unassessed

   ticad shall flag a track end that lies inside a via pad but off its centre.

   KiCad 10 reports DRCE_TRACK_NOT_CENTERED_ON_VIA.

   Surveyed as: SRV_RUL_054.

   Sources:

   - kicad:pcbnew/drc/drc_item.h

.. req:: Annular ring
   :id: REQ_RUL_063
   :status: proposed
   :priority: must
   :area: RUL
   :subarea: Physical and geometry checks
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall flag a via or plated pad whose annular ring on a copper layer is below the minimum or above the optional maximum, using the per-layer padstack.

   KiCad 'annular_width' (DRCE_ANNULAR_WIDTH). Altium Minimum Annular Ring. Cadence DFM Annular Ring.

   Surveyed as: SRV_RUL_055.

   Sources:

   - kicad:pcbnew/drc/drc_test_provider_annular_width.cpp
   - https://www.altium.com/documentation/altium-designer/pcb-design-rule-types

.. req:: Drill and slot size limits
   :id: REQ_RUL_064
   :status: proposed
   :priority: must
   :area: RUL
   :subarea: Physical and geometry checks
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall flag a drill or slot whose size lies outside the minimum and maximum, set separately for through vias, blind and buried vias, microvias and pad holes.

   KiCad 'hole_size' (DRCE_DRILL_OUT_OF_RANGE, DRCE_MICROVIA_DRILL_OUT_OF_RANGE). Altium Hole Size rule. Cadence drill/padstack checks.

   Surveyed as: SRV_RUL_056.

   Sources:

   - kicad:pcbnew/drc/drc_test_provider_hole_size.cpp
   - https://www.altium.com/documentation/altium-designer/pcb-design-rule-types

.. req:: Drill aspect ratio
   :id: REQ_RUL_065
   :status: proposed
   :priority: should
   :area: RUL
   :subarea: Physical and geometry checks
   :kicad: no
   :altium: partial
   :orcad: unknown
   :allegro: partial
   :ticad: unassessed

   ticad shall flag a through hole or microvia whose aspect ratio (span thickness over hole diameter) exceeds the fabricator limit.

   Allegro DFM and Altium Hole Size (percentage mode) partly cover this. KiCad has no dedicated check; aspect ratio is only shown in the calculator.

   Surveyed as: SRV_RUL_057.

   Sources:

   - https://www.altium.com/documentation/altium-designer/pcb-design-rule-types

.. req:: Via size check
   :id: REQ_RUL_066
   :status: proposed
   :priority: must
   :area: RUL
   :subarea: Physical and geometry checks
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall flag a via whose pad diameter or drill differs from the via style allowed for its net or region.

   KiCad 'via_diameter' and net-class via sizes. Altium Routing Via Style. Cadence Physical CSet via list.

   Surveyed as: SRV_RUL_058.

   Sources:

   - kicad:pcbnew/drc/drc_test_provider_via_diameter.cpp
   - https://www.altium.com/documentation/altium-designer/pcb-design-rule-types

.. req:: Router via style selection
   :id: REQ_RUL_067
   :status: proposed
   :priority: must
   :area: RUL
   :subarea: Physical and geometry checks
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall place vias of the via style allowed for the net or region when the router adds a via.

   KiCad 'via_diameter' and net-class via sizes. Altium Routing Via Style. Cadence Physical CSet via list.

   Surveyed as: SRV_RUL_058.

   Sources:

   - kicad:pcbnew/drc/drc_test_provider_via_diameter.cpp
   - https://www.altium.com/documentation/altium-designer/pcb-design-rule-types

.. req:: Allowed via spans per layer pair
   :id: REQ_RUL_068
   :status: proposed
   :priority: must
   :area: RUL
   :subarea: Physical and geometry checks
   :kicad: partial
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall flag a via whose type (through, blind, buried, microvia, stacked or staggered) or layer span is not allowed for its layer pair.

   Altium Layer Pairs rule and Layer Stack Manager via types. Cadence Physical CSet via list with BB via definitions, plus allow stacked / stagger rules. KiCad disallows via types by rule ('disallow blind_via', 'isMicroVia()'), and padstack validity checks (DRCE_PADSTACK, DRCE_PADSTACK_INVALID).

   Surveyed as: SRV_RUL_059.

   Sources:

   - kicad:pcbnew/drc/drc_item.h
   - https://www.altium.com/documentation/altium-designer/pcb-design-rule-types

.. req:: Padstack validity
   :id: REQ_RUL_069
   :status: proposed
   :priority: should
   :area: RUL
   :subarea: Physical and geometry checks
   :kicad: yes
   :altium: partial
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall flag an invalid padstack: a plated hole without copper, a through-hole pad without a hole or a mismatched layer set.

   KiCad reports DRCE_PADSTACK, DRCE_PADSTACK_INVALID and DRCE_PAD_TH_WITH_NO_HOLE. Allegro has Padstack Editor checks and DBDoctor.

   Surveyed as: SRV_RUL_060.

   Sources:

   - kicad:pcbnew/drc/drc_test_provider_footprint_checks.cpp

.. req:: Allowed routing layers
   :id: REQ_RUL_070
   :status: proposed
   :priority: must
   :area: RUL
   :subarea: Physical and geometry checks
   :kicad: partial
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall flag a track on a layer outside the routing layers permitted for its net or net class.

   Altium Routing Layers rule. Cadence "Allow on layer" in the Physical CSet and layer sets in Electrical. KiCad 10 rule editor "Permitted layers", plus 'disallow' with a layer clause.

   Surveyed as: SRV_RUL_061.

   Sources:

   - kicad:pcbnew/drc/rule_editor/drc_re_permitted_layers_overlay_panel.cpp
   - https://www.altium.com/documentation/altium-designer/pcb-design-rule-types

.. req:: Vias under SMD pads
   :id: REQ_RUL_071
   :status: proposed
   :priority: should
   :area: RUL
   :subarea: Physical and geometry checks
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall flag a via inside an SMD pad when the rule scope forbids via-in-pad.

   Altium Vias Under SMD rule. KiCad 10 rule editor "Vias under SMD" template. Cadence uses the Physical CSet "Pad-pad connect" / allow via on SMD pin.

   Surveyed as: SRV_RUL_062.

   Sources:

   - kicad:pcbnew/drc/rule_editor/drc_re_vias_under_smd_overlay_panel.cpp
   - https://www.altium.com/documentation/altium-designer/pcb-design-rule-types

.. req:: SMD pad entry rules
   :id: REQ_RUL_072
   :status: proposed
   :priority: could
   :area: RUL
   :subarea: Physical and geometry checks
   :kicad: no
   :altium: yes
   :orcad: partial
   :allegro: partial
   :ticad: unassessed

   ticad shall check the entry side, entry angle and distance to the first corner of a track that enters an SMD pad.

   Altium SMD Entry, SMD To Corner and Fanout Control rules. Cadence pin escape and fanout settings.

   Surveyed as: SRV_RUL_063.

   Sources:

   - https://www.altium.com/documentation/altium-designer/pcb-design-rule-types

.. req:: Fanout rules
   :id: REQ_RUL_073
   :status: proposed
   :priority: could
   :area: RUL
   :subarea: Physical and geometry checks
   :kicad: no
   :altium: yes
   :orcad: partial
   :allegro: partial
   :ticad: unassessed

   ticad shall check the fanout of each SMD pin against the style set by its fanout design rule.

   Altium SMD Entry, SMD To Corner and Fanout Control rules. Cadence pin escape and fanout settings.

   Surveyed as: SRV_RUL_063.

   Sources:

   - https://www.altium.com/documentation/altium-designer/pcb-design-rule-types

.. req:: Items on disabled layers
   :id: REQ_RUL_074
   :status: proposed
   :priority: must
   :area: RUL
   :subarea: Physical and geometry checks
   :kicad: yes
   :altium: partial
   :orcad: partial
   :allegro: partial
   :ticad: unassessed

   ticad shall flag an object placed on a disabled layer.

   KiCad reports DRCE_DISABLED_LAYER_ITEM, DRCE_TEXT_ON_EDGECUTS and DRCE_INVALID_OUTLINE.

   Surveyed as: SRV_RUL_064.

   Sources:

   - kicad:pcbnew/drc/drc_test_provider_misc.cpp

.. req:: Text on board outline layer
   :id: REQ_RUL_075
   :status: proposed
   :priority: must
   :area: RUL
   :subarea: Physical and geometry checks
   :kicad: yes
   :altium: partial
   :orcad: partial
   :allegro: partial
   :ticad: unassessed

   ticad shall flag text or a dimension placed on the board outline layer.

   KiCad reports DRCE_DISABLED_LAYER_ITEM, DRCE_TEXT_ON_EDGECUTS and DRCE_INVALID_OUTLINE.

   Surveyed as: SRV_RUL_064.

   Sources:

   - kicad:pcbnew/drc/drc_test_provider_misc.cpp

.. req:: Invalid board outline
   :id: REQ_RUL_076
   :status: proposed
   :priority: must
   :area: RUL
   :subarea: Physical and geometry checks
   :kicad: yes
   :altium: partial
   :orcad: partial
   :allegro: partial
   :ticad: unassessed

   ticad shall flag a board outline that is invalid or unclosed.

   KiCad reports DRCE_DISABLED_LAYER_ITEM, DRCE_TEXT_ON_EDGECUTS and DRCE_INVALID_OUTLINE.

   Surveyed as: SRV_RUL_064.

   Sources:

   - kicad:pcbnew/drc/drc_test_provider_misc.cpp

Mask, paste, silkscreen and assembly checks
-------------------------------------------

.. req:: Solder mask expansion
   :id: REQ_RUL_077
   :status: proposed
   :priority: must
   :area: RUL
   :subarea: Mask, paste, silkscreen and assembly checks
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall apply a solder mask expansion set per rule scope, pad or via to the mask openings in outputs.

   KiCad 'solder_mask_expansion' with board and pad overrides. Altium Solder Mask Expansion rule (with tenting). Cadence handles this in padstack mask layers.

   Surveyed as: SRV_RUL_065.

   Sources:

   - kicad:pcbnew/dialogs/panel_setup_mask_and_paste.cpp
   - https://www.altium.com/documentation/altium-designer/pcb-design-rule-types

.. req:: Via tenting and plugging
   :id: REQ_RUL_078
   :status: proposed
   :priority: must
   :area: RUL
   :subarea: Mask, paste, silkscreen and assembly checks
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall let a rule scope set whether vias are tented, plugged or open.

   KiCad 'solder_mask_expansion' with board and pad overrides. Altium Solder Mask Expansion rule (with tenting). Cadence handles this in padstack mask layers.

   Surveyed as: SRV_RUL_065.

   Sources:

   - kicad:pcbnew/dialogs/panel_setup_mask_and_paste.cpp
   - https://www.altium.com/documentation/altium-designer/pcb-design-rule-types

.. req:: Solder mask web check
   :id: REQ_RUL_079
   :status: proposed
   :priority: must
   :area: RUL
   :subarea: Mask, paste, silkscreen and assembly checks
   :kicad: yes
   :altium: yes
   :orcad: unknown
   :allegro: yes
   :ticad: unassessed

   ticad shall flag solder mask between adjacent openings that is narrower than the minimum mask web.

   Altium Minimum Solder Mask Sliver. KiCad uses Board Setup mask web plus solder mask bridge checks. Cadence DFM mask checks.

   Surveyed as: SRV_RUL_066.

   Sources:

   - kicad:pcbnew/drc/drc_test_provider_solder_mask.cpp
   - https://www.altium.com/documentation/altium-designer/pcb-design-rule-types

.. req:: Solder mask bridge check
   :id: REQ_RUL_080
   :status: proposed
   :priority: should
   :area: RUL
   :subarea: Mask, paste, silkscreen and assembly checks
   :kicad: yes
   :altium: partial
   :orcad: unknown
   :allegro: partial
   :ticad: unassessed

   ticad shall flag a solder mask opening that exposes copper of two different nets.

   KiCad DRCE_SOLDERMASK_BRIDGE with the 'bridged_mask' constraint and a per-footprint "allow bridged mask" option.

   Surveyed as: SRV_RUL_067.

   Sources:

   - kicad:pcbnew/drc/drc_test_provider_solder_mask.cpp

.. req:: Mask bridge allowance
   :id: REQ_RUL_081
   :status: proposed
   :priority: should
   :area: RUL
   :subarea: Mask, paste, silkscreen and assembly checks
   :kicad: yes
   :altium: partial
   :orcad: unknown
   :allegro: partial
   :ticad: unassessed

   ticad shall let the user allow a mask bridge on a footprint so that DRC does not flag it.

   KiCad DRCE_SOLDERMASK_BRIDGE with the 'bridged_mask' constraint and a per-footprint "allow bridged mask" option.

   Surveyed as: SRV_RUL_067.

   Sources:

   - kicad:pcbnew/drc/drc_test_provider_solder_mask.cpp

.. req:: Missing solder mask opening
   :id: REQ_RUL_082
   :status: proposed
   :priority: should
   :area: RUL
   :subarea: Mask, paste, silkscreen and assembly checks
   :kicad: partial
   :altium: partial
   :orcad: unknown
   :allegro: yes
   :ticad: unassessed

   ticad shall flag an SMD pad that has no solder mask opening.

   Allegro DesignTrue DFM checks for missing padstack masks. KiCad has footprint checks for paste/mask layers.

   Surveyed as: SRV_RUL_068.

   Sources:

   - https://community.cadence.com/cadence_blogs_8/b/pcb/posts/detect-missing-padstacks-masks-using-allegro-x-designtrue-dfm

.. req:: Missing paste opening
   :id: REQ_RUL_083
   :status: proposed
   :priority: should
   :area: RUL
   :subarea: Mask, paste, silkscreen and assembly checks
   :kicad: partial
   :altium: partial
   :orcad: unknown
   :allegro: yes
   :ticad: unassessed

   ticad shall flag an SMD pad that has no paste opening.

   Allegro DesignTrue DFM checks for missing padstack masks. KiCad has footprint checks for paste/mask layers.

   Surveyed as: SRV_RUL_068.

   Sources:

   - https://community.cadence.com/cadence_blogs_8/b/pcb/posts/detect-missing-padstacks-masks-using-allegro-x-designtrue-dfm

.. req:: Unintended through-hole paste
   :id: REQ_RUL_084
   :status: proposed
   :priority: should
   :area: RUL
   :subarea: Mask, paste, silkscreen and assembly checks
   :kicad: partial
   :altium: partial
   :orcad: unknown
   :allegro: yes
   :ticad: unassessed

   ticad shall flag a paste opening on a through-hole pad that is not marked to receive paste.

   Allegro DesignTrue DFM checks for missing padstack masks. KiCad has footprint checks for paste/mask layers.

   Surveyed as: SRV_RUL_068.

   Sources:

   - https://community.cadence.com/cadence_blogs_8/b/pcb/posts/detect-missing-padstacks-masks-using-allegro-x-designtrue-dfm

.. req:: Paste mask expansion
   :id: REQ_RUL_085
   :status: proposed
   :priority: must
   :area: RUL
   :subarea: Mask, paste, silkscreen and assembly checks
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall apply a paste mask expansion, given as an absolute margin and as a ratio, per rule scope, footprint or pad.

   KiCad 'solder_paste_abs_margin' and 'solder_paste_rel_margin'. Altium Paste Mask Expansion rule.

   Surveyed as: SRV_RUL_069.

   Sources:

   - kicad:pcbnew/dialogs/panel_setup_rules_help_2constraints.md
   - https://www.altium.com/documentation/altium-designer/pcb-design-rule-types

.. req:: Silkscreen over exposed copper
   :id: REQ_RUL_086
   :status: proposed
   :priority: must
   :area: RUL
   :subarea: Mask, paste, silkscreen and assembly checks
   :kicad: yes
   :altium: yes
   :orcad: unknown
   :allegro: yes
   :ticad: unassessed

   ticad shall flag silkscreen that overlaps a solder mask opening or exposed copper.

   KiCad DRCE_SILK_MASK_CLEARANCE ("silk_over_copper"). Altium Silk To Solder Mask Clearance. Allegro DFM silkscreen checks.

   Surveyed as: SRV_RUL_070.

   Sources:

   - kicad:pcbnew/drc/drc_test_provider_silk_clearance.cpp
   - https://www.altium.com/documentation/altium-designer/pcb-design-rule-types

.. req:: Silk-to-silk clearance
   :id: REQ_RUL_087
   :status: proposed
   :priority: must
   :area: RUL
   :subarea: Mask, paste, silkscreen and assembly checks
   :kicad: yes
   :altium: yes
   :orcad: unknown
   :allegro: yes
   :ticad: unassessed

   ticad shall flag silkscreen objects, including reference designators, that are closer than the silkscreen clearance.

   KiCad 'silk_clearance' (DRCE_SILK_CLEARANCE). Altium Silk To Silk Clearance.

   Surveyed as: SRV_RUL_071.

   Sources:

   - kicad:pcbnew/drc/drc_test_provider_silk_clearance.cpp
   - https://www.altium.com/documentation/altium-designer/pcb-design-rule-types

.. req:: Text height and stroke thickness
   :id: REQ_RUL_088
   :status: proposed
   :priority: should
   :area: RUL
   :subarea: Mask, paste, silkscreen and assembly checks
   :kicad: yes
   :altium: partial
   :orcad: unknown
   :allegro: yes
   :ticad: unassessed

   ticad shall flag silkscreen or copper text whose height or stroke thickness lies outside the minimum and maximum.

   KiCad 'text_height' / 'text_thickness' (DRCE_TEXT_HEIGHT, DRCE_TEXT_THICKNESS). Altium has silkscreen text checks through the Silk rules and Minimum text height in DFM. Allegro DFM silkscreen.

   Surveyed as: SRV_RUL_073.

   Sources:

   - kicad:pcbnew/drc/drc_test_provider_text_dims.cpp

.. req:: Text mirroring per side
   :id: REQ_RUL_089
   :status: proposed
   :priority: could
   :area: RUL
   :subarea: Mask, paste, silkscreen and assembly checks
   :kicad: yes
   :altium: unknown
   :orcad: unknown
   :allegro: unknown
   :ticad: unassessed

   ticad shall flag text that is mirrored on a front layer or not mirrored on a back layer.

   KiCad DRCE_MIRRORED_TEXT_ON_FRONT_LAYER and DRCE_NONMIRRORED_TEXT_ON_BACK_LAYER.

   Surveyed as: SRV_RUL_074.

   Sources:

   - kicad:pcbnew/drc/drc_test_provider_text_mirroring.cpp

.. req:: Component height
   :id: REQ_RUL_090
   :status: proposed
   :priority: should
   :area: RUL
   :subarea: Mask, paste, silkscreen and assembly checks
   :kicad: no
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall flag a component whose height lies outside the minimum and maximum height for its region and board side.

   Altium Height rule (with rooms). Cadence uses the package height property with place-bound and package keepout height limits. KiCad has no height rule (3D model only).

   Surveyed as: SRV_RUL_075, SRV_BRD_090, SRV_LIB_097.

   Sources:

   - https://www.altium.com/documentation/altium-designer/pcb-design-rule-types
   - https://www.altium.com/documentation/knowledge-base/altium-designer/how-to-create-an-area-on-the-pcb-where-component-footprint-placement-is-restricted-based-upon-footprint-height
   - https://community.cadence.com/cadence_technology_forums/pcb-design/f/allegro-x-pcb-editor/63473/height-zone-check
   - https://www.altium.com/documentation/altium-designer/pcb-placement-rule-height
   - https://community.cadence.com/cadence_technology_forums/f/pcb-design/10684/place_bound_top-vs-dfa_bound_top-vs-package_keepout_top

.. req:: Allowed component orientations
   :id: REQ_RUL_091
   :status: proposed
   :priority: could
   :area: RUL
   :subarea: Mask, paste, silkscreen and assembly checks
   :kicad: partial
   :altium: yes
   :orcad: unknown
   :allegro: partial
   :ticad: unassessed

   ticad shall flag a component whose orientation is not allowed by the rule scope.

   Altium Component Orientations and Permitted Layers rules. KiCad 10 rule editor "Allowed orientation". Cadence handles this through DFA and placement properties.

   Surveyed as: SRV_RUL_076.

   Sources:

   - kicad:pcbnew/drc/rule_editor/drc_re_allowed_orientation_overlay_panel.cpp
   - https://www.altium.com/documentation/altium-designer/pcb-design-rule-types

.. req:: Allowed component sides
   :id: REQ_RUL_092
   :status: proposed
   :priority: could
   :area: RUL
   :subarea: Mask, paste, silkscreen and assembly checks
   :kicad: partial
   :altium: yes
   :orcad: unknown
   :allegro: partial
   :ticad: unassessed

   ticad shall flag a component placed on a board side that the rule scope does not allow.

   Altium Component Orientations and Permitted Layers rules. KiCad 10 rule editor "Allowed orientation". Cadence handles this through DFA and placement properties.

   Surveyed as: SRV_RUL_076.

   Sources:

   - kicad:pcbnew/drc/rule_editor/drc_re_allowed_orientation_overlay_panel.cpp
   - https://www.altium.com/documentation/altium-designer/pcb-design-rule-types

.. req:: Fiducial presence
   :id: REQ_RUL_093
   :status: proposed
   :priority: could
   :area: RUL
   :subarea: Mask, paste, silkscreen and assembly checks
   :kicad: no
   :altium: unknown
   :orcad: unknown
   :allegro: partial
   :ticad: unassessed

   ticad shall check that the board has the number of fiducials required by the assembly rules.

   Allegro DFM / DFA fiducial checks are offered in DesignTrue extended sign-off. Not found in KiCad.

   Surveyed as: SRV_RUL_077.

   Sources:

   - https://www.ema-eda.com/products/allegro/whats-new

.. req:: Fiducial and tooling hole clearance
   :id: REQ_RUL_094
   :status: proposed
   :priority: could
   :area: RUL
   :subarea: Mask, paste, silkscreen and assembly checks
   :kicad: no
   :altium: unknown
   :orcad: unknown
   :allegro: partial
   :ticad: unassessed

   ticad shall check clearance around fiducials and tooling holes against the assembly rules.

   Allegro DFM / DFA fiducial checks are offered in DesignTrue extended sign-off. Not found in KiCad.

   Surveyed as: SRV_RUL_077.

   Sources:

   - https://www.ema-eda.com/products/allegro/whats-new

.. req:: Escape routing feasibility
   :id: REQ_RUL_095
   :status: proposed
   :priority: could
   :area: RUL
   :subarea: Mask, paste, silkscreen and assembly checks
   :kicad: no
   :altium: no
   :orcad: no
   :allegro: yes
   :ticad: unassessed

   ticad shall check whether the pins of a dense package, such as a BGA, can be escape routed.

   Allegro X 26.1 Venture adds five DesignTrue DFA component-level checks for escape routing and pad dispersal.

   Surveyed as: SRV_RUL_078.

   Sources:

   - https://www.ema-eda.com/products/allegro/whats-new

.. req:: Pad dispersal check
   :id: REQ_RUL_096
   :status: proposed
   :priority: could
   :area: RUL
   :subarea: Mask, paste, silkscreen and assembly checks
   :kicad: no
   :altium: no
   :orcad: no
   :allegro: yes
   :ticad: unassessed

   ticad shall check the dispersal of pads of a dense package against the assembly rules.

   Allegro X 26.1 Venture adds five DesignTrue DFA component-level checks for escape routing and pad dispersal.

   Surveyed as: SRV_RUL_078.

   Sources:

   - https://www.ema-eda.com/products/allegro/whats-new

Copper pours, thermals and connectivity
---------------------------------------

.. req:: Zone connection style rules
   :id: REQ_RUL_097
   :status: proposed
   :priority: must
   :area: RUL
   :subarea: Copper pours, thermals and connectivity
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall fill a zone around each pad with the connection style (solid, thermal relief or none), spoke width, gap and spoke count set by the design rule for that pad.

   KiCad 'zone_connection', 'thermal_relief_gap' and 'thermal_spoke_width'. Altium Polygon Connect Style and Power Plane Connect Style. Cadence dynamic shape thermal parameters.

   Surveyed as: SRV_RUL_079.

   Sources:

   - kicad:pcbnew/drc/drc_test_provider_zone_connections.cpp
   - https://www.altium.com/documentation/altium-designer/pcb-design-rule-types

.. req:: Starved thermal check
   :id: REQ_RUL_098
   :status: proposed
   :priority: must
   :area: RUL
   :subarea: Copper pours, thermals and connectivity
   :kicad: yes
   :altium: partial
   :orcad: unknown
   :allegro: yes
   :ticad: unassessed

   ticad shall flag a pad whose thermal relief connects with fewer spokes than the minimum spoke count.

   KiCad DRCE_STARVED_THERMAL with 'min_resolved_spokes'. Altium Polygon Connect Style checks. Cadence thermal connect checks.

   Surveyed as: SRV_RUL_080, SRV_RTE_094.

   Sources:

   - kicad:pcbnew/drc/drc_test_provider_zone_connections.cpp
   - kicad:include/board_design_settings.h

.. req:: Isolated copper islands
   :id: REQ_RUL_099
   :status: proposed
   :priority: must
   :area: RUL
   :subarea: Copper pours, thermals and connectivity
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall flag zone fill islands that have no electrical connection.

   KiCad DRCE_ISOLATED_COPPER and zone island removal. Altium polygon "Remove dead copper". Cadence island removal and Shape > Delete Islands.

   Surveyed as: SRV_RUL_081.

   Sources:

   - kicad:pcbnew/drc/drc_item.h

.. req:: Out-of-date fill detection
   :id: REQ_RUL_101
   :status: proposed
   :priority: must
   :area: RUL
   :subarea: Copper pours, thermals and connectivity
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall detect that a zone fill is out of date with respect to the board.

   KiCad "Refill all zones before performing DRC" and CLI '--refill-zones'. Altium Modified Polygon rule. Allegro dynamic shapes "out of date" status (run Update All before manufacturing output).

   Surveyed as: SRV_RUL_082.

   Sources:

   - kicad:kicad/cli/command_pcb_drc.cpp
   - https://www.altium.com/documentation/altium-designer/pcb-design-rule-types
   - https://www.ema-eda.com/products/allegro/whats-new

.. req:: Refill before DRC
   :id: REQ_RUL_102
   :status: proposed
   :priority: must
   :area: RUL
   :subarea: Copper pours, thermals and connectivity
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall offer to refill out-of-date zones before running DRC.

   KiCad "Refill all zones before performing DRC" and CLI '--refill-zones'. Altium Modified Polygon rule. Allegro dynamic shapes "out of date" status (run Update All before manufacturing output).

   Surveyed as: SRV_RUL_082.

   Sources:

   - kicad:kicad/cli/command_pcb_drc.cpp
   - https://www.altium.com/documentation/altium-designer/pcb-design-rule-types
   - https://www.ema-eda.com/products/allegro/whats-new

.. req:: Unrouted connections
   :id: REQ_RUL_103
   :status: proposed
   :priority: must
   :area: RUL
   :subarea: Copper pours, thermals and connectivity
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall report every unrouted connection with its endpoints and the total count.

   KiCad DRCE_UNCONNECTED_ITEMS and the ratsnest status. Altium Un-Routed Net rule. Cadence Status dialog (unrouted connections percentage).

   Surveyed as: SRV_RUL_083.

   Sources:

   - kicad:pcbnew/drc/drc_test_provider_connectivity.cpp
   - https://www.altium.com/documentation/altium-designer/pcb-design-rule-types

.. req:: Unrouted count display
   :id: REQ_RUL_104
   :status: proposed
   :priority: must
   :area: RUL
   :subarea: Copper pours, thermals and connectivity
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall display the count of unrouted connections in the user interface and update it after each edit.

   KiCad DRCE_UNCONNECTED_ITEMS and the ratsnest status. Altium Un-Routed Net rule. Cadence Status dialog (unrouted connections percentage).

   Surveyed as: SRV_RUL_083.

   Sources:

   - kicad:pcbnew/drc/drc_test_provider_connectivity.cpp
   - https://www.altium.com/documentation/altium-designer/pcb-design-rule-types

.. req:: Shorts
   :id: REQ_RUL_105
   :status: proposed
   :priority: must
   :area: RUL
   :subarea: Copper pours, thermals and connectivity
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall report a copper object that electrically connects two different nets, identifying both nets and the shorting object.

   KiCad DRCE_SHORTING_ITEMS. Altium Short-Circuit rule (with "allow short" for net ties). Cadence reports shorts as spacing DRCs.

   Surveyed as: SRV_RUL_084.

   Sources:

   - kicad:pcbnew/drc/drc_item.h
   - https://www.altium.com/documentation/altium-designer/pcb-design-rule-types

.. req:: Net ties
   :id: REQ_RUL_106
   :status: proposed
   :priority: must
   :area: RUL
   :subarea: Copper pours, thermals and connectivity
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall exempt the designated pad and copper of a net-tie component from short-circuit checks.

   KiCad footprint net-tie pad groups. Altium Short-Circuit rule allow-short scoped to a net-tie component. Cadence net-short property.

   Surveyed as: SRV_RUL_085.

   Sources:

   - kicad:pcbnew/drc/drc_test_provider_footprint_checks.cpp

.. req:: Dangling tracks
   :id: REQ_RUL_107
   :status: proposed
   :priority: must
   :area: RUL
   :subarea: Copper pours, thermals and connectivity
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall flag a track with an unconnected end, with exceptions that a design rule can set.

   KiCad DRCE_DANGLING_TRACK, DRCE_DANGLING_VIA and the 'via_dangling' constraint. Altium Net Antennae rule. Cadence dangling line/via reports.

   Surveyed as: SRV_RUL_086.

   Sources:

   - kicad:pcbnew/drc/drc_test_provider_connectivity.cpp
   - https://www.altium.com/documentation/altium-designer/pcb-design-rule-types

.. req:: Dangling vias
   :id: REQ_RUL_108
   :status: proposed
   :priority: must
   :area: RUL
   :subarea: Copper pours, thermals and connectivity
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall flag a via connected on fewer than two layers, with exceptions that a design rule can set, such as stitching vias.

   KiCad DRCE_DANGLING_TRACK, DRCE_DANGLING_VIA and the 'via_dangling' constraint. Altium Net Antennae rule. Cadence dangling line/via reports.

   Surveyed as: SRV_RUL_086.

   Sources:

   - kicad:pcbnew/drc/drc_test_provider_connectivity.cpp
   - https://www.altium.com/documentation/altium-designer/pcb-design-rule-types

.. req:: Unconnected pins
   :id: REQ_RUL_109
   :status: proposed
   :priority: must
   :area: RUL
   :subarea: Copper pours, thermals and connectivity
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall flag a pad that belongs to a net but has no connection.

   Altium Un-Connected Pin rule. KiCad reports these through unconnected items. Cadence Unconnected Pins report.

   Surveyed as: SRV_RUL_087.

   Sources:

   - https://www.altium.com/documentation/altium-designer/pcb-design-rule-types

.. req:: Overlapping pad nets in a footprint
   :id: REQ_RUL_110
   :status: proposed
   :priority: should
   :area: RUL
   :subarea: Copper pours, thermals and connectivity
   :kicad: yes
   :altium: partial
   :orcad: unknown
   :allegro: partial
   :ticad: unassessed

   ticad shall flag a pad that overlaps a pad of a different net within the same footprint.

   KiCad DRCE_OVERLAPPING_PADS and DRCE_FOOTPRINT.

   Surveyed as: SRV_RUL_088.

   Sources:

   - kicad:pcbnew/drc/drc_test_provider_footprint_checks.cpp

.. req:: Footprint definition errors
   :id: REQ_RUL_111
   :status: proposed
   :priority: should
   :area: RUL
   :subarea: Copper pours, thermals and connectivity
   :kicad: yes
   :altium: partial
   :orcad: unknown
   :allegro: partial
   :ticad: unassessed

   ticad shall flag a footprint whose definition fails an enabled footprint check.

   KiCad DRCE_OVERLAPPING_PADS and DRCE_FOOTPRINT.

   Surveyed as: SRV_RUL_088.

   Sources:

   - kicad:pcbnew/drc/drc_test_provider_footprint_checks.cpp

.. req:: Netlist parity
   :id: REQ_RUL_112
   :status: proposed
   :priority: must
   :area: RUL
   :subarea: Copper pours, thermals and connectivity
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall report differences between the board and the imported netlist: missing, extra and duplicate components, pad net mismatches and attribute mismatches.

   KiCad schematic parity (DRCE_MISSING_FOOTPRINT, DRCE_EXTRA_FOOTPRINT, DRCE_DUPLICATE_FOOTPRINT, DRCE_NET_CONFLICT, DRCE_SCHEMATIC_PARITY, DRCE_SCHEMATIC_FIELDS_PARITY, DRCE_FOOTPRINT_FILTERS). Altium ECO / Differences. Cadence netlist comparison / Design Compare.

   Surveyed as: SRV_RUL_089.

   Sources:

   - kicad:pcbnew/drc/drc_test_provider_schematic_parity.cpp

.. req:: Library footprint mismatch
   :id: REQ_RUL_113
   :status: proposed
   :priority: should
   :area: RUL
   :subarea: Copper pours, thermals and connectivity
   :kicad: yes
   :altium: yes
   :orcad: partial
   :allegro: partial
   :ticad: unassessed

   ticad shall flag a placed footprint that differs from its library source.

   KiCad DRCE_LIB_FOOTPRINT_MISMATCH and DRCE_LIB_FOOTPRINT_ISSUES, with Inspect > Compare Footprint with Library (DiffFootprint). Altium Component Links / "Update from Libraries" checks. Cadence Refresh Symbols.

   Surveyed as: SRV_RUL_090, SRV_LIB_079.

   Sources:

   - kicad:pcbnew/drc/drc_test_provider_library_parity.cpp
   - kicad:pcbnew/tools/board_inspection_tool.cpp

.. req:: Missing library footprint
   :id: REQ_RUL_114
   :status: proposed
   :priority: should
   :area: RUL
   :subarea: Copper pours, thermals and connectivity
   :kicad: yes
   :altium: partial
   :orcad: partial
   :allegro: partial
   :ticad: unassessed

   ticad shall flag a placed footprint whose library source cannot be found.

   KiCad DRCE_LIB_FOOTPRINT_MISMATCH and DRCE_LIB_FOOTPRINT_ISSUES, with Inspect > Compare Footprint with Library (DiffFootprint). Altium Component Links / "Update from Libraries" checks. Cadence Refresh Symbols.

   Surveyed as: SRV_RUL_090.

   Sources:

   - kicad:pcbnew/drc/drc_test_provider_library_parity.cpp
   - kicad:pcbnew/tools/board_inspection_tool.cpp

.. req:: Footprint type consistency
   :id: REQ_RUL_116
   :status: proposed
   :priority: could
   :area: RUL
   :subarea: Copper pours, thermals and connectivity
   :kicad: yes
   :altium: unknown
   :orcad: unknown
   :allegro: unknown
   :ticad: unassessed

   ticad shall flag a footprint whose SMD or through-hole attribute does not match its pads.

   KiCad DRCE_FOOTPRINT_TYPE_MISMATCH.

   Surveyed as: SRV_RUL_091.

   Sources:

   - kicad:pcbnew/drc/drc_test_provider_footprint_checks.cpp

.. req:: Unresolved text variables
   :id: REQ_RUL_117
   :status: proposed
   :priority: could
   :area: RUL
   :subarea: Copper pours, thermals and connectivity
   :kicad: yes
   :altium: partial
   :orcad: unknown
   :allegro: unknown
   :ticad: unassessed

   ticad shall flag text that contains an unresolved variable or field.

   KiCad DRCE_UNRESOLVED_VARIABLE.

   Surveyed as: SRV_RUL_092.

   Sources:

   - kicad:pcbnew/drc/drc_test_provider_misc.cpp

High-speed and electrical constraints
-------------------------------------

.. req:: Net length limits
   :id: REQ_RUL_118
   :status: proposed
   :priority: must
   :area: RUL
   :subarea: High-speed and electrical constraints
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall flag a routed length outside the minimum and maximum for its net, pin pair, net class or group, stating the actual value and the margin.

   KiCad 'length' (DRCE_LENGTH_OUT_OF_RANGE). Altium Length rule. Cadence Total Etch Length and Min/Max Propagation Delay.

   Surveyed as: SRV_RUL_093.

   Sources:

   - kicad:pcbnew/drc/drc_test_provider_matched_length.cpp
   - https://www.altium.com/documentation/altium-designer/pcb-design-rule-types

.. req:: Length matching and skew
   :id: REQ_RUL_119
   :status: proposed
   :priority: must
   :area: RUL
   :subarea: High-speed and electrical constraints
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall check matched-length and maximum-skew rules for a group of nets or pin pairs relative to the longest member or a named target, within a tolerance.

   KiCad 'skew' (with 'within_diff_pairs'; DRCE_SKEW_OUT_OF_RANGE). Altium Matched Lengths. Cadence Relative Propagation Delay match groups with target and tolerance.

   Surveyed as: SRV_RUL_094.

   Sources:

   - kicad:pcbnew/drc/drc_test_provider_matched_length.cpp
   - https://www.altium.com/documentation/altium-designer/pcb-design-rule-types

.. req:: Delay-based constraints
   :id: REQ_RUL_120
   :status: proposed
   :priority: should
   :area: RUL
   :subarea: High-speed and electrical constraints
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall express length and matching design rules in propagation delay computed from the propagation velocity of each layer in the layer stack.

   KiCad 10 tuning profiles (unit delay per layer, via delay overrides, Net Inspector delay columns). Cadence Min/Max and Relative Propagation Delay in ns. Altium xSignals with time-based length.

   Surveyed as: SRV_RUL_095.

   Sources:

   - kicad:pcbnew/dialogs/panel_setup_tuning_profiles.cpp
   - kicad:pcbnew/length_delay_calculation/length_delay_calculation.h

.. req:: Package length contribution
   :id: REQ_RUL_121
   :status: proposed
   :priority: must
   :area: RUL
   :subarea: High-speed and electrical constraints
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall include the pad-to-die length or delay of each pin in length and delay calculations.

   KiCad pad die length / die delay, and via length in the Net Inspector. Cadence pin delay in Constraint Manager. Altium pin package length.

   Surveyed as: SRV_RUL_096.

   Sources:

   - kicad:pcbnew/widgets/pcb_net_inspector_panel.cpp
   - https://community.cadence.com/cadence_blogs_8/b/pcb/posts/setup-pin-delays-in-constraint-manager

.. req:: Via barrel length contribution
   :id: REQ_RUL_122
   :status: proposed
   :priority: must
   :area: RUL
   :subarea: High-speed and electrical constraints
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall include the via barrel length through the layer stack in length and delay calculations.

   KiCad pad die length / die delay, and via length in the Net Inspector. Cadence pin delay in Constraint Manager. Altium pin package length.

   Surveyed as: SRV_RUL_096.

   Sources:

   - kicad:pcbnew/widgets/pcb_net_inspector_panel.cpp
   - https://community.cadence.com/cadence_blogs_8/b/pcb/posts/setup-pin-delays-in-constraint-manager

.. req:: Differential pair width and gap values
   :id: REQ_RUL_123
   :status: proposed
   :priority: must
   :area: RUL
   :subarea: High-speed and electrical constraints
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall let a design rule give differential pair width and gap as minimum, preferred and maximum values per layer.

   KiCad 'diff_pair_gap' (DRCE_DIFF_PAIR_GAP_OUT_OF_RANGE). Altium Differential Pairs Routing. Cadence DP primary gap, neck gap and coupling tolerance.

   Surveyed as: SRV_RUL_097.

   Sources:

   - kicad:pcbnew/drc/drc_test_provider_diff_pair_coupling.cpp
   - https://www.altium.com/documentation/altium-designer/pcb-design-rule-types

.. req:: Differential pair gap check
   :id: REQ_RUL_124
   :status: proposed
   :priority: must
   :area: RUL
   :subarea: High-speed and electrical constraints
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall flag a coupled differential pair whose gap lies outside the minimum and maximum gap.

   KiCad 'diff_pair_gap' (DRCE_DIFF_PAIR_GAP_OUT_OF_RANGE). Altium Differential Pairs Routing. Cadence DP primary gap, neck gap and coupling tolerance.

   Surveyed as: SRV_RUL_097.

   Sources:

   - kicad:pcbnew/drc/drc_test_provider_diff_pair_coupling.cpp
   - https://www.altium.com/documentation/altium-designer/pcb-design-rule-types

.. req:: Differential pair uncoupled length
   :id: REQ_RUL_125
   :status: proposed
   :priority: must
   :area: RUL
   :subarea: High-speed and electrical constraints
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall flag a differential pair whose uncoupled length exceeds the maximum uncoupled length.

   KiCad 'diff_pair_uncoupled' (DRCE_DIFF_PAIR_UNCOUPLED_LENGTH_TOO_LONG). Altium Max Uncoupled Length. Cadence Uncoupled Length.

   Surveyed as: SRV_RUL_098.

   Sources:

   - kicad:pcbnew/drc/drc_test_provider_diff_pair_coupling.cpp

.. req:: Static intra-pair skew
   :id: REQ_RUL_126
   :status: proposed
   :priority: should
   :area: RUL
   :subarea: High-speed and electrical constraints
   :kicad: partial
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall flag a differential pair whose end-to-end skew exceeds the tolerance.

   Cadence Static Phase and Dynamic Phase. Altium Matching Distance in diff pair constraints. KiCad checks static skew within diff pairs only.

   Surveyed as: SRV_RUL_099.

   Sources:

   - https://www.altium.com/documentation/altium-designer/constraint-manager

.. req:: Dynamic intra-pair skew
   :id: REQ_RUL_127
   :status: proposed
   :priority: should
   :area: RUL
   :subarea: High-speed and electrical constraints
   :kicad: partial
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall flag a differential pair whose skew along the route exceeds the tolerance within a set distance.

   Cadence Static Phase and Dynamic Phase. Altium Matching Distance in diff pair constraints. KiCad checks static skew within diff pairs only.

   Surveyed as: SRV_RUL_099.

   Sources:

   - https://www.altium.com/documentation/altium-designer/constraint-manager

.. req:: Via count limits
   :id: REQ_RUL_128
   :status: proposed
   :priority: must
   :area: RUL
   :subarea: High-speed and electrical constraints
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall flag a net or net class whose via count lies outside the minimum and maximum.

   KiCad 'via_count' (DRCE_VIA_COUNT_OUT_OF_RANGE). Altium Maximum Via Count. Cadence Max Via Count and Match Via Count.

   Surveyed as: SRV_RUL_100, SRV_RTE_089.

   Sources:

   - kicad:pcbnew/drc/drc_engine.cpp
   - https://www.altium.com/documentation/altium-designer/pcb-design-rule-types
   - kicad:pcbnew/drc/drc_rule.h
   - https://resources.pcb.cadence.com/blog/getting-started-with-electrical-constraints-in-orcad-x-faq

.. req:: Matched via counts
   :id: REQ_RUL_129
   :status: proposed
   :priority: must
   :area: RUL
   :subarea: High-speed and electrical constraints
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall flag a group of nets whose via counts differ when the group rule requires matched via counts.

   KiCad 'via_count' (DRCE_VIA_COUNT_OUT_OF_RANGE). Altium Maximum Via Count. Cadence Max Via Count and Match Via Count.

   Surveyed as: SRV_RUL_100.

   Sources:

   - kicad:pcbnew/drc/drc_engine.cpp
   - https://www.altium.com/documentation/altium-designer/pcb-design-rule-types

.. req:: Stub length
   :id: REQ_RUL_130
   :status: proposed
   :priority: should
   :area: RUL
   :subarea: High-speed and electrical constraints
   :kicad: no
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall flag a stub longer than the maximum stub length on a net with a defined topology such as a daisy chain or T branch.

   Altium Daisy Chain Stub Length / Max Stub Length. Cadence Stub Length in Wiring. Not in KiCad.

   Surveyed as: SRV_RUL_101.

   Sources:

   - https://www.altium.com/documentation/altium-designer/pcb-design-rule-types

.. req:: Routing topology
   :id: REQ_RUL_131
   :status: proposed
   :priority: should
   :area: RUL
   :subarea: High-speed and electrical constraints
   :kicad: no
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall constrain and check the routing topology of a net as daisy chain, star, fly-by or custom with T-points.

   Altium Routing Topology rule and custom xSignal topology graph. Cadence wiring schedule and the 26.1 Topology Workbench with T-Point symbols.

   Surveyed as: SRV_RUL_102.

   Sources:

   - https://www.altium.com/documentation/altium-designer/pcb-design-rule-types
   - https://www.altium.com/documentation/altium-designer/constraint-manager
   - https://www.ema-eda.com/products/allegro/whats-new

.. req:: Back-drill stub check
   :id: REQ_RUL_132
   :status: proposed
   :priority: should
   :area: RUL
   :subarea: High-speed and electrical constraints
   :kicad: yes
   :altium: yes
   :orcad: partial
   :allegro: yes
   :ticad: unassessed

   ticad shall check each back-drilled via against a design rule that gives its maximum stub length, no-cut layers and back-drill clearance.

   Altium Max Via Stub Length (Back Drilling). Cadence Backdrill Setup and Analysis. KiCad 10 post-machining / backdrill padstacks with DRCE_TRACK_ON_POST_MACHINED_LAYER.

   Surveyed as: SRV_RUL_103, SRV_RTE_080.

   Sources:

   - kicad:pcbnew/drc/drc_item.h
   - https://www.altium.com/documentation/altium-designer/pcb-design-rule-types
   - https://altium.com/documentation/altium-designer/pcb-high-speed-rule-max-via-stub-length-back-drilling
   - https://community.cadence.com/cadence_blogs_8/b/pcb/posts/update-blog-url-first-what-s-good-about-allegro-pcb-editor-backdrill-capability-new-capabilities-in-17-2

.. req:: Tracks on back-drilled layers
   :id: REQ_RUL_133
   :status: proposed
   :priority: should
   :area: RUL
   :subarea: High-speed and electrical constraints
   :kicad: partial
   :altium: yes
   :orcad: unknown
   :allegro: yes
   :ticad: unassessed

   ticad shall flag a connection made on a layer that a back-drill removes.

   Altium Max Via Stub Length (Back Drilling). Cadence Backdrill Setup and Analysis. KiCad 10 post-machining / backdrill padstacks with DRCE_TRACK_ON_POST_MACHINED_LAYER.

   Surveyed as: SRV_RUL_103.

   Sources:

   - kicad:pcbnew/drc/drc_item.h
   - https://www.altium.com/documentation/altium-designer/pcb-design-rule-types

.. req:: Impedance-driven width and gap
   :id: REQ_RUL_134
   :status: proposed
   :priority: must
   :area: RUL
   :subarea: High-speed and electrical constraints
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall derive the track width and differential pair gap of each layer from a target single-ended or differential impedance set per net or net class and from the layer stack.

   Altium Impedance profiles in Layer Stack Manager drive Width and DP rules. Cadence impedance in Cross-Section Editor (24.1) plus an Impedance constraint checked by the Aurora workflow. KiCad 10 tuning profiles compute track width and DP gap from target impedance (DRCE_TUNING_PROFILE_IMPLICIT_RULES).

   Surveyed as: SRV_RUL_104, SRV_RUL_142.

   Sources:

   - kicad:pcbnew/dialogs/panel_setup_tuning_profile_info.cpp
   - https://www.altium.com/documentation/altium-designer/constraint-manager
   - https://resources.pcb.cadence.com/blog/2024-unlocking-new-features-in-orcad-x-presto-a-pcb-layout-recap
   - https://resources.pcb.cadence.com/blog/2024-orcad-x-constraint-manager-webinar-recap-cadence
   - kicad:common/transline_calculations/

.. req:: Impedance deviation check
   :id: REQ_RUL_135
   :status: proposed
   :priority: must
   :area: RUL
   :subarea: High-speed and electrical constraints
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall flag routing whose impedance deviates from the target impedance of its net or net class.

   Altium Impedance profiles in Layer Stack Manager drive Width and DP rules. Cadence impedance in Cross-Section Editor (24.1) plus an Impedance constraint checked by the Aurora workflow. KiCad 10 tuning profiles compute track width and DP gap from target impedance (DRCE_TUNING_PROFILE_IMPLICIT_RULES).

   Surveyed as: SRV_RUL_104.

   Sources:

   - kicad:pcbnew/dialogs/panel_setup_tuning_profile_info.cpp
   - https://www.altium.com/documentation/altium-designer/constraint-manager
   - https://resources.pcb.cadence.com/blog/2024-unlocking-new-features-in-orcad-x-presto-a-pcb-layout-recap
   - https://resources.pcb.cadence.com/blog/2024-orcad-x-constraint-manager-webinar-recap-cadence

.. req:: Parallel run length limit
   :id: REQ_RUL_136
   :status: proposed
   :priority: should
   :area: RUL
   :subarea: High-speed and electrical constraints
   :kicad: partial
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall flag tracks of different nets that run in parallel at a given gap for longer than the maximum parallel length.

   Altium Parallel Segment rule. Cadence Max Parallel, plus Max Xtalk / Peak Xtalk with the high-speed option.

   Surveyed as: SRV_RUL_105, SRV_RTE_133.

   Sources:

   - https://www.altium.com/documentation/altium-designer/pcb-design-rule-types
   - https://www.ema-eda.com/wp-content/uploads/2024/04/allegro-pcb-design-solution.pdf

.. req:: Crosstalk estimate limit
   :id: REQ_RUL_137
   :status: proposed
   :priority: should
   :area: RUL
   :subarea: High-speed and electrical constraints
   :kicad: no
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall flag tracks of different nets whose estimated crosstalk exceeds the limit set by a design rule.

   Altium Parallel Segment rule. Cadence Max Parallel, plus Max Xtalk / Peak Xtalk with the high-speed option.

   Surveyed as: SRV_RUL_105.

   Sources:

   - https://www.altium.com/documentation/altium-designer/pcb-design-rule-types

.. req:: Maximum exposed length
   :id: REQ_RUL_138
   :status: proposed
   :priority: could
   :area: RUL
   :subarea: High-speed and electrical constraints
   :kicad: no
   :altium: no
   :orcad: unknown
   :allegro: yes
   :ticad: unassessed

   ticad shall limit the length of a net routed on outer layers to the maximum exposed length.

   Cadence Max Exposed Length in Wiring.

   Surveyed as: SRV_RUL_106.

   Sources:

   - https://community.cadence.com/cadence_technology_forums/pcb-design/f/allegro-x-pcb-editor/58367

.. req:: Return path check
   :id: REQ_RUL_139
   :status: proposed
   :priority: should
   :area: RUL
   :subarea: High-speed and electrical constraints
   :kicad: no
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall flag a signal routed over a reference plane gap, split or void, or one that changes reference layer without a nearby stitching via.

   Altium Return Path rule. Cadence Aurora Return Path workflow (quality factor) and plane-gap flagging in the impedance workflow. Not in KiCad.

   Surveyed as: SRV_RUL_107.

   Sources:

   - https://www.altium.com/documentation/altium-designer/pcb-design-rule-types
   - https://www.cadence.com/en_US/home/tools/pcb-design-and-analysis/si-pi-analysis/sigrity-aurora.html

.. req:: Stitching via spacing check
   :id: REQ_RUL_140
   :status: proposed
   :priority: could
   :area: RUL
   :subarea: High-speed and electrical constraints
   :kicad: no
   :altium: unknown
   :orcad: unknown
   :allegro: unknown
   :ticad: unassessed

   ticad shall check that stitching vias along a shielded net or plane edge are spaced no further apart than the maximum stitching spacing.

   Commonly done with add-ons or EMI checkers. No native checker confirmed in the surveyed tools; Altium and Cadence provide via stitching/shielding tools but no confirmed DRC.

   Surveyed as: SRV_RUL_108.

   Sources:

   - unverified

.. req:: Signal integrity rule values
   :id: REQ_RUL_141
   :status: proposed
   :priority: could
   :area: RUL
   :subarea: High-speed and electrical constraints
   :kicad: no
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall store signal integrity limits (overshoot, undershoot, slope and flight time) as design rules that simulation checks.

   Altium Signal Integrity rules (Flight Time, Overshoot, Undershoot, Slope, Supply Nets, Stimulus). Cadence SI constraints in the ECSet.

   Surveyed as: SRV_RUL_109.

   Sources:

   - https://www.altium.com/documentation/altium-designer/pcb-design-rule-types

.. req:: Routing priority rule
   :id: REQ_RUL_142
   :status: proposed
   :priority: could
   :area: RUL
   :subarea: High-speed and electrical constraints
   :kicad: no
   :altium: yes
   :orcad: unknown
   :allegro: partial
   :ticad: unassessed

   ticad shall store a routing priority per net or net class as a design rule used by the router and the autorouter.

   Altium Routing Priority and Routing Corners rules.

   Surveyed as: SRV_RUL_110.

   Sources:

   - https://www.altium.com/documentation/altium-designer/pcb-design-rule-types

.. req:: Routing corner style rule
   :id: REQ_RUL_143
   :status: proposed
   :priority: could
   :area: RUL
   :subarea: High-speed and electrical constraints
   :kicad: no
   :altium: yes
   :orcad: unknown
   :allegro: partial
   :ticad: unassessed

   ticad shall store a corner style per net or net class as a design rule used by the router and the autorouter.

   Altium Routing Priority and Routing Corners rules.

   Surveyed as: SRV_RUL_110.

   Sources:

   - https://www.altium.com/documentation/altium-designer/pcb-design-rule-types

.. req:: Wire bond rules
   :id: REQ_RUL_144
   :status: proposed
   :priority: could
   :area: RUL
   :subarea: High-speed and electrical constraints
   :kicad: no
   :altium: yes
   :orcad: no
   :allegro: partial
   :ticad: unassessed

   ticad shall check wire bond constraints for chip-on-board designs.

   Altium Wire Bonding rule. Cadence APD (package tools) bondfinger spacing.

   Surveyed as: SRV_RUL_111.

   Sources:

   - https://www.altium.com/documentation/altium-designer/pcb-design-rule-types

Testability
-----------

.. req:: Test point rules
   :id: REQ_RUL_145
   :status: proposed
   :priority: should
   :area: RUL
   :subarea: Testability
   :kicad: no
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall flag a test point that violates the allowed side, probe size, test-point spacing, under-component restriction or grid set by a design rule.

   Altium Testpoint Style and Testpoint Usage rules. Cadence Testprep parameters and test pin spacing. KiCad only has a "test point" pad fabrication property, with no rules.

   Surveyed as: SRV_RUL_112.

   Sources:

   - https://www.altium.com/documentation/altium-designer/pcb-design-rule-types

.. req:: Test point presence per net
   :id: REQ_RUL_146
   :status: proposed
   :priority: should
   :area: RUL
   :subarea: Testability
   :kicad: no
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall report which nets have a valid test point.

   Altium Testpoint Usage (required / multiple allowed) with the Testpoint Manager report. Cadence Testprep reports. Not in KiCad.

   Surveyed as: SRV_RUL_113.

   Sources:

   - https://www.altium.com/documentation/altium-designer/pcb-design-rule-types

.. req:: Overall testability coverage
   :id: REQ_RUL_147
   :status: proposed
   :priority: should
   :area: RUL
   :subarea: Testability
   :kicad: no
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall report the percentage of nets that have a valid test point.

   Altium Testpoint Usage (required / multiple allowed) with the Testpoint Manager report. Cadence Testprep reports. Not in KiCad.

   Surveyed as: SRV_RUL_113.

   Sources:

   - https://www.altium.com/documentation/altium-designer/pcb-design-rule-types

DRC execution and violation management
--------------------------------------

.. req:: Online DRC
   :id: REQ_RUL_148
   :status: proposed
   :priority: must
   :area: RUL
   :subarea: DRC execution and violation management
   :kicad: partial
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall check each edit as the user makes it and show resulting violations without a manual DRC run.

   Altium Online DRC (per-rule online enable). Cadence live DRC in Allegro/Presto, with DesignTrue DFM checked in-design. KiCad enforces clearances while routing and checks courtyards live during moves, but has no general live DRC.

   Surveyed as: SRV_RUL_114.

   Sources:

   - kicad:pcbnew/drc/drc_interactive_courtyard_clearance.cpp
   - https://www.altium.com/documentation/altium-designer/pcb/drc
   - https://resources.pcb.cadence.com/blog/2024-unlocking-new-features-in-orcad-x-presto-a-pcb-layout-recap
   - https://resources.pcb.cadence.com/blog/2024-orcad-x-constraint-manager-webinar-recap-cadence

.. req:: Batch DRC
   :id: REQ_RUL_149
   :status: proposed
   :priority: must
   :area: RUL
   :subarea: DRC execution and violation management
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall run a full-board batch DRC on demand, with progress reporting and cancellation.

   KiCad Inspect > Design Rules Checker. Altium Tools » Design Rule Check. Cadence Tools » Update DRC and DBDoctor.

   Surveyed as: SRV_RUL_115.

   Sources:

   - kicad:pcbnew/dialogs/dialog_drc.cpp
   - https://www.altium.com/documentation/altium-designer/pcb/drc

.. req:: Incremental DRC
   :id: REQ_RUL_150
   :status: proposed
   :priority: must
   :area: RUL
   :subarea: DRC execution and violation management
   :kicad: no
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall update the online DRC result within 200 milliseconds of an edit on a board of 50,000 tracks by re-checking only the objects that the edit affects.

   Altium online DRC and Cadence live DRC are incremental. KiCad DRC is a full run (with caches).

   Surveyed as: SRV_RUL_116.

   Sources:

   - https://www.altium.com/documentation/altium-designer/pcb/drc
   - kicad:pcbnew/drc/drc_cache_generator.cpp

.. req:: Batch DRC performance
   :id: REQ_RUL_151
   :status: proposed
   :priority: must
   :area: RUL
   :subarea: DRC execution and violation management
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall complete a batch DRC of a board of 100,000 objects in 10 seconds or less.

   KiCad uses multithreaded providers with DRC_RTREE. Allegro 25.1.5 lists DRC performance improvements.

   Surveyed as: SRV_RUL_117.

   Sources:

   - kicad:pcbnew/drc/drc_rtree.h
   - https://www.ema-eda.com/products/allegro/whats-new

.. req:: Report all errors per object
   :id: REQ_RUL_152
   :status: proposed
   :priority: could
   :area: RUL
   :subarea: DRC execution and violation management
   :kicad: yes
   :altium: yes
   :orcad: unknown
   :allegro: unknown
   :ticad: unassessed

   ticad shall let the user choose whether DRC reports only the first violation or every violation for each track or object.

   KiCad "Report All Errors for Each Track" and CLI '--all-track-errors'. Altium has a maximum violation count / stop option in the Design Rule Checker.

   Surveyed as: SRV_RUL_118.

   Sources:

   - kicad:pcbnew/dialogs/dialog_drc.cpp

.. req:: On-canvas violation markers
   :id: REQ_RUL_153
   :status: proposed
   :priority: must
   :area: RUL
   :subarea: DRC execution and violation management
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall display each violation on the board canvas as a marker that shows the offending objects and the measured location and is distinguishable by severity.

   KiCad PCB_MARKER (error/warning/exclusion colours). Altium Violation Detail marker and Violation Overlay (Preferences > DRC Violations Display). Cadence DRC bow-tie markers with codes.

   Surveyed as: SRV_RUL_119.

   Sources:

   - kicad:pcbnew/pcb_marker.cpp
   - https://www.altium.com/documentation/altium-designer/pcb/drc

.. req:: Violation browser
   :id: REQ_RUL_154
   :status: proposed
   :priority: must
   :area: RUL
   :subarea: DRC execution and violation management
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall provide a violation browser that lists violations grouped by type and rule and filters them by severity.

   KiCad DRC dialog (Violations / Unconnected Items / Schematic Parity / Ignored Tests tabs). Altium PCB Rules and Violations panel and Messages panel. Cadence DRC Browser.

   Surveyed as: SRV_RUL_120.

   Sources:

   - kicad:pcbnew/dialogs/dialog_drc.cpp
   - https://www.altium.com/documentation/altium-designer/pcb/drc
   - https://resources.pcb.cadence.com/blog/2024-unlocking-new-features-in-orcad-x-presto-a-pcb-layout-recap
   - https://resources.pcb.cadence.com/blog/2024-orcad-x-constraint-manager-webinar-recap-cadence

.. req:: Violation selection zoom
   :id: REQ_RUL_155
   :status: proposed
   :priority: must
   :area: RUL
   :subarea: DRC execution and violation management
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall zoom to and highlight the objects of a violation when the user selects it in the violation browser.

   KiCad DRC dialog (Violations / Unconnected Items / Schematic Parity / Ignored Tests tabs). Altium PCB Rules and Violations panel and Messages panel. Cadence DRC Browser.

   Surveyed as: SRV_RUL_120.

   Sources:

   - kicad:pcbnew/dialogs/dialog_drc.cpp
   - https://www.altium.com/documentation/altium-designer/pcb/drc
   - https://resources.pcb.cadence.com/blog/2024-unlocking-new-features-in-orcad-x-presto-a-pcb-layout-recap
   - https://resources.pcb.cadence.com/blog/2024-orcad-x-constraint-manager-webinar-recap-cadence

.. req:: Violation detail
   :id: REQ_RUL_156
   :status: proposed
   :priority: must
   :area: RUL
   :subarea: DRC execution and violation management
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall state for each violation the rule name, the rule value, the measured value, the objects involved and the layer.

   KiCad messages such as "(clearance 0.2 mm; actual 0.15 mm)" with "Rule: %s". Altium Violation Details dialog. Cadence DRC report with required and actual values.

   Surveyed as: SRV_RUL_121.

   Sources:

   - kicad:pcbnew/drc/drc_item.cpp
   - https://community.cadence.com/cadence_technology_forums/pcb-design/f/allegro-x-pcb-editor/58471

.. req:: Violation navigation
   :id: REQ_RUL_157
   :status: proposed
   :priority: must
   :area: RUL
   :subarea: DRC execution and violation management
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall step to the next or previous violation from the board canvas and from the violation browser.

   KiCad DRC dialog prev/next. Altium Board Insight (Shift+V) and right-click Violations submenu. Cadence DRC Browser navigation.

   Surveyed as: SRV_RUL_122.

   Sources:

   - https://www.altium.com/documentation/altium-designer/pcb/drc

.. req:: Waivers with comments
   :id: REQ_RUL_158
   :status: proposed
   :priority: must
   :area: RUL
   :subarea: DRC execution and violation management
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall let the user waive an individual violation with a comment, an author and a timestamp stored in the board.

   KiCad "Exclude with comment...", "Exclude all violations of rule '%s'". Altium Waive Selected Violations with the Waived Violation Info dialog (reason, created by/at). Cadence Waive DRC with comment.

   Surveyed as: SRV_RUL_123.

   Sources:

   - kicad:pcbnew/dialogs/dialog_drc.cpp
   - https://www.altium.com/documentation/altium-designer/waiving-drc-violations

.. req:: Waiver of all violations of a rule
   :id: REQ_RUL_159
   :status: proposed
   :priority: must
   :area: RUL
   :subarea: DRC execution and violation management
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall let the user waive all violations of one design rule at once.

   KiCad "Exclude with comment...", "Exclude all violations of rule '%s'". Altium Waive Selected Violations with the Waived Violation Info dialog (reason, created by/at). Cadence Waive DRC with comment.

   Surveyed as: SRV_RUL_123.

   Sources:

   - kicad:pcbnew/dialogs/dialog_drc.cpp
   - https://www.altium.com/documentation/altium-designer/waiving-drc-violations

.. req:: Waiver persistence
   :id: REQ_RUL_160
   :status: proposed
   :priority: must
   :area: RUL
   :subarea: DRC execution and violation management
   :kicad: partial
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall keep waivers across unrelated edits and reloads.

   Altium Waived Violations region with Unwaive. KiCad exclusions are stored in the project and re-matched by item and position. Cadence waived DRC report.

   Surveyed as: SRV_RUL_124.

   Sources:

   - https://www.altium.com/documentation/altium-designer/waiving-drc-violations
   - kicad:pcbnew/drc/drc_engine.cpp

.. req:: Waiver review list
   :id: REQ_RUL_161
   :status: proposed
   :priority: must
   :area: RUL
   :subarea: DRC execution and violation management
   :kicad: partial
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall list waived violations separately for review.

   Altium Waived Violations region with Unwaive. KiCad exclusions are stored in the project and re-matched by item and position. Cadence waived DRC report.

   Surveyed as: SRV_RUL_124.

   Sources:

   - https://www.altium.com/documentation/altium-designer/waiving-drc-violations
   - kicad:pcbnew/drc/drc_engine.cpp

.. req:: Waiver reversal
   :id: REQ_RUL_162
   :status: proposed
   :priority: must
   :area: RUL
   :subarea: DRC execution and violation management
   :kicad: partial
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall let the user reverse a waiver.

   Altium Waived Violations region with Unwaive. KiCad exclusions are stored in the project and re-matched by item and position. Cadence waived DRC report.

   Surveyed as: SRV_RUL_124.

   Sources:

   - https://www.altium.com/documentation/altium-designer/waiving-drc-violations
   - kicad:pcbnew/drc/drc_engine.cpp

.. req:: Waiver invalidation
   :id: REQ_RUL_163
   :status: proposed
   :priority: must
   :area: RUL
   :subarea: DRC execution and violation management
   :kicad: partial
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall invalidate a waiver when the waived geometry changes materially.

   Altium Waived Violations region with Unwaive. KiCad exclusions are stored in the project and re-matched by item and position. Cadence waived DRC report.

   Surveyed as: SRV_RUL_124.

   Sources:

   - https://www.altium.com/documentation/altium-designer/waiving-drc-violations
   - kicad:pcbnew/drc/drc_engine.cpp

.. req:: Severity changes from the browser
   :id: REQ_RUL_164
   :status: proposed
   :priority: should
   :area: RUL
   :subarea: DRC execution and violation management
   :kicad: yes
   :altium: partial
   :orcad: unknown
   :allegro: unknown
   :ticad: unassessed

   ticad shall let the user set the severity of a violation type to error, warning or ignore from the context menu of a violation in the violation browser.

   KiCad "Change severity to Error/Warning for all '%s' violations", "Ignore".

   Surveyed as: SRV_RUL_125.

   Sources:

   - kicad:pcbnew/dialogs/dialog_drc.cpp

.. req:: Jump from violation to rule
   :id: REQ_RUL_165
   :status: proposed
   :priority: should
   :area: RUL
   :subarea: DRC execution and violation management
   :kicad: partial
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall open the design rule that produced a violation directly from that violation.

   Altium PCB Rules and Violations panel (rule ↔ violations). Cadence DRC → Constraint Manager cross-probe. KiCad shows the rule name and supports Inspect Clearance from the marker.

   Surveyed as: SRV_RUL_126.

   Sources:

   - https://www.altium.com/documentation/altium-designer/pcb/drc

.. req:: DRC reports
   :id: REQ_RUL_166
   :status: proposed
   :priority: must
   :area: RUL
   :subarea: DRC execution and violation management
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall write DRC reports in text, HTML and JSON formats containing violations, waivers, unconnected items, parity items and a rule set summary.

   KiCad text report and JSON ('--format json'). Altium Design Rule Verification Report (HTML), including waived violations. Cadence DRC and Waived DRC reports (text/HTML via Quick Reports).

   Surveyed as: SRV_RUL_127.

   Sources:

   - kicad:pcbnew/drc/drc_report.cpp
   - kicad:kicad/cli/command_pcb_drc.cpp
   - https://www.altium.com/documentation/altium-designer/pcb/drc

.. req:: Command-line DRC
   :id: REQ_RUL_167
   :status: proposed
   :priority: must
   :area: RUL
   :subarea: DRC execution and violation management
   :kicad: yes
   :altium: partial
   :orcad: partial
   :allegro: yes
   :ticad: unassessed

   ticad shall provide a headless command that runs DRC with selectable severities, optional zone refill and optional netlist parity checks and writes a report.

   'kicad-cli pcb drc' with '--format', '--severity-\*', '--refill-zones', '--schematic-parity', '--exit-code-violations' and '--save-board'. Altium has OutJob Validation Outputs and Design Release. Cadence runs batch DRC via 'dbdoctor' and SKILL ('axlDBCheck' in 26.1).

   Surveyed as: SRV_RUL_128.

   Sources:

   - kicad:kicad/cli/command_pcb_drc.cpp
   - https://www.altium.com/documentation/altium-designer/pcb/drc
   - https://www.ema-eda.com/products/allegro/whats-new

.. req:: DRC exit code
   :id: REQ_RUL_168
   :status: proposed
   :priority: must
   :area: RUL
   :subarea: DRC execution and violation management
   :kicad: yes
   :altium: partial
   :orcad: partial
   :allegro: yes
   :ticad: unassessed

   ticad shall return a non-zero exit code from the headless DRC command when violations remain.

   'kicad-cli pcb drc' with '--format', '--severity-\*', '--refill-zones', '--schematic-parity', '--exit-code-violations' and '--save-board'. Altium has OutJob Validation Outputs and Design Release. Cadence runs batch DRC via 'dbdoctor' and SKILL ('axlDBCheck' in 26.1).

   Surveyed as: SRV_RUL_128.

   Sources:

   - kicad:kicad/cli/command_pcb_drc.cpp
   - https://www.altium.com/documentation/altium-designer/pcb/drc
   - https://www.ema-eda.com/products/allegro/whats-new

.. req:: Release gating
   :id: REQ_RUL_169
   :status: proposed
   :priority: should
   :area: RUL
   :subarea: DRC execution and violation management
   :kicad: partial
   :altium: yes
   :orcad: unknown
   :allegro: partial
   :ticad: unassessed

   ticad shall apply a user-selected policy of block or warn to manufacturing output when error-level violations or out-of-date fills remain.

   Altium Design Release runs validation outputs (DRC) and can fail the release. KiCad jobsets can include DRC jobs with failure on violations.

   Surveyed as: SRV_RUL_129.

   Sources:

   - https://www.altium.com/documentation/altium-designer/pcb/drc
   - kicad:pcbnew/dialogs/dialog_drc_job_config.cpp

.. req:: Stale marker clearing
   :id: REQ_RUL_170
   :status: proposed
   :priority: must
   :area: RUL
   :subarea: DRC execution and violation management
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall clear stale markers when DRC runs again.

   KiCad "Delete All Markers" ("Delete exclusions too?"). Altium Tools » Reset Error Markers.

   Surveyed as: SRV_RUL_130.

   Sources:

   - kicad:pcbnew/dialogs/dialog_drc.cpp

.. req:: Marker deletion
   :id: REQ_RUL_171
   :status: proposed
   :priority: must
   :area: RUL
   :subarea: DRC execution and violation management
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall delete all markers on request, keeping or removing waivers as the user chooses.

   KiCad "Delete All Markers" ("Delete exclusions too?"). Altium Tools » Reset Error Markers.

   Surveyed as: SRV_RUL_130.

   Sources:

   - kicad:pcbnew/dialogs/dialog_drc.cpp

.. req:: Interactive rule enforcement
   :id: REQ_RUL_172
   :status: proposed
   :priority: must
   :area: RUL
   :subarea: DRC execution and violation management
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall block, highlight or ignore edits that violate design rules during interactive routing, moving and placement, according to a mode that the user selects.

   KiCad router modes (highlight collisions / shove / walkaround) and courtyard checks during moves. Altium interactive routing conflict resolution (ignore, push, walkaround, stop at first). Cadence real-time DRC during etch edit.

   Surveyed as: SRV_RUL_131.

   Sources:

   - kicad:pcbnew/router
   - kicad:pcbnew/drc/drc_interactive_courtyard_clearance.cpp

Inspection and reporting
------------------------

.. req:: Clearance resolution inspector
   :id: REQ_RUL_173
   :status: proposed
   :priority: must
   :area: RUL
   :subarea: Inspection and reporting
   :kicad: yes
   :altium: yes
   :orcad: unknown
   :allegro: partial
   :ticad: unassessed

   ticad shall report, for two selected objects, the clearance that applies on each layer, the rule or override that produced it and the rules considered and rejected.

   KiCad Inspect > Clearance Resolution (InspectClearance), which shows a per-layer resolution trace. Altium Applicable Binary Rules dialog.

   Surveyed as: SRV_RUL_132.

   Sources:

   - kicad:pcbnew/tools/board_inspection_tool.cpp
   - https://www.altium.com/documentation/altium-designer/constraint-manager

.. req:: Rule resolution inspector
   :id: REQ_RUL_174
   :status: proposed
   :priority: must
   :area: RUL
   :subarea: Inspection and reporting
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall list, for a selected object, every applicable design rule with its resolved value and the winning source rule.

   KiCad Inspect > Constraints Resolution (InspectConstraints). Altium Applicable Unary Rules. Cadence Show Element and Constraint Manager actual/required columns.

   Surveyed as: SRV_RUL_133, SRV_RUL_007.

   Sources:

   - kicad:pcbnew/tools/board_inspection_tool.cpp
   - kicad:pcbnew/drc/drc_engine.cpp
   - https://www.altium.com/documentation/altium-designer/constraint-manager

.. req:: Actual versus required values
   :id: REQ_RUL_175
   :status: proposed
   :priority: must
   :area: RUL
   :subarea: Inspection and reporting
   :kicad: partial
   :altium: partial
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall show in the constraint editor, for each net and design rule, the measured value and the margin against the required value, marked pass or fail by colour.

   Cadence Constraint Manager Actual and Margin columns (after Analyze). Altium xSignals panel lengths. KiCad Net Inspector "Group by DRC constraint".

   Surveyed as: SRV_RUL_134.

   Sources:

   - https://community.cadence.com/cadence_technology_forums/pcb-design/f/allegro-x-pcb-editor/58471
   - kicad:pcbnew/widgets/pcb_net_inspector_panel.cpp

.. req:: Net inspector filtering and grouping
   :id: REQ_RUL_177
   :status: proposed
   :priority: must
   :area: RUL
   :subarea: Inspection and reporting
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall filter, group and sort the net inspector list by net class, design rule constraint and user-defined groups.

   KiCad Net Inspector (columns Net Name, Netclass, Total Length, Via Count, Via Length, Track Length, Die Length, Pad Count, delay columns; Group by Netclass / DRC Constraint; custom groups; report file). Altium PCB panel Nets mode. Cadence Constraint Manager actuals and Reports.

   Surveyed as: SRV_RUL_135.

   Sources:

   - kicad:pcbnew/widgets/pcb_net_inspector_panel.cpp

.. req:: Net inspector highlighting
   :id: REQ_RUL_178
   :status: proposed
   :priority: must
   :area: RUL
   :subarea: Inspection and reporting
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall highlight on the board the nets that the user selects in the net inspector.

   KiCad Net Inspector (columns Net Name, Netclass, Total Length, Via Count, Via Length, Track Length, Die Length, Pad Count, delay columns; Group by Netclass / DRC Constraint; custom groups; report file). Altium PCB panel Nets mode. Cadence Constraint Manager actuals and Reports.

   Surveyed as: SRV_RUL_135.

   Sources:

   - kicad:pcbnew/widgets/pcb_net_inspector_panel.cpp

.. req:: Net inspector export
   :id: REQ_RUL_179
   :status: proposed
   :priority: must
   :area: RUL
   :subarea: Inspection and reporting
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall export the net inspector list to a report file.

   KiCad Net Inspector (columns Net Name, Netclass, Total Length, Via Count, Via Length, Track Length, Die Length, Pad Count, delay columns; Group by Netclass / DRC Constraint; custom groups; report file). Altium PCB panel Nets mode. Cadence Constraint Manager actuals and Reports.

   Surveyed as: SRV_RUL_135.

   Sources:

   - kicad:pcbnew/widgets/pcb_net_inspector_panel.cpp

.. req:: Live length readout while routing
   :id: REQ_RUL_180
   :status: proposed
   :priority: must
   :area: RUL
   :subarea: Inspection and reporting
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall display the current length or delay of the net or pair against its target and tolerance during routing and tuning.

   KiCad length tuner status overlay. Altium interactive length gauge. Cadence dynamic timing gauge (Smart Router timing display).

   Surveyed as: SRV_RUL_136.

   Sources:

   - kicad:pcbnew/generators/pcb_tuning_pattern.cpp

.. req:: Board statistics
   :id: REQ_RUL_181
   :status: proposed
   :priority: must
   :area: RUL
   :subarea: Inspection and reporting
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall report board dimensions, area, component counts by type and side, pad, via, net and hole counts, drill table, copper area, minimum track width, clearance and drill used, layer stack thickness and routing completion, optionally for the selection only.

   KiCad Board Statistics (also 'kicad-cli pcb export stats'). Altium Reports » Board Information. Cadence Display » Status and Quick Reports.

   Surveyed as: SRV_RUL_137, SRV_UI_099, SRV_OUT_053.

   Sources:

   - kicad:pcbnew/dialogs/dialog_board_statistics.cpp
   - kicad:kicad/cli/command_pcb_export_stats.cpp
   - kicad:pcbnew/tools/pcb_actions.cpp
   - https://www.altium.com/documentation/altium-designer/pcb/environment-setup
   - kicad:common/jobs/job_export_pcb_stats.h

.. req:: Board statistics export
   :id: REQ_RUL_182
   :status: proposed
   :priority: must
   :area: RUL
   :subarea: Inspection and reporting
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall export the board statistics to a file.

   KiCad Board Statistics (also 'kicad-cli pcb export stats'). Altium Reports » Board Information. Cadence Display » Status and Quick Reports.

   Surveyed as: SRV_RUL_137, SRV_UI_099.

   Sources:

   - kicad:pcbnew/dialogs/dialog_board_statistics.cpp
   - kicad:kicad/cli/command_pcb_export_stats.cpp
   - kicad:pcbnew/tools/pcb_actions.cpp
   - https://www.altium.com/documentation/altium-designer/pcb/environment-setup

.. req:: Design status dashboard
   :id: REQ_RUL_183
   :status: proposed
   :priority: should
   :area: RUL
   :subarea: Inspection and reporting
   :kicad: partial
   :altium: partial
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall show a summary of unrouted connections, DRC counts by severity, out-of-date zones and waived items.

   Cadence Status dialog (Display » Status). Altium status bar / PCB Rules and Violations summary. KiCad DRC dialog counts.

   Surveyed as: SRV_RUL_138.

   Sources:

   - https://www.altium.com/documentation/altium-designer/pcb/drc

.. req:: Measurement tools
   :id: REQ_RUL_184
   :status: proposed
   :priority: must
   :area: RUL
   :subarea: Inspection and reporting
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall measure point-to-point distance, minimum object-to-object distance and track-to-track gap.

   KiCad Measure tool. Altium Measure Distance / Measure Primitives. Cadence Show Measure; X Layout 26.1 adds P2PSS/P2PMS.

   Surveyed as: SRV_RUL_139.

   Sources:

   - https://www.ema-eda.com/products/allegro/whats-new

.. req:: Query-based reports
   :id: REQ_RUL_185
   :status: proposed
   :priority: should
   :area: RUL
   :subarea: Inspection and reporting
   :kicad: partial
   :altium: yes
   :orcad: partial
   :allegro: yes
   :ticad: unassessed

   ticad shall run a user-defined query over the board and export the result as CSV.

   Altium PCB Filter / List panel with export. Cadence Quick Reports and the SKILL 'axlReportGenerate'. KiCad Python API and Net Inspector CSV.

   Surveyed as: SRV_RUL_140.

   Sources:

   - https://www.ema-eda.com/products/allegro/whats-new

.. req:: Scripted reports
   :id: REQ_RUL_186
   :status: proposed
   :priority: should
   :area: RUL
   :subarea: Inspection and reporting
   :kicad: partial
   :altium: yes
   :orcad: partial
   :allegro: yes
   :ticad: unassessed

   ticad shall run a user-defined script over the board and export the result as CSV.

   Altium PCB Filter / List panel with export. Cadence Quick Reports and the SKILL 'axlReportGenerate'. KiCad Python API and Net Inspector CSV.

   Surveyed as: SRV_RUL_140.

   Sources:

   - https://www.ema-eda.com/products/allegro/whats-new

.. req:: Footprint association report
   :id: REQ_RUL_187
   :status: proposed
   :priority: could
   :area: RUL
   :subarea: Inspection and reporting
   :kicad: yes
   :altium: partial
   :orcad: unknown
   :allegro: unknown
   :ticad: unassessed

   ticad shall report how each placed footprint is associated with its library source and its netlist symbol.

   KiCad Inspect > Show Footprint Associations.

   Surveyed as: SRV_RUL_141.

   Sources:

   - kicad:pcbnew/tools/pcb_actions.cpp

Analysis
--------

.. req:: Layer stack impedance calculation
   :id: REQ_RUL_188
   :status: proposed
   :priority: must
   :area: RUL
   :subarea: Analysis
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall compute single-ended and differential impedance of microstrip, stripline, coplanar and embedded structures from the layer stack.

   Altium Layer Stack Manager Impedance tab (Simbeor solver). Cadence Cross-Section Editor with field solver. KiCad 10 tuning profiles and the pcb_calculator TransLine (analytic models).

   Surveyed as: SRV_RUL_142.

   Sources:

   - kicad:common/transline_calculations/
   - kicad:pcbnew/dialogs/panel_setup_tuning_profile_info.cpp

.. req:: Impedance discontinuity screening
   :id: REQ_RUL_189
   :status: proposed
   :priority: should
   :area: RUL
   :subarea: Analysis
   :kicad: no
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall analyse routed nets for impedance discontinuities per segment and display the result as a colour overlay and a table.

   Cadence Sigrity Aurora Impedance and Coupling workflows (red/yellow/green against the impedance constraint) in Presto and Allegro. Altium SI Analyzer by Keysight (impedance, delay, IL/RL). Not in KiCad.

   Surveyed as: SRV_RUL_143.

   Sources:

   - https://www.cadence.com/en_US/home/tools/pcb-design-and-analysis/si-pi-analysis/sigrity-aurora.html
   - https://www.altium.com/documentation/altium-designer/analyzing-pcb/si-analysis/si-analyzer-keysight

.. req:: Coupling screening
   :id: REQ_RUL_190
   :status: proposed
   :priority: should
   :area: RUL
   :subarea: Analysis
   :kicad: no
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall analyse routed nets for coupling and display the result as a colour overlay and a table.

   Cadence Sigrity Aurora Impedance and Coupling workflows (red/yellow/green against the impedance constraint) in Presto and Allegro. Altium SI Analyzer by Keysight (impedance, delay, IL/RL). Not in KiCad.

   Surveyed as: SRV_RUL_143.

   Sources:

   - https://www.cadence.com/en_US/home/tools/pcb-design-and-analysis/si-pi-analysis/sigrity-aurora.html
   - https://www.altium.com/documentation/altium-designer/analyzing-pcb/si-analysis/si-analyzer-keysight

.. req:: Signal integrity simulation
   :id: REQ_RUL_191
   :status: proposed
   :priority: could
   :area: RUL
   :subarea: Analysis
   :kicad: no
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall simulate reflection and crosstalk before and after layout using IBIS models and extracted interconnect.

   Cadence Aurora Reflection and Crosstalk workflows, Topology Workbench (26.1) and Sigrity. Altium Signal Integrity analyzer (legacy) and SI Analyzer by Keysight. Not in KiCad.

   Surveyed as: SRV_RUL_144.

   Sources:

   - https://www.cadence.com/en_US/home/tools/pcb-design-and-analysis/si-pi-analysis/sigrity-aurora.html
   - https://www.ema-eda.com/products/allegro/whats-new

.. req:: Return path analysis
   :id: REQ_RUL_192
   :status: proposed
   :priority: should
   :area: RUL
   :subarea: Analysis
   :kicad: no
   :altium: partial
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall compute a quality metric for the return-current path of each routed signal and report the locations of reference discontinuities.

   Cadence Aurora Return Path workflow (quality factor, 1.0 ideal). Altium Return Path rule.

   Surveyed as: SRV_RUL_145.

   Sources:

   - https://www.cadence.com/en_US/home/tools/pcb-design-and-analysis/si-pi-analysis/sigrity-aurora.html
   - https://www.altium.com/documentation/altium-designer/pcb-design-rule-types

.. req:: DC voltage drop analysis
   :id: REQ_RUL_193
   :status: proposed
   :priority: should
   :area: RUL
   :subarea: Analysis
   :kicad: no
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall compute DC voltage drop and current density on power nets from source and sink definitions, display them as board overlays and report pass or fail against limits.

   Altium Power Analyzer by Keysight (formerly PDN Analyzer). Cadence Aurora IR Drop workflow (voltage, IR drop, current density overlays). Not in KiCad.

   Surveyed as: SRV_RUL_146.

   Sources:

   - https://www.altium.com/documentation/altium-designer/pdn-analyzer-ad
   - https://www.cadence.com/en_US/home/tools/pcb-design-and-analysis/si-pi-analysis/sigrity-aurora.html

.. req:: Decoupling placement analysis
   :id: REQ_RUL_194
   :status: proposed
   :priority: could
   :area: RUL
   :subarea: Analysis
   :kicad: no
   :altium: unknown
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall analyse the placement of decoupling capacitors.

   OrCAD X Presto lists Decap Placement analysis. Sigrity PowerSI / OptimizePI for Allegro.

   Surveyed as: SRV_RUL_147.

   Sources:

   - https://community.cadence.com/cadence_technology_forums/orcadx/f/orcad-x-presto-pcb/66009

.. req:: Power plane impedance analysis
   :id: REQ_RUL_195
   :status: proposed
   :priority: could
   :area: RUL
   :subarea: Analysis
   :kicad: no
   :altium: unknown
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall analyse the impedance of power planes.

   OrCAD X Presto lists Decap Placement analysis. Sigrity PowerSI / OptimizePI for Allegro.

   Surveyed as: SRV_RUL_147.

   Sources:

   - https://community.cadence.com/cadence_technology_forums/orcadx/f/orcad-x-presto-pcb/66009

.. req:: Thermal analysis
   :id: REQ_RUL_196
   :status: proposed
   :priority: could
   :area: RUL
   :subarea: Analysis
   :kicad: no
   :altium: no
   :orcad: unknown
   :allegro: partial
   :ticad: unassessed

   ticad shall estimate the board temperature rise from component power and copper distribution, including heating of tracks by current.

   Cadence Celsius thermal / Aurora (thermal in APD). Not native to KiCad or Altium Designer.

   Surveyed as: SRV_RUL_148.

   Sources:

   - https://www.cadence.com/en_US/home/tools/pcb-design-and-analysis/si-pi-analysis/sigrity-aurora.html

.. req:: Current capacity check
   :id: REQ_RUL_197
   :status: proposed
   :priority: should
   :area: RUL
   :subarea: Analysis
   :kicad: partial
   :altium: partial
   :orcad: partial
   :allegro: partial
   :ticad: unassessed

   ticad shall flag a net with a declared current whose track width or via count exceeds the temperature-rise limit of IPC-2152 or IPC-2221.

   Calculators exist in all tools (KiCad Track Width, Via Size), but no surveyed tool performs an automatic per-net current DRC beyond IR-drop current density.

   Surveyed as: SRV_RUL_149.

   Sources:

   - kicad:pcb_calculator/calculator_panels/panel_track_width.cpp

.. req:: Manufacturability check suite
   :id: REQ_RUL_198
   :status: proposed
   :priority: must
   :area: RUL
   :subarea: Analysis
   :kicad: partial
   :altium: partial
   :orcad: partial
   :allegro: yes
   :ticad: unassessed

   ticad shall run a manufacturability check suite covering copper features, mask, silkscreen, drill, annular ring, outline, acid traps and slivers against a fabricator profile, in-design or as sign-off.

   Allegro DesignTrue DFM (100+ core, 1000+ extended checks, wizard). Altium manufacturing rules (Acute Angle, Sliver, Silk, Hole). KiCad covers this through the individual DRC providers listed above.

   Surveyed as: SRV_RUL_150.

   Sources:

   - https://www.ema-eda.com/products/allegro/whats-new
   - https://www.altium.com/documentation/altium-designer/pcb-design-rule-types

.. req:: Route quality grading
   :id: REQ_RUL_199
   :status: proposed
   :priority: could
   :area: RUL
   :subarea: Analysis
   :kicad: no
   :altium: no
   :orcad: unknown
   :allegro: yes
   :ticad: unassessed

   ticad shall grade routing quality by detours, via usage, segment counts and phase mismatch and display the grades on the board.

   Allegro Route Vision / Vision Manager, with CSV export and re-import (25.1.5).

   Surveyed as: SRV_RUL_151.

   Sources:

   - https://www.ema-eda.com/products/allegro/whats-new

.. req:: Route quality export
   :id: REQ_RUL_200
   :status: proposed
   :priority: could
   :area: RUL
   :subarea: Analysis
   :kicad: no
   :altium: no
   :orcad: unknown
   :allegro: yes
   :ticad: unassessed

   ticad shall export route quality findings to a file.

   Allegro Route Vision / Vision Manager, with CSV export and re-import (25.1.5).

   Surveyed as: SRV_RUL_151.

   Sources:

   - https://www.ema-eda.com/products/allegro/whats-new

Design review and change tracking
---------------------------------

.. req:: Review comments anchored to the board
   :id: REQ_RUL_201
   :status: proposed
   :priority: should
   :area: RUL
   :subarea: Design review and change tracking
   :kicad: no
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall store in the board review comments anchored to a location or object, each with an author, a timestamp, an open or resolved status and threaded replies.

   Altium 365 commenting in AD (Comments panel). Allegro and OrCAD X Design Markup with comments stored in the database. Not in KiCad.

   Surveyed as: SRV_RUL_152.

   Sources:

   - https://community.cadence.com/cadence_technology_forums/pcb-design/f/allegro-x-pcb-editor/58475

.. req:: Markup layer
   :id: REQ_RUL_202
   :status: proposed
   :priority: could
   :area: RUL
   :subarea: Design review and change tracking
   :kicad: no
   :altium: partial
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall let a reviewer draw arrows, shapes and text on a non-manufacturing review layer that the user can show or hide.

   Cadence Design Markup (Tools menu). Altium 365 comment areas.

   Surveyed as: SRV_RUL_153.

   Sources:

   - https://resources.pcb.cadence.com/home/2024-orcad-x-and-allegro-x

.. req:: Board compare
   :id: REQ_RUL_203
   :status: proposed
   :priority: should
   :area: RUL
   :subarea: Design review and change tracking
   :kicad: partial
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall compare two versions of a board and show the added, removed and changed objects, nets, components and design rules as a list and graphically, with navigation between differences.

   Altium Physical Differences / Show Differences and Altium 365 visual compare. Cadence Design Compare (XML compare, sorted by net). KiCad compares one footprint with its library only.

   Surveyed as: SRV_RUL_154, SRV_UI_141.

   Sources:

   - https://community.cadence.com/cadence_technology_forums/pcb-design/f/allegro-x-pcb-editor/51378
   - kicad:pcbnew/tools/board_inspection_tool.cpp
   - kicad:common/widgets/footprint_diff_widget.cpp
   - kicad:common/git/git_compare_handler.cpp
   - https://community.cadence.com/cadence_technology_forums/pcb-design/f/allegro-x-pcb-editor/51378/comparing-two-pcb-layout-databases-in-allegro-pcb-editor

.. req:: Design rule diff
   :id: REQ_RUL_204
   :status: proposed
   :priority: could
   :area: RUL
   :subarea: Design review and change tracking
   :kicad: partial
   :altium: partial
   :orcad: partial
   :allegro: partial
   :ticad: unassessed

   ticad shall compare the design rules of two boards or versions and report the differences.

   Altium Constraint Manager import flags unmatched objects. Cadence Constraint Manager compare during import of a '.dcf' with a report. KiCad custom rules are text and can be diffed externally.

   Surveyed as: SRV_RUL_155.

   Sources:

   - https://www.altium.com/documentation/altium-designer/constraint-manager

.. req:: ECO review
   :id: REQ_RUL_205
   :status: proposed
   :priority: must
   :area: RUL
   :subarea: Design review and change tracking
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall present the changes applied from the netlist (added, removed or changed components and nets) for review before the user accepts them.

   Altium Engineering Change Order dialog (validate/execute, report). KiCad Update PCB from Schematic change list. Cadence netrev / Import Logic reports.

   Surveyed as: SRV_RUL_156.

   Sources:

   - kicad:pcbnew/dialogs/dialog_import_netlist.cpp

.. req:: ECO record
   :id: REQ_RUL_206
   :status: proposed
   :priority: must
   :area: RUL
   :subarea: Design review and change tracking
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall record each change applied from the netlist.

   Altium Engineering Change Order dialog (validate/execute, report). KiCad Update PCB from Schematic change list. Cadence netrev / Import Logic reports.

   Surveyed as: SRV_RUL_156.

   Sources:

   - kicad:pcbnew/dialogs/dialog_import_netlist.cpp

.. req:: Review sign-off workflow
   :id: REQ_RUL_207
   :status: proposed
   :priority: could
   :area: RUL
   :subarea: Design review and change tracking
   :kicad: no
   :altium: yes
   :orcad: unknown
   :allegro: unknown
   :ticad: unassessed

   ticad shall provide a review workflow with reviewers, a checklist, issue assignment and approval states tied to a board revision.

   Altium 365 Design Reviews (with comments and tasks). Cadence uses Allegro Pulse / team design in enterprise tiers (details not public). Not in KiCad.

   Surveyed as: SRV_RUL_157.

   Sources:

   - unverified

.. req:: Violation history across revisions
   :id: REQ_RUL_208
   :status: proposed
   :priority: could
   :area: RUL
   :subarea: Design review and change tracking
   :kicad: no
   :altium: no
   :orcad: no
   :allegro: no
   :ticad: unassessed

   ticad shall compare DRC results between two revisions and show new, fixed and persisting violations.

   Achievable with KiCad JSON reports plus external tools. No surveyed tool has this built in.

   Surveyed as: SRV_RUL_158.

   Sources:

   - kicad:pcbnew/drc/drc_report.cpp

Calculators
-----------

.. req:: Track width and current calculator
   :id: REQ_RUL_209
   :status: proposed
   :priority: should
   :area: RUL
   :subarea: Calculators
   :kicad: yes
   :altium: no
   :orcad: unknown
   :allegro: unknown
   :ticad: unassessed

   ticad shall provide a calculator for track width against current and temperature rise per IPC-2221 and IPC-2152 that reports resistance, voltage drop and power loss.

   KiCad pcb_calculator Track Width (IPC-2221). Altium and Cadence rely on external or web calculators; Saturn-style tools are common.

   Surveyed as: SRV_RUL_159.

   Sources:

   - kicad:pcb_calculator/calculator_panels/panel_track_width.cpp

.. req:: Via properties calculator
   :id: REQ_RUL_210
   :status: proposed
   :priority: should
   :area: RUL
   :subarea: Calculators
   :kicad: yes
   :altium: no
   :orcad: unknown
   :allegro: unknown
   :ticad: unassessed

   ticad shall provide a via calculator that gives resistance, current capacity, thermal resistance, capacitance and inductance from geometry and plating.

   KiCad Via Size calculator.

   Surveyed as: SRV_RUL_160.

   Sources:

   - kicad:pcb_calculator/calculator_panels/panel_via_size.cpp

.. req:: Transmission line calculator
   :id: REQ_RUL_211
   :status: proposed
   :priority: must
   :area: RUL
   :subarea: Calculators
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall provide a transmission-line calculator for microstrip, stripline, coplanar waveguide with ground, coupled microstrip and coupled stripline, in analysis and synthesis directions.

   KiCad TransLine (also coax, twisted pair, rectangular waveguide). Altium Layer Stack Manager impedance. Cadence Cross-Section Editor.

   Surveyed as: SRV_RUL_161.

   Sources:

   - kicad:pcb_calculator/transline/
   - kicad:common/transline_calculations/

.. req:: IPC-2221 electrical spacing calculator
   :id: REQ_RUL_212
   :status: proposed
   :priority: should
   :area: RUL
   :subarea: Calculators
   :kicad: yes
   :altium: no
   :orcad: unknown
   :allegro: unknown
   :ticad: unassessed

   ticad shall provide a clearance calculator from voltage per IPC-2221 for internal, external, coated and uncoated conductors.

   KiCad Electrical Spacing (IPC-2221 and IEC 60664 panels).

   Surveyed as: SRV_RUL_162, SRV_RUL_044.

   Sources:

   - kicad:pcb_calculator/calculator_panels/panel_electrical_spacing_ipc2221.cpp
   - kicad:pcb_calculator/calculator_panels/iec60664.cpp
   - kicad:pcb_calculator/calculator_panels/panel_electrical_spacing_iec60664.cpp

.. req:: IEC 60664 electrical spacing calculator
   :id: REQ_RUL_213
   :status: proposed
   :priority: should
   :area: RUL
   :subarea: Calculators
   :kicad: yes
   :altium: no
   :orcad: unknown
   :allegro: unknown
   :ticad: unassessed

   ticad shall provide a creepage and clearance calculator per IEC 60664 by voltage, pollution degree, material group and overvoltage category.

   KiCad Electrical Spacing (IPC-2221 and IEC 60664 panels).

   Surveyed as: SRV_RUL_162, SRV_RUL_044.

   Sources:

   - kicad:pcb_calculator/calculator_panels/panel_electrical_spacing_ipc2221.cpp
   - kicad:pcb_calculator/calculator_panels/iec60664.cpp
   - kicad:pcb_calculator/calculator_panels/panel_electrical_spacing_iec60664.cpp

.. req:: Fusing current calculator
   :id: REQ_RUL_214
   :status: proposed
   :priority: could
   :area: RUL
   :subarea: Calculators
   :kicad: yes
   :altium: no
   :orcad: unknown
   :allegro: unknown
   :ticad: unassessed

   ticad shall provide a fusing-current calculator for tracks using the Onderdonk equation.

   KiCad Fusing Current.

   Surveyed as: SRV_RUL_163.

   Sources:

   - kicad:pcb_calculator/calculator_panels/panel_fusing_current.cpp

.. req:: Board class reference
   :id: REQ_RUL_215
   :status: proposed
   :priority: could
   :area: RUL
   :subarea: Calculators
   :kicad: yes
   :altium: no
   :orcad: unknown
   :allegro: unknown
   :ticad: unassessed

   ticad shall provide a reference of fabrication classes (IPC classes with minimum widths, clearances and annular rings) that the user can use to seed design rule values.

   KiCad Board Classes panel.

   Surveyed as: SRV_RUL_164.

   Sources:

   - kicad:pcb_calculator/calculator_panels/panel_board_class.cpp

.. req:: Propagation delay and wavelength calculator
   :id: REQ_RUL_216
   :status: proposed
   :priority: should
   :area: RUL
   :subarea: Calculators
   :kicad: yes
   :altium: partial
   :orcad: partial
   :allegro: partial
   :ticad: unassessed

   ticad shall provide a calculator that converts between length, delay, frequency and wavelength for a given effective dielectric constant.

   KiCad Wavelength panel. Cadence/Altium provide this through stackup delay settings.

   Surveyed as: SRV_RUL_165.

   Sources:

   - kicad:pcb_calculator/calculator_panels/panel_wavelength.cpp

.. req:: Auxiliary calculators
   :id: REQ_RUL_217
   :status: proposed
   :priority: could
   :area: RUL
   :subarea: Calculators
   :kicad: yes
   :altium: no
   :orcad: no
   :allegro: no
   :ticad: unassessed

   ticad shall provide calculators for RF attenuators, regulator dividers, E-series resistors, colour codes, cable size and galvanic corrosion.

   KiCad pcb_calculator panels: RF Attenuators, Regulators, E-Series, Color Code, Cable Size, Galvanic Corrosion.

   Surveyed as: SRV_RUL_166.

   Sources:

   - kicad:pcb_calculator/calculator_panels/

.. req:: Calculator results into rules
   :id: REQ_RUL_218
   :status: proposed
   :priority: should
   :area: RUL
   :subarea: Calculators
   :kicad: partial
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   ticad shall apply a calculator result (width, gap or clearance) to a net class or design rule when the user chooses.

   KiCad 10 tuning profiles compute width and gap from impedance into rules. Altium impedance profiles feed width and differential pair rules, and Cadence cross-section impedance feeds constraint sets. Standalone calculators in the surveyed tools do not write rules.

   Surveyed as: SRV_RUL_167, SRV_RUL_044.

   Sources:

   - kicad:pcbnew/dialogs/panel_setup_tuning_profiles.cpp
   - https://www.altium.com/documentation/altium-designer/constraint-manager
   - kicad:pcb_calculator/calculator_panels/panel_electrical_spacing_iec60664.cpp
   - kicad:pcb_calculator/calculator_panels/panel_electrical_spacing_ipc2221.cpp

