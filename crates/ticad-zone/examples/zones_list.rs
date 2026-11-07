fn main() {
    let (b, _) = ticad_model::load(std::env::args().nth(1).unwrap()).unwrap();
    for (i, z) in b.zones.iter().enumerate() {
        println!("{i} net={} layers={:?} pri={} keepout={} filled={} fills={} outline_rings={} conn={:?}", b.net_name(z.net), z.layers.iter().map(|l| l.name()).collect::<Vec<_>>(), z.priority, z.keepout.is_some(), z.filled, z.fills.len(), z.outline.len(), z.pad_connection);
    }
}
