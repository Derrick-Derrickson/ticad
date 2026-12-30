# Text inventory

`scripts/text_inventory.py` lists the user-visible strings of the source tree for the text
review. Run it from the repository root:

```sh
python3 scripts/text_inventory.py
```

The script writes one CSV file for each review area into this directory. Each review task runs the
script and commits the CSV file for the reviewed area.

| File | Task | Contents |
|---|---|---|
| `engine.csv` | T5.081 | Engine, DRC, rules, routing, zone, connectivity, model, geometry, signal, and GPU crates |
| `files.csv` | T5.082 | Project, import, export, fabrication, library, and s-expression crates |
| `api.csv` | T5.083 | tl, MCP, CLI, scripting, KiCad bridge, agent, co-editing, and outbound request crates, and the MCP instructions |
| `ui.csv` | T5.084 | UI, editor, renderer, and platform crates, the catalogue, and command texts from every crate |

The script skips `ticad-testkit` and `#[cfg(test)]` code. Add each new crate to
`AREA_CRATES` in the script. Without an entry, the script puts the strings in `engine.csv`.

## Columns

| Column | Meaning |
|---|---|
| `kind` | `tr`, `command-label`, `command-description`, `label`, `error`, `warning`, `reply`, `cli-help`, or `message` (other prose) |
| `id` | Catalogue key, command ID, or error variant (`Enum::Variant`), where the script can tell |
| `file`, `line` | Source location |
| `text` | English text as written, with format placeholders |
| `bypasses_tr` | `yes` for a string that the UI shows without a `tr!` call or catalogue entry |
| `review` | Empty, for the reviewer |

A second run keeps a review mark if the file, kind, ID, and text of the string are unchanged. The
script prints the count of dropped marks.

The review marks are `ok` (reviewed, no change), `fixed` (reworded in the review), `not user text`
(a word that a parser compares with, a file-format template, or a debug log), and `finding ID`
(a row of `docs/release/findings.csv`).

## Strings that bypass `tr!`

The script prints each of these strings with the location. In `ticad-ui`, it flags literals in
widget calls and other prose. In `ticad-edit`, the script flags each command
text and label without a catalogue entry. A command title or description needs a `cmd-<id>-title` or `cmd-<id>-desc` key.
The UI looks up a tool title, a tool hint, and a property or section name by a key only
(`tool-<title>`, `tool-hint-<text>`, `prop-<name>-title`, `prop-section-<name>`). The script
flags one without that key, even if the catalogue holds the same English text. The script takes
these from `with_hint`, `.menu`, the functions `title`, `hint`, and `status_hint`, and the
`*presentation` functions of the Properties panel.

The script does not flag the errors and replies of `ticad-edit` or of the engine
crates, because tl and MCP clients read the text of these strings.
The errors and replies of `ticad-edit` are in `ui.csv` with the other strings of that crate, so
the T5.083 reviewer reads them there.

## Limits

The script reads source text and does not compile it. It decides the kind from the enclosing call,
attribute, or `impl` block, so check the source when a kind looks wrong. It can miss a single word
that reaches the user through a variable or a function result, such as an overlay label, a
preference choice, or a name in an array. The list also includes some file-format
tokens, which no user sees. Note each such row in the `review` column.

The script does not read the JavaScript and CSS in the `resources` directories.
