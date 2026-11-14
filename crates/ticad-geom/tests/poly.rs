use ticad_geom::poly::{self, Join, Polys, Rule};
use ticad_geom::P;

const MM: f64 = 1_000_000.0;

fn sq(x0: f64, y0: f64, x1: f64, y1: f64) -> Vec<P> {
    [(x0, y0), (x1, y0), (x1, y1), (x0, y1)].iter().map(|&(x, y)| P::new(x * MM, y * MM)).collect()
}

/// Same square wound the other way (a hole).
fn hole(x0: f64, y0: f64, x1: f64, y1: f64) -> Vec<P> {
    let mut v = sq(x0, y0, x1, y1);
    v.reverse();
    v
}

fn dump(p: &Polys) -> Vec<Vec<(i64, i64)>> {
    p.rings().iter().map(|r| r.iter().map(|q| ((q.x / MM * 1000.0).round() as i64, (q.y / MM * 1000.0).round() as i64)).collect()).collect()
}

#[test]
fn poly_boolean_cases() {
    let a = || Polys::ring(&sq(0.0, 0.0, 10.0, 10.0));
    let b = || Polys::ring(&sq(5.0, 5.0, 15.0, 15.0));
    let u = poly::union(a(), b(), Rule::NonZero);
    let d = poly::difference(a(), b(), Rule::NonZero);
    let i = poly::intersection(a(), b(), Rule::NonZero);
    // Integer outputs.
    for p in [&u, &d, &i] {
        for r in p.rings() {
            for q in r {
                assert_eq!(q.x, q.x.round());
                assert_eq!(q.y, q.y.round());
            }
        }
    }
    // Deterministic.
    assert_eq!(dump(&u), dump(&poly::union(a(), b(), Rule::NonZero)));
    assert_eq!(dump(&u), exp(UNION));
    assert_eq!(dump(&d), exp(DIFF));
    assert_eq!(dump(&i), exp(INTER));
    // Areas: 100 + 100 - 25, 100 - 25, 25 mm^2.
    let area = |p: &Polys| p.rings().iter().map(|r| poly::ring_area(r)).sum::<f64>() / (MM * MM);
    assert_eq!(area(&u), 175.0);
    assert_eq!(area(&d), 75.0);
    assert_eq!(area(&i), 25.0);
    // contains
    assert!(poly::contains(&i, P::new(7.0 * MM, 7.0 * MM)));
    assert!(!poly::contains(&i, P::new(2.0 * MM, 2.0 * MM)));
    assert!(poly::contains(&d, P::new(2.0 * MM, 2.0 * MM)));
    assert!(!poly::contains(&d, P::new(7.0 * MM, 7.0 * MM)));
}

#[test]
fn poly_offset_with_holes() {
    let mut p = Polys::ring(&sq(0.0, 0.0, 10.0, 10.0));
    p.push_ring(&hole(3.0, 3.0, 7.0, 7.0));
    let grown = poly::offset(p.clone(), 1.0 * MM, Join::Square);
    assert_eq!(dump(&grown), exp(GROWN));

    let shrunk = poly::offset(p.clone(), -1.0 * MM, Join::Square);
    assert_eq!(dump(&shrunk), exp(SHRUNK));
    // The hole is outside the set, its growth shrinks it away from the point 3.5 mm from the edge.
    assert!(!poly::contains(&p, P::new(5.0 * MM, 5.0 * MM)));
    assert!(poly::contains(&p, P::new(1.0 * MM, 1.0 * MM)));
    // Fracture bridges the hole into one outline.
    let f = poly::fracture(&p);
    assert_eq!(f.len(), 1);
    assert_eq!(f[0].len(), 4 + 1 + 5 + 1);
}

const UNION: &[&[(i64, i64)]] = &[&[(10000, 5000), (15000, 5000), (15000, 15000), (5000, 15000), (5000, 10000), (0, 10000), (0, 0), (10000, 0)]];
const DIFF: &[&[(i64, i64)]] = &[&[(10000, 5000), (5000, 5000), (5000, 10000), (0, 10000), (0, 0), (10000, 0)]];
const INTER: &[&[(i64, i64)]] = &[&[(10000, 10000), (5000, 10000), (5000, 5000), (10000, 5000)]];
const GROWN: &[&[(i64, i64)]] = &[
    &[(11000, -414), (11000, 10414), (10414, 11000), (-414, 11000), (-1000, 10414), (-1000, -414), (-414, -1000), (10414, -1000)],
    &[(4000, 4000), (4000, 6000), (6000, 6000), (6000, 4000)],
];
const SHRUNK: &[&[(i64, i64)]] = &[
    &[(9000, 1000), (9000, 9000), (1000, 9000), (1000, 1000)],
    &[(2000, 2586), (2000, 7414), (2586, 8000), (7414, 8000), (8000, 7414), (8000, 2586), (7414, 2000), (2586, 2000)],
];

fn exp(v: &[&[(i64, i64)]]) -> Vec<Vec<(i64, i64)>> {
    v.iter().map(|r| r.to_vec()).collect()
}
