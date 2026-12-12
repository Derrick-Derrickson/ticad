//! Synthetic reference-scale board generator (`ticad bench refboard`).
//!
//! Writes a deterministic, clearance-plausible KiCad board of any size: the "largest reference
//! board" the performance checks measure against. The only source of variation is the seed
//! (a splitmix64 generator); the same [`RefSpec`] always gives byte-identical output.
//!
//! Layout, in three bands so nothing of different nets can overlap: components (two-pad 0402
//! parts on a grid, one net per pair plus GND), a via band (GND vias over several drill spans:
//! through, blind and buried), and a track band (short segments on lanes, on signal layers).
//! Every fourth inner layer is a GND plane with a zone inset from the board edge. Through vias
//! on signal nets cross the planes, so a zone fill has real clearance cut-outs to compute; the
//! zones are written unfilled for the fill step to compute.
//!
//! The board model represents at most [`MAX_LAYERS`] copper layers (F.Cu, In1..In30, B.Cu), so
//! the layer count is clamped to that range and the default is the maximum.

use std::fmt::Write as _;
use std::path::Path;

#[derive(Clone, Debug, PartialEq)]
pub struct RefSpec {
    pub components: usize,
    pub tracks: usize,
    pub layers: usize,
    pub seed: u64,
}

impl Default for RefSpec {
    fn default() -> Self {
        RefSpec { components: 20_000, tracks: 200_000, layers: MAX_LAYERS, seed: 1 }
    }
}

/// Most copper layers `ticad_model::LayerId` can represent (F.Cu, In1.Cu..In30.Cu, B.Cu).
pub const MAX_LAYERS: usize = 32;
/// Track width (mm); at or above KiCad's default minimum of 0.2.
const TRACK_W: f64 = 0.2;
/// Zone inset from the board edge (mm); more than the 0.5 edge clearance.
const ZONE_INSET: f64 = 0.6;

impl RefSpec {
    /// The spec as written: layers clamped to 2..=[`MAX_LAYERS`].
    pub fn effective(&self) -> RefSpec {
        RefSpec { layers: self.layers.clamp(2, MAX_LAYERS), ..self.clone() }
    }
}

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n.max(1) as u64) as usize
    }
}

fn layer_def(i: usize, l: usize) -> (usize, String) {
    // KiCad ids: F.Cu 0, B.Cu 2, In<n>.Cu 2+2n.
    if i == 0 {
        (0, "F.Cu".into())
    } else if i == l - 1 {
        (2, "B.Cu".into())
    } else {
        (2 + 2 * i, format!("In{i}.Cu"))
    }
}

fn is_plane(i: usize, l: usize) -> bool {
    l >= 4 && i > 0 && i < l - 1 && i % 4 == 2
}

const EFFECTS: &str = "(effects\n\t\t\t\t(font\n\t\t\t\t\t(size 0.5 0.5)\n\t\t\t\t\t(thickness 0.1)\n\t\t\t\t)\n\t\t\t)";

/// Generate the board file text.
pub fn generate(spec: &RefSpec) -> String {
    let l = spec.layers.clamp(2, MAX_LAYERS);
    let mut rng = Rng(spec.seed);
    let names: Vec<String> = (0..l).map(|i| layer_def(i, l).1).collect();
    let mut sig: Vec<usize> = (0..l).filter(|&i| !is_plane(i, l) && (l <= 2 || (i > 0 && i < l - 1))).collect();
    if sig.is_empty() {
        sig = (0..l).collect();
    }
    let n = spec.components;
    let cols = (((n as f64) * 1.5).sqrt().ceil() as usize).max(1);
    let rows = n.div_ceil(cols).max(1);
    let w = cols as f64 * 3.0 + 2.0;
    let comp_h = rows as f64 * 2.0 + 2.0;
    let nvias = spec.tracks / 20;
    let vias_per_row = (((w - 2.0) / 1.0) as usize).max(1);
    let via_rows = nvias.div_ceil(vias_per_row);
    let via_h = if nvias > 0 { via_rows as f64 + 1.0 } else { 0.0 };
    let slots = (((w - 2.0) / 1.5) as usize).max(1);
    let per_layer = spec.tracks.div_ceil(sig.len());
    let lanes = per_layer.div_ceil(slots);
    let track_h = if spec.tracks > 0 { lanes as f64 * 0.5 + 1.0 } else { 0.0 };
    let h = comp_h + via_h + track_h;
    let via_y0 = comp_h + 0.5;
    let track_y0 = comp_h + via_h + 0.5;

    let nsig_nets = n.div_ceil(2).max(1);
    // Net ids: 1 = GND, 2.. = signal nets "N1".. .
    let net_name = |id: usize| -> String { if id == 1 { "GND".into() } else { format!("N{}", id - 1) } };
    let net_id = |k: usize| k + 2;
    // Pads carry id and name; segments, vias and zones carry the id only.
    let netref = |id: usize| format!("(net {id} \"{}\")", net_name(id));

    let mut o = String::with_capacity(spec.tracks * 150 + n * 700);
    let mut uid = 0u64;
    let mut uuid = |o: &mut String| {
        uid += 1;
        write!(o, "(uuid \"00000000-0000-4000-8000-{:012x}\")", uid).unwrap();
    };
    o.push_str("(kicad_pcb\n\t(version 20241229)\n\t(generator \"ticad-refboard\")\n\t(generator_version \"9.0\")\n");
    o.push_str("\t(general\n\t\t(thickness 1.6)\n\t\t(legacy_teardrops no)\n\t)\n\t(paper \"A0\")\n\t(layers\n");
    for i in 0..l {
        let (id, name) = layer_def(i, l);
        writeln!(o, "\t\t({id} \"{name}\" signal)").unwrap();
    }
    for (id, name) in [
        (9, "F.Adhes"),
        (11, "B.Adhes"),
        (13, "F.Paste"),
        (15, "B.Paste"),
        (5, "F.SilkS"),
        (7, "B.SilkS"),
        (1, "F.Mask"),
        (3, "B.Mask"),
        (17, "Dwgs.User"),
        (19, "Cmts.User"),
        (21, "Eco1.User"),
        (23, "Eco2.User"),
        (25, "Edge.Cuts"),
        (27, "Margin"),
        (31, "F.CrtYd"),
        (29, "B.CrtYd"),
        (35, "F.Fab"),
        (33, "B.Fab"),
    ] {
        writeln!(o, "\t\t({id} \"{name}\" user)").unwrap();
    }
    o.push_str("\t)\n\t(setup\n\t\t(pad_to_mask_clearance 0)\n\t)\n");
    o.push_str("\t(net 0 \"\")\n\t(net 1 \"GND\")\n");
    for k in 0..nsig_nets {
        writeln!(o, "\t(net {} \"{}\")", net_id(k), net_name(net_id(k))).unwrap();
    }

    // Components.
    for i in 0..n {
        let (cx, cy) = (2.0 + (i % cols) as f64 * 3.0, 2.0 + (i / cols) as f64 * 2.0);
        let rot = if rng.below(2) == 0 { 0 } else { 180 };
        let sn = net_id(i / 2);
        o.push_str("\t(footprint \"Refboard:R_0402\"\n\t\t(layer \"F.Cu\")\n\t\t");
        uuid(&mut o);
        write!(o, "\n\t\t(at {cx:.3} {cy:.3} {rot})\n\t\t(property \"Reference\" \"R{}\"\n\t\t\t(at 0 -1 0)\n\t\t\t(layer \"F.SilkS\")\n\t\t\t", i + 1).unwrap();
        uuid(&mut o);
        write!(o, "\n\t\t\t{EFFECTS}\n\t\t)\n\t\t(property \"Value\" \"10k\"\n\t\t\t(at 0 1 0)\n\t\t\t(layer \"F.Fab\")\n\t\t\t").unwrap();
        uuid(&mut o);
        write!(o, "\n\t\t\t{EFFECTS}\n\t\t)\n").unwrap();
        for (p, x, net) in [("1", -0.5, sn), ("2", 0.5, 1)] {
            write!(
                o,
                "\t\t(pad \"{p}\" smd roundrect\n\t\t\t(at {x} 0)\n\t\t\t(size 0.6 0.6)\n\t\t\t(layers \"F.Cu\" \"F.Mask\" \"F.Paste\")\n\t\t\t(roundrect_rratio 0.25)\n\t\t\t{}\n\t\t\t",
                netref(net)
            )
            .unwrap();
            uuid(&mut o);
            o.push_str("\n\t\t)\n");
        }
        o.push_str("\t)\n");
    }

    // Vias over several drill spans (all GND, all in their own band).
    for v in 0..nvias {
        let (a, b) = if l == 2 || rng.below(10) < 4 {
            (0, l - 1)
        } else {
            let a = rng.below(l - 1);
            (a, a + 1 + rng.below(l - 1 - a))
        };
        // Half the through vias carry a signal net, so they cross the planes with clearance.
        let net = if (a, b) == (0, l - 1) && rng.below(2) == 0 { net_id(rng.below(nsig_nets)) } else { 1 };
        let (x, y) = (1.5 + (v % vias_per_row) as f64, via_y0 + (v / vias_per_row) as f64);
        write!(o, "\t(via\n\t\t(at {x:.3} {y:.3})\n\t\t(size 0.6)\n\t\t(drill 0.3)\n\t\t(layers \"{}\" \"{}\")\n\t\t(net {net})\n\t\t", names[a], names[b]).unwrap();
        uuid(&mut o);
        o.push_str("\n\t)\n");
    }

    // Track segments on lanes of the signal layers.
    for k in 0..spec.tracks {
        let layer = &names[sig[k % sig.len()]];
        let local = k / sig.len();
        let (lane, slot) = (local / slots, local % slots);
        let x0 = 1.0 + slot as f64 * 1.5;
        let len = 0.5 + rng.below(6) as f64 * 0.1;
        let y = track_y0 + lane as f64 * 0.5;
        let net = net_id(rng.below(nsig_nets));
        write!(o, "\t(segment\n\t\t(start {x0:.3} {y:.3})\n\t\t(end {:.3} {y:.3})\n\t\t(width {TRACK_W})\n\t\t(layer \"{layer}\")\n\t\t(net {net})\n\t\t", x0 + len).unwrap();
        uuid(&mut o);
        o.push_str("\n\t)\n");
    }

    // Zones: GND on every plane layer (whole board); with no plane layer, one on the bottom
    // layer over the component band.
    let planes: Vec<(usize, f64)> = (0..l).filter(|&i| is_plane(i, l)).map(|i| (i, h)).collect();
    let zone_layers = if planes.is_empty() { vec![(l - 1, comp_h)] } else { planes };
    for (i, zh) in zone_layers {
        let name = &names[i];
        let m = ZONE_INSET;
        let pts = format!("(xy {m} {m}) (xy {:.3} {m}) (xy {:.3} {:.3}) (xy {m} {:.3})", w - m, w - m, zh - m, zh - m);
        write!(o, "\t(zone\n\t\t(net 1)\n\t\t(net_name \"GND\")\n\t\t(layer \"{name}\")\n\t\t").unwrap();
        uuid(&mut o);
        write!(
            o,
            "\n\t\t(hatch edge 0.5)\n\t\t(connect_pads\n\t\t\t(clearance 0.2)\n\t\t)\n\t\t(min_thickness 0.2)\n\t\t(fill yes\n\t\t\t(thermal_gap 0.3)\n\t\t\t(thermal_bridge_width 0.3)\n\t\t)\n\t\t(polygon\n\t\t\t(pts\n\t\t\t\t{pts}\n\t\t\t)\n\t\t)\n\t)\n"
        )
        .unwrap();
    }

    write!(o, "\t(gr_rect\n\t\t(start 0 0)\n\t\t(end {w:.3} {h:.3})\n\t\t(stroke\n\t\t\t(width 0.1)\n\t\t\t(type default)\n\t\t)\n\t\t(fill no)\n\t\t(layer \"Edge.Cuts\")\n\t\t").unwrap();
    uuid(&mut o);
    o.push_str("\n\t)\n)\n");
    o
}

/// Generate and write the board to `path`.
pub fn write(spec: &RefSpec, path: &Path) -> std::io::Result<()> {
    std::fs::write(path, generate(spec))
}
