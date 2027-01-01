//! The project archive (T4.066, REQ_OUT_177).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use ticad_drc::DrcMode;
use ticad_edit::Registry;
use ticad_edit::commands::registry;
use ticad_edit::tl::parse_line;
use ticad_engine::{Engine, Reply};
use ticad_lib::library::{LibId, Library};
use ticad_lib::model_paths::{ModelPathResolver, Status, board_refs};
use ticad_lib::{BlockInfo, BlockLibrary, DesignBlock, DrillDef, PadstackDef, PadstackLibs, Resolver};
use ticad_model::board::{PadKind, PadShape};

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> TempDir {
        let dir = std::env::temp_dir().join(format!("ticad-archive-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        TempDir(dir.canonicalize().unwrap())
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn write(path: &Path, text: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

/// Every file under `dir` by its path relative to it.
fn tree(dir: &Path) -> BTreeMap<String, Vec<u8>> {
    fn walk(root: &Path, dir: &Path, out: &mut BTreeMap<String, Vec<u8>>) {
        for entry in std::fs::read_dir(dir).unwrap() {
            let p = entry.unwrap().path();
            if p.is_dir() {
                walk(root, &p, out);
            } else {
                let name = p.strip_prefix(root).unwrap().to_string_lossy().replace('\\', "/");
                out.insert(name, std::fs::read(&p).unwrap());
            }
        }
    }
    let mut out = BTreeMap::new();
    walk(dir, dir, &mut out);
    out
}

fn run(reg: &Registry, e: &mut Engine, line: &str) -> Reply {
    let (id, params) = parse_line(reg, line).unwrap().unwrap_or_else(|| panic!("not a command: {line}"));
    reg.invoke(e, &id, params)
}

fn ok(reg: &Registry, e: &mut Engine, line: &str) -> Reply {
    let r = run(reg, e, line);
    assert!(!r.is_error, "{line}: {}", r.text);
    r
}

fn engine() -> (Arc<Registry>, Engine) {
    let reg = Arc::new(registry());
    let mut e = Engine::new();
    e.set_dispatch(reg.clone());
    (reg, e)
}

fn footprint_file(name: &str, model: &str) -> String {
    format!(
        "(footprint \"{name}\"\n\t(version 20240108)\n\t(generator \"pcbnew\")\n\t(layer \"F.Cu\")\n\t(attr smd)\n\t(pad \"1\" smd rect (at -1 0) (size 1 1) (layers \"F.Cu\"))\n\t(pad \"2\" smd rect (at 1 0) (size 1 1) (layers \"F.Cu\"))\n\t(model \"{model}\"\n\t\t(offset (xyz 0 0 0))\n\t\t(scale (xyz 1 1 1))\n\t\t(rotate (xyz 0 0 0))\n\t)\n)\n"
    )
}

fn placed(lib_id: &str, reference: &str, n: u32, model: &str) -> String {
    format!(
        "\t(footprint \"{lib_id}\"\n\t\t(layer \"F.Cu\")\n\t\t(uuid \"00000000-0000-0000-0000-0000000001{n:02}\")\n\t\t(at {} 50)\n\t\t(property \"Reference\" \"{reference}\" (at 0 -2 0) (layer \"F.SilkS\") (uuid \"00000000-0000-0000-0000-0000000002{n:02}\"))\n\t\t(attr smd)\n\t\t(pad \"1\" smd rect (at -1 0) (size 1 1) (layers \"F.Cu\") (uuid \"00000000-0000-0000-0000-0000000003{n:02}\"))\n\t\t(pad \"2\" smd rect (at 1 0) (size 1 1) (layers \"F.Cu\") (uuid \"00000000-0000-0000-0000-0000000004{n:02}\"))\n\t\t(model \"{model}\"\n\t\t\t(offset (xyz 0 0 0))\n\t\t\t(scale (xyz 1 1 1))\n\t\t\t(rotate (xyz 0 0 0))\n\t\t)\n\t)\n",
        20 + n * 10
    )
}

fn board(footprints: &str) -> String {
    format!(
        "(kicad_pcb\n\t(version 20240108)\n\t(generator \"pcbnew\")\n\t(layers\n\t\t(0 \"F.Cu\" signal)\n\t\t(31 \"B.Cu\" signal)\n\t\t(37 \"F.SilkS\" user)\n\t\t(44 \"Edge.Cuts\" user)\n\t)\n\t(net 0 \"\")\n{footprints})\n"
    )
}

/// A project under `base/work` whose libraries, models and drawing sheet are partly in
/// `base/shared`, outside it. Returns the board's path.
fn project(base: &Path) -> PathBuf {
    let shared = base.join("shared");
    let work = base.join("work");
    let shared_text = shared.to_string_lossy().replace('\\', "/");

    write(&shared.join("Ext.pretty/R.kicad_mod"), &footprint_file("R", "${SHARED}/models/r.wrl"));
    write(&shared.join("Ext.pretty/Unused.kicad_mod"), &footprint_file("Unused", "${SHARED}/models/unused.wrl"));
    write(&shared.join("models/r.wrl"), "#VRML V2.0 utf8\n# r\n");
    write(&shared.join("models/x.wrl"), "#VRML V2.0 utf8\n# x\n");
    write(&shared.join("models/unused.wrl"), "#VRML V2.0 utf8\n# unused\n");
    write(&shared.join("frame.kicad_wks"), "(kicad_wks (version 20231118) (generator \"pl_editor\"))\n");

    write(&shared.join("Ext.pretty/B.kicad_mod"), &footprint_file("B", "${SHARED}/models/b.wrl"));
    write(&shared.join("models/b.wrl"), "#VRML V2.0 utf8\n# b\n");

    write(&work.join("local.pretty/C.kicad_mod"), &footprint_file("C", "${KIPRJMOD}/shapes/c.wrl"));
    write(&work.join("shapes/c.wrl"), "#VRML V2.0 utf8\n# c\n");
    let footprints = [
        placed("ArchiveExt:R", "R1", 1, "${SHARED}/models/r.wrl"),
        placed("ArchiveLocal:C", "C1", 2, "${KIPRJMOD}/shapes/c.wrl"),
        // In no library on this machine: the board's copy is all there is.
        placed("ArchiveGone:X", "X1", 3, &format!("{shared_text}/models/x.wrl")),
    ];
    write(&work.join("amp.kicad_pcb"), &board(&footprints.concat()));
    write(
        &work.join("fp-lib-table"),
        "(fp_lib_table\n\t(version 7)\n\t(lib (name \"ArchiveExt\")(type \"KiCad\")(uri \"${SHARED}/Ext.pretty\")(options \"\")(descr \"\"))\n\t(lib (name \"ArchiveLocal\")(type \"KiCad\")(uri \"${KIPRJMOD}/local.pretty\")(options \"\")(descr \"\"))\n\t(lib (name \"Spare\")(type \"KiCad\")(uri \"${MYLIBS}/spare.pretty\")(options \"\")(descr \"\"))\n)\n",
    );
    // Libraries no board uses, one in the project named through a variable and by absolute path.
    let work_text = work.to_string_lossy().replace('\\', "/");
    write(&work.join("vendor/spare.pretty/S.kicad_mod"), &footprint_file("S", "${KIPRJMOD}/shapes/c.wrl"));
    write(&work.join("vendor/parts.kicad_sym"), "(kicad_symbol_lib (version 20231120) (generator \"kicad_symbol_editor\"))\n");
    write(
        &work.join("sym-lib-table"),
        &format!("(sym_lib_table\n\t(version 7)\n\t(lib (name \"Parts\")(type \"KiCad\")(uri \"{work_text}/vendor/parts.kicad_sym\")(options \"\")(descr \"\"))\n\t(lib (name \"PartsVar\")(type \"KiCad\")(uri \"${{MYLIBS}}/parts.kicad_sym\")(options \"\")(descr \"\"))\n)\n"),
    );
    write(&work.join("ticad.toml"), &format!("[paths]\nSHARED = \"{shared_text}\"\nMYLIBS = \"{work_text}/vendor\" # own\n"));
    write(&work.join("amp.kicad_pro"), "{\n  \"pcbnew\": {\n    \"page_layout_descr_file\": \"../shared/frame.kicad_wks\"\n  }\n}\n");
    write(&work.join("amp.kicad_dru"), "(version 1)\n");
    write(&work.join("release.ticad_job"), "version = 1\n\n[[step]]\ngenerator = \"excellon\"\n");
    write(&work.join("assembly.ticad_dwg"), "(ticad_dwg\n\t(version \"1\")\n)\n");

    // The project padstack library, and a design block library with a board that uses footprints
    // the project's board does not, and with a schematic-only block.
    padstack(&work);
    let blocks = BlockLibrary::open(work.join("Blocks.kicad_blocks"));
    let footprints = [
        placed("ArchiveExt:B", "R2", 4, "${SHARED}/models/b.wrl"),
        placed("ArchiveBlockOnly:Y", "Y1", 5, &format!("{shared_text}/models/x.wrl")),
    ];
    let info = BlockInfo { description: "Input stage".into(), revision: 3, ..BlockInfo::default() };
    blocks.save("amp", &DesignBlock { info: info.clone(), board: board(&footprints.concat()) }).unwrap();
    write(&blocks.dir().join("amp.kicad_block/amp.kicad_sch"), "(kicad_sch (version 20231120) (generator \"eeschema\"))\n");
    blocks.save("sheet", &DesignBlock { info, board: String::new() }).unwrap();
    write(
        &work.join("design-block-lib-table"),
        &format!("(design_block_lib_table\n\t(version 7)\n\t(lib (name \"Blocks\")(type \"KiCad\")(uri \"{work_text}/Blocks.kicad_blocks\")(options \"\")(descr \"\"))\n)\n"),
    );

    // Not part of the archive.
    write(&work.join("plugins/stamp/plugin.toml"), "name = \"stamp\"\n");
    write(&blocks.dir().join("amp.kicad_block/token.json"), "{}\n");
    write(&work.join("stray.tpadstack"), "not in the padstack library\n");
    write(&work.join("amp.kicad_prl"), "{}\n");
    write(&work.join(".env"), "TOKEN=secret\n");
    write(&work.join("api_key.txt"), "secret\n");
    write(&work.join("outputs/release/amp.drl"), "M48\n");
    work.join("amp.kicad_pcb")
}

/// Save the padstack `Std` in the project library beside the boards of `dir`.
fn padstack(dir: &Path) {
    let def = PadstackDef::pad("Std", PadKind::Smd, PadShape::Circle, (1_000_000, 1_000_000), None::<DrillDef>);
    write(&dir.join("padstacks/Std.tpadstack"), &def.to_text());
}

fn open(reg: &Registry, e: &mut Engine, board: &Path) {
    ok(reg, e, &format!("board.open \"{}\"", board.display()));
}

// req: REQ_OUT_177
#[test]
fn req_out_177_archive_holds_project_footprints_models_sheets_settings() {
    let tmp = TempDir::new("whole");
    let source = tmp.0.join("source");
    let board_file = project(&source);
    let (reg, mut e) = engine();
    open(&reg, &mut e, &board_file);
    ok(&reg, &mut e, "panel.new pair.ticad_panel");
    ok(&reg, &mut e, "panel.add_instance pair.ticad_panel amp.kicad_pcb");
    ok(&reg, &mut e, "project.set_revision B2");

    let r = run(&reg, &mut e, "project.archive ../amp.zip");
    assert!(r.is_error && r.text.contains("board.save"), "unsaved changes must be refused: {}", r.text);
    ok(&reg, &mut e, "board.save");

    let before = tree(&source.join("work"));
    let zip = tmp.0.join("amp-B2.zip");
    let reply = ok(&reg, &mut e, &format!("project.archive \"{}/amp-${{REVISION}}.zip\"", tmp.0.display()));
    assert!(zip.is_file(), "the name uses the revision: {}", reply.text);
    assert!(reply.text.contains("ArchiveGone:X"), "a footprint taken from the board is reported: {}", reply.text);
    assert_eq!(tree(&source.join("work")), before, "archiving must not change the project");
    let notes = reply.text;

    // Nothing of the source, and none of its libraries, is left when the archive is opened.
    drop(e);
    std::fs::remove_dir_all(&source).unwrap();
    let target = tmp.0.join("elsewhere/amp");
    let (reg, mut e) = engine();
    let reply = ok(&reg, &mut e, &format!("project.unarchive \"{}\" \"{}\"", zip.display(), target.display()));
    let opened = target.join("amp.kicad_pcb");
    assert_eq!(e.board_path().as_deref(), Some(opened.as_path()), "{}", reply.text);

    let files = tree(&target);
    for wanted in [
        "amp.kicad_pcb",
        "amp.kicad_pro",
        "amp.kicad_dru",
        "ticad.toml",
        "fp-lib-table",
        "release.ticad_job",
        "assembly.ticad_dwg",
        "pair.ticad_panel",
        "sheets/frame.kicad_wks",
        "local.pretty/C.kicad_mod",
        "sym-lib-table",
        "vendor/spare.pretty/S.kicad_mod",
        "vendor/parts.kicad_sym",
        "shapes/c.wrl",
        "libraries/ArchiveExt.pretty/R.kicad_mod",
        "libraries/ArchiveGone.pretty/X.kicad_mod",
        "models/r.wrl",
        "models/x.wrl",
        "padstacks/Std.tpadstack",
        "design-block-lib-table",
        "Blocks.kicad_blocks/amp.kicad_block/amp.kicad_pcb",
        "Blocks.kicad_blocks/amp.kicad_block/amp.json",
        "Blocks.kicad_blocks/amp.kicad_block/amp.kicad_sch",
        "Blocks.kicad_blocks/sheet.kicad_block/sheet.json",
        "libraries/ArchiveExt.pretty/B.kicad_mod",
        "libraries/ArchiveBlockOnly.pretty/Y.kicad_mod",
        "models/b.wrl",
    ] {
        assert!(files.contains_key(wanted), "{wanted} is missing from {:?}", files.keys().collect::<Vec<_>>());
    }
    for unwanted in [
        "amp.kicad_prl",
        ".env",
        "api_key.txt",
        "outputs/release/amp.drl",
        "libraries/ArchiveExt.pretty/Unused.kicad_mod",
        "models/unused.wrl",
        "plugins/stamp/plugin.toml",
        "Blocks.kicad_blocks/amp.kicad_block/token.json",
        "stray.tpadstack",
    ] {
        assert!(!files.contains_key(unwanted), "{unwanted} must not be archived");
    }
    assert!(notes.contains("plugins in `plugins` are not archived"), "{notes}");
    assert!(notes.contains("boards: 1,"), "a design block is not a board of the project: {notes}");
    assert!(!notes.contains("sheet.kicad_pcb"), "a schematic-only block is not a fault: {notes}");

    // The padstack and the design block are found by their names where the archive is opened.
    PadstackLibs::for_board(Some(&opened)).resolve("Std").unwrap();
    let located = ticad_lib::blocks::locate(Some(&opened), "Blocks").unwrap();
    assert!(!located.unlisted, "the library has its table row");
    let block = located.library.load("amp").unwrap();
    assert_eq!((block.info.description.as_str(), block.info.revision), ("Input stage", 3));
    // What the block uses is beside the board that owns the library, named from there.
    for model in ["\"${KIPRJMOD}/models/b.wrl\"", "\"${KIPRJMOD}/models/x.wrl\""] {
        assert!(block.board.contains(model), "{model}: {}", block.board);
    }
    let in_blocks: Vec<&str> = files.keys().filter_map(|k| k.strip_prefix("Blocks.kicad_blocks/")).collect();
    assert_eq!(
        in_blocks,
        ["amp.kicad_block/amp.json", "amp.kicad_block/amp.kicad_pcb", "amp.kicad_block/amp.kicad_sch", "sheet.kicad_block/sheet.json", "sheet.kicad_block/sheet.kicad_pcb"]
    );
    let resolver = Resolver::for_board(Some(&opened)).0;
    for (nickname, name) in [("ArchiveExt", "B"), ("ArchiveBlockOnly", "Y")] {
        resolver.find(&LibId::new(nickname, name)).unwrap();
    }

    let board = e.board().unwrap();
    assert_eq!(board.footprints.len(), 3);
    let missing: Vec<_> = e
        .check_library_footprints(&[], DrcMode::Batch)
        .unwrap()
        .into_iter()
        .filter(|v| v.kind == "lib_footprint_issues")
        .map(|v| v.rule)
        .collect();
    assert!(missing.is_empty(), "missing footprints: {missing:?}");
    let resolver = ModelPathResolver::for_board(Some(&opened));
    let refs = board_refs(e.board().unwrap(), &resolver);
    assert_eq!(refs.len(), 3);
    for r in &refs {
        let Status::Found(file) = &r.status else { panic!("{}: {} is {:?}", r.owner, r.path, r.status) };
        assert!(file.canonicalize().unwrap().starts_with(&target), "{}", file.display());
    }
    let library_model = String::from_utf8(files["libraries/ArchiveExt.pretty/R.kicad_mod"].clone()).unwrap();
    assert!(library_model.contains("\"${KIPRJMOD}/models/r.wrl\""), "{library_model}");
    let pro = String::from_utf8(files["amp.kicad_pro"].clone()).unwrap();
    assert!(pro.contains("\"sheets/frame.kicad_wks\""), "{pro}");
    assert!(String::from_utf8(files["fp-lib-table"].clone()).unwrap().contains("${KIPRJMOD}/libraries/ArchiveExt.pretty"));
    let text = |name: &str| String::from_utf8(files[name].clone()).unwrap();
    assert!(text("fp-lib-table").contains("\"${KIPRJMOD}/vendor/spare.pretty\""), "{}", text("fp-lib-table"));
    assert_eq!(text("sym-lib-table").matches("\"${KIPRJMOD}/vendor/parts.kicad_sym\"").count(), 2, "{}", text("sym-lib-table"));
    let settings = text("ticad.toml");
    assert!(settings.contains("MYLIBS = \"${KIPRJMOD}/vendor\" # own"), "{settings}");
    // A folder outside the project keeps its value, and the user is told.
    assert!(notes.contains("path variable SHARED") && !notes.contains("path variable MYLIBS"), "{notes}");
    let table = text("design-block-lib-table");
    assert!(table.contains("\"${KIPRJMOD}/Blocks.kicad_blocks\""), "{table}");
    let work_text = source.join("work").to_string_lossy().replace('\\', "/");
    for name in ["amp.kicad_pcb", "amp.kicad_pro", "fp-lib-table", "sym-lib-table", "design-block-lib-table", "ticad.toml"] {
        assert!(!text(name).replace('\\', "/").contains(&work_text), "{name} still names the project's old folder: {}", text(name));
    }
}

#[test]
fn archive_is_byte_identical_wherever_the_project_is() {
    let tmp = TempDir::new("same");
    let mut archives = Vec::new();
    for place in ["one", "another/deeper"] {
        // The same machine paths must not end up in the archive, so there is no `[paths]` table.
        let base = tmp.0.join(place);
        let board_file = project(&base);
        std::fs::remove_file(base.join("work/ticad.toml")).unwrap();
        let (reg, mut e) = engine();
        open(&reg, &mut e, &board_file);
        ok(&reg, &mut e, "project.archive ../amp.zip");
        let first = std::fs::read(base.join("amp.zip")).unwrap();
        ok(&reg, &mut e, "project.archive ../amp.zip");
        assert_eq!(std::fs::read(base.join("amp.zip")).unwrap(), first);
        archives.push(first);
    }
    assert!(archives[0] == archives[1], "the two archives differ");
}

#[test]
fn archive_takes_in_a_panel_board_from_outside_the_project() {
    let tmp = TempDir::new("panel");
    let board_file = project(&tmp.0);
    write(&tmp.0.join("other/coupon.kicad_pcb"), &board(&placed("ArchiveGone:X", "X9", 9, "${KIPRJMOD}/none.wrl")));
    write(&tmp.0.join("other/coupon.kicad_dru"), "(version 1)\n");
    write(&tmp.0.join("other/sym-lib-table"), "(sym_lib_table\n\t(version 7)\n)\n");
    write(&tmp.0.join("other/design-block-lib-table"), "(design_block_lib_table\n\t(version 7)\n)\n");
    padstack(&tmp.0.join("other"));
    write(&tmp.0.join("other/plugins/stamp/plugin.toml"), "name = \"stamp\"\n");
    let (reg, mut e) = engine();
    open(&reg, &mut e, &board_file);
    ok(&reg, &mut e, "panel.new pair.ticad_panel");
    ok(&reg, &mut e, "panel.add_instance pair.ticad_panel ../other/coupon.kicad_pcb");
    let reply = ok(&reg, &mut e, "project.archive ../amp.zip");
    assert!(reply.text.contains("none.wrl"), "a model that is not there is reported: {}", reply.text);
    assert!(reply.text.contains("`boards/coupon/plugins`"), "{}", reply.text);
    ok(&reg, &mut e, &format!("project.unarchive ../amp.zip \"{}\"", tmp.0.join("out").display()));
    let files = tree(&tmp.0.join("out"));
    for wanted in [
        "boards/coupon/coupon.kicad_pcb",
        "boards/coupon/coupon.kicad_dru",
        "boards/coupon/sym-lib-table",
        "boards/coupon/design-block-lib-table",
        "boards/coupon/padstacks/Std.tpadstack",
        "boards/coupon/libraries/ArchiveGone.pretty/X.kicad_mod",
    ] {
        assert!(files.contains_key(wanted), "{wanted} is missing from {:?}", files.keys().collect::<Vec<_>>());
    }
    let panel = String::from_utf8(files["pair.ticad_panel"].clone()).unwrap();
    assert!(panel.contains("\"boards/coupon/coupon.kicad_pcb\""), "{panel}");
}

/// A stored zip file of `entries`.
fn zip(entries: &[(&str, &[u8])]) -> Vec<u8> {
    let (mut out, mut central) = (Vec::new(), Vec::new());
    for (name, data) in entries {
        let mut crc = flate2::Crc::new();
        crc.update(data);
        let offset = out.len() as u32;
        let mut common = Vec::new();
        for v in [20u16, 0, 0, 0, 0x21] {
            common.extend(v.to_le_bytes());
        }
        for v in [crc.sum(), data.len() as u32, data.len() as u32] {
            common.extend(v.to_le_bytes());
        }
        common.extend((name.len() as u16).to_le_bytes());
        common.extend(0u16.to_le_bytes());
        out.extend(0x0403_4b50u32.to_le_bytes());
        out.extend(&common);
        out.extend(name.as_bytes());
        out.extend(*data);
        central.extend(0x0201_4b50u32.to_le_bytes());
        central.extend(20u16.to_le_bytes());
        central.extend(&common);
        central.extend([0; 10]);
        central.extend(offset.to_le_bytes());
        central.extend(name.as_bytes());
    }
    let start = out.len() as u32;
    let length = central.len() as u32;
    out.extend(central);
    out.extend(0x0605_4b50u32.to_le_bytes());
    for v in [0, 0, entries.len() as u16, entries.len() as u16] {
        out.extend(v.to_le_bytes());
    }
    out.extend(length.to_le_bytes());
    out.extend(start.to_le_bytes());
    out.extend(0u16.to_le_bytes());
    out
}

#[test]
fn unarchive_refuses_to_leave_the_target_or_to_replace_a_file() {
    let tmp = TempDir::new("unsafe");
    let manifest: &[u8] = b"version = 1\nopen = \"a.kicad_pcb\"\n";
    let empty = board("");
    let (reg, mut e) = engine();
    let target = tmp.0.join("target");
    let absolute = tmp.0.join("absolute.txt").to_string_lossy().into_owned();
    for bad in ["../evil.txt", "sub/../../evil.txt", absolute.as_str(), "c:/evil.txt", "..\\evil.txt", ".git/config"] {
        let file = tmp.0.join("bad.zip");
        std::fs::write(&file, zip(&[("ticad-archive.toml", manifest), ("a.kicad_pcb", empty.as_bytes()), (bad, b"x")])).unwrap();
        let r = run(&reg, &mut e, &format!("project.unarchive \"{}\" \"{}\"", file.display(), target.display()));
        assert!(r.is_error && r.text.contains("unsafe path"), "{bad}: {}", r.text);
        assert!(!target.exists(), "{bad}: nothing may be written");
    }
    assert!(!tmp.0.join("evil.txt").exists() && !tmp.0.join("absolute.txt").exists());

    let file = tmp.0.join("plain.zip");
    std::fs::write(&file, zip(&[("ticad-archive.toml", manifest), ("a.kicad_pcb", empty.as_bytes())])).unwrap();
    write(&target.join("a.kicad_pcb"), "mine\n");
    let r = run(&reg, &mut e, &format!("project.unarchive \"{}\" \"{}\"", file.display(), target.display()));
    assert!(r.is_error && r.text.contains("a.kicad_pcb"), "{}", r.text);
    assert_eq!(std::fs::read_to_string(target.join("a.kicad_pcb")).unwrap(), "mine\n");

    std::fs::write(tmp.0.join("other.zip"), zip(&[("readme.txt", b"x")])).unwrap();
    let r = run(&reg, &mut e, &format!("project.unarchive \"{}\"", tmp.0.join("other.zip").display()));
    assert!(r.is_error && r.text.contains("not a ticad project archive"), "{}", r.text);
}
