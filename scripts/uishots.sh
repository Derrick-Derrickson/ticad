#!/bin/sh
# Screenshots of every screen in the catalogue (T5.018), rendered headlessly on lavapipe.
#
#   scripts/uishots.sh [OUT_DIR] [FILTER]   write <screen>_<theme>_<scale>.png into OUT_DIR
#                                           (default target/uishots), for screen IDs
#                                           containing FILTER
#   scripts/uishots.sh --csv                rewrite docs/release/uig/screens.csv
set -eu
start=$PWD
cd "$(dirname "$0")/.."
root=$PWD

# A scratch configuration directory: the user's preferences must not show in the screenshots.
config=$(mktemp -d)
trap 'rm -rf "$config"' EXIT
export XDG_CONFIG_HOME="$config/config" XDG_STATE_HOME="$config/state" XDG_DATA_HOME="$config/data"
export TICAD_GPU=software

run() {
    cargo test --release -p ticad-ui --test screens -- --nocapture --exact "$@"
}

if [ "${1:-}" = "--csv" ]; then
    TICAD_SCREENS_CSV_OUT="$root/docs/release/uig/screens.csv" run catalogue_screens_csv_is_current
else
    out=${1:-$root/target/uishots}
    case $out in /*) ;; *) out=$start/$out ;; esac
    TICAD_SHOTS_DIR="$out" TICAD_SHOTS_FILTER="${2:-}" run write_screenshots --ignored
fi
