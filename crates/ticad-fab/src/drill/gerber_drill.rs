//! Gerber X2 drill and route file generator reading from [`super::DrillTable`]
//! (REQ_OUT_019, ARCH_OUT_003).
//!
//! Emits one Gerber X2 file per drill span and plating (or merged through-hole when
//! `merge_pth_npth` is enabled), carrying `TF.FileFunction` and `TA.AperFunction`
//! attributes (`ViaDrill`, `ComponentDrill`, `MechanicalDrill`, `BackDrill`) per the
//! Gerber Layer Format Specification. Round holes are flashed (`D03`) and slots are
//! written as draws (`D02` + `D01`) with a round aperture of the slot's minor diameter.

use crate::drill_cbore;
use crate::drill::spans::{SpanKind, group_by_span, span_file_function, span_file_stem};
use crate::drill::{DrillHit, DrillSpan, DrillTable, DrillTool, HoleOrigin};
use crate::framework::{Generator, OutputSink, Schema, SettingKind, Settings, Snapshot};
use crate::gerber::settings::{GerberSettings, GerberUnits};
use crate::gerber::writer::{Op, write_ops_gerber};
use crate::origin::{OutputOrigin, relative_point, resolve_drill_origin};
use ticad_geom::par::{NoCtx, par_items};
use ticad_model::Board;
use ticad_model::layer::LayerId;
use ticad_model::units::{Nm, Point};

/// Settings for [`GerberDrillGenerator`].
#[derive(Clone, Debug, PartialEq)]
pub struct GerberDrillSettings {
    /// Emit only PTH (`Some(true)`), only NPTH (`Some(false)`), or both (`None`).
    pub plated: Option<bool>,
    /// Merge plated and non-plated through-holes into one file (`{name}-drl.gbr`).
    pub merge_pth_npth: bool,
    /// Plating allowance in nm added to finished size for plated holes.
    pub plating_allowance_nm: Nm,
    /// Coordinate origin mode.
    pub origin: OutputOrigin,
    /// Coordinate units: millimetre or inch.
    pub units: GerberUnits,
    /// Integer digits in coordinate format (default 4 for mm, 2 for inch).
    pub integer_digits: u8,
    /// Decimal digits in coordinate format (default 6).
    pub decimal_digits: u8,
    /// Optional output label.
    pub name: Option<String>,
}

impl Default for GerberDrillSettings {
    fn default() -> Self {
        Self {
            plated: None,
            merge_pth_npth: false,
            plating_allowance_nm: 0,
            origin: OutputOrigin::Absolute,
            units: GerberUnits::Mm,
            integer_digits: 4,
            decimal_digits: 6,
            name: None,
        }
    }
}

impl GerberDrillSettings {
    /// Parse [`GerberDrillSettings`] from validated framework [`Settings`].
    pub fn from_settings(settings: &Settings) -> Result<Self, String> {
        let mut out = Self {
            plated: settings.get_bool("plated"),
            merge_pth_npth: settings.get_bool("merge_pth_npth").unwrap_or(false),
            plating_allowance_nm: settings
                .get_float("plating_allowance")
                .map(|mm| (mm * 1_000_000.0).round() as Nm)
                .unwrap_or(0),
            origin: OutputOrigin::from_settings(settings)?,
            name: settings.get_str("name").map(str::to_string),
            ..Self::default()
        };

        if let Some(u) = settings.get_str("units") {
            out.units = match u.to_ascii_lowercase().as_str() {
                "mm" | "millimetre" | "millimeter" | "metric" => GerberUnits::Mm,
                "inch" | "in" | "imperial" => {
                    out.integer_digits = 2;
                    GerberUnits::Inch
                }
                _ => return Err(format!("setting `units`: unknown Gerber units `{u}` (expected mm or inch)")),
            };
        }

        if let Some(cf) = settings.get_str("coordinate_format") {
            let sep = if cf.contains('.') { '.' } else { ':' };
            let (int_s, dec_s) = cf.split_once(sep).ok_or_else(|| {
                format!("invalid coordinate_format `{cf}`: expected `<int>.<dec>`")
            })?;
            let int_d: u8 = int_s
                .parse()
                .map_err(|_| format!("invalid integer digit count in coordinate_format `{cf}`"))?;
            let dec_d: u8 = dec_s
                .parse()
                .map_err(|_| format!("invalid decimal digit count in coordinate_format `{cf}`"))?;
            if !(1..=6).contains(&int_d) || !(1..=6).contains(&dec_d) {
                return Err(format!(
                    "coordinate_format `{cf}` digit counts must each be between 1 and 6"
                ));
            }
            out.integer_digits = int_d;
            out.decimal_digits = dec_d;
        }

        Ok(out)
    }

    fn to_gerber_settings(&self) -> GerberSettings {
        GerberSettings {
            name: self.name.clone(),
            x2: true,
            units: self.units,
            integer_digits: self.integer_digits,
            decimal_digits: self.decimal_digits,
            ..GerberSettings::default()
        }
    }
}

/// Gerber X2 drill and route file generator.
pub struct GerberDrillGenerator;

impl Generator for GerberDrillGenerator {
    fn id(&self) -> &'static str {
        "gerber_drill"
    }

    fn settings(&self) -> Schema {
        Schema::new()
            .field(
                "plated",
                SettingKind::Bool,
                "Emit only PTH (true) or NPTH (false); omit for both",
            )
            .field(
                "merge_pth_npth",
                SettingKind::Bool,
                "Merge plated and non-plated through-holes into one file",
            )
            .field(
                "plating_allowance",
                SettingKind::Float,
                "Plating allowance in mm added to finished size for plated holes",
            )
            .field(
                "origin",
                SettingKind::Text,
                "Coordinate origin: absolute (default), user, drill, or aux",
            )
            .field(
                "units",
                SettingKind::Text,
                "Coordinate units: mm (default) or inch",
            )
            .field(
                "coordinate_format",
                SettingKind::Text,
                "Coordinate digit format (e.g. 4.6 for mm, 2.6 for inch)",
            )
            .field("name", SettingKind::Text, "Optional output label")
    }

    fn generate(
        &self,
        snapshot: &Snapshot,
        settings: &Settings,
        sink: &mut OutputSink,
    ) -> Result<(), String> {
        let parsed = GerberDrillSettings::from_settings(settings)?;
        let origin = resolve_drill_origin(&snapshot.board, parsed.origin);
        for (file, text) in
            generate_gerber_drill_files(&snapshot.board, &snapshot.name, origin, &parsed)?
        {
            sink.push_text(file, text);
        }
        Ok(())
    }
}

fn through_span_for(copper: &[LayerId]) -> DrillSpan {
    let start = copper.first().copied().unwrap_or(LayerId::F_CU);
    let end = copper.last().copied().unwrap_or(LayerId::B_CU);
    DrillSpan { start, end }
}

fn gerber_drill_file_name(
    board_name: &str,
    span: DrillSpan,
    kind: SpanKind,
    plated_filter: Option<bool>,
    merge_pth_npth: bool,
) -> String {
    match kind {
        SpanKind::Through => {
            if merge_pth_npth {
                format!("{board_name}-drl.gbr")
            } else if plated_filter == Some(false) {
                format!("{board_name}-NPTH-drl.gbr")
            } else {
                format!("{board_name}-PTH-drl.gbr")
            }
        }
        SpanKind::Blind | SpanKind::Buried | SpanKind::Micro => {
            format!("{board_name}-{}-drl.gbr", span_file_stem(span))
        }
        SpanKind::BackDrill => {
            format!("{board_name}-{}-backdrill-drl.gbr", span_file_stem(span))
        }
        SpanKind::PostMachining => format!("{board_name}-{}-drl.gbr", drill_cbore::file_stem(span)),
    }
}

fn gerber_drill_file_function(
    board: &Board,
    span: DrillSpan,
    kind: SpanKind,
    plated_filter: Option<bool>,
) -> String {
    let copper = board.copper_stack();
    let n_copper = copper.len();
    if kind == SpanKind::Through && plated_filter == Some(false) {
        return format!("NonPlated,1,{n_copper},NPTH");
    }
    if matches!(kind, SpanKind::Micro | SpanKind::BackDrill) {
        let outer_top = copper.first().copied().unwrap_or(LayerId::F_CU);
        let outer_bottom = copper.last().copied().unwrap_or(LayerId::B_CU);
        let is_outer = |layer: LayerId| layer == outer_top || layer == outer_bottom;
        let blind_or_buried = if is_outer(span.start) || is_outer(span.end) {
            "Blind"
        } else {
            "Buried"
        };
        let idx = |layer: LayerId| -> usize {
            copper
                .iter()
                .position(|&l| l == layer)
                .map(|i| i + 1)
                .unwrap_or(1)
        };
        let from_idx = idx(span.start);
        let to_idx = idx(span.end);
        let plating = if kind == SpanKind::BackDrill {
            "NonPlated"
        } else {
            "Plated"
        };
        return format!("{plating},{from_idx},{to_idx},{blind_or_buried}");
    }
    span_file_function(board, span, kind, plated_filter)
}

fn aper_function_for(tool: &DrillTool, hit: &DrillHit) -> &'static str {
    if let Some(post) = &tool.post_machining {
        drill_cbore::aper_function(post.mode)
    } else if tool.back_drill.is_some() {
        "BackDrill"
    } else if !tool.plated {
        "MechanicalDrill"
    } else {
        match hit.origin {
            HoleOrigin::Via => "ViaDrill",
            HoleOrigin::Pad => "ComponentDrill",
        }
    }
}

fn render_gerber_drill_tools(
    tools: &[&DrillTool],
    file_function: &str,
    board_name: &str,
    origin: Point,
    gerber_settings: &GerberSettings,
) -> Result<String, String> {
    let mut ops = Vec::new();
    let mut cur_func: Option<&'static str> = None;

    for tool in tools {
        let mut hits: Vec<&DrillHit> = tool.hits.iter().collect();
        hits.sort_by_key(|h| h.order);
        for hit in hits {
            let func = aper_function_for(tool, hit);
            if cur_func != Some(func) {
                ops.push(Op::Function(Some(func)));
                cur_func = Some(func);
            }
            match hit.slot {
                None => ops.push(Op::Flash {
                    c: relative_point(hit.pos, origin),
                    dia: tool.tool_size,
                }),
                Some((a, b)) => ops.push(Op::Line {
                    a: relative_point(a, origin),
                    b: relative_point(b, origin),
                    w: tool.tool_size,
                }),
            }
        }
    }

    write_ops_gerber(&ops, file_function, "Positive", board_name, gerber_settings)
}

struct GerberDrillJob<'a> {
    filename: String,
    span: DrillSpan,
    kind: SpanKind,
    plated_filter: Option<bool>,
    tools: Vec<&'a DrillTool>,
}

/// Generate all Gerber X2 drill and route files for `board`, grouped by span and plating.
pub fn generate_gerber_drill_files(
    board: &Board,
    board_name: &str,
    origin: Point,
    settings: &GerberDrillSettings,
) -> Result<Vec<(String, String)>, String> {
    let table = DrillTable::from_board(board, settings.plating_allowance_nm);
    let groups = group_by_span(board, &table);
    let copper = board.copper_stack();
    let through = through_span_for(&copper);
    let gerber_settings = settings.to_gerber_settings();

    let mut jobs: Vec<GerberDrillJob<'_>> = Vec::new();

    let through_tools: Vec<&DrillTool> = groups
        .iter()
        .filter(|g| g.kind == SpanKind::Through)
        .flat_map(|g| g.tools.iter().copied())
        .collect();

    if settings.merge_pth_npth {
        let tools = through_tools
            .iter()
            .copied()
            .filter(|t| settings.plated.is_none_or(|p| t.plated == p))
            .collect();
        jobs.push(GerberDrillJob {
            filename: gerber_drill_file_name(
                board_name,
                through,
                SpanKind::Through,
                settings.plated,
                true,
            ),
            span: through,
            kind: SpanKind::Through,
            plated_filter: settings.plated,
            tools,
        });
    } else {
        let platings: Vec<bool> = match settings.plated {
            Some(p) => vec![p],
            None => vec![true, false],
        };
        for plated in platings {
            let tools = through_tools
                .iter()
                .copied()
                .filter(|t| t.plated == plated)
                .collect();
            jobs.push(GerberDrillJob {
                filename: gerber_drill_file_name(
                    board_name,
                    through,
                    SpanKind::Through,
                    Some(plated),
                    false,
                ),
                span: through,
                kind: SpanKind::Through,
                plated_filter: Some(plated),
                tools,
            });
        }
    }

    for group in groups {
        if group.kind == SpanKind::Through {
            continue;
        }
        let tools: Vec<&DrillTool> = group
            .tools
            .iter()
            .copied()
            .filter(|t| settings.plated.is_none_or(|p| t.plated == p))
            .collect();
        if tools.is_empty() {
            continue;
        }
        let plated_filter = if matches!(group.kind, SpanKind::BackDrill | SpanKind::PostMachining) {
            Some(false)
        } else {
            Some(true)
        };
        jobs.push(GerberDrillJob {
            filename: gerber_drill_file_name(
                board_name,
                group.span,
                group.kind,
                plated_filter,
                false,
            ),
            span: group.span,
            kind: group.kind,
            plated_filter,
            tools,
        });
    }

    let rendered: Vec<Result<(String, String), String>> = par_items(&jobs, &NoCtx, |_, job, _| {
        let file_function =
            gerber_drill_file_function(board, job.span, job.kind, job.plated_filter);
        let text = render_gerber_drill_tools(
            &job.tools,
            &file_function,
            board_name,
            origin,
            &gerber_settings,
        )?;
        Ok((job.filename.clone(), text))
    })
    .expect("no cancellation");

    rendered.into_iter().collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use ticad_model::board::LayerDef;

    fn four_layer_stack_board() -> Board {
        let mut board = Board::new();
        let in1 = LayerId::from_name("In1.Cu").unwrap();
        let in2 = LayerId::from_name("In2.Cu").unwrap();
        for id in [LayerId::F_CU, in1, in2, LayerId::B_CU] {
            board.layers.push(LayerDef {
                id,
                kind: "signal".into(),
                user_name: None,
                function: None,
            });
        }
        board
    }

    #[test]
    fn gerber_drill_file_function_maps_micro_and_backdrill_to_blind_or_buried() {
        let board = four_layer_stack_board();
        let in1 = LayerId::from_name("In1.Cu").unwrap();
        let in2 = LayerId::from_name("In2.Cu").unwrap();

        assert_eq!(
            gerber_drill_file_function(
                &board,
                DrillSpan {
                    start: LayerId::F_CU,
                    end: in1
                },
                SpanKind::Micro,
                Some(true),
            ),
            "Plated,1,2,Blind"
        );
        assert_eq!(
            gerber_drill_file_function(
                &board,
                DrillSpan {
                    start: in1,
                    end: in2
                },
                SpanKind::Micro,
                Some(true),
            ),
            "Plated,2,3,Buried"
        );
        assert_eq!(
            gerber_drill_file_function(
                &board,
                DrillSpan {
                    start: in2,
                    end: LayerId::B_CU
                },
                SpanKind::BackDrill,
                Some(false),
            ),
            "NonPlated,3,4,Blind"
        );
        assert_eq!(
            gerber_drill_file_function(
                &board,
                DrillSpan {
                    start: in1,
                    end: in2
                },
                SpanKind::BackDrill,
                Some(false),
            ),
            "NonPlated,2,3,Buried"
        );
        assert_eq!(
            gerber_drill_file_function(
                &board,
                DrillSpan {
                    start: LayerId::F_CU,
                    end: LayerId::B_CU
                },
                SpanKind::Through,
                Some(false),
            ),
            "NonPlated,1,4,NPTH"
        );
    }
}
