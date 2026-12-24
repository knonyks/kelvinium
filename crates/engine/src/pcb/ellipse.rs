// Port of KiCad 11.0.0-rc1 libs/kimath/src/geometry/shape_ellipse.cpp (SHAPE_ELLIPSE::ConvertToPolyline, sweepRange, subdivideEllipseArc).

use crate::geom::V2;

use super::polyline::LineChain;
use super::trigo::{rotate_point_about, EdaAngle};
use super::units::ki_round;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Ellipse {
    pub center: V2,
    pub major: i32,
    pub minor: i32,
    pub rotation: f64,
    pub arc: Option<(f64, f64)>,
    pub max_error: i32,
}

impl Ellipse {
    fn sweep(&self) -> (f64, f64) {
        let two_pi = 2.0 * std::f64::consts::PI;
        let Some((start, end)) = self.arc else { return (0.0, two_pi) };
        let (start, mut end) = (start.to_radians(), end.to_radians());
        let sweep = end - start;
        if sweep >= two_pi || sweep <= -two_pi {
            end = start + two_pi;
        } else if end < start {
            end += two_pi;
        }
        (start, end)
    }

    pub fn polyline(&self) -> LineChain {
        let max_error = self.max_error.max(1) as f64;
        let (a, b) = (self.major as f64, self.minor as f64);
        let (cx, cy) = (self.center.x as f64, self.center.y as f64);
        let rotation = self.rotation.to_radians();
        let (sin, cos) = (rotation.sin(), rotation.cos());
        let eval = |theta: f64| {
            let (lx, ly) = (a * theta.cos(), b * theta.sin());
            V2::new(ki_round(cx + lx * cos - ly * sin), ki_round(cy + lx * sin + ly * cos))
        };
        let (t0, t1) = self.sweep();
        let (p0, p1) = (eval(t0), eval(t1));
        let mut out = LineChain::default();
        out.append(p0);
        subdivide(t0, p0, t1, p1, max_error * max_error, 20, &eval, &mut out);
        if self.arc.is_none() {
            if out.points.len() > 1 && out.points.first() == out.points.last() {
                out.points.pop();
                out.shapes.pop();
            }
            out.set_closed(true);
        }
        out
    }

    pub fn moved(self, offset: V2) -> Ellipse {
        Ellipse { center: self.center + offset, ..self }
    }

    pub fn flipped(self, centre: V2, left_right: bool) -> Ellipse {
        let (center, arc) = match left_right {
            true => (V2::new(2 * centre.x - self.center.x, self.center.y), self.arc.map(|(start, end)| (180.0 - end, 180.0 - start))),
            false => (V2::new(self.center.x, 2 * centre.y - self.center.y), self.arc.map(|(start, end)| (-end, -start))),
        };
        Ellipse { center, rotation: -self.rotation, arc, ..self }
    }

    pub fn rotated(self, centre: V2, angle: EdaAngle) -> Ellipse {
        Ellipse { center: rotate_point_about(self.center, centre, angle), rotation: self.rotation - angle.degrees(), ..self }
    }
}

fn subdivide(t0: f64, p0: V2, t1: f64, p1: V2, max_error_sq: f64, depth: i32, eval: &dyn Fn(f64) -> V2, out: &mut LineChain) {
    if depth <= 0 {
        out.append(p1);
        return;
    }
    let tm = 0.5 * (t0 + t1);
    let pm = eval(tm);
    let (mx, my) = (0.5 * (p0.x as f64 + p1.x as f64), 0.5 * (p0.y as f64 + p1.y as f64));
    let (ex, ey) = (pm.x as f64 - mx, pm.y as f64 - my);
    if ex * ex + ey * ey <= max_error_sq {
        out.append(p1);
        return;
    }
    subdivide(t0, p0, tm, pm, max_error_sq, depth - 1, eval, out);
    subdivide(tm, pm, t1, p1, max_error_sq, depth - 1, eval, out);
}
