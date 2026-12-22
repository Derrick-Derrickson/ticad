//! Unused-layer pad removal command: `pads.unused_layers MODE [selection|all]`
//! (T2.487, REQ_RTE_105, REQ_LIB_030).

use super::object::{resolve, Target};
use super::reply;
use crate::selection::SelectionHandle;
use crate::{CommandSpec, ParamSpec, ParamType, Registry};
use std::collections::HashSet;
use ticad_conn::UnusedLayerMode;
use ticad_core::ops::Op;
use ticad_engine::{Engine, EngineError};
use ticad_model::board::PadKind;
use ticad_model::{Item, ItemKind};

fn push_via_op(v: &ticad_model::Via, mode: UnusedLayerMode, ops: &mut Vec<Op>, seen: &mut HashSet<String>) {
    if !seen.insert(v.uuid.clone()) {
        return;
    }
    let mut next = v.clone();
    mode.apply(&mut next.unused);
    if next.unused != v.unused {
        ops.push(Op::Replace(Item::Via(next)));
    }
}

fn push_pad_op(p: &ticad_model::Pad, mode: UnusedLayerMode, ops: &mut Vec<Op>, seen: &mut HashSet<String>) -> bool {
    if p.kind != PadKind::ThruHole {
        return false;
    }
    if !seen.insert(p.uuid.clone()) {
        return true;
    }
    let mut next = p.clone();
    mode.apply(&mut next.unused);
    if next.unused != p.unused {
        ops.push(Op::Replace(Item::Pad(next)));
    }
    true
}

fn collect_by_uuids(
    b: &ticad_model::Board,
    uuids: &[String],
    mode: UnusedLayerMode,
    ops: &mut Vec<Op>,
    seen: &mut HashSet<String>,
) -> usize {
    let want: HashSet<&str> = uuids.iter().map(String::as_str).collect();
    let mut matched = 0usize;
    for v in b.vias.iter() {
        if want.contains(v.uuid.as_str()) {
            matched += 1;
            push_via_op(v, mode, ops, seen);
        }
    }
    for f in b.footprints.iter() {
        let fp_selected = want.contains(f.uuid.as_str());
        for p in &f.pads {
            if (fp_selected || want.contains(p.uuid.as_str())) && push_pad_op(p, mode, ops, seen) {
                matched += 1;
            }
        }
    }
    matched
}

fn set_unused_layers(
    e: &mut Engine,
    selection: &SelectionHandle,
    mode_raw: &str,
    scope_raw: &str,
    items_raw: &str,
) -> Result<String, EngineError> {
    let mode = UnusedLayerMode::parse(mode_raw).ok_or_else(|| {
        EngineError(format!(
            "unknown unused-layer mode '{mode_raw}'; expected keep_all, remove_all, or keep_end_layers"
        ))
    })?;

    let items = items_raw.trim();
    let scope = if items.is_empty() { scope_raw.trim() } else { items };
    let mut ops = Vec::new();
    let mut seen = HashSet::new();
    let matched: usize = {
        let b = e.board()?;
        if scope.is_empty() || scope.eq_ignore_ascii_case("all") {
            let mut n = 0usize;
            for v in b.vias.iter() {
                n += 1;
                push_via_op(v, mode, &mut ops, &mut seen);
            }
            for f in b.footprints.iter() {
                for p in &f.pads {
                    if push_pad_op(p, mode, &mut ops, &mut seen) {
                        n += 1;
                    }
                }
            }
            n
        } else if scope.eq_ignore_ascii_case("selection") {
            let sel = selection.items();
            if sel.is_empty() {
                return Err(EngineError(
                    "nothing selected; select pads, vias, or footprints, or pass 'all'".into(),
                ));
            }
            let n = collect_by_uuids(b, &sel, mode, &mut ops, &mut seen);
            if n == 0 {
                return Err(EngineError(
                    "selection contains no vias or through-hole pads".into(),
                ));
            }
            n
        } else {
            let tokens: Vec<&str> = scope
                .split(|c: char| c.is_whitespace() || c == ',')
                .filter(|s| !s.is_empty())
                .collect();
            let mut uuids = Vec::with_capacity(tokens.len());
            for tok in tokens {
                match resolve(b, tok).map_err(EngineError)? {
                    Target::Object(r)
                        if matches!(r.kind, ItemKind::Via | ItemKind::Pad | ItemKind::Footprint) =>
                    {
                        uuids.push(r.uuid);
                    }
                    _ => {
                        return Err(EngineError(format!(
                            "'{tok}' is not a via, pad, or footprint"
                        )));
                    }
                }
            }
            let n = collect_by_uuids(b, &uuids, mode, &mut ops, &mut seen);
            if n == 0 {
                return Err(EngineError("target contains no vias or through-hole pads".into()));
            }
            n
        }
    };

    let changed = ops.len();
    if !ops.is_empty() {
        e.apply(ops)?;
    }
    Ok(format!(
        "unused-layer mode set to {} on {changed} of {matched} pad(s)/via(s)",
        mode.as_str()
    ))
}

pub fn register(r: &mut Registry) -> Result<(), String> {
    let sel = r.selection();
    let mut s = CommandSpec::new("pads.unused_layers", "Set Unused-Layer Pad Mode");
    s.description = "Keep or remove copper annuli on unconnected layers of vias and through-hole pads (keep_all, remove_all, or keep_end_layers), for the selection, named pads/vias, or all items.".into();
    s.keywords = vec![
        "unused".into(),
        "pad".into(),
        "via".into(),
        "annulus".into(),
        "remove".into(),
    ];
    s.menu = Some("Tools/Unused Layer Pads…".into());
    s.mcp_name = Some("pads_unused_layers".into());
    s.example = Some("pads.unused_layers remove_all all".into());
    s.acts_on_selection = true;
    s.params = vec![
        ParamSpec::required("mode", ParamType::Text)
            .doc("Unused-layer pad mode: 'keep_all', 'remove_all', or 'keep_end_layers'."),
        ParamSpec::optional("scope", ParamType::Text, ticad_engine::command::Value::Text("all".into()))
            .rest()
            .doc("Target scope: 'all' (default), 'selection', or space-separated pad/via/footprint references or UUIDs (e.g. U1.1)."),
        ParamSpec::optional("items", ParamType::Text, ticad_engine::command::Value::Text(String::new()))
            .doc("Optional space-separated pad, via, or footprint references or UUIDs; narrows scope to the given items."),
    ];
    r.register(
        s,
        Box::new(move |e, p| {
            reply(set_unused_layers(
                e,
                &sel,
                p.str("mode").unwrap_or(""),
                p.str("scope").unwrap_or("all"),
                p.str("items").unwrap_or(""),
            ))
        }),
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use ticad_engine::command::Params;
    use ticad_model::board::{NetId, Pad, PadShape, UnusedLayers, Via};
    use ticad_model::footprint::{Attrs, Footprint, FootprintOverrides, Heights, MountType};
    use ticad_model::layer::{LayerId, LayerSet};
    use ticad_model::pad::{FabProperty, MaskPaste};
    use ticad_model::padstack::Padstack;
    use ticad_model::units::{mm_f64, Point};
    use ticad_model::{Drill, DrillInfo};

    #[test]
    fn command_sets_mode_per_pad_selection_and_all_with_single_undo() {
        let dir = std::env::temp_dir().join(format!("ticad_cmd_unused_pads_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("board.kicad_pcb");

        let mut e = Engine::new();
        e.new_board(&path, 4, &[], None).unwrap();

        let mk_pad = |num: &str, uuid: &str| Pad {
            number: num.into(),
            kind: PadKind::ThruHole,
            shape: PadShape::Circle,
            pos: Point::ZERO,
            angle: 0.0,
            size: (mm_f64(1.4), mm_f64(1.4)),
            drill: Some(Drill {
                size: (mm_f64(0.8), mm_f64(0.8)),
                offset: Point::ZERO,
                info: DrillInfo::default(),
            }),
            layers: LayerSet::all_copper(),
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
            uuid: uuid.into(),
        };
        let fp = Footprint {
            lib_id: "T:FP".into(),
            reference: "U1".into(),
            value: "V".into(),
            pos: Point::ZERO,
            angle: 0.0,
            layer: LayerId::F_CU,
            locked: false,
            pads: vec![mk_pad("1", "pad-1"), mk_pad("2", "pad-2")],
            graphics: Vec::new(),
            barcodes: Vec::new(),
            mask_paste: MaskPaste::default(),
            zones: Vec::new(),
            private_layers: Vec::new(),
            net_tie_groups: Vec::new(),
            jumper_groups: Vec::new(),
            attrs: Attrs { mount: MountType::ThroughHole, ..Default::default() },
            description: String::new(),
            keywords: String::new(),
            datasheet: String::new(),
            fields: Vec::new(),
            overrides: FootprintOverrides::default(),
            heights: Heights::default(),
            embed_orientation: None,
            component_class: Vec::new(),
            sheet_path: String::new(),
            symbol_path: String::new(),
            uuid: "fp-1".into(),
        };
        let via = Via {
            pos: Point::mm(5.0, 5.0),
            size: mm_f64(0.8),
            drill: mm_f64(0.4),
            layers: (LayerId::F_CU, LayerId::B_CU),
            net: NetId::NONE,
            locked: false,
            unused: UnusedLayers::default(),
            padstack: Padstack::default(),
            uuid: "via-1".into(),
            drill_info: DrillInfo::default(),
        };
        e.apply(vec![Op::Add(Item::Footprint(fp)), Op::Add(Item::Via(via))]).unwrap();

        let mut reg = Registry::new();
        register(&mut reg).unwrap();
        let sel = reg.selection();

        // 1. Per-pad via reference U1.1 -> remove_all
        let r = reg.invoke(
            &mut e,
            "pads.unused_layers",
            Params::new().text("mode", "remove_all").text("scope", "U1.1"),
        );
        assert!(!r.is_error, "per-pad failed: {}", r.text);
        {
            let b = e.board().unwrap();
            assert!(b.footprints[0].pads[0].unused.remove);
            assert!(!b.footprints[0].pads[0].unused.keep_end_layers);
            assert!(!b.footprints[0].pads[1].unused.remove);
            assert!(!b.vias[0].unused.remove);
        }

        // 2. Selection -> keep_end_layers on via-1
        sel.replace(["via-1".to_owned()]);
        let r = reg.invoke(
            &mut e,
            "pads.unused_layers",
            Params::new().text("mode", "keep_end_layers").text("scope", "selection"),
        );
        assert!(!r.is_error, "selection failed: {}", r.text);
        {
            let b = e.board().unwrap();
            assert!(b.vias[0].unused.remove && b.vias[0].unused.keep_end_layers);
            assert!(!b.footprints[0].pads[1].unused.remove);
        }

        // 3. Global 'all' -> keep_all
        let r = reg.invoke(
            &mut e,
            "pads.unused_layers",
            Params::new().text("mode", "keep_all").text("scope", "all"),
        );
        assert!(!r.is_error, "all failed: {}", r.text);
        {
            let b = e.board().unwrap();
            assert!(!b.footprints[0].pads[0].unused.remove);
            assert!(!b.footprints[0].pads[1].unused.remove);
            assert!(!b.vias[0].unused.remove);
        }

        // 4. Undo restores previous state in one step.
        e.undo().unwrap();
        {
            let b = e.board().unwrap();
            assert!(b.footprints[0].pads[0].unused.remove);
            assert!(b.vias[0].unused.remove && b.vias[0].unused.keep_end_layers);
        }

        let _ = std::fs::remove_dir_all(&dir);
    }
}
