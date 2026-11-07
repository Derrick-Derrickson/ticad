//! Auto-route every unrouted pad-to-pad connection: autoroute_all board.kicad_pcb [out]
use ticad_geom::ItemRef;
fn main() {
    let a: Vec<String> = std::env::args().collect();
    let mut e = ticad_engine::Engine::new();
    e.open(std::path::Path::new(&a[1])).unwrap();
    e.route_image.enabled = false;
    let t = std::time::Instant::now();
    let before = ticad_engine::unrouted_count(e.board().unwrap());
    let (mut ok, mut fail) = (0, 0);
    for _pass in 0..2 {
        let b = e.board().unwrap();
        let rn = ticad_conn::ratsnest(b);
        let jobs: Vec<(String, String)> = rn
            .iter()
            .filter_map(|r| match (r.a_item, r.b_item) {
                (ItemRef::Pad { fp: f1, pad: p1 }, ItemRef::Pad { fp: f2, pad: p2 }) => Some((
                    format!("{}.{}", b.footprints[f1 as usize].reference, b.footprints[f1 as usize].pads[p1 as usize].number),
                    format!("{}.{}", b.footprints[f2 as usize].reference, b.footprints[f2 as usize].pads[p2 as usize].number),
                )),
                _ => None,
            })
            .collect();
        for (from, to) in jobs {
            if e.route_begin(&from, None, None, None).is_err() {
                fail += 1;
                continue;
            }
            let t1 = std::time::Instant::now();
            let res = e.route_auto(&to);
            if std::env::var("TICAD_PROF").is_ok() {
                let msg = res.as_ref().map(|r| r.text.lines().next().unwrap_or("").to_string()).unwrap_or_else(|e| e.0.clone());
                eprintln!("JOB {from}->{to} {:?} {}", t1.elapsed(), &msg[..msg.len().min(90)]);
            }
            match res {
                Ok(r) if !r.is_error => {
                    e.route_commit().unwrap();
                    ok += 1;
                }
                _ => {
                    e.route_abort().unwrap();
                    fail += 1;
                }
            }
        }
    }
    let after = ticad_engine::unrouted_count(e.board().unwrap());
    println!("routed {ok} connections ({fail} failed attempts) in {:?}; unrouted {before} -> {after}", t.elapsed());
    println!("{}", e.fill_zones().unwrap());
    let d = e.drc(None, 5).unwrap();
    println!("{}", d.lines().take(4).collect::<Vec<_>>().join("\n"));
    if let Some(o) = a.get(2) {
        println!("{}", e.save(Some(std::path::Path::new(o))).unwrap());
    }
}
