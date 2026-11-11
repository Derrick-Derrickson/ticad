# Rules, verification and analysis

## Constraint system and rule management

### Central design rule store
- ID: REQ_RUL_001
- Statement: ticad shall hold every design rule (physical, spacing, electrical, manufacturing and assembly) in one model that the interactive tools, the router and DRC all read.
- Detail: KiCad's DRC_ENGINE resolves board-setup values, net-class values, local overrides and custom rules for both DRC and the PNS router. Altium's Constraint Manager (or the PCB Rules and Constraints Editor) feeds online DRC, batch DRC and interactive routing. Allegro and OrCAD X Constraint Manager is the single source for live DRC and routing.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/drc/drc_engine.cpp; https://www.altium.com/documentation/altium-designer/constraint-manager; https://resources.pcb.cadence.com/blog/2024-unlocking-new-features-in-orcad-x-presto-a-pcb-layout-recap; https://resources.pcb.cadence.com/blog/2024-orcad-x-constraint-manager-webinar-recap-cadence
- Was: SRV_RUL_001

### Spreadsheet constraint editor
- ID: REQ_RUL_002
- Statement: ticad shall provide a spreadsheet constraint editor with rows for nets, net classes, differential pairs and groups, columns for design rule values, and in-place editing of each value.
- Detail: Altium's Constraint Manager has Clearances, Physical, Electrical and All Rules views. Allegro and OrCAD X Constraint Manager have Physical, Spacing, Same Net Spacing, Electrical, Properties, DRC and Manufacturing worksheets. KiCad offers a net-class table in Board Setup > Net Classes, but has no full spreadsheet constraint manager.
- Found in: KiCad partial; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:common/dialogs/panel_setup_netclasses.cpp; https://www.altium.com/documentation/altium-designer/constraint-manager; https://resources.pcb.cadence.com/blog/2024-unlocking-new-features-in-orcad-x-presto-a-pcb-layout-recap; https://resources.pcb.cadence.com/blog/2024-orcad-x-constraint-manager-webinar-recap-cadence
- Was: SRV_RUL_002

### Typed rule list editor
- ID: REQ_RUL_003
- Statement: ticad shall provide a rule list editor in which each design rule has a name, type, scope, values, enable flag and priority, edited through a form specific to its rule type.
- Detail: Altium has the PCB Rules and Constraints Editor (Design » Rules) and a Rule Wizard. KiCad 10 adds a graphical DRC Rule Editor (`pcbnew/drc/rule_editor/`), with typed panels for routing width, diff pair, via style, permitted layers, allowed orientation, vias under SMD and text height/thickness, and it round-trips to the text rules file.
- Found in: KiCad yes; Altium yes; OrCAD X partial; Allegro X partial
- Priority: must
- Sources: kicad:pcbnew/drc/rule_editor/dialog_drc_rule_editor.cpp; kicad:pcbnew/tools/drc_rule_editor_tool.cpp; https://www.altium.com/documentation/altium-designer/pcb-design-rule-types
- Was: SRV_RUL_003

### Text rule language
- ID: REQ_RUL_004
- Statement: ticad shall read and write design rules as plain text with the same expressive power as the graphical rule editor.
- Detail: KiCad custom rules (`.kicad_dru`) use `(rule name (condition "...") (constraint type (min/opt/max)) (layer ...) (severity ...))`. Altium rules can be exported and imported as `.RUL` files, and their scopes are query-language text. Allegro uses SKILL and Constraint Manager `.dcf` / technology files rather than a rule language.
- Found in: KiCad yes; Altium partial; OrCAD X no; Allegro X partial
- Priority: should
- Sources: kicad:pcbnew/drc/drc_rule_parser.cpp; kicad:pcbnew/dialogs/panel_setup_rules_help_1clauses.md
- Was: SRV_RUL_004

### Rule scope expression language
- ID: REQ_RUL_005
- Statement: ticad shall evaluate a rule scope expression that tests object type, layer, net, net class, component, footprint, reference, rule area membership, differential pair membership, via type and field values, combined with logical operators.
- Detail: KiCad conditions combine operators with functions such as intersectsArea(), inDiffPair(), memberOfFootprint(), isMicroVia(), existsOnLayer() and getField(). Altium uses query expressions (InNetClass, InComponent, WithinRoom, IsVia, OnLayer) with a Query Helper and Query Builder.
- Found in: KiCad yes; Altium yes; OrCAD X no; Allegro X no
- Priority: must
- Sources: kicad:pcbnew/dialogs/panel_setup_rules_help_8expression_functions.md; kicad:pcbnew/drc/drc_rule_condition.cpp; https://www.altium.com/documentation/altium-designer/pcb-design-rule-types
- Was: SRV_RUL_005

### Pairwise rule scoping
- ID: REQ_RUL_006
- Statement: ticad shall let a spacing rule define a separate scope for each of the two objects of a pair.
- Detail: Altium Clearance has First Object and Second Object match queries. KiCad uses A and B qualifiers in conditions. Cadence uses class-to-class spacing tables.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/dialogs/panel_setup_rules_help_3items.md; https://www.altium.com/documentation/altium-designer/constraint-manager
- Was: SRV_RUL_006

### Deterministic rule precedence
- ID: REQ_RUL_007
- Statement: ticad shall resolve overlapping design rules by a deterministic precedence order that the user can view.
- Detail: Altium has numbered priorities per rule type and, in Constraint Manager, automatic precedence (All < class < object). In KiCad, later rules in the file win and local (pad/footprint) overrides win over net classes. In Cadence, the order is object override > CSet assignment > default, with region constraints over global.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/drc/drc_engine.cpp; https://www.altium.com/documentation/altium-designer/constraint-manager
- Was: SRV_RUL_007

### Minimum, preferred and maximum values
- ID: REQ_RUL_008
- Statement: ticad shall let a numeric design rule carry minimum, preferred and maximum values, with the router using the preferred value and DRC checking the limits.
- Detail: KiCad uses `min/opt/max` on track_width, via_diameter, hole_size, diff_pair_gap, length and skew. Altium Width has Min/Preferred/Max. Cadence physical CSets have Min Line Width, Max Line Width and Neck values.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/dialogs/panel_setup_rules_help_2constraints.md; https://www.altium.com/documentation/altium-designer/pcb-design-rule-types
- Was: SRV_RUL_008

### Layer-specific rule values
- ID: REQ_RUL_009
- Statement: ticad shall let a geometric design rule take a different value for each layer, for the outer or inner layer group, or for a layer of the layer stack.
- Detail: KiCad has the `(layer outer|inner|F.Cu ...)` clause. In Altium Constraint Manager, typing "5/6" sets inner and outer values, and per-layer tabs are available. Cadence Spacing and Physical CSets can be expanded by layer.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/drc/drc_rule_parser.cpp; https://www.altium.com/documentation/altium-designer/constraint-manager
- Was: SRV_RUL_009

### Named rule sets
- ID: REQ_RUL_010
- Statement: ticad shall provide named design rule sets that the user can assign to any number of nets or net classes, so that editing a set updates every assignee.
- Detail: Cadence Physical, Spacing and Electrical CSets (ECSets) are referenced from net and class rows. Altium Constraint Manager has Constraint Sets. KiCad net classes play a similar role, but there are no independent sets.
- Found in: KiCad partial; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: https://www.altium.com/documentation/altium-designer/constraint-manager; https://community.cadence.com/cadence_blogs_8/b/pcb/posts/using-constraint-sets-to-manage-design-constraints
- Was: SRV_RUL_010

### Per-object rule overrides
- ID: REQ_RUL_011
- Statement: ticad shall apply clearance, mask expansion, paste margin and thermal settings set on an individual pad, footprint, net or zone in place of the rule value, in routing and in DRC.
- Detail: KiCad has pad and footprint local clearance, mask and paste overrides, reported as Local override in clearance resolution. Allegro 26.1 adds a Net-Level Overrides mode in the Constraints panel. Altium applies object-level rules through query scope.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/drc/drc_item.cpp; https://www.ema-eda.com/products/allegro/whats-new
- Was: SRV_RUL_011

### Docked constraint panel
- ID: REQ_RUL_012
- Statement: ticad shall provide a docked panel that shows and edits the design rules applying to the current selection without leaving the board canvas.
- Detail: OrCAD X Presto and Allegro X 26.1 have a Constraints panel inside the canvas, the latter with Rule Set and Net Override modes. Altium has the PCB Rules and Violations panel and the Properties panel. KiCad has the Properties panel for local overrides only.
- Found in: KiCad partial; Altium partial; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: https://resources.pcb.cadence.com/blog/2024-unlocking-new-features-in-orcad-x-presto-a-pcb-layout-recap; https://resources.pcb.cadence.com/blog/2024-orcad-x-constraint-manager-webinar-recap-cadence; https://www.ema-eda.com/products/allegro/whats-new; https://www.altium.com/documentation/altium-designer/pcb/drc
- Was: SRV_RUL_012

### Per-check enable for online and batch
- ID: REQ_RUL_013
- Statement: ticad shall let the user enable or disable each design rule and each check type separately for online DRC and for batch DRC.
- Detail: The Altium Design Rule Checker dialog has Online and Batch checkboxes per rule type. Cadence has Analysis Modes in Constraint Manager (Analyze » Analysis Modes) with on/off per check, including same-net checks. KiCad uses severity "ignore" per check and per rule.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: https://www.altium.com/documentation/altium-designer/pcb/drc; kicad:pcbnew/dialogs/panel_setup_rules_help_4severity_names.md
- Was: SRV_RUL_013

### Per-rule severity
- ID: REQ_RUL_014
- Statement: ticad shall let the user assign a severity of error, warning or ignore to each violation type and to each custom design rule.
- Detail: KiCad has Board Setup > Violation Severity and the `(severity error|warning|ignore|exclusion)` clause on rules. The Cadence DRC worksheet allows on/off per DRC. Altium's violation reporting is per rule enable, with severity configurable in some flows.
- Found in: KiCad yes; Altium partial; OrCAD X partial; Allegro X partial
- Priority: must
- Sources: kicad:pcbnew/drc/drc_rule_parser.cpp; kicad:pcbnew/dialogs/dialog_drc.cpp
- Was: SRV_RUL_014

### Custom assertion rules
- ID: REQ_RUL_015
- Statement: ticad shall flag every object that matches the expression of a user-defined assertion rule.
- Detail: KiCad has the `(constraint assertion "expr")` constraint, which produces DRCE_ASSERTION_FAILURE. Altium can approximate this with query-scoped rules. Cadence has no direct equivalent outside SKILL.
- Found in: KiCad yes; Altium partial; OrCAD X no; Allegro X partial
- Priority: could
- Sources: kicad:pcbnew/drc/drc_test_provider_misc.cpp
- Was: SRV_RUL_015

### Disallow rules and keepout areas
- ID: REQ_RUL_016
- Statement: ticad shall flag tracks, vias, pads, zones, text, graphics, holes and footprints that lie within the scope of a disallow rule or inside a rule area that forbids them, per layer.
- Detail: KiCad has `(constraint disallow track|via|through_via|blind_via|buried_via|micro_via|pad|zone|text|graphic|hole|footprint)` plus rule-area keepouts. Altium has keepout objects and Room rules. Cadence has route keepouts, via keepouts and package keepouts.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/drc/drc_test_provider_disallow.cpp
- Was: SRV_RUL_016, SRV_RUL_029

### Rule syntax validation
- ID: REQ_RUL_017
- Statement: ticad shall report syntax errors, unknown properties and unit errors in a design rule when the user edits it.
- Detail: KiCad Board Setup > Custom Rules has a "Check rule syntax" button and DRC refuses to run on compile failure ("DRC incomplete: could not compile custom design rules"). Altium validates rule queries in the Query Builder and warns of rules that match no objects.
- Found in: KiCad yes; Altium yes; OrCAD X unknown; Allegro X unknown
- Priority: must
- Sources: kicad:pcbnew/dialogs/panel_setup_rules.cpp; kicad:pcbnew/dialogs/dialog_drc.cpp
- Was: SRV_RUL_017

### Unreachable rule detection
- ID: REQ_RUL_018
- Statement: ticad shall report a design rule whose scope matches no object before DRC runs.
- Detail: KiCad Board Setup > Custom Rules has a "Check rule syntax" button and DRC refuses to run on compile failure ("DRC incomplete: could not compile custom design rules"). Altium validates rule queries in the Query Builder and warns of rules that match no objects.
- Found in: KiCad yes; Altium yes; OrCAD X unknown; Allegro X unknown
- Priority: must
- Sources: kicad:pcbnew/dialogs/panel_setup_rules.cpp; kicad:pcbnew/dialogs/dialog_drc.cpp
- Was: SRV_RUL_017

### Conflicting rule detection
- ID: REQ_RUL_019
- Statement: ticad shall report a design rule that conflicts with another design rule before DRC runs.
- Detail: KiCad Board Setup > Custom Rules has a "Check rule syntax" button and DRC refuses to run on compile failure ("DRC incomplete: could not compile custom design rules"). Altium validates rule queries in the Query Builder and warns of rules that match no objects.
- Found in: KiCad yes; Altium yes; OrCAD X unknown; Allegro X unknown
- Priority: must
- Sources: kicad:pcbnew/dialogs/panel_setup_rules.cpp; kicad:pcbnew/dialogs/dialog_drc.cpp
- Was: SRV_RUL_017

### Rule scope match preview
- ID: REQ_RUL_020
- Statement: ticad shall highlight the objects matched by a rule scope on the board and show their count.
- Detail: Altium's Query Builder / PCB Filter "Apply" selects matching objects, and the Rules panel can test a scope. The KiCad 10 rule editor highlights matched objects. Cadence Constraint Manager rows cross-probe to the canvas.
- Found in: KiCad partial; Altium yes; OrCAD X partial; Allegro X partial
- Priority: should
- Sources: kicad:pcbnew/drc/rule_editor/drc_re_condition_group_panel.cpp; https://www.altium.com/documentation/altium-designer/pcb-design-rule-types
- Was: SRV_RUL_018

### Rule set export and import
- ID: REQ_RUL_021
- Statement: ticad shall write a complete design rule set or a chosen subset to a file and read it into another board.
- Detail: Altium exports and imports `.RUL` rule files, and Constraint Manager exports `.CstrDot`. Cadence exports Constraint Manager `.dcf` files and technology files (File » Import/Export » Technology File). KiCad copies board setup from another board ("Import Settings from Another Board") and supports project templates.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: https://www.altium.com/documentation/altium-designer/constraint-manager; kicad:pcbnew/dialogs/dialog_import_settings.cpp
- Was: SRV_RUL_019

### Rule templates for new boards
- ID: REQ_RUL_022
- Statement: ticad shall start a new board from a saved design rule template.
- Detail: Altium exports and imports `.RUL` rule files, and Constraint Manager exports `.CstrDot`. Cadence exports Constraint Manager `.dcf` files and technology files (File » Import/Export » Technology File). KiCad copies board setup from another board ("Import Settings from Another Board") and supports project templates.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: https://www.altium.com/documentation/altium-designer/constraint-manager; kicad:pcbnew/dialogs/dialog_import_settings.cpp
- Was: SRV_RUL_019

### Fabricator capability profiles
- ID: REQ_RUL_023
- Statement: ticad shall load a named fabricator capability profile (minimum track and space, drill, annular ring, mask web and aspect ratio) and apply its limits as design rules.
- Detail: KiCad has Board Setup > Constraints with global minimum values plus the pcb_calculator "Board Classes" (IPC classes). Allegro DesignTrue DFM uses fabricator rule libraries. Altium relies on rule templates and the Altium 365 manufacturer workflow.
- Found in: KiCad partial; Altium partial; OrCAD X partial; Allegro X yes
- Priority: should
- Sources: kicad:pcbnew/dialogs/panel_setup_constraints.cpp; kicad:pcb_calculator/calculator_panels/panel_board_class.cpp; https://www.ema-eda.com/products/allegro/whats-new
- Was: SRV_RUL_020

### In-context rule documentation
- ID: REQ_RUL_024
- Statement: ticad shall display reference documentation for each design rule type, object property and expression function from within the rule editor.
- Detail: KiCad embeds syntax help (clauses, constraints, items, severities, properties, functions, examples) in the Custom Rules panel. Altium links each rule type to its own documentation page.
- Found in: KiCad yes; Altium yes; OrCAD X unknown; Allegro X unknown
- Priority: should
- Sources: kicad:pcbnew/dialogs/panel_setup_rules_help_*.md
- Was: SRV_RUL_021

### Schematic-originated rule import
- ID: REQ_RUL_025
- Statement: ticad shall import net classes, differential pairs, rule directives and length groups carried in the netlist.
- Detail: Altium has schematic directives and Constraint Manager sync with orange/green mismatch bars. KiCad net classes and component classes come from the schematic. Cadence front-to-back Constraint Manager sync runs between Capture and PCB.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: https://www.altium.com/documentation/altium-designer/constraint-manager; kicad:pcbnew/netlist_reader
- Was: SRV_RUL_022

### Imported rule difference report
- ID: REQ_RUL_026
- Statement: ticad shall report differences between the design rules imported from the netlist and the design rules held on the board.
- Detail: Altium has schematic directives and Constraint Manager sync with orange/green mismatch bars. KiCad net classes and component classes come from the schematic. Cadence front-to-back Constraint Manager sync runs between Capture and PCB.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: https://www.altium.com/documentation/altium-designer/constraint-manager; kicad:pcbnew/netlist_reader
- Was: SRV_RUL_022

## Net classes, groups and regions

### Net class parameters
- ID: REQ_RUL_027
- Statement: ticad shall give each net class a default clearance, track width, via size and drill, microvia size, differential pair width, differential pair gap and via gap.
- Detail: KiCad net classes (with multiple-class membership and pattern assignment in KiCad 9+) are in Board Setup > Net Classes. Altium has net classes in Object Class Explorer / Constraint Manager. Cadence has Net Classes and Physical/Spacing CSets.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:common/project/net_settings.cpp; https://www.altium.com/documentation/altium-designer/constraint-manager
- Was: SRV_RUL_023

### Multiple net class membership
- ID: REQ_RUL_028
- Statement: ticad shall let a net belong to more than one net class.
- Detail: KiCad net classes (with multiple-class membership and pattern assignment in KiCad 9+) are in Board Setup > Net Classes. Altium has net classes in Object Class Explorer / Constraint Manager. Cadence has Net Classes and Physical/Spacing CSets.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:common/project/net_settings.cpp; https://www.altium.com/documentation/altium-designer/constraint-manager
- Was: SRV_RUL_023

### Pattern-based net class assignment
- ID: REQ_RUL_029
- Statement: ticad shall assign nets to a net class by a user-defined name pattern, either wildcard or regular expression.
- Detail: KiCad has netclass assignment patterns and the "Assign Netclass" action. Altium has query-scoped classes and Create Classes from Bus/Diff Pairs. Cadence supports creating classes from net filters.
- Found in: KiCad yes; Altium yes; OrCAD X partial; Allegro X partial
- Priority: should
- Sources: kicad:pcbnew/tools/pcb_actions.cpp
- Was: SRV_RUL_024

### Class-to-class clearance matrix
- ID: REQ_RUL_030
- Statement: ticad shall provide a matrix in which the user sets a clearance for each pair of net classes, optionally per object pair type and per layer.
- Detail: The Altium Constraint Manager Clearances view is a matrix with drill-down to an object-pair table. Cadence Net Class-Class spacing in the Spacing worksheet covers line, pin, via, shape, hole and test pin pairs. KiCad expresses this through custom rules on `A.NetClass` / `B.NetClass`.
- Found in: KiCad partial; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: https://www.altium.com/documentation/altium-designer/constraint-manager; kicad:pcbnew/dialogs/panel_setup_rules_help_5examples.md
- Was: SRV_RUL_025

### Object-pair clearance table
- ID: REQ_RUL_031
- Statement: ticad shall let clearance values differ by object type pair (track, SMD pad, through-hole pad, via, zone, hole, text and board outline) in a default table.
- Detail: Altium Clearance rule "Advanced" has a minimum clearance matrix (Track, SMD Pad, TH Pad, Via, Copper, Text, Hole). Cadence Spacing CSet has line/pin/via/shape/bond finger/hole columns. KiCad does this by custom rules with `A.Type` / `B.Type`.
- Found in: KiCad partial; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: https://www.altium.com/documentation/altium-designer/pcb-design-rule-types; kicad:pcbnew/dialogs/panel_setup_rules_help_3items.md
- Was: SRV_RUL_026

### Component classes
- ID: REQ_RUL_032
- Statement: ticad shall provide component classes that rule scopes can use for placement and assembly rules.
- Detail: KiCad has component classes (`hasComponentClass()`, `assign_component_class`). Altium has component classes in Object Class Explorer. Cadence uses package classes in the DFA matrix.
- Found in: KiCad yes; Altium yes; OrCAD X partial; Allegro X yes
- Priority: should
- Sources: kicad:pcbnew/drc/drc_rule_parser.cpp
- Was: SRV_RUL_027

### Region-specific design rules
- ID: REQ_RUL_033
- Statement: ticad shall apply different spacing, physical and electrical design rules inside a board region, optionally for one layer only.
- Detail: Allegro constraint regions have Region worksheets that override Physical and Spacing CSets. Altium has Rooms with the WithinRoom() query and Room Definition rules. KiCad uses rule areas with `intersectsArea()` / `enclosedByArea()` in custom rules.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/dialogs/dialog_rule_area_properties.cpp; https://www.altium.com/documentation/altium-designer/constraint-manager; https://community.cadence.com/cadence_technology_forums/pcb-design/f/allegro-x-pcb-editor/65696/constraint-region
- Was: SRV_RUL_028

### Differential pair inference
- ID: REQ_RUL_034
- Statement: ticad shall define a differential pair automatically from two nets whose names differ only by a positive and negative suffix.
- Detail: KiCad infers pairs from the `_P/_N` and `+/-` suffixes (`inDiffPair()`). Altium has Create Differential Pairs From Nets and diff pair classes. Cadence has Create » Differential Pair and auto-setup in Constraint Manager.
- Found in: KiCad partial; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/dialogs/panel_setup_rules_help_8expression_functions.md; https://www.altium.com/documentation/altium-designer/constraint-manager
- Was: SRV_RUL_030

### Manual differential pair definition
- ID: REQ_RUL_035
- Statement: ticad shall let the user define a differential pair from any two nets.
- Detail: KiCad infers pairs from the `_P/_N` and `+/-` suffixes (`inDiffPair()`). Altium has Create Differential Pairs From Nets and diff pair classes. Cadence has Create » Differential Pair and auto-setup in Constraint Manager.
- Found in: KiCad partial; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/dialogs/panel_setup_rules_help_8expression_functions.md; https://www.altium.com/documentation/altium-designer/constraint-manager
- Was: SRV_RUL_030

### Differential pair rule scopes
- ID: REQ_RUL_036
- Statement: ticad shall expose differential pairs and differential pair classes as objects that rule scopes can select.
- Detail: KiCad infers pairs from the `_P/_N` and `+/-` suffixes (`inDiffPair()`). Altium has Create Differential Pairs From Nets and diff pair classes. Cadence has Create » Differential Pair and auto-setup in Constraint Manager.
- Found in: KiCad partial; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/dialogs/panel_setup_rules_help_8expression_functions.md; https://www.altium.com/documentation/altium-designer/constraint-manager
- Was: SRV_RUL_030

### Extended nets through series parts
- ID: REQ_RUL_037
- Statement: ticad shall treat nets joined through series resistors or capacitors as one extended net, so that length, delay and topology rules apply from source to destination.
- Detail: Altium has xNets / xSignals with the xSignals panel and From-To Editor. Cadence has XNets created by assigning signal models to discretes. KiCad has `fromTo()` length rules but no extended nets.
- Found in: KiCad partial; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: https://www.altium.com/documentation/altium-designer/constraint-manager; kicad:pcbnew/dialogs/panel_setup_rules_help_8expression_functions.md
- Was: SRV_RUL_031

### Net groups and match groups
- ID: REQ_RUL_038
- Statement: ticad shall let the user define groups of nets or pin pairs and target a group with length, delay and skew rules.
- Detail: Cadence has Match Groups and Net Groups (Relative Propagation Delay). Altium has Matched Lengths rule scoped to net classes or xSignal classes. KiCad uses net classes / `skew` rules with conditions, plus Net Inspector custom groups.
- Found in: KiCad partial; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: https://www.altium.com/documentation/altium-designer/pcb-design-rule-types; kicad:pcbnew/widgets/pcb_net_inspector_panel.cpp
- Was: SRV_RUL_032

### Pin-pair rule targets
- ID: REQ_RUL_039
- Statement: ticad shall let a design rule target a pin pair within a net instead of the whole net.
- Detail: Cadence pin pairs are used throughout the Electrical worksheet. Altium has the From-To Editor and xSignals. KiCad has the `fromTo()` condition function.
- Found in: KiCad partial; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: kicad:pcbnew/dialogs/panel_setup_rules_help_8expression_functions.md; https://www.altium.com/documentation/altium-designer/constraint-manager
- Was: SRV_RUL_033

## Clearance and spacing checks

### Copper clearance between object pairs
- ID: REQ_RUL_040
- Statement: ticad shall flag two copper objects of different nets (track, via, pad, zone fill, plane anti-pad, copper text and copper graphics) that are closer than the resolved clearance on a copper layer.
- Detail: KiCad uses `drc_test_provider_copper_clearance` (DRCE_CLEARANCE). Altium has the Clearance rule. Cadence uses Spacing CSets (line/pin/via/shape to each other).
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/drc/drc_test_provider_copper_clearance.cpp; https://www.altium.com/documentation/altium-designer/pcb-design-rule-types; kicad:pcbnew/drc/drc_item.h
- Was: SRV_RUL_034, SRV_RUL_041

### Crossing tracks
- ID: REQ_RUL_041
- Statement: ticad shall flag tracks of different nets that cross on one layer as a violation separate from clearance violations.
- Detail: KiCad reports DRCE_TRACKS_CROSSING. Altium reports crossings as Short-Circuit violations.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/drc/drc_item.h
- Was: SRV_RUL_035

### Same-net spacing
- ID: REQ_RUL_042
- Statement: ticad shall check spacing between objects of the same net against a separate same-net rule set when the user enables the check.
- Detail: The Cadence Same Net Spacing worksheet must be enabled in Analysis Modes. Altium has the Clearance rule "Ignore same-net" option and the Same Net Clearance constraint. KiCad covers this partly through hole_to_hole and physical_clearance with `A.Net == B.Net` conditions.
- Found in: KiCad partial; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: https://www.altium.com/documentation/altium-designer/constraint-manager; https://community.cadence.com/cadence_technology_forums/pcb-design/f/allegro-x-pcb-editor/48384
- Was: SRV_RUL_036

### Net-agnostic physical clearance
- ID: REQ_RUL_043
- Statement: ticad shall check physical clearance between any two objects on any layer, including non-copper layers, regardless of net.
- Detail: KiCad has `physical_clearance` and `physical_hole_clearance` (with the older `mechanical_clearance` keyword). Altium has Component Clearance and Z-Axis Clearance. Cadence uses DFA and package-to-package rules.
- Found in: KiCad yes; Altium partial; OrCAD X partial; Allegro X partial
- Priority: should
- Sources: kicad:pcbnew/drc/drc_test_provider_physical_clearance.cpp
- Was: SRV_RUL_037

### Hole-to-copper clearance
- ID: REQ_RUL_044
- Statement: ticad shall flag a plated or non-plated drilled hole, including a slot, that is closer than the resolved clearance to copper of another net on any layer.
- Detail: KiCad has `hole_clearance` (DRCE_HOLE_CLEARANCE). Altium covers this in the Clearance object table (Hole column). The Cadence Spacing worksheet has Hole to line/pin/via/shape.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/drc/drc_test_provider_copper_clearance.cpp; https://www.altium.com/documentation/altium-designer/pcb-design-rule-types
- Was: SRV_RUL_038

### Hole-to-hole spacing
- ID: REQ_RUL_045
- Statement: ticad shall flag drilled holes whose spacing is below the minimum hole-to-hole spacing.
- Detail: KiCad reports DRCE_DRILLED_HOLES_TOO_CLOSE and DRCE_DRILLED_HOLES_COLOCATED. Altium has the Hole To Hole Clearance rule (with an allow-stacked-microvias option). Cadence has Hole-to-hole in Spacing and DFM.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/drc/drc_test_provider_hole_to_hole.cpp; https://www.altium.com/documentation/altium-designer/pcb-design-rule-types
- Was: SRV_RUL_039

### Co-located holes
- ID: REQ_RUL_046
- Statement: ticad shall flag drilled holes that share the same position.
- Detail: KiCad reports DRCE_DRILLED_HOLES_TOO_CLOSE and DRCE_DRILLED_HOLES_COLOCATED. Altium has the Hole To Hole Clearance rule (with an allow-stacked-microvias option). Cadence has Hole-to-hole in Spacing and DFM.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/drc/drc_test_provider_hole_to_hole.cpp; https://www.altium.com/documentation/altium-designer/pcb-design-rule-types
- Was: SRV_RUL_039

### Board outline and cutout clearance
- ID: REQ_RUL_047
- Statement: ticad shall flag copper, holes and, when enabled, silkscreen that are closer than the resolved clearance to the board outline, an internal cutout or a slot.
- Detail: KiCad has `edge_clearance` (DRCE_EDGE_CLEARANCE) and DRCE_SILK_EDGE_CLEARANCE. Altium has the Board Outline Clearance rule. Cadence has a route keepin and a DFM Outline check.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/drc/drc_test_provider_edge_clearance.cpp; https://www.altium.com/documentation/altium-designer/pcb-design-rule-types; kicad:pcbnew/drc/drc_item.h
- Was: SRV_RUL_040, SRV_RUL_072

### Overlapping zone outlines
- ID: REQ_RUL_048
- Statement: ticad shall flag overlapping outlines of zones of different nets.
- Detail: KiCad reports DRCE_ZONES_INTERSECT and checks zone fills under copper clearance. Altium has Power Plane Clearance and Polygon rules. Cadence uses shape-to-* spacing and anti-pad checking.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/drc/drc_item.h; https://www.altium.com/documentation/altium-designer/pcb-design-rule-types
- Was: SRV_RUL_041

### Inter-layer clearance
- ID: REQ_RUL_049
- Statement: ticad shall check clearance through the dielectric between copper on adjacent layers where a design rule requires it.
- Detail: Altium has the Z-Axis Clearance rule (open beta, `PCB.Rules.ZAxisClearanceRule`). Not found in KiCad.
- Found in: KiCad no; Altium partial; OrCAD X unknown; Allegro X unknown
- Priority: could
- Sources: https://www.altium.com/documentation/altium-designer/constraint-manager; https://www.altium.com/documentation/altium-designer/pcb-design-rule-types
- Was: SRV_RUL_042

### Creepage distance
- ID: REQ_RUL_050
- Statement: ticad shall check the creepage distance between conductors of specified nets or net classes, taking slots, cutouts and board outline edges into account.
- Detail: KiCad has the `creepage` constraint (DRCE_CREEPAGE, drc_creepage_utils) and an IEC 60664 calculator. Altium has the Creepage Distance rule and per-class creepage in Constraint Manager.
- Found in: KiCad yes; Altium yes; OrCAD X unknown; Allegro X unknown
- Priority: must
- Sources: kicad:pcbnew/drc/drc_test_provider_creepage.cpp; https://www.altium.com/documentation/altium-designer/pcb-design-rule-types
- Was: SRV_RUL_043

### Courtyard overlap
- ID: REQ_RUL_051
- Statement: ticad shall flag component courtyards that overlap or are closer than the courtyard clearance.
- Detail: KiCad reports DRCE_OVERLAPPING_FOOTPRINTS and has a courtyard_clearance constraint. Altium has Component Clearance with 3D body and courtyard modes. Cadence has place-bound overlap and DFA checks.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/drc/drc_test_provider_courtyard_clearance.cpp; https://www.altium.com/documentation/altium-designer/pcb-design-rule-types
- Was: SRV_RUL_045

### Missing courtyard
- ID: REQ_RUL_052
- Statement: ticad shall flag a footprint that has no courtyard.
- Detail: KiCad reports DRCE_MISSING_COURTYARD.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/drc/drc_test_provider_courtyard_clearance.cpp; https://www.altium.com/documentation/altium-designer/pcb-design-rule-types
- Was: SRV_RUL_045

### Malformed courtyard
- ID: REQ_RUL_053
- Statement: ticad shall flag a footprint whose courtyard is malformed.
- Detail: KiCad reports DRCE_MALFORMED_COURTYARD.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/drc/drc_test_provider_courtyard_clearance.cpp; https://www.altium.com/documentation/altium-designer/pcb-design-rule-types
- Was: SRV_RUL_045

### Holes inside courtyards
- ID: REQ_RUL_054
- Statement: ticad shall flag a plated or non-plated hole of one footprint that lies inside the courtyard of another footprint.
- Detail: KiCad reports DRCE_PTH_IN_COURTYARD and DRCE_NPTH_IN_COURTYARD.
- Found in: KiCad yes; Altium unknown; OrCAD X unknown; Allegro X unknown
- Priority: could
- Sources: kicad:pcbnew/drc/drc_item.h
- Was: SRV_RUL_046

### Assembly spacing matrix
- ID: REQ_RUL_055
- Statement: ticad shall check component-to-component spacing that varies by package class, board side and relative orientation (side-to-side, end-to-end and side-to-end), live during placement.
- Detail: Allegro and OrCAD X have a DFA spacing matrix (Constraint Manager DFA worksheet / DFA_DEV_CLASS) checked live during placement, and it can apply in constraint regions. Altium has Component Clearance with vertical/horizontal clearance. KiCad has courtyard clearance only.
- Found in: KiCad partial; Altium partial; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: https://community.cadence.com/cadence_technology_forums/pcb-design/f/allegro-x-pcb-editor/58471; https://www.altium.com/documentation/altium-designer/pcb-design-rule-types; https://community.cadence.com/cadence_technology_forums/pcb-design/f/allegro-x-pcb-editor/59354/symbol-classifications-getting-discarded-in-dfa-pkgtopkg-spacing-symbol-browser---orcad-x/1398556
- Was: SRV_RUL_047, SRV_BRD_122

## Physical and geometry checks

### Track width
- ID: REQ_RUL_056
- Statement: ticad shall flag a track or arc whose width lies outside the resolved minimum and maximum for its layer and scope.
- Detail: KiCad `track_width` (DRCE_TRACK_WIDTH). Altium Width rule. Cadence Physical CSet Min/Max Line Width.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/drc/drc_test_provider_track_width.cpp; https://www.altium.com/documentation/altium-designer/pcb-design-rule-types
- Was: SRV_RUL_048

### Neck-down allowance
- ID: REQ_RUL_057
- Statement: ticad shall let a design rule set a neck-down width and a maximum neck length, so that tracks narrow for no more than the stated distance.
- Detail: Altium has Routing Neck-Down and SMD Neck-Down rules. Cadence has Min Neck Width and Max Neck Length in the Physical CSet. KiCad achieves this only through area-scoped width rules.
- Found in: KiCad partial; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: https://www.altium.com/documentation/altium-designer/pcb-design-rule-types
- Was: SRV_RUL_049

### Minimum copper connection width
- ID: REQ_RUL_058
- Statement: ticad shall flag a net whose copper connection path, including a zone neck, is narrower than the minimum connection width.
- Detail: KiCad `connection_width` (DRCE_CONNECTION_WIDTH).
- Found in: KiCad yes; Altium unknown; OrCAD X unknown; Allegro X unknown
- Priority: should
- Sources: kicad:pcbnew/drc/drc_test_provider_connection_width.cpp
- Was: SRV_RUL_050

### Copper slivers and acid traps
- ID: REQ_RUL_059
- Statement: ticad shall flag copper slivers and acute-angle copper features narrower than the fabrication minimum.
- Detail: KiCad DRCE_COPPER_SLIVER (Board Setup sliver width/angle). Altium Acute Angle rule. Allegro DesignTrue DFM copper feature checks.
- Found in: KiCad yes; Altium partial; OrCAD X unknown; Allegro X yes
- Priority: should
- Sources: kicad:pcbnew/drc/drc_test_provider_sliver_checker.cpp; https://www.altium.com/documentation/altium-designer/pcb-design-rule-types; https://www.ema-eda.com/products/allegro/whats-new
- Was: SRV_RUL_051

### Track angle
- ID: REQ_RUL_060
- Statement: ticad shall flag the angle between connected track segments when it lies outside the minimum and maximum angle.
- Detail: KiCad `track_angle` (DRCE_TRACK_ANGLE). Altium Acute Angle rule. Allegro allows the acute-angle check through DFM.
- Found in: KiCad yes; Altium yes; OrCAD X unknown; Allegro X partial
- Priority: should
- Sources: kicad:pcbnew/drc/drc_test_provider_track_angle.cpp; https://www.altium.com/documentation/altium-designer/pcb-design-rule-types
- Was: SRV_RUL_052

### Track segment length
- ID: REQ_RUL_061
- Statement: ticad shall flag a track segment whose length lies outside the minimum and maximum segment length.
- Detail: KiCad `track_segment_length` (DRCE_TRACK_SEGMENT_LENGTH). Cadence Physical CSet min line segment / min BB via stagger.
- Found in: KiCad yes; Altium no; OrCAD X partial; Allegro X partial
- Priority: could
- Sources: kicad:pcbnew/drc/drc_test_provider_track_segment_length.cpp
- Was: SRV_RUL_053

### Track not centred on via
- ID: REQ_RUL_062
- Statement: ticad shall flag a track end that lies inside a via pad but off its centre.
- Detail: KiCad 10 reports DRCE_TRACK_NOT_CENTERED_ON_VIA.
- Found in: KiCad yes; Altium unknown; OrCAD X unknown; Allegro X unknown
- Priority: could
- Sources: kicad:pcbnew/drc/drc_item.h
- Was: SRV_RUL_054

### Annular ring
- ID: REQ_RUL_063
- Statement: ticad shall flag a via or plated pad whose annular ring on a copper layer is below the minimum or above the optional maximum, using the per-layer padstack.
- Detail: KiCad `annular_width` (DRCE_ANNULAR_WIDTH). Altium Minimum Annular Ring. Cadence DFM Annular Ring.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/drc/drc_test_provider_annular_width.cpp; https://www.altium.com/documentation/altium-designer/pcb-design-rule-types
- Was: SRV_RUL_055

### Drill and slot size limits
- ID: REQ_RUL_064
- Statement: ticad shall flag a drill or slot whose size lies outside the minimum and maximum, set separately for through vias, blind and buried vias, microvias and pad holes.
- Detail: KiCad `hole_size` (DRCE_DRILL_OUT_OF_RANGE, DRCE_MICROVIA_DRILL_OUT_OF_RANGE). Altium Hole Size rule. Cadence drill/padstack checks.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/drc/drc_test_provider_hole_size.cpp; https://www.altium.com/documentation/altium-designer/pcb-design-rule-types
- Was: SRV_RUL_056

### Drill aspect ratio
- ID: REQ_RUL_065
- Statement: ticad shall flag a through hole or microvia whose aspect ratio (span thickness over hole diameter) exceeds the fabricator limit.
- Detail: Allegro DFM and Altium Hole Size (percentage mode) partly cover this. KiCad has no dedicated check; aspect ratio is only shown in the calculator.
- Found in: KiCad no; Altium partial; OrCAD X unknown; Allegro X partial
- Priority: should
- Sources: https://www.altium.com/documentation/altium-designer/pcb-design-rule-types
- Was: SRV_RUL_057

### Via size check
- ID: REQ_RUL_066
- Statement: ticad shall flag a via whose pad diameter or drill differs from the via style allowed for its net or region.
- Detail: KiCad `via_diameter` and net-class via sizes. Altium Routing Via Style. Cadence Physical CSet via list.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/drc/drc_test_provider_via_diameter.cpp; https://www.altium.com/documentation/altium-designer/pcb-design-rule-types
- Was: SRV_RUL_058

### Router via style selection
- ID: REQ_RUL_067
- Statement: ticad shall place vias of the via style allowed for the net or region when the router adds a via.
- Detail: KiCad `via_diameter` and net-class via sizes. Altium Routing Via Style. Cadence Physical CSet via list.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/drc/drc_test_provider_via_diameter.cpp; https://www.altium.com/documentation/altium-designer/pcb-design-rule-types
- Was: SRV_RUL_058

### Allowed via spans per layer pair
- ID: REQ_RUL_068
- Statement: ticad shall flag a via whose type (through, blind, buried, microvia, stacked or staggered) or layer span is not allowed for its layer pair.
- Detail: Altium Layer Pairs rule and Layer Stack Manager via types. Cadence Physical CSet via list with BB via definitions, plus allow stacked / stagger rules. KiCad disallows via types by rule (`disallow blind_via`, `isMicroVia()`), and padstack validity checks (DRCE_PADSTACK, DRCE_PADSTACK_INVALID).
- Found in: KiCad partial; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/drc/drc_item.h; https://www.altium.com/documentation/altium-designer/pcb-design-rule-types
- Was: SRV_RUL_059

### Padstack validity
- ID: REQ_RUL_069
- Statement: ticad shall flag an invalid padstack: a plated hole without copper, a through-hole pad without a hole or a mismatched layer set.
- Detail: KiCad reports DRCE_PADSTACK, DRCE_PADSTACK_INVALID and DRCE_PAD_TH_WITH_NO_HOLE. Allegro has Padstack Editor checks and DBDoctor.
- Found in: KiCad yes; Altium partial; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: kicad:pcbnew/drc/drc_test_provider_footprint_checks.cpp
- Was: SRV_RUL_060

### Allowed routing layers
- ID: REQ_RUL_070
- Statement: ticad shall flag a track on a layer outside the routing layers permitted for its net or net class.
- Detail: Altium Routing Layers rule. Cadence "Allow on layer" in the Physical CSet and layer sets in Electrical. KiCad 10 rule editor "Permitted layers", plus `disallow` with a layer clause.
- Found in: KiCad partial; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/drc/rule_editor/drc_re_permitted_layers_overlay_panel.cpp; https://www.altium.com/documentation/altium-designer/pcb-design-rule-types
- Was: SRV_RUL_061

### Vias under SMD pads
- ID: REQ_RUL_071
- Statement: ticad shall flag a via inside an SMD pad when the rule scope forbids via-in-pad.
- Detail: Altium Vias Under SMD rule. KiCad 10 rule editor "Vias under SMD" template. Cadence uses the Physical CSet "Pad-pad connect" / allow via on SMD pin.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: kicad:pcbnew/drc/rule_editor/drc_re_vias_under_smd_overlay_panel.cpp; https://www.altium.com/documentation/altium-designer/pcb-design-rule-types
- Was: SRV_RUL_062

### SMD pad entry rules
- ID: REQ_RUL_072
- Statement: ticad shall check the entry side, entry angle and distance to the first corner of a track that enters an SMD pad.
- Detail: Altium SMD Entry, SMD To Corner and Fanout Control rules. Cadence pin escape and fanout settings.
- Found in: KiCad no; Altium yes; OrCAD X partial; Allegro X partial
- Priority: could
- Sources: https://www.altium.com/documentation/altium-designer/pcb-design-rule-types
- Was: SRV_RUL_063

### Fanout rules
- ID: REQ_RUL_073
- Statement: ticad shall check the fanout of each SMD pin against the style set by its fanout design rule.
- Detail: Altium SMD Entry, SMD To Corner and Fanout Control rules. Cadence pin escape and fanout settings.
- Found in: KiCad no; Altium yes; OrCAD X partial; Allegro X partial
- Priority: could
- Sources: https://www.altium.com/documentation/altium-designer/pcb-design-rule-types
- Was: SRV_RUL_063

### Items on disabled layers
- ID: REQ_RUL_074
- Statement: ticad shall flag an object placed on a disabled layer.
- Detail: KiCad reports DRCE_DISABLED_LAYER_ITEM, DRCE_TEXT_ON_EDGECUTS and DRCE_INVALID_OUTLINE.
- Found in: KiCad yes; Altium partial; OrCAD X partial; Allegro X partial
- Priority: must
- Sources: kicad:pcbnew/drc/drc_test_provider_misc.cpp
- Was: SRV_RUL_064

### Text on board outline layer
- ID: REQ_RUL_075
- Statement: ticad shall flag text or a dimension placed on the board outline layer.
- Detail: KiCad reports DRCE_DISABLED_LAYER_ITEM, DRCE_TEXT_ON_EDGECUTS and DRCE_INVALID_OUTLINE.
- Found in: KiCad yes; Altium partial; OrCAD X partial; Allegro X partial
- Priority: must
- Sources: kicad:pcbnew/drc/drc_test_provider_misc.cpp
- Was: SRV_RUL_064

### Invalid board outline
- ID: REQ_RUL_076
- Statement: ticad shall flag a board outline that is invalid or unclosed.
- Detail: KiCad reports DRCE_DISABLED_LAYER_ITEM, DRCE_TEXT_ON_EDGECUTS and DRCE_INVALID_OUTLINE.
- Found in: KiCad yes; Altium partial; OrCAD X partial; Allegro X partial
- Priority: must
- Sources: kicad:pcbnew/drc/drc_test_provider_misc.cpp
- Was: SRV_RUL_064

## Mask, paste, silkscreen and assembly checks

### Solder mask expansion
- ID: REQ_RUL_077
- Statement: ticad shall apply a solder mask expansion set per rule scope, pad or via to the mask openings in outputs.
- Detail: KiCad `solder_mask_expansion` with board and pad overrides. Altium Solder Mask Expansion rule (with tenting). Cadence handles this in padstack mask layers.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/dialogs/panel_setup_mask_and_paste.cpp; https://www.altium.com/documentation/altium-designer/pcb-design-rule-types
- Was: SRV_RUL_065

### Via tenting and plugging
- ID: REQ_RUL_078
- Statement: ticad shall let a rule scope set whether vias are tented, plugged or open.
- Detail: KiCad `solder_mask_expansion` with board and pad overrides. Altium Solder Mask Expansion rule (with tenting). Cadence handles this in padstack mask layers.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/dialogs/panel_setup_mask_and_paste.cpp; https://www.altium.com/documentation/altium-designer/pcb-design-rule-types
- Was: SRV_RUL_065

### Solder mask web check
- ID: REQ_RUL_079
- Statement: ticad shall flag solder mask between adjacent openings that is narrower than the minimum mask web.
- Detail: Altium Minimum Solder Mask Sliver. KiCad uses Board Setup mask web plus solder mask bridge checks. Cadence DFM mask checks.
- Found in: KiCad yes; Altium yes; OrCAD X unknown; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/drc/drc_test_provider_solder_mask.cpp; https://www.altium.com/documentation/altium-designer/pcb-design-rule-types
- Was: SRV_RUL_066

### Solder mask bridge check
- ID: REQ_RUL_080
- Statement: ticad shall flag a solder mask opening that exposes copper of two different nets.
- Detail: KiCad DRCE_SOLDERMASK_BRIDGE with the `bridged_mask` constraint and a per-footprint "allow bridged mask" option.
- Found in: KiCad yes; Altium partial; OrCAD X unknown; Allegro X partial
- Priority: should
- Sources: kicad:pcbnew/drc/drc_test_provider_solder_mask.cpp
- Was: SRV_RUL_067

### Mask bridge allowance
- ID: REQ_RUL_081
- Statement: ticad shall let the user allow a mask bridge on a footprint so that DRC does not flag it.
- Detail: KiCad DRCE_SOLDERMASK_BRIDGE with the `bridged_mask` constraint and a per-footprint "allow bridged mask" option.
- Found in: KiCad yes; Altium partial; OrCAD X unknown; Allegro X partial
- Priority: should
- Sources: kicad:pcbnew/drc/drc_test_provider_solder_mask.cpp
- Was: SRV_RUL_067

### Missing solder mask opening
- ID: REQ_RUL_082
- Statement: ticad shall flag an SMD pad that has no solder mask opening.
- Detail: Allegro DesignTrue DFM checks for missing padstack masks. KiCad has footprint checks for paste/mask layers.
- Found in: KiCad partial; Altium partial; OrCAD X unknown; Allegro X yes
- Priority: should
- Sources: https://community.cadence.com/cadence_blogs_8/b/pcb/posts/detect-missing-padstacks-masks-using-allegro-x-designtrue-dfm
- Was: SRV_RUL_068

### Missing paste opening
- ID: REQ_RUL_083
- Statement: ticad shall flag an SMD pad that has no paste opening.
- Detail: Allegro DesignTrue DFM checks for missing padstack masks. KiCad has footprint checks for paste/mask layers.
- Found in: KiCad partial; Altium partial; OrCAD X unknown; Allegro X yes
- Priority: should
- Sources: https://community.cadence.com/cadence_blogs_8/b/pcb/posts/detect-missing-padstacks-masks-using-allegro-x-designtrue-dfm
- Was: SRV_RUL_068

### Unintended through-hole paste
- ID: REQ_RUL_084
- Statement: ticad shall flag a paste opening on a through-hole pad that is not marked to receive paste.
- Detail: Allegro DesignTrue DFM checks for missing padstack masks. KiCad has footprint checks for paste/mask layers.
- Found in: KiCad partial; Altium partial; OrCAD X unknown; Allegro X yes
- Priority: should
- Sources: https://community.cadence.com/cadence_blogs_8/b/pcb/posts/detect-missing-padstacks-masks-using-allegro-x-designtrue-dfm
- Was: SRV_RUL_068

### Paste mask expansion
- ID: REQ_RUL_085
- Statement: ticad shall apply a paste mask expansion, given as an absolute margin and as a ratio, per rule scope, footprint or pad.
- Detail: KiCad `solder_paste_abs_margin` and `solder_paste_rel_margin`. Altium Paste Mask Expansion rule.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/dialogs/panel_setup_rules_help_2constraints.md; https://www.altium.com/documentation/altium-designer/pcb-design-rule-types
- Was: SRV_RUL_069

### Silkscreen over exposed copper
- ID: REQ_RUL_086
- Statement: ticad shall flag silkscreen that overlaps a solder mask opening or exposed copper.
- Detail: KiCad DRCE_SILK_MASK_CLEARANCE ("silk_over_copper"). Altium Silk To Solder Mask Clearance. Allegro DFM silkscreen checks.
- Found in: KiCad yes; Altium yes; OrCAD X unknown; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/drc/drc_test_provider_silk_clearance.cpp; https://www.altium.com/documentation/altium-designer/pcb-design-rule-types
- Was: SRV_RUL_070

### Silk-to-silk clearance
- ID: REQ_RUL_087
- Statement: ticad shall flag silkscreen objects, including reference designators, that are closer than the silkscreen clearance.
- Detail: KiCad `silk_clearance` (DRCE_SILK_CLEARANCE). Altium Silk To Silk Clearance.
- Found in: KiCad yes; Altium yes; OrCAD X unknown; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/drc/drc_test_provider_silk_clearance.cpp; https://www.altium.com/documentation/altium-designer/pcb-design-rule-types
- Was: SRV_RUL_071

### Text height and stroke thickness
- ID: REQ_RUL_088
- Statement: ticad shall flag silkscreen or copper text whose height or stroke thickness lies outside the minimum and maximum.
- Detail: KiCad `text_height` / `text_thickness` (DRCE_TEXT_HEIGHT, DRCE_TEXT_THICKNESS). Altium has silkscreen text checks through the Silk rules and Minimum text height in DFM. Allegro DFM silkscreen.
- Found in: KiCad yes; Altium partial; OrCAD X unknown; Allegro X yes
- Priority: should
- Sources: kicad:pcbnew/drc/drc_test_provider_text_dims.cpp
- Was: SRV_RUL_073

### Text mirroring per side
- ID: REQ_RUL_089
- Statement: ticad shall flag text that is mirrored on a front layer or not mirrored on a back layer.
- Detail: KiCad DRCE_MIRRORED_TEXT_ON_FRONT_LAYER and DRCE_NONMIRRORED_TEXT_ON_BACK_LAYER.
- Found in: KiCad yes; Altium unknown; OrCAD X unknown; Allegro X unknown
- Priority: could
- Sources: kicad:pcbnew/drc/drc_test_provider_text_mirroring.cpp
- Was: SRV_RUL_074

### Component height
- ID: REQ_RUL_090
- Statement: ticad shall flag a component whose height lies outside the minimum and maximum height for its region and board side.
- Detail: Altium Height rule (with rooms). Cadence uses the package height property with place-bound and package keepout height limits. KiCad has no height rule (3D model only).
- Found in: KiCad no; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: https://www.altium.com/documentation/altium-designer/pcb-design-rule-types; https://www.altium.com/documentation/knowledge-base/altium-designer/how-to-create-an-area-on-the-pcb-where-component-footprint-placement-is-restricted-based-upon-footprint-height; https://community.cadence.com/cadence_technology_forums/pcb-design/f/allegro-x-pcb-editor/63473/height-zone-check; https://www.altium.com/documentation/altium-designer/pcb-placement-rule-height; https://community.cadence.com/cadence_technology_forums/f/pcb-design/10684/place_bound_top-vs-dfa_bound_top-vs-package_keepout_top
- Was: SRV_RUL_075, SRV_BRD_090, SRV_LIB_097

### Allowed component orientations
- ID: REQ_RUL_091
- Statement: ticad shall flag a component whose orientation is not allowed by the rule scope.
- Detail: Altium Component Orientations and Permitted Layers rules. KiCad 10 rule editor "Allowed orientation". Cadence handles this through DFA and placement properties.
- Found in: KiCad partial; Altium yes; OrCAD X unknown; Allegro X partial
- Priority: could
- Sources: kicad:pcbnew/drc/rule_editor/drc_re_allowed_orientation_overlay_panel.cpp; https://www.altium.com/documentation/altium-designer/pcb-design-rule-types
- Was: SRV_RUL_076

### Allowed component sides
- ID: REQ_RUL_092
- Statement: ticad shall flag a component placed on a board side that the rule scope does not allow.
- Detail: Altium Component Orientations and Permitted Layers rules. KiCad 10 rule editor "Allowed orientation". Cadence handles this through DFA and placement properties.
- Found in: KiCad partial; Altium yes; OrCAD X unknown; Allegro X partial
- Priority: could
- Sources: kicad:pcbnew/drc/rule_editor/drc_re_allowed_orientation_overlay_panel.cpp; https://www.altium.com/documentation/altium-designer/pcb-design-rule-types
- Was: SRV_RUL_076

### Fiducial presence
- ID: REQ_RUL_093
- Statement: ticad shall check that the board has the number of fiducials required by the assembly rules.
- Detail: Allegro DFM / DFA fiducial checks are offered in DesignTrue extended sign-off. Not found in KiCad.
- Found in: KiCad no; Altium unknown; OrCAD X unknown; Allegro X partial
- Priority: could
- Sources: https://www.ema-eda.com/products/allegro/whats-new
- Was: SRV_RUL_077

### Fiducial and tooling hole clearance
- ID: REQ_RUL_094
- Statement: ticad shall check clearance around fiducials and tooling holes against the assembly rules.
- Detail: Allegro DFM / DFA fiducial checks are offered in DesignTrue extended sign-off. Not found in KiCad.
- Found in: KiCad no; Altium unknown; OrCAD X unknown; Allegro X partial
- Priority: could
- Sources: https://www.ema-eda.com/products/allegro/whats-new
- Was: SRV_RUL_077

### Escape routing feasibility
- ID: REQ_RUL_095
- Statement: ticad shall check whether the pins of a dense package, such as a BGA, can be escape routed.
- Detail: Allegro X 26.1 Venture adds five DesignTrue DFA component-level checks for escape routing and pad dispersal.
- Found in: KiCad no; Altium no; OrCAD X no; Allegro X yes
- Priority: could
- Sources: https://www.ema-eda.com/products/allegro/whats-new
- Was: SRV_RUL_078

### Pad dispersal check
- ID: REQ_RUL_096
- Statement: ticad shall check the dispersal of pads of a dense package against the assembly rules.
- Detail: Allegro X 26.1 Venture adds five DesignTrue DFA component-level checks for escape routing and pad dispersal.
- Found in: KiCad no; Altium no; OrCAD X no; Allegro X yes
- Priority: could
- Sources: https://www.ema-eda.com/products/allegro/whats-new
- Was: SRV_RUL_078

## Copper pours, thermals and connectivity

### Zone connection style rules
- ID: REQ_RUL_097
- Statement: ticad shall fill a zone around each pad with the connection style (solid, thermal relief or none), spoke width, gap and spoke count set by the design rule for that pad.
- Detail: KiCad `zone_connection`, `thermal_relief_gap` and `thermal_spoke_width`. Altium Polygon Connect Style and Power Plane Connect Style. Cadence dynamic shape thermal parameters.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/drc/drc_test_provider_zone_connections.cpp; https://www.altium.com/documentation/altium-designer/pcb-design-rule-types
- Was: SRV_RUL_079

### Starved thermal check
- ID: REQ_RUL_098
- Statement: ticad shall flag a pad whose thermal relief connects with fewer spokes than the minimum spoke count.
- Detail: KiCad DRCE_STARVED_THERMAL with `min_resolved_spokes`. Altium Polygon Connect Style checks. Cadence thermal connect checks.
- Found in: KiCad yes; Altium partial; OrCAD X unknown; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/drc/drc_test_provider_zone_connections.cpp; kicad:include/board_design_settings.h
- Was: SRV_RUL_080, SRV_RTE_094

### Isolated copper islands
- ID: REQ_RUL_099
- Statement: ticad shall flag zone fill islands that have no electrical connection.
- Detail: KiCad DRCE_ISOLATED_COPPER and zone island removal. Altium polygon "Remove dead copper". Cadence island removal and Shape > Delete Islands.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/drc/drc_item.h
- Was: SRV_RUL_081

### Out-of-date fill detection
- ID: REQ_RUL_101
- Statement: ticad shall detect that a zone fill is out of date with respect to the board.
- Detail: KiCad "Refill all zones before performing DRC" and CLI `--refill-zones`. Altium Modified Polygon rule. Allegro dynamic shapes "out of date" status (run Update All before manufacturing output).
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:kicad/cli/command_pcb_drc.cpp; https://www.altium.com/documentation/altium-designer/pcb-design-rule-types; https://www.ema-eda.com/products/allegro/whats-new
- Was: SRV_RUL_082

### Refill before DRC
- ID: REQ_RUL_102
- Statement: ticad shall offer to refill out-of-date zones before running DRC.
- Detail: KiCad "Refill all zones before performing DRC" and CLI `--refill-zones`. Altium Modified Polygon rule. Allegro dynamic shapes "out of date" status (run Update All before manufacturing output).
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:kicad/cli/command_pcb_drc.cpp; https://www.altium.com/documentation/altium-designer/pcb-design-rule-types; https://www.ema-eda.com/products/allegro/whats-new
- Was: SRV_RUL_082

### Unrouted connections
- ID: REQ_RUL_103
- Statement: ticad shall report every unrouted connection with its endpoints and the total count.
- Detail: KiCad DRCE_UNCONNECTED_ITEMS and the ratsnest status. Altium Un-Routed Net rule. Cadence Status dialog (unrouted connections percentage).
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/drc/drc_test_provider_connectivity.cpp; https://www.altium.com/documentation/altium-designer/pcb-design-rule-types
- Was: SRV_RUL_083

### Unrouted count display
- ID: REQ_RUL_104
- Statement: ticad shall display the count of unrouted connections in the user interface and update it after each edit.
- Detail: KiCad DRCE_UNCONNECTED_ITEMS and the ratsnest status. Altium Un-Routed Net rule. Cadence Status dialog (unrouted connections percentage).
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/drc/drc_test_provider_connectivity.cpp; https://www.altium.com/documentation/altium-designer/pcb-design-rule-types
- Was: SRV_RUL_083

### Shorts
- ID: REQ_RUL_105
- Statement: ticad shall report a copper object that electrically connects two different nets, identifying both nets and the shorting object.
- Detail: KiCad DRCE_SHORTING_ITEMS. Altium Short-Circuit rule (with "allow short" for net ties). Cadence reports shorts as spacing DRCs.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/drc/drc_item.h; https://www.altium.com/documentation/altium-designer/pcb-design-rule-types
- Was: SRV_RUL_084

### Net ties
- ID: REQ_RUL_106
- Statement: ticad shall exempt the designated pad and copper of a net-tie component from short-circuit checks.
- Detail: KiCad footprint net-tie pad groups. Altium Short-Circuit rule allow-short scoped to a net-tie component. Cadence net-short property.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/drc/drc_test_provider_footprint_checks.cpp
- Was: SRV_RUL_085

### Dangling tracks
- ID: REQ_RUL_107
- Statement: ticad shall flag a track with an unconnected end, with exceptions that a design rule can set.
- Detail: KiCad DRCE_DANGLING_TRACK, DRCE_DANGLING_VIA and the `via_dangling` constraint. Altium Net Antennae rule. Cadence dangling line/via reports.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/drc/drc_test_provider_connectivity.cpp; https://www.altium.com/documentation/altium-designer/pcb-design-rule-types
- Was: SRV_RUL_086

### Dangling vias
- ID: REQ_RUL_108
- Statement: ticad shall flag a via connected on fewer than two layers, with exceptions that a design rule can set, such as stitching vias.
- Detail: KiCad DRCE_DANGLING_TRACK, DRCE_DANGLING_VIA and the `via_dangling` constraint. Altium Net Antennae rule. Cadence dangling line/via reports.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/drc/drc_test_provider_connectivity.cpp; https://www.altium.com/documentation/altium-designer/pcb-design-rule-types
- Was: SRV_RUL_086

### Unconnected pins
- ID: REQ_RUL_109
- Statement: ticad shall flag a pad that belongs to a net but has no connection.
- Detail: Altium Un-Connected Pin rule. KiCad reports these through unconnected items. Cadence Unconnected Pins report.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: https://www.altium.com/documentation/altium-designer/pcb-design-rule-types
- Was: SRV_RUL_087

### Overlapping pad nets in a footprint
- ID: REQ_RUL_110
- Statement: ticad shall flag a pad that overlaps a pad of a different net within the same footprint.
- Detail: KiCad DRCE_OVERLAPPING_PADS and DRCE_FOOTPRINT.
- Found in: KiCad yes; Altium partial; OrCAD X unknown; Allegro X partial
- Priority: should
- Sources: kicad:pcbnew/drc/drc_test_provider_footprint_checks.cpp
- Was: SRV_RUL_088

### Footprint definition errors
- ID: REQ_RUL_111
- Statement: ticad shall flag a footprint whose definition fails an enabled footprint check.
- Detail: KiCad DRCE_OVERLAPPING_PADS and DRCE_FOOTPRINT.
- Found in: KiCad yes; Altium partial; OrCAD X unknown; Allegro X partial
- Priority: should
- Sources: kicad:pcbnew/drc/drc_test_provider_footprint_checks.cpp
- Was: SRV_RUL_088

### Netlist parity
- ID: REQ_RUL_112
- Statement: ticad shall report differences between the board and the imported netlist: missing, extra and duplicate components, pad net mismatches and attribute mismatches.
- Detail: KiCad schematic parity (DRCE_MISSING_FOOTPRINT, DRCE_EXTRA_FOOTPRINT, DRCE_DUPLICATE_FOOTPRINT, DRCE_NET_CONFLICT, DRCE_SCHEMATIC_PARITY, DRCE_SCHEMATIC_FIELDS_PARITY, DRCE_FOOTPRINT_FILTERS). Altium ECO / Differences. Cadence netlist comparison / Design Compare.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/drc/drc_test_provider_schematic_parity.cpp
- Was: SRV_RUL_089

### Library footprint mismatch
- ID: REQ_RUL_113
- Statement: ticad shall flag a placed footprint that differs from its library source.
- Detail: KiCad DRCE_LIB_FOOTPRINT_MISMATCH and DRCE_LIB_FOOTPRINT_ISSUES, with Inspect > Compare Footprint with Library (DiffFootprint). Altium Component Links / "Update from Libraries" checks. Cadence Refresh Symbols.
- Found in: KiCad yes; Altium yes; OrCAD X partial; Allegro X partial
- Priority: should
- Sources: kicad:pcbnew/drc/drc_test_provider_library_parity.cpp; kicad:pcbnew/tools/board_inspection_tool.cpp
- Was: SRV_RUL_090, SRV_LIB_079

### Missing library footprint
- ID: REQ_RUL_114
- Statement: ticad shall flag a placed footprint whose library source cannot be found.
- Detail: KiCad DRCE_LIB_FOOTPRINT_MISMATCH and DRCE_LIB_FOOTPRINT_ISSUES, with Inspect > Compare Footprint with Library (DiffFootprint). Altium Component Links / "Update from Libraries" checks. Cadence Refresh Symbols.
- Found in: KiCad yes; Altium partial; OrCAD X partial; Allegro X partial
- Priority: should
- Sources: kicad:pcbnew/drc/drc_test_provider_library_parity.cpp; kicad:pcbnew/tools/board_inspection_tool.cpp
- Was: SRV_RUL_090

### Footprint type consistency
- ID: REQ_RUL_116
- Statement: ticad shall flag a footprint whose SMD or through-hole attribute does not match its pads.
- Detail: KiCad DRCE_FOOTPRINT_TYPE_MISMATCH.
- Found in: KiCad yes; Altium unknown; OrCAD X unknown; Allegro X unknown
- Priority: could
- Sources: kicad:pcbnew/drc/drc_test_provider_footprint_checks.cpp
- Was: SRV_RUL_091

### Unresolved text variables
- ID: REQ_RUL_117
- Statement: ticad shall flag text that contains an unresolved variable or field.
- Detail: KiCad DRCE_UNRESOLVED_VARIABLE.
- Found in: KiCad yes; Altium partial; OrCAD X unknown; Allegro X unknown
- Priority: could
- Sources: kicad:pcbnew/drc/drc_test_provider_misc.cpp
- Was: SRV_RUL_092

## High-speed and electrical constraints

### Net length limits
- ID: REQ_RUL_118
- Statement: ticad shall flag a routed length outside the minimum and maximum for its net, pin pair, net class or group, stating the actual value and the margin.
- Detail: KiCad `length` (DRCE_LENGTH_OUT_OF_RANGE). Altium Length rule. Cadence Total Etch Length and Min/Max Propagation Delay.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/drc/drc_test_provider_matched_length.cpp; https://www.altium.com/documentation/altium-designer/pcb-design-rule-types
- Was: SRV_RUL_093

### Length matching and skew
- ID: REQ_RUL_119
- Statement: ticad shall check matched-length and maximum-skew rules for a group of nets or pin pairs relative to the longest member or a named target, within a tolerance.
- Detail: KiCad `skew` (with `within_diff_pairs`; DRCE_SKEW_OUT_OF_RANGE). Altium Matched Lengths. Cadence Relative Propagation Delay match groups with target and tolerance.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/drc/drc_test_provider_matched_length.cpp; https://www.altium.com/documentation/altium-designer/pcb-design-rule-types
- Was: SRV_RUL_094

### Delay-based constraints
- ID: REQ_RUL_120
- Statement: ticad shall express length and matching design rules in propagation delay computed from the propagation velocity of each layer in the layer stack.
- Detail: KiCad 10 tuning profiles (unit delay per layer, via delay overrides, Net Inspector delay columns). Cadence Min/Max and Relative Propagation Delay in ns. Altium xSignals with time-based length.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: kicad:pcbnew/dialogs/panel_setup_tuning_profiles.cpp; kicad:pcbnew/length_delay_calculation/length_delay_calculation.h
- Was: SRV_RUL_095

### Package length contribution
- ID: REQ_RUL_121
- Statement: ticad shall include the pad-to-die length or delay of each pin in length and delay calculations.
- Detail: KiCad pad die length / die delay, and via length in the Net Inspector. Cadence pin delay in Constraint Manager. Altium pin package length.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/widgets/pcb_net_inspector_panel.cpp; https://community.cadence.com/cadence_blogs_8/b/pcb/posts/setup-pin-delays-in-constraint-manager
- Was: SRV_RUL_096

### Via barrel length contribution
- ID: REQ_RUL_122
- Statement: ticad shall include the via barrel length through the layer stack in length and delay calculations.
- Detail: KiCad pad die length / die delay, and via length in the Net Inspector. Cadence pin delay in Constraint Manager. Altium pin package length.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/widgets/pcb_net_inspector_panel.cpp; https://community.cadence.com/cadence_blogs_8/b/pcb/posts/setup-pin-delays-in-constraint-manager
- Was: SRV_RUL_096

### Differential pair width and gap values
- ID: REQ_RUL_123
- Statement: ticad shall let a design rule give differential pair width and gap as minimum, preferred and maximum values per layer.
- Detail: KiCad `diff_pair_gap` (DRCE_DIFF_PAIR_GAP_OUT_OF_RANGE). Altium Differential Pairs Routing. Cadence DP primary gap, neck gap and coupling tolerance.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/drc/drc_test_provider_diff_pair_coupling.cpp; https://www.altium.com/documentation/altium-designer/pcb-design-rule-types
- Was: SRV_RUL_097

### Differential pair gap check
- ID: REQ_RUL_124
- Statement: ticad shall flag a coupled differential pair whose gap lies outside the minimum and maximum gap.
- Detail: KiCad `diff_pair_gap` (DRCE_DIFF_PAIR_GAP_OUT_OF_RANGE). Altium Differential Pairs Routing. Cadence DP primary gap, neck gap and coupling tolerance.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/drc/drc_test_provider_diff_pair_coupling.cpp; https://www.altium.com/documentation/altium-designer/pcb-design-rule-types
- Was: SRV_RUL_097

### Differential pair uncoupled length
- ID: REQ_RUL_125
- Statement: ticad shall flag a differential pair whose uncoupled length exceeds the maximum uncoupled length.
- Detail: KiCad `diff_pair_uncoupled` (DRCE_DIFF_PAIR_UNCOUPLED_LENGTH_TOO_LONG). Altium Max Uncoupled Length. Cadence Uncoupled Length.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/drc/drc_test_provider_diff_pair_coupling.cpp
- Was: SRV_RUL_098

### Static intra-pair skew
- ID: REQ_RUL_126
- Statement: ticad shall flag a differential pair whose end-to-end skew exceeds the tolerance.
- Detail: Cadence Static Phase and Dynamic Phase. Altium Matching Distance in diff pair constraints. KiCad checks static skew within diff pairs only.
- Found in: KiCad partial; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: https://www.altium.com/documentation/altium-designer/constraint-manager
- Was: SRV_RUL_099

### Dynamic intra-pair skew
- ID: REQ_RUL_127
- Statement: ticad shall flag a differential pair whose skew along the route exceeds the tolerance within a set distance.
- Detail: Cadence Static Phase and Dynamic Phase. Altium Matching Distance in diff pair constraints. KiCad checks static skew within diff pairs only.
- Found in: KiCad partial; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: https://www.altium.com/documentation/altium-designer/constraint-manager
- Was: SRV_RUL_099

### Via count limits
- ID: REQ_RUL_128
- Statement: ticad shall flag a net or net class whose via count lies outside the minimum and maximum.
- Detail: KiCad `via_count` (DRCE_VIA_COUNT_OUT_OF_RANGE). Altium Maximum Via Count. Cadence Max Via Count and Match Via Count.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/drc/drc_engine.cpp; https://www.altium.com/documentation/altium-designer/pcb-design-rule-types; kicad:pcbnew/drc/drc_rule.h; https://resources.pcb.cadence.com/blog/getting-started-with-electrical-constraints-in-orcad-x-faq
- Was: SRV_RUL_100, SRV_RTE_089

### Matched via counts
- ID: REQ_RUL_129
- Statement: ticad shall flag a group of nets whose via counts differ when the group rule requires matched via counts.
- Detail: KiCad `via_count` (DRCE_VIA_COUNT_OUT_OF_RANGE). Altium Maximum Via Count. Cadence Max Via Count and Match Via Count.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/drc/drc_engine.cpp; https://www.altium.com/documentation/altium-designer/pcb-design-rule-types
- Was: SRV_RUL_100

### Stub length
- ID: REQ_RUL_130
- Statement: ticad shall flag a stub longer than the maximum stub length on a net with a defined topology such as a daisy chain or T branch.
- Detail: Altium Daisy Chain Stub Length / Max Stub Length. Cadence Stub Length in Wiring. Not in KiCad.
- Found in: KiCad no; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: https://www.altium.com/documentation/altium-designer/pcb-design-rule-types
- Was: SRV_RUL_101

### Routing topology
- ID: REQ_RUL_131
- Statement: ticad shall constrain and check the routing topology of a net as daisy chain, star, fly-by or custom with T-points.
- Detail: Altium Routing Topology rule and custom xSignal topology graph. Cadence wiring schedule and the 26.1 Topology Workbench with T-Point symbols.
- Found in: KiCad no; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: https://www.altium.com/documentation/altium-designer/pcb-design-rule-types; https://www.altium.com/documentation/altium-designer/constraint-manager; https://www.ema-eda.com/products/allegro/whats-new
- Was: SRV_RUL_102

### Back-drill stub check
- ID: REQ_RUL_132
- Statement: ticad shall check each back-drilled via against a design rule that gives its maximum stub length, no-cut layers and back-drill clearance.
- Detail: Altium Max Via Stub Length (Back Drilling). Cadence Backdrill Setup and Analysis. KiCad 10 post-machining / backdrill padstacks with DRCE_TRACK_ON_POST_MACHINED_LAYER.
- Found in: KiCad yes; Altium yes; OrCAD X partial; Allegro X yes
- Priority: should
- Sources: kicad:pcbnew/drc/drc_item.h; https://www.altium.com/documentation/altium-designer/pcb-design-rule-types; https://altium.com/documentation/altium-designer/pcb-high-speed-rule-max-via-stub-length-back-drilling; https://community.cadence.com/cadence_blogs_8/b/pcb/posts/update-blog-url-first-what-s-good-about-allegro-pcb-editor-backdrill-capability-new-capabilities-in-17-2
- Was: SRV_RUL_103, SRV_RTE_080

### Tracks on back-drilled layers
- ID: REQ_RUL_133
- Statement: ticad shall flag a connection made on a layer that a back-drill removes.
- Detail: Altium Max Via Stub Length (Back Drilling). Cadence Backdrill Setup and Analysis. KiCad 10 post-machining / backdrill padstacks with DRCE_TRACK_ON_POST_MACHINED_LAYER.
- Found in: KiCad partial; Altium yes; OrCAD X unknown; Allegro X yes
- Priority: should
- Sources: kicad:pcbnew/drc/drc_item.h; https://www.altium.com/documentation/altium-designer/pcb-design-rule-types
- Was: SRV_RUL_103

### Impedance-driven width and gap
- ID: REQ_RUL_134
- Statement: ticad shall derive the track width and differential pair gap of each layer from a target single-ended or differential impedance set per net or net class and from the layer stack.
- Detail: Altium Impedance profiles in Layer Stack Manager drive Width and DP rules. Cadence impedance in Cross-Section Editor (24.1) plus an Impedance constraint checked by the Aurora workflow. KiCad 10 tuning profiles compute track width and DP gap from target impedance (DRCE_TUNING_PROFILE_IMPLICIT_RULES).
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/dialogs/panel_setup_tuning_profile_info.cpp; https://www.altium.com/documentation/altium-designer/constraint-manager; https://resources.pcb.cadence.com/blog/2024-unlocking-new-features-in-orcad-x-presto-a-pcb-layout-recap; https://resources.pcb.cadence.com/blog/2024-orcad-x-constraint-manager-webinar-recap-cadence; kicad:common/transline_calculations/
- Was: SRV_RUL_104, SRV_RUL_142

### Impedance deviation check
- ID: REQ_RUL_135
- Statement: ticad shall flag routing whose impedance deviates from the target impedance of its net or net class.
- Detail: Altium Impedance profiles in Layer Stack Manager drive Width and DP rules. Cadence impedance in Cross-Section Editor (24.1) plus an Impedance constraint checked by the Aurora workflow. KiCad 10 tuning profiles compute track width and DP gap from target impedance (DRCE_TUNING_PROFILE_IMPLICIT_RULES).
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/dialogs/panel_setup_tuning_profile_info.cpp; https://www.altium.com/documentation/altium-designer/constraint-manager; https://resources.pcb.cadence.com/blog/2024-unlocking-new-features-in-orcad-x-presto-a-pcb-layout-recap; https://resources.pcb.cadence.com/blog/2024-orcad-x-constraint-manager-webinar-recap-cadence
- Was: SRV_RUL_104

### Parallel run length limit
- ID: REQ_RUL_136
- Statement: ticad shall flag tracks of different nets that run in parallel at a given gap for longer than the maximum parallel length.
- Detail: Altium Parallel Segment rule. Cadence Max Parallel, plus Max Xtalk / Peak Xtalk with the high-speed option.
- Found in: KiCad partial; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: https://www.altium.com/documentation/altium-designer/pcb-design-rule-types; https://www.ema-eda.com/wp-content/uploads/2024/04/allegro-pcb-design-solution.pdf
- Was: SRV_RUL_105, SRV_RTE_133

### Crosstalk estimate limit
- ID: REQ_RUL_137
- Statement: ticad shall flag tracks of different nets whose estimated crosstalk exceeds the limit set by a design rule.
- Detail: Altium Parallel Segment rule. Cadence Max Parallel, plus Max Xtalk / Peak Xtalk with the high-speed option.
- Found in: KiCad no; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: https://www.altium.com/documentation/altium-designer/pcb-design-rule-types
- Was: SRV_RUL_105

### Maximum exposed length
- ID: REQ_RUL_138
- Statement: ticad shall limit the length of a net routed on outer layers to the maximum exposed length.
- Detail: Cadence Max Exposed Length in Wiring.
- Found in: KiCad no; Altium no; OrCAD X unknown; Allegro X yes
- Priority: could
- Sources: https://community.cadence.com/cadence_technology_forums/pcb-design/f/allegro-x-pcb-editor/58367
- Was: SRV_RUL_106

### Return path check
- ID: REQ_RUL_139
- Statement: ticad shall flag a signal routed over a reference plane gap, split or void, or one that changes reference layer without a nearby stitching via.
- Detail: Altium Return Path rule. Cadence Aurora Return Path workflow (quality factor) and plane-gap flagging in the impedance workflow. Not in KiCad.
- Found in: KiCad no; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: https://www.altium.com/documentation/altium-designer/pcb-design-rule-types; https://www.cadence.com/en_US/home/tools/pcb-design-and-analysis/si-pi-analysis/sigrity-aurora.html
- Was: SRV_RUL_107

### Stitching via spacing check
- ID: REQ_RUL_140
- Statement: ticad shall check that stitching vias along a shielded net or plane edge are spaced no further apart than the maximum stitching spacing.
- Detail: Commonly done with add-ons or EMI checkers. No native checker confirmed in the surveyed tools; Altium and Cadence provide via stitching/shielding tools but no confirmed DRC.
- Found in: KiCad no; Altium unknown; OrCAD X unknown; Allegro X unknown
- Priority: could
- Sources: unverified
- Was: SRV_RUL_108

### Signal integrity rule values
- ID: REQ_RUL_141
- Statement: ticad shall store signal integrity limits (overshoot, undershoot, slope and flight time) as design rules that simulation checks.
- Detail: Altium Signal Integrity rules (Flight Time, Overshoot, Undershoot, Slope, Supply Nets, Stimulus). Cadence SI constraints in the ECSet.
- Found in: KiCad no; Altium yes; OrCAD X yes; Allegro X yes
- Priority: could
- Sources: https://www.altium.com/documentation/altium-designer/pcb-design-rule-types
- Was: SRV_RUL_109

### Routing priority rule
- ID: REQ_RUL_142
- Statement: ticad shall store a routing priority per net or net class as a design rule used by the router and the autorouter.
- Detail: Altium Routing Priority and Routing Corners rules.
- Found in: KiCad no; Altium yes; OrCAD X unknown; Allegro X partial
- Priority: could
- Sources: https://www.altium.com/documentation/altium-designer/pcb-design-rule-types
- Was: SRV_RUL_110

### Routing corner style rule
- ID: REQ_RUL_143
- Statement: ticad shall store a corner style per net or net class as a design rule used by the router and the autorouter.
- Detail: Altium Routing Priority and Routing Corners rules.
- Found in: KiCad no; Altium yes; OrCAD X unknown; Allegro X partial
- Priority: could
- Sources: https://www.altium.com/documentation/altium-designer/pcb-design-rule-types
- Was: SRV_RUL_110

### Wire bond rules
- ID: REQ_RUL_144
- Statement: ticad shall check wire bond constraints for chip-on-board designs.
- Detail: Altium Wire Bonding rule. Cadence APD (package tools) bondfinger spacing.
- Found in: KiCad no; Altium yes; OrCAD X no; Allegro X partial
- Priority: could
- Sources: https://www.altium.com/documentation/altium-designer/pcb-design-rule-types
- Was: SRV_RUL_111

## Testability

### Test point rules
- ID: REQ_RUL_145
- Statement: ticad shall flag a test point that violates the allowed side, probe size, test-point spacing, under-component restriction or grid set by a design rule.
- Detail: Altium Testpoint Style and Testpoint Usage rules. Cadence Testprep parameters and test pin spacing. KiCad only has a "test point" pad fabrication property, with no rules.
- Found in: KiCad no; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: https://www.altium.com/documentation/altium-designer/pcb-design-rule-types
- Was: SRV_RUL_112

### Test point presence per net
- ID: REQ_RUL_146
- Statement: ticad shall report which nets have a valid test point.
- Detail: Altium Testpoint Usage (required / multiple allowed) with the Testpoint Manager report. Cadence Testprep reports. Not in KiCad.
- Found in: KiCad no; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: https://www.altium.com/documentation/altium-designer/pcb-design-rule-types
- Was: SRV_RUL_113

### Overall testability coverage
- ID: REQ_RUL_147
- Statement: ticad shall report the percentage of nets that have a valid test point.
- Detail: Altium Testpoint Usage (required / multiple allowed) with the Testpoint Manager report. Cadence Testprep reports. Not in KiCad.
- Found in: KiCad no; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: https://www.altium.com/documentation/altium-designer/pcb-design-rule-types
- Was: SRV_RUL_113

## DRC execution and violation management

### Online DRC
- ID: REQ_RUL_148
- Statement: ticad shall check each edit as the user makes it and show resulting violations without a manual DRC run.
- Detail: Altium Online DRC (per-rule online enable). Cadence live DRC in Allegro/Presto, with DesignTrue DFM checked in-design. KiCad enforces clearances while routing and checks courtyards live during moves, but has no general live DRC.
- Found in: KiCad partial; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/drc/drc_interactive_courtyard_clearance.cpp; https://www.altium.com/documentation/altium-designer/pcb/drc; https://resources.pcb.cadence.com/blog/2024-unlocking-new-features-in-orcad-x-presto-a-pcb-layout-recap; https://resources.pcb.cadence.com/blog/2024-orcad-x-constraint-manager-webinar-recap-cadence
- Was: SRV_RUL_114

### Batch DRC
- ID: REQ_RUL_149
- Statement: ticad shall run a full-board batch DRC on demand, with progress reporting and cancellation.
- Detail: KiCad Inspect > Design Rules Checker. Altium Tools » Design Rule Check. Cadence Tools » Update DRC and DBDoctor.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/dialogs/dialog_drc.cpp; https://www.altium.com/documentation/altium-designer/pcb/drc
- Was: SRV_RUL_115

### Incremental DRC
- ID: REQ_RUL_150
- Statement: ticad shall update the online DRC result within 200 milliseconds of an edit on a board of 50,000 tracks by re-checking only the objects that the edit affects.
- Detail: Altium online DRC and Cadence live DRC are incremental. KiCad DRC is a full run (with caches).
- Found in: KiCad no; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: https://www.altium.com/documentation/altium-designer/pcb/drc; kicad:pcbnew/drc/drc_cache_generator.cpp
- Was: SRV_RUL_116

### Batch DRC performance
- ID: REQ_RUL_151
- Statement: ticad shall complete a batch DRC of a board of 100,000 objects in 10 seconds or less.
- Detail: KiCad uses multithreaded providers with DRC_RTREE. Allegro 25.1.5 lists DRC performance improvements.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/drc/drc_rtree.h; https://www.ema-eda.com/products/allegro/whats-new
- Was: SRV_RUL_117

### Report all errors per object
- ID: REQ_RUL_152
- Statement: ticad shall let the user choose whether DRC reports only the first violation or every violation for each track or object.
- Detail: KiCad "Report All Errors for Each Track" and CLI `--all-track-errors`. Altium has a maximum violation count / stop option in the Design Rule Checker.
- Found in: KiCad yes; Altium yes; OrCAD X unknown; Allegro X unknown
- Priority: could
- Sources: kicad:pcbnew/dialogs/dialog_drc.cpp
- Was: SRV_RUL_118

### On-canvas violation markers
- ID: REQ_RUL_153
- Statement: ticad shall display each violation on the board canvas as a marker that shows the offending objects and the measured location and is distinguishable by severity.
- Detail: KiCad PCB_MARKER (error/warning/exclusion colours). Altium Violation Detail marker and Violation Overlay (Preferences > DRC Violations Display). Cadence DRC bow-tie markers with codes.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/pcb_marker.cpp; https://www.altium.com/documentation/altium-designer/pcb/drc
- Was: SRV_RUL_119

### Violation browser
- ID: REQ_RUL_154
- Statement: ticad shall provide a violation browser that lists violations grouped by type and rule and filters them by severity.
- Detail: KiCad DRC dialog (Violations / Unconnected Items / Schematic Parity / Ignored Tests tabs). Altium PCB Rules and Violations panel and Messages panel. Cadence DRC Browser.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/dialogs/dialog_drc.cpp; https://www.altium.com/documentation/altium-designer/pcb/drc; https://resources.pcb.cadence.com/blog/2024-unlocking-new-features-in-orcad-x-presto-a-pcb-layout-recap; https://resources.pcb.cadence.com/blog/2024-orcad-x-constraint-manager-webinar-recap-cadence
- Was: SRV_RUL_120

### Violation selection zoom
- ID: REQ_RUL_155
- Statement: ticad shall zoom to and highlight the objects of a violation when the user selects it in the violation browser.
- Detail: KiCad DRC dialog (Violations / Unconnected Items / Schematic Parity / Ignored Tests tabs). Altium PCB Rules and Violations panel and Messages panel. Cadence DRC Browser.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/dialogs/dialog_drc.cpp; https://www.altium.com/documentation/altium-designer/pcb/drc; https://resources.pcb.cadence.com/blog/2024-unlocking-new-features-in-orcad-x-presto-a-pcb-layout-recap; https://resources.pcb.cadence.com/blog/2024-orcad-x-constraint-manager-webinar-recap-cadence
- Was: SRV_RUL_120

### Violation detail
- ID: REQ_RUL_156
- Statement: ticad shall state for each violation the rule name, the rule value, the measured value, the objects involved and the layer.
- Detail: KiCad messages such as "(clearance 0.2 mm; actual 0.15 mm)" with "Rule: %s". Altium Violation Details dialog. Cadence DRC report with required and actual values.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/drc/drc_item.cpp; https://community.cadence.com/cadence_technology_forums/pcb-design/f/allegro-x-pcb-editor/58471
- Was: SRV_RUL_121

### Violation navigation
- ID: REQ_RUL_157
- Statement: ticad shall step to the next or previous violation from the board canvas and from the violation browser.
- Detail: KiCad DRC dialog prev/next. Altium Board Insight (Shift+V) and right-click Violations submenu. Cadence DRC Browser navigation.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: https://www.altium.com/documentation/altium-designer/pcb/drc
- Was: SRV_RUL_122

### Waivers with comments
- ID: REQ_RUL_158
- Statement: ticad shall let the user waive an individual violation with a comment, an author and a timestamp stored in the board.
- Detail: KiCad "Exclude with comment...", "Exclude all violations of rule '%s'". Altium Waive Selected Violations with the Waived Violation Info dialog (reason, created by/at). Cadence Waive DRC with comment.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/dialogs/dialog_drc.cpp; https://www.altium.com/documentation/altium-designer/waiving-drc-violations
- Was: SRV_RUL_123

### Waiver of all violations of a rule
- ID: REQ_RUL_159
- Statement: ticad shall let the user waive all violations of one design rule at once.
- Detail: KiCad "Exclude with comment...", "Exclude all violations of rule '%s'". Altium Waive Selected Violations with the Waived Violation Info dialog (reason, created by/at). Cadence Waive DRC with comment.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/dialogs/dialog_drc.cpp; https://www.altium.com/documentation/altium-designer/waiving-drc-violations
- Was: SRV_RUL_123

### Waiver persistence
- ID: REQ_RUL_160
- Statement: ticad shall keep waivers across unrelated edits and reloads.
- Detail: Altium Waived Violations region with Unwaive. KiCad exclusions are stored in the project and re-matched by item and position. Cadence waived DRC report.
- Found in: KiCad partial; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: https://www.altium.com/documentation/altium-designer/waiving-drc-violations; kicad:pcbnew/drc/drc_engine.cpp
- Was: SRV_RUL_124

### Waiver review list
- ID: REQ_RUL_161
- Statement: ticad shall list waived violations separately for review.
- Detail: Altium Waived Violations region with Unwaive. KiCad exclusions are stored in the project and re-matched by item and position. Cadence waived DRC report.
- Found in: KiCad partial; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: https://www.altium.com/documentation/altium-designer/waiving-drc-violations; kicad:pcbnew/drc/drc_engine.cpp
- Was: SRV_RUL_124

### Waiver reversal
- ID: REQ_RUL_162
- Statement: ticad shall let the user reverse a waiver.
- Detail: Altium Waived Violations region with Unwaive. KiCad exclusions are stored in the project and re-matched by item and position. Cadence waived DRC report.
- Found in: KiCad partial; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: https://www.altium.com/documentation/altium-designer/waiving-drc-violations; kicad:pcbnew/drc/drc_engine.cpp
- Was: SRV_RUL_124

### Waiver invalidation
- ID: REQ_RUL_163
- Statement: ticad shall invalidate a waiver when the waived geometry changes materially.
- Detail: Altium Waived Violations region with Unwaive. KiCad exclusions are stored in the project and re-matched by item and position. Cadence waived DRC report.
- Found in: KiCad partial; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: https://www.altium.com/documentation/altium-designer/waiving-drc-violations; kicad:pcbnew/drc/drc_engine.cpp
- Was: SRV_RUL_124

### Severity changes from the browser
- ID: REQ_RUL_164
- Statement: ticad shall let the user set the severity of a violation type to error, warning or ignore from the context menu of a violation in the violation browser.
- Detail: KiCad "Change severity to Error/Warning for all '%s' violations", "Ignore".
- Found in: KiCad yes; Altium partial; OrCAD X unknown; Allegro X unknown
- Priority: should
- Sources: kicad:pcbnew/dialogs/dialog_drc.cpp
- Was: SRV_RUL_125

### Jump from violation to rule
- ID: REQ_RUL_165
- Statement: ticad shall open the design rule that produced a violation directly from that violation.
- Detail: Altium PCB Rules and Violations panel (rule ↔ violations). Cadence DRC → Constraint Manager cross-probe. KiCad shows the rule name and supports Inspect Clearance from the marker.
- Found in: KiCad partial; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: https://www.altium.com/documentation/altium-designer/pcb/drc
- Was: SRV_RUL_126

### DRC reports
- ID: REQ_RUL_166
- Statement: ticad shall write DRC reports in text, HTML and JSON formats containing violations, waivers, unconnected items, parity items and a rule set summary.
- Detail: KiCad text report and JSON (`--format json`). Altium Design Rule Verification Report (HTML), including waived violations. Cadence DRC and Waived DRC reports (text/HTML via Quick Reports).
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/drc/drc_report.cpp; kicad:kicad/cli/command_pcb_drc.cpp; https://www.altium.com/documentation/altium-designer/pcb/drc
- Was: SRV_RUL_127

### Command-line DRC
- ID: REQ_RUL_167
- Statement: ticad shall provide a headless command that runs DRC with selectable severities, optional zone refill and optional netlist parity checks and writes a report.
- Detail: `kicad-cli pcb drc` with `--format`, `--severity-*`, `--refill-zones`, `--schematic-parity`, `--exit-code-violations` and `--save-board`. Altium has OutJob Validation Outputs and Design Release. Cadence runs batch DRC via `dbdoctor` and SKILL (`axlDBCheck` in 26.1).
- Found in: KiCad yes; Altium partial; OrCAD X partial; Allegro X yes
- Priority: must
- Sources: kicad:kicad/cli/command_pcb_drc.cpp; https://www.altium.com/documentation/altium-designer/pcb/drc; https://www.ema-eda.com/products/allegro/whats-new
- Was: SRV_RUL_128

### DRC exit code
- ID: REQ_RUL_168
- Statement: ticad shall return a non-zero exit code from the headless DRC command when violations remain.
- Detail: `kicad-cli pcb drc` with `--format`, `--severity-*`, `--refill-zones`, `--schematic-parity`, `--exit-code-violations` and `--save-board`. Altium has OutJob Validation Outputs and Design Release. Cadence runs batch DRC via `dbdoctor` and SKILL (`axlDBCheck` in 26.1).
- Found in: KiCad yes; Altium partial; OrCAD X partial; Allegro X yes
- Priority: must
- Sources: kicad:kicad/cli/command_pcb_drc.cpp; https://www.altium.com/documentation/altium-designer/pcb/drc; https://www.ema-eda.com/products/allegro/whats-new
- Was: SRV_RUL_128

### Release gating
- ID: REQ_RUL_169
- Statement: ticad shall apply a user-selected policy of block or warn to manufacturing output when error-level violations or out-of-date fills remain.
- Detail: Altium Design Release runs validation outputs (DRC) and can fail the release. KiCad jobsets can include DRC jobs with failure on violations.
- Found in: KiCad partial; Altium yes; OrCAD X unknown; Allegro X partial
- Priority: should
- Sources: https://www.altium.com/documentation/altium-designer/pcb/drc; kicad:pcbnew/dialogs/dialog_drc_job_config.cpp
- Was: SRV_RUL_129

### Stale marker clearing
- ID: REQ_RUL_170
- Statement: ticad shall clear stale markers when DRC runs again.
- Detail: KiCad "Delete All Markers" ("Delete exclusions too?"). Altium Tools » Reset Error Markers.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/dialogs/dialog_drc.cpp
- Was: SRV_RUL_130

### Marker deletion
- ID: REQ_RUL_171
- Statement: ticad shall delete all markers on request, keeping or removing waivers as the user chooses.
- Detail: KiCad "Delete All Markers" ("Delete exclusions too?"). Altium Tools » Reset Error Markers.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/dialogs/dialog_drc.cpp
- Was: SRV_RUL_130

### Interactive rule enforcement
- ID: REQ_RUL_172
- Statement: ticad shall block, highlight or ignore edits that violate design rules during interactive routing, moving and placement, according to a mode that the user selects.
- Detail: KiCad router modes (highlight collisions / shove / walkaround) and courtyard checks during moves. Altium interactive routing conflict resolution (ignore, push, walkaround, stop at first). Cadence real-time DRC during etch edit.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/router; kicad:pcbnew/drc/drc_interactive_courtyard_clearance.cpp
- Was: SRV_RUL_131

## Inspection and reporting

### Clearance resolution inspector
- ID: REQ_RUL_173
- Statement: ticad shall report, for two selected objects, the clearance that applies on each layer, the rule or override that produced it and the rules considered and rejected.
- Detail: KiCad Inspect > Clearance Resolution (InspectClearance), which shows a per-layer resolution trace. Altium Applicable Binary Rules dialog.
- Found in: KiCad yes; Altium yes; OrCAD X unknown; Allegro X partial
- Priority: must
- Sources: kicad:pcbnew/tools/board_inspection_tool.cpp; https://www.altium.com/documentation/altium-designer/constraint-manager
- Was: SRV_RUL_132

### Rule resolution inspector
- ID: REQ_RUL_174
- Statement: ticad shall list, for a selected object, every applicable design rule with its resolved value and the winning source rule.
- Detail: KiCad Inspect > Constraints Resolution (InspectConstraints). Altium Applicable Unary Rules. Cadence Show Element and Constraint Manager actual/required columns.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/tools/board_inspection_tool.cpp; kicad:pcbnew/drc/drc_engine.cpp; https://www.altium.com/documentation/altium-designer/constraint-manager
- Was: SRV_RUL_133, SRV_RUL_007

### Actual versus required values
- ID: REQ_RUL_175
- Statement: ticad shall show in the constraint editor, for each net and design rule, the measured value and the margin against the required value, marked pass or fail by colour.
- Detail: Cadence Constraint Manager Actual and Margin columns (after Analyze). Altium xSignals panel lengths. KiCad Net Inspector "Group by DRC constraint".
- Found in: KiCad partial; Altium partial; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: https://community.cadence.com/cadence_technology_forums/pcb-design/f/allegro-x-pcb-editor/58471; kicad:pcbnew/widgets/pcb_net_inspector_panel.cpp
- Was: SRV_RUL_134

### Net inspector filtering and grouping
- ID: REQ_RUL_177
- Statement: ticad shall filter, group and sort the net inspector list by net class, design rule constraint and user-defined groups.
- Detail: KiCad Net Inspector (columns Net Name, Netclass, Total Length, Via Count, Via Length, Track Length, Die Length, Pad Count, delay columns; Group by Netclass / DRC Constraint; custom groups; report file). Altium PCB panel Nets mode. Cadence Constraint Manager actuals and Reports.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/widgets/pcb_net_inspector_panel.cpp
- Was: SRV_RUL_135

### Net inspector highlighting
- ID: REQ_RUL_178
- Statement: ticad shall highlight on the board the nets that the user selects in the net inspector.
- Detail: KiCad Net Inspector (columns Net Name, Netclass, Total Length, Via Count, Via Length, Track Length, Die Length, Pad Count, delay columns; Group by Netclass / DRC Constraint; custom groups; report file). Altium PCB panel Nets mode. Cadence Constraint Manager actuals and Reports.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/widgets/pcb_net_inspector_panel.cpp
- Was: SRV_RUL_135

### Net inspector export
- ID: REQ_RUL_179
- Statement: ticad shall export the net inspector list to a report file.
- Detail: KiCad Net Inspector (columns Net Name, Netclass, Total Length, Via Count, Via Length, Track Length, Die Length, Pad Count, delay columns; Group by Netclass / DRC Constraint; custom groups; report file). Altium PCB panel Nets mode. Cadence Constraint Manager actuals and Reports.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/widgets/pcb_net_inspector_panel.cpp
- Was: SRV_RUL_135

### Live length readout while routing
- ID: REQ_RUL_180
- Statement: ticad shall display the current length or delay of the net or pair against its target and tolerance during routing and tuning.
- Detail: KiCad length tuner status overlay. Altium interactive length gauge. Cadence dynamic timing gauge (Smart Router timing display).
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/generators/pcb_tuning_pattern.cpp
- Was: SRV_RUL_136

### Board statistics
- ID: REQ_RUL_181
- Statement: ticad shall report board dimensions, area, component counts by type and side, pad, via, net and hole counts, drill table, copper area, minimum track width, clearance and drill used, layer stack thickness and routing completion, optionally for the selection only.
- Detail: KiCad Board Statistics (also `kicad-cli pcb export stats`). Altium Reports » Board Information. Cadence Display » Status and Quick Reports.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/dialogs/dialog_board_statistics.cpp; kicad:kicad/cli/command_pcb_export_stats.cpp; kicad:pcbnew/tools/pcb_actions.cpp; https://www.altium.com/documentation/altium-designer/pcb/environment-setup; kicad:common/jobs/job_export_pcb_stats.h
- Was: SRV_RUL_137, SRV_UI_099, SRV_OUT_053

### Board statistics export
- ID: REQ_RUL_182
- Statement: ticad shall export the board statistics to a file.
- Detail: KiCad Board Statistics (also `kicad-cli pcb export stats`). Altium Reports » Board Information. Cadence Display » Status and Quick Reports.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/dialogs/dialog_board_statistics.cpp; kicad:kicad/cli/command_pcb_export_stats.cpp; kicad:pcbnew/tools/pcb_actions.cpp; https://www.altium.com/documentation/altium-designer/pcb/environment-setup
- Was: SRV_RUL_137, SRV_UI_099

### Design status dashboard
- ID: REQ_RUL_183
- Statement: ticad shall show a summary of unrouted connections, DRC counts by severity, out-of-date zones and waived items.
- Detail: Cadence Status dialog (Display » Status). Altium status bar / PCB Rules and Violations summary. KiCad DRC dialog counts.
- Found in: KiCad partial; Altium partial; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: https://www.altium.com/documentation/altium-designer/pcb/drc
- Was: SRV_RUL_138

### Measurement tools
- ID: REQ_RUL_184
- Statement: ticad shall measure point-to-point distance, minimum object-to-object distance and track-to-track gap.
- Detail: KiCad Measure tool. Altium Measure Distance / Measure Primitives. Cadence Show Measure; X Layout 26.1 adds P2PSS/P2PMS.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: https://www.ema-eda.com/products/allegro/whats-new
- Was: SRV_RUL_139

### Query-based reports
- ID: REQ_RUL_185
- Statement: ticad shall run a user-defined query over the board and export the result as CSV.
- Detail: Altium PCB Filter / List panel with export. Cadence Quick Reports and the SKILL `axlReportGenerate`. KiCad Python API and Net Inspector CSV.
- Found in: KiCad partial; Altium yes; OrCAD X partial; Allegro X yes
- Priority: should
- Sources: https://www.ema-eda.com/products/allegro/whats-new
- Was: SRV_RUL_140

### Scripted reports
- ID: REQ_RUL_186
- Statement: ticad shall run a user-defined script over the board and export the result as CSV.
- Detail: Altium PCB Filter / List panel with export. Cadence Quick Reports and the SKILL `axlReportGenerate`. KiCad Python API and Net Inspector CSV.
- Found in: KiCad partial; Altium yes; OrCAD X partial; Allegro X yes
- Priority: should
- Sources: https://www.ema-eda.com/products/allegro/whats-new
- Was: SRV_RUL_140

### Footprint association report
- ID: REQ_RUL_187
- Statement: ticad shall report how each placed footprint is associated with its library source and its netlist symbol.
- Detail: KiCad Inspect > Show Footprint Associations.
- Found in: KiCad yes; Altium partial; OrCAD X unknown; Allegro X unknown
- Priority: could
- Sources: kicad:pcbnew/tools/pcb_actions.cpp
- Was: SRV_RUL_141

## Analysis

### Layer stack impedance calculation
- ID: REQ_RUL_188
- Statement: ticad shall compute single-ended and differential impedance of microstrip, stripline, coplanar and embedded structures from the layer stack.
- Detail: Altium Layer Stack Manager Impedance tab (Simbeor solver). Cadence Cross-Section Editor with field solver. KiCad 10 tuning profiles and the pcb_calculator TransLine (analytic models).
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:common/transline_calculations/; kicad:pcbnew/dialogs/panel_setup_tuning_profile_info.cpp
- Was: SRV_RUL_142

### Impedance discontinuity screening
- ID: REQ_RUL_189
- Statement: ticad shall analyse routed nets for impedance discontinuities per segment and display the result as a colour overlay and a table.
- Detail: Cadence Sigrity Aurora Impedance and Coupling workflows (red/yellow/green against the impedance constraint) in Presto and Allegro. Altium SI Analyzer by Keysight (impedance, delay, IL/RL). Not in KiCad.
- Found in: KiCad no; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: https://www.cadence.com/en_US/home/tools/pcb-design-and-analysis/si-pi-analysis/sigrity-aurora.html; https://www.altium.com/documentation/altium-designer/analyzing-pcb/si-analysis/si-analyzer-keysight
- Was: SRV_RUL_143

### Coupling screening
- ID: REQ_RUL_190
- Statement: ticad shall analyse routed nets for coupling and display the result as a colour overlay and a table.
- Detail: Cadence Sigrity Aurora Impedance and Coupling workflows (red/yellow/green against the impedance constraint) in Presto and Allegro. Altium SI Analyzer by Keysight (impedance, delay, IL/RL). Not in KiCad.
- Found in: KiCad no; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: https://www.cadence.com/en_US/home/tools/pcb-design-and-analysis/si-pi-analysis/sigrity-aurora.html; https://www.altium.com/documentation/altium-designer/analyzing-pcb/si-analysis/si-analyzer-keysight
- Was: SRV_RUL_143

### Signal integrity simulation
- ID: REQ_RUL_191
- Statement: ticad shall simulate reflection and crosstalk before and after layout using IBIS models and extracted interconnect.
- Detail: Cadence Aurora Reflection and Crosstalk workflows, Topology Workbench (26.1) and Sigrity. Altium Signal Integrity analyzer (legacy) and SI Analyzer by Keysight. Not in KiCad.
- Found in: KiCad no; Altium yes; OrCAD X yes; Allegro X yes
- Priority: could
- Sources: https://www.cadence.com/en_US/home/tools/pcb-design-and-analysis/si-pi-analysis/sigrity-aurora.html; https://www.ema-eda.com/products/allegro/whats-new
- Was: SRV_RUL_144

### Return path analysis
- ID: REQ_RUL_192
- Statement: ticad shall compute a quality metric for the return-current path of each routed signal and report the locations of reference discontinuities.
- Detail: Cadence Aurora Return Path workflow (quality factor, 1.0 ideal). Altium Return Path rule.
- Found in: KiCad no; Altium partial; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: https://www.cadence.com/en_US/home/tools/pcb-design-and-analysis/si-pi-analysis/sigrity-aurora.html; https://www.altium.com/documentation/altium-designer/pcb-design-rule-types
- Was: SRV_RUL_145

### DC voltage drop analysis
- ID: REQ_RUL_193
- Statement: ticad shall compute DC voltage drop and current density on power nets from source and sink definitions, display them as board overlays and report pass or fail against limits.
- Detail: Altium Power Analyzer by Keysight (formerly PDN Analyzer). Cadence Aurora IR Drop workflow (voltage, IR drop, current density overlays). Not in KiCad.
- Found in: KiCad no; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: https://www.altium.com/documentation/altium-designer/pdn-analyzer-ad; https://www.cadence.com/en_US/home/tools/pcb-design-and-analysis/si-pi-analysis/sigrity-aurora.html
- Was: SRV_RUL_146

### Decoupling placement analysis
- ID: REQ_RUL_194
- Statement: ticad shall analyse the placement of decoupling capacitors.
- Detail: OrCAD X Presto lists Decap Placement analysis. Sigrity PowerSI / OptimizePI for Allegro.
- Found in: KiCad no; Altium unknown; OrCAD X yes; Allegro X yes
- Priority: could
- Sources: https://community.cadence.com/cadence_technology_forums/orcadx/f/orcad-x-presto-pcb/66009
- Was: SRV_RUL_147

### Power plane impedance analysis
- ID: REQ_RUL_195
- Statement: ticad shall analyse the impedance of power planes.
- Detail: OrCAD X Presto lists Decap Placement analysis. Sigrity PowerSI / OptimizePI for Allegro.
- Found in: KiCad no; Altium unknown; OrCAD X yes; Allegro X yes
- Priority: could
- Sources: https://community.cadence.com/cadence_technology_forums/orcadx/f/orcad-x-presto-pcb/66009
- Was: SRV_RUL_147

### Thermal analysis
- ID: REQ_RUL_196
- Statement: ticad shall estimate the board temperature rise from component power and copper distribution, including heating of tracks by current.
- Detail: Cadence Celsius thermal / Aurora (thermal in APD). Not native to KiCad or Altium Designer.
- Found in: KiCad no; Altium no; OrCAD X unknown; Allegro X partial
- Priority: could
- Sources: https://www.cadence.com/en_US/home/tools/pcb-design-and-analysis/si-pi-analysis/sigrity-aurora.html
- Was: SRV_RUL_148

### Current capacity check
- ID: REQ_RUL_197
- Statement: ticad shall flag a net with a declared current whose track width or via count exceeds the temperature-rise limit of IPC-2152 or IPC-2221.
- Detail: Calculators exist in all tools (KiCad Track Width, Via Size), but no surveyed tool performs an automatic per-net current DRC beyond IR-drop current density.
- Found in: KiCad partial; Altium partial; OrCAD X partial; Allegro X partial
- Priority: should
- Sources: kicad:pcb_calculator/calculator_panels/panel_track_width.cpp
- Was: SRV_RUL_149

### Manufacturability check suite
- ID: REQ_RUL_198
- Statement: ticad shall run a manufacturability check suite covering copper features, mask, silkscreen, drill, annular ring, outline, acid traps and slivers against a fabricator profile, in-design or as sign-off.
- Detail: Allegro DesignTrue DFM (100+ core, 1000+ extended checks, wizard). Altium manufacturing rules (Acute Angle, Sliver, Silk, Hole). KiCad covers this through the individual DRC providers listed above.
- Found in: KiCad partial; Altium partial; OrCAD X partial; Allegro X yes
- Priority: must
- Sources: https://www.ema-eda.com/products/allegro/whats-new; https://www.altium.com/documentation/altium-designer/pcb-design-rule-types
- Was: SRV_RUL_150

### Route quality grading
- ID: REQ_RUL_199
- Statement: ticad shall grade routing quality by detours, via usage, segment counts and phase mismatch and display the grades on the board.
- Detail: Allegro Route Vision / Vision Manager, with CSV export and re-import (25.1.5).
- Found in: KiCad no; Altium no; OrCAD X unknown; Allegro X yes
- Priority: could
- Sources: https://www.ema-eda.com/products/allegro/whats-new
- Was: SRV_RUL_151

### Route quality export
- ID: REQ_RUL_200
- Statement: ticad shall export route quality findings to a file.
- Detail: Allegro Route Vision / Vision Manager, with CSV export and re-import (25.1.5).
- Found in: KiCad no; Altium no; OrCAD X unknown; Allegro X yes
- Priority: could
- Sources: https://www.ema-eda.com/products/allegro/whats-new
- Was: SRV_RUL_151

## Design review and change tracking

### Review comments anchored to the board
- ID: REQ_RUL_201
- Statement: ticad shall store in the board review comments anchored to a location or object, each with an author, a timestamp, an open or resolved status and threaded replies.
- Detail: Altium 365 commenting in AD (Comments panel). Allegro and OrCAD X Design Markup with comments stored in the database. Not in KiCad.
- Found in: KiCad no; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: https://community.cadence.com/cadence_technology_forums/pcb-design/f/allegro-x-pcb-editor/58475
- Was: SRV_RUL_152

### Markup layer
- ID: REQ_RUL_202
- Statement: ticad shall let a reviewer draw arrows, shapes and text on a non-manufacturing review layer that the user can show or hide.
- Detail: Cadence Design Markup (Tools menu). Altium 365 comment areas.
- Found in: KiCad no; Altium partial; OrCAD X yes; Allegro X yes
- Priority: could
- Sources: https://resources.pcb.cadence.com/home/2024-orcad-x-and-allegro-x
- Was: SRV_RUL_153

### Board compare
- ID: REQ_RUL_203
- Statement: ticad shall compare two versions of a board and show the added, removed and changed objects, nets, components and design rules as a list and graphically, with navigation between differences.
- Detail: Altium Physical Differences / Show Differences and Altium 365 visual compare. Cadence Design Compare (XML compare, sorted by net). KiCad compares one footprint with its library only.
- Found in: KiCad partial; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: https://community.cadence.com/cadence_technology_forums/pcb-design/f/allegro-x-pcb-editor/51378; kicad:pcbnew/tools/board_inspection_tool.cpp; kicad:common/widgets/footprint_diff_widget.cpp; kicad:common/git/git_compare_handler.cpp; https://community.cadence.com/cadence_technology_forums/pcb-design/f/allegro-x-pcb-editor/51378/comparing-two-pcb-layout-databases-in-allegro-pcb-editor
- Was: SRV_RUL_154, SRV_UI_141

### Design rule diff
- ID: REQ_RUL_204
- Statement: ticad shall compare the design rules of two boards or versions and report the differences.
- Detail: Altium Constraint Manager import flags unmatched objects. Cadence Constraint Manager compare during import of a `.dcf` with a report. KiCad custom rules are text and can be diffed externally.
- Found in: KiCad partial; Altium partial; OrCAD X partial; Allegro X partial
- Priority: could
- Sources: https://www.altium.com/documentation/altium-designer/constraint-manager
- Was: SRV_RUL_155

### ECO review
- ID: REQ_RUL_205
- Statement: ticad shall present the changes applied from the netlist (added, removed or changed components and nets) for review before the user accepts them.
- Detail: Altium Engineering Change Order dialog (validate/execute, report). KiCad Update PCB from Schematic change list. Cadence netrev / Import Logic reports.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/dialogs/dialog_import_netlist.cpp
- Was: SRV_RUL_156

### ECO record
- ID: REQ_RUL_206
- Statement: ticad shall record each change applied from the netlist.
- Detail: Altium Engineering Change Order dialog (validate/execute, report). KiCad Update PCB from Schematic change list. Cadence netrev / Import Logic reports.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcbnew/dialogs/dialog_import_netlist.cpp
- Was: SRV_RUL_156

### Review sign-off workflow
- ID: REQ_RUL_207
- Statement: ticad shall provide a review workflow with reviewers, a checklist, issue assignment and approval states tied to a board revision.
- Detail: Altium 365 Design Reviews (with comments and tasks). Cadence uses Allegro Pulse / team design in enterprise tiers (details not public). Not in KiCad.
- Found in: KiCad no; Altium yes; OrCAD X unknown; Allegro X unknown
- Priority: could
- Sources: unverified
- Was: SRV_RUL_157

### Violation history across revisions
- ID: REQ_RUL_208
- Statement: ticad shall compare DRC results between two revisions and show new, fixed and persisting violations.
- Detail: Achievable with KiCad JSON reports plus external tools. No surveyed tool has this built in.
- Found in: KiCad no; Altium no; OrCAD X no; Allegro X no
- Priority: could
- Sources: kicad:pcbnew/drc/drc_report.cpp
- Was: SRV_RUL_158

## Calculators

### Track width and current calculator
- ID: REQ_RUL_209
- Statement: ticad shall provide a calculator for track width against current and temperature rise per IPC-2221 and IPC-2152 that reports resistance, voltage drop and power loss.
- Detail: KiCad pcb_calculator Track Width (IPC-2221). Altium and Cadence rely on external or web calculators; Saturn-style tools are common.
- Found in: KiCad yes; Altium no; OrCAD X unknown; Allegro X unknown
- Priority: should
- Sources: kicad:pcb_calculator/calculator_panels/panel_track_width.cpp
- Was: SRV_RUL_159

### Via properties calculator
- ID: REQ_RUL_210
- Statement: ticad shall provide a via calculator that gives resistance, current capacity, thermal resistance, capacitance and inductance from geometry and plating.
- Detail: KiCad Via Size calculator.
- Found in: KiCad yes; Altium no; OrCAD X unknown; Allegro X unknown
- Priority: should
- Sources: kicad:pcb_calculator/calculator_panels/panel_via_size.cpp
- Was: SRV_RUL_160

### Transmission line calculator
- ID: REQ_RUL_211
- Statement: ticad shall provide a transmission-line calculator for microstrip, stripline, coplanar waveguide with ground, coupled microstrip and coupled stripline, in analysis and synthesis directions.
- Detail: KiCad TransLine (also coax, twisted pair, rectangular waveguide). Altium Layer Stack Manager impedance. Cadence Cross-Section Editor.
- Found in: KiCad yes; Altium yes; OrCAD X yes; Allegro X yes
- Priority: must
- Sources: kicad:pcb_calculator/transline/; kicad:common/transline_calculations/
- Was: SRV_RUL_161

### IPC-2221 electrical spacing calculator
- ID: REQ_RUL_212
- Statement: ticad shall provide a clearance calculator from voltage per IPC-2221 for internal, external, coated and uncoated conductors.
- Detail: KiCad Electrical Spacing (IPC-2221 and IEC 60664 panels).
- Found in: KiCad yes; Altium no; OrCAD X unknown; Allegro X unknown
- Priority: should
- Sources: kicad:pcb_calculator/calculator_panels/panel_electrical_spacing_ipc2221.cpp; kicad:pcb_calculator/calculator_panels/iec60664.cpp; kicad:pcb_calculator/calculator_panels/panel_electrical_spacing_iec60664.cpp
- Was: SRV_RUL_162, SRV_RUL_044

### IEC 60664 electrical spacing calculator
- ID: REQ_RUL_213
- Statement: ticad shall provide a creepage and clearance calculator per IEC 60664 by voltage, pollution degree, material group and overvoltage category.
- Detail: KiCad Electrical Spacing (IPC-2221 and IEC 60664 panels).
- Found in: KiCad yes; Altium no; OrCAD X unknown; Allegro X unknown
- Priority: should
- Sources: kicad:pcb_calculator/calculator_panels/panel_electrical_spacing_ipc2221.cpp; kicad:pcb_calculator/calculator_panels/iec60664.cpp; kicad:pcb_calculator/calculator_panels/panel_electrical_spacing_iec60664.cpp
- Was: SRV_RUL_162, SRV_RUL_044

### Fusing current calculator
- ID: REQ_RUL_214
- Statement: ticad shall provide a fusing-current calculator for tracks using the Onderdonk equation.
- Detail: KiCad Fusing Current.
- Found in: KiCad yes; Altium no; OrCAD X unknown; Allegro X unknown
- Priority: could
- Sources: kicad:pcb_calculator/calculator_panels/panel_fusing_current.cpp
- Was: SRV_RUL_163

### Board class reference
- ID: REQ_RUL_215
- Statement: ticad shall provide a reference of fabrication classes (IPC classes with minimum widths, clearances and annular rings) that the user can use to seed design rule values.
- Detail: KiCad Board Classes panel.
- Found in: KiCad yes; Altium no; OrCAD X unknown; Allegro X unknown
- Priority: could
- Sources: kicad:pcb_calculator/calculator_panels/panel_board_class.cpp
- Was: SRV_RUL_164

### Propagation delay and wavelength calculator
- ID: REQ_RUL_216
- Statement: ticad shall provide a calculator that converts between length, delay, frequency and wavelength for a given effective dielectric constant.
- Detail: KiCad Wavelength panel. Cadence/Altium provide this through stackup delay settings.
- Found in: KiCad yes; Altium partial; OrCAD X partial; Allegro X partial
- Priority: should
- Sources: kicad:pcb_calculator/calculator_panels/panel_wavelength.cpp
- Was: SRV_RUL_165

### Auxiliary calculators
- ID: REQ_RUL_217
- Statement: ticad shall provide calculators for RF attenuators, regulator dividers, E-series resistors, colour codes, cable size and galvanic corrosion.
- Detail: KiCad pcb_calculator panels: RF Attenuators, Regulators, E-Series, Color Code, Cable Size, Galvanic Corrosion.
- Found in: KiCad yes; Altium no; OrCAD X no; Allegro X no
- Priority: could
- Sources: kicad:pcb_calculator/calculator_panels/
- Was: SRV_RUL_166

### Calculator results into rules
- ID: REQ_RUL_218
- Statement: ticad shall apply a calculator result (width, gap or clearance) to a net class or design rule when the user chooses.
- Detail: KiCad 10 tuning profiles compute width and gap from impedance into rules. Altium impedance profiles feed width and differential pair rules, and Cadence cross-section impedance feeds constraint sets. Standalone calculators in the surveyed tools do not write rules.
- Found in: KiCad partial; Altium yes; OrCAD X yes; Allegro X yes
- Priority: should
- Sources: kicad:pcbnew/dialogs/panel_setup_tuning_profiles.cpp; https://www.altium.com/documentation/altium-designer/constraint-manager; kicad:pcb_calculator/calculator_panels/panel_electrical_spacing_iec60664.cpp; kicad:pcb_calculator/calculator_panels/panel_electrical_spacing_ipc2221.cpp
- Was: SRV_RUL_167, SRV_RUL_044

