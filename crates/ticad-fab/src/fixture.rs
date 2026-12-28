//! Excellon drill files for a test fixture, from the designated test points (REQ_OUT_087,
//! ARCH_OUT_011).
//!
//! One file per board side. Each test point of a side is one hole, at the centre of its copper,
//! drilled with the tool that the user's probe table gives for its pad size. The non-plated holes
//! of the footprints named as tooling holes are in both files. The bottom file is mirrored in X
//! about the output origin unless the `mirror_bottom` setting is `false`, and each file header
//! states the convention it uses.
//!
//! Probe limits are not checked here: that is the job of the manufacturability checks.

use std::collections::{BTreeMap, BTreeSet};

use crate::drill::excellon::{render_excellon_tools, ExcellonSettings};
use crate::drill::{DrillHit, DrillSpan, DrillTool, HoleOrigin, HoleShape};
use crate::framework::{Generator, OutputSink, Schema, SettingKind, Settings, Snapshot};
use crate::origin::resolve_drill_origin;
use ticad_model::layer::LayerId;
use ticad_model::units::{Nm, Point};
use ticad_model::Board;

/// One entry of the probe table: test point pads of at least `min_pad` get a `drill` hole.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Probe {
    min_pad: Nm,
    drill: Nm,
}

/// Parse the `probes` setting, `"<smallest pad size>:<drill diameter>"` in mm per entry. The
/// result is sorted by pad size.
fn parse_probes(entries: &[&str]) -> Result<Vec<Probe>, String> {
    let mm = |s: &str| {
        let v: f64 = s.trim().parse().ok()?;
        (v.is_finite() && (0.0..=1000.0).contains(&v)).then(|| (v * 1_000_000.0).round() as Nm)
    };
    let mut probes = Vec::with_capacity(entries.len());
    for entry in entries {
        let probe = entry
            .split_once(':')
            .and_then(|(pad, drill)| Some(Probe { min_pad: mm(pad)?, drill: mm(drill)? }))
            .filter(|p| p.drill > 0)
            .ok_or_else(|| {
                format!("invalid probe `{entry}`: expected `<pad size>:<drill diameter>` in mm")
            })?;
        probes.push(probe);
    }
    if probes.is_empty() {
        return Err("the probe table `probes` is empty".to_string());
    }
    probes.sort_by_key(|p| p.min_pad);
    if probes.windows(2).any(|w| w[0].min_pad == w[1].min_pad) {
        return Err("the probe table `probes` lists a pad size twice".to_string());
    }
    Ok(probes)
}

/// One hole of the fixture, before tools are assigned.
#[derive(Clone, Copy)]
struct Hole {
    drill: Nm,
    pos: Point,
    slot: Option<(Point, Point)>,
    origin: HoleOrigin,
}

/// The holes for the test points of `side` (`F.Cu` or `B.Cu`): vias first, then pads.
fn probe_holes(board: &Board, side: LayerId, probes: &[Probe]) -> Result<Vec<Hole>, String> {
    let vias = board
        .vias
        .iter()
        .filter(|v| v.padstack.test_point.is_some_and(|t| t.layer == side))
        .map(|v| (v.pos, v.size_on(side), HoleOrigin::Via, "via"));
    let pads = board.footprints.iter().flat_map(|f| {
        f.pads
            .iter()
            .filter(|p| p.test_point().is_some_and(|t| t.layer == side))
            .map(move |p| {
                let (w, h) = p.size_on(side);
                (p.pos, w.min(h), HoleOrigin::Pad, f.reference.as_str())
            })
    });
    vias.chain(pads)
        .map(|(pos, size, origin, owner)| {
            let probe = probes.iter().rev().find(|p| p.min_pad <= size).ok_or_else(|| {
                let mm = |n: Nm| n as f64 / 1e6;
                format!(
                    "no probe for the {} mm test point of {owner} at ({}, {}) mm",
                    mm(size),
                    mm(pos.x),
                    mm(pos.y)
                )
            })?;
            Ok(Hole { drill: probe.drill, pos, slot: None, origin })
        })
        .collect()
}

/// The non-plated holes of the footprints whose reference is in `references`.
fn tooling_holes(board: &Board, references: &[&str]) -> Result<Vec<Hole>, String> {
    let mut holes = Vec::new();
    for reference in references.iter().collect::<BTreeSet<_>>() {
        let before = holes.len();
        for f in board.footprints.iter().filter(|f| f.reference == *reference) {
            for p in f.pads.iter().filter(|p| !p.is_plated()) {
                let Some(d) = &p.drill else { continue };
                let (w, h) = d.size;
                let width = w.min(h);
                if width <= 0 {
                    continue;
                }
                let centre = p.pos + d.offset.rotated(p.angle);
                let half = Point::new((w - width) / 2, (h - width) / 2).rotated(p.angle);
                holes.push(Hole {
                    drill: width,
                    pos: centre,
                    slot: (w != h).then(|| (centre - half, centre + half)),
                    origin: HoleOrigin::Pad,
                });
            }
        }
        if holes.len() == before {
            return Err(format!("tooling hole `{reference}`: no footprint with a non-plated hole"));
        }
    }
    Ok(holes)
}

/// `p` mirrored in X about `origin`.
fn mirror(p: Point, origin: Point) -> Point {
    Point::new(2 * origin.x - p.x, p.y)
}

/// Generator of the fixture drill files, `<name>-fixture-top.drl` and `<name>-fixture-bottom.drl`.
pub struct FixtureDrillGenerator;

impl Generator for FixtureDrillGenerator {
    fn id(&self) -> &str {
        "fixture_drill"
    }

    fn settings(&self) -> Schema {
        Schema::new()
            .required(
                "probes",
                SettingKind::TextList,
                "Probe table: `<smallest pad size>:<drill diameter>` in mm per entry",
            )
            .field(
                "tooling_holes",
                SettingKind::TextList,
                "References of the footprints whose non-plated holes are tooling holes",
            )
            .field(
                "mirror_bottom",
                SettingKind::Bool,
                "Mirror the bottom file in X about the origin (default true)",
            )
            .field("origin", SettingKind::Text, "Coordinate origin: absolute (default), user, drill, or aux")
            .field("units", SettingKind::Text, "Coordinate units: mm (default) or inch")
            .field(
                "zero_suppression",
                SettingKind::Text,
                "Zero suppression: decimal (default), leading, trailing, or none",
            )
            .field(
                "coordinate_format",
                SettingKind::Text,
                "Coordinate digit format (e.g. 3.3 for mm, 2.4 for inch)",
            )
            .field(
                "slot_mode",
                SettingKind::Text,
                "Slotted tooling holes: g85 (default) or routed",
            )
            .field("name", SettingKind::Text, "Optional output label")
    }

    fn generate(
        &self,
        snapshot: &Snapshot,
        settings: &Settings,
        sink: &mut OutputSink,
    ) -> Result<(), String> {
        let board = &snapshot.board;
        let excellon = ExcellonSettings::from_settings(settings)?;
        let origin = resolve_drill_origin(board, excellon.origin);
        let probes = parse_probes(&settings.get_str_list("probes").unwrap_or_default())?;
        let mirror_bottom = settings.get_bool("mirror_bottom").unwrap_or(true);
        let tooling = tooling_holes(
            board,
            &settings.get_str_list("tooling_holes").unwrap_or_default(),
        )?;
        let sides = [
            ("top", probe_holes(board, LayerId::F_CU, &probes)?),
            ("bottom", probe_holes(board, LayerId::B_CU, &probes)?),
        ];

        // Tool numbers are shared by both files. Tooling holes have their own tools, after the
        // probe tools, so that they can be told apart even when the diameters are equal.
        let mut numbers: BTreeMap<(bool, Nm), usize> = sides
            .iter()
            .flat_map(|(_, holes)| holes.iter().map(|h| ((false, h.drill), 0)))
            .chain(tooling.iter().map(|h| ((true, h.drill), 0)))
            .collect();
        for (number, value) in (1..).zip(numbers.values_mut()) {
            *value = number;
        }
        let tooling_tools: Vec<String> = numbers
            .iter()
            .filter(|((is_tooling, _), _)| *is_tooling)
            .map(|(_, number)| format!("T{number}"))
            .collect();
        let tooling_tools = if tooling_tools.is_empty() {
            "none".to_string()
        } else {
            tooling_tools.join(" ")
        };

        let copper = board.copper_stack();
        let through = DrillSpan {
            start: copper.first().copied().unwrap_or(LayerId::F_CU),
            end: copper.last().copied().unwrap_or(LayerId::B_CU),
        };

        for (side, holes) in sides {
            let mirrored = side == "bottom" && mirror_bottom;
            let place = |p: Point| if mirrored { mirror(p, origin) } else { p };
            let tools: Vec<DrillTool> = numbers
                .iter()
                .filter_map(|(&(is_tooling, drill), &number)| {
                    let source = if is_tooling { &tooling } else { &holes };
                    let hits: Vec<DrillHit> = source
                        .iter()
                        .enumerate()
                        .filter(|(_, h)| h.drill == drill)
                        .map(|(order, h)| DrillHit {
                            pos: place(h.pos),
                            slot: h.slot.map(|(a, b)| (place(a), place(b))),
                            origin: h.origin,
                            order,
                        })
                        .collect();
                    (!hits.is_empty()).then(|| DrillTool {
                        number,
                        symbol: String::new(),
                        tool_size: drill,
                        finished_size: drill,
                        tolerance: None,
                        plated: false,
                        span: through,
                        shape: if hits.iter().any(|h| h.slot.is_some()) {
                            HoleShape::Slot
                        } else {
                            HoleShape::Round
                        },
                        quantity: hits.len(),
                        back_drill: None,
                        post_machining: None,
                        hits,
                    })
                })
                .collect();
            let text = render_excellon_tools(
                &tools.iter().collect::<Vec<_>>(),
                "Other,TestFixture",
                false,
                None,
                origin,
                &excellon,
            )?;
            let convention = if mirrored {
                "X negated about the output origin, as seen from the bottom of the board"
            } else {
                "none, coordinates are seen from the top of the board"
            };
            let header = format!(
                "M48\n; Test fixture drill file: {side} side\n; Mirror: {convention}\n\
                 ; Tooling hole tools: {tooling_tools}\n"
            );
            sink.push_text(
                format!("{}-fixture-{side}.drl", snapshot.name),
                text.replacen("M48\n", &header, 1),
            );
        }
        Ok(())
    }
}
