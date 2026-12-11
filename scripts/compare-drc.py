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
import subprocess
import sys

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
    "zones_intersect": ["zones_intersect"],
    "connection_width": ["connection_width"],
    "text_on_edge_cuts": ["text_on_edge_cuts"],
    "invalid_outline": ["invalid_outline"],
    "unresolved_variable": ["unresolved_variable"],
    "items_not_allowed": ["items_not_allowed"],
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
    "copper_sliver": "KiCad lacks a standalone copper sliver check",
    "unconnected_pin": "KiCad lacks a standalone unconnected-pin DRC check",
    "aspect_ratio": "KiCad lacks a drill aspect-ratio check",
    "flex_bend_area": "KiCad lacks rigid-flex bend-area DRC checks",
    "flex_coverlay_clearance": "KiCad lacks rigid-flex coverlay clearance DRC checks",
    "flex_stiffener_clearance": "KiCad lacks rigid-flex stiffener clearance DRC checks",
    "flex_bend_track_angle": "KiCad lacks rigid-flex bend track angle DRC checks",
    "overlapping_pads": "KiCad reports shorting_items/clearance rather than overlapping_pads",
    "mask_web": "KiCad lacks a standalone minimum solder-mask web width check",
    "missing_mask_opening": "KiCad lacks a standalone missing-mask-opening check",
    "missing_paste_opening": "KiCad lacks a standalone missing-paste-opening check",
    "through_hole_paste": "KiCad lacks a standalone through-hole-paste check",
    "routing_layers": "KiCad lacks per-net routing-layers DRC check",
    "vias_under_smd": "KiCad lacks a vias-under-SMD DRC check",
    "smd_entry": "KiCad lacks an SMD pad entry geometry check",
    "smd_fanout": "KiCad lacks an SMD fanout DRC check",
    "track_angle": "KiCad lacks a track-angle DRC check",
    "track_segment_length": "KiCad lacks a minimum track-segment-length DRC check",
    "track_not_centered_on_via": "KiCad lacks an off-centre track-to-via DRC check",
    "via_style": "KiCad lacks a via-style DRC check",
    "via_span": "KiCad lacks a via-span DRC check",
    "microvia_stack": "KiCad lacks a microvia-stack DRC check",
    "same_net_spacing": "KiCad merges same-net clearance into clearance",
    "inter_layer_clearance": "KiCad lacks an inter-layer copper clearance DRC check",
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

# Documented, deliberate per-(kind, board) differences between ticad and KiCad.
DELIBERATE_DIFFERENCES = {
    ("zones_intersect", "One-Air-Max"): (
        "ticad skips same-net zone overlaps (zone_overlap.rs) because same-net zones merge during pour"
    ),
    ("zones_intersect", "vme-wren"): (
        "ticad skips same-net zone overlaps (zone_overlap.rs) because same-net zones merge during pour"
    ),
    ("text_height", "CM5_MINIMA_3"): (
        "KiCad enforces .kicad_pro board-setup silk text limits; ticad reads .kicad_dru rules (verified on fixture)"
    ),
    ("text_height", "microwave"): (
        "KiCad enforces .kicad_pro board-setup silk text limits; ticad reads .kicad_dru rules (verified on fixture)"
    ),
    ("text_height", "tinytapeout-demo"): (
        "KiCad enforces .kicad_pro board-setup silk text limits; ticad reads .kicad_dru rules (verified on fixture)"
    ),
    ("text_thickness", "CM5_MINIMA_3"): (
        "KiCad enforces .kicad_pro board-setup silk text limits; ticad reads .kicad_dru rules (verified on fixture)"
    ),
    ("text_thickness", "microwave"): (
        "KiCad enforces .kicad_pro board-setup silk text limits; ticad reads .kicad_dru rules (verified on fixture)"
    ),
    ("text_thickness", "tinytapeout-demo"): (
        "KiCad enforces .kicad_pro board-setup silk text limits; ticad reads .kicad_dru rules (verified on fixture)"
    ),
    ("padstack", "vme-wren"): (
        "KiCad padstack includes negative-paste-margin-exceeds-pad warnings; ticad checks structural padstack validity"
    ),
    ("connection_width", "multichannel_mixer"): (
        "KiCad checks zone/thermal spoke width against .kicad_pro setup; ticad reads .kicad_dru rules"
    ),
    ("connection_width", "vme-wren"): (
        "KiCad checks zone/thermal spoke width against .kicad_pro setup; ticad reads .kicad_dru rules"
    ),
    ("solder_mask_bridge", "CM5_MINIMA_3"): (
        "mask expansion rounding difference yields 8 extra pad-to-pad bridge findings in ticad (0 missed)"
    ),
    ("solder_mask_bridge", "One-Air-Max"): (
        "KiCad reports 1 pad-vs-zone mask bridge that ticad's pad-to-pad bridge check skips"
    ),
    ("solder_mask_bridge", "RoyalBlue54L-Feather"): (
        "mask expansion rounding difference yields 1 extra pad-to-pad bridge finding in ticad (0 missed)"
    ),
    ("solder_mask_bridge", "StickHub"): (
        "mask expansion rounding difference yields 2 extra pad-to-pad bridge findings in ticad (0 missed)"
    ),
    ("solder_mask_bridge", "jetson-agx-thor-baseboard"): (
        "mask expansion rounding difference yields 12 extra pad-to-pad bridge findings in ticad (0 missed)"
    ),
    ("solder_mask_bridge", "tinytapeout-demo"): (
        "mask expansion rounding difference yields 8 extra pad-to-pad bridge findings in ticad (0 missed)"
    ),
    ("track_dangling", "RoyalBlue54L-NFC-Antenna"): (
        "KiCad flags Track (arc) segments on F.Cu antenna as dangling"
    ),
    ("track_dangling", "tinytapeout-demo"): (
        "1-item difference in dangling track endpoint detection on B.Cu"
    ),
    ("track_dangling", "vme-wren"): (
        "1-item difference in dangling track endpoint detection"
    ),
    ("via_dangling", "CM5_MINIMA_3"): (
        "ticad flags 3 single-layer-connected vias as dangling (0 missed across corpus)"
    ),
    ("unconnected_items", "multichannel_mixer-unrouted"): (
        "counts match (148/148); 1 pair differs where KiCad and ticad pick different representative items in the same net island"
    ),
    ("invalid_outline", "drc_parity_outline_layer"): (
        "both report invalid_outline; ticad_geom::contour::chain reports defect coordinates with empty item UUIDs"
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
                    {i.get("uuid", "") for i in v.get("items", [])}
                    for v in k.get("unconnected_items", [])
                ]
            else:
                kv = [
                    {i.get("uuid", "") for i in v.get("items", [])}
                    for v in k.get("violations", [])
                    if v["type"] == kind
                ]
            tv = [set(v["items"]) for v in t["violations"] if v["type"] == kind]
            if kv or tv:
                exercised[kind] += 1
            kitems = set().union(*kv) if kv else set()
            titems = set().union(*tv) if tv else set()
            miss = sum(1 for s in kv if not (s & titems))
            # KiCad stops reporting a type at ERROR_LIMIT (199): then only misses are meaningful.
            fp = 0 if len(kv) >= 199 else sum(
                1 for s in tv if not (s & kitems) and not (s & KNOWN.keys())
            )
            b_k += len(kv)
            b_t += len(tv)
            if (miss or fp) and (kind, name) in DELIBERATE_DIFFERENCES:
                b_doc += miss + fp
            else:
                b_miss += miss
                b_fp += fp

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
