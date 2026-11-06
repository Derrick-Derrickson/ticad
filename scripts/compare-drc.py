#!/usr/bin/env python3
"""Compare ticad's native DRC with KiCad's (corpus/golden/*.drc.json) per violation type."""
import json, subprocess, sys, glob, os
root = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
exe = os.path.join(root, "target/release/examples/drc_json")
KINDS = ["clearance", "shorting_items", "copper_edge_clearance", "track_width", "via_diameter",
         "annular_width", "drill_out_of_range", "hole_to_hole", "unconnected_items"]
tot_k = tot_t = 0
print(f"{'board':<38}" + "".join(f"{k[:10]:>12}" for k in KINDS) + "   ticad ms")
for g in sorted(glob.glob(os.path.join(root, "corpus/golden/*.drc.json"))):
    name = os.path.basename(g)[:-len(".drc.json")]
    pcb = glob.glob(os.path.join(root, "corpus/boards/*", name + ".kicad_pcb"))
    if not pcb: continue
    k = json.load(open(g))
    kc = {}
    for v in k["violations"]:
        kc[v["type"]] = kc.get(v["type"], 0) + 1
    kc["unconnected_items"] = len(k["unconnected_items"])
    t = json.loads(subprocess.run([exe, pcb[0]], capture_output=True, text=True).stdout)
    cells = []
    for kind in KINDS:
        a, b = kc.get(kind, 0), t.get(kind, 0)
        tot_k += a; tot_t += b
        cells.append(f"{a:>5}/{b:<5}" + ("  " if a == b else " *"))
    print(f"{name[:38]:<38}" + "".join(cells) + f"   {t['ms']}")
print("cells are kicad/ticad; * = mismatch")
