#!/usr/bin/env python3
"""Delete stale build artefacts from Cargo target directories.

Usage: prune_target.py TARGET_DIR [...]

Cargo never removes old builds of a crate. For each TARGET/debug/deps, keep only the
newest artefact set (by mtime) of each crate name and delete older hashes. Also deletes
TARGET/debug/incremental. Safe: anything removed is rebuilt on the next build.
"""
import re
import shutil
import sys
from collections import defaultdict
from pathlib import Path

PAT = re.compile(r"^(.+)-([0-9a-f]{16})(\..*)?$")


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
        newest = max(hashes, key=lambda h: max(f.stat().st_mtime for f in hashes[h]))
        for h, files in hashes.items():
            if h != newest:
                for f in files:
                    freed += f.stat().st_size
                    f.unlink()
    return freed


if __name__ == "__main__":
    total = sum(prune(Path(a)) for a in sys.argv[1:])
    print(f"freed {total / 2**30:.1f} GiB")
