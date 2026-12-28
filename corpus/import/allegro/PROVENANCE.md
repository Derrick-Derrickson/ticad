# Allegro test boards

Read-only fixtures for the Allegro board reader (T4.083). Tests only read them.

All files are copied unchanged from KiCad's QA data, `qa/data/pcbnew/plugins/allegro/`, at KiCad
10.0.9. They are distributed with KiCad under the GNU GPL version 3 or later.

| File | KiCad QA source | Format |
|---|---|---|
| `TRS80_POWER.brd` | `boards/TRS80_POWER/TRS80_POWER.brd` | binary, Allegro 16.6 |
| `led_youtube.brd` | `boards/led_youtube/led_youtube.brd` | binary, Allegro 17.4 |
| `All_Preamp.brd.alg` | `expected/All_Preamp.brd.alg` | ASCII extract (written by Allegro 16.6) |
| `TRS80_POWER_allegro.json` | `expected/TRS80_POWER_allegro.json` | reference figures |
| `led_youtube_allegro.json` | `expected/led_youtube_allegro.json` | reference figures |

The binary reference figures are KiCad's: the number of blocks of each type (`object_types`).
The figures for the extract are written in `allegro_records.rs`; they were counted from the rows
of the file with a separate script.
