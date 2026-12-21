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

    // Save under a new name and verify list/load.
    fp.description = "Edited resistor".to_owned();
    lib.save("R_0603_Copy", &fp).unwrap();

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

    let kicad_file = Path::new("/usr/share/kicad/footprints/Resistor_SMD.pretty/R_0603_1608Metric.kicad_mod");
    let (name, original_bytes) = if kicad_file.exists() {
        ("R_0603_1608Metric", std::fs::read(kicad_file).unwrap())
    } else {
        ("R_0603", SAMPLE_KICAD_MOD.as_bytes().to_vec())
    };

    let dest = pretty_dir.join(format!("{name}.kicad_mod"));
    std::fs::write(&dest, &original_bytes).unwrap();

    let lib = PrettyLibrary::open(&pretty_dir);
    let fp = lib.load(name).unwrap();
    lib.save(name, &fp).unwrap();

    let saved_bytes = std::fs::read(&dest).unwrap();
    assert_eq!(saved_bytes, original_bytes, "load then save must be byte-identical");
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

