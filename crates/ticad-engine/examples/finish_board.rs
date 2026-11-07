//! Run `finish` on a board and save the result.
//! Usage: finish_board IN.kicad_pcb OUT.kicad_pcb [SECS] [norip]
fn main() {
    let a: Vec<String> = std::env::args().collect();
    let secs: f64 = a.get(3).and_then(|s| s.parse().ok()).unwrap_or(120.0);
    let rip = !a.iter().any(|s| s == "norip");
    let mut e = ticad_engine::Engine::new();
    e.open(std::path::Path::new(&a[1])).unwrap();
    println!("before: {}", e.drc(None, 0).unwrap().lines().next().unwrap());
    println!("{}", e.finish(secs, rip).unwrap());
    println!("{}", e.fill_zones().unwrap().lines().next().unwrap_or(""));
    println!("after: {}", e.drc(None, 10).unwrap());
    e.save(Some(std::path::Path::new(&a[2]))).unwrap();
}
