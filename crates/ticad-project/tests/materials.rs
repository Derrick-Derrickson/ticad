//! T1.081: the user-editable materials library. Dielectrics, copper weights and solder masks
//! with properties at one or more frequencies, saved as a TOML file next to the design.

use std::path::{Path, PathBuf};
use ticad_project::materials::{Material, MaterialKind, Materials};

/// A temporary directory removed when dropped.
struct Tmp(PathBuf);
impl Drop for Tmp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn tmp(name: &str) -> Tmp {
    let d = std::env::temp_dir().join(format!("ticad-materials-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    Tmp(d)
}

/// The layer a selected material is copied into; the stack type lives in ticad-model, which
/// depends on this crate, so the test mirrors its material fields.
#[derive(Debug, Default, PartialEq)]
struct Layer {
    material: String,
    epsilon_r: Option<f64>,
    loss_tangent: Option<f64>,
}

#[test]
// req: REQ_BRD_033
fn req_brd_033_materials_library_edit_and_select() {
    let dir = tmp("edit-select");
    let path: PathBuf = dir.0.join("materials.toml");

    // Add a dielectric with two frequency points, out of order on purpose.
    let mut lib = Materials::default();
    lib.add(
        Material::new("Test laminate", MaterialKind::Dielectric)
            .with_point(1.0e9, &[("epsilon_r", 4.2), ("loss_tangent", 0.025)])
            .with_point(1.0e6, &[("epsilon_r", 4.5), ("loss_tangent", 0.020)]),
    );
    lib.save(&path).unwrap();

    // Reload: same library, and saving again gives the same bytes.
    let back = Materials::load(&path).unwrap();
    assert_eq!(back, lib);
    let first = std::fs::read(&path).unwrap();
    back.save(&path).unwrap();
    assert_eq!(std::fs::read(&path).unwrap(), first);

    // Interpolation is linear in frequency and clamps outside the listed range.
    let mid = back.at("Test laminate", (1.0e6 + 1.0e9) / 2.0).unwrap();
    assert!((mid["epsilon_r"] - 4.35).abs() < 1e-9, "{mid:?}");
    assert!((mid["loss_tangent"] - 0.0225).abs() < 1e-9, "{mid:?}");
    let low = back.at("Test laminate", 1.0e3).unwrap();
    assert_eq!(low["epsilon_r"], 4.5);
    assert!(back.at("No such material", 1.0e9).is_none());

    // Select it into a layer: the layer gets the name and the nominal values.
    let mut layer = Layer::default();
    let sel = back.select("Test laminate").unwrap();
    layer.material = sel.name.clone();
    layer.epsilon_r = sel.values.get("epsilon_r").copied();
    layer.loss_tangent = sel.values.get("loss_tangent").copied();
    assert_eq!(
        layer,
        Layer { material: "Test laminate".into(), epsilon_r: Some(4.2), loss_tangent: Some(0.025) }
    );
}

#[test]
// req: REQ_BRD_033
fn req_brd_033_example_library_loads_with_all_kinds() {
    let example = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/materials/generic.toml");
    let lib = Materials::load(&example).unwrap();
    let kinds: Vec<MaterialKind> = lib.materials.iter().map(|m| m.kind).collect();
    assert!(kinds.contains(&MaterialKind::Dielectric));
    assert!(kinds.contains(&MaterialKind::Copper));
    assert!(kinds.contains(&MaterialKind::SolderMask));
    assert!(lib.select("Generic FR-4").is_some());
}
