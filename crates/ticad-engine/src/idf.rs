//! The `export.idf` generator and the `import.idf` commit (REQ_LIB_141, REQ_LIB_142,
//! ARCH_MCAD_001). The file format is in `ticad_interop::idf`.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use ticad_core::ops::{flip_footprint_in_place, place_footprint_in_place, FlipAxis, ItemRef};
use ticad_core::ops::BoardPart;
use ticad_core::Op;
use ticad_fab::framework::{Generator, OutputSink, Schema, SettingKind, Settings, Snapshot};
use ticad_interop::idf::{self, Edge, Units};
use ticad_model::board::{Graphic, GraphicGeom, Shape};
use ticad_model::{Board, Item, ItemKind, LayerId, NetId};

use crate::{Engine, EngineError};

/// The stroke width of new outline graphics when the import removes none.
const EDGE_WIDTH: i64 = 100_000;

/// The IDF 3.0 output generator: `{name}.emn` and `{name}.emp`.
pub struct IdfGenerator;

/// This function writes both files into `sink` and returns a summary with notes.
fn emit(board: &Board, name: &str, units: Units, sink: &mut OutputSink) -> Result<String, String> {
    let (data, notes) = idf::from_board(board, name, units).map_err(|e| e.0)?;
    let (emn, emp) = idf::format(&data);
    sink.push_text(format!("{name}.emn"), emn);
    sink.push_text(format!("{name}.emp"), emp);
    let mut out = format!(
        "{} cut-out(s), {} drilled hole(s), {} keep-out(s), {} component(s)",
        data.outline.len().saturating_sub(1),
        data.holes.len(),
        data.keepouts.len(),
        data.placements.len()
    );
    for n in notes {
        let _ = write!(out, "\nnote: {n}");
    }
    Ok(out)
}

impl Generator for IdfGenerator {
    fn id(&self) -> &str {
        "idf"
    }

    fn settings(&self) -> Schema {
        Schema::new().field("units", SettingKind::Text, "mm (the default) or thou")
    }

    fn generate(&self, snapshot: &Snapshot, settings: &Settings, sink: &mut OutputSink) -> Result<(), String> {
        let units = parse_units(settings.get_str("units").unwrap_or("mm"))?;
        emit(&snapshot.board, &snapshot.name, units, sink).map(|_| ())
    }
}

fn parse_units(s: &str) -> Result<Units, String> {
    Units::parse(s).ok_or_else(|| format!("unknown units '{s}': use mm or thou"))
}

/// This function returns the `.emn` path for a user path.
fn emn_path(path: &Path) -> Result<PathBuf, EngineError> {
    if path.as_os_str().is_empty() {
        return Err(EngineError("IDF file path must not be empty".into()));
    }
    match path.extension() {
        None => Ok(path.with_extension("emn")),
        Some(e) if e.eq_ignore_ascii_case("emn") => Ok(path.to_path_buf()),
        Some(_) => Err(EngineError(format!("{}: the IDF board file ends in .emn", path.display()))),
    }
}

impl Engine {
    /// This function writes the open board to an `.emn` file at `path` and an `.emp` file beside
    /// the board file.
    pub fn export_idf(&self, path: &Path, units: &str) -> Result<String, EngineError> {
        let path = emn_path(path)?;
        let units = parse_units(units).map_err(EngineError)?;
        let name = path.file_stem().map_or_else(|| "board".into(), |n| n.to_string_lossy().into_owned());
        let snap = self.snapshot()?;
        let mut sink = OutputSink::new();
        let summary = emit(&snap.board, &name, units, &mut sink).map_err(EngineError)?;
        let emp = path.with_extension("emp");
        for (file, target) in sink.into_files().into_iter().zip([&path, &emp]) {
            std::fs::write(target, file.bytes).map_err(|e| EngineError(format!("{}: {e}", target.display())))?;
        }
        Ok(format!("exported {} and {}: {summary}", path.display(), emp.display()))
    }

    /// This function updates the board outline and the component placements from an IDF board
    /// file, as one commit. An existing `.emp` file with the same stem is also read.
    pub fn import_idf(&mut self, path: &Path) -> Result<String, EngineError> {
        // MCAD tools also write board files as `.brd` or `.bdf`, so any extension is read.
        let path = if path.extension().is_some() { path.to_path_buf() } else { emn_path(path)? };
        let read = |p: &Path| std::fs::read_to_string(p).map_err(|e| EngineError(format!("{}: {e}", p.display())));
        let emn = read(&path)?;
        let emp_path = path.with_extension("emp");
        let emp = if emp_path.exists() { read(&emp_path)? } else { String::new() };
        let data = idf::read(&emn, &emp).map_err(|e| EngineError(e.0))?;

        let snap = self.snapshot()?;
        let board = &snap.board;
        let plan = idf::plan_placements(board, &data);
        let mut after: Board = (**board).clone();
        let pairs = after.layer_pairs.clone();
        let mut ops = Vec::new();
        for m in &plan.moves {
            let missing = || EngineError(format!("no footprint {}", m.reference));
            let id = after.footprints.by_key(&m.reference).ok_or_else(missing)?;
            let f = after.footprints.get_mut(id).ok_or_else(missing)?;
            if m.flip {
                flip_footprint_in_place(f, FlipAxis::TopBottom, &pairs);
                ops.push(Op::FlipFootprint { reference: m.reference.clone(), axis: FlipAxis::TopBottom });
            }
            place_footprint_in_place(f, m.pos, m.angle);
            ops.push(Op::PlaceFootprint { reference: m.reference.clone(), pos: m.pos, angle: m.angle });
        }

        let mut outline = idf::plan_outline(board, &after, &data).map_err(|e| EngineError(e.0))?;
        let locked: Vec<&String> = outline.remove.iter().filter(|u| ticad_core::lock::is_locked(board, u)).collect();
        if !locked.is_empty() {
            outline.notes.push(format!("{} outline graphic(s) are locked: the outline is unchanged", locked.len()));
            outline.remove.clear();
            outline.add.clear();
        }
        let width = board.graphics.iter().find(|g| outline.remove.contains(&g.uuid)).map_or(EDGE_WIDTH, |g| g.width);
        for uuid in &outline.remove {
            ops.push(Op::Remove(ItemRef::new(ItemKind::Graphic, uuid.clone())));
        }
        let mut added = Vec::new();
        for e in &outline.add {
            let shape = match *e {
                Edge::Line(a, b) => Shape::Segment { a, b },
                Edge::Arc(start, mid, end) => Shape::Arc { start, mid, end },
                Edge::Circle(center, radius) => Shape::Circle { center, radius },
            };
            let uuid = ticad_core::new_uuid();
            added.push(uuid.clone());
            ops.push(Op::Add(Item::Graphic(Graphic {
                geom: GraphicGeom::Simple(shape),
                layer: LayerId::EDGE_CUTS,
                width,
                filled: false,
                net: NetId::NONE,
                uuid,
            })));
        }
        // New outline graphics take over the ownership of the ones they replace (REQ_LIB_152).
        if outline.remove.iter().any(|u| board.mechanical_owner.contains(u)) {
            let mut next = board.mechanical_owner.clone();
            next.retain(|u| !outline.remove.contains(u));
            next.extend(added);
            ops.push(Op::SetBoardPart(BoardPart::MechanicalOwner(next)));
        }

        let outline_changed = !outline.remove.is_empty() || !outline.add.is_empty();
        let mut out = format!(
            "imported {}: {} component(s) moved, outline {}",
            path.display(),
            plan.moves.len(),
            if outline_changed { "updated" } else { "unchanged" }
        );
        for (label, refs) in [
            ("not on the board", &plan.unmatched_file),
            ("not in the file", &plan.unmatched_board),
            ("locked, not moved", &plan.locked),
            ("duplicate reference, not moved", &plan.ambiguous),
        ] {
            if !refs.is_empty() {
                let _ = write!(out, "\n{label}: {}", refs.join(", "));
            }
        }
        // A thou file rounds the thickness to 2.54 nm.
        if (data.thickness - board.stack.total_thickness()).abs() > 1_000 {
            let _ = write!(out, "\nnote: the file's board thickness differs and is not applied");
        }
        for n in &outline.notes {
            let _ = write!(out, "\nnote: {n}");
        }
        drop(snap);
        if !ops.is_empty() {
            self.apply_mechanical_exchange("Import IDF", ops)?;
            self.scene = None;
            self.discard_route();
            self.invalidate_drc();
        }
        Ok(out)
    }
}

/// This function adds the IDF generator to a fabrication output registry.
pub(crate) fn register_generator(reg: &mut ticad_fab::framework::Registry) -> Result<(), String> {
    reg.register_arc(Arc::new(IdfGenerator))
}
