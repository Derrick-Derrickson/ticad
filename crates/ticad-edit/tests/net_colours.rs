//! Acceptance tests for net and net class colours (T2.130: REQ_RTE_159, REQ_UI_100, REQ_UI_101).

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use ticad_edit::appearance::Color;
use ticad_edit::net_colours::{NetColourAssignment, NetColourMode, NetColours, NetPattern};
use ticad_edit::Registry;
use ticad_engine::command::Params;
use ticad_engine::Engine;

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        static N: AtomicUsize = AtomicUsize::new(0);
        let n = N.fetch_add(1, Ordering::Relaxed);
        let dir =
            std::env::temp_dir().join(format!("ticad_net_colours_{}_{}_{n}", std::process::id(), tag));
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn copy_corpus_board(name: &str, tag: &str) -> (TempDir, PathBuf) {
    let src_dir = Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .map(|a| a.join("corpus/boards").join(name))
        .find(|p| p.is_dir())
        .expect("corpus board dir not found");
    let dir = TempDir::new(tag);
    for entry in std::fs::read_dir(&src_dir).unwrap() {
        let entry = entry.unwrap();
        if entry.file_type().unwrap().is_file() {
            std::fs::copy(entry.path(), dir.0.join(entry.file_name())).unwrap();
        }
    }
    let pcb = dir.0.join(format!("{name}.kicad_pcb"));
    (dir, pcb)
}

// req: REQ_RTE_159
#[test]
fn req_rte_159_net_colours_on_tracks_pads_zones_ratsnest() {
    let (_dir, pcb) = copy_corpus_board("pic_programmer", "rte159");
    let mut engine = Engine::new();
    engine.open(&pcb).unwrap();
    let reg = ticad_edit::commands::registry();

    // Create a Power net class covering GND and VCC.
    let r = reg.invoke(
        &mut engine,
        "netclass.set",
        Params::new()
            .text("name", "Power")
            .text("settings", "clearance=0.2"),
    );
    assert!(!r.is_error, "{}", r.text);
    let r = reg.invoke(
        &mut engine,
        "netclass.assign",
        Params::new()
            .text("class", "Power")
            .text("pattern", "GND"),
    );
    assert!(!r.is_error, "{}", r.text);
    let r = reg.invoke(
        &mut engine,
        "netclass.assign",
        Params::new()
            .text("class", "Power")
            .text("pattern", "VCC"),
    );
    assert!(!r.is_error, "{}", r.text);

    let board = engine.board().unwrap().clone();
    let gnd = board.net("GND").unwrap();
    let vcc = board.net("VCC").unwrap();
    let sig = board.net("/DATA-RB7").unwrap();

    // Verify the corpus board has tracks, pads, and zones across GND/VCC so all copper kinds are covered.
    assert!(board.tracks.iter().any(|t| t.net == gnd || t.net == vcc));
    assert!(board
        .footprints
        .iter()
        .flat_map(|f| &f.pads)
        .any(|p| p.net == gnd || p.net == vcc));
    assert!(board.zones.iter().any(|z| z.net == gnd || z.net == vcc));

    let mut colours = NetColours::new();
    let class_red = Color::rgb(220, 40, 40);
    let gnd_green = Color::rgb(20, 200, 80);

    // Assign Power net class colour (applies to VCC and GND unless overridden).
    colours.set_class(
        "Power",
        NetColourAssignment::new(class_red, NetColourMode::RatsnestAndCopper, NetPattern::Solid),
    );
    // Assign GND net colour, which must override the Power class colour.
    colours.set_net(
        "GND",
        NetColourAssignment::new(gnd_green, NetColourMode::RatsnestAndCopper, NetPattern::Dashed),
    );

    // Ratsnest colours: GND gets green (override), VCC gets red (from Power class), sig gets None.
    assert_eq!(colours.ratsnest_color(&board, gnd), Some(gnd_green));
    assert_eq!(colours.ratsnest_color(&board, vcc), Some(class_red));
    assert_eq!(colours.ratsnest_color(&board, sig), None);

    // Copper colours (tracks, pad copper, zones) feed the renderer's NetTable.
    let net_table = colours.to_net_table(&board);
    assert_eq!(
        net_table.get(gnd.0).color,
        Some([
            gnd_green.r as f32 / 255.0,
            gnd_green.g as f32 / 255.0,
            gnd_green.b as f32 / 255.0
        ])
    );
    assert_eq!(
        net_table.get(vcc.0).color,
        Some([
            class_red.r as f32 / 255.0,
            class_red.g as f32 / 255.0,
            class_red.b as f32 / 255.0
        ])
    );
    // Unassigned net and no-net keep layer colour unchanged (None).
    assert_eq!(net_table.get(sig.0).color, None);
    assert_eq!(net_table.get(0).color, None);
}

// req: REQ_UI_100
#[test]
fn req_ui_100_net_colour_modes() {
    let (_dir, pcb) = copy_corpus_board("pic_programmer", "modes");
    let mut engine = Engine::new();
    engine.open(&pcb).unwrap();
    let reg = ticad_edit::commands::registry();

    let board = engine.board().unwrap().clone();
    let gnd = board.net("GND").unwrap();

    // 1. Ratsnest only: ratsnest coloured, copper/NetTable unchanged.
    let reply = reg.invoke(
        &mut engine,
        "net.colour",
        Params::new()
            .text("target", "GND")
            .text("colour", "#00CC66")
            .text("mode", "ratsnest"),
    );
    assert!(!reply.is_error, "net.colour ratsnest failed: {}", reply.text);
    {
        let nc = reg.net_colours().get();
        assert_eq!(nc.ratsnest_color(&board, gnd), Some(Color::rgb(0, 204, 102)));
        assert_eq!(nc.copper_color(&board, gnd), None);
        assert_eq!(nc.to_net_table(&board).get(gnd.0).color, None);
    }

    // 2. Ratsnest and copper ("all"): both ratsnest and NetTable receive the colour.
    let reply = reg.invoke(
        &mut engine,
        "net.colour",
        Params::new()
            .text("target", "GND")
            .text("colour", "#FF8800")
            .text("mode", "all"),
    );
    assert!(!reply.is_error, "net.colour all failed: {}", reply.text);
    {
        let nc = reg.net_colours().get();
        assert_eq!(nc.ratsnest_color(&board, gnd), Some(Color::rgb(255, 136, 0)));
        assert_eq!(nc.copper_color(&board, gnd), Some(Color::rgb(255, 136, 0)));
        assert!(nc.to_net_table(&board).get(gnd.0).color.is_some());
    }

    // 3. Off: neither ratsnest nor copper is coloured; layer colour unchanged.
    let reply = reg.invoke(
        &mut engine,
        "net.colour",
        Params::new()
            .text("target", "GND")
            .text("colour", "#FF8800")
            .text("mode", "off"),
    );
    assert!(!reply.is_error, "net.colour off failed: {}", reply.text);
    {
        let nc = reg.net_colours().get();
        assert_eq!(nc.ratsnest_color(&board, gnd), None);
        assert_eq!(nc.copper_color(&board, gnd), None);
        assert_eq!(nc.to_net_table(&board).get(gnd.0).color, None);
    }
}

// req: REQ_UI_101
#[test]
fn req_ui_101_net_colours_survive_close_and_reopen() {
    let (_dir, pcb) = copy_corpus_board("pic_programmer", "persist");

    // Session 1: open via Registry, assign net and net class colours with modes and patterns.
    {
        let mut engine = Engine::new();
        let reg: Registry = ticad_edit::commands::registry();
        let open_reply = reg.invoke(
            &mut engine,
            "board.open",
            Params::new().text("path", pcb.to_str().unwrap()),
        );
        assert!(!open_reply.is_error, "{}", open_reply.text);

        let r1 = reg.invoke(
            &mut engine,
            "net.colour",
            Params::new()
                .text("target", "GND")
                .text("colour", "#11AA55")
                .text("mode", "all")
                .text("pattern", "dashed"),
        );
        assert!(!r1.is_error, "{}", r1.text);

        let r2 = reg.invoke(
            &mut engine,
            "net.colour",
            Params::new()
                .text("target", "class:Default")
                .text("colour", "#3366FF")
                .text("mode", "ratsnest")
                .text("pattern", "dotted"),
        );
        assert!(!r2.is_error, "{}", r2.text);
    }

    // Check deterministic saved project file.
    let toml_path = pcb.parent().unwrap().join("ticad.toml");
    let saved_first = std::fs::read_to_string(&toml_path).unwrap();

    // Session 2: reopen with a fresh Engine and fresh Registry and verify reg2.net_colours()
    // and effective colours are restored automatically on open.
    let mut engine2 = Engine::new();
    let reg2: Registry = ticad_edit::commands::registry();
    let open_reply2 = reg2.invoke(
        &mut engine2,
        "board.open",
        Params::new().text("path", pcb.to_str().unwrap()),
    );
    assert!(!open_reply2.is_error, "{}", open_reply2.text);

    let board2 = engine2.board().unwrap().clone();
    let gnd = board2.net("GND").unwrap();
    let vcc = board2.net("VCC").unwrap();

    let restored = reg2.net_colours().get();
    let gnd_entry = restored.net("GND").expect("GND colour should persist");
    assert_eq!(gnd_entry.color, Color::rgb(0x11, 0xAA, 0x55));
    assert_eq!(gnd_entry.mode, NetColourMode::RatsnestAndCopper);
    assert_eq!(gnd_entry.pattern, NetPattern::Dashed);

    let cls_entry = restored
        .class("Default")
        .expect("Default class colour should persist");
    assert_eq!(cls_entry.color, Color::rgb(0x33, 0x66, 0xFF));
    assert_eq!(cls_entry.mode, NetColourMode::RatsnestOnly);
    assert_eq!(cls_entry.pattern, NetPattern::Dotted);

    // Effective colours on the reopened registry match what was saved.
    assert_eq!(
        restored.copper_color(&board2, gnd),
        Some(Color::rgb(0x11, 0xAA, 0x55))
    );
    assert_eq!(
        restored.ratsnest_style(&board2, gnd),
        Some((Color::rgb(0x11, 0xAA, 0x55), NetPattern::Dashed))
    );
    assert!(restored.to_net_table(&board2).get(gnd.0).color.is_some());
    assert_eq!(
        restored.ratsnest_style(&board2, vcc),
        Some((Color::rgb(0x33, 0x66, 0xFF), NetPattern::Dotted))
    );
    assert_eq!(restored.copper_color(&board2, vcc), None);

    // Re-saving in opposite insertion order must produce the exact same file bytes (deterministic).
    let mut reordered = NetColours::new();
    reordered.set_class("Default", cls_entry);
    reordered.set_net("GND", gnd_entry);
    reordered.save_to_project(&pcb).unwrap();
    let saved_second = std::fs::read_to_string(&toml_path).unwrap();
    assert_eq!(
        saved_first, saved_second,
        "saved project file must be deterministic"
    );

    // Reopen-and-edit cycle: setting another net must preserve existing assignments and stay deterministic.
    let r3 = reg2.invoke(
        &mut engine2,
        "net.colour",
        Params::new()
            .text("target", "VCC")
            .text("colour", "#FF0000"),
    );
    assert!(!r3.is_error, "{}", r3.text);

    let after_edit = reg2.net_colours().get();
    assert_eq!(after_edit.net("GND"), Some(gnd_entry));
    assert_eq!(after_edit.class("Default"), Some(cls_entry));
    let vcc_entry = after_edit.net("VCC").expect("VCC colour should be added");
    assert_eq!(vcc_entry.color, Color::rgb(0xFF, 0x00, 0x00));

    let saved_after_edit = std::fs::read_to_string(&toml_path).unwrap();
    let mut reordered_after_edit = NetColours::new();
    reordered_after_edit.set_net("VCC", vcc_entry);
    reordered_after_edit.set_class("Default", cls_entry);
    reordered_after_edit.set_net("GND", gnd_entry);
    reordered_after_edit.save_to_project(&pcb).unwrap();
    let saved_after_edit_reordered = std::fs::read_to_string(&toml_path).unwrap();
    assert_eq!(
        saved_after_edit, saved_after_edit_reordered,
        "saved project file after reopen-and-edit must be deterministic"
    );
}

#[test]
fn reopen_with_fresh_registry_and_edit_preserves_prior_assignments() {
    let (_dir_a, pcb_a) = copy_corpus_board("pic_programmer", "preserve_a");
    let (_dir_b, pcb_b) = copy_corpus_board("pic_programmer", "preserve_b");

    // Session 1: set GND and class:Default on board A.
    {
        let mut engine = Engine::new();
        engine.open(&pcb_a).unwrap();
        let reg = ticad_edit::commands::registry();

        let r1 = reg.invoke(
            &mut engine,
            "net.colour",
            Params::new()
                .text("target", "GND")
                .text("colour", "#11AA55")
                .text("mode", "all")
                .text("pattern", "dashed"),
        );
        assert!(!r1.is_error, "{}", r1.text);

        let r2 = reg.invoke(
            &mut engine,
            "net.colour",
            Params::new()
                .text("target", "class:Default")
                .text("colour", "#3366FF")
                .text("mode", "ratsnest")
                .text("pattern", "dotted"),
        );
        assert!(!r2.is_error, "{}", r2.text);
    }

    // Session 2: reopen board A directly with Engine::open and a fresh Registry, then set VCC.
    // Even without calling board.open, net.colour must load existing assignments first.
    let mut engine2 = Engine::new();
    engine2.open(&pcb_a).unwrap();
    let reg2 = ticad_edit::commands::registry();

    let r3 = reg2.invoke(
        &mut engine2,
        "net.colour",
        Params::new()
            .text("target", "VCC")
            .text("colour", "#FF0000"),
    );
    assert!(!r3.is_error, "{}", r3.text);

    let on_disk_a = NetColours::load_from_project(&pcb_a).unwrap();
    assert!(on_disk_a.net("GND").is_some(), "GND must not be erased");
    assert!(
        on_disk_a.class("Default").is_some(),
        "Default class must not be erased"
    );
    assert_eq!(
        on_disk_a.net("VCC").unwrap().color,
        Color::rgb(0xFF, 0x00, 0x00)
    );
    assert_eq!(reg2.net_colours().get().net("GND"), on_disk_a.net("GND"));

    // Switching to board B on the same Registry must not leak board A's assignments into board B.
    engine2.open(&pcb_b).unwrap();
    let r4 = reg2.invoke(
        &mut engine2,
        "net.colour",
        Params::new()
            .text("target", "GND")
            .text("colour", "#00FF00"),
    );
    assert!(!r4.is_error, "{}", r4.text);

    let on_disk_b = NetColours::load_from_project(&pcb_b).unwrap();
    assert_eq!(
        on_disk_b.net("GND").unwrap().color,
        Color::rgb(0x00, 0xFF, 0x00)
    );
    assert_eq!(on_disk_b.net("VCC"), None, "board A VCC must not leak to B");
    assert_eq!(
        on_disk_b.class("Default"),
        None,
        "board A Default class must not leak to B"
    );
}
