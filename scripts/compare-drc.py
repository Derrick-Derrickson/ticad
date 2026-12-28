#!/usr/bin/env python3
"""Compare ticad's native DRC with KiCad's (corpus/golden/*.drc.json and fixture boards).

KiCad stops at the first violation per reference item, so raw counts differ by design.
We compare at item level per violation type:
  miss = KiCad violations none of whose items ticad flags (for that type)
  fp   = ticad violations none of whose items KiCad flags (for that type)
"""
import glob
import json
import os
import re
import subprocess
import sys
from collections import Counter

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
EXE = os.path.join(
    os.environ.get("CARGO_TARGET_DIR", os.path.join(ROOT, "target")),
    "release/examples/drc_json",
)
FIXTURES_DIR = os.path.join(ROOT, "crates/ticad-testkit/fixtures/drc")

# Explicit mapping: ticad check ID -> KiCad drc.json violation type(s).
# Every check registered in crates/ticad-drc/src/checks/ appears in CHECK_MAP,
# EXTERNAL_INPUT_CHECKS, or KICAD_LACKS.
CHECK_MAP = {
    "copper_clearance": ["clearance", "tracks_crossing", "shorting_items"],
    "hole_clearance": ["hole_clearance"],
    "hole_to_hole": ["hole_to_hole"],
    "copper_edge_clearance": ["copper_edge_clearance"],
    "silk_edge_clearance": ["silk_edge_clearance"],
    "track_width": ["track_width"],
    "sizes": ["via_diameter"],
    "annular_width": ["annular_width"],
    "drill_out_of_range": ["drill_out_of_range"],
    "starved_thermal": ["starved_thermal"],
    "isolated_copper": ["isolated_copper"],
    "silk_over_copper": ["silk_over_copper"],
    "silk_overlap": ["silk_overlap"],
    "unconnected_items": ["unconnected_items"],
    "track_dangling": ["track_dangling"],
    "via_dangling": ["via_dangling"],
    "solder_mask_bridge": ["solder_mask_bridge"],
    "text_height": ["text_height"],
    "text_thickness": ["text_thickness"],
    "mirrored_text_on_front_layer": ["mirrored_text_on_front_layer"],
    "nonmirrored_text_on_back_layer": ["nonmirrored_text_on_back_layer"],
    "footprint_type_mismatch": ["footprint_type_mismatch"],
    "padstack": ["padstack"],
    "item_on_disabled_layer": ["item_on_disabled_layer"],
    "connection_width": ["connection_width"],
    "text_on_edge_cuts": ["text_on_edge_cuts"],
    "invalid_outline": ["invalid_outline"],
    "unresolved_variable": ["unresolved_variable"],
    "items_not_allowed": ["items_not_allowed"],
    # KiCad reports a footprint in a footprint keep-out, or outside a placement keep-in, as
    # items_not_allowed; ticad reports these two as their own kinds (REQ_BRD_209).
    "component_in_keepout": ["items_not_allowed"],
    "component_outside_keepin": ["items_not_allowed"],
    "copper_sliver": ["copper_sliver"],
    "track_not_centered_on_via": ["track_not_centered_on_via"],
    "track_angle": ["track_angle"],
    "track_segment_length": ["track_segment_length"],
    "overlapping_pads": ["shorting_items"],
    # KiCad 10 reports creepage and physical_clearance .kicad_dru rules under type "clearance".
    "creepage": ["clearance"],
    "physical_clearance": ["clearance"],
}

# Checks that KiCad also has, but that require external footprint libraries or schematic/netlist
# inputs not available in standalone .kicad_pcb comparisons.
EXTERNAL_INPUT_CHECKS = {
    "lib_footprint_mismatch": "requires external .pretty footprint libraries (fp-lib-table)",
    "lib_footprint_issues": "requires external .pretty footprint libraries (fp-lib-table)",
    "schematic_parity": "requires schematic/netlist (--schematic-parity)",
    "footprint_net": "requires schematic/netlist (--schematic-parity)",
}

# Checks that KiCad lacks (ticad-specific or no separate KiCad DRC violation type).
KICAD_LACKS = {
    "assertion": "user assertion rules (ticad-specific rule expressions)",
    "unconnected_pin": "KiCad lacks a standalone unconnected-pin DRC check",
    "aspect_ratio": "KiCad lacks a drill aspect-ratio check",
    "flex_bend_area": "KiCad lacks rigid-flex bend-area DRC checks",
    "flex_coverlay_clearance": "KiCad lacks rigid-flex coverlay clearance DRC checks",
    "flex_stiffener_clearance": "KiCad lacks rigid-flex stiffener clearance DRC checks",
    "flex_bend_track_angle": "KiCad lacks rigid-flex bend track angle DRC checks",
    "mask_web": "KiCad lacks a standalone minimum solder-mask web width check",
    "missing_mask_opening": "KiCad lacks a standalone missing-mask-opening check",
    "missing_paste_opening": "KiCad lacks a standalone missing-paste-opening check",
    "through_hole_paste": "KiCad lacks a standalone through-hole-paste check",
    "routing_layers": "KiCad lacks per-net routing-layers DRC check",
    "vias_under_smd": "KiCad lacks a vias-under-SMD DRC check",
    "smd_entry": "KiCad lacks an SMD pad entry geometry check",
    "smd_fanout": "KiCad lacks an SMD fanout DRC check",
    "assembly_spacing": "KiCad has courtyard clearance only, no assembly spacing matrix",
    "component_outside_board": "KiCad lacks a component-outside-board check",
    "component_over_cutout": "KiCad lacks a component-over-cut-out check",
    "component_outside_room": "KiCad lacks a component-outside-room check",
    "footprint_definition": "KiCad has no such code: footprint defects come under their own codes or only from the footprint editor",
    "via_style": "KiCad lacks a via-style DRC check",
    "via_span": "KiCad lacks a via-span DRC check",
    "microvia_stack": "KiCad lacks a microvia-stack DRC check",
    "same_net_spacing": "KiCad merges same-net clearance into clearance",
    "inter_layer_clearance": "KiCad lacks an inter-layer copper clearance DRC check",
    "zones_intersect": "KiCad checks same-net zone overlaps; ticad REQ_RUL_048 checks different-net same-priority zone overlaps (disjoint by spec)",
}

# Known per-item silkscreen differences, each investigated against KiCad's own geometry:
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
}

# Pinned, investigated per-(kind, board) differences between ticad and KiCad:
# (kind, board) -> (expected_miss, expected_fp, reason).
# Any deviation from (expected_miss, expected_fp) fails the parity check.
DELIBERATE_DIFFERENCES = {
    ("copper_sliver", "drc_parity_sliver"): (
        0, 8,
        "ticad's morphological sliver/notch check flags 8 acute-angle notches at thermal-relief spoke corners around pad 73666b5b in addition to the zone wedge; KiCad only flags the wedge",
    ),
    ("text_height", "CM5_MINIMA_3"): (
        27, 0,
        "parity gap: KiCad enforces .kicad_pro board-setup silk text limits; ticad only reads .kicad_dru rules",
    ),
    ("text_height", "microwave"): (
        8, 0,
        "parity gap: KiCad enforces .kicad_pro board-setup silk text limits; ticad only reads .kicad_dru rules",
    ),
    ("text_height", "tinytapeout-demo"): (
        12, 0,
        "parity gap: KiCad enforces .kicad_pro board-setup silk text limits; ticad only reads .kicad_dru rules",
    ),
    ("text_thickness", "CM5_MINIMA_3"): (
        27, 0,
        "parity gap: KiCad enforces .kicad_pro board-setup silk text limits; ticad only reads .kicad_dru rules",
    ),
    ("text_thickness", "microwave"): (
        8, 0,
        "parity gap: KiCad enforces .kicad_pro board-setup silk text limits; ticad only reads .kicad_dru rules",
    ),
    ("text_thickness", "tinytapeout-demo"): (
        1, 0,
        "parity gap: KiCad enforces .kicad_pro board-setup silk text limits; ticad only reads .kicad_dru rules",
    ),
    ("padstack", "vme-wren"): (
        7, 0,
        "KiCad padstack includes negative-paste-margin-exceeds-pad warnings; ticad checks structural padstack validity",
    ),
    ("connection_width", "multichannel_mixer"): (
        4, 0,
        "parity gap: KiCad checks zone/thermal spoke width against .kicad_pro setup; ticad only reads .kicad_dru rules",
    ),
    ("connection_width", "vme-wren"): (
        193, 0,
        "parity gap: KiCad checks zone/thermal spoke width against .kicad_pro setup; ticad only reads .kicad_dru rules",
    ),
    ("solder_mask_bridge", "CM5_MINIMA_3"): (
        0, 8,
        "ticad flags 4 np_thru_hole mounting-hole pad pairs across F.Mask/B.Mask (8 total); KiCad skips solder_mask_bridge on NPTH pads",
    ),
    ("solder_mask_bridge", "One-Air-Max"): (
        1, 0,
        "parity gap: KiCad reports 1 pad-vs-zone mask bridge (I2C3 pad 6 vs GND zone) that ticad's mask bridge check misses",
    ),
    ("solder_mask_bridge", "RoyalBlue54L-Feather"): (
        0, 1,
        "ticad flags pad vs netless fp_poly copper graphic inside the same footprint; KiCad ignores netless fp_poly",
    ),
    ("solder_mask_bridge", "StickHub"): (
        0, 2,
        "ticad flags oval thru-hole pad vs zone mask opening; KiCad does not",
    ),
    ("solder_mask_bridge", "jetson-agx-thor-baseboard"): (
        0, 12,
        "ticad flags 12 pairs between U30 SMD pads and *.Cu-only thru-hole pads (no *.Mask layer); KiCad skips pads without mask openings",
    ),
    ("solder_mask_bridge", "tinytapeout-demo"): (
        0, 8,
        "ticad flags pad vs netless fp_poly copper graphic inside the same footprint; KiCad ignores netless fp_poly",
    ),
    ("track_dangling", "RoyalBlue54L-NFC-Antenna"): (
        4, 0,
        "parity gap: KiCad flags 4 sub-0.01mm antenna arc segments on F.Cu as dangling; ticad treats endpoints within CONNECTIVITY_EPS_NM as connected",
    ),
    ("track_dangling", "tinytapeout-demo"): (
        1, 1,
        "1 miss (d883db3e-7154-4aed-abb5-af09e5b7b37b on B.Cu) and 1 FP (72958f0b-2c0a-499a-b377-92fa83960fc4) from endpoint connectivity tolerance",
    ),
    ("track_dangling", "vme-wren"): (
        1, 0,
        "1 miss (6f8d8cdd-86a1-495c-90b1-734f9a9541c8 on Top Layer) from endpoint connectivity tolerance",
    ),
    ("via_dangling", "CM5_MINIMA_3"): (
        0, 3,
        "ticad flags 3 single-layer-connected vias (e2e5b0e8, 237baf31, 438e11bc) as dangling; KiCad does not",
    ),
    ("unconnected_items", "multichannel_mixer-unrouted"): (
        1, 0,
        "counts match (148/148); 1 pair differs where KiCad and ticad pick different representative items in the same net island",
    ),
}


def mapped_kinds():
    """Return deduplicated list of mapped KiCad violation types in CHECK_MAP order."""
    seen = set()
    out = []
    for kinds in CHECK_MAP.values():
        for k in kinds:
            if k not in seen:
                seen.add(k)
                out.append(k)
    return out


def ticad_types_for_kind():
    """Map each KiCad violation type to the set of ticad violation types that correspond to it."""
    m = {k: {k} for k in mapped_kinds()}
    for cid, kinds in CHECK_MAP.items():
        for k in kinds:
            m[k].add(cid)
    return m


def check_coverage(exercised):
    """Fail (return 1) if any mapped KiCad violation type has no board exercising it."""
    missing = [k for k in mapped_kinds() if exercised.get(k, 0) == 0]
    if missing:
        print(f"ERROR: mapped DRC types with no board exercising them: {missing}", file=sys.stderr)
        return 1
    return 0


def discover_boards():
    """Return list of (name, pcb_path, golden_path) for corpus and fixture boards."""
    boards = []
    for g in sorted(glob.glob(os.path.join(ROOT, "corpus/golden/*.drc.json"))):
        name = os.path.basename(g)[:-len(".drc.json")]
        pcb = glob.glob(os.path.join(ROOT, "corpus/boards/*", name + ".kicad_pcb"))
        if pcb:
            boards.append((name, pcb[0], g))
    for g in sorted(glob.glob(os.path.join(FIXTURES_DIR, "*.drc.json"))):
        name = os.path.basename(g)[:-len(".drc.json")]
        pcb = os.path.join(FIXTURES_DIR, name + ".kicad_pcb")
        if os.path.isfile(pcb):
            boards.append((name, pcb, g))
    return boards


def main():
    kinds = mapped_kinds()
    ttypes = ticad_types_for_kind()
    boards = discover_boards()
    exercised = {k: 0 for k in kinds}
    tot_miss = tot_fp = tot_k = tot_t = 0
    doc_diffs = 0

    print(f"{'board':<30} {'k/t':>9}  {'miss':>4} {'fp':>4} {'doc':>4}   ms")
    for name, pcb, golden in boards:
        with open(golden) as f:
            k = json.load(f)
        proc = subprocess.run([EXE, pcb], capture_output=True, text=True, check=True)
        t = json.loads(proc.stdout)

        b_k = b_t = b_miss = b_fp = b_doc = 0
        for kind in kinds:
            if kind == "unconnected_items":
                kv = [
                    {i.get("uuid", "") for i in v.get("items", []) if i.get("uuid")}
                    for v in k.get("unconnected_items", [])
                ]
            else:
                kv = [
                    {i.get("uuid", "") for i in v.get("items", []) if i.get("uuid")}
                    for v in k.get("violations", [])
                    if v["type"] == kind
                ]
            tv = [set(v["items"]) for v in t["violations"] if v["type"] in ttypes[kind]]
            kitems = set().union(*kv) if kv else set()
            titems = set().union(*tv) if tv else set()
            # KiCad emits copper_sliver with empty items ([]) and only pos/layer in description; compare counts per layer.
            if kind == "copper_sliver" and kv and all(not s for s in kv):
                k_layers = Counter(
                    m.group(1)
                    for v in k.get("violations", [])
                    if v["type"] == kind
                    and (m := re.search(r"\(([^)]+)\)\s*$", v.get("description", "")))
                )
                t_layers = Counter(
                    v.get("layer", "")
                    for v in t["violations"]
                    if v["type"] in ttypes[kind]
                )
                all_layers = set(k_layers) | set(t_layers)
                miss = sum(max(0, k_layers[l] - t_layers[l]) for l in all_layers)
                fp = sum(max(0, t_layers[l] - k_layers[l]) for l in all_layers)
                matched = any(k_layers[l] > 0 and t_layers[l] > 0 for l in k_layers)
            else:
                miss = sum(1 for s in kv if not (s & titems))
                # KiCad stops reporting a type at ERROR_LIMIT (199): then only misses are meaningful.
                fp = 0 if len(kv) >= 199 else sum(
                    1 for s in tv if not (s & kitems) and not (s & KNOWN.keys())
                )
                matched = bool(kitems & titems)
            b_k += len(kv)
            b_t += len(tv)
            if (miss or fp) and (kind, name) in DELIBERATE_DIFFERENCES:
                exp_miss, exp_fp, _reason = DELIBERATE_DIFFERENCES[(kind, name)]
                if miss == exp_miss and fp == exp_fp:
                    b_doc += miss + fp
                else:
                    b_miss += miss
                    b_fp += fp
            else:
                b_miss += miss
                b_fp += fp
            if kv and tv and matched:
                exercised[kind] += 1

        tot_k += b_k
        tot_t += b_t
        tot_miss += b_miss
        tot_fp += b_fp
        doc_diffs += b_doc
        print(f"{name[:30]:<30} {b_k:>4}/{b_t:<4}  {b_miss:>4} {b_fp:>4} {b_doc:>4} {t['ms']:>5}")

    print(
        f"totals: {tot_k} kicad, {tot_t} ticad, {tot_miss} missed, "
        f"{tot_fp} false positives, {doc_diffs} documented deliberate differences"
    )
    cov_rc = check_coverage(exercised)
    return 1 if (tot_miss or tot_fp or cov_rc) else 0


if __name__ == "__main__":
    sys.exit(main())
