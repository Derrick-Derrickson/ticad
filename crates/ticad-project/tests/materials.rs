//! T1.081: the user-editable materials library. Dielectrics, copper weights and solder masks
//! with properties at one or more frequencies, saved as a TOML file next to the design.

use std::path::{Path, PathBuf};
use ticad_model::stack::{StackKind, StackLayer};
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

    // Select it into a real stack layer: the layer gets the name and the nominal values.
    let mut layer = StackLayer::new("dielectric 1", StackKind::Dielectric, 1_000_000);
    let sel = back.select("Test laminate").unwrap();
    layer.apply_material(&sel);
    assert_eq!(layer.slab.material, "Test laminate");
    assert_eq!(layer.slab.epsilon_r, Some(4.2));
    assert_eq!(layer.slab.loss_tangent, Some(0.025));
    assert_eq!(layer.weight, None);
}

#[test]
// req: REQ_BRD_033
fn req_brd_033_select_copper_and_mask_into_layers() {
    let example = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/materials/generic.toml");
    let lib = Materials::load(&example).unwrap();

    // A copper selection sets the layer's weight from weight_oz and carries no permittivity.
    let mut copper = StackLayer::new("F.Cu", StackKind::Copper, 35_000);
    copper.apply_material(&lib.select("Copper 2 oz").unwrap());
    assert_eq!(copper.slab.material, "Copper 2 oz");
    assert_eq!(copper.weight, Some(2.0));
    assert_eq!(copper.slab.epsilon_r, None);
    assert_eq!(copper.weight_oz(), 2.0);

    // A solder mask selection sets permittivity and loss tangent, and leaves the weight alone.
    let mut mask = StackLayer::new("F.Mask", StackKind::SolderMask, 10_000);
    mask.apply_material(&lib.select("Generic LPI mask").unwrap());
    assert_eq!(mask.slab.material, "Generic LPI mask");
    assert_eq!(mask.slab.epsilon_r, Some(3.3));
    assert_eq!(mask.slab.loss_tangent, Some(0.035));
    assert_eq!(mask.weight, None);
}

#[test]
// req: REQ_BRD_033
fn req_brd_033_rejects_bad_frequencies_and_duplicates() {
    let point = |freq: &str, eps: &str| {
        format!("[[material]]\nname = \"X\"\nkind = \"dielectric\"\n[[material.point]]\nfrequency_hz = {freq}\nepsilon_r = {eps}\n")
    };
    assert!(Materials::parse(&point("nan", "4.0")).is_err());
    assert!(Materials::parse(&point("-1e9", "4.0")).is_err());
    assert!(Materials::parse(&point("0.0", "4.0")).is_err());
    assert!(Materials::parse(&point("1e9", "inf")).is_err());
    let dup = format!("{}{}", point("1e9", "4.0"), point("1e9", "3.0"));
    let err = Materials::parse(&dup).unwrap_err().to_string();
    assert!(err.contains("more than once"), "{err}");

    // `at` with a non-finite frequency is None rather than a panic.
    let lib = Materials::parse(&point("1e9", "4.0")).unwrap();
    assert!(lib.at("X", f64::NAN).is_none());
    assert!(lib.at("X", f64::INFINITY).is_none());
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
