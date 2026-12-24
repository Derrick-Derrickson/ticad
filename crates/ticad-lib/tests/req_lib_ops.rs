//! Library and footprint editing operations (T3.089, REQ_LIB_077).

use std::cell::RefCell;
use std::io;
use std::path::{Path, PathBuf};
use ticad_lib::ops::{self, Disposal};
use ticad_lib::{LibError, Library, PrettyLibrary};

/// A temporary directory removed when dropped.
struct TmpDir(PathBuf);

impl Drop for TmpDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn tmp_dir(tag: &str) -> TmpDir {
    let d = std::env::temp_dir().join(format!("ticad-lib-ops-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    TmpDir(d)
}

/// A footprint with a 3D model node, which the board model does not hold.
const R_0603: &str = r#"(footprint "R_0603"
	(version 20241229)
	(generator "pcbnew")
	(layer "F.Cu")
	(descr "Resistor SMD 0603")
	(pad "1" smd rect
		(at -0.825 0)
		(size 0.8 0.95)
		(layers "F.Cu" "F.Mask" "F.Paste")
	)
	(pad "2" smd rect
		(at 0.825 0)
		(size 0.8 0.95)
		(layers "F.Cu" "F.Mask" "F.Paste")
	)
	(model "${KICAD10_3DMODEL_DIR}/R_0603.step"
		(offset
			(xyz 0 0 0)
		)
	)
)
"#;

/// A library `name.pretty` under `root` holding `R_0603`.
fn library_with_r(root: &Path, name: &str) -> PrettyLibrary {
    let dir = ops::create_library(&root.join(name)).unwrap();
    std::fs::write(dir.join("R_0603.kicad_mod"), R_0603).unwrap();
    PrettyLibrary::open(dir)
}

fn read(path: &Path) -> String {
    std::fs::read_to_string(path).unwrap()
}

/// Every file name in a directory, hidden ones included.
fn files(dir: &Path) -> Vec<String> {
    let mut v: Vec<String> = std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
    v.sort();
    v
}

/// A trash that moves what it is given into `bin`, and records it.
fn trash_into<'a>(bin: &'a Path, seen: &'a RefCell<Vec<PathBuf>>) -> impl Fn(&Path) -> io::Result<()> + 'a {
    move |p: &Path| {
        std::fs::create_dir_all(bin)?;
        let n = seen.borrow().len();
        std::fs::rename(p, bin.join(format!("{n}-{}", p.file_name().unwrap().to_string_lossy())))?;
        seen.borrow_mut().push(p.to_owned());
        Ok(())
    }
}

// req: REQ_LIB_077
#[test]
fn req_lib_077_library_create_rename_copy_delete() {
    let tmp = tmp_dir("library");
    let root = &tmp.0;

    // create: a `.pretty` directory, the extension added when missing
    let made = ops::create_library(&root.join("mine")).unwrap();
    assert_eq!(made, root.join("mine.pretty"));
    assert!(made.is_dir());
    assert!(ops::create_library(&made).is_err(), "an existing library is not created again");
    std::fs::write(made.join("R_0603.kicad_mod"), R_0603).unwrap();

    // rename in place
    let renamed = ops::rename_library(&made, "ours").unwrap();
    assert_eq!(renamed, root.join("ours.pretty"));
    assert!(!made.exists());
    assert_eq!(read(&renamed.join("R_0603.kicad_mod")), R_0603);
    assert!(ops::rename_library(&renamed, "a/b").is_err(), "a name is not a path");

    // copy (also the library's save-as): the source stays, the copy is byte identical
    let copy = ops::copy_library(&renamed, &root.join("sub/copy.pretty")).unwrap();
    assert_eq!(read(&copy.join("R_0603.kicad_mod")), R_0603);
    assert_eq!(read(&renamed.join("R_0603.kicad_mod")), R_0603);
    assert!(ops::copy_library(&renamed, &copy).is_err(), "a library is never overwritten");
    assert!(ops::copy_library(&renamed, &renamed.join("inside.pretty")).is_err(), "not into itself");
    assert_eq!(files(&root.join("sub")), ["copy.pretty"], "no temporary directory is left");

    // move
    let moved = ops::move_library(&copy, &root.join("moved.pretty")).unwrap();
    assert!(!copy.exists() && moved.join("R_0603.kicad_mod").is_file());
    assert!(ops::move_library(&moved, &renamed).is_err(), "a library is never overwritten");

    // delete goes to the trash, so it can be recovered
    let seen = RefCell::new(Vec::new());
    let bin = root.join("bin");
    let trash = trash_into(&bin, &seen);
    ops::delete_library(&moved, Disposal::Trash(&trash)).unwrap();
    assert!(!moved.exists());
    assert_eq!(*seen.borrow(), std::slice::from_ref(&moved));
    assert!(bin.join("0-moved.pretty/R_0603.kicad_mod").is_file());

    // without a trash only an explicit permanent delete removes anything
    let none = |_: &Path| -> io::Result<()> { Err(io::Error::other("no trash here")) };
    let err = ops::delete_library(&renamed, Disposal::Trash(&none)).unwrap_err().to_string();
    assert!(err.contains("no trash here"), "{err}");
    assert!(renamed.is_dir());
    ops::delete_library(&renamed, Disposal::Permanent).unwrap();
    assert!(!renamed.exists());

    // a directory that is not a `.pretty` library is never renamed, moved or deleted
    let other = root.join("project");
    std::fs::create_dir(&other).unwrap();
    assert!(ops::delete_library(&other, Disposal::Permanent).is_err());
    assert!(ops::move_library(&other, &root.join("x.pretty")).is_err());
    assert!(other.is_dir());
}

// req: REQ_LIB_077
#[test]
fn req_lib_077_footprint_move_and_save_as() {
    let tmp = tmp_dir("footprint");
    let root = &tmp.0;
    let a = library_with_r(root, "a");
    let b = PrettyLibrary::open(ops::create_library(&root.join("b")).unwrap());

    // create
    ops::create_footprint(&a, "New").unwrap();
    assert_eq!(a.list().unwrap(), ["New", "R_0603"]);
    assert_eq!(a.load("New").unwrap().value, "New");
    assert!(ops::create_footprint(&a, "New").is_err());
    assert!(ops::create_footprint(&a, "../escape").is_err());

    // rename
    ops::rename_footprint(&a, "New", "Blank").unwrap();
    assert_eq!(a.list().unwrap(), ["Blank", "R_0603"]);
    assert!(read(&a.dir().join("Blank.kicad_mod")).starts_with("(footprint \"Blank\""));
    assert!(ops::rename_footprint(&a, "Blank", "R_0603").is_err(), "rename never overwrites");
    // a name that changes in case only, also where the file system ignores case
    ops::rename_footprint(&a, "Blank", "BLANK").unwrap();
    assert_eq!(files(a.dir()), ["BLANK.kicad_mod", "R_0603.kicad_mod"]);
    assert!(read(&a.dir().join("BLANK.kicad_mod")).starts_with("(footprint \"BLANK\""));
    ops::rename_footprint(&a, "BLANK", "Blank").unwrap();
    assert_eq!(files(a.dir()), ["Blank.kicad_mod", "R_0603.kicad_mod"]);

    // save as: another name in another library, everything else kept (the 3D model included)
    ops::save_footprint_as(&a, "R_0603", &b, "R_copy", false).unwrap();
    let text = read(&b.dir().join("R_copy.kicad_mod"));
    assert_eq!(text, R_0603.replacen("\"R_0603\"", "\"R_copy\"", 1));
    assert_eq!(read(&a.dir().join("R_0603.kicad_mod")), R_0603, "the source is untouched");
    assert!(ops::save_footprint_as(&a, "R_0603", &a, "R_0603", true).is_err(), "not onto itself");

    // an existing footprint is replaced only when asked
    assert!(ops::save_footprint_as(&a, "Blank", &b, "R_copy", false).is_err());
    assert_eq!(read(&b.dir().join("R_copy.kicad_mod")), text);
    ops::save_footprint_as(&a, "Blank", &b, "R_copy", true).unwrap();
    assert!(read(&b.dir().join("R_copy.kicad_mod")).contains("REF**"));

    // move: under the same name the file arrives byte identical
    ops::move_footprint(&a, "R_0603", &b, "R_0603", false).unwrap();
    assert_eq!(read(&b.dir().join("R_0603.kicad_mod")), R_0603);
    assert_eq!(a.list().unwrap(), ["Blank"]);
    assert!(matches!(ops::move_footprint(&a, "R_0603", &b, "Gone", false), Err(LibError::NotFound(_))));

    // delete goes to the trash
    let seen = RefCell::new(Vec::new());
    let bin = root.join("bin");
    let trash = trash_into(&bin, &seen);
    ops::delete_footprint(&a, "Blank", Disposal::Trash(&trash)).unwrap();
    assert!(a.list().unwrap().is_empty());
    assert!(bin.join("0-Blank.kicad_mod").is_file());

    // no temporary files are left behind
    assert!(files(a.dir()).is_empty(), "{:?}", files(a.dir()));
    assert_eq!(files(b.dir()), ["R_0603.kicad_mod", "R_copy.kicad_mod"]);
}

// req: REQ_LIB_077
#[test]
fn req_lib_077_cut_copy_paste_between_libraries() {
    let tmp = tmp_dir("clipboard");
    let root = &tmp.0;
    let a = library_with_r(root, "a");
    let b = PrettyLibrary::open(ops::create_library(&root.join("b")).unwrap());

    // copy: the clipboard format is board-file text holding the footprint
    let text = ops::copy_footprint(&a, "R_0603").unwrap();
    let tree = ticad_sexpr::parse(&text).unwrap();
    let board = ticad_model::read::from_sexpr(&tree).unwrap();
    assert_eq!(board.footprints.len(), 1);
    assert_eq!(board.footprints[0].pads.len(), 2);

    // paste into another library keeps everything, byte for byte
    assert_eq!(ops::paste_footprints(&b, &text, None, false).unwrap(), ["R_0603"]);
    assert_eq!(read(&b.dir().join("R_0603.kicad_mod")), R_0603);
    assert!(ops::paste_footprints(&b, &text, None, false).is_err(), "paste does not overwrite unasked");
    assert_eq!(ops::paste_footprints(&b, &text, Some("R_two"), false).unwrap(), ["R_two"]);
    assert_eq!(b.load("R_two").unwrap().pads.len(), 2);

    // a bare footprint, as KiCad's footprint editor copies it, pastes too
    assert_eq!(ops::paste_footprints(&b, R_0603, Some("R_kicad"), false).unwrap(), ["R_kicad"]);

    // cut: the text is returned and the footprint goes to the trash
    let seen = RefCell::new(Vec::new());
    let bin = root.join("bin");
    let trash = trash_into(&bin, &seen);
    let cut = ops::cut_footprint(&a, "R_0603", Disposal::Trash(&trash)).unwrap();
    assert_eq!(cut, text);
    assert!(a.list().unwrap().is_empty());
    assert_eq!(seen.borrow().len(), 1);
    ops::paste_footprints(&a, &cut, None, false).unwrap();
    assert_eq!(read(&a.dir().join("R_0603.kicad_mod")), R_0603);

    // the item's name is its file name, and an old-format file is never cut into unpastable text
    std::fs::write(a.dir().join("ByFile.kicad_mod"), R_0603).unwrap();
    let by_file = ops::copy_footprint(&a, "ByFile").unwrap();
    assert_eq!(ops::paste_footprints(&b, &by_file, None, false).unwrap(), ["ByFile"]);
    std::fs::write(a.dir().join("Old.kicad_mod"), "(module Old (layer F.Cu))").unwrap();
    assert!(ops::cut_footprint(&a, "Old", Disposal::Permanent).is_err());
    assert!(a.dir().join("Old.kicad_mod").is_file());

    // several footprints paste as a whole or not at all
    let two = r#"(kicad_pcb (version 20241229)
        (footprint "Lib:Fresh" (layer "F.Cu"))
        (footprint "R_0603" (layer "F.Cu")))"#;
    let before = files(b.dir());
    assert!(ops::paste_footprints(&b, two, None, false).is_err());
    assert_eq!(files(b.dir()), before);
    assert_eq!(ops::paste_footprints(&b, two, None, true).unwrap(), ["Fresh", "R_0603"]);

    // a footprint copied from where it is placed on a board is not silently misread
    let placed = r#"(kicad_pcb (version 20241229) (footprint "Lib:Placed" (layer "F.Cu") (at 10 20 90)))"#;
    let err = ops::paste_footprints(&b, placed, None, false).unwrap_err().to_string();
    assert!(err.contains("Placed"), "{err}");
    for bad in ["", "not a footprint", "(kicad_pcb (version 20241229))", "(footprint \"../x\")"] {
        assert!(ops::paste_footprints(&b, bad, None, false).is_err(), "{bad:?}");
    }
}

// req: REQ_LIB_077
#[test]
fn req_lib_077_read_only_library_refuses() {
    let tmp = tmp_dir("readonly");
    let root = &tmp.0;
    let ro = library_with_r(root, "ro");
    let rw = library_with_r(root, "rw");
    if !ticad_platform::set_dir_write_protected(ro.dir(), true).unwrap() {
        return; // this platform has no such permission
    }
    // A privileged user writes regardless: there is nothing to refuse then.
    let probe = ro.dir().join("probe");
    if std::fs::write(&probe, "").is_ok() {
        std::fs::remove_file(&probe).unwrap();
        ticad_platform::set_dir_write_protected(ro.dir(), false).unwrap();
        return;
    }

    let trash = |_: &Path| -> io::Result<()> { panic!("a read-only library was sent to the trash") };
    let trash = Disposal::Trash(&trash);
    let text = ops::copy_footprint(&ro, "R_0603").expect("reading is allowed");
    let refusals: Vec<(&str, Result<(), LibError>)> = vec![
        ("create", ops::create_footprint(&ro, "New")),
        ("rename", ops::rename_footprint(&ro, "R_0603", "Other")),
        ("delete", ops::delete_footprint(&ro, "R_0603", trash)),
        ("cut", ops::cut_footprint(&ro, "R_0603", trash).map(drop)),
        ("paste", ops::paste_footprints(&ro, &text, Some("P"), false).map(drop)),
        ("move out", ops::move_footprint(&ro, "R_0603", &rw, "Moved", false)),
        ("move in", ops::move_footprint(&rw, "R_0603", &ro, "Moved", false)),
        ("save as into", ops::save_footprint_as(&rw, "R_0603", &ro, "Saved", false)),
        ("rename library", ops::rename_library(ro.dir(), "other").map(drop)),
        ("move library", ops::move_library(ro.dir(), &root.join("elsewhere")).map(drop)),
        ("delete library", ops::delete_library(ro.dir(), trash)),
    ];
    // copying out of a read-only library is how it is made editable
    let saved = ops::save_footprint_as(&ro, "R_0603", &rw, "Editable", false);
    let copy = ops::copy_library(ro.dir(), &root.join("copy"));
    ticad_platform::set_dir_write_protected(ro.dir(), false).unwrap();

    for (what, r) in refusals {
        let err = r.expect_err(what);
        assert!(matches!(err, LibError::ReadOnly(_)), "{what}: {err}");
        assert!(err.to_string().contains("ro.pretty"), "{what} gives the reason: {err}");
    }
    saved.unwrap();
    let copy = copy.unwrap();
    ops::create_footprint(&PrettyLibrary::open(copy), "New").expect("the copy is writable");
    assert_eq!(files(ro.dir()), ["R_0603.kicad_mod"]);
    assert_eq!(files(rw.dir()), ["Editable.kicad_mod", "R_0603.kicad_mod"]);
}

#[test]
fn a_linked_directory_is_not_followed_by_a_copy() {
    let tmp = tmp_dir("linked");
    let root = &tmp.0;
    let a = library_with_r(root, "a");
    // a link back to the library itself would never end if followed
    if !ticad_platform::symlink_dir(a.dir(), &a.dir().join("loop")).unwrap() {
        return; // this platform needs a privilege for links
    }
    let err = ops::copy_library(a.dir(), &root.join("copy")).unwrap_err().to_string();
    assert!(err.contains("loop"), "{err}");
    assert_eq!(files(root), ["a.pretty"], "nothing half copied is left");
}

/// The child half of `deletes_go_to_the_desktop_trash`: run with its own data directory.
#[test]
#[ignore = "run by deletes_go_to_the_desktop_trash in a process of its own"]
fn desktop_trash_child() {
    let Some(root) = std::env::var_os("TICAD_OPS_TRASH_ROOT").map(PathBuf::from) else { return };
    let lib = library_with_r(&root, "lib");
    ops::delete_footprint(&lib, "R_0603", Disposal::desktop()).unwrap();
    assert!(lib.list().unwrap().is_empty());
}

#[test]
fn deletes_go_to_the_desktop_trash() {
    if !ticad_platform::trash_follows_data_dir() {
        return; // the trash cannot be redirected here, and a test must not fill the user's
    }
    let tmp = tmp_dir("desktop");
    let data = tmp.0.join("data");
    std::fs::create_dir_all(&data).unwrap();
    let out = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "desktop_trash_child", "--ignored"])
        .env("XDG_DATA_HOME", &data)
        .env("TICAD_OPS_TRASH_ROOT", &tmp.0)
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stdout));
    assert_eq!(read(&data.join("Trash/files/R_0603.kicad_mod")), R_0603);
    assert!(read(&data.join("Trash/info/R_0603.kicad_mod.trashinfo")).contains("R_0603.kicad_mod"));
}
