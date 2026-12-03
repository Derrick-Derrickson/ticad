//! Corner-style waypoint planning for the route session (T2.472, REQ_RTE_012, REQ_RTE_013).

use crate::settings::{CornerStyle, Posture};
use ticad_model::Point;

/// Plan corner waypoints from `head` to `to` according to `corner_style` and `posture`.
///
/// Returns the intermediate corner point (if any) followed by `to`. Returns an empty
/// vector when `head == to`.
pub fn plan_waypoints(head: Point, to: Point, corner_style: CornerStyle, posture: Posture) -> Vec<Point> {
    let dx = to.x - head.x;
    let dy = to.y - head.y;
    if dx == 0 && dy == 0 {
        return Vec::new();
    }
    match corner_style {
        CornerStyle::AnyAngle => vec![to],
        CornerStyle::Ortho90 | CornerStyle::Arc90 => {
            if dx == 0 || dy == 0 {
                vec![to]
            } else {
                let corner = match posture {
                    Posture::StraightFirst => Point::new(head.x, to.y),
                    Posture::Auto | Posture::DiagonalFirst => Point::new(to.x, head.y),
                };
                vec![corner, to]
            }
        }
        CornerStyle::Deg45 | CornerStyle::Arc45 => {
            let ax = dx.abs();
            let ay = dy.abs();
            if ax == 0 || ay == 0 || ax == ay {
                vec![to]
            } else {
                let diag = ax.min(ay);
                let sx = dx.signum();
                let sy = dy.signum();
                let corner = match posture {
                    Posture::Auto | Posture::DiagonalFirst => Point::new(head.x + sx * diag, head.y + sy * diag),
                    Posture::StraightFirst => {
                        let straight = ax.max(ay) - diag;
                        if ax > ay {
                            Point::new(head.x + sx * straight, head.y)
                        } else {
                            Point::new(head.x, head.y + sy * straight)
                        }
                    }
                };
                vec![corner, to]
            }
        }
    }
}

/// Returns `true` if the segment `a -> b` is horizontal or vertical (0° or 90°).
pub fn is_orthogonal(a: Point, b: Point) -> bool {
    let dx = b.x - a.x;
    let dy = b.y - a.y;
    dx == 0 || dy == 0
}

/// Returns `true` if the segment `a -> b` is a multiple of 45° (0°, 45°, or 90°).
pub fn is_octilinear(a: Point, b: Point) -> bool {
    let dx = (b.x - a.x).abs();
    let dy = (b.y - a.y).abs();
    dx == 0 || dy == 0 || dx == dy
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_when_head_equals_target() {
        let p = Point::new(100, 200);
        for style in [CornerStyle::Deg45, CornerStyle::Ortho90, CornerStyle::AnyAngle] {
            assert!(plan_waypoints(p, p, style, Posture::Auto).is_empty());
        }
    }

    #[test]
    fn ortho90_honors_postures() {
        let head = Point::new(0, 0);
        let to = Point::new(5_000_000, 2_000_000);
        assert_eq!(plan_waypoints(head, to, CornerStyle::Ortho90, Posture::Auto), vec![Point::new(5_000_000, 0), to]);
        assert_eq!(plan_waypoints(head, to, CornerStyle::Ortho90, Posture::StraightFirst), vec![Point::new(0, 2_000_000), to]);
    }

    #[test]
    fn any_angle_returns_direct_target() {
        let head = Point::new(0, 0);
        let to = Point::new(5_000_000, 2_000_000);
        assert_eq!(plan_waypoints(head, to, CornerStyle::AnyAngle, Posture::Auto), vec![to]);
    }
}
