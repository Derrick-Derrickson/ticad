#!/usr/bin/env python3
"""Delete stale build artefacts from Cargo target directories.

Usage: prune_target.py [--tmp] TARGET_DIR [...]

--tmp also deletes this user's ticad test leftovers in the system temp directory
(names starting "ticad") older than two hours; /tmp is a small RAM disk here.

Cargo never removes old builds of a crate. For each TARGET/debug/deps, keep only the
newest artefact set (by mtime) of each crate name, plus any built in the last 90 minutes,
and delete older hashes. Also deletes
TARGET/debug/incremental. Safe: anything removed is rebuilt on the next build.
"""
import re
import shutil
import time
import sys
from collections import defaultdict
from pathlib import Path

PAT = re.compile(r"^(.+)-([0-9a-f]{16})(\..*)?$")


KEEP_MINUTES = 90
RECENT = time.time() - KEEP_MINUTES * 60


def prune(target: Path) -> int:
    freed = 0
    inc = target / "debug" / "incremental"
    if inc.is_dir():
        freed += sum(f.stat().st_size for f in inc.rglob("*") if f.is_file())
        shutil.rmtree(inc)
    deps = target / "debug" / "deps"
    if not deps.is_dir():
        return freed
    groups = defaultdict(lambda: defaultdict(list))  # name -> hash -> files
    for f in deps.iterdir():
        m = PAT.match(f.name)
        if m and f.is_file():
            groups[m.group(1)][m.group(2)].append(f)
    for hashes in groups.values():
        if len(hashes) < 2:
            continue
        age = {h: max(f.stat().st_mtime for f in files) for h, files in hashes.items()}
        newest = max(age, key=age.get)
        for h, files in hashes.items():
            # A workspace can need two builds of one crate at once (different features or
            # profiles); anything built recently is kept so that live builds do not churn.
            if h != newest and age[h] < RECENT:
                for f in files:
                    freed += f.stat().st_size
                    f.unlink()
                # Without its artefacts, cargo must not think this build is still fresh.
                for fp in (target / "debug" / ".fingerprint").glob(f"*-{h}"):
                    shutil.rmtree(fp, ignore_errors=True)
    return freed


def prune_tmp() -> int:
    import os
    import tempfile
    import time
    freed, cutoff, uid = 0, time.time() - 2 * 3600, os.getuid()
    for p in Path(tempfile.gettempdir()).glob("ticad*"):
        try:
            st = p.lstat()
            if st.st_uid != uid or st.st_mtime > cutoff:
                continue
            if p.is_dir() and not p.is_symlink():
                freed += sum(f.stat().st_size for f in p.rglob("*") if f.is_file() and not f.is_symlink())
                shutil.rmtree(p, ignore_errors=True)
            else:
                freed += st.st_size
                p.unlink()
        except OSError:
            pass
    return freed


if __name__ == "__main__":
    args = sys.argv[1:]
    total = 0
    if args[:1] == ["--tmp"]:
        total += prune_tmp()
        args = args[1:]
    total += sum(prune(Path(a)) for a in args)
    print(f"freed {total / 2**30:.1f} GiB")
