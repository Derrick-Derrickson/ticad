fn main() {
    let (b, _) = ticad_model::load(std::env::args().nth(1).unwrap()).unwrap();
    for n in ticad_agent::bench::pick_nets(&b, std::env::args().nth(2).unwrap().parse().unwrap()) {
        println!("{n}");
    }
}
