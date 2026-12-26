//! Tests of the general board comparison (`ticad_model::compare`, ARCH_IO_009).

use std::path::Path;
use std::sync::Arc;

use ticad_model::compare::{compare, BoardDiff, Change, DiffEntry, Section};
use ticad_model::*;

fn corpus(rel: &str) -> Board {
    let p = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus/boards").join(rel);
    load(p).unwrap().0
}

fn pic() -> Board {
    corpus("pic_programmer/pic_programmer.kicad_pcb")
}

fn footprint<'a>(b: &'a mut Board, reference: &str) -> &'a mut Footprint {
    let id = b.footprints.iter_ids().find(|(_, f)| f.reference == reference).unwrap().0;
    b.footprints.get_mut(id).unwrap()
}

/// Move a footprint as an edit does: pads and graphics are stored in board coordinates.
fn translate(f: &mut Footprint, d: Point) {
    f.pos = f.pos + d;
    for p in &mut f.pads {
        p.pos = p.pos + d;
    }
    for g in &mut f.graphics {
        match &mut g.geom {
            GraphicGeom::Simple(Shape::Segment { a, b } | Shape::Rect { a, b }) => {
                *a = *a + d;
                *b = *b + d;
            }
            GraphicGeom::Simple(Shape::Arc { start, mid, end }) => {
                *start = *start + d;
                *mid = *mid + d;
                *end = *end + d;
            }
            GraphicGeom::Simple(Shape::Circle { center, .. }) => *center = *center + d,
            GraphicGeom::Poly(ring) => ring.iter_mut().for_each(|p| *p = *p + d),
            GraphicGeom::Text { item, .. } => item.at = item.at + d,
        }
    }
}

type Row = (Section, Change, &'static str, String, Vec<String>);

fn rows(d: &BoardDiff) -> Vec<Row> {
    d.entries.iter().map(|e| (e.section, e.change, e.kind, e.name.clone(), e.props.iter().map(|p| p.name.clone()).collect())).collect()
}

fn row(section: Section, change: Change, kind: &'static str, name: &str, props: &[&str]) -> Row {
    (section, change, kind, name.to_owned(), props.iter().map(|p| (*p).to_owned()).collect())
}

fn entry<'a>(d: &'a BoardDiff, section: Section, kind: &str, name: &str) -> &'a DiffEntry {
    d.entries.iter().find(|e| e.section == section && e.kind == kind && e.name == name).unwrap()
}

// req: REQ_RUL_203
#[test]
fn req_rul_203_compare_reports_added_removed_changed_objects_nets_components_rules() {
    let a = pic();
    let mut b = a.clone();

    translate(footprint(&mut b, "R1"), Point::new(1_000_000, 0));
    footprint(&mut b, "R2").value = "4K7".to_owned();

    let ids: Vec<_> = b.tracks.iter_ids().map(|(id, _)| id).take(2).collect();
    let widened = b.tracks.get(ids[0]).unwrap().clone();
    b.tracks.get_mut(ids[0]).unwrap().width += 100_000;
    let removed = b.tracks.remove(ids[1]).unwrap();

    let new_net = b.intern_net("NEWNET");
    let added = Track {
        geom: TrackGeom::Segment { a: Point::new(10_000_000, 10_000_000), b: Point::new(12_000_000, 10_000_000) },
        net: new_net,
        uuid: "00000000-0000-0000-0000-00000000a001".to_owned(),
        ..widened.clone()
    };
    b.tracks.push(added.clone());

    let old_net = footprint(&mut b, "C1").pads[0].net;
    let old_net_name = b.net_name(old_net).to_owned();
    let pin = footprint(&mut b, "C1").pads[0].number.clone();
    footprint(&mut b, "C1").pads[0].net = new_net;

    let rules = Arc::make_mut(&mut b.rules);
    rules.min_clearance += 50_000;
    let mut power = rules.netclasses().first().cloned().unwrap_or_else(|| NetClass {
        name: String::new(),
        clearance: None,
        track_width: None,
        via_diameter: None,
        via_drill: None,
        diff_pair_gap: None,
        microvia_diameter: None,
        microvia_drill: None,
        diff_pair_width: None,
        diff_pair_via_gap: None,
        priority: None,
        patterns: Vec::new(),
    });
    power.name = "Power".to_owned();
    rules.netclasses_mut().push(power);
    b.custom_rules.push_str("\n(rule \"wide power\" (constraint track_width (min 0.5mm)))\n");

    let d = compare(&a, &b);
    let pad_net = format!("Pad {pin}: Net");
    let pin_prop = format!("Pin {pin}");
    let track_net = a.net_name(widened.net);
    let removed_net = a.net_name(removed.net);
    let mut want = vec![
        row(Section::Object, Change::Changed, "footprint", "C1", &[&pad_net]),
        row(Section::Object, Change::Changed, "footprint", "R1", &["Position"]),
        row(Section::Object, Change::Changed, "footprint", "R2", &["Value"]),
        row(Section::Object, Change::Added, "track", "NEWNET", &[]),
        row(Section::Object, Change::Removed, "track", removed_net, &[]),
        row(Section::Object, Change::Changed, "track", track_net, &["Width"]),
        row(Section::Net, Change::Added, "net", "NEWNET", &[]),
        row(Section::Net, Change::Changed, "net", &old_net_name, &["Pins"]),
        row(Section::Component, Change::Changed, "component", "C1", &[&pin_prop]),
        row(Section::Component, Change::Changed, "component", "R2", &["Value"]),
        row(Section::Rule, Change::Changed, "board rules", "Board setup", &["min_clearance"]),
        row(Section::Rule, Change::Added, "custom rule", "wide power", &[]),
        row(Section::Rule, Change::Added, "netclass", "Power", &[]),
    ];
    // The order of the entries is part of the contract: by section, kind, then name.
    let mut got = rows(&d);
    assert_eq!(got.iter().map(|r| (r.0, r.2, r.3.clone())).collect::<Vec<_>>(), {
        let mut keys: Vec<_> = got.iter().map(|r| (r.0, r.2, r.3.clone())).collect();
        keys.sort();
        keys
    });
    got.sort();
    want.sort();
    assert_eq!(got, want);
    assert!(d.refill_needed);
    assert_eq!(d, compare(&a, &b), "the result depends only on the two boards");

    let moved = entry(&d, Section::Object, "footprint", "R1");
    let pos = a.footprint("R1").unwrap().pos;
    assert_eq!(moved.location, pos + Point::new(1_000_000, 0));
    assert_eq!(moved.props[0].a.as_deref(), Some(format!("{},{}", fmt_mm(pos.x), fmt_mm(pos.y)).as_str()));
    assert_eq!(moved.uuid_a, moved.uuid_b);
    let value = &entry(&d, Section::Component, "component", "R2").props[0];
    assert_eq!((value.a.as_deref(), value.b.as_deref()), (Some(a.footprint("R2").unwrap().value.as_str()), Some("4K7")));
    let new = d.entries.iter().find(|e| e.kind == "track" && e.change == Change::Added).unwrap();
    assert_eq!(new.location, Point::new(11_000_000, 10_000_000));
    assert_eq!((new.uuid_a.as_deref(), new.uuid_b.as_deref()), (None, Some(added.uuid.as_str())));

    // Comparing in the other direction swaps the additions and removals.
    let back = compare(&b, &a);
    let count = |d: &BoardDiff, c: Change| d.entries.iter().filter(|e| e.change == c).count();
    assert_eq!(count(&back, Change::Added), count(&d, Change::Removed));
    assert_eq!(count(&back, Change::Removed), count(&d, Change::Added));
    assert_eq!(count(&back, Change::Changed), count(&d, Change::Changed));
}

#[test]
fn compare_identical_boards_is_empty() {
    for rel in ["pic_programmer/pic_programmer.kicad_pcb", "video/video.kicad_pcb"] {
        let a = corpus(rel);
        // Read twice, so that nothing is shared and equality is by value.
        let d = compare(&a, &corpus(rel));
        assert!(d.is_empty(), "{rel}: {:?}", &d.entries[..d.entries.len().min(5)]);
        assert!(!d.refill_needed, "{rel}");
        assert!(compare(&a, &a.clone()).is_empty(), "{rel}");
    }
}

#[test]
fn compare_ignores_delete_and_identical_redraw() {
    let a = corpus("video/video.kicad_pcb");
    let mut b = a.clone();
    let mut n = 0;
    let mut fresh = || {
        n += 1;
        format!("00000000-0000-0000-0000-{n:012}")
    };

    // The test redraws the tracks from the other end.
    let ids: Vec<_> = b.tracks.iter_ids().map(|(id, _)| id).take(20).collect();
    for id in ids {
        let mut t = b.tracks.remove(id).unwrap();
        match &mut t.geom {
            TrackGeom::Segment { a, b } => std::mem::swap(a, b),
            TrackGeom::Arc { start, end, .. } => std::mem::swap(start, end),
        }
        t.uuid = fresh();
        b.tracks.push(t);
    }
    let ids: Vec<_> = b.vias.iter_ids().map(|(id, _)| id).take(5).collect();
    for id in ids {
        let mut v = b.vias.remove(id).unwrap();
        v.uuid = fresh();
        b.vias.push(v);
    }
    let ids: Vec<_> = b.graphics.iter_ids().map(|(id, _)| id).take(5).collect();
    for id in ids {
        let mut g = b.graphics.remove(id).unwrap();
        g.uuid = fresh();
        b.graphics.push(g);
    }
    let ids: Vec<_> = b.zones.iter_ids().map(|(id, _)| id).take(2).collect();
    assert!(!ids.is_empty());
    for id in ids {
        let mut z = b.zones.remove(id).unwrap();
        // The same outline, started at another corner.
        z.outline.iter_mut().for_each(|r| r.rotate_left(1));
        z.uuid = fresh();
        b.zones.push(z);
    }
    let ids: Vec<_> = b.footprints.iter_ids().map(|(id, _)| id).take(5).collect();
    for id in ids {
        let mut f = b.footprints.remove(id).unwrap();
        f.uuid = fresh();
        f.pads.iter_mut().for_each(|p| p.uuid = fresh());
        f.graphics.iter_mut().for_each(|g| g.uuid = fresh());
        b.footprints.push(f);
    }

    let d = compare(&a, &b);
    assert!(d.is_empty(), "{:?}", &d.entries[..d.entries.len().min(5)]);

    // A redraw that is not identical is a change of the matched object.
    let id = b.tracks.iter_ids().last().unwrap().0;
    b.tracks.get_mut(id).unwrap().width += 1;
    let d = compare(&a, &b);
    assert_eq!(rows(&d).iter().map(|r| (r.1, r.2, r.4.clone())).collect::<Vec<_>>(), [(Change::Changed, "track", vec!["Width".to_owned()])]);
}

#[test]
fn compare_excludes_zone_fills() {
    let a = corpus("video/video.kicad_pcb");
    let mut b = a.clone();
    let mut changed = 0;
    for z in b.zones.iter_mut() {
        if !z.fills.is_empty() {
            z.fills = Default::default();
            changed += 1;
        }
    }
    assert!(changed > 0);
    let d = compare(&a, &b);
    assert!(d.is_empty(), "{:?}", d.entries);
    assert!(d.refill_needed);
}

#[test]
fn compare_has_no_false_differences_from_numbering_or_angles() {
    let a = pic();
    let mut b = a.clone();
    // The copy numbers the same nets in another order.
    let mut names: Vec<String> = a.nets.iter().skip(1).cloned().collect();
    names.reverse();
    let mut renumbered = Board::new();
    for n in &names {
        renumbered.intern_net(n);
    }
    let id = |net: NetId| renumbered.net(a.net_name(net)).unwrap();
    for t in b.tracks.iter_mut() {
        t.net = id(t.net);
    }
    for v in b.vias.iter_mut() {
        v.net = id(v.net);
    }
    for z in b.zones.iter_mut() {
        z.net = id(z.net);
    }
    for g in b.graphics.iter_mut() {
        g.net = id(g.net);
    }
    for f in b.footprints.iter_mut() {
        f.pads.iter_mut().for_each(|p| p.net = id(p.net));
        f.graphics.iter_mut().for_each(|g| g.net = id(g.net));
        // A full turn is the same angle.
        f.angle += 360.0;
        f.pads.iter_mut().for_each(|p| p.angle -= 360.0);
    }
    b.nets = renumbered.nets.clone();
    b.net_index = renumbered.net_index.clone();
    let d = compare(&a, &b);
    assert!(d.is_empty(), "{:?}", &d.entries[..d.entries.len().min(5)]);
}

#[test]
fn compare_ignores_rounding_in_custom_pad_shapes() {
    let a = pic();
    let mut b = a.clone();
    let ring = vec![Point::new(0, 0), Point::new(1_000_000, 0), Point::new(1_000_000, 500_000)];
    let custom = |ring: Vec<Point>| PadShape::Custom {
        anchor_circle: false,
        prims: vec![Graphic { geom: GraphicGeom::Poly(ring), layer: LayerId::F_CU, width: 0, filled: true, net: NetId::NONE, uuid: String::new() }],
    };
    let mut a = a;
    footprint(&mut a, "R1").pads[0].shape = custom(ring.clone());
    let noisy: Vec<Point> = ring.iter().map(|p| *p + Point::new(1, -1)).collect();
    footprint(&mut b, "R1").pads[0].shape = custom(noisy);
    let d = compare(&a, &b);
    assert!(d.is_empty(), "{:?}", d.entries);

    let moved: Vec<Point> = ring.iter().map(|p| *p + Point::new(10_000, 0)).collect();
    footprint(&mut b, "R1").pads[0].shape = custom(moved);
    let pin = a.footprint("R1").unwrap().pads[0].number.clone();
    let shape = format!("Pad {pin}: Shape");
    assert_eq!(rows(&compare(&a, &b)), [row(Section::Object, Change::Changed, "footprint", "R1", &[&shape])]);
}

#[test]
fn compare_reports_pad_changes_of_a_flipped_footprint() {
    let a = pic();
    let mut b = a.clone();
    let f = footprint(&mut b, "R1");
    f.layer = LayerId::B_CU;
    f.pads[0].clearance = Some(300_000);
    let pin = f.pads[0].number.clone();
    let d = compare(&a, &b);
    let names: Vec<&str> = entry(&d, Section::Object, "footprint", "R1").props.iter().map(|p| p.name.as_str()).collect();
    let clearance = format!("Pad {pin}: Clearance");
    assert!(names.contains(&clearance.as_str()), "{names:?}");
}

#[test]
fn compare_names_each_side_with_its_own_nets_when_uuids_repeat() {
    let mut a = pic();
    let track = a.tracks.iter().next().unwrap().clone();
    let other = a.intern_net("OTHER");
    // Two tracks of `a` share a UUID, and `b` has neither.
    let mut twin = track.clone();
    twin.net = other;
    a.tracks.push(twin);
    let mut b = a.clone();
    let ids: Vec<_> = b.tracks.iter_ids().filter(|(_, t)| t.uuid == track.uuid).map(|(id, _)| id).collect();
    for id in ids {
        b.tracks.remove(id);
    }
    let d = compare(&a, &b);
    let mut got: Vec<&str> = d.entries.iter().filter(|e| e.kind == "track").map(|e| e.name.as_str()).collect();
    got.sort_unstable();
    let mut want = vec![a.net_name(track.net), "OTHER"];
    want.sort_unstable();
    assert_eq!(got, want);
}

#[test]
fn compare_ignores_the_angle_of_a_library_attribute_and_flags_rule_changes_for_refill() {
    let a = pic();
    let mut b = a.clone();
    let attribute = footprint(&mut b, "R1").fields.iter_mut().find(|f| f.name.starts_with("ki_")).unwrap();
    attribute.style.angle = 37.0;
    let d = compare(&a, &b);
    assert!(d.is_empty(), "{:?}", d.entries);
    assert!(!d.refill_needed);

    Arc::make_mut(&mut b.rules).min_clearance += 50_000;
    assert!(compare(&a, &b).refill_needed);
}

#[test]
fn compare_needs_no_refill_after_a_value_or_lock_change() {
    let a = pic();

    let mut b = a.clone();
    footprint(&mut b, "R2").value = "4K7".to_owned();
    let d = compare(&a, &b);
    assert_eq!(
        rows(&d),
        vec![
            row(Section::Object, Change::Changed, "footprint", "R2", &["Value"]),
            row(Section::Component, Change::Changed, "component", "R2", &["Value"]),
        ]
    );
    assert!(!d.refill_needed);

    let mut b = a.clone();
    let id = b.tracks.iter_ids().next().unwrap().0;
    b.tracks.get_mut(id).unwrap().locked ^= true;
    footprint(&mut b, "R2").locked ^= true;
    let d = compare(&a, &b);
    assert_eq!(d.entries.len(), 2, "{:?}", d.entries);
    assert!(d.entries.iter().all(|e| e.props.len() == 1 && e.props[0].name == "Locked"), "{:?}", d.entries);
    assert!(!d.refill_needed);

    let mut b = a.clone();
    translate(footprint(&mut b, "R2"), Point::new(1_000_000, 0));
    assert!(compare(&a, &b).refill_needed);
}

#[test]
fn compare_needs_a_refill_after_a_copper_text_change() {
    let a = pic();
    for (layer, refill) in [(LayerId::F_CU, true), (LayerId::F_SILKS, false)] {
        let mut b = a.clone();
        b.texts.push(ticad_model::annot::TextItem { uuid: "added-text".to_owned(), text: "REV B".to_owned(), layer, ..Default::default() });
        let d = compare(&a, &b);
        assert_eq!(rows(&d), vec![row(Section::Object, Change::Added, "text", "REV B", &[])]);
        assert_eq!(d.refill_needed, refill, "added on {layer:?}");
        assert_eq!(compare(&b, &a).refill_needed, refill, "removed from {layer:?}");

        let mut c = b.clone();
        let id = c.texts.iter_ids().find(|(_, t)| t.uuid == "added-text").unwrap().0;
        c.texts.get_mut(id).unwrap().at = Point::new(1_000_000, 0);
        assert_eq!(compare(&b, &c).refill_needed, refill, "moved on {layer:?}");
    }
}

#[test]
fn compare_reports_routing_bundle_changes() {
    let a = pic();
    let mut b = a.clone();
    b.bundles.push(ticad_model::bundle::Bundle {
        name: "DATA".to_owned(),
        points: vec![Point::new(10_000_000, 10_000_000), Point::new(20_000_000, 10_000_000)],
        width: 1_000_000,
        layers: Vec::new(),
        nets: vec![b.nets[1].clone()],
    });
    let d = compare(&a, &b);
    assert_eq!(rows(&d), vec![row(Section::Object, Change::Added, "bundle", "DATA", &[])]);
    assert!(!d.refill_needed);

    let mut c = b.clone();
    c.bundles[0].width = 2_000_000;
    assert_eq!(rows(&compare(&b, &c)), vec![row(Section::Object, Change::Changed, "bundle", "DATA", &["Width"])]);
    assert_eq!(rows(&compare(&b, &a)), vec![row(Section::Object, Change::Removed, "bundle", "DATA", &[])]);
}
