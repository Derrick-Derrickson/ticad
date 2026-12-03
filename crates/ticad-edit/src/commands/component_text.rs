//! Component text command family: `text.move`, `text.rotate`, `text.resize`,
//! `text.show`, `text.hide`, `text.reset` (T2.443, REQ_BRD_114..REQ_BRD_116).

use super::reply;
use crate::{CommandSpec, ParamSpec, ParamType, Registry};
use ticad_engine::command::Value;
use ticad_engine::component_text::{
    ensure_assembly_designators, move_component_text, reset_component_text,
    resize_component_text, rotate_component_text, set_component_text_visibility, TextFieldKind,
    TextFieldTarget, TextResize,
};
use ticad_engine::transform::parse_move_target_with_unit;

fn comp_param() -> ParamSpec {
    ParamSpec::required("ref", ParamType::Text).doc("Component reference designator or UUID.")
}

fn field_param_req() -> ParamSpec {
    ParamSpec::required("field", ParamType::Text).doc("Text field: 'reference' or 'value'.")
}

fn field_param_opt() -> ParamSpec {
    ParamSpec::optional("field", ParamType::Text, Value::Text("both".into()))
        .doc("Text field: 'reference', 'value', or 'both'.")
}

pub fn register(r: &mut Registry) -> Result<(), String> {
    let units = r.units();

    let mut s = CommandSpec::new("text.move", "Move component text");
    s.description = "Move a component's reference or value text to a board position or by a relative offset independently of the component.".into();
    s.keywords = vec![
        "text".into(),
        "reference".into(),
        "value".into(),
        "move".into(),
        "designator".into(),
    ];
    s.menu = Some("Edit/Text/Move".into());
    s.example = Some("text.move R1 reference +2,-3".into());
    s.params = vec![
        comp_param(),
        field_param_req(),
        ParamSpec::required("target", ParamType::Text)
            .doc("Target board position X,Y or relative offset +DX,+DY."),
    ];
    r.register(
        s,
        Box::new(move |e, p| {
            let res = (|| {
                let comp = p.str("ref").unwrap_or("");
                let kind = TextFieldKind::parse(p.str("field").unwrap_or(""))?;
                let target = parse_move_target_with_unit(
                    p.str("target").unwrap_or(""),
                    false,
                    units.get().unit,
                )?;
                let snap = e.snapshot()?;
                let (ops, msg) = move_component_text(&snap, comp, kind, target)?;
                e.apply(ops)?;
                Ok(msg)
            })();
            reply(res)
        }),
    )?;

    let mut s = CommandSpec::new("text.rotate", "Rotate component text");
    s.description = "Rotate a component's reference or value text to an absolute angle independently of the component.".into();
    s.keywords = vec![
        "text".into(),
        "reference".into(),
        "value".into(),
        "rotate".into(),
        "angle".into(),
    ];
    s.menu = Some("Edit/Text/Rotate".into());
    s.example = Some("text.rotate R1 reference 90".into());
    s.params = vec![
        comp_param(),
        field_param_req(),
        ParamSpec::required("angle", ParamType::Angle)
            .unit("deg")
            .doc("Rotation angle in degrees."),
    ];
    r.register(
        s,
        Box::new(|e, p| {
            let res = (|| {
                let comp = p.str("ref").unwrap_or("");
                let kind = TextFieldKind::parse(p.str("field").unwrap_or(""))?;
                let angle = p.num("angle").unwrap_or(0.0);
                let snap = e.snapshot()?;
                let (ops, msg) = rotate_component_text(&snap, comp, kind, angle)?;
                e.apply(ops)?;
                Ok(msg)
            })();
            reply(res)
        }),
    )?;

    let mut s = CommandSpec::new("text.resize", "Resize component text");
    s.description = "Resize a component's reference or value text height, width, and optional stroke thickness independently of the component.".into();
    s.keywords = vec![
        "text".into(),
        "reference".into(),
        "value".into(),
        "resize".into(),
        "size".into(),
        "font".into(),
    ];
    s.menu = Some("Edit/Text/Resize".into());
    s.example = Some("text.resize R1 reference 1.5mm".into());
    s.params = vec![
        comp_param(),
        field_param_req(),
        ParamSpec::required("size", ParamType::Length)
            .unit("mm")
            .doc("Text height (and width when width is omitted)."),
        ParamSpec::optional_keep("width", ParamType::Length)
            .unit("mm")
            .doc("Text width (defaults to height)."),
        ParamSpec::optional_keep("thickness", ParamType::Length)
            .unit("mm")
            .doc("Stroke thickness (keeps current thickness when omitted)."),
    ];
    r.register(
        s,
        Box::new(|e, p| {
            let res = (|| {
                let comp = p.str("ref").unwrap_or("");
                let kind = TextFieldKind::parse(p.str("field").unwrap_or(""))?;
                let height = p.length("size").unwrap_or(0);
                let width = p.length("width").unwrap_or(height);
                let thickness = p.length("thickness");
                let snap = e.snapshot()?;
                let (ops, msg) = resize_component_text(
                    &snap,
                    comp,
                    kind,
                    TextResize {
                        size: (height, width),
                        thickness,
                    },
                )?;
                e.apply(ops)?;
                Ok(msg)
            })();
            reply(res)
        }),
    )?;

    for (id, title, desc, example, visible) in [
        (
            "text.show",
            "Show component text",
            "Show a component's reference and/or value text independently of the component.",
            "text.show R1 reference",
            true,
        ),
        (
            "text.hide",
            "Hide component text",
            "Hide a component's reference and/or value text independently of the component.",
            "text.hide R1 value",
            false,
        ),
    ] {
        let mut s = CommandSpec::new(id, title);
        s.description = desc.into();
        s.keywords = vec![
            "text".into(),
            "reference".into(),
            "value".into(),
            if visible { "show" } else { "hide" }.into(),
            "visible".into(),
        ];
        s.menu = Some(if visible {
            "Edit/Text/Show".into()
        } else {
            "Edit/Text/Hide".into()
        });
        s.example = Some(example.into());
        s.params = vec![comp_param(), field_param_opt()];
        r.register(
            s,
            Box::new(move |e, p| {
                let res = (|| {
                    let comp = p.str("ref").unwrap_or("");
                    let target = TextFieldTarget::parse(p.str("field").unwrap_or("both"))?;
                    let snap = e.snapshot()?;
                    let (ops, msg) = set_component_text_visibility(&snap, comp, target, visible)?;
                    e.apply(ops)?;
                    Ok(msg)
                })();
                reply(res)
            }),
        )?;
    }

    let mut s = CommandSpec::new("text.reset", "Reset component text");
    s.description = "Reset a component's reference and/or value text to its stored library position, rotation, size, and visibility.".into();
    s.keywords = vec![
        "text".into(),
        "reference".into(),
        "value".into(),
        "reset".into(),
        "library".into(),
    ];
    s.menu = Some("Edit/Text/Reset".into());
    s.example = Some("text.reset R1 both".into());
    s.params = vec![comp_param(), field_param_opt()];
    r.register(
        s,
        Box::new(|e, p| {
            let res = (|| {
                let comp = p.str("ref").unwrap_or("");
                let target = TextFieldTarget::parse(p.str("field").unwrap_or("both"))?;
                let snap = e.snapshot()?;
                let (ops, msg) = reset_component_text(&snap, comp, target)?;
                if !ops.is_empty() {
                    e.apply(ops)?;
                }
                Ok(msg)
            })();
            reply(res)
        }),
    )?;

    let mut s = CommandSpec::new("text.assembly", "Ensure assembly designator");
    s.description = "Create or update the fabrication-layer assembly designator at the component centre, sized to fit, for one component or all components.".into();
    s.keywords = vec![
        "text".into(),
        "assembly".into(),
        "designator".into(),
        "fab".into(),
        "reference".into(),
    ];
    s.menu = Some("Edit/Text/Assembly Designator".into());
    s.example = Some("text.assembly R1".into());
    s.params = vec![ParamSpec::optional("ref", ParamType::Text, Value::Text("all".into()))
        .doc("Component reference designator, UUID, or 'all'.")];
    r.register(
        s,
        Box::new(|e, p| {
            let res = (|| {
                let raw = p.str("ref").unwrap_or("all").trim();
                let target = if raw.is_empty() || raw.eq_ignore_ascii_case("all") {
                    None
                } else {
                    Some(raw)
                };
                let snap = e.snapshot()?;
                let (ops, msg) = ensure_assembly_designators(&snap, target)?;
                if !ops.is_empty() {
                    e.apply(ops)?;
                }
                Ok(msg)
            })();
            reply(res)
        }),
    )?;

    Ok(())
}
