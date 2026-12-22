# Release performance runs

`scripts/perf_release.sh` runs the existing measurements in release builds and writes one dated
directory (UTC) here. `scripts/perf_report.py RUN_DIR` turns it into a table; the script does this
itself and saves it as `report.txt`.

    scripts/perf_release.sh                      # reference board and the largest corpus board
    scripts/perf_release.sh --board FILE ...     # your own boards; the first is the reference
    scripts/perf_release.sh --dry-run            # small board, no quiet limits, no timings reported

Every measurement first waits with `ticad bench wait-quiet`, so a run can take many hours.
`PERF_WAIT_S` sets the longest wait of one measurement (default 39600 seconds). The script stops,
signals and re-prioritises no process. `TICAD` names a `ticad` binary to use instead of building
one; `TICAD_GPU` restricts the GPU measurements to one adapter.

## What is measured

| Directory | Measurement | Limit, from |
|---|---|---|
| `latency-*` | `bench latency --gui`: input latency, idle and with the worker pool saturated | maximum, REQ_UI_281 |
| `fps-*` | `bench fps`: pan and zoom tour of the reference board | slowest frame, REQ_UI_253 |
| `scale-*` | `bench scale` of the reference board at 1, 2, 4 and 8 threads, workers pinned to physical cores | serial fraction and identity, REQ_UI_293 |
| `gpu-*` | each GPU compute stage on and off, results compared | identity, REQ_UI_297 |

The limits are read from `docs/requirements/source/ui.md` each time a report is made. The scaling
limit is REQ_UI_293's serial fraction; the speed-up at each count is printed beside it. On a machine
with fewer than 8 physical cores the counts above its cores are replaced by its core count.

The probe records one maximum for the idle phase and one for the loaded phase, not one per input
class.

## Results

- `pass`, `FAIL`: measured and judged.
- `void`: the guard saw foreign load above the limits in every attempt.
- `not measured`: the quiet-machine wait timed out, or the requirement does not apply (software
  renderer, board below the reference size, fewer than 4 physical cores, dry run).

Neither `void` nor `not measured` counts as a pass. The exit status is 0 (all pass), 1 (a failure)
or 77 (no failure, something void or not measured).

## A run directory

`machine.txt` (CPU, cores, GPUs, driver, kernel), `run.txt`, `report.txt`, and per measurement
`output.log`, `report.txt`, `meta.txt` (exit status) and the load samples before
(`before/quiet.json`), during (`quiet/quiet.json`, not for `gpu-*`) and after (`after/quiet.json`).
