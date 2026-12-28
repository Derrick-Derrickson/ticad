# Footprint generator plug-ins

A plug-in can add footprint generators to ticad. A registered generator works like a built-in
one: the Footprint Generator panel shows a form for its parameters and a preview that follows the
values, and `lib.generators` and `lib.generate` list and run it.

## The plug-in

A plug-in is a directory that holds a file `plugin.py`. ticad looks for plug-in directories in the
directories of `TICAD_PLUGIN_PATH`, then in `ticad/plugins` under the user and system data
directories, then in `plugins` beside the open board. Run `plugin.reload` after adding or changing
a plug-in, or to pick up the plug-ins of the open board. `plugin.list` shows what loaded and why
anything did not.

## Declaring a generator

```text
@ticad.footprint_generator(id, name, description="", params=[...])
def function(fp, <one keyword argument for each parameter>):
```

`id` is one word, unique among all generators; `lib.generate` takes it. `name` is the title the
panel shows and `description` says in one line what the generator makes. `fp` is the drawing
object described below.

Each entry of `params` is a dictionary:

| Key | Meaning |
| --- | --- |
| `name` | The keyword argument of the function: a Python name, not `id`, `params`, `to` or `overwrite`. |
| `type` | One of the types below (default `text`). |
| `default` | The value a form starts with. |
| `optional` | `True` for a parameter with no default that may be left out. The function is then called without it, so give its argument a default. |
| `doc` | One line saying what it is. |
| `choices` | The values a `text` parameter may take; the form offers them as a list. |

A parameter with neither a `default` nor `optional` is required.

| Type | The function receives | `default` and command line |
| --- | --- | --- |
| `text` | `str` | A string. |
| `int` | `int` | A whole number. |
| `number` | `float` | A number. |
| `bool` | `bool` | `True` or `False`. |
| `length` | `float`, in millimetres | Millimetres in `default`; a unit may be typed, as in `100mil`. |
| `angle` | `float`, in degrees | Degrees. |
| `text_list` | list of `str` | A string, comma separated: `"A, B"`. |
| `number_list` | list of `float` | A string, comma separated: `"0.5, 0.75"`. |
| `point_list` | list of `(x, y)` tuples | A string of `x,y` points in millimetres, space separated: `"0,0 1,0 1,1"`. |

## Drawing

Lengths are in millimetres, +x is right, +y is down, angles are in degrees and the origin is the
footprint's origin. Layers are named as in KiCad (`F.Cu`, `F.SilkS`, `F.Fab`, `F.CrtYd`, ...).

Set `fp.name` to the name of the footprint (default: the generator's ID), and `fp.description` and
`fp.keywords` if wanted. The Reference and Value texts are added for you, as is the mounting
attribute (through hole if any pad has a plated hole, else surface mount).

### Pads

- `fp.pad(number, at, size, shape="rect", drill=None, kind=None, angle=0.0, radius_ratio=0.25, layers=None)`:
  one pad centred at `at` with `size=(width, height)`.
- `fp.pad_row(numbers, at, step, size, shape="rect", drill=None, kind=None, radius_ratio=0.25, layers=None)`:
  one pad for each of `numbers`, in a row centred on `at`, each `step=(dx, dy)` from the one
  before.
- `fp.pad_grid(rows, columns, at, pitch, size, numbers=None, shape="rect", drill=None, kind=None, radius_ratio=0.25, layers=None)`:
  a grid centred on `at` with `pitch=(x, y)`, filled row by row from the top left. `numbers` has
  one entry for each place, `None` for a place left empty; without it the places are numbered
  from 1.

`shape` is `rect`, `roundrect` (with `radius_ratio` from 0 to 0.5), `circle` (equal width and
height) or `oval`. `drill` is the diameter of a round hole. `kind` is `smd`, `thru_hole`,
`np_thru_hole` or `connect`; left out, a pad with a drill is `thru_hole` and one without is `smd`.
`layers` is a list of layer names (`*.Cu` and `*.Mask` are allowed) that replaces the usual layers
of the kind.

### Lines, shapes and text

- `fp.line(start, end, layer="F.SilkS", width=0.12)`
- `fp.arc(start, mid, end, layer="F.SilkS", width=0.12)`: the arc from `start` through `mid` to
  `end`.
- `fp.circle(center, radius, layer="F.SilkS", width=0.12, filled=False)`
- `fp.rect(start, end, layer="F.SilkS", width=0.12, filled=False)`: by two opposite corners.
- `fp.polygon(points, layer="F.Fab", width=0.1, filled=False)`: at least three points.
- `fp.text(text, at, layer="F.SilkS", size=1.0, thickness=0.15, angle=0.0)`

### Shared helpers

These draw what the built-in generators draw. They see every pad of the footprint, whenever it was
added.

- `fp.courtyard(excess=0.25, grid=0.05)`: the courtyard around the pads and everything on `F.Fab`,
  `excess` outside them, its sides on multiples of `grid`.
- `fp.silkscreen_outline(start, end, clearance=0.2)`: a rectangle on the silkscreen, broken so
  that it stays `clearance` from every pad.
- `fp.assembly_outline(start, end, pin1="1")`: the body on `F.Fab`, the corner nearest the pad
  numbered `pin1` cut off.
- `fp.pin1_mark(start, end, pad="1", clearance=0.2)`: the pin 1 dot beside the body given by
  `start` and `end`, on the side of pad `pad`.

## Running and errors

A generator only draws: it has no access to the board. It runs off the user interface thread, and
a preview run that newer values have overtaken is stopped. A run is also stopped after 30 seconds.
A footprint has at most 20000 pads, a run at most 20000 drawing calls, and coordinates and sizes
are within 1000 mm.

An exception, a bad value or an unknown layer fails the run with a message naming the generator,
the file and the line of `plugin.py`; ticad carries on. Correct the plug-in and run
`plugin.reload`.

## A complete example

Save this as `plugin.py` in a directory `pin_row` on the plug-in path, run `plugin.reload`, then
choose "Pin row" in the Footprint Generator panel, or run `lib.generate pin_row pins=6 to=MyLib`.

```python
import ticad


@ticad.footprint_generator(
    "pin_row",
    "Pin row",
    description="A single row of through-hole pins.",
    params=[
        {"name": "pins", "type": "int", "default": 4, "doc": "Number of pins"},
        {"name": "pitch", "type": "length", "default": 2.54, "doc": "Distance between pins"},
        {"name": "drill", "type": "length", "default": 1.0, "doc": "Hole diameter"},
    ],
)
def pin_row(fp, pins, pitch, drill):
    if pins < 1:
        raise ValueError("a pin row has at least one pin")
    fp.name = "PinRow_1x%02d_P%.2fmm" % (pins, pitch)
    fp.description = "Pin row, 1x%02d, %.2f mm pitch" % (pins, pitch)
    fp.keywords = "pin header"

    # Pin 1 is at the top; the row is centred on the origin.
    top = -(pins - 1) * pitch / 2
    pad = min(drill + 0.7, pitch - 0.2)
    for i in range(pins):
        shape = "rect" if i == 0 else "circle"
        fp.pad(i + 1, at=(0, top + i * pitch), size=(pad, pad), shape=shape, drill=drill)

    start = (-pitch / 2, top - pitch / 2)
    end = (pitch / 2, -top + pitch / 2)
    fp.silkscreen_outline(start, end)
    fp.assembly_outline(start, end, pin1="1")
    fp.pin1_mark(start, end, pad="1")
    fp.courtyard(excess=0.25)
```
