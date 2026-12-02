#!/usr/bin/env python3
"""Compare ticad's native DRC with KiCad's (corpus/golden/*.drc.json).

KiCad stops at the first violation per reference item, so raw counts differ by design.
We compare at item level per violation type:
  miss = KiCad violations none of whose items ticad flags (for that type)
  fp   = ticad violations none of whose items KiCad flags (for that type)
"""
import json, subprocess, glob, os
root = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
exe = os.path.join(os.environ.get("CARGO_TARGET_DIR", os.path.join(root, "target")), "release/examples/drc_json")
KINDS = ["clearance", "shorting_items", "tracks_crossing", "hole_clearance", "copper_edge_clearance", "track_width", "via_diameter",
         "annular_width", "drill_out_of_range", "hole_to_hole", "starved_thermal", "silk_edge_clearance", "silk_over_copper", "silk_overlap"]
# Known differences, each investigated against KiCad's own geometry (pcbnew Python module):
# silk item uuid -> reason. A ticad finding that involves one of these is not counted.
KNOWN = {
    # Silk circle wholly inside another part's mounting-hole pad: KiCad's ring-vs-disc collide
    # only measures outline to outline.
    "0981ecbb-4e17-4a98-8537-7138e3640830": "silk ring inside a pad (jetson)",
    # Silk arcs on a flipped part vs an Edge.Cuts arc: ticad finds a 0.02 mm overlap, KiCad's
    # arc-arc collide reports > 0.05 mm (not yet understood).
    "0f7959ba-0c1e-45ea-824c-45e2e4a3aaf3": "silk arc vs edge arc (CM5)",
    "a6bc6a5c-f763-4246-90a5-63f3b0f648c6": "silk arc vs edge arc (CM5)",
    # A 0.13 mm-radius silk circle with a 0.25 mm stroke (a dot) next to a pad.
    "17008a0a-6ae0-4d58-9b18-dd4a286a6f1c": "silk dot by a pad (One-Air-Max)",
    # Knockout silk texts on tinytapeout-demo whose KiCad GetEffectiveShape() box is 10-34 um
    # larger than ticad's stroke bbox + pen/2, barely touching an adjacent silk item.
    "09faf4ba-df5a-41e8-98e9-3c268f0ddbfb": "knockout box 'ot6' 28 um margin (tinytapeout-demo)",
    "e549a9d7-c565-43c8-ab74-654f9198a171": "knockout box 'ot4' margin (tinytapeout-demo)",
    "387fb7de-28e8-4821-bbfb-642e463f2fbf": "knockout box 'in7' margin (tinytapeout-demo)",
    "963578f5-bbc4-43b7-9e3d-59467488fd5c": "knockout box 'in0' 10 um overlap with 'in1' (tinytapeout-demo)",
    "36739498-b857-42a5-8412-1a2e3c9541a7": "knockout box 'bi7' margin (tinytapeout-demo)",
    "b635611c-80fb-4662-8a8f-5a81385522bd": "knockout box 'bi3' 34 um margin (tinytapeout-demo)",
}
print(f"{'board':<30}" + "".join(f"{k[:11]:>13}" for k in KINDS) + "   unconn     ms")
tot_miss = tot_fp = tot_k = tot_t = 0
for g in sorted(glob.glob(os.path.join(root, "corpus/golden/*.drc.json"))):
    name = os.path.basename(g)[:-len(".drc.json")]
    pcb = glob.glob(os.path.join(root, "corpus/boards/*", name + ".kicad_pcb"))
    if not pcb: continue
    k = json.load(open(g))
    t = json.loads(subprocess.run([exe, pcb[0]], capture_output=True, text=True).stdout)
    cells = []
    for kind in KINDS:
        kv = [set(i.get("uuid", "") for i in v["items"]) for v in k["violations"] if v["type"] == kind]
        tv = [set(v["items"]) for v in t["violations"] if v["type"] == kind]
        kitems = set().union(*kv) if kv else set()
        titems = set().union(*tv) if tv else set()
        miss = sum(1 for s in kv if not (s & titems) and not (s & KNOWN.keys()))
        # KiCad stops reporting a type at ERROR_LIMIT (199): then only misses are meaningful.
        fp = 0 if len(kv) >= 199 else sum(1 for s in tv if not (s & kitems) and not (s & KNOWN.keys()))
        tot_miss += miss; tot_fp += fp; tot_k += len(kv); tot_t += len(tv)
        cells.append(f"{len(kv):>4}/{len(tv):<4}" + (" ok " if miss == 0 and fp == 0 else f"{miss:>1}m{fp:<2}"[:4]))
    ku = len(k["unconnected_items"]); tu = sum(1 for v in t["violations"] if v["type"] == "unconnected_items")
    print(f"{name[:30]:<30}" + "".join(f"{c:>13}" for c in cells) + f"  {ku:>3}/{tu:<3}{' ' if ku == tu else '*'} {t['ms']:>5}")
print(f"cells: kicad/ticad counts, then 'ok' or <misses>m<false-positives>. totals: {tot_k} kicad, {tot_t} ticad, {tot_miss} missed, {tot_fp} false positives")
import sys
sys.exit(1 if tot_miss or tot_fp else 0)
