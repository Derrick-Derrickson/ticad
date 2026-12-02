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
- `class` (optional): net class name to assign to this net (e.g. `"Power"`).
- `node` (repeatable): connects `(ref, pin)` to this net. Optional `pinfunction` and `pintype` override the corresponding `libpart` pin metadata (`"~"` or `""` means unnamed).
