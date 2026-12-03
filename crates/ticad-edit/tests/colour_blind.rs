use ticad_edit::appearance::Color;
use ticad_edit::canvas_theme::{CanvasTheme, ThemeKind};
use ticad_engine::command::Params;
use ticad_engine::Engine;
use ticad_model::LayerId;

#[derive(Clone, Copy, Debug)]
enum CvdKind {
    Normal,
    Protanopia,
    Deuteranopia,
    Tritanopia,
}

impl CvdKind {
    const ALL: &'static [CvdKind] = &[
        CvdKind::Normal,
        CvdKind::Protanopia,
        CvdKind::Deuteranopia,
        CvdKind::Tritanopia,
    ];

    fn name(self) -> &'static str {
        match self {
            CvdKind::Normal => "normal",
            CvdKind::Protanopia => "protanopia",
            CvdKind::Deuteranopia => "deuteranopia",
            CvdKind::Tritanopia => "tritanopia",
        }
    }

    /// Machado, Oliveira & Fernandes (2009) linear-sRGB simulation matrices at severity 1.0.
    fn matrix(self) -> [[f64; 3]; 3] {
        match self {
            CvdKind::Normal => [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
            CvdKind::Protanopia => [
                [0.152286, 1.052583, -0.204868],
                [0.114503, 0.786281, 0.099216],
                [-0.003882, -0.048116, 1.051998],
            ],
            CvdKind::Deuteranopia => [
                [0.367322, 0.860646, -0.227968],
                [0.280085, 0.672501, 0.047413],
                [-0.011820, 0.042940, 0.968881],
            ],
            CvdKind::Tritanopia => [
                [1.255528, -0.076749, -0.178779],
                [-0.078411, 0.930809, 0.147602],
                [0.004733, 0.691367, 0.303900],
            ],
        }
    }
}

fn srgb_to_linear(u: u8) -> f64 {
    let v = f64::from(u) / 255.0;
    if v <= 0.04045 {
        v / 12.92
    } else {
        ((v + 0.055) / 1.055).powf(2.4)
    }
}

fn mul_mat3(m: [[f64; 3]; 3], v: [f64; 3]) -> [f64; 3] {
    [
        m[0][0] * v[0] + m[0][1] * v[1] + m[0][2] * v[2],
        m[1][0] * v[0] + m[1][1] * v[1] + m[1][2] * v[2],
        m[2][0] * v[0] + m[2][1] * v[1] + m[2][2] * v[2],
    ]
}

fn simulate_cvd_linear(color: Color, kind: CvdKind) -> [f64; 3] {
    let lin = [
        srgb_to_linear(color.r),
        srgb_to_linear(color.g),
        srgb_to_linear(color.b),
    ];
    let sim = mul_mat3(kind.matrix(), lin);
    [
        sim[0].clamp(0.0, 1.0),
        sim[1].clamp(0.0, 1.0),
        sim[2].clamp(0.0, 1.0),
    ]
}

fn linear_srgb_to_lab(rgb: [f64; 3]) -> [f64; 3] {
    // IEC 61966-2-1 sRGB (D65) to CIE XYZ.
    const SRGB_TO_XYZ: [[f64; 3]; 3] = [
        [0.4124564, 0.3575761, 0.1804375],
        [0.2126729, 0.7151522, 0.0721750],
        [0.0193339, 0.1191920, 0.9503041],
    ];
    let xyz = mul_mat3(SRGB_TO_XYZ, rgb);

    // D65 reference white (2-degree observer).
    const XN: f64 = 0.95047;
    const YN: f64 = 1.00000;
    const ZN: f64 = 1.08883;

    fn lab_f(t: f64) -> f64 {
        const EPSILON: f64 = 216.0 / 24389.0;
        const KAPPA: f64 = 24389.0 / 27.0;
        if t > EPSILON {
            t.cbrt()
        } else {
            (KAPPA * t + 16.0) / 116.0
        }
    }

    let fx = lab_f(xyz[0] / XN);
    let fy = lab_f(xyz[1] / YN);
    let fz = lab_f(xyz[2] / ZN);
    [116.0 * fy - 16.0, 500.0 * (fx - fy), 200.0 * (fy - fz)]
}

/// CIEDE2000 colour difference (Sharma, Wu, Dalal 2005) with kL = kC = kH = 1.
fn ciede2000(lab1: [f64; 3], lab2: [f64; 3]) -> f64 {
    let (l1, a1, b1) = (lab1[0], lab1[1], lab1[2]);
    let (l2, a2, b2) = (lab2[0], lab2[1], lab2[2]);

    let c1 = a1.hypot(b1);
    let c2 = a2.hypot(b2);
    let c_bar = 0.5 * (c1 + c2);
    let c_bar7 = c_bar.powi(7);
    let pow25_7 = 25.0_f64.powi(7);
    let g = 0.5 * (1.0 - (c_bar7 / (c_bar7 + pow25_7)).sqrt());

    let a1p = (1.0 + g) * a1;
    let a2p = (1.0 + g) * a2;
    let c1p = a1p.hypot(b1);
    let c2p = a2p.hypot(b2);

    let atan2_deg = |y: f64, x: f64| -> f64 {
        if x == 0.0 && y == 0.0 {
            0.0
        } else {
            y.atan2(x).to_degrees().rem_euclid(360.0)
        }
    };
    let h1p = atan2_deg(b1, a1p);
    let h2p = atan2_deg(b2, a2p);

    let dlp = l2 - l1;
    let dcp = c2p - c1p;

    let dhp = if c1p * c2p == 0.0 {
        0.0
    } else {
        let diff = h2p - h1p;
        if diff.abs() <= 180.0 {
            diff
        } else if diff > 180.0 {
            diff - 360.0
        } else {
            diff + 360.0
        }
    };
    let d_hp = 2.0 * (c1p * c2p).sqrt() * (0.5 * dhp).to_radians().sin();

    let lp_bar = 0.5 * (l1 + l2);
    let cp_bar = 0.5 * (c1p + c2p);

    let hp_bar = if c1p * c2p == 0.0 {
        h1p + h2p
    } else if (h1p - h2p).abs() <= 180.0 {
        0.5 * (h1p + h2p)
    } else if h1p + h2p < 360.0 {
        0.5 * (h1p + h2p + 360.0)
    } else {
        0.5 * (h1p + h2p - 360.0)
    };

    let t = 1.0
        - 0.17 * (hp_bar - 30.0).to_radians().cos()
        + 0.24 * (2.0 * hp_bar).to_radians().cos()
        + 0.32 * (3.0 * hp_bar + 6.0).to_radians().cos()
        - 0.20 * (4.0 * hp_bar - 63.0).to_radians().cos();

    let d_theta = 30.0 * (-((hp_bar - 275.0) / 25.0).powi(2)).exp();
    let cp_bar7 = cp_bar.powi(7);
    let r_c = 2.0 * (cp_bar7 / (cp_bar7 + pow25_7)).sqrt();
    let l_diff50 = lp_bar - 50.0;
    let s_l = 1.0 + (0.015 * l_diff50 * l_diff50) / (20.0 + l_diff50 * l_diff50).sqrt();
    let s_c = 1.0 + 0.045 * cp_bar;
    let s_h = 1.0 + 0.015 * cp_bar * t;
    let r_t = -(2.0 * d_theta).to_radians().sin() * r_c;

    ((dlp / s_l).powi(2)
        + (dcp / s_c).powi(2)
        + (d_hp / s_h).powi(2)
        + r_t * (dcp / s_c) * (d_hp / s_h))
        .sqrt()
}

fn wcag_contrast(a: Color, b: Color) -> f32 {
    let la = a.relative_luminance();
    let lb = b.relative_luminance();
    let (hi, lo) = if la >= lb { (la, lb) } else { (lb, la) };
    (hi + 0.05) / (lo + 0.05)
}

#[test]
fn ciede2000_matches_sharma_2005_reference_pairs() {
    // Sharma, Wu, Dalal (2005) Table 1 reference pairs (verified to 4 decimal places).
    let cases: &[([f64; 3], [f64; 3], f64)] = &[
        ([50.0, 2.6772, -79.7751], [50.0, 0.0, -82.7485], 2.0425),
        ([50.0, 3.1571, -77.2803], [50.0, 0.0, -82.7485], 2.8615),
        ([50.0, 2.8361, -74.0200], [50.0, 0.0, -82.7485], 3.4412),
        ([50.0, -1.3802, -84.2814], [50.0, 0.0, -82.7485], 1.0000),
        ([50.0, 0.0, 0.0], [50.0, 0.0, 0.0], 0.0000),
        ([2.0776, 0.0795, -1.1350], [0.9033, -0.0636, -0.5514], 0.9082),
        ([63.0109, -31.0961, -5.8663], [62.8187, -29.7946, -4.0864], 1.2630),
    ];
    for &(lab1, lab2, expected) in cases {
        let got = ciede2000(lab1, lab2);
        assert!(
            (got - expected).abs() < 1e-4,
            "CIEDE2000({lab1:?}, {lab2:?}) = {got:.6}, expected {expected:.4}"
        );
    }
}

// req: REQ_UI_265
#[test]
fn req_ui_265_layer_colours_distinguishable_under_cvd() {
    let presets = [
        ("colour-blind-dark", ThemeKind::Dark),
        ("colour-blind-light", ThemeKind::Light),
    ];

    for (name, expected_kind) in presets {
        let theme = CanvasTheme::builtin(name).unwrap_or_else(|| panic!("missing preset {name}"));
        assert_eq!(theme.name, name);
        assert_eq!(theme.kind, expected_kind);

        let layers: Vec<(LayerId, Color)> = theme.layers().collect();
        assert_eq!(
            layers.len(),
            23,
            "{name} should define all 23 layers from the UI design guide"
        );

        // UIG-043: every layer colour has at least 3:1 contrast against the canvas background.
        for &(layer, color) in &layers {
            let ratio = wcag_contrast(color, theme.background);
            assert!(
                ratio >= 3.0,
                "{name} layer {} ({}) contrast {ratio:.2}:1 against background {} is < 3:1",
                layer.name(),
                color.to_hex(),
                theme.background.to_hex()
            );
        }

        // UIG-043: under normal vision and each full-severity CVD simulation,
        // every copper pair has ΔE00 >= 10 and every layer pair has ΔE00 >= 7.
        for &cvd in CvdKind::ALL {
            let labs: Vec<(LayerId, [f64; 3])> = layers
                .iter()
                .map(|&(layer, color)| (layer, linear_srgb_to_lab(simulate_cvd_linear(color, cvd))))
                .collect();

            for i in 0..labs.len() {
                for j in (i + 1)..labs.len() {
                    let (li, lab_i) = labs[i];
                    let (lj, lab_j) = labs[j];
                    let de00 = ciede2000(lab_i, lab_j);
                    let min_de = if li.is_copper() && lj.is_copper() {
                        10.0
                    } else {
                        7.0
                    };
                    assert!(
                        de00 >= min_de,
                        "{name} under {}: {} vs {} ΔE00 = {de00:.2} < {min_de}",
                        cvd.name(),
                        li.name(),
                        lj.name()
                    );
                }
            }
        }
    }

    // Both colour-blind presets are selectable via view.theme without modifying any board.
    let mut engine = Engine::new();
    let registry = ticad_edit::commands::registry();
    for name in ["colour-blind-dark", "colour-blind-light"] {
        let reply = registry.invoke(&mut engine, "view.theme", Params::new().text("name", name));
        assert!(!reply.is_error, "view.theme {name} failed: {}", reply.text);
        assert_eq!(registry.appearance().theme_name(), name);
    }
}
