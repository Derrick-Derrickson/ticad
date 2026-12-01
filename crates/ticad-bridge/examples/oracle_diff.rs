//! Cross-check ticad's copper-clearance violations against KiCad, pair by pair.
//! cargo run --release -p ticad-bridge --example oracle_diff -- board.kicad_pcb [max]
use std::collections::BTreeMap;

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let max: usize = a.get(2).and_then(|s| s.parse().ok()).unwrap_or(400);
    let (b, _) = ticad_model::load(&a[1]).unwrap();
    let idx = ticad_geom::CopperIndex::build(&b);
    let ours = ticad_drc::copper_clearance(&b, &idx, &Default::default());
    let k = ticad_bridge::KicadBoard::open(std::path::Path::new(&a[1])).unwrap();
    let mut buckets: BTreeMap<String, (usize, String)> = BTreeMap::new();
    let mut agree = 0;
    for v in ours.iter().take(max) {
        let (Some(u1), Some(u2)) = (ticad_drc::item_uuid(&b, v.items[0]), ticad_drc::item_uuid(&b, v.items[1])) else { continue };
        let layer = v.layer.map(|l| l.name()).unwrap_or_default();
        let kc = k.clearance(&u1, &u2, &layer).unwrap();
        let kmin = kc["min"].as_i64().unwrap_or(-1);
        let kact = kc["actual"].as_i64().unwrap_or(-1);
        let kviol = kc["collides"].as_bool().unwrap_or(false) && (kact as f64) < kmin as f64 - 500.0;
        if kviol {
            agree += 1;
            continue;
        }
        let kind = format!(
            "{}-{} ours req {} | kicad rule '{}' min {}",
            name(v.items[0]),
            name(v.items[1]),
            v.required.unwrap_or(0),
            kc["rule"].as_str().unwrap_or(""),
            kmin
        );
        let e = buckets.entry(kind).or_insert((0, String::new()));
        e.0 += 1;
        if e.1.is_empty() {
            e.1 = format!(
                "ours act {} kicad act {} :: {}",
                v.actual.unwrap_or(0),
                kact,
                v.items.iter().map(|i| ticad_drc::describe(&b, *i)).collect::<Vec<_>>().join(" | ")
            );
        }
    }
    println!("{} ours, {} confirmed by KiCad; disagreements:", ours.len().min(max), agree);
    let mut v: Vec<_> = buckets.into_iter().collect();
    v.sort_by_key(|b| std::cmp::Reverse(b.1 .0));
    for (k, (n, ex)) in v.iter().take(15) {
        println!("{n:>5} {k}\n        e.g. {ex}");
    }
}

fn name(i: ticad_geom::ItemRef) -> &'static str {
    match i {
        ticad_geom::ItemRef::Track(_) => "track",
        ticad_geom::ItemRef::Via(_) => "via",
        ticad_geom::ItemRef::Pad { .. } => "pad",
        ticad_geom::ItemRef::ZoneFill { .. } => "zone",
        _ => "gfx",
    }
}
