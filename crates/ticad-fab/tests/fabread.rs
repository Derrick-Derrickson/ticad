//! These are the acceptance tests for T4.023, the fabrication data readers (ARCH_OUT_010).
//!
//! The KiCad samples follow the format of files written by `kicad-cli`.
//! A developer with KiCad installed also gets a check against live `kicad-cli` output.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use ticad_fab::excellon_read::{self, RouteSegment, Units, Zeros};
use ticad_fab::framework::{run_outputs, OutputDef, Registry, Settings, Snapshot};
use ticad_fab::gerber_read::{self, ApertureShape, FabLayer, ObjectShape, Polarity, PrimitiveShape};
use ticad_fab::jobfile_read;
use ticad_model::{Board, Point};

const X1_LEGACY: &str = "G04 #@! TF.GenerationSoftware,KiCad,Pcbnew,10.0.9*
G04 #@! TF.FileFunction,Copper,L1,Top*
G04 #@! TF.FilePolarity,Positive*
%FSLAX24Y24*%
%MOIN*%
G04 100% legacy commands follow*
%IPPOS*%
%LNTOP*%
%OFA0B0*%
G70*
G90*
G01*
G04 APERTURE LIST*
%ADD10C,0.010000*%
%ADD11R,0.060000X0.040000*%
%ADD12O,0.060000X0.040000*%
G04 APERTURE END LIST*
G54D10*
G04 #@! TO.N,GND*
X10000Y20000D02*
X15000D01*
Y25000*
G04 #@! TD*
G54D11*
X5000Y-5000D03*
G74*
D10*
G03X20000Y0D02*
X10000Y10000I10000J0D01*
G75*
G54D12*
X30000Y30000D03*
M02*
";

const X2_KICAD: &str = "%TF.GenerationSoftware,KiCad,Pcbnew,10.0.9*%
%TF.CreationDate,2026-01-01T00:00:00+00:00*%
%TF.ProjectId,demo,64656d6f-2e6b-4696-9361-645f70636258,rev?*%
%TF.SameCoordinates,Original*%
%TF.FileFunction,Copper,L1,Top*%
%TF.FilePolarity,Positive*%
%FSLAX46Y46*%
G04 Gerber Fmt 4.6, Leading zero omitted, Abs format (unit mm)*
G04 Created by KiCad (PCBNEW 10.0.9) date 2026-01-01 00:00:00*
%MOMM*%
%LPD*%
G01*
G04 APERTURE LIST*
G04 Aperture macros list*
%AMRoundRect*
0 Rectangle with rounded corners*
0 $1 Rounding radius*
0 $2 $3 $4 $5 $6 $7 $8 $9 X,Y pos of 4 corners*
0 Add a 4 corners polygon primitive as box body*
4,1,4,$2,$3,$4,$5,$6,$7,$8,$9,$2,$3,0*
0 Add four circle primitives for the rounded corners*
1,1,$1+$1,$2,$3*
1,1,$1+$1,$4,$5*
1,1,$1+$1,$6,$7*
1,1,$1+$1,$8,$9*
0 Add four rect primitives between the rounded corners*
20,1,$1+$1,$2,$3,$4,$5,0*
20,1,$1+$1,$4,$5,$6,$7,0*
20,1,$1+$1,$6,$7,$8,$9,0*
20,1,$1+$1,$8,$9,$2,$3,0*%
G04 Aperture macros list end*
%TA.AperFunction,SMDPad,CuDef*%
%ADD10RoundRect,0.250000X-0.250000X-0.450000X0.250000X-0.450000X0.250000X0.450000X-0.250000X0.450000X0*%
%TD*%
%TA.AperFunction,Conductor*%
%ADD11C,0.200000*%
%TD*%
%TA.AperFunction,ViaPad*%
%ADD12C,0.600000*%
%TD*%
G04 APERTURE END LIST*
D10*
%TO.P,R1,1*%
%TO.N,/SIG\\u002CA*%
X100000000Y-50000000D03*
%TO.P,R1,2,Pin_2*%
%TO.N,GND*%
X102000000Y-50000000D03*
D11*
%TO.P,R1,1*%
%TD.P*%
%TO.N,/SIG*%
X100000000Y-50000000D02*
X101000000Y-50000000D01*
G75*
G02*
X102000000Y-51000000I0J-1000000D01*
G01*
D12*
X101000000Y-50000000D03*
%TD*%
%TO.N,GND*%
%TA.AperFunction,Conductor*%
G36*
X90000000Y-40000000D02*
X95000000Y-40000000D01*
X95000000Y-45000000D01*
X90000000Y-40000000D01*
G37*
%TD*%
%LPC*%
D12*
X92000000Y-41000000D03*
M02*
";

const X3_KICAD: &str = "%TF.GenerationSoftware,KiCad,Pcbnew,10.0.9*%
%TF.FileFunction,Component,L1,Top*%
%TF.FilePolarity,Positive*%
%FSLAX46Y46*%
%MOMM*%
%LPD*%
G01*
%TA.AperFunction,ComponentMain*%
%ADD10C,0.300000*%
%TD*%
%TA.AperFunction,ComponentOutline,Courtyard*%
%ADD11C,0.100000*%
%TD*%
%TA.AperFunction,ComponentPin*%
%ADD12P,0.360000X4X0.0*%
%TD*%
D10*
%TO.C,R1*%
%TO.CFtp,R_0603_1608Metric*%
%TO.CVal,10k*%
%TO.CLbN,Resistor_SMD*%
%TO.CMnt,SMD*%
%TO.CRot,90*%
X100000000Y-50000000D03*
D11*
X99000000Y-49000000D02*
X101000000Y-49000000D01*
D12*
%TO.P,R1,1*%
X99175000Y-50000000D03*
%TD*%
M02*
";

const DRILL_KICAD: &str = "M48
; DRILL file {KiCad 10.0.9} date 2026-01-01T00:00:00+0000
; FORMAT={-:-/ absolute / metric / decimal}
; #@! TF.CreationDate,2026-01-01T00:00:00+00:00
; #@! TF.GenerationSoftware,Kicad,Pcbnew,10.0.9
; #@! TF.FileFunction,MixedPlating,1,2
FMAT,2
METRIC
; #@! TA.AperFunction,Plated,PTH,ViaDrill
T1C0.300
; #@! TA.AperFunction,Plated,PTH,ComponentDrill
T2C1.000
%
G90
G05
T1
X100.0Y-50.0
X101.5Y-50.0
T2
X110.0Y-60.0G85X112.0Y-60.0
G00X120.0Y-60.0
M15
G01X122.0Y-60.0
G03X123.0Y-61.0A1.0
M16
G05
X130.0Y-60.0
M30
";

const JOB_KICAD: &str = r#"{
  "Header": {"GenerationSoftware": {"Vendor": "KiCad", "Application": "Pcbnew", "Version": "10.0.9"}},
  "GeneralSpecs": {"Size": {"X": 50.0, "Y": 30.0}, "LayerNumber": 2, "BoardThickness": 1.6, "Finish": "None"},
  "FilesAttributes": [
    {"Path": "demo-B_Cu.gbr", "FileFunction": "Copper,L2,Bot", "FilePolarity": "Positive"},
    {"Path": "demo-Edge_Cuts.gbr", "FileFunction": "Profile,NP", "FilePolarity": "Positive"},
    {"Path": "demo-F_Silkscreen.gbr", "FileFunction": "Legend,Top", "FilePolarity": "Positive"},
    {"Path": "demo-F_Cu.gbr", "FileFunction": "Copper,L1,Top", "FilePolarity": "Positive"},
    {"Path": "demo-F_Mask.gbr", "FileFunction": "SolderMask,Top", "FilePolarity": "Negative"},
    {"Path": "demo-B_Mask.gbr", "FileFunction": "Soldermask,Bot", "FilePolarity": "Negative"}
  ],
  "MaterialStackup": [
    {"Type": "Copper", "Name": "F.Cu", "Thickness": 0.035},
    {"Type": "Dielectric", "Name": "F.Cu/B.Cu", "Thickness": 1.51, "Material": "FR4",
     "DielectricConstant": 4.5, "LossTangent": 0.02},
    {"Type": "Copper", "Name": "B.Cu", "Thickness": 0.035}
  ]
}"#;

/// This sample covers every feature of the previous rasteriser.
const RASTER_SAMPLE: &str = "%TF.FileFunction,Copper,L1,Top*%
%FSLAX46Y46*%
%MOMM*%
%AMMIX*
1,1,1.0,0,0*
4,1,4,-1,-0.25,1,-0.25,1,0.25,-1,0.25,-1,-0.25,0*
20,1,0.3,0,-1,0,1,0*
21,1,0.5,0.5,1,1,0*%
%ADD10C,0.4*%
%ADD11R,1.5X1.0*%
%ADD12O,2.0X1.0*%
%ADD13MIX*%
%ADD14O,1.0X2.0*%
%LPD*%
G01*
G75*
D10*
X1000000Y1000000D02*
X8000000Y1000000D01*
X8000000Y6000000D01*
G02*
X10000000Y8000000I2000000J0D01*
G03*
X10000000Y8000000I1000000J0D01*
G01*
D11*
X3000000Y4000000D03*
D12*
X6000000Y4000000D03*
D14*
X6000000Y8000000D03*
D13*
X3000000Y8000000D03*
G36*
X12000000Y1000000D02*
X18000000Y1000000D01*
G03*
X18000000Y7000000I0J3000000D01*
G01*
X12000000Y7000000D01*
X12000000Y1000000D01*
G37*
%LPC*%
D10*
X12000000Y4000000D02*
X19000000Y4000000D01*
X15000000Y2500000D03*
%LPD*%
X15000000Y5500000D03*
M02*
";

fn mm(x: f64, y: f64) -> Point {
    Point::new((x * 1e6).round() as i64, (y * 1e6).round() as i64)
}

fn clean(layer: &FabLayer, what: &str) {
    assert!(layer.diagnostics.is_empty(), "{what}: {:?}", layer.diagnostics);
}

fn values(v: Option<&[String]>) -> Vec<&str> {
    v.unwrap_or_default().iter().map(String::as_str).collect()
}

fn corpus_boards() -> Vec<PathBuf> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus/boards");
    let mut boards = Vec::new();
    let mut dirs = vec![root];
    while let Some(dir) = dirs.pop() {
        for entry in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
            let path = entry.path();
            if path.is_dir() {
                dirs.push(path);
            } else if path.extension().is_some_and(|e| e == "kicad_pcb") {
                boards.push(path);
            }
        }
    }
    boards.sort();
    boards
}

fn generate(board: &Board, name: &str, generators: &[(&str, Settings)]) -> Vec<(String, String)> {
    let snap = Snapshot::new(Arc::new(board.clone()), name.to_string());
    let defs: Vec<OutputDef> = generators
        .iter()
        .map(|(g, settings)| OutputDef { generator: g.to_string(), settings: settings.clone(), name: None })
        .collect();
    run_outputs(&snap, &Registry::with_defaults(), &defs, None)
        .expect("run outputs")
        .into_iter()
        .map(|f| (f.name, String::from_utf8(f.bytes).expect("utf-8 output")))
        .collect()
}

/// This function counts apertures, draws, flashes, and regions in the text of a ticad Gerber file.
fn written_gerber_counts(text: &str) -> [usize; 4] {
    let (mut apertures, mut draws, mut flashes, mut regions) = (0, 0, 0, 0);
    let mut in_region = false;
    for line in text.lines() {
        if line.starts_with("%ADD") {
            apertures += 1;
        } else if line == "G36*" {
            in_region = true;
            regions += 1;
        } else if line == "G37*" {
            in_region = false;
        } else if line.starts_with('X') && line.ends_with("D01*") && !in_region {
            draws += 1;
        } else if line.starts_with('X') && line.ends_with("D03*") {
            flashes += 1;
        }
    }
    [apertures, draws, flashes, regions]
}

fn parsed_gerber_counts(layer: &FabLayer) -> [usize; 4] {
    let count = |f: fn(&ObjectShape) -> bool| layer.objects.iter().filter(|o| f(&o.shape)).count();
    [
        layer.apertures.len(),
        count(|s| matches!(s, ObjectShape::Draw { .. } | ObjectShape::Arc { .. })),
        count(|s| matches!(s, ObjectShape::Flash { .. })),
        count(|s| matches!(s, ObjectShape::Region { .. })),
    ]
}

#[test]
fn fabread_parses_own_output_for_every_corpus_board() {
    if std::env::var_os("TICAD_NO_CORPUS").is_some() {
        return;
    }
    let boards = corpus_boards();
    assert!(!boards.is_empty(), "no corpus boards");
    let mut net_attributes = Settings::new();
    net_attributes.set("net_attributes", toml::Value::Boolean(true));
    let (mut gerbers, mut drills) = (0, 0);
    for path in boards {
        let name = path.file_stem().unwrap().to_string_lossy().into_owned();
        let (board, _) = ticad_model::load(&path).expect("load corpus board");
        let files = generate(
            &board,
            &name,
            &[
                ("gerber", net_attributes.clone()),
                ("gerber_drill", Settings::new()),
                ("gerber_x3", Settings::new()),
                ("excellon", Settings::new()),
                ("gerber_job", Settings::new()),
            ],
        );
        for (file, text) in &files {
            if file.ends_with(".gbr") {
                gerbers += 1;
                let layer = gerber_read::parse(text);
                clean(&layer, file);
                assert_eq!(parsed_gerber_counts(&layer), written_gerber_counts(text), "{name}: {file}");
                assert!(layer.file_function().is_some(), "{name}: {file}");
            } else if file.ends_with(".drl") {
                drills += 1;
                let drill = excellon_read::parse(text);
                assert!(drill.diagnostics.is_empty(), "{file}: {:?}", drill.diagnostics);
                let body = text.split_once("\n%\n").expect("header end").1;
                let holes = body.lines().filter(|l| l.starts_with('X') && !l.contains("G85")).count();
                let slots = body.lines().filter(|l| l.contains("G85")).count();
                let routes = body.lines().filter(|l| *l == "M15").count();
                let tools = text.lines().filter(|l| l.starts_with('T') && l.contains('C')).count();
                assert_eq!(
                    (drill.tools.len(), drill.hits.len(), drill.slots.len(), drill.routes.len()),
                    (tools, holes, slots, routes),
                    "{name}: {file}"
                );
            } else if file.ends_with(".gbrjob") {
                let job = jobfile_read::parse(text).expect("job file");
                assert_eq!(job.layers.len(), text.matches("\"Path\"").count(), "{name}: {file}");
                assert_eq!(job.layer_count, Some(board.copper_stack().len() as u32), "{name}");
                assert_eq!(job.stack.len(), board.stack.layers.len(), "{name}");
            }
        }
    }
    assert!(gerbers > 0 && drills > 0);
}

#[test]
fn fabread_parses_kicad_written_files() {
    let x1 = gerber_read::parse(X1_LEGACY);
    // The one report is the deprecated coordinate line without D01.
    assert_eq!(x1.diagnostics.len(), 1, "{:?}", x1.diagnostics);
    assert_eq!(x1.diagnostics[0].line, 22);
    assert_eq!(values(x1.file_function()), ["Copper", "L1", "Top"]);
    assert_eq!(x1.apertures.len(), 3);
    assert_eq!(x1.objects.len(), 5);
    let inch = |v: i64| v * 2_540;
    let at = |x: i64, y: i64| Point::new(inch(x), inch(y));
    assert_eq!(x1.objects[0].shape, ObjectShape::Draw { from: at(10000, 20000), to: at(15000, 20000), aperture: 0 });
    assert_eq!(x1.objects[1].shape, ObjectShape::Draw { from: at(15000, 20000), to: at(15000, 25000), aperture: 0 });
    assert_eq!(values(x1.objects[1].net()), ["GND"]);
    assert_eq!(x1.objects[2].shape, ObjectShape::Flash { at: at(5000, -5000), aperture: 1 });
    assert_eq!(x1.objects[2].net(), None);
    // In single quadrant mode the reader chooses the signs of the offsets.
    assert_eq!(
        x1.objects[3].shape,
        ObjectShape::Arc { from: at(20000, 0), to: at(10000, 10000), center: at(10000, 0), clockwise: false, aperture: 0 }
    );

    let x2 = gerber_read::parse(X2_KICAD);
    clean(&x2, "X2");
    assert_eq!(values(x2.file_function()), ["Copper", "L1", "Top"]);
    assert_eq!(parsed_gerber_counts(&x2), [3, 2, 4, 1]);
    let ApertureShape::Macro { primitives, .. } = &x2.apertures[0].shape else {
        panic!("macro aperture")
    };
    assert_eq!(primitives.len(), 9);
    assert_eq!(primitives[1].shape, PrimitiveShape::Circle { center: mm(-0.25, -0.45), dia: 500_000 });
    assert_eq!(x2.objects.last().unwrap().polarity, Polarity::Clear);

    let x3 = gerber_read::parse(X3_KICAD);
    clean(&x3, "X3");
    assert_eq!(values(x3.file_function()), ["Component", "L1", "Top"]);
    assert_eq!(parsed_gerber_counts(&x3), [3, 1, 2, 0]);
    let main = &x3.objects[0];
    assert_eq!(main.component(), Some("R1"));
    assert_eq!(values(gerber_read::attribute(&main.attributes, ".CRot")), ["90"]);
    assert_eq!(values(gerber_read::attribute(&main.attributes, ".CVal")), ["10k"]);
    assert_eq!(x3.objects[2].pin(), Some(("R1", "1", None)));

    let drill = excellon_read::parse(DRILL_KICAD);
    assert!(drill.diagnostics.is_empty(), "{:?}", drill.diagnostics);
    assert_eq!((drill.units, drill.zeros), (Units::Millimetre, Zeros::Decimal));
    assert_eq!(values(drill.file_function()), ["MixedPlating", "1", "2"]);
    assert_eq!(drill.tools[&1].diameter, 300_000);
    assert_eq!(drill.tools[&1].function, ["Plated", "PTH", "ViaDrill"]);
    assert_eq!((drill.hits.len(), drill.slots.len(), drill.routes.len()), (3, 1, 1));
    assert_eq!(drill.hits[1].at, mm(101.5, -50.0));
    assert_eq!((drill.slots[0].from, drill.slots[0].to), (mm(110.0, -60.0), mm(112.0, -60.0)));
    assert_eq!(drill.routes[0].start, mm(120.0, -60.0));
    assert_eq!(
        drill.routes[0].segments,
        [
            RouteSegment::Line { to: mm(122.0, -60.0) },
            RouteSegment::Arc { to: mm(123.0, -61.0), center: None, radius: Some(1_000_000), clockwise: false },
        ]
    );

    let job = jobfile_read::parse(JOB_KICAD).expect("job file");
    let order: Vec<&str> = job.layers.iter().map(|l| l.path.as_str()).collect();
    assert_eq!(
        order,
        [
            "demo-F_Silkscreen.gbr",
            "demo-F_Mask.gbr",
            "demo-F_Cu.gbr",
            "demo-B_Cu.gbr",
            "demo-B_Mask.gbr",
            "demo-Edge_Cuts.gbr"
        ]
    );
    assert_eq!(job.size, Some((50_000_000, 30_000_000)));
    assert_eq!(job.board_thickness, Some(1_600_000));
    assert_eq!(job.stack[1].thickness, Some(1_510_000));
    assert_eq!(job.stack[1].dielectric_constant, Some(4.5));

    parses_kicad_cli_output();
}

/// This function reads the output of an installed `kicad-cli`, and does nothing without one.
fn parses_kicad_cli_output() {
    let run = |args: &[&str]| {
        std::process::Command::new("kicad-cli")
            .args(args)
            .output()
            .is_ok_and(|o| o.status.success())
    };
    if !run(&["--version"]) || std::env::var_os("TICAD_NO_CORPUS").is_some() {
        return;
    }
    let board = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../corpus/boards/pic_programmer/pic_programmer.kicad_pcb");
    let tmp = std::env::temp_dir().join(format!("ticad-fabread-{}", std::process::id()));
    let board = board.to_string_lossy().into_owned();
    for (dir, extra) in [("x2", None), ("x1", Some("--no-x2"))] {
        let out = tmp.join(dir);
        std::fs::create_dir_all(&out).unwrap();
        let out = format!("{}/", out.display());
        let mut args = vec!["pcb", "export", "gerbers", "-o", &out];
        args.extend(extra);
        args.push(&board);
        assert!(run(&args), "kicad-cli gerber export");
        assert!(run(&["pcb", "export", "drill", "-o", &out, &board]), "kicad-cli drill export");
    }
    let x3 = tmp.join("x2/component.gbr").display().to_string();
    assert!(run(&["pcb", "export", "pos", "--format", "gerber", "--side", "front", "-o", &x3, &board]));
    for dir in ["x2", "x1"] {
        for entry in std::fs::read_dir(tmp.join(dir)).unwrap().flatten() {
            let path = entry.path();
            let text = std::fs::read_to_string(&path).unwrap();
            let name = path.display().to_string();
            match path.extension().and_then(|e| e.to_str()) {
                Some("drl") => {
                    let drill = excellon_read::parse(&text);
                    assert!(drill.diagnostics.is_empty(), "{name}: {:?}", drill.diagnostics);
                }
                Some("gbrjob") => {
                    jobfile_read::parse(&text).expect("kicad job file");
                }
                _ => clean(&gerber_read::parse(&text), &name),
            }
        }
    }
    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn fabread_attributes_attached_to_objects() {
    let x2 = gerber_read::parse(X2_KICAD);
    let [pad1, pad2, line, arc, via, region, clear] = x2.objects.as_slice() else {
        panic!("seven objects, got {}", x2.objects.len())
    };
    assert_eq!(pad1.pin(), Some(("R1", "1", None)));
    assert_eq!(values(pad1.net()), ["/SIG,A"]);
    assert_eq!(pad1.component(), Some("R1"));
    assert_eq!(x2.d_code(pad1), Some(10));
    assert_eq!(values(x2.function_of(pad1)), ["SMDPad", "CuDef"]);
    assert_eq!(pad2.pin(), Some(("R1", "2", Some("Pin_2"))));
    assert_eq!(values(pad2.net()), ["GND"]);
    for o in [line, arc] {
        assert_eq!(values(o.net()), ["/SIG"]);
        assert_eq!(o.pin(), None);
        assert_eq!(x2.d_code(o), Some(11));
        assert_eq!(values(x2.function_of(o)), ["Conductor"]);
    }
    assert!(matches!(arc.shape, ObjectShape::Arc { clockwise: true, .. }));
    assert_eq!(values(x2.function_of(via)), ["ViaPad"]);
    assert_eq!(values(region.net()), ["GND"]);
    assert_eq!(values(x2.function_of(region)), ["Conductor"]);
    assert_eq!(x2.d_code(region), None);
    assert_eq!(clear.net(), None, "%TD clears every object attribute");
    assert!(x2.file_attribute(".SameCoordinates").is_some());
}

/// This function returns the FNV-1a hash of a bitmap.
fn hash(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |h, b| (h ^ u64::from(*b)).wrapping_mul(0x100_0000_01b3))
}

#[test]
fn fabread_rasterise_unchanged() {
    // The expected values are recorded output of the previous rasteriser.
    // The existing image comparisons in the `gerber*` and `drill_map` tests also cover ticad output.
    let img = gerber_read::rasterise(RASTER_SAMPLE, 0.0, 0.0, 20.0, 400, 200);
    let covered = img.iter().filter(|p| **p > 127).count();
    assert_eq!((covered, hash(&img)), (RASTER_PIXELS, RASTER_HASH));
    let layer = gerber_read::parse(RASTER_SAMPLE);
    clean(&layer, "raster sample");
    assert_eq!(img, gerber_read::rasterise_layer(&layer, 0.0, 0.0, 20.0, 400, 200));
}

const RASTER_PIXELS: usize = 23_805;
const RASTER_HASH: u64 = 11_942_812_071_377_625_376;

#[test]
fn fabread_apertures_blocks_repeats_and_exposure() {
    let src = "%FSLAX46Y46*%
%MOMM*%
%AMRING*
$3=$1-$2*
1,1,$1,0,0*
1,0,$3x1,0,0*%
%ADD10RING,4X2*%
%ADD11C,1X0.5*%
%ABD12*%
D11*
X0Y0D03*
%AB*%
D10*
X5000000Y5000000D03*
%SRX3Y2I4J6*%
D12*
X10000000Y5000000D03*
%SR*%
M02*
";
    let layer = gerber_read::parse(src);
    clean(&layer, "blocks");
    assert_eq!(layer.objects.len(), 7);
    let img = gerber_read::rasterise_layer(&layer, 0.0, 0.0, 40.0, 400, 200);
    let lit = |x: f64, y: f64| img[(199 - (y * 10.0) as usize) * 400 + (x * 10.0) as usize] > 127;
    assert!(lit(6.5, 5.0), "ring of the macro flash");
    assert!(!lit(5.0, 5.0), "exposure off leaves the middle empty");
    for (x, y) in [(10.4, 5.0), (14.4, 5.0), (18.4, 11.0)] {
        assert!(lit(x, y), "repeated block at {x},{y}");
    }
    assert!(!lit(10.0, 5.0), "aperture hole");
}

#[test]
fn fabread_reports_what_it_cannot_read_by_line() {
    let layer = gerber_read::parse("%FSLAX46Y46*%\n%MOMM*%\nD99*\nX1Y1D03*\n%IPNEG*%\nG85*\nXZD01*\nM02*\n");
    let lines: Vec<u32> = layer.diagnostics.iter().map(|d| d.line).collect();
    assert_eq!(lines, [3, 4, 5, 6, 7], "{:?}", layer.diagnostics);
    let drill = excellon_read::parse("M48\nMETRIC\nT1C1.0\n%\nX1.0Y1.0\nG81\nM30\n");
    let lines: Vec<u32> = drill.diagnostics.iter().map(|d| d.line).collect();
    assert_eq!(lines, [5, 6], "{:?}", drill.diagnostics);
    let drill = excellon_read::parse("M48\nINCHES\nMETRIC,XY\nT1C1.0\n%\nT1\nG01X1.0Y1.0\nM30\n");
    let lines: Vec<u32> = drill.diagnostics.iter().map(|d| d.line).collect();
    assert_eq!(lines, [2, 3, 7], "{:?}", drill.diagnostics);
    assert!(jobfile_read::parse("{\n\"Header\": }").unwrap_err().contains("line 2"));
}

#[test]
fn fabread_excellon_units_and_zero_suppression_give_the_same_holes() {
    for (header, x, y) in [
        ("METRIC,TZ,000.000", "12500", "-500"),
        ("METRIC,LZ,000.000", "0125", "-0005"),
        ("METRIC,000.000", "012500", "-000500"),
        ("METRIC", "12.5", "-0.5"),
    ] {
        let drill = excellon_read::parse(&format!("M48\n{header}\nT1C0.8\n%\nT1\nX{x}Y{y}\nM30\n"));
        assert!(drill.diagnostics.is_empty(), "{header}: {:?}", drill.diagnostics);
        assert_eq!(drill.hits[0].at, mm(12.5, -0.5), "{header}");
    }
    let inch = excellon_read::parse("M48\nINCH,TZ\nT1C0.0320\n%\nT1\nX10000Y5000\nR2X0.1\nM30\n");
    assert_eq!(inch.tools[&1].diameter, 812_800);
    assert_eq!(inch.hits[0].at, mm(25.4, 12.7));
    assert_eq!(inch.hits[2].at, mm(30.48, 12.7));

    // Every coordinate style of the ticad writer reads back to the same holes.
    if std::env::var_os("TICAD_NO_CORPUS").is_some() {
        return;
    }
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus/boards/video/video.kicad_pcb");
    let (board, _) = ticad_model::load(&path).expect("load corpus board");
    let read = |units: &str, zeros: &str, slot_mode: &str| {
        let mut s = Settings::new();
        s.set("units", toml::Value::String(units.into()));
        s.set("zero_suppression", toml::Value::String(zeros.into()));
        s.set("slot_mode", toml::Value::String(slot_mode.into()));
        s.set("merge_pth_npth", toml::Value::Boolean(true));
        let files = generate(&board, "video", &[("excellon", s)]);
        let drill = excellon_read::parse(&files[0].1);
        assert!(drill.diagnostics.is_empty(), "{units} {zeros}: {:?}", drill.diagnostics);
        drill
    };
    let reference = read("mm", "decimal", "g85");
    assert!(!reference.hits.is_empty());
    for units in ["mm", "inch"] {
        for zeros in ["decimal", "leading", "trailing", "none"] {
            for slot_mode in ["g85", "route"] {
                let drill = read(units, zeros, slot_mode);
                assert_eq!(drill.hits.len(), reference.hits.len(), "{units} {zeros}");
                assert_eq!(
                    drill.slots.len() + drill.routes.len(),
                    reference.slots.len(),
                    "{units} {zeros} {slot_mode}"
                );
                // The written resolution is 1 um in millimetres and 0.1 mil in inches.
                let tolerance = if units == "mm" { 500 } else { 1_270 };
                for (a, b) in drill.hits.iter().zip(&reference.hits) {
                    assert!(
                        (a.at.x - b.at.x).abs() <= tolerance && (a.at.y - b.at.y).abs() <= tolerance,
                        "{units} {zeros}: {:?} against {:?}",
                        a.at,
                        b.at
                    );
                }
            }
        }
    }
}

fn read_everything(src: &str) {
    let layer = gerber_read::parse(src);
    let _ = gerber_read::rasterise_layer(&layer, 0.0, 0.0, 200.0, 64, 64);
    let _ = gerber_read::read_flashes(src);
    let _ = excellon_read::parse(src);
    let _ = jobfile_read::parse(src);
}

#[test]
fn fabread_never_panics_on_truncated_input() {
    let samples = [X1_LEGACY, X2_KICAD, X3_KICAD, DRILL_KICAD, JOB_KICAD, RASTER_SAMPLE];
    for sample in samples {
        for end in (0..=sample.len()).filter(|i| sample.is_char_boundary(*i)) {
            read_everything(&sample[..end]);
        }
    }
    // A fixed pseudo-random sequence damages single characters.
    let replacements = ['*', '%', '$', ',', 'X', 'D', 'G', '-', '.', '9', '(', 'é', '\\', '\n'];
    let mut state = 0x2545_f491_4f6c_dd1du64;
    let mut next = |n: usize| {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        (state % n as u64) as usize
    };
    for sample in samples {
        for _ in 0..300 {
            let mut chars: Vec<char> = sample.chars().collect();
            for _ in 0..1 + next(4) {
                let at = next(chars.len());
                chars[at] = replacements[next(replacements.len())];
            }
            read_everything(&chars.iter().collect::<String>());
        }
    }
    hostile_input_stays_bounded();
}

/// Each block repeats a region of 999 segments 3000 times, which is 3 million segments.
/// Only one such repeat fits the limit of the file.
fn copies_are_bounded_across_the_file() {
    let outline: String = (1..1000).map(|i| format!("X{i}000Y{}D01*\n", i % 2)).collect();
    let blocks: String = (20..23)
        .map(|c| format!("%ABD{c}*%\n%SRX3000Y1I1J1*%\nG36*\nX0Y0D02*\n{outline}G37*\n%SR*%\n%AB*%\n"))
        .collect();
    let layer = gerber_read::parse(&format!("%FSLAX46Y46*%\n%MOMM*%\n{blocks}M02*\n"));
    let objects: Vec<usize> = layer
        .apertures
        .iter()
        .map(|a| match &a.shape {
            ApertureShape::Block { objects } => objects.len(),
            _ => panic!("block aperture"),
        })
        .collect();
    assert_eq!(objects, [3000, 1, 1]);
    assert_eq!(layer.diagnostics.len(), 2, "{:?}", layer.diagnostics);
}

/// A long macro statement must not be evaluated once for each of many apertures.
fn long_macro_statements_are_bounded() {
    let sum = "1+".repeat(200_000);
    let adds: String = (10..3010).map(|c| format!("%ADD{c}LONG*%\n")).collect();
    let layer = gerber_read::parse(&format!("%MOMM*%\n%AMLONG*\n1,1,{sum}1,0,0*%\n{adds}M02*\n"));
    let drawn = layer
        .apertures
        .iter()
        .filter(|a| matches!(&a.shape, ApertureShape::Macro { primitives, .. } if !primitives.is_empty()))
        .count();
    assert!((1..1000).contains(&drawn), "{drawn}");
}

/// This function reads short inputs that request very large amounts of work or memory.
fn hostile_input_stays_bounded() {
    let head = "%FSLAX46Y46*%\n%MOMM*%\n%ADD10C,1*%\nD10*\n";
    let deep = format!("%AMDEEP*\n1,1,{}1{},0,0*%\n%ADD11DEEP*%\n", "(".repeat(100_000), ")".repeat(100_000));
    let signs = format!("%AMSIGN*\n1,1,{}1,0,0*%\n%ADD11SIGN*%\n", "-".repeat(100_000));
    let blocks: String = (20..60)
        .map(|c| format!("%ABD{c}*%\nD{}*\nX0Y0D03*\nX1Y1D03*\n%AB*%\n", if c == 20 { 10 } else { c - 1 }))
        .collect();
    for body in [
        "%SRX4000000000Y4000000000I1J1*%\nX0Y0D03*\n%SR*%\n".to_string(),
        "%SRX4000000000Y4000000000I1J1*%\n%SR*%\n".to_string(),
        "X999999999999999999Y-999999999999999999D01*\nG02X0Y0I999999999999J1D01*\n".to_string(),
        "%ADD12R,1000000X1000000*%\nD12*\nX0Y0D03*\n%LS1000000*%\nX0Y0D03*\n".to_string(),
        "%AMBIG*\n4,1,999999999,0,0*\n5,1,999999999,0,0,1*%\n%ADD11BIG*%\n".to_string(),
        deep,
        signs,
        format!("{blocks}D59*\nX0Y0D03*\n"),
    ] {
        read_everything(&format!("{head}{body}M02*\n"));
    }
    read_everything("M48\nMETRIC\nT1C1\n%\nT1\nX1.0Y1.0\nR99999999999X1.0\nM30\n");
    copies_are_bounded_across_the_file();
    long_macro_statements_are_bounded();
    read_everything(&"[".repeat(100_000));
    let layer = gerber_read::parse(&format!("{head}%SRX4000000000Y4000000000I1J1*%\nX0Y0D03*\n%SR*%\nM02*\n"));
    assert_eq!(layer.objects.len(), 1);
    assert_eq!(layer.diagnostics.len(), 1, "{:?}", layer.diagnostics);
}
