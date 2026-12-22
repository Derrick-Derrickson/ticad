//! Tests for `PrettyLibrary`, `LibId`, and footprint library resolution.
use std::path::{Path, PathBuf};
use ticad_lib::{LibId, Library, PrettyLibrary};
use ticad_model::Footprint;

/// A temporary directory removed when dropped.
struct TmpDir(PathBuf);

impl std::ops::Deref for TmpDir {
    type Target = Path;
    fn deref(&self) -> &Path {
        &self.0
    }
}

impl Drop for TmpDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn tmp_dir(tag: &str) -> TmpDir {
    let d = std::env::temp_dir().join(format!("ticad-lib-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    TmpDir(d)
}

const SAMPLE_KICAD_MOD: &str = r#"(footprint "R_0603"
	(version 20241229)
	(generator "pcbnew")
	(layer "F.Cu")
	(descr "Resistor SMD 0603")
	(tags "resistor")
	(property "Reference" "REF**"
		(at 0 -1.43 0)
		(layer "F.SilkS")
		(uuid "00000000-0000-0000-0000-000000000001")
		(effects
			(font
				(size 1 1)
				(thickness 0.15)
			)
		)
	)
	(property "Value" "R_0603"
		(at 0 1.43 0)
		(layer "F.Fab")
		(uuid "00000000-0000-0000-0000-000000000002")
		(effects
			(font
				(size 1 1)
				(thickness 0.15)
			)
		)
	)
	(pad "1" smd roundrect
		(at -0.825 0)
		(size 0.8 0.95)
		(layers "F.Cu" "F.Mask" "F.Paste")
		(roundrect_rratio 0.25)
		(uuid "00000000-0000-0000-0000-000000000003")
	)
	(pad "2" smd roundrect
		(at 0.825 0)
		(size 0.8 0.95)
		(layers "F.Cu" "F.Mask" "F.Paste")
		(roundrect_rratio 0.25)
		(uuid "00000000-0000-0000-0000-000000000004")
	)
)
"#;

#[test]
fn pretty_library_list_load_save_delete() {
    let dir = tmp_dir("crud");
    let pretty_dir = dir.join("TestLib.pretty");
    std::fs::create_dir_all(&pretty_dir).unwrap();
    std::fs::write(pretty_dir.join("R_0603.kicad_mod"), SAMPLE_KICAD_MOD).unwrap();
    std::fs::write(pretty_dir.join("README.txt"), "ignored").unwrap();

    let lib = PrettyLibrary::open(&pretty_dir);
    assert!(!lib.is_read_only());

    let names = lib.list().unwrap();
    assert_eq!(names, vec!["R_0603"]);

    let mut fp: Footprint = lib.load("R_0603").unwrap();
    assert_eq!(fp.pads.len(), 2);
    assert_eq!(fp.description, "Resistor SMD 0603");

    // Save under a new name and verify list/load and valid .kicad_mod header.
    fp.description = "Edited resistor".to_owned();
    lib.save("R_0603_Copy", &fp).unwrap();

    let copy_text = std::fs::read_to_string(pretty_dir.join("R_0603_Copy.kicad_mod")).unwrap();
    let after_name = copy_text
        .strip_prefix("(footprint \"R_0603_Copy\"")
        .expect("saved copy must start with (footprint \"R_0603_Copy\"");
    assert!(
        after_name.trim_start().starts_with("(version"),
        "saved copy must have (version ...) right after the footprint name, got:\n{copy_text}"
    );
    assert!(!copy_text.contains("(uuid \"\")"), "saved copy must not contain empty (uuid \"\")");
    let copy_tree = ticad_sexpr::parse(&copy_text).unwrap();
    assert!(copy_tree.child("at").is_none(), "saved copy must not have footprint-level (at ...)");

    let names = lib.list().unwrap();
    assert_eq!(names, vec!["R_0603", "R_0603_Copy"]);

    let loaded_copy = lib.load("R_0603_Copy").unwrap();
    assert_eq!(loaded_copy.description, "Edited resistor");
    assert_eq!(loaded_copy.pads.len(), 2);

    // Delete the copy and verify it is gone.
    lib.delete("R_0603_Copy").unwrap();
    assert_eq!(lib.list().unwrap(), vec!["R_0603"]);
    assert!(lib.load("R_0603_Copy").is_err());
    assert!(lib.delete("R_0603_Copy").is_err());

    // LibId parsing and formatting.
    let id: LibId = "Resistor_SMD:R_0603".parse().unwrap();
    assert_eq!(id.nickname, "Resistor_SMD");
    assert_eq!(id.name, "R_0603");
    assert_eq!(id.to_string(), "Resistor_SMD:R_0603");
}

#[test]
fn pretty_save_round_trips_bytes() {
    let dir = tmp_dir("roundtrip");
    let pretty_dir = dir.join("RoundTrip.pretty");
    std::fs::create_dir_all(&pretty_dir).unwrap();

    let name = "R_0603_1608Metric";
    let original_bytes = include_bytes!("data/R_0603_1608Metric.kicad_mod");
    let dest = pretty_dir.join(format!("{name}.kicad_mod"));
    std::fs::write(&dest, original_bytes).unwrap();

    let lib = PrettyLibrary::open(&pretty_dir);
    let fp = lib.load(name).unwrap();
    lib.save(name, &fp).unwrap();

    let saved_bytes = std::fs::read(&dest).unwrap();
    assert_eq!(saved_bytes, original_bytes, "load then save must be byte-identical");
}

#[test]
fn pretty_save_fresh_and_uncached_writes_valid_kicad_mod() {
    let dir = tmp_dir("fresh");
    let pretty_dir = dir.join("Fresh.pretty");
    std::fs::create_dir_all(&pretty_dir).unwrap();
    std::fs::write(
        pretty_dir.join("R_0603_1608Metric.kicad_mod"),
        include_bytes!("data/R_0603_1608Metric.kicad_mod"),
    )
    .unwrap();

    // Load from one instance, then save from a fresh PrettyLibrary instance (no cache entry).
    let fp = PrettyLibrary::open(&pretty_dir).load("R_0603_1608Metric").unwrap();
    assert!(!fp.graphics.is_empty(), "fixture must contain graphic items");
    let fresh_lib = PrettyLibrary::open(&pretty_dir);
    fresh_lib.save("R_0603_Fresh", &fp).unwrap();

    let text = std::fs::read_to_string(pretty_dir.join("R_0603_Fresh.kicad_mod")).unwrap();
    let after_name = text
        .strip_prefix("(footprint \"R_0603_Fresh\"")
        .expect("fresh save must start with (footprint \"R_0603_Fresh\"");
    assert!(after_name.trim_start().starts_with("(version"), "missing (version ...) header:\n{text}");
    assert!(text.contains("(generator \"ticad\")"), "missing (generator \"ticad\"):\n{text}");
    assert!(!text.contains("(uuid \"\")"), "must not contain empty (uuid \"\"):\n{text}");
    let tree = ticad_sexpr::parse(&text).unwrap();
    assert!(tree.child("at").is_none(), "must not have footprint-level (at ...):\n{text}");

    let reloaded = fresh_lib.load("R_0603_Fresh").unwrap();
    assert_eq!(reloaded.lib_id, "R_0603_Fresh");
    assert_eq!(reloaded.pads.len(), 2);
    assert_eq!(reloaded.graphics.len(), fp.graphics.len());
}

#[test]
fn pretty_load_repairs_duplicate_uuids_before_caching() {
    let dir = tmp_dir("dup_uuid");
    let pretty_dir = dir.join("Dup.pretty");
    std::fs::create_dir_all(&pretty_dir).unwrap();

    let dup_mod = SAMPLE_KICAD_MOD.replace(
        "00000000-0000-0000-0000-000000000004",
        "00000000-0000-0000-0000-000000000003",
    );
    std::fs::write(pretty_dir.join("R_0603.kicad_mod"), dup_mod).unwrap();

    let lib = PrettyLibrary::open(&pretty_dir);
    let mut fp = lib.load("R_0603").unwrap();
    assert_ne!(fp.pads[0].uuid, fp.pads[1].uuid, "load must repair duplicate pad uuids");

    // Edit pad 2 and save; the cached tree must have the repaired uuid so pad 2 is updated.
    fp.pads[1].number = "3".to_owned();
    lib.save("R_0603", &fp).unwrap();

    let reloaded = PrettyLibrary::open(&pretty_dir).load("R_0603").unwrap();
    assert_eq!(reloaded.pads[0].number, "1");
    assert_eq!(reloaded.pads[1].number, "3");
}

#[test]
fn netlist_import_still_resolves_footprints() {
    let dir = tmp_dir("resolve");
    let pretty = dir.join("MyLib.pretty");
    std::fs::create_dir_all(&pretty).unwrap();
    let mod_path = pretty.join("R_0603.kicad_mod");
    std::fs::write(&mod_path, SAMPLE_KICAD_MOD).unwrap();

    let libs = ticad_lib::FootprintLibs::new(&[dir.to_path_buf()], None);
    let found = libs.find("MyLib:R_0603").unwrap();
    assert_eq!(found, mod_path);

    let err = libs.find("MyLib:Missing").unwrap_err();
    assert!(!err.is_empty());
}

