#!/usr/bin/env python3
"""Turn a scripts/perf_release.sh run directory into a pass or fail table (T5.019).

Usage: perf_report.py RUN_DIR [--requirements FILE]

The limits are read from the requirement statements (REQ_UI_281, REQ_UI_253, REQ_UI_293,
REQ_UI_297); a statement that no longer states its limit is an error, never a default. Latency and
frame time are judged by their maximum. A measurement whose guard saw foreign load is `void`, one
whose quiet-machine wait timed out is `not measured`; neither is a pass or a fail.
Exit 0 all pass; 1 any fail; 77 no fail but something void or not measured; 2 unusable input.
"""
import json
import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
PASS, FAIL, VOID, NOT_MEASURED = "pass", "FAIL", "void", "not measured"
CLASSES = ("PointerMove", "Click", "Drag", "Wheel", "Key", "PaletteKeystroke", "PanelEdit", "CommandStart")
CLASS_MAX = re.compile(r"^class-max (\w+) idle_ns (\d+) loaded_ns (\d+)$", re.M)
ROW = re.compile(r"^(drc|zone_fill|connectivity|fab_output)\s+(\d+)\s+([\d.]+)\s+([\d.]+)x\s+\S+\s+(same|DIFFERENT)\s*$")


def limits(path):
    """The limits, from the requirement statements in `path`."""
    def unusable(message):
        print(f"perf_report: {path}: {message}", file=sys.stderr)
        sys.exit(2)

    try:
        text = Path(path).read_text()
    except (OSError, ValueError) as e:
        unusable(e)

    def statement(req, pattern):
        m = re.search(rf"^- ID: {req}\n- Statement: (.*)$", text, re.M)
        found = m and re.search(pattern, m.group(1))
        if not found:
            unusable(f"{req} does not state its limit as expected")
        return [float(g.replace(",", "")) for g in found.groups()]

    statement("REQ_UI_297", r"identical .* whether a stage runs on the GPU or on the CPU")
    board = statement("REQ_UI_253", r"at least ([\d,]+) components, ([\d,]+) track segments and ([\d,]+) layers")
    return {
        "latency_ms": statement("REQ_UI_281", r"within ([\d.]+) milliseconds")[0],
        "fps": statement("REQ_UI_253", r"at ([\d.]+) frames per second or more")[0],
        "board": board,
        "serial": statement("REQ_UI_293", r"serial fraction of at most ([\d.]+) per cent")[0] / 100,
    }


def fields(path):
    """`key value` lines."""
    if not path.is_file():
        return {}
    return dict(line.split(" ", 1) for line in path.read_text().splitlines() if " " in line)


def load_state(directory, exit_code):
    """`None` when the guarded measurement stands, else `void` or `not measured`."""
    try:
        quiet = json.loads((directory / "quiet" / "quiet.json").read_text())
    except (OSError, ValueError):
        # No guard report: the wait timed out, or nothing shows that the run was guarded. A command
        # that failed for another reason is judged on what it left behind.
        return NOT_MEASURED if exit_code in (0, 3) else None
    runs = [a.get("run") or {} for a in quiet.get("attempts", [])]
    status = quiet.get("status")
    if status == "valid":
        return None
    if status == "void" or any(r.get("status") == "void" for r in runs):
        return VOID
    return NOT_MEASURED


def latency_rows(name, report, log, exit_code, lim):
    m = re.search(r"^max_ns (\d+)$", report, re.M)
    what = f"{name}: input latency, maximum"
    limit = f"<= {lim['latency_ms']:g} ms"
    if not m:
        return [(what, "no report", limit, FAIL)]
    ms = int(m.group(1)) / 1e6
    phases = re.search(r"idle max ([\d.]+) ms \| loaded max ([\d.]+) ms", log)
    measured = f"{ms:.6f} ms" + (f" (idle {phases[1]}, loaded {phases[2]})" if phases else "")
    software = "(Software)" in log

    def judged(what, measured, ms):
        if software:
            return (what, measured + ", software renderer", limit, NOT_MEASURED)
        return (what, measured, limit, PASS if ms <= lim["latency_ms"] else FAIL)

    rows = [judged(what, measured, ms)]
    # A log holds several lines per class when several boards were measured: the largest counts.
    classes = {}
    for name_, idle, loaded in CLASS_MAX.findall(log):
        was = classes.get(name_, (0, 0))
        classes[name_] = (max(was[0], int(idle)), max(was[1], int(loaded)))
    for cls in CLASSES:
        row = f"{name}: {cls}, maximum"
        if cls not in classes:
            rows.append((row, "no report", limit, FAIL))
            continue
        idle, loaded = (v / 1e6 for v in classes[cls])
        rows.append(judged(row, f"idle {idle:.3f} ms, loaded {loaded:.3f} ms", max(idle, loaded)))
    # The probe also fails on uncovered input classes, missing load and its UI-thread bound.
    missed = re.search(r"bound missed: (.*)$", log, re.M)
    if exit_code != 0 and missed and FAIL not in [r[3] for r in rows]:
        rows.append((f"{name}: latency probe's own checks", missed[1], "all met", FAIL))
    return rows


def fps_rows(name, report, lim):
    f = dict(line.split(" ", 1) for line in report.splitlines()[1:] if " " in line)
    what = f"{name}: pan and zoom, slowest frame"
    limit = f">= {lim['fps']:g} frames per second"
    try:
        worst = float(f["max_ms"])
        size = [int(f[k]) for k in ("components", "tracks", "layers")]
    except (KeyError, ValueError):
        return [(what, "no report", limit, FAIL)]
    measured = f"{worst:.3f} ms ({1000 / worst if worst else 0:.1f} frames per second)"
    if f.get("kind", "").lower() == "software":
        return [(what, measured + ", software renderer", limit, NOT_MEASURED)]
    if any(have < need for have, need in zip(size, lim["board"])):
        return [(what, measured + ", board below the reference size", limit, NOT_MEASURED)]
    return [(what, measured, limit, PASS if worst * lim["fps"] <= 1000 else FAIL)]


def fit_serial(times):
    """Amdahl serial fraction by least squares, as `ticad bench scale` fits it."""
    t1 = times.get(1)
    points = [(1 - 1 / n, t / t1 - 1 / n) for n, t in times.items() if n > 1] if t1 else []
    sxx = sum(x * x for x, _ in points)
    return sum(x * y for x, y in points) / sxx if sxx else None


def scale_rows(name, report, cores, dry, lim):
    ops = {}
    for line in report.splitlines():
        m = ROW.match(line)
        if m:
            ops.setdefault(m[1], []).append((int(m[2]), float(m[3]), float(m[4]), m[5] == "same"))
    if len(ops) != 4:
        return [(f"{name}: scaling", "no report", "four operations", FAIL)]
    rows = []
    for op, measured in ops.items():
        counts = ",".join(str(r[0]) for r in measured)
        same = all(r[3] for r in measured)
        rows.append((f"{name}: {op} identical at {counts} threads", "same" if same else "DIFFERENT",
                     "identical", PASS if same else FAIL))
        what = f"{name}: {op} serial fraction"
        limit = f"<= {lim['serial']:g}"
        # Counts above the physical cores are not a measure of scaling.
        times = {r[0]: r[1] for r in measured if r[0] <= cores}
        serial = fit_serial(times)
        speedups = ", ".join(f"{r[2]:.2f}x at {r[0]}" for r in measured if r[0] > 1)
        if dry or cores < 4 or serial is None:
            why = "dry run" if dry else f"{cores} physical cores, 4 needed"
            rows.append((what, why, limit, NOT_MEASURED))
        else:
            rows.append((what, f"{serial:.3f} (speed-up {speedups})", limit,
                         PASS if serial <= lim["serial"] else FAIL))
    return rows


def software_adapter(name):
    """As `ticad_gpu::device::kind_of_name` classifies it."""
    return any(s in name.lower() for s in ("llvmpipe", "lavapipe", "swiftshader", "software", "softpipe"))


def gpu_rows(name, log, exit_code, dry):
    what = f"{name}: GPU compute on and off"
    tests = [int(n) for n in re.findall(r"test result: ok\. (\d+) passed", log)]
    compared = re.findall(r"identical: (true|false)", log)
    ran = bool(compared) if name.startswith("gpu-drc.clearance") else sum(tests) > 0
    if exit_code != 0 or not ran or "false" in compared:
        return [(what, f"differs or did not run (exit {exit_code})", "identical", FAIL)]
    adapters = sorted(set(re.findall(r"stage adapter: (.+?)\s*$", log, re.M)))
    hardware = [a for a in adapters if not software_adapter(a)]
    measured = "same"
    # The violation count of each side, so that a comparison of two empty lists shows as one.
    violations = re.search(r"gpu-all \S+ \((\d+)\)", log)
    if violations:
        measured += f", {violations[1]} violations"
    # A dry run only proves that the stages run.
    if dry:
        return [(what, measured, "identical", PASS)]
    if not hardware:
        return [(what, measured + ", no hardware adapter named", "identical", NOT_MEASURED)]
    return [(what, f"{measured} on {', '.join(hardware)}", "identical", PASS)]


def measurement_rows(directory, dry, cores, unguarded, lim):
    name = directory.name
    meta = fields(directory / "meta.txt")
    kind, exit_code = meta.get("kind"), int(meta.get("exit", -1))
    log_path, report_path = directory / "output.log", directory / "report.txt"
    log = log_path.read_text(errors="replace") if log_path.is_file() else ""
    report = report_path.read_text(errors="replace") if report_path.is_file() else ""
    # Exit 3 is "not measured": no result at all, so nothing else is judged.
    state = load_state(directory, exit_code)
    if exit_code == 3:
        return [(f"{name}: {'input latency' if kind == 'latency' else kind}", "-", "-", state or NOT_MEASURED)]
    if kind == "latency":
        rows = latency_rows(name, report, log, exit_code, lim)
    elif kind == "fps":
        rows = fps_rows(name, report, lim)
    elif kind == "scale":
        rows = scale_rows(name, report, cores, dry, lim)
    elif kind == "gpu":
        return gpu_rows(name, log, exit_code, dry)
    else:
        return [(name, "measurement did not finish", "-", NOT_MEASURED)]
    rows = [timing_row(r, state, dry) for r in rows]
    if unguarded and kind in ("latency", "fps"):
        rows = [(w, m + ", GPU load not guarded", limit, result) for w, m, limit, result in rows]
    return rows


def timing_row(row, state, dry):
    """`row` as it stands after the guard's verdict `state` and, on a dry run, without timings."""
    what, measured, limit, _ = row
    # Load can spoil a timing but cannot make two results differ.
    if limit == "identical":
        return row
    if state:
        return (what, measured, limit, state)
    # A dry run judges no timing, but a measurement that left no report or failed the probe's own
    # checks is broken however fast the machine is.
    if not dry or measured == "no report" or limit == "all met":
        return row
    return (what, measured if measured.endswith("dry run") else measured + ", dry run", limit, NOT_MEASURED)


def main(argv):
    requirements = ROOT / "docs/requirements/source/ui.md"
    if len(argv) == 3 and argv[1] == "--requirements":
        requirements, argv = argv[2], argv[:1]
    if len(argv) != 1 or not Path(argv[0]).is_dir():
        print(__doc__, file=sys.stderr)
        return 2
    run = Path(argv[0])
    lim = limits(requirements)
    info = fields(run / "run.txt")
    cores = int(fields(run / "machine.txt").get("physical_cores", 0))
    rows = []
    for directory in sorted(p for p in run.iterdir() if p.is_dir()):
        rows += measurement_rows(
            directory, info.get("dry_run") == "1", cores, info.get("gpu_load") == "unguarded", lim)
    if info.get("complete") != "yes" or not rows:
        rows.append(("run", "did not finish", "-", NOT_MEASURED))
    print("| measurement | measured | limit | result |")
    print("|---|---|---|---|")
    for row in rows:
        print("| " + " | ".join(str(c).replace("|", "/") for c in row) + " |")
    results = {r[3] for r in rows}
    return 1 if FAIL in results else 77 if results - {PASS} else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
