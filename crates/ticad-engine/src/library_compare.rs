//! Library footprint comparison for DRC (`REQ_RUL_113`, `REQ_RUL_114`, `ARCH_DRC_006`).
//!
//! Resolves each placed footprint's `lib_id` once per run via [`FootprintLibs`] on a worker job,
//! compares pads, graphics, and attributes against the library source (ignoring placement
//! position/angle/side, text positions, and nets), and hands the resulting
//! [`LibraryComparison`] data to `ticad-drc` so `ticad-drc` performs no file I/O.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use ticad_core::jobs::JobClass;
use ticad_core::ops::{flip_footprint_in_place, place_footprint_in_place, FlipAxis};
use ticad_drc::check::{Ctx, Registry};
use ticad_drc::checks::library::{LibraryComparison, LibraryFootprintStatus};
use ticad_drc::{DrcMode, DrcOptions, Violation};
use ticad_model::footprint::Footprint;
use ticad_model::layerdefs::LayerPairs;
use ticad_model::{Board, Graphic, GraphicGeom, LayerId, LayerSet, Nm, Pad, PadShape, Point, Shape};

use crate::structure::FootprintLibs;
use crate::{pipeline, Engine, EngineError};

const POS_TOL_NM: Nm = 10;
const ANGLE_TOL_DEG: f64 = 0.01;

fn points_close(a: Point, b: Point) -> bool {
    (a.x - b.x).abs() <= POS_TOL_NM && (a.y - b.y).abs() <= POS_TOL_NM
}

fn angles_close(a: f64, b: f64) -> bool {
    let diff = (a - b).rem_euclid(360.0);
    diff <= ANGLE_TOL_DEG || (360.0 - diff) <= ANGLE_TOL_DEG
}

fn pad_layers_match(placed: LayerSet, lib: LayerSet) -> bool {
    let lib_all_copper = lib.contains(LayerId::F_CU) && lib.contains(LayerId::B_CU);
    for l in placed.iter() {
        if l.is_copper() && l != LayerId::F_CU && l != LayerId::B_CU && lib_all_copper {
            continue;
        }
        if !lib.contains(l) {
            return false;
        }
    }
    for l in lib.iter() {
        if !placed.contains(l) {
            return false;
        }
    }
    true
}

fn shape_close(a: &Shape, b: &Shape) -> bool {
    match (a, b) {
        (Shape::Segment { a: a1, b: b1 }, Shape::Segment { a: a2, b: b2 })
        | (Shape::Rect { a: a1, b: b1 }, Shape::Rect { a: a2, b: b2 }) => {
            points_close(*a1, *a2) && points_close(*b1, *b2)
        }
        (
            Shape::Arc { start: s1, mid: m1, end: e1 },
            Shape::Arc { start: s2, mid: m2, end: e2 },
        ) => points_close(*s1, *s2) && points_close(*m1, *m2) && points_close(*e1, *e2),
        (
            Shape::Circle { center: c1, radius: r1 },
            Shape::Circle { center: c2, radius: r2 },
        ) => points_close(*c1, *c2) && (r1 - r2).abs() <= POS_TOL_NM,
        _ => false,
    }
}

fn graphic_geom_close(a: &GraphicGeom, b: &GraphicGeom) -> bool {
    match (a, b) {
        (GraphicGeom::Simple(s1), GraphicGeom::Simple(s2)) => shape_close(s1, s2),
        (GraphicGeom::Poly(p1), GraphicGeom::Poly(p2)) => {
            p1.len() == p2.len() && p1.iter().zip(p2).all(|(x, y)| points_close(*x, *y))
        }
        (GraphicGeom::Text { .. }, GraphicGeom::Text { .. }) => true,
        _ => false,
    }
}

fn graphic_matches(a: &Graphic, b: &Graphic) -> bool {
    a.layer == b.layer
        && a.width == b.width
        && a.filled == b.filled
        && graphic_geom_close(&a.geom, &b.geom)
}

fn pad_shape_matches(a: &PadShape, b: &PadShape) -> bool {
    match (a, b) {
        (
            PadShape::Custom { prims: p1, anchor_circle: a1 },
            PadShape::Custom { prims: p2, anchor_circle: a2 },
        ) => {
            a1 == a2
                && p1.len() == p2.len()
                && p1.iter().zip(p2).all(|(g1, g2)| graphic_matches(g1, g2))
        }
        _ => a == b,
    }
}

fn compare_attrs(placed: &Footprint, lib: &Footprint) -> Option<String> {
    if placed.attrs.mount != lib.attrs.mount {
        return Some("attributes differ (mount type)".into());
    }
    if placed.attrs.exclude_from_pos_files != lib.attrs.exclude_from_pos_files {
        return Some("attributes differ (exclude_from_pos_files)".into());
    }
    if placed.attrs.exclude_from_bom != lib.attrs.exclude_from_bom {
        return Some("attributes differ (exclude_from_bom)".into());
    }
    if placed.attrs.board_only != lib.attrs.board_only {
        return Some("attributes differ (board_only)".into());
    }
    if placed.attrs.dnp != lib.attrs.dnp {
        return Some("attributes differ (dnp)".into());
    }
    if placed.attrs.allow_missing_courtyard != lib.attrs.allow_missing_courtyard {
        return Some("attributes differ (allow_missing_courtyard)".into());
    }
    if placed.attrs.allow_soldermask_bridges != lib.attrs.allow_soldermask_bridges {
        return Some("attributes differ (allow_soldermask_bridges)".into());
    }
    if placed.attrs.unknown != lib.attrs.unknown {
        return Some("attributes differ".into());
    }
    if placed.overrides != lib.overrides {
        return Some("footprint overrides differ".into());
    }
    if placed.mask_paste != lib.mask_paste {
        return Some("footprint mask/paste settings differ".into());
    }
    None
}

fn compare_pad(idx: usize, p: &Pad, lp: &Pad) -> Option<String> {
    if p.number != lp.number {
        return Some(format!(
            "pad {} number differs (board '{}', library '{}')",
            idx + 1,
            p.number,
            lp.number
        ));
    }
    let label = if p.number.is_empty() {
        format!("#{}", idx + 1)
    } else {
        p.number.clone()
    };
    if p.kind != lp.kind {
        return Some(format!("pad {label} kind differs"));
    }
    if !points_close(p.pos, lp.pos) {
        return Some(format!("pad {label} position differs"));
    }
    if !angles_close(p.angle, lp.angle) {
        return Some(format!("pad {label} angle differs"));
    }
    if p.size != lp.size {
        return Some(format!("pad {label} size differs"));
    }
    if p.drill != lp.drill {
        return Some(format!("pad {label} drill differs"));
    }
    if !pad_layers_match(p.layers, lp.layers) {
        return Some(format!("pad {label} layers differ"));
    }
    if !pad_shape_matches(&p.shape, &lp.shape) {
        return Some(format!("pad {label} shape differs"));
    }
    if p.clearance != lp.clearance
        || p.mask_margin != lp.mask_margin
        || p.mask_paste != lp.mask_paste
        || p.unused != lp.unused
        || p.padstack != lp.padstack
        || p.zone_connect != lp.zone_connect
        || p.thermal_gap != lp.thermal_gap
        || p.thermal_bridge_width != lp.thermal_bridge_width
        || p.thermal_bridge_angle != lp.thermal_bridge_angle
        || p.pad_to_die != lp.pad_to_die
        || p.fab_property != lp.fab_property
    {
        return Some(format!("pad {label} properties differ"));
    }
    None
}

/// Compares a placed footprint against its library source.
///
/// Transforms a clone of `lib_fp` into `placed`'s `(pos, angle, layer)` and compares attributes,
/// pads, non-text graphics, and footprint zones. Placement position/angle/side, text positions,
/// nets, UUIDs, and netlist pin metadata are not treated as differences. Returns a description of
/// the first difference found, or `None` if they match.
pub fn compare_footprint(
    placed: &Footprint,
    lib_fp: &Footprint,
    pairs: &LayerPairs,
) -> Option<String> {
    let mut lib = lib_fp.clone();
    if placed.layer != lib.layer {
        flip_footprint_in_place(&mut lib, FlipAxis::TopBottom, pairs);
    }
    place_footprint_in_place(&mut lib, placed.pos, placed.angle);

    if let Some(diff) = compare_attrs(placed, &lib) {
        return Some(diff);
    }

    if placed.pads.len() != lib.pads.len() {
        return Some(format!(
            "pad count differs (board {}, library {})",
            placed.pads.len(),
            lib.pads.len()
        ));
    }
    for (idx, (p, lp)) in placed.pads.iter().zip(&lib.pads).enumerate() {
        if let Some(diff) = compare_pad(idx, p, lp) {
            return Some(diff);
        }
    }

    let placed_gfx: Vec<&Graphic> = placed
        .graphics
        .iter()
        .filter(|g| !matches!(g.geom, GraphicGeom::Text { .. }))
        .collect();
    let lib_gfx: Vec<&Graphic> = lib
        .graphics
        .iter()
        .filter(|g| !matches!(g.geom, GraphicGeom::Text { .. }))
        .collect();
    if placed_gfx.len() != lib_gfx.len() {
        return Some(format!(
            "graphic count differs (board {}, library {})",
            placed_gfx.len(),
            lib_gfx.len()
        ));
    }
    for (idx, (g, lg)) in placed_gfx.iter().zip(&lib_gfx).enumerate() {
        if g.layer != lg.layer {
            return Some(format!("graphic {idx} layer differs"));
        }
        if g.width != lg.width {
            return Some(format!("graphic {idx} stroke width differs"));
        }
        if g.filled != lg.filled {
            return Some(format!("graphic {idx} fill differs"));
        }
        if !graphic_geom_close(&g.geom, &lg.geom) {
            return Some(format!("graphic {idx} geometry differs"));
        }
    }

    if placed.zones.len() != lib.zones.len() {
        return Some(format!(
            "footprint zone count differs (board {}, library {})",
            placed.zones.len(),
            lib.zones.len()
        ));
    }

    None
}

enum CachedLib {
    Loaded(Box<Footprint>),
    Missing,
    Unreadable(String),
}

/// Compares all footprints on `board` against `libs`, reading each unique library file at most once.
pub fn compare_board(board: &Board, libs: &FootprintLibs) -> LibraryComparison {
    compare_board_with(board, libs, &mut |path| std::fs::read_to_string(path))
}

pub(crate) fn compare_board_with<F>(
    board: &Board,
    libs: &FootprintLibs,
    read_file: &mut F,
) -> LibraryComparison
where
    F: FnMut(&Path) -> Result<String, std::io::Error>,
{
    let mut cache: HashMap<String, CachedLib> = HashMap::new();
    let mut statuses = Vec::with_capacity(board.footprints.len());

    for fp in &board.footprints {
        if fp.lib_id.is_empty() {
            statuses.push(LibraryFootprintStatus::Match);
            continue;
        }
        let cached = cache.entry(fp.lib_id.clone()).or_insert_with(|| {
            let Ok(path) = libs.find(&fp.lib_id) else {
                return CachedLib::Missing;
            };
            let src = match read_file(&path) {
                Ok(s) => s,
                Err(e) => return CachedLib::Unreadable(e.to_string()),
            };
            match ticad_model::read::read_footprint_file(&src) {
                Ok((f, _)) => CachedLib::Loaded(Box::new(f)),
                Err(e) => CachedLib::Unreadable(e.to_string()),
            }
        });
        let status = match cached {
            CachedLib::Missing => LibraryFootprintStatus::Missing,
            CachedLib::Unreadable(err) => LibraryFootprintStatus::Unreadable(err.clone()),
            CachedLib::Loaded(lib) => match compare_footprint(fp, lib, &board.layer_pairs) {
                Some(diff) => LibraryFootprintStatus::Mismatch(diff),
                None => LibraryFootprintStatus::Match,
            },
        };
        statuses.push(status);
    }

    LibraryComparison::new(statuses)
}

impl Engine {
    /// Starts the library footprint comparison and DRC checks on a background/foreground job
    /// without blocking the caller's thread, reading each library file at most once.
    pub fn check_library_footprints_job(
        &self,
        extra_libs: &[PathBuf],
        mode: DrcMode,
    ) -> Result<ticad_core::jobs::JobHandle<Vec<Violation>>, EngineError> {
        let s = self.s()?;
        let snap = s.snapshot();
        let board_path = s.path.clone();
        let extra = extra_libs.to_vec();
        let jobs = self
            .jobs
            .clone()
            .ok_or_else(|| EngineError("no job scheduler for the open board".into()))?;
        Ok(jobs.spawn(JobClass::Foreground, "check.library", move |ctx| {
            let libs = FootprintLibs::new(&extra, board_path.as_deref());
            let cmp = compare_board(&snap.board, &libs);
            let ix = pipeline::drc::index_of(&snap);
            let opts = DrcOptions { mode, ..Default::default() };
            let tasks = ctx.tasks();
            let drc_ctx = Ctx::new(&snap.board, ix.copper(), &opts)
                .with_task(&tasks)
                .with_library(Some(&cmp));
            let cfg = ticad_drc::DrcConfig::from_board(&snap.board);
            let reg = Registry::default_checks();
            let mut out = Vec::new();
            for check in reg.checks() {
                if matches!(check.id(), "lib_footprint_mismatch" | "lib_footprint_issues")
                    && check.enabled(&drc_ctx)
                    && cfg.is_enabled(check.id(), mode)
                    && let Ok(mut v) = check.run_in(&drc_ctx, None)
                {
                    ticad_drc::config::filter_and_stamp(&snap.board, mode, &mut v);
                    out.extend(v);
                }
            }
            out
        }))
    }

    /// Runs the library footprint comparison and DRC checks on a worker job and waits for the
    /// result (use [`Engine::check_library_footprints_job`] from UI threads to avoid blocking).
    pub fn check_library_footprints(
        &self,
        extra_libs: &[PathBuf],
        mode: DrcMode,
    ) -> Result<Vec<Violation>, EngineError> {
        let handle = self.check_library_footprints_job(extra_libs, mode)?;
        match handle.recv() {
            Some(Ok(v)) => Ok(v),
            Some(Err(_)) | None => Err(EngineError("library footprint check failed".into())),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LIB_FP: &str = r#"(footprint "R_0603"
  (layer "F.Cu")
  (uuid "00000000-0000-0000-0000-000000000001")
  (attr smd)
  (property "Reference" "R**" (at 0 -1.5 0) (layer "F.SilkS") (uuid "00000000-0000-0000-0000-000000000002"))
  (property "Value" "R_0603" (at 0 1.5 0) (layer "F.Fab") (uuid "00000000-0000-0000-0000-000000000003"))
  (fp_line (start -1.5 -0.7) (end 1.5 -0.7) (stroke (width 0.12) (type solid)) (layer "F.SilkS") (uuid "00000000-0000-0000-0000-000000000004"))
  (pad "1" smd rect (at -0.8 0) (size 0.9 0.95) (layers "F.Cu" "F.Paste" "F.Mask") (uuid "00000000-0000-0000-0000-000000000005"))
  (pad "2" smd rect (at 0.8 0) (size 0.9 0.95) (layers "F.Cu" "F.Paste" "F.Mask") (uuid "00000000-0000-0000-0000-000000000006"))
)
"#;

    #[test]
    fn rotated_flipped_moved_and_net_assigned_footprint_matches_library() {
        let mut board = ticad_model::read::from_sexpr(
            &ticad_sexpr::parse(
                r#"(kicad_pcb (version 20240108) (generator "pcbnew")
  (layers
    (0 "F.Cu" signal)
    (1 "In1.Cu" signal)
    (31 "B.Cu" signal)
    (44 "Edge.Cuts" user)
  )
  (net 0 "")
  (net 1 "VCC")
  (net 2 "GND")
  (footprint "TestLib:R_0603"
    (layer "F.Cu")
    (uuid "00000000-0000-0000-0000-000000000101")
    (at 25 35 90)
    (attr smd)
    (property "Reference" "R42" (at 2 -4 90) (layer "F.SilkS") (uuid "00000000-0000-0000-0000-000000000102"))
    (property "Value" "4.7k" (at 0 3 90) (layer "F.Fab") (uuid "00000000-0000-0000-0000-000000000103"))
    (fp_line (start -1.5 -0.7) (end 1.5 -0.7) (stroke (width 0.12) (type solid)) (layer "F.SilkS") (uuid "00000000-0000-0000-0000-000000000104"))
    (pad "1" smd rect (at -0.8 0 90) (size 0.9 0.95) (layers "F.Cu" "F.Paste" "F.Mask") (net 1 "VCC") (pinfunction "A") (pintype "passive") (uuid "00000000-0000-0000-0000-000000000105"))
    (pad "2" smd rect (at 0.8 0 90) (size 0.9 0.95) (layers "F.Cu" "F.Paste" "F.Mask") (net 2 "GND") (uuid "00000000-0000-0000-0000-000000000106"))
  )
)"#,
            )
            .unwrap(),
        )
        .unwrap();

        let (lib_fp, _) = ticad_model::read::read_footprint_file(LIB_FP).unwrap();
        assert_eq!(compare_footprint(&board.footprints[0], &lib_fp, &board.layer_pairs), None);

        // Mutate pad size -> mismatch reported with first difference.
        board.footprints[0].pads[0].size.0 += 100_000;
        let diff = compare_footprint(&board.footprints[0], &lib_fp, &board.layer_pairs).unwrap();
        assert!(diff.contains("pad 1 size differs"), "got: {diff}");
    }

    #[test]
    fn bottom_side_rotated_and_net_assigned_footprint_matches_library() {
        let (lib_fp, _) = ticad_model::read::read_footprint_file(LIB_FP).unwrap();
        // Build a bottom-side footprint by flipping and placing the library source, then assigning nets
        // and changing text positions/values (the exact KiCad B.Cu convention).
        let mut board = ticad_model::read::from_sexpr(
            &ticad_sexpr::parse(
                r#"(kicad_pcb (version 20240108) (generator "pcbnew")
  (layers
    (0 "F.Cu" signal)
    (31 "B.Cu" signal)
    (44 "Edge.Cuts" user)
  )
  (net 0 "")
  (net 1 "VCC")
  (net 2 "GND")
)"#,
            )
            .unwrap(),
        )
        .unwrap();
        let mut placed = lib_fp.clone();
        flip_footprint_in_place(&mut placed, FlipAxis::TopBottom, &board.layer_pairs);
        place_footprint_in_place(&mut placed, Point::mm(42.0, -17.5), 135.0);
        assert_eq!(placed.layer, LayerId::B_CU);
        placed.pads[0].net = ticad_model::NetId(1);
        placed.pads[1].net = ticad_model::NetId(2);
        placed.reference = "R99".into();

        assert_eq!(compare_footprint(&placed, &lib_fp, &board.layer_pairs), None);

        // Mutating a B.Cu pad layer or position is still caught.
        placed.pads[0].pos.x += 50_000;
        let diff = compare_footprint(&placed, &lib_fp, &board.layer_pairs).unwrap();
        assert!(diff.contains("pad 1 position differs"), "got: {diff}");
        let _ = &mut board;
    }

    #[test]
    fn engine_check_library_footprints_runs_on_job_and_reads_once_per_lib_id() {
        let dir = std::env::temp_dir().join(format!("ticad-lib-cmp-{}", std::process::id()));
        let pretty = dir.join("TestLib.pretty");
        std::fs::create_dir_all(&pretty).unwrap();
        std::fs::write(pretty.join("R_0603.kicad_mod"), LIB_FP).unwrap();
        std::fs::write(pretty.join("Broken.kicad_mod"), "(not a valid footprint").unwrap();

        let pcb = dir.join("board.kicad_pcb");
        std::fs::write(
            &pcb,
            r#"(kicad_pcb (version 20240108) (generator "pcbnew")
  (layers (0 "F.Cu" signal) (31 "B.Cu" signal) (44 "Edge.Cuts" user))
  (net 0 "")
  (footprint "TestLib:R_0603"
    (layer "F.Cu")
    (uuid "00000000-0000-0000-0000-000000000101")
    (at 10 10)
    (attr smd)
    (fp_line (start -1.5 -0.7) (end 1.5 -0.7) (stroke (width 0.12) (type solid)) (layer "F.SilkS") (uuid "00000000-0000-0000-0000-000000000104"))
    (pad "1" smd rect (at -0.8 0) (size 0.9 0.95) (layers "F.Cu" "F.Paste" "F.Mask") (uuid "00000000-0000-0000-0000-000000000105"))
    (pad "2" smd rect (at 0.8 0) (size 0.9 0.95) (layers "F.Cu" "F.Paste" "F.Mask") (uuid "00000000-0000-0000-0000-000000000106"))
  )
  (footprint "TestLib:R_0603"
    (layer "F.Cu")
    (uuid "00000000-0000-0000-0000-000000000201")
    (at 20 10)
    (attr smd)
    (fp_line (start -1.5 -0.7) (end 1.5 -0.7) (stroke (width 0.12) (type solid)) (layer "F.SilkS") (uuid "00000000-0000-0000-0000-000000000204"))
    (pad "1" smd rect (at -0.8 0) (size 1.2 0.95) (layers "F.Cu" "F.Paste" "F.Mask") (uuid "00000000-0000-0000-0000-000000000205"))
    (pad "2" smd rect (at 0.8 0) (size 0.9 0.95) (layers "F.Cu" "F.Paste" "F.Mask") (uuid "00000000-0000-0000-0000-000000000206"))
  )
  (footprint "TestLib:MissingPart"
    (layer "F.Cu")
    (uuid "00000000-0000-0000-0000-000000000301")
    (at 30 10)
  )
  (footprint "TestLib:Broken"
    (layer "F.Cu")
    (uuid "00000000-0000-0000-0000-000000000401")
    (at 40 10)
  )
)"#,
        )
        .unwrap();

        let (board, _) = ticad_model::load(&pcb).unwrap();
        let libs = FootprintLibs::new(std::slice::from_ref(&dir), Some(&pcb));
        let mut read_counts: HashMap<PathBuf, usize> = HashMap::new();
        let cmp = compare_board_with(&board, &libs, &mut |path| {
            *read_counts.entry(path.to_path_buf()).or_default() += 1;
            std::fs::read_to_string(path)
        });
        assert_eq!(read_counts.get(&pretty.join("R_0603.kicad_mod")).copied(), Some(1));
        assert_eq!(cmp.statuses[0], LibraryFootprintStatus::Match);
        assert!(matches!(cmp.statuses[1], LibraryFootprintStatus::Mismatch(_)));
        assert_eq!(cmp.statuses[2], LibraryFootprintStatus::Missing);
        assert!(matches!(cmp.statuses[3], LibraryFootprintStatus::Unreadable(_)));

        let mut eng = Engine::new();
        eng.open(&pcb).unwrap();
        let v_batch = eng
            .check_library_footprints(std::slice::from_ref(&dir), DrcMode::Batch)
            .unwrap();
        assert_eq!(
            v_batch.iter().filter(|v| v.kind == "lib_footprint_mismatch").count(),
            1
        );
        assert_eq!(
            v_batch.iter().filter(|v| v.kind == "lib_footprint_issues").count(),
            2
        );
        // Online mode skips batch-only-by-default library checks.
        let v_online = eng
            .check_library_footprints(std::slice::from_ref(&dir), DrcMode::Online)
            .unwrap();
        assert!(v_online.is_empty());

        let _ = std::fs::remove_dir_all(&dir);
    }
}
