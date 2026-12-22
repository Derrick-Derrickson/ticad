# UI design guide conformance

`matrix.csv` in this directory records, for every rule of
`docs/requirements/ui_design_guide.rst` and every screen of the catalogue (`screens.csv`), whether
the screen conforms. `scripts/uig_matrix.py` keeps it.

```sh
python3 scripts/uig_matrix.py          # create the matrix, or add rows for new rules and screens
python3 scripts/uig_matrix.py --check  # exit 1 on any empty or failing cell; writes nothing
```

The script keeps what you have filled in. It drops the rows of a rule or screen that no longer
exists and prints each dropped row that had a status, reason or evidence. Run it after the guide or the catalogue
changes, then review the diff. Rows are ordered by screen, then by rule.

`screens.csv` is written by the screenshot harness (task T5.018). The script takes the first
column as the screen ID and the column whose name contains `task` as the owning review task.
Until the catalogue exists the matrix has one row per rule with an empty screen, which `--check`
rejects.

## Columns

| Column | Filled by | Content |
|---|---|---|
| `rule` | script | `UIG-NNN` |
| `check` | script | the rule's check kind: `review`, `test`, `lint` or `measure`; two are joined by `+` |
| `screen` | script | screen ID from the catalogue |
| `status` | reviewer | `pass`, `fail` or `not applicable` |
| `reason` | reviewer | why the rule does not apply; required for `not applicable` |
| `evidence` | reviewer | the test name, lint, measurement file or screenshot; required for `pass` |
| `task` | script, reviewer | the reviewing task, taken from the catalogue when it names one |

## Findings

A review task fixes what fits its size. It adds each remaining finding to
`docs/release/findings.csv`, one row per finding:

| Column | Content |
|---|---|
| `id` | unique ID of the finding, such as `T5.056-1` |
| `rule_or_area` | the rule (`UIG-NNN`) or the area concerned |
| `screen` | screen ID from the catalogue |
| `finding` | what is wrong |
| `proposed_fix` | how to fix it |
| `status` | `open` or `fixed` |

A finding is `fixed` only after the fix has been checked again. The release gate needs no `open`
row, and a matrix that passes `--check`.
