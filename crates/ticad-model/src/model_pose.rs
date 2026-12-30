//! Where and how each 3D model of a footprint is shown (REQ_LIB_115): the parts of its
//! `(model ...)` node besides the path. The board holds them beside `Board::model_paths`, one per
//! node in order, and the property table reads and sets them as one text per property with one
//! entry per model: `0,0,0; 1,0,0.5`.

use std::collections::BTreeMap;

use ticad_sexpr::Sexpr;

use crate::board::Board;
use crate::numeric::{parse_length, LengthUnit};
use crate::units::{fmt_mm, Nm};

/// The footprint properties held here.
pub const PROPERTIES: [&str; 5] = ["Model_Offset", "Model_Rotation", "Model_Scale", "Model_Opacity", "Model_Visible"];

/// The offset (nm, y up as in the model), rotation (degrees about x, y and z), scale, opacity
/// (0 to 1) and visibility of one 3D model.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ModelPose {
    pub offset: [Nm; 3],
    pub rotation: [f64; 3],
    pub scale: [f64; 3],
    pub opacity: f64,
    pub visible: bool,
}

impl Default for ModelPose {
    fn default() -> ModelPose {
        ModelPose { offset: [0; 3], rotation: [0.0; 3], scale: [1.0; 3], opacity: 1.0, visible: true }
    }
}

fn xyz(node: &Sexpr, head: &str) -> Option<[f64; 3]> {
    let v = node.child(head)?.child("xyz")?;
    let at = |i| v.arg(i).and_then(Sexpr::as_f64).filter(|x| x.is_finite());
    Some([at(0)?, at(1)?, at(2)?])
}

fn hidden(node: &Sexpr) -> bool {
    node.args().iter().skip(1).any(|a| a.as_str() == Some("hide"))
        || node.child("hide").is_some_and(|h| h.arg(0).and_then(Sexpr::as_str).is_none_or(|v| v == "yes"))
}

fn read(node: &Sexpr) -> ModelPose {
    let d = ModelPose::default();
    let nm = |mm: [f64; 3], factor: f64| mm.map(|v| (v * factor * 1e6).round() as Nm);
    // Old files give the offset as `at`, in inches.
    let offset = xyz(node, "offset").map(|v| nm(v, 1.0)).or_else(|| xyz(node, "at").map(|v| nm(v, 25.4)));
    ModelPose {
        offset: offset.unwrap_or(d.offset),
        rotation: xyz(node, "rotate").unwrap_or(d.rotation),
        scale: xyz(node, "scale").unwrap_or(d.scale),
        opacity: node.child_f64("opacity").filter(|v| v.is_finite()).map_or(d.opacity, |v| v.clamp(0.0, 1.0)),
        visible: !hidden(node),
    }
}

/// The pose of every `(model ...)` node of a footprint node, in order.
pub fn poses_of(footprint: &Sexpr) -> Vec<ModelPose> {
    footprint.children("model").map(read).collect()
}

fn number(v: f64) -> String {
    // Never "-0".
    format!("{}", v + 0.0)
}

fn xyz_node(head: &str, v: [String; 3]) -> Sexpr {
    let mut list = vec![Sexpr::atom("xyz")];
    list.extend(v.map(Sexpr::atom));
    Sexpr::list(vec![Sexpr::atom(head), Sexpr::list(list)])
}

/// Set the poses of the footprint node's `(model ...)` nodes, in order. What reads the same stays
/// as it was written.
pub fn write_poses(footprint: &mut Sexpr, poses: &[ModelPose]) {
    let Some(list) = footprint.as_list_mut() else { return };
    for (node, pose) in list.iter_mut().filter(|c| c.is("model")).zip(poses) {
        let old = read(node);
        if old == *pose {
            continue;
        }
        let kept = |head: &str| node.child(head).cloned();
        let pair = |head: &str, v: String| Sexpr::list(vec![Sexpr::atom(head), Sexpr::atom(v)]);
        let hide = (!pose.visible).then(|| pair("hide", "yes".into()));
        let opacity = if old.opacity == pose.opacity { kept("opacity") } else { (pose.opacity < 1.0).then(|| pair("opacity", number(pose.opacity))) };
        let offset = if old.offset == pose.offset {
            kept("offset").or_else(|| kept("at"))
        } else {
            Some(xyz_node("offset", pose.offset.map(fmt_mm)))
        };
        let scale = if old.scale == pose.scale { kept("scale") } else { Some(xyz_node("scale", pose.scale.map(number))) };
        let rotate = if old.rotation == pose.rotation { kept("rotate") } else { Some(xyz_node("rotate", pose.rotation.map(number))) };
        const OWN: [&str; 6] = ["hide", "opacity", "offset", "at", "scale", "rotate"];
        let Some(parts) = node.as_list() else { continue };
        let mut out: Vec<Sexpr> = parts.iter().take(2).cloned().collect();
        out.extend([hide, opacity, offset, scale, rotate].into_iter().flatten());
        out.extend(parts.iter().skip(2).filter(|c| c.as_str() != Some("hide") && !c.head().is_some_and(|h| OWN.contains(&h))).cloned());
        *node = Sexpr::list(out);
    }
}

/// The text of one of [`PROPERTIES`] for the models of a footprint; `None` for another name.
pub fn text(name: &str, poses: &[ModelPose]) -> Option<String> {
    let entry: fn(&ModelPose) -> String = match name {
        "Model_Offset" => |p| [fmt_mm(p.offset[0]), fmt_mm(p.offset[1]), fmt_mm(p.offset[2])].join(","),
        "Model_Rotation" => |p| [number(p.rotation[0]), number(p.rotation[1]), number(p.rotation[2])].join(","),
        "Model_Scale" => |p| [number(p.scale[0]), number(p.scale[1]), number(p.scale[2])].join(","),
        "Model_Opacity" => |p| number(p.opacity),
        "Model_Visible" => |p| p.visible.to_string(),
        _ => return None,
    };
    Some(poses.iter().map(entry).collect::<Vec<_>>().join("; "))
}

fn triple<T: Copy + Default>(text: &str, value: impl Fn(&str) -> Option<T>) -> Option<[T; 3]> {
    let mut parts = text.split(',').map(|p| value(p.trim()));
    let out = [parts.next()??, parts.next()??, parts.next()??];
    parts.next().is_none().then_some(out)
}

type Change = Box<dyn Fn(&mut ModelPose)>;

/// One entry of the property `name`, as the change it makes to a pose.
fn entry(name: &str, text: &str) -> Option<Change> {
    let finite = |s: &str| s.parse::<f64>().ok().filter(|v| v.is_finite());
    Some(match name {
        "Model_Offset" => {
            let v = triple(text, |s| parse_length(s, LengthUnit::Mm).ok())?;
            Box::new(move |p| p.offset = v)
        }
        "Model_Rotation" => {
            let v = triple(text, finite)?;
            Box::new(move |p| p.rotation = v)
        }
        "Model_Scale" => {
            let v = triple(text, |s| finite(s).filter(|v| *v != 0.0))?;
            Box::new(move |p| p.scale = v)
        }
        "Model_Opacity" => {
            let v = finite(text).filter(|v| (0.0..=1.0).contains(v))?;
            Box::new(move |p| p.opacity = v)
        }
        "Model_Visible" => {
            let v = match text {
                "true" | "yes" => true,
                "false" | "no" => false,
                _ => return None,
            };
            Box::new(move |p| p.visible = v)
        }
        _ => return None,
    })
}

/// Set the property `name` from its text: one entry per model, or one entry for all of them.
/// Nothing changes when the text is not usable.
pub fn set(name: &str, poses: &mut [ModelPose], text: &str) -> Result<(), String> {
    let entries: Vec<&str> = text.split(';').map(str::trim).filter(|e| !e.is_empty()).collect();
    if entries.len() != 1 && entries.len() != poses.len() {
        return Err(format!("{name}: {} entries for {} 3D models", entries.len(), poses.len()));
    }
    let changes = entries.iter().map(|e| entry(name, e).ok_or_else(|| format!("{name}: invalid value '{e}'"))).collect::<Result<Vec<_>, _>>()?;
    for (pose, change) in poses.iter_mut().zip(changes.iter().cycle()) {
        change(pose);
    }
    Ok(())
}

/// The poses of the models of the footprint `uuid`, one per model path.
pub fn of_footprint(b: &Board, uuid: &str) -> Vec<ModelPose> {
    let mut out = b.model_poses.get(uuid).cloned().unwrap_or_default();
    out.resize(b.model_paths.get(uuid).map_or(0, Vec::len), ModelPose::default());
    out
}

/// Set the property `name` of the footprint `uuid` in `poses`, a copy of the board's
/// `model_poses` for `BoardPart::ModelPoses`. A footprint with no models is an error.
pub fn set_of_footprint(b: &Board, poses: &mut BTreeMap<String, Vec<ModelPose>>, uuid: &str, name: &str, text: &str) -> Result<(), String> {
    let count = b.model_paths.get(uuid).map_or(0, Vec::len);
    if count == 0 {
        return Err(format!("{name}: the footprint has no 3D models"));
    }
    let mut own = poses.get(uuid).cloned().unwrap_or_default();
    own.resize(count, ModelPose::default());
    set(name, &mut own, text)?;
    poses.insert(uuid.to_owned(), own);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const OLD: &str = r#"(footprint "F" (model "a.wrl" hide (at (xyz 0.1 0 0)) (scale (xyz 1.000 1 1)) (rotate (xyz 0 0 90))))"#;

    fn parse(text: &str) -> Sexpr {
        ticad_sexpr::parse(text).unwrap()
    }

    #[test]
    fn model_pose_reads_old_nodes_and_rewrites_only_what_changed() {
        let mut node = parse(OLD);
        let mut poses = poses_of(&node);
        assert_eq!(poses, [ModelPose { offset: [2_540_000, 0, 0], rotation: [0.0, 0.0, 90.0], visible: false, ..Default::default() }]);
        write_poses(&mut node, &poses);
        assert_eq!(node, parse(OLD), "nothing changed");

        set("Model_Opacity", &mut poses, "0.5").unwrap();
        write_poses(&mut node, &poses);
        let want = r#"(footprint "F" (model "a.wrl" (hide yes) (opacity 0.5) (at (xyz 0.1 0 0)) (scale (xyz 1.000 1 1)) (rotate (xyz 0 0 90))))"#;
        assert_eq!(node, parse(want));

        set("Model_Visible", &mut poses, "true").unwrap();
        set("Model_Offset", &mut poses, "1,-2,0.5").unwrap();
        set("Model_Opacity", &mut poses, "1").unwrap();
        write_poses(&mut node, &poses);
        let want = r#"(footprint "F" (model "a.wrl" (offset (xyz 1 -2 0.5)) (scale (xyz 1.000 1 1)) (rotate (xyz 0 0 90))))"#;
        assert_eq!(node, parse(want));
        assert_eq!(poses_of(&node), poses);
    }

    #[test]
    fn model_pose_text_is_refused_whole() {
        let mut poses = [ModelPose::default(); 2];
        for (name, bad) in [("Model_Scale", "1,1,1; 0,1,1"), ("Model_Offset", "1,1"), ("Model_Opacity", ""), ("Model_Rotation", "0,0,0; 0,0,inf")] {
            assert!(set(name, &mut poses, bad).is_err(), "{name}={bad}");
        }
        assert_eq!(poses, [ModelPose::default(); 2]);
    }
}
