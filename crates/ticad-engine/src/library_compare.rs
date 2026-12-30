//! Library footprint comparison for DRC (`REQ_RUL_113`, `REQ_RUL_114`, `ARCH_DRC_006`).
//!
//! Resolves each placed footprint's `lib_id` once per run via [`FootprintLibs`] on a worker job,
//! compares it with the library source by [`ticad_lib::compare`] (the one comparison, which
//! `lib.compare` also lists), and hands the resulting [`LibraryComparison`] data to `ticad-drc`
//! so `ticad-drc` performs no file I/O.

use std::path::{Path, PathBuf};

use ticad_core::jobs::JobClass;
use ticad_drc::check::{Ctx, Registry};
use ticad_drc::checks::library::{LibraryComparison, LibraryFootprintStatus};
use ticad_drc::{DrcMode, DrcOptions, Violation};
use ticad_lib::compare::{compare_with_pairs, Difference, FootprintStatus, LibraryItem, Tolerance};
use ticad_model::footprint::Footprint;
use ticad_model::layerdefs::LayerPairs;
use ticad_model::Board;

use crate::structure::FootprintLibs;
use crate::{pipeline, Engine, EngineError};

/// The first difference that makes `placed` a library mismatch against `lib_fp`, without its
/// values (`lib.compare` lists those), or `None` if they match.
pub fn compare_footprint(
    placed: &Footprint,
    lib_fp: &Footprint,
    pairs: &LayerPairs,
) -> Option<String> {
    mismatch(&compare_with_pairs(placed, lib_fp, pairs, &Tolerance::default()))
}

fn mismatch(differences: &[Difference]) -> Option<String> {
    differences.iter().find(|d| d.check).map(Difference::summary)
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
    let statuses = differences_with(board, libs, &Tolerance::default(), |_| true, read_file)
        .into_iter()
        .map(|(_, status)| match status {
            FootprintStatus::Unlinked | FootprintStatus::Same => LibraryFootprintStatus::Match,
            FootprintStatus::Differs(d) => {
                mismatch(&d).map_or(LibraryFootprintStatus::Match, LibraryFootprintStatus::Mismatch)
            }
            FootprintStatus::Missing => LibraryFootprintStatus::Missing,
            FootprintStatus::Unreadable(why) => LibraryFootprintStatus::Unreadable(why),
        })
        .collect();
    LibraryComparison::new(statuses)
}

/// Every difference of the footprints `include` accepts (by index) from their library sources,
/// as `lib.compare` lists them.
pub fn differences(
    board: &Board,
    libs: &FootprintLibs,
    tolerance: &Tolerance,
    include: impl Fn(usize) -> bool,
) -> Vec<(usize, FootprintStatus)> {
    differences_with(board, libs, tolerance, include, &mut |path| std::fs::read_to_string(path))
}

fn differences_with<F>(
    board: &Board,
    libs: &FootprintLibs,
    tolerance: &Tolerance,
    include: impl Fn(usize) -> bool,
    read_file: &mut F,
) -> Vec<(usize, FootprintStatus)>
where
    F: FnMut(&Path) -> Result<String, std::io::Error>,
{
    ticad_lib::compare::compare_board(board, tolerance, include, |lib_id| {
        let Ok(path) = libs.find(lib_id) else {
            return LibraryItem::Missing;
        };
        let src = match read_file(&path) {
            Ok(s) => s,
            Err(e) => return LibraryItem::Unreadable(e.to_string()),
        };
        match ticad_model::read::read_footprint_file(&src) {
            Ok((f, _)) => LibraryItem::Found(Box::new(f)),
            Err(e) => LibraryItem::Unreadable(e.to_string()),
        }
    })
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
    use std::collections::HashMap;
    use ticad_model::LayerId;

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
        // Hand-written B.Cu footprint s-expression as KiCad saves it (mirrored in Y, B.* layers,
        // rotated 135 deg, with nets and modified text positions/values).
        let board = ticad_model::read::from_sexpr(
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
  (footprint "TestLib:R_0603"
    (layer "B.Cu")
    (uuid "00000000-0000-0000-0000-000000000501")
    (at 42 -17.5 135)
    (attr smd)
    (property "Reference" "R99" (at 1.5 2.5 135) (layer "B.SilkS") (uuid "00000000-0000-0000-0000-000000000502") (effects (justify mirror)))
    (property "Value" "10k" (at 0 -2 135) (layer "B.Fab") (uuid "00000000-0000-0000-0000-000000000503") (effects (justify mirror)))
    (fp_line (start -1.5 0.7) (end 1.5 0.7) (stroke (width 0.12) (type solid)) (layer "B.SilkS") (uuid "00000000-0000-0000-0000-000000000504"))
    (pad "1" smd rect (at -0.8 0 135) (size 0.9 0.95) (layers "B.Cu" "B.Paste" "B.Mask") (net 1 "VCC") (uuid "00000000-0000-0000-0000-000000000505"))
    (pad "2" smd rect (at 0.8 0 135) (size 0.9 0.95) (layers "B.Cu" "B.Paste" "B.Mask") (net 2 "GND") (uuid "00000000-0000-0000-0000-000000000506"))
  )
)"#,
            )
            .unwrap(),
        )
        .unwrap();
        let mut placed = board.footprints[0].clone();
        assert_eq!(placed.layer, LayerId::B_CU);
        assert_eq!(compare_footprint(&placed, &lib_fp, &board.layer_pairs), None);

        // Mutating a B.Cu pad position is still caught.
        placed.pads[0].pos.x += 50_000;
        let diff = compare_footprint(&placed, &lib_fp, &board.layer_pairs).unwrap();
        assert!(diff.contains("pad 1 position differs"), "got: {diff}");
    }

    #[test]
    fn corpus_footprints_match_real_kicad_library_mod_files() {
        let pcb = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../corpus/boards/pic_programmer/pic_programmer.kicad_pcb");
        let (board, _) = ticad_model::load(&pcb).unwrap();

        // Real KiCad library .kicad_mod for Jumper:SolderJumper-2_P1.3mm_Open_TrianglePad1.0x1.5mm:
        // tests B.Cu custom-polygon pads, fp_rect corner order, reordered fp_lines,
        // board-side clearance override, and exclude_from_pos_files attribute difference.
        let jumper_mod = r#"(footprint "SolderJumper-2_P1.3mm_Open_TrianglePad1.0x1.5mm"
	(version 20260206)
	(generator "pcbnew")
	(layer "F.Cu")
	(zone_connect 1)
	(attr exclude_from_pos_files exclude_from_bom allow_soldermask_bridges)
	(fp_rect (start -1.225 -0.75) (end 1.225 0.75) (stroke (width 0) (type default)) (fill yes) (layer "F.Mask"))
	(fp_line (start -1.4 -1) (end 1.4 -1) (stroke (width 0.12) (type solid)) (layer "F.SilkS"))
	(fp_line (start -1.4 1) (end -1.4 -1) (stroke (width 0.12) (type solid)) (layer "F.SilkS"))
	(fp_line (start 1.4 -1) (end 1.4 1) (stroke (width 0.12) (type solid)) (layer "F.SilkS"))
	(fp_line (start 1.4 1) (end -1.4 1) (stroke (width 0.12) (type solid)) (layer "F.SilkS"))
	(fp_line (start -1.65 -1.25) (end -1.65 1.25) (stroke (width 0.05) (type solid)) (layer "F.CrtYd"))
	(fp_line (start -1.65 -1.25) (end 1.65 -1.25) (stroke (width 0.05) (type solid)) (layer "F.CrtYd"))
	(fp_line (start 1.65 1.25) (end -1.65 1.25) (stroke (width 0.05) (type solid)) (layer "F.CrtYd"))
	(fp_line (start 1.65 1.25) (end 1.65 -1.25) (stroke (width 0.05) (type solid)) (layer "F.CrtYd"))
	(pad "1" smd custom (at -0.725 0) (size 0.3 0.3) (layers "F.Cu" "F.Mask") (zone_connect 2) (thermal_bridge_angle 45) (options (clearance outline) (anchor rect)) (primitives (gr_poly (pts (xy 1 0) (xy 0.5 0.75) (xy -0.5 0.75) (xy -0.5 -0.75) (xy 0.5 -0.75)) (width 0) (fill yes))))
	(pad "2" smd custom (at 0.725 0) (size 0.3 0.3) (layers "F.Cu" "F.Mask") (zone_connect 2) (thermal_bridge_angle 45) (options (clearance outline) (anchor rect)) (primitives (gr_poly (pts (xy 0.5 0.75) (xy -0.65 0.75) (xy -0.15 0) (xy -0.65 -0.75) (xy 0.5 -0.75)) (width 0) (fill yes))))
)"#;
        let (lib_jp1, _) = ticad_model::read::read_footprint_file(jumper_mod).unwrap();
        let jp1 = board.footprints.iter().find(|f| f.reference == "JP1").expect("JP1");
        assert_eq!(compare_footprint(jp1, &lib_jp1, &board.layer_pairs), None);

        // Real KiCad library .kicad_mod for LED_THT:LED_D5.0mm:
        // tests reordered fp_arc / fp_line / fp_circle graphics on a 180-deg rotated F.Cu footprint.
        let led_mod = r#"(footprint "LED_D5.0mm"
	(version 20260206)
	(generator "kicad-footprint-generator")
	(layer "F.Cu")
	(attr through_hole)
	(fp_line (start -1.29 -1.545) (end -1.29 1.545) (stroke (width 0.12) (type solid)) (layer "F.SilkS"))
	(fp_arc (start -1.29 -1.54483) (mid 2.071779 -2.880495) (end 4.26 0) (stroke (width 0.12) (type solid)) (layer "F.SilkS"))
	(fp_arc (start 4.26 0) (mid 2.071779 2.880495) (end -1.29 1.54483) (stroke (width 0.12) (type solid)) (layer "F.SilkS"))
	(fp_circle (center 1.27 0) (end 3.77 0) (stroke (width 0.12) (type solid)) (fill no) (layer "F.SilkS"))
	(fp_rect (start -1.94 -3.21) (end 4.49 3.21) (stroke (width 0.05) (type solid)) (fill no) (layer "F.CrtYd"))
	(fp_line (start -1.23 -1.469694) (end -1.23 1.469694) (stroke (width 0.1) (type solid)) (layer "F.Fab"))
	(fp_arc (start -1.23 -1.469694) (mid 4.17 0) (end -1.23 1.469694) (stroke (width 0.1) (type solid)) (layer "F.Fab"))
	(fp_circle (center 1.27 0) (end 3.77 0) (stroke (width 0.1) (type solid)) (fill no) (layer "F.Fab"))
	(pad "1" thru_hole rect (at 0 0) (size 1.8 1.8) (drill 0.9) (layers "*.Cu" "*.Mask"))
	(pad "2" thru_hole circle (at 2.54 0) (size 1.8 1.8) (drill 0.9) (layers "*.Cu" "*.Mask"))
)"#;
        let (lib_led, _) = ticad_model::read::read_footprint_file(led_mod).unwrap();
        let d8 = board.footprints.iter().find(|f| f.reference == "D8").expect("D8");
        assert_eq!(compare_footprint(d8, &lib_led, &board.layer_pairs), None);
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
