//! T4.001 Shared fabrication model (ARCH_OUT_004, ARCH_CORE_009).

use std::path::{Path, PathBuf};
use std::sync::Arc;
use ticad_fab::fabmodel::{
    FabModel, FabOptions, FeatureShape, LayerFunction, LayerSide,
};
use ticad_fab::framework::{run_outputs, OutputDef, OutputFile, Registry, Settings, Snapshot};
use ticad_fab::gerber_read::read_flashes;
use ticad_fab::variant::NotFittedMode;
use ticad_model::{Board, LayerId, Point};

/// This function returns every corpus board in path order.
fn corpus_boards() -> Vec<(PathBuf, String)> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus/boards");
    let mut v = Vec::new();
    for d in std::fs::read_dir(&root).unwrap() {
        for f in std::fs::read_dir(d.unwrap().path()).unwrap() {
            let p = f.unwrap().path();
            if p.extension().is_some_and(|e| e == "kicad_pcb") {
                let name = p.file_stem().unwrap().to_string_lossy().into_owned();
                v.push((p, name));
            }
        }
    }
    v.sort();
    assert!(!v.is_empty(), "no corpus boards");
    v
}

fn load(path: &Path, name: &str) -> Snapshot {
    let (b, _) = ticad_model::load(path).unwrap();
    Snapshot::new(Arc::new(b), name)
}

fn model(snap: &Snapshot) -> FabModel {
    FabModel::from_snapshot(snap, &FabOptions::default()).unwrap()
}

#[test]
fn fabmodel_is_identical_at_every_thread_count() {
    for (path, name) in corpus_boards() {
        let snap = load(&path, &name);
        let mut reference: Option<FabModel> = None;
        for threads in [1usize, 2, 3, 8, 16] {
            let pool = rayon::ThreadPoolBuilder::new()
                .num_threads(threads)
                .build()
                .unwrap();
            let got = pool.install(|| model(&snap));
            match &reference {
                None => reference = Some(got),
                Some(want) => assert!(want == &got, "{name}: model differs at {threads} threads"),
            }
        }
    }
}

fn generate(snap: &Snapshot, generator: &str, settings: Settings) -> Vec<OutputFile> {
    let def = OutputDef {
        generator: generator.into(),
        settings,
        name: None,
    };
    run_outputs(snap, &Registry::with_defaults(), &[def], None).unwrap()
}

/// Nanometre coordinates, top view (the files have Y up, the model Y down).
fn file_point(x_mm: f64, y_mm: f64) -> (i64, i64) {
    ((x_mm * 1e6).round() as i64, -(y_mm * 1e6).round() as i64)
}

/// Returns the first coordinate of each hit line of an Excellon file.
fn excellon_hits(text: &str) -> Vec<(i64, i64)> {
    text.lines()
        .filter(|l| l.starts_with('X'))
        .map(|l| {
            let l = l.split("G85").next().unwrap();
            let (x, y) = l[1..].split_once('Y').unwrap();
            file_point(x.parse().unwrap(), y.parse().unwrap())
        })
        .collect()
}

#[test]
fn fabmodel_feature_counts_match_gerber_output() {
    for (path, name) in corpus_boards() {
        let snap = load(&path, &name);
        let m = model(&snap);

        let mut s = Settings::new();
        s.set("documentation", toml::Value::Boolean(true));
        let gerbers = generate(&snap, "gerber", s);
        let mut compared = 0;
        for f in &gerbers {
            let stem = f
                .name
                .strip_prefix(&format!("{name}-"))
                .and_then(|n| n.strip_suffix(".gbr"))
                .unwrap_or_else(|| panic!("unexpected Gerber name {}", f.name));
            let text = std::str::from_utf8(&f.bytes).unwrap();
            let regions = text.lines().filter(|l| *l == "G36*").count();
            let mut flashes: Vec<(i64, i64)> = read_flashes(text)
                .iter()
                .map(|g| file_point(g.x_mm, g.y_mm))
                .collect();
            flashes.sort_unstable();

            let layer = m.layers.iter().find(|l| l.name.replace('.', "_") == stem
                || (stem == "F_Silkscreen" && l.layer == LayerId::F_SILKS)
                || (stem == "B_Silkscreen" && l.layer == LayerId::B_SILKS));
            // A Gerber file with no model layer must draw nothing, lines included.
            assert!(
                layer.is_some() || !text.lines().any(|l| l.ends_with("D01*") || l.ends_with("D03*")),
                "{name} {stem}: the model lacks this layer"
            );
            let (mut model_flashes, mut model_regions) = (Vec::new(), 0);
            if let Some(layer) = layer {
                compared += 1;
                for feature in &layer.features {
                    match &feature.shape {
                        FeatureShape::Flash { at, .. } => model_flashes.push((at.x, at.y)),
                        FeatureShape::Region { .. } => model_regions += 1,
                        _ => {}
                    }
                }
            }
            model_flashes.sort_unstable();
            assert_eq!(model_regions, regions, "{name} {stem}: regions");
            assert_eq!(model_flashes, flashes, "{name} {stem}: flashes");
        }
        assert_eq!(compared, m.layers.len(), "{name}: every model layer has a Gerber file");

        let mut hits: Vec<(i64, i64)> = generate(&snap, "excellon", Settings::new())
            .iter()
            .flat_map(|f| excellon_hits(std::str::from_utf8(&f.bytes).unwrap()))
            .collect();
        hits.sort_unstable();
        let mut model_hits: Vec<(i64, i64)> = m
            .drills
            .iter()
            .flat_map(|s| &s.tools)
            .flat_map(|t| &t.hits)
            // Excellon writes a slot from the first end.
            .map(|h| h.slot.map_or(h.at, |(a, _)| a))
            .map(|p| (p.x, p.y))
            .collect();
        model_hits.sort_unstable();
        assert_eq!(model_hits, hits, "{name}: drill hits");
    }
}

const BOARD: &str = r#"(kicad_pcb (version 20240108) (generator "pcbnew")
	(general (thickness 1.6))
	(layers (0 "F.Cu" signal) (31 "B.Cu" signal) (37 "F.SilkS" user) (39 "F.Mask" user) (35 "F.Paste" user) (44 "Edge.Cuts" user))
	(setup (pad_to_mask_clearance 0))
	(net 0 "")
	(net 1 "VCC")
	(net 2 "GND")
	(footprint "Lib:R_0603" (layer "F.Cu") (uuid "11111111-1111-1111-1111-111111111111") (at 10 20)
		(property "Reference" "R10" (at 0 -1.5) (layer "F.SilkS") (uuid "11111111-1111-1111-1111-111111111112"))
		(property "Value" "10k" (at 0 1.5) (layer "F.Fab") (uuid "11111111-1111-1111-1111-111111111113"))
		(attr smd)
		(pad "1" smd rect (at -0.8 0) (size 0.8 0.8) (layers "F.Cu" "F.Paste" "F.Mask") (net 1 "VCC") (pinfunction "A"))
		(pad "2" smd roundrect (at 0.8 0) (size 0.8 0.8) (layers "F.Cu" "F.Paste" "F.Mask") (roundrect_rratio 0.25) (net 2 "GND"))
	)
	(footprint "Lib:J" (layer "F.Cu") (uuid "22222222-2222-2222-2222-222222222221") (at 20 20)
		(property "Reference" "R2" (at 0 -1.5) (layer "F.SilkS") (uuid "22222222-2222-2222-2222-222222222222"))
		(property "Value" "1k" (at 0 1.5) (layer "F.Fab") (uuid "22222222-2222-2222-2222-222222222223"))
		(attr through_hole dnp)
		(pad "1" thru_hole circle (at 0 0) (size 1.6 1.6) (drill 0.8) (layers "*.Cu" "*.Mask") (net 1 "VCC"))
		(pad "" np_thru_hole circle (at 3 0) (size 1.2 1.2) (drill 1.2) (layers "*.Cu" "*.Mask"))
	)
	(segment (start 10 25) (end 15 25) (width 0.25) (layer "F.Cu") (net 1) (uuid "44444444-4444-4444-4444-444444444441"))
	(arc (start 15 25) (mid 16 26) (end 15 27) (width 0.25) (layer "F.Cu") (net 2) (uuid "44444444-4444-4444-4444-444444444442"))
	(via (at 12 22) (size 0.8) (drill 0.4) (layers "F.Cu" "B.Cu") (net 2) (uuid "44444444-4444-4444-4444-444444444443"))
	(gr_circle (center 30 30) (end 32 30) (stroke (width 0.1) (type solid)) (fill no) (layer "Edge.Cuts") (uuid "44444444-4444-4444-4444-444444444444"))
)
"#;

fn board() -> Board {
    let tree = ticad_model::read::parse_parallel(BOARD).unwrap();
    ticad_model::read::from_sexpr(&tree).unwrap()
}

#[test]
fn fabmodel_carries_net_and_component_attributes() {
    let snap = Snapshot::new(Arc::new(board()), "b");
    let m = model(&snap);
    let net = |i: Option<u32>| i.map(|i| m.nets[i as usize].name.as_str());

    let top = &m.layers[0];
    assert_eq!(top.layer, LayerId::F_CU);
    assert_eq!(top.function, LayerFunction::Copper { index: 1, side: LayerSide::Top });

    // Each pad carries net, component, and pin, in top-view nanometres.
    let flash_at = |x: i64, y: i64| {
        top.features
            .iter()
            .find(|f| matches!(&f.shape, FeatureShape::Flash { at, .. } if *at == Point::new(x, y)))
            .unwrap_or_else(|| panic!("no flash at {x},{y}"))
    };
    let pad = flash_at(10_800_000, 20_000_000);
    assert_eq!(net(pad.attrs.net), Some("GND"));
    assert_eq!(pad.attrs.component.as_deref(), Some("R10"));
    assert_eq!(pad.attrs.pin.as_deref(), Some("2"));
    let rect = top
        .features
        .iter()
        .find(|f| matches!(f.shape, FeatureShape::Region { .. }))
        .expect("the rectangular pad");
    assert_eq!(net(rect.attrs.net), Some("VCC"));
    assert_eq!(rect.attrs.pin_function.as_deref(), Some("A"));
    let via = flash_at(12_000_000, 22_000_000);
    assert_eq!((net(via.attrs.net), via.attrs.component.as_deref()), (Some("GND"), None));

    // A track arc stays an arc.
    let line = top
        .features
        .iter()
        .find(|f| matches!(f.shape, FeatureShape::Line { .. }))
        .expect("track segment");
    assert_eq!(net(line.attrs.net), Some("VCC"));
    let arc = top
        .features
        .iter()
        .find(|f| matches!(f.shape, FeatureShape::Arc { .. }))
        .expect("track arc");
    assert_eq!(net(arc.attrs.net), Some("GND"));

    // A circle outline is two arcs on the profile layer.
    let profile = m
        .layers
        .iter()
        .find(|l| l.function == LayerFunction::Profile)
        .unwrap();
    assert_eq!(profile.features.len(), 2);
    assert!(profile
        .features
        .iter()
        .all(|f| matches!(f.shape, FeatureShape::Arc { .. })));

    // The netlist is sorted by net name, with pins in natural order.
    let netlist: Vec<(&str, Vec<String>)> = m
        .nets
        .iter()
        .map(|n| {
            let pins = n.pins.iter().map(|p| format!("{}.{}", p.component, p.pin));
            (n.name.as_str(), pins.collect())
        })
        .collect();
    assert_eq!(
        netlist,
        vec![
            ("GND", vec!["R10.2".to_string()]),
            ("VCC", vec!["R2.1".to_string(), "R10.1".to_string()]),
        ]
    );

    // Placements follow the natural order of references.
    let refs: Vec<&str> = m.components.iter().map(|c| c.reference.as_str()).collect();
    assert_eq!(refs, ["R2", "R10"]);
    let r2 = &m.components[0];
    assert_eq!((r2.fitted, r2.side, r2.at), (false, LayerSide::Top, Point::new(20_000_000, 20_000_000)));
    assert_eq!(r2.footprint, "Lib:J");
    assert_eq!(net(r2.pins[0].net), Some("VCC"));

    // Each drill has plating, a tool, and hole attributes.
    let tools: Vec<_> = m.drills.iter().flat_map(|s| &s.tools).collect();
    let tool = |d: i64| *tools.iter().find(|t| t.finished_size == d).unwrap();
    assert!(!tool(1_200_000).plated);
    assert!(tool(800_000).plated);
    assert_eq!(tool(800_000).hits[0].attrs.component.as_deref(), Some("R2"));
    assert_eq!(net(tool(400_000).hits[0].attrs.net), Some("GND"));

    assert_eq!(m.stack.thickness, snap.board.thickness());

    let omit = FabOptions {
        not_fitted: NotFittedMode::Omit,
        ..FabOptions::default()
    };
    let m = FabModel::from_snapshot(&snap, &omit).unwrap();
    assert_eq!(m.components.len(), 1);

    let unknown = FabOptions {
        variant: Some("nope".into()),
        ..FabOptions::default()
    };
    assert!(FabModel::from_snapshot(&snap, &unknown).is_err());
}

#[test]
fn fabmodel_skips_a_polygon_without_points() {
    let empty = r#"(gr_poly (pts) (stroke (width 0.1) (type solid)) (fill no) (layer "F.SilkS"))"#;
    let text = BOARD.trim_end().strip_suffix(')').unwrap();
    let tree = ticad_model::read::parse_parallel(&format!("{text}{empty})")).unwrap();
    let b = ticad_model::read::from_sexpr(&tree).unwrap();
    assert_eq!(b.graphics.len(), board().graphics.len() + 1, "the reader keeps the polygon");
    let got = model(&Snapshot::new(Arc::new(b), "b"));
    let want = model(&Snapshot::new(Arc::new(board()), "b"));
    assert_eq!(got.layers, want.layers);
}
