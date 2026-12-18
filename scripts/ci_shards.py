#!/usr/bin/env python3
"""The workspace test suite split into CI shards that run on separate runners.

  scripts/ci_shards.py run N     run shard N's cargo test commands (libtest output on stdout)
  scripts/ci_shards.py list      print every shard's commands
  scripts/ci_shards.py check     check that the shards cover every workspace package once

Every command is `cargo test --release --features ticad-script/python --no-fail-fast`, as the
single full run was. Shards 1 to 3 name their packages; the last shard is the workspace minus
those, so a new crate is always tested. Balanced on CI timings of 2026-12-16 (about 40 min in
one job): the undo sweep alone took 13.6 min, so its three tests are split over shards 1 and 2
(they take turns inside one process, which no longer matters on separate runners). First run of
this layout (2026-12-16): shards 13, 28, 18 and 17 min with ticad and ticad-fab in shard 2, so
they moved to shard 1.
A package selection must reach ticad-script, or cargo rejects the feature; each named shard
therefore includes a package that depends on it (ticad-testkit, ticad-fab, ticad-script). The
project's own crates then resolve their features as under --workspace; a few additive features of
third-party crates (serde on smallvec and uuid, for example) may differ in shards 1 and 4.
"""
import json
import subprocess
import sys

BASE = ["cargo", "test", "--release", "--features", "ticad-script/python", "--no-fail-fast"]
SEQUENCES = ["req_ui_174_random_sequence_undoes_and_redoes", "req_ui_176_every_command_is_exactly_one_step"]

# shard -> list of (selection args, libtest args)
NAMED = {
    # One command, so one build (a separate `-p ticad -p ticad-fab` resolved third-party features
    # differently and rebuilt for 8 min); the --skip names occur only in ticad-testkit.
    1: [(["-p", "ticad-testkit", "-p", "ticad", "-p", "ticad-fab"], [a for s in SEQUENCES for a in ("--skip", s)])],
    2: [(["-p", "ticad-testkit", "--test", "undo_sweep"], SEQUENCES)],
    3: [(["-p", "ticad-ui", "-p", "ticad-route", "-p", "ticad-script"], [])],
}
LAST = 4


def named_packages():
    pk = []
    for cmds in NAMED.values():
        for sel, _ in cmds:
            pk += [sel[i + 1] for i, a in enumerate(sel) if a == "-p"]
    return sorted(set(pk))


def commands(n):
    if n in NAMED:
        return [BASE + sel + (["--"] + lib if lib else []) for sel, lib in NAMED[n]]
    if n == LAST:
        excl = [a for p in named_packages() for a in ("--exclude", p)]
        return [BASE + ["--workspace"] + excl]
    raise SystemExit(f"no shard {n} (1..{LAST})")


def workspace_packages():
    meta = json.loads(subprocess.run(["cargo", "metadata", "--format-version", "1", "--no-deps"],
                                     capture_output=True, text=True, check=True).stdout)
    return sorted(p["name"] for p in meta["packages"])


def check():
    ws = set(workspace_packages())
    named = set(named_packages())
    missing = named - ws
    if missing:
        raise SystemExit(f"shards name packages not in the workspace: {sorted(missing)}")
    sweep = open("crates/ticad-testkit/tests/undo_sweep.rs").read()
    for name in SEQUENCES:
        if sweep.count(f"fn {name}(") != 1 or sum(sweep.count(o) for o in SEQUENCES if o != name and name in o):
            raise SystemExit(f"{name} must be defined once in undo_sweep.rs (shard 2 runs it, shard 1 skips it)")
    # The last shard tests the rest, so every package is covered by construction; the undo sweep's
    # sequence tests run in shard 2 and are skipped in shard 1, so each test runs once.
    print(f"{len(ws)} packages: {len(named)} in shards 1-{LAST - 1}, {len(ws - named)} in shard {LAST}")


def main():
    cmd = sys.argv[1:2]
    if cmd == ["run"]:
        rc = 0
        for c in commands(int(sys.argv[2])):
            print(f"# {' '.join(c)}", file=sys.stderr, flush=True)
            rc |= subprocess.run(c).returncode  # --no-fail-fast: run every command, fail at the end
        sys.exit(rc)
    if cmd == ["list"]:
        for n in range(1, LAST + 1):
            for c in commands(n):
                print(n, " ".join(c))
        return
    if cmd == ["check"]:
        return check()
    raise SystemExit(__doc__)


if __name__ == "__main__":
    main()
