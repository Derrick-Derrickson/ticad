Rules, verification and analysis
================================

Scope: the constraint and rule system, every rule category the leading tools check, DRC execution and violation management, net and design inspection, analysis, design review and calculators. PCB layout only.

Survey basis: KiCad 10 source ('third_party/kicad', read only), Altium Designer public documentation, and Cadence OrCAD X / Allegro X public material (Cadence product pages, Cadence PCB resources blog, Cadence community, EMA release summaries). Cadence's own online help is not public, and several Cadence pages refused automated fetches, so Cadence entries draw on public summaries. Where support could not be confirmed, the entry says "unknown".

Abbreviations used in the source paths:

- 'KI' = '/home/tom/dev/ticad/third_party/kicad'
- 'AD-RULES' = https://www.altium.com/documentation/altium-designer/pcb-design-rule-types
- 'AD-CM' = https://www.altium.com/documentation/altium-designer/constraint-manager
- 'AD-DRC' = https://www.altium.com/documentation/altium-designer/pcb/drc
- 'AD-WAIVE' = https://www.altium.com/documentation/altium-designer/waiving-drc-violations
- 'CDN-OX' = https://resources.pcb.cadence.com/blog/2024-unlocking-new-features-in-orcad-x-presto-a-pcb-layout-recap and https://resources.pcb.cadence.com/blog/2024-orcad-x-constraint-manager-webinar-recap-cadence
- 'CDN-WN' = https://www.ema-eda.com/products/allegro/whats-new
- 'CDN-AURORA' = https://www.cadence.com/en_US/home/tools/pcb-design-and-analysis/si-pi-analysis/sigrity-aurora.html

- --

.. needtable::
   :filter: area == 'RUL'
   :columns: id, title, priority, kicad, altium, orcad, allegro
   :style: table
   :sort: id

Constraint system and rule management
-------------------------------------

.. req:: Central constraint store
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

   The editor shall hold every design constraint (physical, spacing, electrical, manufacturing, assembly) in one constraint model that the interactive tools, the router and DRC all read.

   KiCad's DRC_ENGINE resolves board-setup values, net-class values, local overrides and custom rules for both DRC and the PNS router. Altium's Constraint Manager (or the PCB Rules and Constraints Editor) feeds online DRC, batch DRC and interactive routing. Allegro and OrCAD X Constraint Manager is the single source for live DRC and routing.

   Sources:

   - KI/pcbnew/drc/drc_engine.cpp
   - AD-CM
   - CDN-OX

.. req:: Spreadsheet-style constraint manager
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

   The editor shall provide a spreadsheet view of constraints, with rows for nets, net classes, differential pairs and groups and columns for constraint values, that can be edited in place.

   Altium's Constraint Manager has Clearances, Physical, Electrical and All Rules views. Allegro and OrCAD X Constraint Manager have Physical, Spacing, Same Net Spacing, Electrical, Properties, DRC and Manufacturing worksheets. KiCad offers a net-class table in Board Setup > Net Classes, but has no full spreadsheet constraint manager.

   Sources:

   - KI/pcbnew/dialogs/panel_setup_netclasses (common/widgets/panel_setup_netclasses.cpp)
   - AD-CM
   - CDN-OX

.. req:: Rule list editor with typed rule forms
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

   The editor shall provide a rule list editor in which each rule has a name, a type, a scope, constraint values, an enable flag and a priority, and is edited through a form specific to its type.

   Altium has the PCB Rules and Constraints Editor (Design » Rules) and a Rule Wizard. KiCad 10 adds a graphical DRC Rule Editor ('pcbnew/drc/rule_editor/'), with typed panels for routing width, diff pair, via style, permitted layers, allowed orientation, vias under SMD and text height/thickness, and it round-trips to the text rules file.

   Sources:

   - KI/pcbnew/drc/rule_editor/dialog_drc_rule_editor.cpp
   - KI/pcbnew/tools/drc_rule_editor_tool.cpp
   - AD-RULES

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

   The editor shall support a textual design-rule language in which rules can be written, versioned and diffed as plain text, with the same expressive power as the graphical editors.

   KiCad custom rules ('.kicad_dru') use '(rule name (condition "...") (constraint type (min/opt/max)) (layer ...) (severity ...))'. Altium rules can be exported and imported as '.RUL' files, and their scopes are query-language text. Allegro uses SKILL and Constraint Manager '.dcf' / technology files rather than a rule language.

   Sources:

   - KI/pcbnew/drc/drc_rule_parser.cpp
   - KI/pcbnew/dialogs/panel_setup_rules_help_1clauses.md

.. req:: Object query / scope language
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

   The editor shall provide an expression language for rule scopes that can test object type, layer, net, net class, component, footprint, reference, area membership, diff-pair membership, via type, field values and logical combinations of these.

   KiCad conditions use 'A.NetClass == 'X' && B.Type == 'Via'' together with functions such as 'intersectsArea()', 'enclosedByArea()', 'inDiffPair()', 'isCoupledDiffPair()', 'memberOfFootprint()', 'memberOfGroup()', 'memberOfSheet()', 'hasNetclass()', 'hasComponentClass()', 'fromTo()', 'isMicroVia()', 'isBlindVia()', 'isBuriedVia()', 'isPlated()', 'existsOnLayer()', 'getField()', 'intersectsCourtyard()'. Altium uses query expressions (InNetClass, InComponent, WithinRoom, IsVia, OnLayer, ...) with a Query Helper and Query Builder.

   Sources:

   - KI/pcbnew/dialogs/panel_setup_rules_help_8expression_functions.md
   - KI/pcbnew/drc/drc_rule_condition.cpp
   - AD-RULES

.. req:: Binary (pairwise) rule scoping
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

   The editor shall let spacing rules be scoped separately for the two objects of a pair (first object and second object), each with its own query.

   Altium Clearance has "Where the First Object Matches" and "Where the Second Object Matches". KiCad uses A./B. qualifiers in conditions. Cadence uses class-to-class spacing tables.

   Sources:

   - KI/pcbnew/dialogs/panel_setup_rules_help_3items.md
   - AD-CM

.. req:: Rule priority and precedence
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

   The editor shall resolve overlapping rules by a deterministic, user-visible precedence (explicit priority order, or specificity from object over class over default), and shall show the winning rule for any object or pair.

   Altium has numbered priorities per rule type and, in Constraint Manager, automatic precedence (All < class < object). In KiCad, later rules in the file win and local (pad/footprint) overrides win over net classes. In Cadence, the order is object override > CSet assignment > default, with region constraints over global.

   Sources:

   - KI/pcbnew/drc/drc_engine.cpp
   - AD-CM

.. req:: Min / preferred / max values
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

   The editor shall allow numeric constraints to carry minimum, preferred (optimum) and maximum values, with routing tools using the preferred value and DRC checking the limits.

   KiCad uses 'min/opt/max' on track_width, via_diameter, hole_size, diff_pair_gap, length and skew. Altium Width has Min/Preferred/Max. Cadence physical CSets have Min Line Width, Max Line Width and Neck values.

   Sources:

   - KI/pcbnew/dialogs/panel_setup_rules_help_2constraints.md
   - AD-RULES

.. req:: Layer-specific constraint values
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

   The editor shall allow any geometric constraint to take different values per layer, per outer/inner layer group, or per stackup layer.

   KiCad has the '(layer outer\|inner\|F.Cu ...)' clause. In Altium Constraint Manager, typing "5/6" sets inner and outer values, and per-layer tabs are available. Cadence Spacing and Physical CSets can be expanded by layer.

   Sources:

   - KI/pcbnew/drc/drc_rule_parser.cpp (T_layer
   - T_inner
   - T_outer)
   - AD-CM

.. req:: Named constraint sets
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

   The editor shall support named, reusable constraint sets that can be assigned to many nets or classes, so that editing the set updates every assignee.

   Cadence Physical, Spacing and Electrical CSets (ECSets) are referenced from net and class rows. Altium Constraint Manager has Constraint Sets. KiCad net classes play a similar role, but there are no independent sets.

   Sources:

   - AD-CM
   - https://community.cadence.com/cadence_blogs_8/b/pcb/posts/using-constraint-sets-to-manage-design-constraints

.. req:: Per-object constraint overrides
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

   The editor shall allow local constraint overrides on individual pads, footprints, nets and zones (for example clearance, mask expansion, paste margin, thermal settings), and DRC shall honour them.

   KiCad has pad and footprint local clearance, mask and paste overrides (reported as "Local override" in clearance resolution). Allegro 26.1 adds a Net-Level Overrides mode in the Constraints panel. Altium supports object-level rules through query scope.

   Sources:

   - KI/pcbnew/drc/drc_item.cpp ("Local override")
   - CDN-WN

.. req:: In-canvas constraint panel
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

   The editor shall provide a docked constraint panel showing and editing the constraints that apply to the current selection without leaving the layout canvas.

   OrCAD X Presto has a Constraints panel (Electrical, Physical, Spacing, SameNetSpacing) inside the canvas. Allegro X 26.1 has the Constraints panel with Rule Set and Net Override modes. Altium has the PCB Rules and Violations panel and the Properties panel. KiCad has the Properties panel for local overrides only.

   Sources:

   - CDN-OX
   - CDN-WN
   - AD-DRC

.. req:: Rule enable, disable and per-rule check selection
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

   The editor shall allow each rule and each check type to be enabled or disabled independently for online checking and for batch checking.

   The Altium Design Rule Checker dialog has Online and Batch checkboxes per rule type. Cadence has Analysis Modes in Constraint Manager (Analyze » Analysis Modes) with on/off per check, including same-net checks. KiCad uses severity "ignore" per check and per rule.

   Sources:

   - AD-DRC
   - KI/pcbnew/dialogs/panel_setup_rules_help_4severity_names.md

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

   The editor shall let each violation type, and each individual custom rule, be assigned a severity of error, warning or ignore.

   KiCad has Board Setup > Violation Severity and the '(severity error\|warning\|ignore\|exclusion)' clause on rules. The Cadence DRC worksheet allows on/off per DRC. Altium's violation reporting is per rule enable, with severity configurable in some flows.

   Sources:

   - KI/pcbnew/drc/drc_rule_parser.cpp (T_severity)
   - KI/pcbnew/dialogs/dialog_drc.cpp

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

   The editor shall support user-defined assertion rules that flag any object matching an arbitrary expression.

   KiCad has the '(constraint assertion "expr")' constraint, which produces DRCE_ASSERTION_FAILURE. Altium can approximate this with query-scoped rules. Cadence has no direct equivalent outside SKILL.

   Sources:

   - KI/pcbnew/drc/drc_test_provider_misc.cpp

.. req:: Disallow rules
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

   The editor shall support rules that forbid specific object kinds (tracks, vias by type, pads, zones, text, graphics, holes, footprints) within a scope or area.

   KiCad has '(constraint disallow track\|via\|through_via\|blind_via\|buried_via\|micro_via\|pad\|zone\|text\|graphic\|hole\|footprint)' plus rule-area keepouts. Altium has keepout objects and Room rules. Cadence has route keepouts, via keepouts and package keepouts.

   Sources:

   - KI/pcbnew/drc/drc_test_provider_disallow.cpp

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

   The editor shall validate rules as they are edited and report syntax errors, unknown properties, unit errors and unreachable or conflicting rules before DRC runs.

   KiCad Board Setup > Custom Rules has a "Check rule syntax" button and DRC refuses to run on compile failure ("DRC incomplete: could not compile custom design rules"). Altium validates rule queries in the Query Builder and warns of rules that match no objects.

   Sources:

   - KI/pcbnew/dialogs/panel_setup_rules.cpp
   - KI/pcbnew/dialogs/dialog_drc.cpp

.. req:: Rule-matching preview
   :id: REQ_RUL_018
   :status: proposed
   :priority: should
   :area: RUL
   :subarea: Constraint system and rule management
   :kicad: partial
   :altium: yes
   :orcad: partial
   :allegro: partial
   :ticad: unassessed

   The editor shall show which objects a rule scope currently matches, by highlighting them on the board and giving a count.

   Altium's Query Builder / PCB Filter "Apply" selects matching objects, and the Rules panel can test a scope. The KiCad 10 rule editor highlights matched objects. Cadence Constraint Manager rows cross-probe to the canvas.

   Sources:

   - KI/pcbnew/drc/rule_editor/drc_re_condition_group_panel.cpp
   - AD-RULES

.. req:: Rule import, export and templates
   :id: REQ_RUL_019
   :status: proposed
   :priority: must
   :area: RUL
   :subarea: Constraint system and rule management
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   The editor shall export and import complete rule sets (and subsets) to a file, and shall let a new board start from a saved rule template.

   Altium exports and imports '.RUL' rule files, and Constraint Manager exports '.CstrDot'. Cadence exports Constraint Manager '.dcf' files and technology files (File » Import/Export » Technology File). KiCad copies board setup from another board ("Import Settings from Another Board") and supports project templates.

   Sources:

   - AD-CM
   - KI/pcbnew/dialogs/dialog_import_settings.cpp

.. req:: Fabricator capability profiles
   :id: REQ_RUL_020
   :status: proposed
   :priority: should
   :area: RUL
   :subarea: Constraint system and rule management
   :kicad: partial
   :altium: partial
   :orcad: partial
   :allegro: yes
   :ticad: unassessed

   The editor shall let a set of fabricator capability limits (minimum track/space, drill, annular ring, mask web, aspect ratio) be loaded as a named profile that drives the rules.

   KiCad has Board Setup > Constraints with global minimum values plus the pcb_calculator "Board Classes" (IPC classes). Allegro DesignTrue DFM uses fabricator rule libraries. Altium relies on rule templates and the Altium 365 manufacturer workflow.

   Sources:

   - KI/pcbnew/dialogs/panel_setup_constraints.cpp
   - KI/pcb_calculator/calculator_panels/panel_board_class.cpp
   - CDN-WN

.. req:: Rule documentation and help in context
   :id: REQ_RUL_021
   :status: proposed
   :priority: should
   :area: RUL
   :subarea: Constraint system and rule management
   :kicad: yes
   :altium: yes
   :orcad: unknown
   :allegro: unknown
   :ticad: unassessed

   The editor shall provide in-context reference documentation for every constraint type, object property and expression function used in rules.

   KiCad embeds syntax help (clauses, constraints, items, severities, properties, functions, examples) in the Custom Rules panel. Altium links each rule type to its own documentation page.

   Sources:

   - KI/pcbnew/dialogs/panel_setup_rules_help\_\*.md

.. req:: Schematic-originated constraints
   :id: REQ_RUL_022
   :status: proposed
   :priority: should
   :area: RUL
   :subarea: Constraint system and rule management
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   The editor shall import constraints (net classes, diff pairs, rule directives, length groups) carried in the incoming netlist or design data, and report differences between imported and board-side constraints.

   Altium has schematic directives and Constraint Manager sync with orange/green mismatch bars. KiCad net classes and component classes come from the schematic. Cadence front-to-back Constraint Manager sync runs between Capture and PCB.

   Sources:

   - AD-CM
   - KI/pcbnew/netlist_reader

Net classes, groups and regions
-------------------------------

.. req:: Net classes
   :id: REQ_RUL_023
   :status: proposed
   :priority: must
   :area: RUL
   :subarea: Net classes, groups and regions
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   The editor shall support net classes carrying default clearance, track width, via size/drill, microvia size, diff pair width/gap and via gap, and assign each net to one or more classes.

   KiCad net classes (with multiple-class membership and pattern assignment in KiCad 9+) are in Board Setup > Net Classes. Altium has net classes in Object Class Explorer / Constraint Manager. Cadence has Net Classes and Physical/Spacing CSets.

   Sources:

   - KI/common/project/net_settings.cpp
   - AD-CM

.. req:: Pattern-based class assignment
   :id: REQ_RUL_024
   :status: proposed
   :priority: should
   :area: RUL
   :subarea: Net classes, groups and regions
   :kicad: yes
   :altium: yes
   :orcad: partial
   :allegro: partial
   :ticad: unassessed

   The editor shall allow nets to be assigned to classes by name pattern (wildcard or regular expression) as well as explicitly.

   KiCad has netclass assignment patterns and the "Assign Netclass" action. Altium has query-scoped classes and Create Classes from Bus/Diff Pairs. Cadence supports creating classes from net filters.

   Sources:

   - KI/pcbnew/tools/pcb_actions.cpp (assignNetclass)

.. req:: Class-to-class clearance matrix
   :id: REQ_RUL_025
   :status: proposed
   :priority: must
   :area: RUL
   :subarea: Net classes, groups and regions
   :kicad: partial
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   The editor shall provide a class-to-class clearance matrix in which a clearance value (optionally per object pair type and per layer) can be set for each pair of net classes.

   The Altium Constraint Manager Clearances view is a matrix with drill-down to an object-pair table. Cadence Net Class-Class spacing in the Spacing worksheet covers line, pin, via, shape, hole and test pin pairs. KiCad expresses this through custom rules on 'A.NetClass' / 'B.NetClass'.

   Sources:

   - AD-CM
   - KI/pcbnew/dialogs/panel_setup_rules_help_5examples.md

.. req:: Object-pair clearance table
   :id: REQ_RUL_026
   :status: proposed
   :priority: must
   :area: RUL
   :subarea: Net classes, groups and regions
   :kicad: partial
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   The editor shall allow clearance values to differ by object-type pair (track, pad SMD/TH, via, zone/plane, hole, text, board edge), at least in a default table.

   Altium Clearance rule "Advanced" has a minimum clearance matrix (Track, SMD Pad, TH Pad, Via, Copper, Text, Hole). Cadence Spacing CSet has line/pin/via/shape/bond finger/hole columns. KiCad does this by custom rules with 'A.Type' / 'B.Type'.

   Sources:

   - AD-RULES
   - KI/pcbnew/dialogs/panel_setup_rules_help_3items.md

.. req:: Component classes
   :id: REQ_RUL_027
   :status: proposed
   :priority: should
   :area: RUL
   :subarea: Net classes, groups and regions
   :kicad: yes
   :altium: yes
   :orcad: partial
   :allegro: yes
   :ticad: unassessed

   The editor shall support component classes usable in rule scopes for placement and assembly rules.

   KiCad has component classes ('hasComponentClass()', 'assign_component_class'). Altium has component classes in Object Class Explorer. Cadence uses package classes in the DFA matrix.

   Sources:

   - KI/pcbnew/drc/drc_rule_parser.cpp (T_assign_component_class)

.. req:: Constraint regions and rooms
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

   The editor shall support board regions (rooms or constraint areas, optionally per layer) in which different spacing, physical and electrical constraints apply.

   Allegro constraint regions have Region worksheets that override Physical and Spacing CSets. Altium has Rooms with the WithinRoom() query and Room Definition rules. KiCad uses rule areas with 'intersectsArea()' / 'enclosedByArea()' in custom rules.

   Sources:

   - KI/pcbnew/dialogs/dialog_rule_area_properties.cpp
   - AD-CM
   - https://community.cadence.com/cadence_technology_forums/pcb-design/f/allegro-x-pcb-editor/65696/constraint-region

.. req:: Keepout areas
   :id: REQ_RUL_029
   :status: proposed
   :priority: must
   :area: RUL
   :subarea: Net classes, groups and regions
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   The editor shall support keepout areas, per layer, that prohibit tracks, vias, pads, copper pours and footprints, and DRC shall report intrusions.

   KiCad rule areas with keepout flags (DRCE_ALLOWED_ITEMS). Altium keepout objects and polygon cutouts. Cadence route, via, package and shape keepouts.

   Sources:

   - KI/pcbnew/drc/drc_test_provider_disallow.cpp

.. req:: Differential pair definition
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

   The editor shall define differential pairs automatically from net-name suffixes and manually from any two nets, and expose them as rule-scope objects with classes.

   KiCad infers pairs from the '_P/_N' and '+/-' suffixes ('inDiffPair()'). Altium has Create Differential Pairs From Nets and diff pair classes. Cadence has Create » Differential Pair and auto-setup in Constraint Manager.

   Sources:

   - KI/pcbnew/dialogs/panel_setup_rules_help_8expression_functions.md
   - AD-CM

.. req:: Extended nets through series parts
   :id: REQ_RUL_031
   :status: proposed
   :priority: should
   :area: RUL
   :subarea: Net classes, groups and regions
   :kicad: partial
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   The editor shall model extended nets that pass through series passives (resistors, capacitors), so that length, delay and topology rules apply source-to-destination.

   Altium has xNets / xSignals with the xSignals panel and From-To Editor. Cadence has XNets created by assigning signal models to discretes. KiCad has 'fromTo()' length rules but no extended nets.

   Sources:

   - AD-CM
   - KI/pcbnew/dialogs/panel_setup_rules_help_8expression_functions.md

.. req:: Net groups, buses and match groups
   :id: REQ_RUL_032
   :status: proposed
   :priority: must
   :area: RUL
   :subarea: Net classes, groups and regions
   :kicad: partial
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   The editor shall allow arbitrary groups of nets or pin pairs (buses, match groups) to be defined and targeted by length, delay and skew rules.

   Cadence has Match Groups and Net Groups (Relative Propagation Delay). Altium has Matched Lengths rule scoped to net classes or xSignal classes. KiCad uses net classes / 'skew' rules with conditions, plus Net Inspector custom groups.

   Sources:

   - AD-RULES
   - KI/pcbnew/widgets/pcb_net_inspector_panel.cpp

.. req:: Pin-pair and from-to definitions
   :id: REQ_RUL_033
   :status: proposed
   :priority: should
   :area: RUL
   :subarea: Net classes, groups and regions
   :kicad: partial
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   The editor shall support pin-pair (from-to) objects within a net, so that constraints can apply to a specific path rather than the whole net.

   Cadence pin pairs are used throughout the Electrical worksheet. Altium has the From-To Editor and xSignals. KiCad has the 'fromTo()' condition function.

   Sources:

   - KI/pcbnew/dialogs/panel_setup_rules_help_8expression_functions.md
   - AD-CM

Clearance and spacing checks
----------------------------

.. req:: Copper clearance between all object pairs
   :id: REQ_RUL_034
   :status: proposed
   :priority: must
   :area: RUL
   :subarea: Clearance and spacing checks
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   DRC shall check electrical clearance between every pair of copper objects on different nets (track, arc, via, pad, zone fill, copper text and graphics) on every copper layer, using the resolved clearance rule for that pair.

   KiCad uses 'drc_test_provider_copper_clearance' (DRCE_CLEARANCE). Altium has the Clearance rule. Cadence uses Spacing CSets (line/pin/via/shape to each other).

   Sources:

   - KI/pcbnew/drc/drc_test_provider_copper_clearance.cpp
   - AD-RULES

.. req:: Crossing tracks
   :id: REQ_RUL_035
   :status: proposed
   :priority: must
   :area: RUL
   :subarea: Clearance and spacing checks
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   DRC shall flag tracks of different nets that cross on the same layer, separately from ordinary clearance violations.

   KiCad reports DRCE_TRACKS_CROSSING. Altium reports crossings as Short-Circuit violations.

   Sources:

   - KI/pcbnew/drc/drc_item.h

.. req:: Same-net spacing
   :id: REQ_RUL_036
   :status: proposed
   :priority: should
   :area: RUL
   :subarea: Clearance and spacing checks
   :kicad: partial
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   DRC shall optionally check spacing between objects of the same net (for example via-to-via, via-to-pad, track-to-pad, hole-to-hole) using a separate same-net rule set.

   The Cadence Same Net Spacing worksheet must be enabled in Analysis Modes. Altium has the Clearance rule "Ignore same-net" option and the Same Net Clearance constraint. KiCad covers this partly through hole_to_hole and physical_clearance with 'A.Net == B.Net' conditions.

   Sources:

   - AD-CM
   - https://community.cadence.com/cadence_technology_forums/pcb-design/f/allegro-x-pcb-editor/48384

.. req:: Physical (net-agnostic) clearance
   :id: REQ_RUL_037
   :status: proposed
   :priority: should
   :area: RUL
   :subarea: Clearance and spacing checks
   :kicad: yes
   :altium: partial
   :orcad: partial
   :allegro: partial
   :ticad: unassessed

   DRC shall support physical clearance rules that apply regardless of net, between any objects on any layer, including non-copper layers.

   KiCad has 'physical_clearance' and 'physical_hole_clearance' (with the older 'mechanical_clearance' keyword). Altium has Component Clearance and Z-Axis Clearance. Cadence uses DFA and package-to-package rules.

   Sources:

   - KI/pcbnew/drc/drc_test_provider_physical_clearance.cpp

.. req:: Hole-to-copper clearance
   :id: REQ_RUL_038
   :status: proposed
   :priority: must
   :area: RUL
   :subarea: Clearance and spacing checks
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   DRC shall check the clearance from drilled holes (plated and non-plated, including slots) to copper of other nets on every layer.

   KiCad has 'hole_clearance' (DRCE_HOLE_CLEARANCE). Altium covers this in the Clearance object table (Hole column). The Cadence Spacing worksheet has Hole to line/pin/via/shape.

   Sources:

   - KI/pcbnew/drc/drc_test_provider_copper_clearance.cpp
   - AD-RULES

.. req:: Hole-to-hole spacing
   :id: REQ_RUL_039
   :status: proposed
   :priority: must
   :area: RUL
   :subarea: Clearance and spacing checks
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   DRC shall check minimum spacing between drilled holes and report co-located holes.

   KiCad reports DRCE_DRILLED_HOLES_TOO_CLOSE and DRCE_DRILLED_HOLES_COLOCATED. Altium has the Hole To Hole Clearance rule (with an allow-stacked-microvias option). Cadence has Hole-to-hole in Spacing and DFM.

   Sources:

   - KI/pcbnew/drc/drc_test_provider_hole_to_hole.cpp
   - AD-RULES

.. req:: Board edge and cutout clearance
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

   DRC shall check clearance from copper, holes and (optionally) silkscreen to the board outline, internal cutouts and slots.

   KiCad has 'edge_clearance' (DRCE_EDGE_CLEARANCE) and DRCE_SILK_EDGE_CLEARANCE. Altium has the Board Outline Clearance rule. Cadence has a route keepin and a DFM Outline check.

   Sources:

   - KI/pcbnew/drc/drc_test_provider_edge_clearance.cpp
   - AD-RULES

.. req:: Plane and zone clearance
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

   DRC shall check clearance of copper pours and planes (including negative planes' anti-pads) to other-net objects, and report overlapping zone outlines of different nets.

   KiCad reports DRCE_ZONES_INTERSECT and checks zone fills under copper clearance. Altium has Power Plane Clearance and Polygon rules. Cadence uses shape-to-\* spacing and anti-pad checking.

   Sources:

   - KI/pcbnew/drc/drc_item.h
   - AD-RULES

.. req:: Inter-layer (Z-axis) clearance
   :id: REQ_RUL_042
   :status: proposed
   :priority: could
   :area: RUL
   :subarea: Clearance and spacing checks
   :kicad: no
   :altium: partial
   :orcad: unknown
   :allegro: unknown
   :ticad: unassessed

   DRC should check clearance between copper on adjacent layers through the dielectric (Z-axis clearance) where rules require it.

   Altium has the Z-Axis Clearance rule (open beta, 'PCB.Rules.ZAxisClearanceRule'). Not found in KiCad.

   Sources:

   - AD-CM
   - AD-RULES

.. req:: Creepage distance
   :id: REQ_RUL_043
   :status: proposed
   :priority: must
   :area: RUL
   :subarea: Clearance and spacing checks
   :kicad: yes
   :altium: yes
   :orcad: unknown
   :allegro: unknown
   :ticad: unassessed

   DRC shall check creepage (surface path) distance between conductors of specified nets or classes, accounting for slots, cutouts and board edges.

   KiCad has the 'creepage' constraint (DRCE_CREEPAGE, drc_creepage_utils) and an IEC 60664 calculator. Altium has the Creepage Distance rule and per-class creepage in Constraint Manager.

   Sources:

   - KI/pcbnew/drc/drc_test_provider_creepage.cpp
   - AD-RULES

.. req:: High-voltage clearance from standards
   :id: REQ_RUL_044
   :status: proposed
   :priority: could
   :area: RUL
   :subarea: Clearance and spacing checks
   :kicad: partial
   :altium: no
   :orcad: unknown
   :allegro: unknown
   :ticad: unassessed

   The editor should derive voltage-dependent clearance and creepage values from IPC-2221 and IEC 60664 tables for a given voltage, pollution degree and material group, and offer them as rule values.

   KiCad pcb_calculator Electrical Spacing (IPC-2221 and IEC 60664 panels) gives the values, but they must be copied into rules by hand.

   Sources:

   - KI/pcb_calculator/calculator_panels/panel_electrical_spacing_iec60664.cpp
   - KI/pcb_calculator/calculator_panels/panel_electrical_spacing_ipc2221.cpp

.. req:: Courtyard overlap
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

   DRC shall check component courtyards for overlap (with an optional courtyard clearance), and flag missing or malformed courtyards.

   KiCad reports DRCE_OVERLAPPING_FOOTPRINTS, DRCE_MISSING_COURTYARD, DRCE_MALFORMED_COURTYARD and 'courtyard_clearance'. Altium has Component Clearance (with 3D body / courtyard modes). Cadence has place-bound overlap and DFA.

   Sources:

   - KI/pcbnew/drc/drc_test_provider_courtyard_clearance.cpp
   - AD-RULES

.. req:: Holes inside courtyards
   :id: REQ_RUL_046
   :status: proposed
   :priority: could
   :area: RUL
   :subarea: Clearance and spacing checks
   :kicad: yes
   :altium: unknown
   :orcad: unknown
   :allegro: unknown
   :ticad: unassessed

   DRC should flag plated and non-plated holes of other footprints that fall inside a footprint's courtyard.

   KiCad reports DRCE_PTH_IN_COURTYARD and DRCE_NPTH_IN_COURTYARD.

   Sources:

   - KI/pcbnew/drc/drc_item.h

.. req:: Assembly (DFA) spacing matrix
   :id: REQ_RUL_047
   :status: proposed
   :priority: should
   :area: RUL
   :subarea: Clearance and spacing checks
   :kicad: partial
   :altium: partial
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   Also covers BRD_122 (the same feature as surveyed in another area).

   The editor shall check component-to-component spacing that varies by package class, board side and relative orientation (side-to-side, end-to-end, side-to-end).

   Allegro and OrCAD X have a DFA spacing matrix (Constraint Manager DFA worksheet / DFA_DEV_CLASS) checked live during placement, and it can apply in constraint regions. Altium has Component Clearance with vertical/horizontal clearance. KiCad has courtyard clearance only.

   Sources:

   - https://community.cadence.com/cadence_technology_forums/pcb-design/f/allegro-x-pcb-editor/58471
   - AD-RULES

Physical and geometry checks
----------------------------

.. req:: Track width
   :id: REQ_RUL_048
   :status: proposed
   :priority: must
   :area: RUL
   :subarea: Physical and geometry checks
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   DRC shall check that track and arc widths lie within the resolved minimum and maximum, per layer and per scope.

   KiCad 'track_width' (DRCE_TRACK_WIDTH). Altium Width rule. Cadence Physical CSet Min/Max Line Width.

   Sources:

   - KI/pcbnew/drc/drc_test_provider_track_width.cpp
   - AD-RULES

.. req:: Neck-down allowance
   :id: REQ_RUL_049
   :status: proposed
   :priority: should
   :area: RUL
   :subarea: Physical and geometry checks
   :kicad: partial
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   The editor shall support a neck-down width and maximum neck length per rule, allowing tracks to narrow for limited distances (for example in BGA breakout).

   Altium has Routing Neck-Down and SMD Neck-Down rules. Cadence has Min Neck Width and Max Neck Length in the Physical CSet. KiCad achieves this only through area-scoped width rules.

   Sources:

   - AD-RULES

.. req:: Minimum copper connection width
   :id: REQ_RUL_050
   :status: proposed
   :priority: should
   :area: RUL
   :subarea: Physical and geometry checks
   :kicad: yes
   :altium: unknown
   :orcad: unknown
   :allegro: unknown
   :ticad: unassessed

   DRC shall check the minimum width of a net's copper connection path (including through zone necks), not only the drawn track width.

   KiCad 'connection_width' (DRCE_CONNECTION_WIDTH).

   Sources:

   - KI/pcbnew/drc/drc_test_provider_connection_width.cpp

.. req:: Copper slivers and acid traps
   :id: REQ_RUL_051
   :status: proposed
   :priority: should
   :area: RUL
   :subarea: Physical and geometry checks
   :kicad: yes
   :altium: partial
   :orcad: unknown
   :allegro: yes
   :ticad: unassessed

   DRC shall flag copper slivers and acute-angle copper features narrower than a fabrication minimum.

   KiCad DRCE_COPPER_SLIVER (Board Setup sliver width/angle). Altium Acute Angle rule. Allegro DesignTrue DFM copper feature checks.

   Sources:

   - KI/pcbnew/drc/drc_test_provider_sliver_checker.cpp
   - AD-RULES
   - CDN-WN

.. req:: Track angle
   :id: REQ_RUL_052
   :status: proposed
   :priority: should
   :area: RUL
   :subarea: Physical and geometry checks
   :kicad: yes
   :altium: yes
   :orcad: unknown
   :allegro: partial
   :ticad: unassessed

   DRC shall check the angle between connected track segments against minimum and maximum values.

   KiCad 'track_angle' (DRCE_TRACK_ANGLE). Altium Acute Angle rule. Allegro allows the acute-angle check through DFM.

   Sources:

   - KI/pcbnew/drc/drc_test_provider_track_angle.cpp
   - AD-RULES

.. req:: Track segment length
   :id: REQ_RUL_053
   :status: proposed
   :priority: could
   :area: RUL
   :subarea: Physical and geometry checks
   :kicad: yes
   :altium: no
   :orcad: partial
   :allegro: partial
   :ticad: unassessed

   DRC shall check individual track segment lengths against minimum and maximum values.

   KiCad 'track_segment_length' (DRCE_TRACK_SEGMENT_LENGTH). Cadence Physical CSet min line segment / min BB via stagger.

   Sources:

   - KI/pcbnew/drc/drc_test_provider_track_segment_length.cpp

.. req:: Track not centred on via
   :id: REQ_RUL_054
   :status: proposed
   :priority: could
   :area: RUL
   :subarea: Physical and geometry checks
   :kicad: yes
   :altium: unknown
   :orcad: unknown
   :allegro: unknown
   :ticad: unassessed

   DRC should flag track endpoints that terminate inside a via pad but off its centre.

   KiCad 10 reports DRCE_TRACK_NOT_CENTERED_ON_VIA.

   Sources:

   - KI/pcbnew/drc/drc_item.h

.. req:: Annular ring
   :id: REQ_RUL_055
   :status: proposed
   :priority: must
   :area: RUL
   :subarea: Physical and geometry checks
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   DRC shall check the minimum (and optionally maximum) annular ring for vias and plated pads on every copper layer, including per-layer padstacks.

   KiCad 'annular_width' (DRCE_ANNULAR_WIDTH). Altium Minimum Annular Ring. Cadence DFM Annular Ring.

   Sources:

   - KI/pcbnew/drc/drc_test_provider_annular_width.cpp
   - AD-RULES

.. req:: Hole size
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

   DRC shall check drill and slot sizes against min/max limits, separately for through, blind/buried and micro vias and for pad holes.

   KiCad 'hole_size' (DRCE_DRILL_OUT_OF_RANGE, DRCE_MICROVIA_DRILL_OUT_OF_RANGE). Altium Hole Size rule. Cadence drill/padstack checks.

   Sources:

   - KI/pcbnew/drc/drc_test_provider_hole_size.cpp
   - AD-RULES

.. req:: Drill aspect ratio
   :id: REQ_RUL_057
   :status: proposed
   :priority: should
   :area: RUL
   :subarea: Physical and geometry checks
   :kicad: no
   :altium: partial
   :orcad: unknown
   :allegro: partial
   :ticad: unassessed

   DRC shall check the drill aspect ratio (board or span thickness over hole diameter) for through holes and microvias against a fabricator limit.

   Allegro DFM and Altium Hole Size (percentage mode) partly cover this. KiCad has no dedicated check; aspect ratio is only shown in the calculator.

   Sources:

   - AD-RULES

.. req:: Via diameter and via style
   :id: REQ_RUL_058
   :status: proposed
   :priority: must
   :area: RUL
   :subarea: Physical and geometry checks
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   DRC shall check via pad diameter and drill against the via style allowed for the net or region, and the router shall place vias of that style.

   KiCad 'via_diameter' and net-class via sizes. Altium Routing Via Style. Cadence Physical CSet via list.

   Sources:

   - KI/pcbnew/drc/drc_test_provider_via_diameter.cpp
   - AD-RULES

.. req:: Allowed via types per layer pair
   :id: REQ_RUL_059
   :status: proposed
   :priority: must
   :area: RUL
   :subarea: Physical and geometry checks
   :kicad: partial
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   The editor shall define the allowed via spans (through, blind, buried, microvia, stacked/staggered) per layer pair, and DRC shall flag vias whose span or type is not allowed.

   Altium Layer Pairs rule and Layer Stack Manager via types. Cadence Physical CSet via list with BB via definitions, plus allow stacked / stagger rules. KiCad disallows via types by rule ('disallow blind_via', 'isMicroVia()'), and padstack validity checks (DRCE_PADSTACK, DRCE_PADSTACK_INVALID).

   Sources:

   - KI/pcbnew/drc/drc_item.h
   - AD-RULES

.. req:: Padstack validity
   :id: REQ_RUL_060
   :status: proposed
   :priority: should
   :area: RUL
   :subarea: Physical and geometry checks
   :kicad: yes
   :altium: partial
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   DRC shall flag invalid or questionable padstacks (plated holes without copper, through-hole pads without holes, mismatched layer sets).

   KiCad reports DRCE_PADSTACK, DRCE_PADSTACK_INVALID and DRCE_PAD_TH_WITH_NO_HOLE. Allegro has Padstack Editor checks and DBDoctor.

   Sources:

   - KI/pcbnew/drc/drc_test_provider_footprint_checks.cpp

.. req:: Allowed routing layers
   :id: REQ_RUL_061
   :status: proposed
   :priority: must
   :area: RUL
   :subarea: Physical and geometry checks
   :kicad: partial
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   The editor shall restrict nets or classes to a permitted set of routing layers, and DRC shall flag routing on other layers.

   Altium Routing Layers rule. Cadence "Allow on layer" in the Physical CSet and layer sets in Electrical. KiCad 10 rule editor "Permitted layers", plus 'disallow' with a layer clause.

   Sources:

   - KI/pcbnew/drc/rule_editor/drc_re_permitted_layers_overlay_panel.cpp
   - AD-RULES

.. req:: Vias under SMD pads
   :id: REQ_RUL_062
   :status: proposed
   :priority: should
   :area: RUL
   :subarea: Physical and geometry checks
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   DRC shall check whether vias are allowed inside SMD pads (via-in-pad), per rule scope.

   Altium Vias Under SMD rule. KiCad 10 rule editor "Vias under SMD" template. Cadence uses the Physical CSet "Pad-pad connect" / allow via on SMD pin.

   Sources:

   - KI/pcbnew/drc/rule_editor/drc_re_vias_under_smd_overlay_panel.cpp
   - AD-RULES

.. req:: SMD entry and fanout rules
   :id: REQ_RUL_063
   :status: proposed
   :priority: could
   :area: RUL
   :subarea: Physical and geometry checks
   :kicad: no
   :altium: yes
   :orcad: partial
   :allegro: partial
   :ticad: unassessed

   The editor should check how tracks enter SMD pads (entry side, entry angle, distance to first corner) and support fanout-style rules.

   Altium SMD Entry, SMD To Corner and Fanout Control rules. Cadence pin escape and fanout settings.

   Sources:

   - AD-RULES

.. req:: Items on disabled layers and text on edge
   :id: REQ_RUL_064
   :status: proposed
   :priority: must
   :area: RUL
   :subarea: Physical and geometry checks
   :kicad: yes
   :altium: partial
   :orcad: partial
   :allegro: partial
   :ticad: unassessed

   DRC shall flag objects placed on disabled layers, text or dimensions on the board-outline layer, and invalid or unclosed board outlines.

   KiCad reports DRCE_DISABLED_LAYER_ITEM, DRCE_TEXT_ON_EDGECUTS and DRCE_INVALID_OUTLINE.

   Sources:

   - KI/pcbnew/drc/drc_test_provider_misc.cpp

Mask, paste, silkscreen and assembly checks
-------------------------------------------

.. req:: Solder mask expansion rule
   :id: REQ_RUL_065
   :status: proposed
   :priority: must
   :area: RUL
   :subarea: Mask, paste, silkscreen and assembly checks
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   The editor shall define solder mask expansion (and tented or plugged via options) per rule scope, pad or via, and output mask openings accordingly.

   KiCad 'solder_mask_expansion' with board and pad overrides. Altium Solder Mask Expansion rule (with tenting). Cadence handles this in padstack mask layers.

   Sources:

   - KI/pcbnew/dialogs/panel_setup_mask_and_paste.cpp
   - AD-RULES

.. req:: Solder mask sliver / web
   :id: REQ_RUL_066
   :status: proposed
   :priority: must
   :area: RUL
   :subarea: Mask, paste, silkscreen and assembly checks
   :kicad: yes
   :altium: yes
   :orcad: unknown
   :allegro: yes
   :ticad: unassessed

   DRC shall check the minimum solder mask web between adjacent openings.

   Altium Minimum Solder Mask Sliver. KiCad uses Board Setup mask web plus solder mask bridge checks. Cadence DFM mask checks.

   Sources:

   - KI/pcbnew/drc/drc_test_provider_solder_mask.cpp
   - AD-RULES

.. req:: Solder mask bridging between nets
   :id: REQ_RUL_067
   :status: proposed
   :priority: should
   :area: RUL
   :subarea: Mask, paste, silkscreen and assembly checks
   :kicad: yes
   :altium: partial
   :orcad: unknown
   :allegro: partial
   :ticad: unassessed

   DRC shall flag mask openings that would expose copper of different nets in one opening (mask bridge), with an allowance mechanism for intentional cases.

   KiCad DRCE_SOLDERMASK_BRIDGE with the 'bridged_mask' constraint and a per-footprint "allow bridged mask" option.

   Sources:

   - KI/pcbnew/drc/drc_test_provider_solder_mask.cpp

.. req:: Missing mask or paste openings
   :id: REQ_RUL_068
   :status: proposed
   :priority: should
   :area: RUL
   :subarea: Mask, paste, silkscreen and assembly checks
   :kicad: partial
   :altium: partial
   :orcad: unknown
   :allegro: yes
   :ticad: unassessed

   DRC shall flag SMD pads lacking a solder mask or paste opening, and paste on through-hole pads where not intended.

   Allegro DesignTrue DFM checks for missing padstack masks. KiCad has footprint checks for paste/mask layers.

   Sources:

   - https://community.cadence.com/cadence_blogs_8/b/pcb/posts/detect-missing-padstacks-masks-using-allegro-x-designtrue-dfm

.. req:: Paste mask expansion rule
   :id: REQ_RUL_069
   :status: proposed
   :priority: must
   :area: RUL
   :subarea: Mask, paste, silkscreen and assembly checks
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   The editor shall define paste mask expansion as an absolute margin and a ratio per rule scope, footprint or pad.

   KiCad 'solder_paste_abs_margin' and 'solder_paste_rel_margin'. Altium Paste Mask Expansion rule.

   Sources:

   - KI/pcbnew/dialogs/panel_setup_rules_help_2constraints.md
   - AD-RULES

.. req:: Silkscreen over exposed copper
   :id: REQ_RUL_070
   :status: proposed
   :priority: must
   :area: RUL
   :subarea: Mask, paste, silkscreen and assembly checks
   :kicad: yes
   :altium: yes
   :orcad: unknown
   :allegro: yes
   :ticad: unassessed

   DRC shall flag silkscreen that overlaps solder mask openings or exposed copper.

   KiCad DRCE_SILK_MASK_CLEARANCE ("silk_over_copper"). Altium Silk To Solder Mask Clearance. Allegro DFM silkscreen checks.

   Sources:

   - KI/pcbnew/drc/drc_test_provider_silk_clearance.cpp
   - AD-RULES

.. req:: Silk-to-silk clearance
   :id: REQ_RUL_071
   :status: proposed
   :priority: must
   :area: RUL
   :subarea: Mask, paste, silkscreen and assembly checks
   :kicad: yes
   :altium: yes
   :orcad: unknown
   :allegro: yes
   :ticad: unassessed

   DRC shall check clearance between silkscreen objects, including reference designators.

   KiCad 'silk_clearance' (DRCE_SILK_CLEARANCE). Altium Silk To Silk Clearance.

   Sources:

   - KI/pcbnew/drc/drc_test_provider_silk_clearance.cpp
   - AD-RULES

.. req:: Silkscreen to board edge
   :id: REQ_RUL_072
   :status: proposed
   :priority: should
   :area: RUL
   :subarea: Mask, paste, silkscreen and assembly checks
   :kicad: yes
   :altium: yes
   :orcad: unknown
   :allegro: yes
   :ticad: unassessed

   DRC shall check silkscreen clearance to the board outline.

   KiCad DRCE_SILK_EDGE_CLEARANCE. Altium Board Outline Clearance (silk option).

   Sources:

   - KI/pcbnew/drc/drc_item.h

.. req:: Text height and stroke thickness
   :id: REQ_RUL_073
   :status: proposed
   :priority: should
   :area: RUL
   :subarea: Mask, paste, silkscreen and assembly checks
   :kicad: yes
   :altium: partial
   :orcad: unknown
   :allegro: yes
   :ticad: unassessed

   DRC shall check minimum and maximum text height and stroke thickness on silkscreen and copper.

   KiCad 'text_height' / 'text_thickness' (DRCE_TEXT_HEIGHT, DRCE_TEXT_THICKNESS). Altium has silkscreen text checks through the Silk rules and Minimum text height in DFM. Allegro DFM silkscreen.

   Sources:

   - KI/pcbnew/drc/drc_test_provider_text_dims.cpp

.. req:: Text mirroring per side
   :id: REQ_RUL_074
   :status: proposed
   :priority: could
   :area: RUL
   :subarea: Mask, paste, silkscreen and assembly checks
   :kicad: yes
   :altium: unknown
   :orcad: unknown
   :allegro: unknown
   :ticad: unassessed

   DRC should flag non-mirrored text on back layers and mirrored text on front layers.

   KiCad DRCE_MIRRORED_TEXT_ON_FRONT_LAYER and DRCE_NONMIRRORED_TEXT_ON_BACK_LAYER.

   Sources:

   - KI/pcbnew/drc/drc_test_provider_text_mirroring.cpp

.. req:: Component height
   :id: REQ_RUL_075
   :status: proposed
   :priority: should
   :area: RUL
   :subarea: Mask, paste, silkscreen and assembly checks
   :kicad: no
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   DRC shall check component height against maximum (and minimum) limits, per region and side.

   Altium Height rule (with rooms). Cadence uses the package height property with place-bound and package keepout height limits. KiCad has no height rule (3D model only).

   Sources:

   - AD-RULES

.. req:: Component orientation and placement side
   :id: REQ_RUL_076
   :status: proposed
   :priority: could
   :area: RUL
   :subarea: Mask, paste, silkscreen and assembly checks
   :kicad: partial
   :altium: yes
   :orcad: unknown
   :allegro: partial
   :ticad: unassessed

   DRC should check allowed component orientations and allowed placement sides per rule scope.

   Altium Component Orientations and Permitted Layers rules. KiCad 10 rule editor "Allowed orientation". Cadence handles this through DFA and placement properties.

   Sources:

   - KI/pcbnew/drc/rule_editor/drc_re_allowed_orientation_overlay_panel.cpp
   - AD-RULES

.. req:: Fiducials and tooling
   :id: REQ_RUL_077
   :status: proposed
   :priority: could
   :area: RUL
   :subarea: Mask, paste, silkscreen and assembly checks
   :kicad: no
   :altium: unknown
   :orcad: unknown
   :allegro: partial
   :ticad: unassessed

   DRC could check presence and clearance of fiducials and tooling holes per assembly rules.

   Allegro DFM / DFA fiducial checks are offered in DesignTrue extended sign-off. Not found in KiCad.

   Sources:

   - CDN-WN

.. req:: Escape and pad-dispersal DFA checks
   :id: REQ_RUL_078
   :status: proposed
   :priority: could
   :area: RUL
   :subarea: Mask, paste, silkscreen and assembly checks
   :kicad: no
   :altium: no
   :orcad: no
   :allegro: yes
   :ticad: unassessed

   The editor could check escape-routing feasibility and pad dispersal for BGAs and dense packages as assembly checks.

   Allegro X 26.1 Venture adds five DesignTrue DFA component-level checks for escape routing and pad dispersal.

   Sources:

   - CDN-WN

Copper pours, thermals and connectivity
---------------------------------------

.. req:: Zone and plane connection style rules
   :id: REQ_RUL_079
   :status: proposed
   :priority: must
   :area: RUL
   :subarea: Copper pours, thermals and connectivity
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed
   :links: REQ_LIB_005

   The editor shall define zone-to-pad connection style (solid, thermal relief, none) with spoke width, gap and spoke count per rule scope, and fill accordingly.

   KiCad 'zone_connection', 'thermal_relief_gap' and 'thermal_spoke_width'. Altium Polygon Connect Style and Power Plane Connect Style. Cadence dynamic shape thermal parameters.

   Sources:

   - KI/pcbnew/drc/drc_test_provider_zone_connections.cpp
   - AD-RULES

.. req:: Starved thermal check
   :id: REQ_RUL_080
   :status: proposed
   :priority: must
   :area: RUL
   :subarea: Copper pours, thermals and connectivity
   :kicad: yes
   :altium: partial
   :orcad: unknown
   :allegro: partial
   :ticad: unassessed

   Also covers RTE_094 (the same feature as surveyed in another area).

   DRC shall flag pads whose thermal relief connects with fewer spokes than the minimum.

   KiCad DRCE_STARVED_THERMAL with 'min_resolved_spokes'. Altium Polygon Connect Style checks. Cadence thermal connect checks.

   Sources:

   - KI/pcbnew/drc/drc_test_provider_zone_connections.cpp

.. req:: Isolated copper islands
   :id: REQ_RUL_081
   :status: proposed
   :priority: must
   :area: RUL
   :subarea: Copper pours, thermals and connectivity
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   DRC shall flag copper fill islands with no electrical connection, and filling shall optionally remove them.

   KiCad DRCE_ISOLATED_COPPER and zone island removal. Altium polygon "Remove dead copper". Cadence island removal and Shape > Delete Islands.

   Sources:

   - KI/pcbnew/drc/drc_item.h

.. req:: Out-of-date fills
   :id: REQ_RUL_082
   :status: proposed
   :priority: must
   :area: RUL
   :subarea: Copper pours, thermals and connectivity
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   DRC shall detect that copper fills are out of date with respect to the design and offer to refill before checking.

   KiCad "Refill all zones before performing DRC" and CLI '--refill-zones'. Altium Modified Polygon rule. Allegro dynamic shapes "out of date" status (run Update All before manufacturing output).

   Sources:

   - KI/kicad/cli/command_pcb_drc.cpp
   - AD-RULES
   - CDN-WN

.. req:: Unrouted connections
   :id: REQ_RUL_083
   :status: proposed
   :priority: must
   :area: RUL
   :subarea: Copper pours, thermals and connectivity
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   DRC shall report every unrouted connection with its endpoints and the total count, and shall show the count continuously in the user interface.

   KiCad DRCE_UNCONNECTED_ITEMS and the ratsnest status. Altium Un-Routed Net rule. Cadence Status dialog (unrouted connections percentage).

   Sources:

   - KI/pcbnew/drc/drc_test_provider_connectivity.cpp
   - AD-RULES

.. req:: Shorts
   :id: REQ_RUL_084
   :status: proposed
   :priority: must
   :area: RUL
   :subarea: Copper pours, thermals and connectivity
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   DRC shall report copper objects that electrically connect two different nets (shorts), identifying both nets and the shorting item.

   KiCad DRCE_SHORTING_ITEMS. Altium Short-Circuit rule (with "allow short" for net ties). Cadence reports shorts as spacing DRCs.

   Sources:

   - KI/pcbnew/drc/drc_item.h
   - AD-RULES

.. req:: Net ties
   :id: REQ_RUL_085
   :status: proposed
   :priority: must
   :area: RUL
   :subarea: Copper pours, thermals and connectivity
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   The editor shall support net-tie components that intentionally join specific nets, exempting only their designated pads and copper from short-circuit checks.

   KiCad footprint net-tie pad groups. Altium Short-Circuit rule allow-short scoped to a net-tie component. Cadence net-short property.

   Sources:

   - KI/pcbnew/drc/drc_test_provider_footprint_checks.cpp

.. req:: Dangling tracks and vias (antennas)
   :id: REQ_RUL_086
   :status: proposed
   :priority: must
   :area: RUL
   :subarea: Copper pours, thermals and connectivity
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   DRC shall flag tracks with unconnected ends and vias connected on fewer than two layers, with rule-controlled exceptions (for example stitching vias).

   KiCad DRCE_DANGLING_TRACK, DRCE_DANGLING_VIA and the 'via_dangling' constraint. Altium Net Antennae rule. Cadence dangling line/via reports.

   Sources:

   - KI/pcbnew/drc/drc_test_provider_connectivity.cpp
   - AD-RULES

.. req:: Unconnected pins
   :id: REQ_RUL_087
   :status: proposed
   :priority: must
   :area: RUL
   :subarea: Copper pours, thermals and connectivity
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   DRC shall flag pads that belong to a net but have no connection.

   Altium Un-Connected Pin rule. KiCad reports these through unconnected items. Cadence Unconnected Pins report.

   Sources:

   - AD-RULES

.. req:: Overlapping pads in a footprint
   :id: REQ_RUL_088
   :status: proposed
   :priority: should
   :area: RUL
   :subarea: Copper pours, thermals and connectivity
   :kicad: yes
   :altium: partial
   :orcad: unknown
   :allegro: partial
   :ticad: unassessed

   DRC should flag overlapping pads of different nets within a footprint and footprint-definition errors.

   KiCad DRCE_OVERLAPPING_PADS and DRCE_FOOTPRINT.

   Sources:

   - KI/pcbnew/drc/drc_test_provider_footprint_checks.cpp

.. req:: Netlist parity
   :id: REQ_RUL_089
   :status: proposed
   :priority: must
   :area: RUL
   :subarea: Copper pours, thermals and connectivity
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   DRC shall compare the board against the imported netlist and report missing, extra or duplicate components, pad net mismatches and attribute mismatches.

   KiCad schematic parity (DRCE_MISSING_FOOTPRINT, DRCE_EXTRA_FOOTPRINT, DRCE_DUPLICATE_FOOTPRINT, DRCE_NET_CONFLICT, DRCE_SCHEMATIC_PARITY, DRCE_SCHEMATIC_FIELDS_PARITY, DRCE_FOOTPRINT_FILTERS). Altium ECO / Differences. Cadence netlist comparison / Design Compare.

   Sources:

   - KI/pcbnew/drc/drc_test_provider_schematic_parity.cpp

.. req:: Library and footprint parity
   :id: REQ_RUL_090
   :status: proposed
   :priority: should
   :area: RUL
   :subarea: Copper pours, thermals and connectivity
   :kicad: yes
   :altium: partial
   :orcad: partial
   :allegro: partial
   :ticad: unassessed

   DRC shall flag placed footprints that differ from their library source or whose library source cannot be found, and show the differences.

   KiCad DRCE_LIB_FOOTPRINT_MISMATCH and DRCE_LIB_FOOTPRINT_ISSUES, with Inspect > Compare Footprint with Library (DiffFootprint). Altium Component Links / "Update from Libraries" checks. Cadence Refresh Symbols.

   Sources:

   - KI/pcbnew/drc/drc_test_provider_library_parity.cpp
   - KI/pcbnew/tools/board_inspection_tool.cpp

.. req:: Footprint type consistency
   :id: REQ_RUL_091
   :status: proposed
   :priority: could
   :area: RUL
   :subarea: Copper pours, thermals and connectivity
   :kicad: yes
   :altium: unknown
   :orcad: unknown
   :allegro: unknown
   :ticad: unassessed

   DRC should flag footprints whose attributes (SMD/through-hole) do not match their pads.

   KiCad DRCE_FOOTPRINT_TYPE_MISMATCH.

   Sources:

   - KI/pcbnew/drc/drc_test_provider_footprint_checks.cpp

.. req:: Unresolved text variables
   :id: REQ_RUL_092
   :status: proposed
   :priority: could
   :area: RUL
   :subarea: Copper pours, thermals and connectivity
   :kicad: yes
   :altium: partial
   :orcad: unknown
   :allegro: unknown
   :ticad: unassessed

   DRC should flag text containing unresolved variables or fields.

   KiCad DRCE_UNRESOLVED_VARIABLE.

   Sources:

   - KI/pcbnew/drc/drc_test_provider_misc.cpp

High-speed and electrical constraints
-------------------------------------

.. req:: Net length limits
   :id: REQ_RUL_093
   :status: proposed
   :priority: must
   :area: RUL
   :subarea: High-speed and electrical constraints
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   The editor shall support minimum and maximum routed length constraints per net, pin pair, class or group, and DRC shall report out-of-range lengths with the actual value and margin.

   KiCad 'length' (DRCE_LENGTH_OUT_OF_RANGE). Altium Length rule. Cadence Total Etch Length and Min/Max Propagation Delay.

   Sources:

   - KI/pcbnew/drc/drc_test_provider_matched_length.cpp
   - AD-RULES

.. req:: Length matching and skew
   :id: REQ_RUL_094
   :status: proposed
   :priority: must
   :area: RUL
   :subarea: High-speed and electrical constraints
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   The editor shall support matched-length / maximum-skew constraints for groups of nets or pin pairs, relative to the longest member or a named target, with tolerance.

   KiCad 'skew' (with 'within_diff_pairs'; DRCE_SKEW_OUT_OF_RANGE). Altium Matched Lengths. Cadence Relative Propagation Delay match groups with target and tolerance.

   Sources:

   - KI/pcbnew/drc/drc_test_provider_matched_length.cpp
   - AD-RULES

.. req:: Time-domain (delay) constraints
   :id: REQ_RUL_095
   :status: proposed
   :priority: should
   :area: RUL
   :subarea: High-speed and electrical constraints
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   The editor shall express length and matching constraints in propagation delay as well as length, computed from per-layer propagation velocity in the stackup.

   KiCad 10 tuning profiles (unit delay per layer, via delay overrides, Net Inspector delay columns). Cadence Min/Max and Relative Propagation Delay in ns. Altium xSignals with time-based length.

   Sources:

   - KI/pcbnew/dialogs/panel_setup_tuning_profiles.cpp
   - KI/pcbnew/length_delay_calculation/length_delay_calculation.h

.. req:: Pad, package and via length contributions
   :id: REQ_RUL_096
   :status: proposed
   :priority: must
   :area: RUL
   :subarea: High-speed and electrical constraints
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   Length and delay calculations shall include pad-to-die (package) length or delay per pin and via barrel length through the stackup.

   KiCad pad die length / die delay, and via length in the Net Inspector. Cadence pin delay in Constraint Manager. Altium pin package length.

   Sources:

   - KI/pcbnew/widgets/pcb_net_inspector_panel.cpp ("Die Length"
   - "Via Length")
   - https://community.cadence.com/cadence_blogs_8/b/pcb/posts/setup-pin-delays-in-constraint-manager

.. req:: Differential pair gap
   :id: REQ_RUL_097
   :status: proposed
   :priority: must
   :area: RUL
   :subarea: High-speed and electrical constraints
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   The editor shall define diff pair width and gap (min/preferred/max, per layer) and DRC shall check the coupled gap.

   KiCad 'diff_pair_gap' (DRCE_DIFF_PAIR_GAP_OUT_OF_RANGE). Altium Differential Pairs Routing. Cadence DP primary gap, neck gap and coupling tolerance.

   Sources:

   - KI/pcbnew/drc/drc_test_provider_diff_pair_coupling.cpp
   - AD-RULES

.. req:: Differential pair uncoupled length
   :id: REQ_RUL_098
   :status: proposed
   :priority: must
   :area: RUL
   :subarea: High-speed and electrical constraints
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   DRC shall check the maximum uncoupled length of a differential pair.

   KiCad 'diff_pair_uncoupled' (DRCE_DIFF_PAIR_UNCOUPLED_LENGTH_TOO_LONG). Altium Max Uncoupled Length. Cadence Uncoupled Length.

   Sources:

   - KI/pcbnew/drc/drc_test_provider_diff_pair_coupling.cpp

.. req:: Differential pair phase tolerance
   :id: REQ_RUL_099
   :status: proposed
   :priority: should
   :area: RUL
   :subarea: High-speed and electrical constraints
   :kicad: partial
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   DRC should check intra-pair skew both statically (end to end) and dynamically (along the route, within a distance tolerance).

   Cadence Static Phase and Dynamic Phase. Altium Matching Distance in diff pair constraints. KiCad checks static skew within diff pairs only.

   Sources:

   - AD-CM

.. req:: Via count limits
   :id: REQ_RUL_100
   :status: proposed
   :priority: must
   :area: RUL
   :subarea: High-speed and electrical constraints
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   The editor shall limit the number of vias per net or class (min/max) and optionally require matched via counts within a group.

   KiCad 'via_count' (DRCE_VIA_COUNT_OUT_OF_RANGE). Altium Maximum Via Count. Cadence Max Via Count and Match Via Count.

   Sources:

   - KI/pcbnew/drc/drc_engine.cpp
   - AD-RULES

.. req:: Stub length
   :id: REQ_RUL_101
   :status: proposed
   :priority: should
   :area: RUL
   :subarea: High-speed and electrical constraints
   :kicad: no
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   DRC shall check maximum stub length on nets with defined topologies (daisy chains, T branches).

   Altium Daisy Chain Stub Length / Max Stub Length. Cadence Stub Length in Wiring. Not in KiCad.

   Sources:

   - AD-RULES

.. req:: Routing topology
   :id: REQ_RUL_102
   :status: proposed
   :priority: should
   :area: RUL
   :subarea: High-speed and electrical constraints
   :kicad: no
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   The editor should allow a net's routing topology (daisy chain, star, fly-by, custom with T-points) to be constrained and checked.

   Altium Routing Topology rule and custom xSignal topology graph. Cadence wiring schedule and the 26.1 Topology Workbench with T-Point symbols.

   Sources:

   - AD-RULES
   - AD-CM
   - CDN-WN

.. req:: Via stub and back-drill rules
   :id: REQ_RUL_103
   :status: proposed
   :priority: should
   :area: RUL
   :subarea: High-speed and electrical constraints
   :kicad: partial
   :altium: yes
   :orcad: unknown
   :allegro: yes
   :ticad: unassessed

   The editor shall support back-drill rules (max via stub length, must-not-cut layers, back-drill clearance) and DRC shall check that connections are not made on back-drilled layers.

   Altium Max Via Stub Length (Back Drilling). Cadence Backdrill Setup and Analysis. KiCad 10 post-machining / backdrill padstacks with DRCE_TRACK_ON_POST_MACHINED_LAYER.

   Sources:

   - KI/pcbnew/drc/drc_item.h
   - AD-RULES

.. req:: Impedance constraint
   :id: REQ_RUL_104
   :status: proposed
   :priority: must
   :area: RUL
   :subarea: High-speed and electrical constraints
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   The editor shall accept target single-ended and differential impedance per net or class and derive the width and gap per layer from the stackup; DRC shall flag routing that deviates.

   Altium Impedance profiles in Layer Stack Manager drive Width and DP rules. Cadence impedance in Cross-Section Editor (24.1) plus an Impedance constraint checked by the Aurora workflow. KiCad 10 tuning profiles compute track width and DP gap from target impedance (DRCE_TUNING_PROFILE_IMPLICIT_RULES).

   Sources:

   - KI/pcbnew/dialogs/panel_setup_tuning_profile_info.cpp
   - AD-CM
   - CDN-OX

.. req:: Parallelism / crosstalk limits
   :id: REQ_RUL_105
   :status: proposed
   :priority: should
   :area: RUL
   :subarea: High-speed and electrical constraints
   :kicad: no
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   The editor should limit parallel run length of tracks of different nets at given gaps (and optionally estimated crosstalk), and DRC shall report violations.

   Altium Parallel Segment rule. Cadence Max Parallel, plus Max Xtalk / Peak Xtalk with the high-speed option.

   Sources:

   - AD-RULES

.. req:: Max exposed length
   :id: REQ_RUL_106
   :status: proposed
   :priority: could
   :area: RUL
   :subarea: High-speed and electrical constraints
   :kicad: no
   :altium: no
   :orcad: unknown
   :allegro: yes
   :ticad: unassessed

   The editor could limit the length of a net routed on outer layers for EMI.

   Cadence Max Exposed Length in Wiring.

   Sources:

   - https://community.cadence.com/cadence_technology_forums/pcb-design/f/allegro-x-pcb-editor/58367

.. req:: Return path check
   :id: REQ_RUL_107
   :status: proposed
   :priority: should
   :area: RUL
   :subarea: High-speed and electrical constraints
   :kicad: no
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   DRC should flag signals routed over reference-plane gaps, splits or voids, or changing reference without nearby stitching vias.

   Altium Return Path rule. Cadence Aurora Return Path workflow (quality factor) and plane-gap flagging in the impedance workflow. Not in KiCad.

   Sources:

   - AD-RULES
   - CDN-AURORA

.. req:: Stitching via and shielding rules
   :id: REQ_RUL_108
   :status: proposed
   :priority: could
   :area: RUL
   :subarea: High-speed and electrical constraints
   :kicad: no
   :altium: unknown
   :orcad: unknown
   :allegro: unknown
   :ticad: unassessed

   The editor could check maximum stitching-via spacing along shielded nets and plane edges.

   Commonly done with add-ons or EMI checkers. No native checker confirmed in the surveyed tools; Altium and Cadence provide via stitching/shielding tools but no confirmed DRC.

   Sources:

   - none confirmed

.. req:: Signal integrity rule values
   :id: REQ_RUL_109
   :status: proposed
   :priority: could
   :area: RUL
   :subarea: High-speed and electrical constraints
   :kicad: no
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   The editor could store signal integrity limits (overshoot, undershoot, slope, flight time) as rules checked by simulation.

   Altium Signal Integrity rules (Flight Time, Overshoot, Undershoot, Slope, Supply Nets, Stimulus). Cadence SI constraints in the ECSet.

   Sources:

   - AD-RULES

.. req:: Routing priority and corner rules
   :id: REQ_RUL_110
   :status: proposed
   :priority: could
   :area: RUL
   :subarea: High-speed and electrical constraints
   :kicad: no
   :altium: yes
   :orcad: unknown
   :allegro: partial
   :ticad: unassessed

   The editor could store routing-style rules (routing priority, corner style) used by the router and autorouter.

   Altium Routing Priority and Routing Corners rules.

   Sources:

   - AD-RULES

.. req:: Wire bond rules
   :id: REQ_RUL_111
   :status: proposed
   :priority: could
   :area: RUL
   :subarea: High-speed and electrical constraints
   :kicad: no
   :altium: yes
   :orcad: no
   :allegro: partial
   :ticad: unassessed

   The editor could check wire bond constraints for chip-on-board designs.

   Altium Wire Bonding rule. Cadence APD (package tools) bondfinger spacing.

   Sources:

   - AD-RULES

Testability
-----------

.. req:: Test point rules
   :id: REQ_RUL_112
   :status: proposed
   :priority: should
   :area: RUL
   :subarea: Testability
   :kicad: no
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   The editor shall define test point requirements (allowed sides, probe size, test-point-to-test-point spacing, under-component restrictions, grid) and DRC shall check them.

   Altium Testpoint Style and Testpoint Usage rules. Cadence Testprep parameters and test pin spacing. KiCad only has a "test point" pad fabrication property, with no rules.

   Sources:

   - AD-RULES

.. req:: Test coverage report
   :id: REQ_RUL_113
   :status: proposed
   :priority: should
   :area: RUL
   :subarea: Testability
   :kicad: no
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   The editor shall report which nets have a valid test point, and the overall testability coverage.

   Altium Testpoint Usage (required / multiple allowed) with the Testpoint Manager report. Cadence Testprep reports. Not in KiCad.

   Sources:

   - AD-RULES

DRC execution and violation management
--------------------------------------

.. req:: Online (live) DRC
   :id: REQ_RUL_114
   :status: proposed
   :priority: must
   :area: RUL
   :subarea: DRC execution and violation management
   :kicad: partial
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   The editor shall check edits as they are made and show violations immediately, without a manual DRC run.

   Altium Online DRC (per-rule online enable). Cadence live DRC in Allegro/Presto, with DesignTrue DFM checked in-design. KiCad enforces clearances while routing and checks courtyards live during moves, but has no general live DRC.

   Sources:

   - KI/pcbnew/drc/drc_interactive_courtyard_clearance.cpp
   - AD-DRC
   - CDN-OX

.. req:: Batch DRC
   :id: REQ_RUL_115
   :status: proposed
   :priority: must
   :area: RUL
   :subarea: DRC execution and violation management
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   The editor shall run a full-board batch DRC on demand, with progress reporting and cancellation.

   KiCad Inspect > Design Rules Checker. Altium Tools » Design Rule Check. Cadence Tools » Update DRC and DBDoctor.

   Sources:

   - KI/pcbnew/dialogs/dialog_drc.cpp
   - AD-DRC

.. req:: Incremental DRC
   :id: REQ_RUL_116
   :status: proposed
   :priority: must
   :area: RUL
   :subarea: DRC execution and violation management
   :kicad: no
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   The editor shall re-check only the objects affected by an edit, so that live checking remains interactive on large boards.

   Altium online DRC and Cadence live DRC are incremental. KiCad DRC is a full run (with caches).

   Sources:

   - AD-DRC
   - KI/pcbnew/drc/drc_cache_generator.cpp

.. req:: DRC performance and parallelism
   :id: REQ_RUL_117
   :status: proposed
   :priority: must
   :area: RUL
   :subarea: DRC execution and violation management
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   Batch DRC shall use multiple threads and spatial indexing so that a full check of a large board (100k+ items) completes in seconds.

   KiCad uses multithreaded providers with DRC_RTREE. Allegro 25.1.5 lists DRC performance improvements.

   Sources:

   - KI/pcbnew/drc/drc_rtree.h
   - CDN-WN

.. req:: Report all errors per item option
   :id: REQ_RUL_118
   :status: proposed
   :priority: could
   :area: RUL
   :subarea: DRC execution and violation management
   :kicad: yes
   :altium: yes
   :orcad: unknown
   :allegro: unknown
   :ticad: unassessed

   DRC shall offer to report either only the first or all violations for each track or object.

   KiCad "Report All Errors for Each Track" and CLI '--all-track-errors'. Altium has a maximum violation count / stop option in the Design Rule Checker.

   Sources:

   - KI/pcbnew/dialogs/dialog_drc.cpp

.. req:: On-canvas violation markers
   :id: REQ_RUL_119
   :status: proposed
   :priority: must
   :area: RUL
   :subarea: DRC execution and violation management
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   The editor shall display violations on the canvas as markers and overlays showing the offending objects and the measured location, distinguishable by severity.

   KiCad PCB_MARKER (error/warning/exclusion colours). Altium Violation Detail marker and Violation Overlay (Preferences > DRC Violations Display). Cadence DRC bow-tie markers with codes.

   Sources:

   - KI/pcbnew/pcb_marker.cpp
   - AD-DRC

.. req:: Violation browser
   :id: REQ_RUL_120
   :status: proposed
   :priority: must
   :area: RUL
   :subarea: DRC execution and violation management
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   The editor shall provide a violation browser listing all violations grouped by type and rule, with filtering by severity, and with selection that zooms to and highlights the objects involved.

   KiCad DRC dialog (Violations / Unconnected Items / Schematic Parity / Ignored Tests tabs). Altium PCB Rules and Violations panel and Messages panel. Cadence DRC Browser.

   Sources:

   - KI/pcbnew/dialogs/dialog_drc.cpp
   - AD-DRC
   - CDN-OX

.. req:: Violation detail
   :id: REQ_RUL_121
   :status: proposed
   :priority: must
   :area: RUL
   :subarea: DRC execution and violation management
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   Each violation shall state the rule name, the constraint value, the actual measured value, the objects involved and the layer.

   KiCad messages such as "(clearance 0.2 mm; actual 0.15 mm)" with "Rule: %s". Altium Violation Details dialog. Cadence DRC report with required and actual values.

   Sources:

   - KI/pcbnew/drc/drc_item.cpp
   - https://community.cadence.com/cadence_technology_forums/pcb-design/f/allegro-x-pcb-editor/58471

.. req:: Marker navigation
   :id: REQ_RUL_122
   :status: proposed
   :priority: must
   :area: RUL
   :subarea: DRC execution and violation management
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   The editor shall provide next/previous violation navigation from the canvas and the browser.

   KiCad DRC dialog prev/next. Altium Board Insight (Shift+V) and right-click Violations submenu. Cadence DRC Browser navigation.

   Sources:

   - AD-DRC

.. req:: Waivers with comments
   :id: REQ_RUL_123
   :status: proposed
   :priority: must
   :area: RUL
   :subarea: DRC execution and violation management
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   The editor shall let individual violations, or all violations of a rule, be waived with a mandatory or optional comment, an author and a timestamp, and shall store waivers in the design.

   KiCad "Exclude with comment...", "Exclude all violations of rule '%s'". Altium Waive Selected Violations with the Waived Violation Info dialog (reason, created by/at). Cadence Waive DRC with comment.

   Sources:

   - KI/pcbnew/dialogs/dialog_drc.cpp
   - AD-WAIVE

.. req:: Waiver robustness and review
   :id: REQ_RUL_124
   :status: proposed
   :priority: must
   :area: RUL
   :subarea: DRC execution and violation management
   :kicad: partial
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   Waivers shall survive unrelated edits and reloads, be listed separately for review, be reversible, and be invalidated when the waived geometry changes materially.

   Altium Waived Violations region with Unwaive. KiCad exclusions are stored in the project and re-matched by item and position. Cadence waived DRC report.

   Sources:

   - AD-WAIVE
   - KI/pcbnew/drc/drc_engine.cpp

.. req:: Severity changes from the browser
   :id: REQ_RUL_125
   :status: proposed
   :priority: should
   :area: RUL
   :subarea: DRC execution and violation management
   :kicad: yes
   :altium: partial
   :orcad: unknown
   :allegro: unknown
   :ticad: unassessed

   The violation browser shall let the user change the severity of a violation type, or ignore it, directly from a violation's context menu.

   KiCad "Change severity to Error/Warning for all '%s' violations", "Ignore".

   Sources:

   - KI/pcbnew/dialogs/dialog_drc.cpp

.. req:: Jump from violation to rule
   :id: REQ_RUL_126
   :status: proposed
   :priority: should
   :area: RUL
   :subarea: DRC execution and violation management
   :kicad: partial
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   The editor shall open the rule or constraint that produced a violation directly from the violation.

   Altium PCB Rules and Violations panel (rule ↔ violations). Cadence DRC → Constraint Manager cross-probe. KiCad shows the rule name and supports Inspect Clearance from the marker.

   Sources:

   - AD-DRC

.. req:: DRC reports
   :id: REQ_RUL_127
   :status: proposed
   :priority: must
   :area: RUL
   :subarea: DRC execution and violation management
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   The editor shall write DRC reports in human-readable (text or HTML) and machine-readable (JSON) formats, including violations, waivers, unconnected items, parity items and the rule set summary.

   KiCad text report and JSON ('--format json'). Altium Design Rule Verification Report (HTML), including waived violations. Cadence DRC and Waived DRC reports (text/HTML via Quick Reports).

   Sources:

   - KI/pcbnew/drc/drc_report.cpp
   - KI/kicad/cli/command_pcb_drc.cpp
   - AD-DRC

.. req:: Command-line / CI DRC
   :id: REQ_RUL_128
   :status: proposed
   :priority: must
   :area: RUL
   :subarea: DRC execution and violation management
   :kicad: yes
   :altium: partial
   :orcad: partial
   :allegro: yes
   :ticad: unassessed

   The editor shall provide a headless command that runs DRC with selectable severities, optional zone refill and parity checks, writes a report, and returns a non-zero exit code when violations remain.

   'kicad-cli pcb drc' with '--format', '--severity-\*', '--refill-zones', '--schematic-parity', '--exit-code-violations' and '--save-board'. Altium has OutJob Validation Outputs and Design Release. Cadence runs batch DRC via 'dbdoctor' and SKILL ('axlDBCheck' in 26.1).

   Sources:

   - KI/kicad/cli/command_pcb_drc.cpp
   - AD-DRC
   - CDN-WN

.. req:: Release gating
   :id: REQ_RUL_129
   :status: proposed
   :priority: should
   :area: RUL
   :subarea: DRC execution and violation management
   :kicad: partial
   :altium: yes
   :orcad: unknown
   :allegro: partial
   :ticad: unassessed

   The editor should block or warn on manufacturing output and release when error-level violations or out-of-date fills remain.

   Altium Design Release runs validation outputs (DRC) and can fail the release. KiCad jobsets can include DRC jobs with failure on violations.

   Sources:

   - AD-DRC
   - KI/pcbnew/dialogs/dialog_drc_job_config.cpp

.. req:: Clear markers
   :id: REQ_RUL_130
   :status: proposed
   :priority: must
   :area: RUL
   :subarea: DRC execution and violation management
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   The editor shall clear stale markers on re-run and allow deleting all markers, with a choice to keep or remove waivers.

   KiCad "Delete All Markers" ("Delete exclusions too?"). Altium Tools » Reset Error Markers.

   Sources:

   - KI/pcbnew/dialogs/dialog_drc.cpp

.. req:: Interactive enforcement while editing
   :id: REQ_RUL_131
   :status: proposed
   :priority: must
   :area: RUL
   :subarea: DRC execution and violation management
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   Interactive routing, moving and placement shall either prevent or highlight edits that would violate rules, according to a user-selected mode (block, highlight, ignore).

   KiCad router modes (highlight collisions / shove / walkaround) and courtyard checks during moves. Altium interactive routing conflict resolution (ignore, push, walkaround, stop at first). Cadence real-time DRC during etch edit.

   Sources:

   - KI/pcbnew/router
   - KI/pcbnew/drc/drc_interactive_courtyard_clearance.cpp

Inspection and reporting
------------------------

.. req:: Clearance resolution inspector
   :id: REQ_RUL_132
   :status: proposed
   :priority: must
   :area: RUL
   :subarea: Inspection and reporting
   :kicad: yes
   :altium: yes
   :orcad: unknown
   :allegro: partial
   :ticad: unassessed

   The editor shall, for any two selected objects, report the clearance that applies on each layer, which rule or override produced it, and the rules that were considered and rejected.

   KiCad Inspect > Clearance Resolution (InspectClearance), which shows a per-layer resolution trace. Altium Applicable Binary Rules dialog.

   Sources:

   - KI/pcbnew/tools/board_inspection_tool.cpp
   - AD-CM

.. req:: Constraint resolution inspector
   :id: REQ_RUL_133
   :status: proposed
   :priority: must
   :area: RUL
   :subarea: Inspection and reporting
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   The editor shall, for a selected object, list every applicable constraint (width, via, hole, mask, zone connection, diff pair, length, etc.) with the resolved value and the source rule.

   KiCad Inspect > Constraints Resolution (InspectConstraints). Altium Applicable Unary Rules. Cadence Show Element and Constraint Manager actual/required columns.

   Sources:

   - KI/pcbnew/tools/board_inspection_tool.cpp

.. req:: Actual versus required values in the constraint view
   :id: REQ_RUL_134
   :status: proposed
   :priority: must
   :area: RUL
   :subarea: Inspection and reporting
   :kicad: partial
   :altium: partial
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   The constraint manager shall show, for each net and constraint, the actual measured value and the margin against the required value, colour-coded pass/fail.

   Cadence Constraint Manager Actual and Margin columns (after Analyze). Altium xSignals panel lengths. KiCad Net Inspector "Group by DRC constraint".

   Sources:

   - https://community.cadence.com/cadence_technology_forums/pcb-design/f/allegro-x-pcb-editor/58471
   - KI/pcbnew/widgets/pcb_net_inspector_panel.cpp

.. req:: Net inspector
   :id: REQ_RUL_135
   :status: proposed
   :priority: must
   :area: RUL
   :subarea: Inspection and reporting
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   The editor shall provide a net inspector listing every net with net class, pad count, via count, track length, via length, die length, total length and corresponding delays, with filtering, grouping, sorting, highlighting and export.

   KiCad Net Inspector (columns Net Name, Netclass, Total Length, Via Count, Via Length, Track Length, Die Length, Pad Count, delay columns; Group by Netclass / DRC Constraint; custom groups; report file). Altium PCB panel Nets mode. Cadence Constraint Manager actuals and Reports.

   Sources:

   - KI/pcbnew/widgets/pcb_net_inspector_panel.cpp

.. req:: Live length readout while routing
   :id: REQ_RUL_136
   :status: proposed
   :priority: must
   :area: RUL
   :subarea: Inspection and reporting
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   During routing and tuning, the editor shall display the current length or delay against the target and tolerance for the net or pair.

   KiCad length tuner status overlay. Altium interactive length gauge. Cadence dynamic timing gauge (Smart Router timing display).

   Sources:

   - KI/pcbnew/generators/pcb_tuning_pattern.cpp

.. req:: Board statistics
   :id: REQ_RUL_137
   :status: proposed
   :priority: must
   :area: RUL
   :subarea: Inspection and reporting
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed
   :links: REQ_OUT_053

   Also covers UI_099 (the same feature as surveyed in another area).

   The editor shall report board statistics: dimensions, area, component counts by type and side, pad and via counts by type, drill table, copper area, minimum track width, clearance and drill used, and stackup thickness, and export them.

   KiCad Board Statistics (also 'kicad-cli pcb export stats'). Altium Reports » Board Information. Cadence Display » Status and Quick Reports.

   Sources:

   - KI/pcbnew/dialogs/dialog_board_statistics.cpp
   - KI/kicad/cli/command_pcb_export_stats.cpp

.. req:: Design status dashboard
   :id: REQ_RUL_138
   :status: proposed
   :priority: should
   :area: RUL
   :subarea: Inspection and reporting
   :kicad: partial
   :altium: partial
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   The editor should show a summary dashboard of unrouted connections, DRC counts by severity, out-of-date shapes and waived items.

   Cadence Status dialog (Display » Status). Altium status bar / PCB Rules and Violations summary. KiCad DRC dialog counts.

   Sources:

   - AD-DRC

.. req:: Measurement tools
   :id: REQ_RUL_139
   :status: proposed
   :priority: must
   :area: RUL
   :subarea: Inspection and reporting
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   The editor shall provide measurement tools for point-to-point distance, object-to-object minimum distance and track-to-track gap.

   KiCad Measure tool. Altium Measure Distance / Measure Primitives. Cadence Show Measure; X Layout 26.1 adds P2PSS/P2PMS.

   Sources:

   - CDN-WN

.. req:: Custom queries and reports
   :id: REQ_RUL_140
   :status: proposed
   :priority: should
   :area: RUL
   :subarea: Inspection and reporting
   :kicad: partial
   :altium: yes
   :orcad: partial
   :allegro: yes
   :ticad: unassessed

   The editor should allow scripted or query-based custom reports (for example, list all vias on a net with their spans) exported as CSV.

   Altium PCB Filter / List panel with export. Cadence Quick Reports and the SKILL 'axlReportGenerate'. KiCad Python API and Net Inspector CSV.

   Sources:

   - CDN-WN

.. req:: Footprint association report
   :id: REQ_RUL_141
   :status: proposed
   :priority: could
   :area: RUL
   :subarea: Inspection and reporting
   :kicad: yes
   :altium: partial
   :orcad: unknown
   :allegro: unknown
   :ticad: unassessed

   The editor could report how each placed footprint is associated with its library source and netlist symbol.

   KiCad Inspect > Show Footprint Associations.

   Sources:

   - KI/pcbnew/tools/pcb_actions.cpp (ShowFootprintAssociations)

Analysis
--------

.. req:: Stackup impedance field solver
   :id: REQ_RUL_142
   :status: proposed
   :priority: must
   :area: RUL
   :subarea: Analysis
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   The editor shall compute single-ended and differential impedance (microstrip, stripline, coplanar, embedded) from the stackup, and solve for width or gap given a target impedance.

   Altium Layer Stack Manager Impedance tab (Simbeor solver). Cadence Cross-Section Editor with field solver. KiCad 10 tuning profiles and the pcb_calculator TransLine (analytic models).

   Sources:

   - KI/common/transline_calculations/
   - KI/pcbnew/dialogs/panel_setup_tuning_profile_info.cpp

.. req:: Post-layout impedance and coupling screening
   :id: REQ_RUL_143
   :status: proposed
   :priority: should
   :area: RUL
   :subarea: Analysis
   :kicad: no
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   The editor shall analyse routed nets for per-segment impedance discontinuities and coupling, and display the results as a colour overlay and table.

   Cadence Sigrity Aurora Impedance and Coupling workflows (red/yellow/green against the impedance constraint) in Presto and Allegro. Altium SI Analyzer by Keysight (impedance, delay, IL/RL). Not in KiCad.

   Sources:

   - CDN-AURORA
   - https://www.altium.com/documentation/altium-designer/analyzing-pcb/si-analysis/si-analyzer-keysight

.. req:: Signal integrity simulation
   :id: REQ_RUL_144
   :status: proposed
   :priority: could
   :area: RUL
   :subarea: Analysis
   :kicad: no
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   The editor should run pre- and post-layout signal integrity simulation (reflection, crosstalk) using IBIS models and extracted interconnect.

   Cadence Aurora Reflection and Crosstalk workflows, Topology Workbench (26.1) and Sigrity. Altium Signal Integrity analyzer (legacy) and SI Analyzer by Keysight. Not in KiCad.

   Sources:

   - CDN-AURORA
   - CDN-WN

.. req:: Return path analysis
   :id: REQ_RUL_145
   :status: proposed
   :priority: should
   :area: RUL
   :subarea: Analysis
   :kicad: no
   :altium: partial
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   The editor should analyse return-current paths for routed signals and report a quality metric and the locations of reference discontinuities.

   Cadence Aurora Return Path workflow (quality factor, 1.0 ideal). Altium Return Path rule.

   Sources:

   - CDN-AURORA
   - AD-RULES

.. req:: DC power integrity (IR drop)
   :id: REQ_RUL_146
   :status: proposed
   :priority: should
   :area: RUL
   :subarea: Analysis
   :kicad: no
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   The editor should compute DC voltage drop and current density on power nets from source and sink definitions, displayed as layout overlays with pass/fail against limits.

   Altium Power Analyzer by Keysight (formerly PDN Analyzer). Cadence Aurora IR Drop workflow (voltage, IR drop, current density overlays). Not in KiCad.

   Sources:

   - https://www.altium.com/documentation/altium-designer/pdn-analyzer-ad
   - CDN-AURORA

.. req:: Decoupling and AC PDN analysis
   :id: REQ_RUL_147
   :status: proposed
   :priority: could
   :area: RUL
   :subarea: Analysis
   :kicad: no
   :altium: unknown
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   The editor could analyse decoupling placement and power-plane impedance.

   OrCAD X Presto lists Decap Placement analysis. Sigrity PowerSI / OptimizePI for Allegro.

   Sources:

   - https://community.cadence.com/cadence_technology_forums/orcadx/f/orcad-x-presto-pcb/66009

.. req:: Thermal analysis
   :id: REQ_RUL_148
   :status: proposed
   :priority: could
   :area: RUL
   :subarea: Analysis
   :kicad: no
   :altium: no
   :orcad: unknown
   :allegro: partial
   :ticad: unassessed

   The editor could estimate board temperature rise from component power and copper distribution, including current-induced trace heating.

   Cadence Celsius thermal / Aurora (thermal in APD). Not native to KiCad or Altium Designer.

   Sources:

   - CDN-AURORA

.. req:: Current capacity check
   :id: REQ_RUL_149
   :status: proposed
   :priority: should
   :area: RUL
   :subarea: Analysis
   :kicad: partial
   :altium: partial
   :orcad: partial
   :allegro: partial
   :ticad: unassessed

   The editor should check that track width and via count on nets with a declared current satisfy IPC-2152 / IPC-2221 temperature-rise limits.

   Calculators exist in all tools (KiCad Track Width, Via Size), but no surveyed tool performs an automatic per-net current DRC beyond IR-drop current density.

   Sources:

   - KI/pcb_calculator/calculator_panels/panel_track_width.cpp

.. req:: DFM analysis
   :id: REQ_RUL_150
   :status: proposed
   :priority: must
   :area: RUL
   :subarea: Analysis
   :kicad: partial
   :altium: partial
   :orcad: partial
   :allegro: yes
   :ticad: unassessed

   The editor shall provide a manufacturability check suite (copper features, mask, silkscreen, drill, annular ring, outline, acid traps, slivers) driven by fabricator profiles, run in-design or as sign-off.

   Allegro DesignTrue DFM (100+ core, 1000+ extended checks, wizard). Altium manufacturing rules (Acute Angle, Sliver, Silk, Hole). KiCad covers this through the individual DRC providers listed above.

   Sources:

   - CDN-WN
   - AD-RULES

.. req:: Route quality review
   :id: REQ_RUL_151
   :status: proposed
   :priority: could
   :area: RUL
   :subarea: Analysis
   :kicad: no
   :altium: no
   :orcad: unknown
   :allegro: yes
   :ticad: unassessed

   The editor could visually grade routing quality (detours, via usage, segment counts, phase mismatch) and export the findings.

   Allegro Route Vision / Vision Manager, with CSV export and re-import (25.1.5).

   Sources:

   - CDN-WN

Design review and change tracking
---------------------------------

.. req:: Review comments anchored to the board
   :id: REQ_RUL_152
   :status: proposed
   :priority: should
   :area: RUL
   :subarea: Design review and change tracking
   :kicad: no
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   The editor shall support review comments anchored to board locations or objects, with author, timestamp, status (open/resolved) and threaded replies, stored with the design.

   Altium 365 commenting in AD (Comments panel). Allegro and OrCAD X Design Markup with comments stored in the database. Not in KiCad.

   Sources:

   - https://community.cadence.com/cadence_technology_forums/pcb-design/f/allegro-x-pcb-editor/58475

.. req:: Markup layer
   :id: REQ_RUL_153
   :status: proposed
   :priority: could
   :area: RUL
   :subarea: Design review and change tracking
   :kicad: no
   :altium: partial
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   The editor should let reviewers draw markup (arrows, shapes, text) on a non-manufacturing review layer, which can be shown or hidden.

   Cadence Design Markup (Tools menu). Altium 365 comment areas.

   Sources:

   - https://resources.pcb.cadence.com/home/2024-orcad-x-and-allegro-x

.. req:: Board compare (diff)
   :id: REQ_RUL_154
   :status: proposed
   :priority: should
   :area: RUL
   :subarea: Design review and change tracking
   :kicad: partial
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   Also covers UI_141 (the same feature as surveyed in another area).

   The editor shall compare two versions of a board and list and visualise the added, removed and changed objects, nets, components and rules.

   Altium Physical Differences / Show Differences and Altium 365 visual compare. Cadence Design Compare (XML compare, sorted by net). KiCad compares one footprint with its library only.

   Sources:

   - https://community.cadence.com/cadence_technology_forums/pcb-design/f/allegro-x-pcb-editor/51378
   - KI/pcbnew/tools/board_inspection_tool.cpp

.. req:: Constraint diff
   :id: REQ_RUL_155
   :status: proposed
   :priority: could
   :area: RUL
   :subarea: Design review and change tracking
   :kicad: partial
   :altium: partial
   :orcad: partial
   :allegro: partial
   :ticad: unassessed

   The editor should compare the constraint set of two designs or versions and report differences.

   Altium Constraint Manager import flags unmatched objects. Cadence Constraint Manager compare during import of a '.dcf' with a report. KiCad custom rules are text and can be diffed externally.

   Sources:

   - AD-CM

.. req:: ECO tracking
   :id: REQ_RUL_156
   :status: proposed
   :priority: must
   :area: RUL
   :subarea: Design review and change tracking
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   The editor shall record engineering change orders applied from the netlist (added, removed or changed parts and nets) and present them for review before acceptance.

   Altium Engineering Change Order dialog (validate/execute, report). KiCad Update PCB from Schematic change list. Cadence netrev / Import Logic reports.

   Sources:

   - KI/pcbnew/dialogs/dialog_import_netlist.cpp

.. req:: Review sign-off workflow
   :id: REQ_RUL_157
   :status: proposed
   :priority: could
   :area: RUL
   :subarea: Design review and change tracking
   :kicad: no
   :altium: yes
   :orcad: unknown
   :allegro: unknown
   :ticad: unassessed

   The editor could support a review workflow with reviewers, a checklist, issue assignment and approval states tied to a design revision.

   Altium 365 Design Reviews (with comments and tasks). Cadence uses Allegro Pulse / team design in enterprise tiers (details not public). Not in KiCad.

   Sources:

   - none publicly confirmed for Cadence

.. req:: Violation history across revisions
   :id: REQ_RUL_158
   :status: proposed
   :priority: could
   :area: RUL
   :subarea: Design review and change tracking
   :kicad: no
   :altium: no
   :orcad: no
   :allegro: no
   :ticad: unassessed

   The editor could compare DRC results between revisions and show new, fixed and persisting violations.

   Achievable with KiCad JSON reports plus external tools. No surveyed tool has this built in.

   Sources:

   - KI/pcbnew/drc/drc_report.cpp

Calculators
-----------

.. req:: Track width / current calculator
   :id: REQ_RUL_159
   :status: proposed
   :priority: should
   :area: RUL
   :subarea: Calculators
   :kicad: yes
   :altium: no
   :orcad: unknown
   :allegro: unknown
   :ticad: unassessed

   The editor shall provide a calculator for track width versus current and temperature rise (IPC-2221 and IPC-2152), reporting resistance, voltage drop and power loss.

   KiCad pcb_calculator Track Width (IPC-2221). Altium and Cadence rely on external or web calculators; Saturn-style tools are common.

   Sources:

   - KI/pcb_calculator/calculator_panels/panel_track_width.cpp

.. req:: Via current and properties calculator
   :id: REQ_RUL_160
   :status: proposed
   :priority: should
   :area: RUL
   :subarea: Calculators
   :kicad: yes
   :altium: no
   :orcad: unknown
   :allegro: unknown
   :ticad: unassessed

   The editor shall provide a via calculator giving resistance, current capacity, thermal resistance, capacitance and inductance from geometry and plating.

   KiCad Via Size calculator.

   Sources:

   - KI/pcb_calculator/calculator_panels/panel_via_size.cpp

.. req:: Transmission line calculator
   :id: REQ_RUL_161
   :status: proposed
   :priority: must
   :area: RUL
   :subarea: Calculators
   :kicad: yes
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   The editor shall provide a transmission-line calculator for microstrip, stripline, coplanar waveguide (with ground), coupled microstrip and coupled stripline, in both analysis and synthesis directions.

   KiCad TransLine (also coax, twisted pair, rectangular waveguide). Altium Layer Stack Manager impedance. Cadence Cross-Section Editor.

   Sources:

   - KI/pcb_calculator/transline/
   - KI/common/transline_calculations/

.. req:: Electrical spacing calculator
   :id: REQ_RUL_162
   :status: proposed
   :priority: should
   :area: RUL
   :subarea: Calculators
   :kicad: yes
   :altium: no
   :orcad: unknown
   :allegro: unknown
   :ticad: unassessed

   The editor shall provide a clearance calculator from voltage per IPC-2221 (internal, external, coated, uncoated) and IEC 60664 (creepage and clearance by pollution degree, material group and overvoltage category).

   KiCad Electrical Spacing (IPC-2221 and IEC 60664 panels).

   Sources:

   - KI/pcb_calculator/calculator_panels/panel_electrical_spacing_ipc2221.cpp
   - KI/pcb_calculator/iec60664.cpp

.. req:: Fusing current calculator
   :id: REQ_RUL_163
   :status: proposed
   :priority: could
   :area: RUL
   :subarea: Calculators
   :kicad: yes
   :altium: no
   :orcad: unknown
   :allegro: unknown
   :ticad: unassessed

   The editor could provide a fusing-current calculator for tracks (Onderdonk).

   KiCad Fusing Current.

   Sources:

   - KI/pcb_calculator/calculator_panels/panel_fusing_current.cpp

.. req:: Board class reference
   :id: REQ_RUL_164
   :status: proposed
   :priority: could
   :area: RUL
   :subarea: Calculators
   :kicad: yes
   :altium: no
   :orcad: unknown
   :allegro: unknown
   :ticad: unassessed

   The editor could provide a reference of fabrication classes (IPC classes, minimum widths, clearances, annular rings) that can seed rule values.

   KiCad Board Classes panel.

   Sources:

   - KI/pcb_calculator/calculator_panels/panel_board_class.cpp

.. req:: Propagation delay and wavelength calculator
   :id: REQ_RUL_165
   :status: proposed
   :priority: should
   :area: RUL
   :subarea: Calculators
   :kicad: yes
   :altium: partial
   :orcad: partial
   :allegro: partial
   :ticad: unassessed

   The editor should provide a calculator converting between length, delay, frequency and wavelength for a given effective dielectric constant.

   KiCad Wavelength panel. Cadence/Altium provide this through stackup delay settings.

   Sources:

   - KI/pcb_calculator/calculator_panels/panel_wavelength.cpp

.. req:: RF attenuator and miscellaneous calculators
   :id: REQ_RUL_166
   :status: proposed
   :priority: could
   :area: RUL
   :subarea: Calculators
   :kicad: yes
   :altium: no
   :orcad: no
   :allegro: no
   :ticad: unassessed

   The editor could provide auxiliary calculators (RF attenuators, regulator divider, E-series resistor, colour code, cable size, galvanic corrosion).

   KiCad pcb_calculator panels: RF Attenuators, Regulators, E-Series, Color Code, Cable Size, Galvanic Corrosion.

   Sources:

   - KI/pcb_calculator/calculator_panels/

.. req:: Calculator results into rules
   :id: REQ_RUL_167
   :status: proposed
   :priority: should
   :area: RUL
   :subarea: Calculators
   :kicad: partial
   :altium: yes
   :orcad: yes
   :allegro: yes
   :ticad: unassessed

   The editor should let a calculator result (width, gap, clearance) be applied directly to a net class or rule.

   KiCad 10 tuning profiles compute width/gap from impedance into rules. Altium impedance profiles feed Width and DP rules. Cadence Cross-Section impedance feeds CSets. Standalone calculators do not write rules.

   Sources:

   - KI/pcbnew/dialogs/panel_setup_tuning_profiles.cpp
   - AD-CM

