# Native Netlist Format (`.net`)

`ticad` imports and stores KiCad-compatible S-expression netlists (`.net`). Every construct below is parsed by `read_netlist` and processed by `plan_update` / `netlist.plan` / `netlist.apply` / `netlist.import`.

## Top-level structure

```lisp
(export (version "E")
  (design ...)
  (components ...)
  (libparts ...)
  (nets ...))
```

- `version`: format version string (e.g. `"D"` or `"E"`).
- `design` (optional): metadata (`source`, `date`, `tool`, `sheet`).
- `components`: list of component instances.
- `libparts`: library symbol pin definitions and `no_connect` markers.
- `nets`: net connectivity, net classes, and per-node pin metadata.

## Components

```lisp
(components
  (comp
    (ref "R1")
    (value "10k")
    (footprint "Resistor_SMD:R_0603_1608Metric")
    (property (name "LCSC") (value "C25804"))
    (fields
      (field (name "Manufacturer") "Yageo"))
    (libsource (lib "Device") (part "R") (description "Resistor"))
    (sheetpath (names "/") (tstamps "/"))
    (tstamps "1001")))
```

- `ref`: component reference designator (e.g. `"R1"`).
- `value`: component value (e.g. `"10k"`).
- `footprint`: library footprint identifier (`"Library:FootprintName"`).
- `property` (repeatable): `(property (name "KEY") (value "VAL"))` user/sourcing fields.
- `fields` (optional): legacy container of `(field (name "KEY") "VAL")` entries; `property` takes precedence if both define the same key.
- `libsource`: `(lib "...") (part "...")` identifying the symbol in `libparts`.
- `sheetpath` + `tstamps` (or `tstamp`, or explicit `(path "/...")`): persistent hierarchical symbol path. When `(path "...")` is absent, the path is formed by joining `sheetpath`'s `tstamps` with `comp`'s `tstamps` (e.g. `"/"` + `"1001"` → `"/1001"`).

## Library parts (`libparts`)

```lisp
(libparts
  (libpart (lib "Device") (part "R")
    (pins
      (pin (num "1") (name "A") (type "passive"))
      (pin (num "2") (name "~") (type "no_connect")))))
```

- `libpart`: keyed by `(lib, part)`.
- `pin`:
  - `num`: pad/pin number matching the footprint pad.
  - `name`: pin function name (`"~"` or `""` means unnamed).
  - `type`: electrical pin type (`input`, `output`, `bidirectional`, `tri_state`, `passive`, `free`, `unspecified`, `power_in`, `power_out`, `open_collector`, `open_emitter`, `no_connect`). Pins with `type` `no_connect` are not reported as unused pads.

## Nets

```lisp
(nets
  (net (code "1") (name "VCC") (class "Power")
    (node (ref "R1") (pin "1") (pinfunction "A") (pintype "passive"))))
```

- `code`: integer or string net code.
- `name`: net name (empty string `""` for unconnected).
- `class` (optional): net class name to assign to this net (e.g. `"Power"`). `"Default"` (or empty) is treated as no explicit assignment and never creates a `Default` class; nets already in the requested class via a pattern are left unchanged.
- `node` (repeatable): connects `(ref, pin)` to this net. Optional `pinfunction` and `pintype` override the corresponding `libpart` pin metadata (`"~"` or `""` means unnamed).

## Rules carried in the netlist

A netlist may optionally carry schematic-originated design rules under `(export ...)`:

- `(netclasses (netclass "Power" (clearance 0.3mm) (track_width 0.5mm) (via_diameter 0.8mm) (via_drill 0.4mm) (patterns "PWR_*") (nets "VCC")))`: net class definitions and explicit member nets.
- `(diffpairs (diffpair "USB" (positive "USB_P") (negative "USB_N")))`: explicit differential pair definitions.
- `(rules (rule "HV_clearance" (condition "A.NetClass == 'Power'") (constraint clearance (min 0.45mm))))`: custom design-rule directives in `.kicad_dru` S-expression syntax.
- `(length_groups (group "DDR_DATA" (nets "D0" "D1") (diffpairs "CLK") (measure length) (reference longest) (tolerance 0.5mm)))`: length/delay-matched net groups.

Imported rules carry their schematic origin so subsequent netlist updates replace or remove only schematic-originated rules without overwriting board-originated rules. `netlist.rule_diff` reports differences between the netlist's rules and the board's rules in three categories: `only in netlist`, `only on board`, and `different value`.

## Update behaviour

- Existing footprints are matched by persistent `symbol_path` first, falling back to `ref`.
- On matched footprints, `plan_update` / `netlist.import` updates `Reference` (when re-annotated with a matching `symbol_path`), `Value`, configured user fields, pad nets, pad pin metadata, and missing `symbol_path` links (`(path ...)`).
- Newly added footprints receive a `Value` property even when the library `.kicad_mod` has none.
- The last imported netlist text is saved beside the board as `<board>.ticad.net` so it never overwrites a KiCad-exported `<board>.net`.

## Back-annotation

`netlist.back_annotate` compares the board against `<board>.ticad.net` and lists board-side changes (reference, footprint assignment, value, user fields, pad nets, and logged pin/gate swaps), keyed by persistent `symbol_path`.

- Without `path`: prints a human-readable review list of changes.
- With `path`: writes the S-expression back-annotation file:

```lisp
(ticad_back_annotation (version 1)
  (change (symbol_path "/1001") (ref "R10") (kind "reference") (from "R1") (to "R10"))
  (change (symbol_path "/1001") (ref "R10") (kind "footprint") (from "Custom:FP") (to "Custom:FP_ALT"))
  (change (symbol_path "/1001") (ref "R10") (kind "value") (from "10k") (to "22k"))
  (change (symbol_path "/1001") (ref "R10") (kind "field") (name "MPN") (from "OLD") (to "NEW"))
  (change (symbol_path "/1001") (ref "R10") (kind "net") (pad "1") (from "VCC") (to "GND"))
  (change (symbol_path "/1002") (ref "U1") (kind "pin_swap") (pin_a "1") (pin_b "2") (net_a "SIG_A") (net_b "SIG_B"))
  (change (symbol_path "/1002") (ref "U1") (kind "gate_swap") (gate_a "A") (gate_b "B") (pins ("1" "4") ("2" "5"))))
```
