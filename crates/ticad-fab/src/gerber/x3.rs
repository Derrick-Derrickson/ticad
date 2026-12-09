//! Gerber X3 component layer generator (REQ_OUT_004, ARCH_OUT_002).
//!
//! Emits one Gerber X3 component file per board side (`F_Component` for top, `B_Component` for
//! bottom) in the 4.6 millimetre format, following the Ucamco Gerber Layer Format Specification
//! for component layers:
//! - `%TF.FileFunction,Component,L1,Top*%` / `%TF.FileFunction,Component,L<N>,Bot*%`
//! - `%TA.AperFunction,ComponentMain*%` and `ComponentPin`
//! - `%TO.C`, `%TO.CRot`, `%TO.CMfr`, `%TO.CMPN`, `%TO.CFtp`, `%TO.CVal`, `%TO.CMnt`
//! - `%TO.P,<ref>,<pin>[,<function>]*%` and `%TO.N,<net>*%` on each pin flash

use crate::framework::{Generator, OutputSink, Schema, SettingKind, Settings, Snapshot};
use crate::natural_key;
use crate::origin::{relative_point, resolve_placement_origin, OutputOrigin};
use crate::variant::{add_variant_settings, components_for_output, OutputComponent};
use std::fmt::Write as _;
use ticad_model::{Board, LayerId, Point};

/// Default candidate field names for manufacturer (`.CMfr`) when `mfr_field` is unset.
const DEFAULT_MFR_FIELDS: &[&str] = &["Manufacturer", "Mfr"];

/// Default candidate field names for manufacturer part number (`.CMPN`) when `mpn_field` is unset.
const DEFAULT_MPN_FIELDS: &[&str] = &["MPN", "PartNumber"];

/// Gerber X3 component-layer generator (`"gerber_x3"`).
pub struct GerberX3Generator;

impl Generator for GerberX3Generator {
    fn id(&self) -> &'static str {
        "gerber_x3"
    }

    fn settings(&self) -> Schema {
        add_variant_settings(
            Schema::new()
                .field(
                    "origin",
                    SettingKind::Text,
                    "Coordinate origin: absolute (default), user, placement, or aux",
                )
                .field(
                    "mfr_field",
                    SettingKind::Text,
                    "Component field name mapped to .CMfr (default: Manufacturer or Mfr)",
                )
                .field(
                    "mpn_field",
                    SettingKind::Text,
                    "Component field name mapped to .CMPN (default: MPN or PartNumber)",
                )
                .field("name", SettingKind::Text, "Optional output label"),
        )
    }

    fn generate(
        &self,
        snapshot: &Snapshot,
        settings: &Settings,
        sink: &mut OutputSink,
    ) -> Result<(), String> {
        let board = &snapshot.board;
        let origin = resolve_placement_origin(board, OutputOrigin::from_settings(settings)?);
        let mfr_field = settings.get_str("mfr_field");
        let mpn_field = settings.get_str("mpn_field");
        let components = components_for_output(snapshot, settings)?;

        let mut top: Vec<&OutputComponent> = Vec::new();
        let mut bottom: Vec<&OutputComponent> = Vec::new();
        for comp in &components {
            if comp.exclude_from_pos_files {
                continue;
            }
            if comp.footprint.layer == LayerId::B_CU {
                bottom.push(comp);
            } else {
                top.push(comp);
            }
        }
        top.sort_by_key(|c| natural_key(&c.footprint.reference));
        bottom.sort_by_key(|c| natural_key(&c.footprint.reference));

        let bottom_layer_num = board.copper_stack().len().max(2);
        let top_text = render_side(
            board,
            &top,
            1,
            true,
            origin,
            &snapshot.name,
            mfr_field,
            mpn_field,
        );
        let bot_text = render_side(
            board,
            &bottom,
            bottom_layer_num,
            false,
            origin,
            &snapshot.name,
            mfr_field,
            mpn_field,
        );

        sink.push_text(format!("{}-F_Component.gbr", snapshot.name), top_text);
        sink.push_text(format!("{}-B_Component.gbr", snapshot.name), bot_text);
        Ok(())
    }
}

/// Render a single board side's Gerber X3 component file.
#[allow(clippy::too_many_arguments)]
pub fn gerber_x3_side(
    board: &Board,
    components: &[&OutputComponent],
    side_top: bool,
    origin: Point,
    name: &str,
    mfr_field: Option<&str>,
    mpn_field: Option<&str>,
) -> String {
    let layer_num = if side_top {
        1
    } else {
        board.copper_stack().len().max(2)
    };
    render_side(
        board, components, layer_num, side_top, origin, name, mfr_field, mpn_field,
    )
}

#[allow(clippy::too_many_arguments)]
fn render_side(
    board: &Board,
    components: &[&OutputComponent],
    layer_num: usize,
    side_top: bool,
    origin: Point,
    name: &str,
    mfr_field: Option<&str>,
    mpn_field: Option<&str>,
) -> String {
    let side_tag = if side_top { "Top" } else { "Bot" };
    let mut out = String::new();
    let _ = writeln!(
        out,
        "%TF.GenerationSoftware,ticad,ticad,{}*%",
        env!("CARGO_PKG_VERSION")
    );
    let _ = writeln!(out, "%TF.FileFunction,Component,L{layer_num},{side_tag}*%");
    out.push_str("%TF.FilePolarity,Positive*%\n");
    out.push_str("%TF.Part,Single*%\n");
    let _ = writeln!(
        out,
        "%TF.ProjectId,{},00000000-0000-0000-0000-000000000000,1*%",
        escape_attr(name)
    );
    out.push_str("%FSLAX46Y46*%\n%MOMM*%\n%LPD*%\nG01*\nG75*\n");

    // Standard X3 component apertures
    out.push_str("%TA.AperFunction,ComponentMain*%\n");
    out.push_str("%ADD10C,0.300000*%\n");
    out.push_str("%TA.AperFunction,ComponentPin*%\n");
    out.push_str("%ADD11C,0.150000*%\n");
    out.push_str("%TD.AperFunction*%\n");

    for comp in components {
        write_component(&mut out, board, comp, origin, mfr_field, mpn_field);
    }

    out.push_str("M02*\n");
    out
}

fn write_component(
    out: &mut String,
    board: &Board,
    comp: &OutputComponent,
    origin: Point,
    mfr_field: Option<&str>,
    mpn_field: Option<&str>,
) {
    let f = &comp.footprint;
    let refdes = escape_attr(&f.reference);
    let ftp_name = f.lib_id.rsplit(':').next().unwrap_or(&f.lib_id);
    let val = comp
        .fields
        .get("Value")
        .map(String::as_str)
        .unwrap_or(&f.value);

    let _ = writeln!(out, "%TO.C,{refdes}*%");
    // Per Ucamco Gerber X3 spec, .CRot is always CCW viewed from the top of the board
    // (including for bottom-side components), matching the stored footprint angle.
    let _ = writeln!(out, "%TO.CRot,{}*%", format_angle(f.angle));
    if let Some(mfr) = lookup_field(comp, mfr_field, DEFAULT_MFR_FIELDS) {
        let _ = writeln!(out, "%TO.CMfr,{}*%", escape_attr(mfr));
    }
    if let Some(mpn) = lookup_field(comp, mpn_field, DEFAULT_MPN_FIELDS) {
        let _ = writeln!(out, "%TO.CMPN,{}*%", escape_attr(mpn));
    }
    let _ = writeln!(out, "%TO.CFtp,{}*%", escape_attr(ftp_name));
    let _ = writeln!(out, "%TO.CVal,{}*%", escape_attr(val));
    let _ = writeln!(out, "%TO.CMnt,{}*%", mount_type(comp));

    // Flash component centroid (ComponentMain)
    let center = relative_point(f.pos, origin);
    let _ = writeln!(out, "D10*\nX{}Y{}D03*", center.x, -center.y);

    // Flash each pin with pin number, optional pin function, and net
    if !f.pads.is_empty() {
        out.push_str("D11*\n");
        for pad in &f.pads {
            let pin_num = escape_attr(&pad.number);
            match pad.pin_function.as_deref().filter(|s| !s.is_empty()) {
                Some(func) => {
                    let _ = writeln!(out, "%TO.P,{refdes},{pin_num},{}*%", escape_attr(func));
                }
                None => {
                    let _ = writeln!(out, "%TO.P,{refdes},{pin_num}*%");
                }
            }
            let net_name = board.net_name(pad.net);
            if net_name.is_empty() {
                out.push_str("%TD.N*%\n");
            } else {
                let _ = writeln!(out, "%TO.N,{}*%", escape_attr(net_name));
            }
            let pos = relative_point(pad.pos, origin);
            let _ = writeln!(out, "X{}Y{}D03*", pos.x, -pos.y);
        }
    }

    out.push_str("%TD*%\n");
}

fn lookup_field<'a>(
    comp: &'a OutputComponent,
    explicit: Option<&str>,
    defaults: &[&str],
) -> Option<&'a str> {
    if let Some(name) = explicit {
        return find_field_ci(comp, name);
    }
    for candidate in defaults {
        if let Some(val) = find_field_ci(comp, candidate) {
            return Some(val);
        }
    }
    None
}

fn find_field_ci<'a>(comp: &'a OutputComponent, target: &str) -> Option<&'a str> {
    if let Some(v) = comp.fields.get(target).filter(|s| !s.is_empty()) {
        return Some(v.as_str());
    }
    comp.fields
        .iter()
        .find(|(k, v)| k.eq_ignore_ascii_case(target) && !v.is_empty())
        .map(|(_, v)| v.as_str())
}

fn mount_type(comp: &OutputComponent) -> &'static str {
    match comp.footprint.attrs.mount {
        ticad_model::footprint::MountType::Smd => "SMD",
        ticad_model::footprint::MountType::ThroughHole => "TH",
        ticad_model::footprint::MountType::Other => "Other",
    }
}

fn format_angle(angle: f64) -> String {
    let mut rot = angle % 360.0;
    if rot > 180.0 {
        rot -= 360.0;
    } else if rot <= -180.0 {
        rot += 360.0;
    }
    if rot == -0.0 {
        rot = 0.0;
    }
    let s = format!("{rot:.6}");
    let trimmed = s.trim_end_matches('0').trim_end_matches('.');
    if trimmed == "-0" || trimmed.is_empty() {
        "0".to_string()
    } else {
        trimmed.to_string()
    }
}

fn escape_attr(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '\r' | '\n' => {}
            '*' | '%' | ',' | '\\' => {
                let _ = write!(out, "\\u{:04X}", c as u32);
            }
            other => out.push(other),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::escape_attr;

    #[test]
    fn escape_attr_escapes_reserved_gerber_chars_as_unicode() {
        assert_eq!(
            escape_attr("10k 1%,a*b\\c\r\n"),
            r"10k 1\u0025\u002Ca\u002Ab\u005Cc"
        );
    }
}
