fn main() {
    let a: Vec<String> = std::env::args().collect();
    let (b, _) = ticad_model::load(&a[1]).unwrap();
    let rn = ticad_conn::ratsnest(&b);
    let mut c: std::collections::BTreeMap<String, usize> = Default::default();
    for e in &rn {
        *c.entry(b.net_name(e.net).to_string()).or_default() += 1;
    }
    for (k, v) in c {
        println!("{k} {v}");
    }
}
