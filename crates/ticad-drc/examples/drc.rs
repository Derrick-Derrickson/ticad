//! cargo run --release -p ticad-drc --example drc -- board.kicad_pcb
use std::collections::BTreeMap;
fn main() {
    let a: Vec<String> = std::env::args().collect();
    let (b, _) = ticad_model::load(&a[1]).unwrap();
    let t = std::time::Instant::now();
    let idx = ticad_geom::CopperIndex::build(&b);
    let ti = t.elapsed();
    let v = ticad_drc::run(&b, &idx, &Default::default());
    let tt = t.elapsed();
    let mut c: BTreeMap<&str, usize> = BTreeMap::new();
    for x in &v {
        *c.entry(x.kind).or_default() += 1;
    }
    println!("{:?}", c);
    eprintln!("index {:?}, total {:?}", ti, tt);
    if a.get(2).map(|s| s == "-v").unwrap_or(false) {
        for x in v.iter().filter(|x| x.kind != "unconnected_items") {
            println!("{} {:?} req={:?} act={:?} :: {}", x.kind, x.layer.map(|l| l.name()), x.required, x.actual, x.items.iter().map(|i| ticad_drc::describe(&b, *i)).collect::<Vec<_>>().join(" | "));
        }
    }
}
