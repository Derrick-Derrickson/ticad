//! Appearance commands: `view.show`, `view.fill`, and `view.zones` control per-object-class
//! visibility, filled/outline display mode, and zone display/hatch modes. Changes editor
//! appearance state only and makes no commit.

use crate::appearance::{FillMode, ObjectClass, ZoneDisplayMode, ZoneHatchStyle};
use crate::params::{ParamSpec, ParamType};
use crate::registry::{CommandSpec, Registry};
use ticad_engine::{Engine, Reply};

const CLASS_NAMES_DOC: &str = "Object class: track, via, pad_front, pad_back, pad_thru, zone, \
    graphic, text, reference, value, footprint_front, footprint_back, ratsnest, drc_marker, image, or wire_bond.";

pub(crate) fn parse_object_class(s: &str) -> Result<ObjectClass, String> {
    let norm = s.trim().to_ascii_lowercase().replace('-', "_");
    match norm.as_str() {
        "track" => Ok(ObjectClass::Track),
        "via" => Ok(ObjectClass::Via),
        "pad_front" => Ok(ObjectClass::PadFront),
        "pad_back" => Ok(ObjectClass::PadBack),
        "pad_thru" => Ok(ObjectClass::PadThru),
        "zone" => Ok(ObjectClass::Zone),
        "graphic" => Ok(ObjectClass::Graphic),
        "text" => Ok(ObjectClass::Text),
        "reference" => Ok(ObjectClass::Reference),
        "value" => Ok(ObjectClass::Value),
        "footprint_front" => Ok(ObjectClass::FootprintFront),
        "footprint_back" => Ok(ObjectClass::FootprintBack),
        "ratsnest" => Ok(ObjectClass::Ratsnest),
        "drc_marker" => Ok(ObjectClass::DrcMarker),
        "image" => Ok(ObjectClass::Image),
        "wire_bond" => Ok(ObjectClass::WireBond),
        _ => Err(format!("unknown object class '{s}'")),
    }
}

pub(crate) fn class_name(c: ObjectClass) -> &'static str {
    match c {
        ObjectClass::Track => "track",
        ObjectClass::Via => "via",
        ObjectClass::PadFront => "pad_front",
        ObjectClass::PadBack => "pad_back",
        ObjectClass::PadThru => "pad_thru",
        ObjectClass::Zone => "zone",
        ObjectClass::Graphic => "graphic",
        ObjectClass::Text => "text",
        ObjectClass::Reference => "reference",
        ObjectClass::Value => "value",
        ObjectClass::FootprintFront => "footprint_front",
        ObjectClass::FootprintBack => "footprint_back",
        ObjectClass::Ratsnest => "ratsnest",
        ObjectClass::DrcMarker => "drc_marker",
        ObjectClass::Image => "image",
        ObjectClass::WireBond => "wire_bond",
    }
}

pub(crate) fn class_title(c: ObjectClass) -> &'static str {
    match c {
        ObjectClass::Track => "Tracks",
        ObjectClass::Via => "Vias",
        ObjectClass::PadFront => "Front Pads",
        ObjectClass::PadBack => "Back Pads",
        ObjectClass::PadThru => "Through Pads",
        ObjectClass::Zone => "Zones",
        ObjectClass::Graphic => "Graphics",
        ObjectClass::Text => "Text",
        ObjectClass::Reference => "References",
        ObjectClass::Value => "Values",
        ObjectClass::FootprintFront => "Front Footprints",
        ObjectClass::FootprintBack => "Back Footprints",
        ObjectClass::Ratsnest => "Ratsnest",
        ObjectClass::DrcMarker => "DRC Markers",
        ObjectClass::Image => "Images",
        ObjectClass::WireBond => "Wire Bonds",
    }
}

/// Register `view.show` and `view.fill`.
pub fn register(r: &mut Registry) -> Result<(), String> {
    let appearance = r.appearance();

    let mut show = CommandSpec::new("view.show", "Show or Hide Object Class");
    show.description = "Show or hide an object class independently of layers.".into();
    show.keywords = vec![
        "show".into(),
        "hide".into(),
        "visibility".into(),
        "object".into(),
        "class".into(),
    ];
    show.menu = Some("View/Objects".into());
    show.example = Some("view.show track off".into());
    show.read_only = true;
    show.params = vec![
        ParamSpec::required("class", ParamType::Text).doc(CLASS_NAMES_DOC),
        ParamSpec::required("visible", ParamType::Bool)
            .doc("Whether the class is visible (on/off, true/false)."),
    ];

    let app_show = appearance.clone();
    r.register(
        show,
        Box::new(move |_: &mut Engine, p| {
            let raw = p.str("class").unwrap_or_default();
            let cls = match parse_object_class(raw) {
                Ok(c) => c,
                Err(e) => return Reply::error(format!("view.show: {e}")),
            };
            let visible = p.bool("visible").unwrap_or(true);
            app_show.set_class_visible(cls, visible);
            let state = if visible { "on" } else { "off" };
            Reply::text(format!("{} {state}", class_name(cls)))
        }),
    )?;

    let mut fill = CommandSpec::new("view.fill", "Set Object Class Fill Mode");
    fill.description = "Switch an object class between filled and outline display modes.".into();
    fill.keywords = vec![
        "fill".into(),
        "outline".into(),
        "mode".into(),
        "object".into(),
        "class".into(),
    ];
    fill.menu = Some("View/Objects".into());
    fill.example = Some("view.fill track outline".into());
    fill.read_only = true;
    fill.params = vec![
        ParamSpec::required("class", ParamType::Text).doc(CLASS_NAMES_DOC),
        ParamSpec::required("mode", ParamType::Text).doc("Display mode: filled or outline."),
    ];

    let app_fill = appearance.clone();
    r.register(
        fill,
        Box::new(move |_: &mut Engine, p| {
            let raw = p.str("class").unwrap_or_default();
            let cls = match parse_object_class(raw) {
                Ok(c) => c,
                Err(e) => return Reply::error(format!("view.fill: {e}")),
            };
            let mode_raw = p.str("mode").unwrap_or_default().trim().to_ascii_lowercase();
            let mode = match mode_raw.as_str() {
                "filled" => FillMode::Filled,
                "outline" => FillMode::Outline,
                _ => {
                    return Reply::error(format!(
                        "view.fill: unknown mode '{mode_raw}' (expected filled or outline)"
                    ))
                }
            };
            app_fill.set_class_fill_mode(cls, mode);
            let mode_title = match mode {
                FillMode::Filled => "Filled",
                FillMode::Outline => "Outline",
            };
            Reply::text(format!("{} {mode_raw}", class_name(cls)))
                .with_indicator(format!("{}: {mode_title}", class_title(cls)))
        }),
    )?;

    let mut zones = CommandSpec::new("view.zones", "Set Zone Display Mode");
    zones.description = "Switch copper zone display between filled, outline, and hidden modes, with optional outline hatch style (none, edge, full).".into();
    zones.keywords = vec![
        "zone".into(),
        "zones".into(),
        "fill".into(),
        "outline".into(),
        "hatch".into(),
        "hidden".into(),
    ];
    zones.menu = Some("View/Objects".into());
    zones.example = Some("view.zones outline edge".into());
    zones.read_only = true;
    zones.params = vec![
        ParamSpec::required("mode", ParamType::Text)
            .doc("Zone display mode: filled, outline, or hidden."),
        ParamSpec::optional_keep("hatch", ParamType::Text)
            .doc("Outline hatch style: none, edge, or full."),
    ];

    r.register(
        zones,
        Box::new(move |_: &mut Engine, p| {
            let mode_raw = p.str("mode").unwrap_or_default();
            let mode = match mode_raw.trim().to_ascii_lowercase().replace('-', "_").as_str() {
                "filled" | "fill" => ZoneDisplayMode::Filled,
                "outline" | "outline_only" | "outlines" => ZoneDisplayMode::Outline,
                "hidden" | "hide" | "off" => ZoneDisplayMode::Hidden,
                _ => {
                    return Reply::error(format!(
                        "view.zones: unknown mode '{mode_raw}' (expected filled, outline, or hidden)"
                    ))
                }
            };
            if let Some(hatch_raw) = p.str("hatch").filter(|s| !s.trim().is_empty()) {
                let hatch = match hatch_raw.trim().to_ascii_lowercase().replace('-', "_").as_str() {
                    "none" | "off" => ZoneHatchStyle::None,
                    "edge" | "edge_hatch" => ZoneHatchStyle::Edge,
                    "full" | "full_hatch" => ZoneHatchStyle::Full,
                    _ => {
                        return Reply::error(format!(
                            "view.zones: unknown hatch '{hatch_raw}' (expected none, edge, or full)"
                        ))
                    }
                };
                appearance.set_zone_hatch(hatch);
            }
            appearance.set_zone_display(mode);
            let cur = appearance.get();
            let (m_str, m_title) = match cur.zone_display() {
                ZoneDisplayMode::Filled => ("filled", "Filled"),
                ZoneDisplayMode::Outline => ("outline", "Outline"),
                ZoneDisplayMode::Hidden => ("hidden", "Hidden"),
            };
            let h_str = match cur.zone_hatch() {
                ZoneHatchStyle::None => "none",
                ZoneHatchStyle::Edge => "edge",
                ZoneHatchStyle::Full => "full",
            };
            Reply::text(format!("zones {m_str} {h_str}"))
                .with_indicator(format!("Zones: {m_title}"))
        }),
    )?;

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::registry;
    use ticad_engine::command::{Params, Value};
    use ticad_engine::Engine;

    fn call(reg: &Registry, eng: &mut Engine, id: &str, kvs: &[(&str, &str)]) -> Reply {
        let mut p = Params::new();
        for (k, v) in kvs {
            p.0.insert((*k).to_owned(), Value::Text((*v).to_owned()));
        }
        reg.invoke(eng, id, p)
    }

    #[test]
    fn view_show_and_fill_update_appearance_table() {
        let reg = registry();
        let mut eng = Engine::new();

        let out = call(&reg, &mut eng, "view.show", &[("class", "track"), ("visible", "off")]);
        assert!(!out.is_error, "{}", out.text);
        assert_eq!(out.text, "track off");
        let app = reg.appearance().get();
        assert!(!app.is_class_visible(ObjectClass::Track));
        assert!(!app.to_class_table().is_visible(ticad_render::ObjectClass::Track));

        let out = call(&reg, &mut eng, "view.show", &[("class", "track"), ("visible", "on")]);
        assert!(!out.is_error, "{}", out.text);
        assert_eq!(out.text, "track on");
        assert!(reg.appearance().get().is_class_visible(ObjectClass::Track));

        let out = call(&reg, &mut eng, "view.fill", &[("class", "via"), ("mode", "outline")]);
        assert!(!out.is_error, "{}", out.text);
        assert_eq!(out.text, "via outline");
        let app = reg.appearance().get();
        assert_eq!(app.class_fill_mode(ObjectClass::Via), FillMode::Outline);
        assert_eq!(
            app.to_class_table().fill_mode(ticad_render::ObjectClass::Via),
            ticad_render::FillMode::Outline
        );

        assert!(call(&reg, &mut eng, "view.show", &[("class", "nope"), ("visible", "off")]).is_error);
        assert!(call(&reg, &mut eng, "view.fill", &[("class", "track"), ("mode", "bogus")]).is_error);

        let out = call(&reg, &mut eng, "view.zones", &[("mode", "outline"), ("hatch", "edge")]);
        assert!(!out.is_error, "{}", out.text);
        assert_eq!(out.text, "zones outline edge");
        let app = reg.appearance().get();
        assert_eq!(app.zone_display(), ZoneDisplayMode::Outline);
        assert_eq!(app.zone_hatch(), ZoneHatchStyle::Edge);
        assert_eq!(
            app.to_class_table().zone_display(),
            ticad_render::ZoneDisplay::new(
                ticad_render::ZoneDisplayMode::Outline,
                ticad_render::ZoneHatchStyle::Edge
            )
        );

        let out = call(&reg, &mut eng, "view.zones", &[("mode", "hidden")]);
        assert!(!out.is_error, "{}", out.text);
        assert_eq!(out.text, "zones hidden edge");
        assert_eq!(reg.appearance().get().zone_display(), ZoneDisplayMode::Hidden);
        assert_eq!(reg.appearance().get().zone_hatch(), ZoneHatchStyle::Edge);

        assert!(call(&reg, &mut eng, "view.zones", &[("mode", "bogus")]).is_error);
        assert!(call(&reg, &mut eng, "view.zones", &[("mode", "outline"), ("hatch", "bogus")]).is_error);
    }
}
