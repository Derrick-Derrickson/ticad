//! T1.114: pad and footprint mask and paste values, and the per-side switches, survive a save and
//! reload. The margins are KiCad nodes; the switches are footprint extension properties.
use std::path::{Path, PathBuf};
use ticad_core::*;
use ticad_model::pad::{pad_sides_key, sides_value, MaskPaste, SideSetting, FOOTPRINT_SIDES_KEY};
use ticad_model::*;

const PAD_UUID: &str = "21111111-1111-1111-1111-111111111112";
const PAD2_UUID: &str = "21111111-1111-1111-1111-111111111113";

/// Removes its directory when dropped, so a failing test leaves nothing in the temp directory.
struct Scratch(PathBuf);

impl Scratch {
    fn new(tag: &str) -> Scratch {
        let d = std::env::temp_dir().join(format!("ticad_mask_paste_save_{}_{tag}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        Scratch(d)
    }

    fn file(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// An encoded extension value as a quoted KiCad string.
fn quoted(encoded: &str) -> String {
    format!("\"{}\"", encoded.replace('"', "\\\""))
}

/// Footprint X sets its margins as KiCad nodes and its switches as the footprint extension
/// property; pad 1 has a switch of its own, written as its extension property.
fn board_text() -> String {
    let fp_sides = sides_value(&MaskPaste {
        mask_on: SideSetting { front: None, back: Some(false) },
        paste_on: SideSetting { front: Some(false), back: None },
        ..Default::default()
    })
    .unwrap()
    .encode();
    let pad_sides = sides_value(&MaskPaste { paste_on: SideSetting { front: None, back: Some(false) }, ..Default::default() })
        .unwrap()
        .encode();
    format!(
        r#"(kicad_pcb (version 20240108) (generator "test") (generator_version "8.0")
  (general (thickness 1.6))
  (paper "A4")
  (layers (0 "F.Cu" signal) (2 "B.Cu" signal) (1 "F.Mask" user) (13 "F.Paste" user) (44 "Edge.Cuts" user))
  (setup (pad_to_paste_clearance -0.05) (pad_to_paste_clearance_ratio -0.1))
  (net 0 "") (net 1 "A")
  (footprint "L:R" (layer "F.Cu") (uuid "11111111-1111-1111-1111-111111111111") (at 10 10)
    (fp_text reference "R1" (at 0 0) (layer "F.SilkS"))
    (solder_mask_margin 0.05)
    (solder_paste_margin -0.02)
    (solder_paste_margin_ratio -0.125)
    (property "ticad:{FOOTPRINT_SIDES_KEY}" {fp_sides})
    (property "ticad:{pad_key}" {pad_sides})
    (pad "1" smd rect (at 0 0 0) (size 1 1) (layers "F.Cu" "F.Mask" "F.Paste") (net 1 "A") (uuid "{PAD_UUID}"))
    (pad "2" smd rect (at 2 0 0) (size 1 1) (layers "F.Cu" "F.Mask" "F.Paste") (uuid "{PAD2_UUID}")))
)
"#,
        fp_sides = quoted(&fp_sides),
        pad_sides = quoted(&pad_sides),
        pad_key = pad_sides_key(PAD_UUID),
    )
}

#[test]
fn mask_and_paste_values_round_trip_through_save() {
    let dir = Scratch::new("round_trip");
    let src = dir.file("in.kicad_pcb");
    std::fs::write(&src, board_text()).unwrap();

    let mut s = Session::open(&src).unwrap();
    {
        let fp = &s.board.footprints[0];
        assert_eq!(fp.overrides.mask_margin, Some(50_000));
        assert_eq!(fp.overrides.paste_margin, Some(-20_000));
        assert_eq!(fp.mask_paste.paste_ratio, Some(-0.125));
        assert_eq!(fp.mask_paste.paste_on.front, Some(false), "footprint switch is read");
        assert_eq!(fp.pads[0].mask_paste.paste_on.back, Some(false), "pad switch is read");
    }
    assert_eq!(s.board.rules.pad_to_paste, -50_000);
    assert_eq!(s.board.rules.pad_to_paste_ratio, -0.1);

    // Change every kind of value: pad paste margin and ratio, footprint mask margin and ratio,
    // pad 2's mask switch and the footprint's mask switch.
    {
        let fp = &mut s.board.footprints[0];
        fp.overrides.mask_margin = Some(70_000);
        fp.mask_paste.paste_ratio = Some(0.2);
        fp.mask_paste.mask_on.back = Some(true);
        fp.pads[0].mask_paste.paste_margin = Some(15_000);
        fp.pads[0].mask_paste.paste_ratio = Some(0.3);
        fp.pads[1].mask_paste.mask_on = SideSetting { front: Some(false), back: None };
    }
    let out = dir.file("changed.kicad_pcb");
    s.save(Some(&out)).unwrap();

    let r = Session::open(&out).unwrap();
    check_reloaded(&r.board, &out);
}

fn check_reloaded(b: &Board, path: &Path) {
    let fp = &b.footprints[0];
    assert_eq!(fp.overrides.mask_margin, Some(70_000), "{}", path.display());
    assert_eq!(fp.mask_paste.paste_ratio, Some(0.2));
    assert_eq!(fp.overrides.paste_margin, Some(-20_000), "unchanged footprint margin is kept");
    assert_eq!(fp.mask_paste.mask_on, SideSetting { front: None, back: Some(true) });
    assert_eq!(fp.mask_paste.paste_on, SideSetting { front: Some(false), back: None });
    let p1 = &fp.pads[0];
    assert_eq!(p1.mask_paste.paste_margin, Some(15_000));
    assert_eq!(p1.mask_paste.paste_ratio, Some(0.3));
    assert_eq!(p1.mask_paste.paste_on, SideSetting { front: None, back: Some(false) });
    assert_eq!(fp.pads[1].mask_paste.mask_on, SideSetting { front: Some(false), back: None });
    assert_eq!(fp.pads[1].mask_paste.paste_margin, None, "an unset value stays unset");
}

#[test]
fn cleared_mask_and_paste_values_are_removed_from_the_file() {
    let dir = Scratch::new("cleared");
    let src = dir.file("in.kicad_pcb");
    std::fs::write(&src, board_text()).unwrap();
    let mut s = Session::open(&src).unwrap();
    {
        let fp = &mut s.board.footprints[0];
        fp.overrides.mask_margin = None;
        fp.overrides.paste_margin = None;
        fp.mask_paste = MaskPaste::default();
        fp.pads[0].mask_paste = MaskPaste::default();
    }
    let out = dir.file("cleared.kicad_pcb");
    s.save(Some(&out)).unwrap();

    let text = std::fs::read_to_string(&out).unwrap();
    assert!(!text.contains("solder_mask_margin"), "{text}");
    assert!(!text.contains("solder_paste_margin"), "{text}");
    assert!(!text.contains(&format!("ticad:{}", pad_sides_key(PAD_UUID))), "{text}");
    assert!(!text.contains(&format!("ticad:{FOOTPRINT_SIDES_KEY}\"")), "{text}");
    let r = Session::open(&out).unwrap();
    assert_eq!(r.board.footprints[0].overrides.mask_margin, None);
    assert_eq!(r.board.footprints[0].pads[0].mask_paste, MaskPaste::default());
}
