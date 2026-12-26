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

The quiet-machine guard reads GPU load with `nvidia-smi` only, so on a machine without it every
latency and frame-rate measurement waits out its time and is `not measured`. `PERF_GPU_UNGUARDED=1`
drops that requirement: CPU load is still guarded, GPU load is not, and each of those rows says so.

## What is measured

| Directory | Measurement | Limit, from |
|---|---|---|
| `latency-*` | `bench latency --gui`: input latency, idle and with the worker pool saturated | maximum, REQ_UI_281 |
| `fps-*` | `bench fps`: pan and zoom tour of the reference board | slowest frame, REQ_UI_253 |
| `scale-*` | `bench scale` of the reference board at 1, 2, 4 and 8 threads, workers pinned to physical cores | serial fraction (the one `bench scale` prints) and identity, REQ_UI_293 |
| `gpu-*` | each GPU compute stage on and off on each GPU, results compared (DRC clearance on every board) | identity, REQ_UI_297 |

The GPU stages are the `req_gpu_*` tests and the `gpu_drc` example. The script names the adapter to
them in `TICAD_STAGE_GPU` (tests; unset, they use the software adapter) and `TICAD_COMPUTE_GPU`
(example). A comparison that ran on no hardware adapter is `not measured`. These stages have no
timing limit and no load guard.

The limits are read from `docs/requirements/source/ui.md` each time a report is made. The scaling
limit is REQ_UI_293's serial fraction; the speed-up at each count is printed beside it. On a machine
with fewer than 8 physical cores the counts above its cores are replaced by its core count.

The latency probe gives the maximum of each input class (pointer move, click, drag, wheel, key,
palette keystroke, panel edit, command start), idle and loaded, and each class is judged against the
limit. The Escape that closes the overlap chooser after a click counts as a key press.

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
