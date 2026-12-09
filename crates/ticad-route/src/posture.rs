//! Two-segment corner posture inference from the cursor trail (T2.471, REQ_RTE_010, REQ_RTE_011).

use crate::settings::Posture;
use ticad_model::Point;

/// Minimum displacement from the trail origin (0.25 mm) before cursor motion
/// is considered intentional rather than origin jitter.
const MIN_STEP_NM: f64 = 250_000.0;

/// Maximum displacement from the trail origin (2.5 mm) included in the initial
/// direction window once at least one point past `MIN_STEP_NM` has been seen.
const INITIAL_WINDOW_NM: f64 = 2_500_000.0;

/// Lower hysteresis threshold: `tan(17.5°)` (`22.5° - 5°`).
const STRAIGHT_RATIO: f64 = 0.3153;

/// Upper hysteresis threshold: `tan(27.5°)` (`22.5° + 5°`).
const DIAGONAL_RATIO: f64 = 0.5206;

/// Infer the intended two-segment corner posture from `trail` (cursor positions
/// since the last fixed point), choosing the posture whose first segment follows
/// the user's initial direction, with hysteresis.
///
/// Pure function of `trail`; defaults to [`Posture::DiagonalFirst`] when the trail
/// is empty, static, or within the hysteresis band around 22.5°.
pub fn infer_posture(trail: &[Point]) -> Posture {
    infer_posture_with_prev(trail, Posture::DiagonalFirst)
}

/// Pure posture inference with an explicit starting posture for hysteresis.
pub fn infer_posture_with_prev(trail: &[Point], prev: Posture) -> Posture {
    let mut posture = match prev {
        Posture::StraightFirst => Posture::StraightFirst,
        Posture::Auto | Posture::DiagonalFirst => Posture::DiagonalFirst,
    };
    let Some(&origin) = trail.first() else {
        return posture;
    };
    if trail.len() < 2 {
        return posture;
    }

    let mut seen_initial = false;
    for &pt in &trail[1..] {
        let dx = (pt.x - origin.x) as f64;
        let dy = (pt.y - origin.y) as f64;
        let dist = dx.hypot(dy);
        if dist < MIN_STEP_NM {
            continue;
        }
        if seen_initial && dist > INITIAL_WINDOW_NM {
            break;
        }
        seen_initial = true;

        let ax = dx.abs();
        let ay = dy.abs();
        let max_c = ax.max(ay);
        if max_c <= 0.0 {
            continue;
        }
        let ratio = ax.min(ay) / max_c;

        posture = match posture {
            Posture::DiagonalFirst => {
                if ratio < STRAIGHT_RATIO {
                    Posture::StraightFirst
                } else {
                    Posture::DiagonalFirst
                }
            }
            Posture::StraightFirst => {
                if ratio > DIAGONAL_RATIO {
                    Posture::DiagonalFirst
                } else {
                    Posture::StraightFirst
                }
            }
            Posture::Auto => Posture::DiagonalFirst,
        };
    }

    posture
}

#[cfg(test)]
mod tests {
    use super::*;

    const MM: i64 = 1_000_000;

    #[test]
    fn empty_and_single_point_default_to_diagonal_first() {
        assert_eq!(infer_posture(&[]), Posture::DiagonalFirst);
        assert_eq!(infer_posture(&[Point::new(0, 0)]), Posture::DiagonalFirst);
    }

    #[test]
    fn infers_straight_first_from_vertical_initial_motion() {
        let trail = [Point::new(0, 0), Point::new(0, 2 * MM), Point::new(3 * MM, 5 * MM)];
        assert_eq!(infer_posture(&trail), Posture::StraightFirst);
    }

    #[test]
    fn hysteresis_preserves_previous_posture_inside_band() {
        // Angle ~22.5° (ratio 0.414) is inside [0.3153, 0.5206].
        let trail = [Point::new(0, 0), Point::new(1_000_000, 414_000)];
        assert_eq!(infer_posture_with_prev(&trail, Posture::DiagonalFirst), Posture::DiagonalFirst);
        assert_eq!(infer_posture_with_prev(&trail, Posture::StraightFirst), Posture::StraightFirst);
    }
}
