# Eagle test boards

Read-only fixtures for the Eagle board importer (REQ_LIB_169, REQ_LIB_172; task T4.079). Tests
must copy them to a temporary directory before use.

`two_layer.brd` and `four_layer.brd` were written by hand for ticad and are licensed with it
(GPL-3.0-or-later). They hold no third-party library parts and were not saved by Eagle.

`<name>.counts.json` holds the counts an import must give: components (elements, plus one for each
board hole, as KiCad counts them), pads (a package hole is a non-plated pad), nets that something
on the board uses, copper tracks (wires of signals on copper layers) and vias. They were counted
from the XML; where the `pcbnew` Python module is available the test also counts KiCad's own
import of the same file.
