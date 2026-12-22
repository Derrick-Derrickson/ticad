#!/usr/bin/env bash
# Stage the ticad install tree (packaging/layout.toml) into a directory.
#
# usage: scripts/dist.sh [--binary FILE] [--strip] DEST
#
#   DEST           the install prefix to fill; it must not exist or be empty
#   --binary FILE  stage this ticad executable instead of making a release build
#   --strip        strip the staged executable
set -euo pipefail

usage() {
    echo "usage: scripts/dist.sh [--binary FILE] [--strip] DEST" >&2
    exit 2
}

binary=
strip_binary=
dest=
while [ $# -gt 0 ]; do
    case "$1" in
        --binary) [ $# -ge 2 ] || usage; binary=$2; shift 2 ;;
        --strip) strip_binary=1; shift ;;
        -*) usage ;;
        *) [ -z "$dest" ] || usage; dest=$1; shift ;;
    esac
done
[ -n "$dest" ] || usage
if [ -e "$dest" ] && { [ ! -d "$dest" ] || [ -n "$(ls -A "$dest")" ]; }; then
    echo "dist.sh: $dest exists and is not an empty directory" >&2
    exit 1
fi

root=$(cd "$(dirname "$0")/.." && pwd)

if [ -z "$binary" ]; then
    # Source paths are remapped so that the executable does not name the build machine's folders.
    # CARGO_ENCODED_RUSTFLAGS separates flags with 0x1f, so a folder name may hold spaces.
    sep=$'\x1f'
    flags=${CARGO_ENCODED_RUSTFLAGS:-}
    if [ -z "$flags" ]; then
        read -r -d '' -a given <<<"${RUSTFLAGS:-}" || true
        for f in ${given[@]+"${given[@]}"}; do flags+=$f$sep; done
    else
        flags+=$sep
    fi
    flags+=--remap-path-prefix=${CARGO_HOME:-$HOME/.cargo}=/cargo$sep--remap-path-prefix=$root=.
    (cd "$root" && CARGO_ENCODED_RUSTFLAGS="$flags" cargo build --release -p ticad -p ticad-script --features ticad-script/python)
    target=$(cd "$root" && cargo metadata --format-version 1 --no-deps |
        python3 -c 'import json, sys; print(json.load(sys.stdin)["target_directory"])')
    binary=$target/release/ticad
    [ ! -f "$binary.exe" ] || binary=$binary.exe
fi
[ -f "$binary" ] || { echo "dist.sh: no executable at $binary" >&2; exit 1; }

python3 - "$root" "$binary" "$dest" <<'PY'
import fnmatch
import shutil
import sys
import tomllib
from pathlib import Path

root, binary, dest = (Path(a) for a in sys.argv[1:])


def install(source, target, mode):
    target.parent.mkdir(parents=True, exist_ok=True)
    shutil.copyfile(source, target)
    target.chmod(mode)


layout = tomllib.loads((root / "packaging/layout.toml").read_text())
dest.mkdir(parents=True, exist_ok=True)
for entry in layout["entry"]:
    is_binary = entry["source"] == "@binary"
    source = binary if is_binary else root / entry["source"]
    target = dest / entry["dest"]
    is_dir = entry["kind"] == "dir"
    (target if is_dir else target.parent).mkdir(parents=True, exist_ok=True)
    if not (source.is_dir() if is_dir else source.is_file()):
        if entry.get("optional"):
            print(f"dist.sh: {entry['source']} is not there; {entry['dest']} left empty", file=sys.stderr)
            continue
        sys.exit(f"dist.sh: missing {entry['source']}")
    if is_dir:
        for f in sorted(source.rglob("*")):
            if f.is_file() and fnmatch.fnmatch(f.name, entry.get("include", "*")):
                install(f, target / f.relative_to(source), 0o644)
    elif is_binary:
        # Only Windows' suffix is kept: `--binary ticad-0.1.0` still installs as `ticad`.
        suffix = ".exe" if source.suffix.lower() == ".exe" else ""
        install(source, target.with_name(target.name + suffix), 0o755)
    else:
        install(source, target, 0o644)
for d in [dest, *dest.rglob("*")]:
    if d.is_dir():
        d.chmod(0o755)
PY

if [ -n "$strip_binary" ]; then
    strip "$dest"/bin/ticad*
fi
echo "staged: $dest"
