//! Synthetic fixture boards for Part B tests.
//!
//! [`BoardBuilder`] builds small, deterministic boards through public [`Engine`] commits so
//! every fixture board is one a user could make and no corpus board is ever written to.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use ticad_core::{new_uuid, with_uuid_sequence, Op};
use ticad_engine::structure::{AreaMark, ZoneSettings};
use ticad_engine::{Engine, Outline};
use ticad_model::board::{
    Drill, DrillInfo, Graphic, GraphicGeom, NetId, Pad, PadKind, PadShape, Shape, Track, TrackGeom,
    UnusedLayers, Via,
};
use ticad_model::footprint::{
    Attrs, Field, FieldStyle, Footprint, FootprintOverrides, Heights, MountType,
};
use ticad_model::layer::{LayerId, LayerSet};
use ticad_model::pad::{FabProperty, MaskPaste};
use ticad_model::padstack::Padstack;
use ticad_model::units::{mm_f64, Point};
use ticad_model::Item;

/// Fixed UUID sequence seed so two builds of the same [`BoardBuilder`] produce identical bytes.
const BOARD_UUID_SEED: u64 = 0x7469_6361_6462_3234;

/// Built-in footprint shapes for synthetic fixture boards.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FootprintShape {
    /// Two-pad SMD (0805-style: 2.0 mm pitch, 1.0 x 1.2 mm pads `"1"` and `"2"`).
    Smd2,
    /// SOIC with `pins` total pins (even, 1.27 mm pitch along Y, 5.4 mm row spacing).
    Soic(usize),
    /// Single-row through-hole header with `pins` pins (2.54 mm pitch along Y, 1.0 mm drill).
    Header(usize),
    /// BGA grid of `rows` x `cols` balls (1.0 mm pitch, 0.5 mm circular SMD pads).
    Bga(usize, usize),
}

struct FootprintSpec {
    reference: String,
    shape: FootprintShape,
    x: f64,
    y: f64,
}

struct NetSpec {
    name: String,
    pads: Vec<(String, String)>,
}

struct TrackSpec {
    net: String,
    layer: String,
    x0: f64,
    y0: f64,
    x1: f64,
    y1: f64,
    width: f64,
}

struct ViaSpec {
    net: String,
    x: f64,
    y: f64,
    size: f64,
    drill: f64,
}

struct ZoneSpec {
    net: String,
    layers: Vec<String>,
    rect: Option<(f64, f64, f64, f64)>,
    settings: ZoneSettings,
}

struct AreaSpec {
    layers: Vec<String>,
    rect: Option<(f64, f64, f64, f64)>,
    settings: Vec<String>,
}

/// Fluent builder for small synthetic Part B fixture boards.
pub struct BoardBuilder {
    copper_layers: usize,
    planes: Vec<String>,
    outline: Option<Outline>,
    footprints: Vec<FootprintSpec>,
    nets: Vec<NetSpec>,
    tracks: Vec<TrackSpec>,
    vias: Vec<ViaSpec>,
    zones: Vec<ZoneSpec>,
    areas: Vec<AreaSpec>,
}

impl Default for BoardBuilder {
    fn default() -> Self {
        Self::new()
    }
}

impl BoardBuilder {
    /// Start a 2-layer board with a default 100 x 80 mm rectangular outline.
    pub fn new() -> Self {
        Self {
            copper_layers: 2,
            planes: Vec::new(),
            outline: Some(Outline::Rect { x0: 0.0, y0: 0.0, x1: 100.0, y1: 80.0, r: 0.0 }),
            footprints: Vec::new(),
            nets: Vec::new(),
            tracks: Vec::new(),
            vias: Vec::new(),
            zones: Vec::new(),
            areas: Vec::new(),
        }
    }

    /// Set the number of copper layers (1, 2, 4, 6, ... 32).
    pub fn layers(mut self, copper: usize) -> Self {
        self.copper_layers = copper;
        self
    }

    /// Mark inner copper layers as power planes (e.g. `&["In1.Cu", "In2.Cu"]`).
    pub fn planes(mut self, planes: &[&str]) -> Self {
        self.planes = planes.iter().map(|s| (*s).to_owned()).collect();
        self
    }

    /// Set a rectangular board outline in millimetres.
    pub fn outline(mut self, x0: f64, y0: f64, x1: f64, y1: f64) -> Self {
        self.outline = Some(Outline::Rect { x0, y0, x1, y1, r: 0.0 });
        self
    }

    /// Set a polygonal board outline in millimetres.
    pub fn outline_poly(mut self, pts: &[(f64, f64)]) -> Self {
        self.outline = Some(Outline::Poly(pts.to_vec()));
        self
    }

    /// Add a footprint from a built-in [`FootprintShape`] at `(x, y)` mm.
    pub fn footprint(mut self, reference: &str, shape: FootprintShape, x: f64, y: f64) -> Self {
        self.footprints.push(FootprintSpec {
            reference: reference.to_owned(),
            shape,
            x,
            y,
        });
        self
    }

    /// Add a two-pad SMD footprint at `(x, y)` mm.
    pub fn smd2(self, reference: &str, x: f64, y: f64) -> Self {
        self.footprint(reference, FootprintShape::Smd2, x, y)
    }

    /// Add an even-pin SOIC footprint at `(x, y)` mm.
    pub fn soic(self, reference: &str, pins: usize, x: f64, y: f64) -> Self {
        self.footprint(reference, FootprintShape::Soic(pins), x, y)
    }

    /// Add a single-row through-hole header footprint at `(x, y)` mm.
    pub fn header(self, reference: &str, pins: usize, x: f64, y: f64) -> Self {
        self.footprint(reference, FootprintShape::Header(pins), x, y)
    }

    /// Add a `rows` x `cols` BGA footprint at `(x, y)` mm.
    pub fn bga(self, reference: &str, rows: usize, cols: usize, x: f64, y: f64) -> Self {
        self.footprint(reference, FootprintShape::Bga(rows, cols), x, y)
    }

    /// Connect `(reference, pad)` pairs to `name` in one commit.
    pub fn net(mut self, name: &str, pads: &[(&str, &str)]) -> Self {
        self.nets.push(NetSpec {
            name: name.to_owned(),
            pads: pads.iter().map(|(r, p)| ((*r).to_owned(), (*p).to_owned())).collect(),
        });
        self
    }

    /// Add a straight copper track segment on `layer` in millimetres.
    #[allow(clippy::too_many_arguments)]
    pub fn track(mut self, net: &str, layer: &str, x0: f64, y0: f64, x1: f64, y1: f64, width: f64) -> Self {
        self.tracks.push(TrackSpec {
            net: net.to_owned(),
            layer: layer.to_owned(),
            x0,
            y0,
            x1,
            y1,
            width,
        });
        self
    }

    /// Add a through-via at `(x, y)` mm with `size` and `drill` in millimetres.
    pub fn via(mut self, net: &str, x: f64, y: f64, size: f64, drill: f64) -> Self {
        self.vias.push(ViaSpec {
            net: net.to_owned(),
            x,
            y,
            size,
            drill,
        });
        self
    }

    /// Add a filled copper zone on `layers` (using `rect`, or the board outline when `None`).
    pub fn zone(self, net: &str, layers: &[&str], rect: Option<(f64, f64, f64, f64)>) -> Self {
        self.zone_with(net, layers, rect, ZoneSettings::default())
    }

    /// Add a filled copper zone with explicit [`ZoneSettings`].
    pub fn zone_with(
        mut self,
        net: &str,
        layers: &[&str],
        rect: Option<(f64, f64, f64, f64)>,
        settings: ZoneSettings,
    ) -> Self {
        self.zones.push(ZoneSpec {
            net: net.to_owned(),
            layers: layers.iter().map(|s| (*s).to_owned()).collect(),
            rect,
            settings,
        });
        self
    }

    /// Add a rule area (keepout) on `layers` with `key=value` settings (e.g. `&["tracks=no"]`).
    pub fn rule_area(
        mut self,
        layers: &[&str],
        rect: Option<(f64, f64, f64, f64)>,
        settings: &[&str],
    ) -> Self {
        self.areas.push(AreaSpec {
            layers: layers.iter().map(|s| (*s).to_owned()).collect(),
            rect,
            settings: settings.iter().map(|s| (*s).to_owned()).collect(),
        });
        self
    }

    /// Create and populate the board on a fresh [`Engine`] through public commits.
    pub fn build(self) -> Engine {
        with_uuid_sequence((BOARD_UUID_SEED, 0), || self.build_inner())
    }

    fn build_inner(self) -> Engine {
        static N: AtomicUsize = AtomicUsize::new(0);
        let path = std::env::temp_dir().join(format!(
            "ticad_testkit_board_{}_{}.kicad_pcb",
            std::process::id(),
            N.fetch_add(1, Ordering::Relaxed)
        ));
        let mut engine = Engine::new();
        engine.set_dispatch(Arc::new(crate::standard_registry()));
        engine
            .new_board(&path, self.copper_layers, &self.planes, self.outline)
            .expect("create synthetic board");
        crate::remove_scratch_board(&path);

        if !self.footprints.is_empty() {
            let mut cfg = ticad_drc::DrcConfig::default();
            cfg.set_enabled("lib_footprint_issues", ticad_drc::DrcMode::Batch, false);
            cfg.set_enabled("lib_footprint_mismatch", ticad_drc::DrcMode::Batch, false);
            engine
                .apply(vec![Op::SetSetting {
                    path: "drc.config".into(),
                    value: ticad_model::Value::Str(cfg.to_json()),
                }])
                .expect("disable library checks on synthetic board");
        }

        let copper = engine.board().expect("open board").copper_layers();
        for fp in self.footprints {
            let item = build_footprint(&fp.reference, fp.shape, fp.x, fp.y, copper);
            engine.apply(vec![Op::Add(Item::Footprint(item))]).expect("add footprint");
        }

        for net in self.nets {
            if net.pads.is_empty() {
                continue;
            }
            let ops = net
                .pads
                .into_iter()
                .map(|(reference, pad)| Op::SetPadNet {
                    reference,
                    pad,
                    net: net.name.clone(),
                })
                .collect();
            engine.apply(ops).expect("assign pad nets");
        }

        for t in self.tracks {
            let layer = LayerId::from_name(&t.layer).unwrap_or_else(|| panic!("unknown layer {}", t.layer));
            let uuid = new_uuid();
            let track = Track {
                geom: TrackGeom::Segment {
                    a: Point::mm(t.x0, t.y0),
                    b: Point::mm(t.x1, t.y1),
                },
                width: mm_f64(t.width),
                layer,
                net: NetId::NONE,
                locked: false,
                uuid: uuid.clone(),
            };
            let mut ops = vec![Op::AddTrack(track)];
            if !t.net.is_empty() {
                ops.push(Op::SetNet { uuid, net: t.net });
            }
            engine.apply(ops).expect("add track");
        }

        for v in self.vias {
            let uuid = new_uuid();
            let via = Via {
                pos: Point::mm(v.x, v.y),
                size: mm_f64(v.size),
                drill: mm_f64(v.drill),
                layers: (LayerId::F_CU, LayerId::B_CU),
                net: NetId::NONE,
                locked: false,
                unused: UnusedLayers::default(),
                padstack: Padstack::default(),
                uuid: uuid.clone(),
                drill_info: DrillInfo::default(),
            };
            let mut ops = vec![Op::AddVia(via)];
            if !v.net.is_empty() {
                ops.push(Op::SetNet { uuid, net: v.net });
            }
            engine.apply(ops).expect("add via");
        }

        for z in self.zones {
            let net = (!z.net.is_empty()).then_some(z.net.as_str());
            engine
                .add_zone(net, &z.layers, rect_outline(z.rect), &z.settings)
                .expect("add zone");
        }

        for a in self.areas {
            let refs: Vec<&str> = a.settings.iter().map(String::as_str).collect();
            let settings = ZoneSettings::parse(&refs).expect("parse rule area settings");
            engine
                .add_area(&a.layers, rect_outline(a.rect), &settings, &AreaMark::default())
                .expect("add rule area");
        }

        engine
    }
}

/// Run DRC on `engine` and panic if any violation is reported.
pub fn assert_drc_clean(engine: &mut Engine) {
    let report = engine.drc(None, 20).expect("run DRC");
    assert!(
        report.starts_with("DRC 0 violations"),
        "expected clean DRC, got:\n{report}"
    );
}

/// Undo one step on `engine` and assert the saved board bytes match `bytes`.
pub fn assert_undo_restores(engine: &mut Engine, bytes: &[u8]) {
    let reply = engine.undo().expect("undo");
    assert_eq!(reply, "undone", "expected undo to revert one step, got: {reply}");
    let after = crate::saved_bytes(engine);
    assert_eq!(after, bytes, "undo did not restore the prior board bytes");
}

fn rect_outline(rect: Option<(f64, f64, f64, f64)>) -> Option<Outline> {
    rect.map(|(x0, y0, x1, y1)| Outline::Rect { x0, y0, x1, y1, r: 0.0 })
}

fn smd_layers() -> LayerSet {
    let mut s = LayerSet::EMPTY;
    s.insert(LayerId::F_CU);
    s.insert(LayerId::F_PASTE);
    s.insert(LayerId::F_MASK);
    s
}

fn thru_hole_layers(copper: LayerSet) -> LayerSet {
    let mut s = copper;
    s.insert(LayerId::F_MASK);
    s.insert(LayerId::B_MASK);
    s
}

fn smd_pad(number: &str, pos: Point, size: (f64, f64), shape: PadShape, fab_property: FabProperty) -> Pad {
    Pad {
        number: number.to_owned(),
        kind: PadKind::Smd,
        shape,
        pos,
        angle: 0.0,
        size: (mm_f64(size.0), mm_f64(size.1)),
        drill: None,
        layers: smd_layers(),
        net: NetId::NONE,
        clearance: None,
        mask_margin: None,
        mask_paste: MaskPaste::default(),
        unused: UnusedLayers::default(),
        padstack: Padstack::default(),
        zone_connect: None,
        thermal_gap: None,
        thermal_bridge_width: None,
        thermal_bridge_angle: None,
        pin_function: None,
        pin_type: None,
        pad_to_die: None,
        pad_to_die_delay: None,
        fab_property,
        uuid: new_uuid(),
    }
}

fn th_pad(number: &str, pos: Point, diameter: f64, drill: f64, shape: PadShape, copper: LayerSet) -> Pad {
    let d = mm_f64(diameter);
    let hole = mm_f64(drill);
    Pad {
        number: number.to_owned(),
        kind: PadKind::ThruHole,
        shape,
        pos,
        angle: 0.0,
        size: (d, d),
        drill: Some(Drill {
            size: (hole, hole),
            offset: Point::ZERO,
            info: DrillInfo::default(),
        }),
        layers: thru_hole_layers(copper),
        net: NetId::NONE,
        clearance: None,
        mask_margin: None,
        mask_paste: MaskPaste::default(),
        unused: UnusedLayers::default(),
        padstack: Padstack::default(),
        zone_connect: None,
        thermal_gap: None,
        thermal_bridge_width: None,
        thermal_bridge_angle: None,
        pin_function: None,
        pin_type: None,
        pad_to_die: None,
        pad_to_die_delay: None,
        fab_property: FabProperty::None,
        uuid: new_uuid(),
    }
}

fn courtyard_rect(origin: Point, half_w: f64, half_h: f64) -> Graphic {
    Graphic {
        geom: GraphicGeom::Simple(Shape::Rect {
            a: origin + Point::mm(-half_w, -half_h),
            b: origin + Point::mm(half_w, half_h),
        }),
        layer: LayerId::F_CRTYD,
        width: 50_000,
        filled: false,
        net: NetId::NONE,
        uuid: new_uuid(),
    }
}

fn fixed_field(name: &str, text: &str, layer: LayerId, y_offset_mm: f64) -> Field {
    Field {
        name: name.to_owned(),
        text: text.to_owned(),
        layer,
        position: Point::mm(0.0, y_offset_mm),
        size: (1_000_000, 1_000_000),
        style: FieldStyle::default(),
        visible: name == "Reference",
    }
}

fn build_footprint(reference: &str, shape: FootprintShape, x: f64, y: f64, copper: LayerSet) -> Footprint {
    let origin = Point::mm(x, y);
    let round_rect = PadShape::RoundRect { rratio: 0.25 };
    let (lib_id, value, mount, pads, crtyd) = match shape {
        FootprintShape::Smd2 => {
            let pads = vec![
                smd_pad("1", origin + Point::mm(-1.0, 0.0), (1.0, 1.2), round_rect.clone(), FabProperty::None),
                smd_pad("2", origin + Point::mm(1.0, 0.0), (1.0, 1.2), round_rect, FabProperty::None),
            ];
            ("ticad_testkit:SMD2", "SMD2", MountType::Smd, pads, courtyard_rect(origin, 1.75, 0.85))
        }
        FootprintShape::Soic(pins) => {
            assert!(pins >= 2 && pins % 2 == 0, "SOIC pin count must be even and >= 2, got {pins}");
            let half = pins / 2;
            let pitch = 1.27;
            let y0 = -((half as f64 - 1.0) * pitch) / 2.0;
            let mut pads = Vec::with_capacity(pins);
            for i in 0..half {
                let py = y0 + i as f64 * pitch;
                pads.push(smd_pad(&(i + 1).to_string(), origin + Point::mm(-2.7, py), (1.55, 0.6), round_rect.clone(), FabProperty::None));
            }
            for i in 0..half {
                let py = y0 + (half - 1 - i) as f64 * pitch;
                pads.push(smd_pad(&(half + i + 1).to_string(), origin + Point::mm(2.7, py), (1.55, 0.6), round_rect.clone(), FabProperty::None));
            }
            let half_h = (half as f64 - 1.0) * pitch / 2.0 + 0.6;
            ("ticad_testkit:SOIC", "SOIC", MountType::Smd, pads, courtyard_rect(origin, 3.75, half_h))
        }
        FootprintShape::Header(pins) => {
            assert!(pins >= 1, "Header pin count must be >= 1");
            let pitch = 2.54;
            let y0 = -((pins as f64 - 1.0) * pitch) / 2.0;
            let pads = (0..pins)
                .map(|i| {
                    let s = if i == 0 { PadShape::Rect } else { PadShape::Circle };
                    th_pad(&(i + 1).to_string(), origin + Point::mm(0.0, y0 + i as f64 * pitch), 1.7, 1.0, s, copper)
                })
                .collect();
            let half_h = (pins as f64 - 1.0) * pitch / 2.0 + 1.27;
            ("ticad_testkit:Header", "Header", MountType::ThroughHole, pads, courtyard_rect(origin, 1.27, half_h))
        }
        FootprintShape::Bga(rows, cols) => {
            assert!(rows >= 1 && cols >= 1, "BGA dimensions must be >= 1");
            let pitch = 1.0;
            let x0 = -((cols as f64 - 1.0) * pitch) / 2.0;
            let y0 = -((rows as f64 - 1.0) * pitch) / 2.0;
            let mut pads = Vec::with_capacity(rows * cols);
            for r in 0..rows {
                let row_ch = (b'A' + r as u8) as char;
                for c in 0..cols {
                    let name = format!("{row_ch}{}", c + 1);
                    let pos = origin + Point::mm(x0 + c as f64 * pitch, y0 + r as f64 * pitch);
                    pads.push(smd_pad(&name, pos, (0.5, 0.5), PadShape::Circle, FabProperty::Bga));
                }
            }
            let half_w = (cols as f64 - 1.0) * pitch / 2.0 + 0.5;
            let half_h = (rows as f64 - 1.0) * pitch / 2.0 + 0.5;
            ("ticad_testkit:BGA", "BGA", MountType::Smd, pads, courtyard_rect(origin, half_w, half_h))
        }
    };

    Footprint {
        lib_id: lib_id.to_owned(),
        reference: reference.to_owned(),
        value: value.to_owned(),
        pos: origin,
        angle: 0.0,
        layer: LayerId::F_CU,
        locked: false,
        pads,
        graphics: vec![crtyd],
        barcodes: Vec::new(),
        mask_paste: MaskPaste::default(),
        zones: Vec::new(),
        private_layers: Vec::new(),
        net_tie_groups: Vec::new(),
        jumper_groups: Vec::new(),
        attrs: Attrs { mount, ..Attrs::default() },
        description: String::new(),
        keywords: String::new(),
        datasheet: String::new(),
        fields: vec![
            fixed_field("Reference", reference, LayerId::F_SILKS, -2.0),
            fixed_field("Value", value, LayerId::F_FAB, 2.0),
        ],
        component_class: Vec::new(),
        heights: Heights::default(),
        embed_orientation: None,
        overrides: FootprintOverrides::default(),
        sheet_path: String::new(),
        symbol_path: String::new(),
        uuid: new_uuid(),
    }
}
