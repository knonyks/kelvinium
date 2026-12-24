// Port of KiCad 10.0.8 common/eda_shape.cpp (the schematic subset, with the ellipses of KiCad 11.0.0-rc1) and
// libs/kimath/src/trigo.cpp (CalcArcCenter, RotatePoint).

use std::cmp::Ordering;
use std::f64::consts::{FRAC_1_SQRT_2, PI};

use crate::geom::V2;
use crate::kiid::Kiid;
use crate::pcb::ellipse::Ellipse;
use crate::pcb::line_ending::LineEnding;

use super::common::{Fill, LineStyle, Stroke};
use super::format::ki_round;

pub type Endings = [Option<LineEnding>; 2];

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum ShapeKind {
    Rectangle = 1,
    Arc,
    Circle,
    Poly,
    Bezier,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ArcMidCache {
    pub start: V2,
    pub end: V2,
    pub center: V2,
    pub mid: V2,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Shape {
    pub kind: ShapeKind,
    pub start: V2,
    pub end: V2,
    pub arc_center: V2,
    pub arc_mid: Option<ArcMidCache>,
    pub bezier_c1: V2,
    pub bezier_c2: V2,
    pub points: Vec<V2>,
    pub corner_radius: i32,
    pub stroke: Stroke,
    pub fill: Fill,
    pub uuid: Kiid,
    pub private: bool,
    pub unit: i32,
    pub body_style: i32,
    pub ellipse: Option<Ellipse>,
    pub endings: Endings,
}

pub const ELLIPSE_MAX_ERROR: i32 = 200;

fn ellipse_points(ellipse: &Ellipse) -> Vec<V2> {
    let mut points = ellipse.polyline().points;
    if ellipse.arc.is_none() && let Some(&first) = points.first() {
        points.push(first);
    }
    points
}

impl Shape {
    pub fn new(kind: ShapeKind, uuid: Kiid) -> Shape {
        Shape {
            kind,
            start: V2::ZERO,
            end: V2::ZERO,
            arc_center: V2::ZERO,
            arc_mid: None,
            bezier_c1: V2::ZERO,
            bezier_c2: V2::ZERO,
            points: Vec::new(),
            corner_radius: 0,
            stroke: Stroke::new(0, LineStyle::Default),
            fill: Fill::default(),
            uuid,
            private: false,
            unit: 0,
            body_style: 0,
            ellipse: None,
            endings: [None; 2],
        }
    }

    pub fn ellipse(&self) -> Option<Ellipse> {
        self.ellipse.filter(|ellipse| self.kind == ShapeKind::Poly && self.points == ellipse_points(ellipse))
    }

    pub fn set_ellipse(&mut self, ellipse: Ellipse) {
        self.kind = ShapeKind::Poly;
        self.points = ellipse_points(&ellipse);
        self.ellipse = Some(ellipse);
    }

    pub fn position(&self) -> V2 {
        match self.kind {
            ShapeKind::Arc => self.arc_center,
            ShapeKind::Poly => self.points.first().copied().unwrap_or(V2::ZERO),
            _ => self.start,
        }
    }

    pub fn set_corner_radius(&mut self, radius: i32) {
        self.corner_radius = if self.kind == ShapeKind::Rectangle {
            let width = (self.end.x - self.start.x).abs();
            let height = (self.end.y - self.start.y).abs();
            radius.clamp(0, width.min(height) / 2)
        } else {
            radius
        };
    }

    pub fn radius(&self) -> i32 {
        let radius = match self.kind {
            ShapeKind::Arc => distance(self.arc_center, self.start),
            _ => distance(self.start, self.end),
        };
        ki_round(radius.min(i32::MAX as f64 / 2.0)).max(1)
    }

    pub fn arc_mid(&self) -> V2 {
        if let Some(cache) = self.arc_mid
            && cache.start == self.start
            && cache.end == self.end
            && cache.center == self.arc_center
        {
            return cache.mid;
        }
        rotate_point(self.start, self.arc_center, -self.arc_angle() / 2.0)
    }

    pub fn calc_arc_angles(&self) -> (f64, f64) {
        let start = angle_of(to_f(self.start - self.arc_center));
        let mut end = angle_of(to_f(self.end - self.arc_center));
        if end == start {
            end = start + 360.0;
        }
        while end < start {
            end += 360.0;
        }
        (start, end)
    }

    pub fn arc_angle(&self) -> f64 {
        let (start, end) = self.calc_arc_angles();
        end - start
    }

    pub fn set_arc_geometry(&mut self, start: V2, mid: V2, end: V2) {
        self.arc_mid = None;
        self.start = start;
        self.end = end;
        self.arc_center = calc_arc_center_3(start, mid, end);
        let new_mid = self.arc_mid();
        self.arc_mid = Some(ArcMidCache { start, end, center: self.arc_center, mid });
        let dist = to_f(new_mid - mid);
        let dist2 = to_f(new_mid - self.arc_center);
        if dist.0 * dist.0 + dist.1 * dist.1 > dist2.0 * dist2.0 + dist2.1 * dist2.1 {
            std::mem::swap(&mut self.start, &mut self.end);
        }
    }

    pub fn compare_geometry(&self, other: &Shape) -> Ordering {
        fn test(a: i64, b: i64) -> Option<Ordering> {
            (a != b).then(|| a.cmp(&b))
        }
        fn test_e(a: i32, b: i32) -> Option<Ordering> {
            ((a as i64 - b as i64).abs() > 2).then(|| a.cmp(&b))
        }
        fn test_pt(a: V2, b: V2) -> Option<Ordering> {
            test_e(a.x, b.x).or_else(|| test_e(a.y, b.y))
        }
        let result = test_pt(self.start, other.start)
            .or_else(|| test_pt(self.end, other.end))
            .or_else(|| test(self.kind as i64, other.kind as i64))
            .or_else(|| match self.kind {
                ShapeKind::Rectangle => test(self.corner_radius as i64, other.corner_radius as i64),
                ShapeKind::Arc => test_pt(self.arc_mid(), other.arc_mid()),
                ShapeKind::Bezier => test_pt(self.bezier_c1, other.bezier_c1).or_else(|| test_pt(self.bezier_c2, other.bezier_c2)),
                ShapeKind::Poly => test(self.points.len() as i64, other.points.len() as i64),
                ShapeKind::Circle => None,
            })
            .or_else(|| {
                let count = if self.kind == ShapeKind::Poly { self.points.len() } else { 0 };
                (0..count).find_map(|i| test_pt(self.points[i], other.points[i]))
            })
            .or_else(|| test_e(self.stroke.width, other.stroke.width))
            .or_else(|| test(self.stroke.style as i64, other.stroke.style as i64))
            .or_else(|| test(self.fill.kind as i64, other.fill.kind as i64));
        result.unwrap_or(Ordering::Equal)
    }
}

pub fn distance(a: V2, b: V2) -> f64 {
    let (dx, dy) = to_f(a - b);
    dx.hypot(dy)
}

pub fn to_f(v: V2) -> (f64, f64) {
    (v.x as f64, v.y as f64)
}

const DEGREES_TO_RADIANS: f64 = PI / 180.0;

pub fn normalize_degrees(mut degrees: f64) -> f64 {
    while degrees < -0.0 {
        degrees += 360.0;
    }
    while degrees >= 360.0 {
        degrees -= 360.0;
    }
    degrees
}

pub fn angle_of((x, y): (f64, f64)) -> f64 {
    if x == 0.0 && y == 0.0 {
        0.0
    } else if y == 0.0 {
        if x >= 0.0 { 0.0 } else { -180.0 }
    } else if x == 0.0 {
        if y >= 0.0 { 90.0 } else { -90.0 }
    } else if x == y {
        if x >= 0.0 { 45.0 } else { -180.0 + 45.0 }
    } else if x == -y {
        if x >= 0.0 { -45.0 } else { 180.0 - 45.0 }
    } else {
        y.atan2(x) / DEGREES_TO_RADIANS
    }
}

pub fn sin_degrees(degrees: f64) -> f64 {
    match normalize_degrees(degrees) {
        0.0 | 180.0 => 0.0,
        45.0 | 135.0 => FRAC_1_SQRT_2,
        225.0 | 315.0 => -FRAC_1_SQRT_2,
        90.0 => 1.0,
        270.0 => -1.0,
        _ => (degrees * DEGREES_TO_RADIANS).sin(),
    }
}

pub fn cos_degrees(degrees: f64) -> f64 {
    match normalize_degrees(degrees) {
        0.0 => 1.0,
        180.0 => -1.0,
        90.0 | 270.0 => 0.0,
        45.0 | 315.0 => FRAC_1_SQRT_2,
        135.0 | 225.0 => -FRAC_1_SQRT_2,
        _ => (degrees * DEGREES_TO_RADIANS).cos(),
    }
}

pub fn rotate_point(point: V2, center: V2, degrees: f64) -> V2 {
    let (x, y) = (point.x - center.x, point.y - center.y);
    let angle = normalize_degrees(degrees);
    let rotated = if angle == 0.0 {
        V2::new(x, y)
    } else if angle == 90.0 {
        V2::new(y, -x)
    } else if angle == 180.0 {
        V2::new(-x, -y)
    } else if angle == 270.0 {
        V2::new(-y, x)
    } else {
        let (sin, cos) = (sin_degrees(angle), cos_degrees(angle));
        V2::new(ki_round(y as f64 * sin + x as f64 * cos), ki_round(y as f64 * cos - x as f64 * sin))
    };
    rotated + center
}

fn rotate_f((x, y): (f64, f64), degrees: f64) -> (f64, f64) {
    let angle = normalize_degrees(degrees);
    if angle == 0.0 {
        (x, y)
    } else if angle == 90.0 {
        (y, -x)
    } else if angle == 180.0 {
        (-x, -y)
    } else if angle == 270.0 {
        (-y, x)
    } else {
        let (sin, cos) = (sin_degrees(angle), cos_degrees(angle));
        (y * sin + x * cos, y * cos - x * sin)
    }
}

fn resize_f((x, y): (f64, f64), length: f64) -> (f64, f64) {
    if x == 0.0 && y == 0.0 {
        return (0.0, 0.0);
    }
    let (new_x, new_y) = if x.abs() == y.abs() {
        (length.abs() * FRAC_1_SQRT_2, length.abs() * FRAC_1_SQRT_2)
    } else {
        let (x_sq, y_sq) = (x * x, y * y);
        let l_sq = x_sq + y_sq;
        let new_sq = length * length;
        ((new_sq * x_sq / l_sq).sqrt(), (new_sq * y_sq / l_sq).sqrt())
    };
    let sign = if length < 0.0 { -1.0 } else { 1.0 };
    (if x < 0.0 { -new_x } else { new_x } * sign, if y < 0.0 { -new_y } else { new_y } * sign)
}

pub fn to_i((x, y): (f64, f64)) -> V2 {
    V2::new(x.clamp(i32::MIN as f64, i32::MAX as f64) as i32, y.clamp(i32::MIN as f64, i32::MAX as f64) as i32)
}

pub fn calc_arc_center_angle(start: V2, end: V2, degrees: f64) -> (f64, f64) {
    let (mut start, mut end, mut angle) = (to_f(start), to_f(end), degrees);
    if angle < 0.0 {
        std::mem::swap(&mut start, &mut end);
        angle = -angle;
    }
    if angle > 180.0 {
        std::mem::swap(&mut start, &mut end);
        angle = 360.0 - angle;
    }
    let chord = (start.0 - end.0).hypot(start.1 - end.1);
    let r = (chord / 2.0) / sin_degrees(angle / 2.0);
    let d_squared = r * r - chord * chord / 4.0;
    let d = if d_squared > 0.0 { d_squared.sqrt() } else { 0.0 };
    let delta = (end.0 - start.0, end.1 - start.1);
    let vec2 = rotate_f(resize_f(delta, d), -90.0);
    let vc = resize_f(delta, chord / 2.0);
    (start.0 + vc.0 + vec2.0, start.1 + vc.1 + vec2.1)
}

pub fn calc_arc_center_3(start: V2, mid: V2, end: V2) -> V2 {
    let (x, y) = calc_arc_center_3f(to_f(start), to_f(mid), to_f(end));
    let clamp = |v: f64| ki_round(v.clamp(i32::MIN as f64 + 100.0, i32::MAX as f64 - 100.0));
    V2::new(clamp(x), clamp(y))
}

fn calc_arc_center_3f(a_start: (f64, f64), a_mid: (f64, f64), a_end: (f64, f64)) -> (f64, f64) {
    const COINCIDENT_RADIUS: f64 = 5.0;
    let min_x = a_start.0.min(a_mid.0).min(a_end.0);
    let max_x = a_start.0.max(a_mid.0).max(a_end.0);
    let min_y = a_start.1.min(a_mid.1).min(a_end.1);
    let max_y = a_start.1.max(a_mid.1).max(a_end.1);
    if max_x - min_x < COINCIDENT_RADIUS && max_y - min_y < COINCIDENT_RADIUS {
        return ((a_start.0 + a_mid.0 + a_end.0) / 3.0, (a_start.1 + a_mid.1 + a_end.1) / 3.0);
    }
    let y_delta_21 = a_mid.1 - a_start.1;
    let mut x_delta_21 = a_mid.0 - a_start.0;
    let y_delta_32 = a_end.1 - a_mid.1;
    let mut x_delta_32 = a_end.0 - a_mid.0;
    if (x_delta_21 == 0.0 && y_delta_32 == 0.0) || (y_delta_21 == 0.0 && x_delta_32 == 0.0) {
        return ((a_start.0 + a_end.0) / 2.0, (a_start.1 + a_end.1) / 2.0);
    }
    if x_delta_21 == 0.0 {
        x_delta_21 = f64::EPSILON;
    }
    if x_delta_32 == 0.0 {
        x_delta_32 = -f64::EPSILON;
    }
    let mut a_slope = y_delta_21 / x_delta_21;
    let mut b_slope = y_delta_32 / x_delta_32;
    let da_slope = a_slope * (0.5 / y_delta_21).hypot(0.5 / x_delta_21);
    let db_slope = b_slope * (0.5 / y_delta_32).hypot(0.5 / x_delta_32);
    if a_slope == b_slope {
        if a_start == a_end {
            return ((a_start.0 + a_mid.0) / 2.0, (a_start.1 + a_mid.1) / 2.0);
        }
        a_slope += f64::EPSILON;
        b_slope -= f64::EPSILON;
    }
    if a_slope == 0.0 {
        a_slope = 1e-10;
    }
    if b_slope == 0.0 {
        b_slope = 1e-10;
    }
    let sq = |v: f64| v * v;
    let ab_slope_start_end_y = a_slope * b_slope * (a_start.1 - a_end.1);
    let dab_slope_start_end_y = ab_slope_start_end_y
        * (sq(da_slope / a_slope) + sq(db_slope / b_slope) + sq(FRAC_1_SQRT_2 / (a_start.1 - a_end.1))).sqrt();
    let b_slope_start_mid_x = b_slope * (a_start.0 + a_mid.0);
    let db_slope_start_mid_x = b_slope_start_mid_x * (sq(db_slope / b_slope) + sq(FRAC_1_SQRT_2 / (a_start.0 + a_mid.0))).sqrt();
    let a_slope_mid_end_x = a_slope * (a_mid.0 + a_end.0);
    let da_slope_mid_end_x = a_slope_mid_end_x * (sq(da_slope / a_slope) + sq(FRAC_1_SQRT_2 / (a_mid.0 + a_end.0))).sqrt();
    let twice_ba_slope_diff = 2.0 * (b_slope - a_slope);
    let dtwice_ba_slope_diff = 2.0 * (db_slope * db_slope + da_slope * da_slope).sqrt();
    let center_numerator_x = ab_slope_start_end_y + b_slope_start_mid_x - a_slope_mid_end_x;
    let d_center_numerator_x =
        (sq(dab_slope_start_end_y) + sq(db_slope_start_mid_x) + sq(da_slope_mid_end_x)).sqrt();
    let center_x = (ab_slope_start_end_y + b_slope_start_mid_x - a_slope_mid_end_x) / twice_ba_slope_diff;
    let d_center_x = center_x
        * (sq(d_center_numerator_x / center_numerator_x) + sq(dtwice_ba_slope_diff / twice_ba_slope_diff)).sqrt();
    let center_numerator_y = (a_start.0 + a_mid.0) / 2.0 - center_x;
    let d_center_numerator_y = (1.0 / 8.0 + d_center_x * d_center_x).sqrt();
    let center_first_term = center_numerator_y / a_slope;
    let dcenter_first_term_y =
        center_first_term * (sq(d_center_numerator_y / center_numerator_y) + sq(da_slope / a_slope)).sqrt();
    let center_y = center_first_term + (a_start.1 + a_mid.1) / 2.0;
    let d_center_y = (dcenter_first_term_y * dcenter_first_term_y + 1.0 / 8.0).sqrt();
    let rounded100_x = ((center_x + 50.0) / 100.0).floor() * 100.0;
    let rounded100_y = ((center_y + 50.0) / 100.0).floor() * 100.0;
    let rounded10_x = ((center_x + 5.0) / 10.0).floor() * 10.0;
    let rounded10_y = ((center_y + 5.0) / 10.0).floor() * 10.0;
    if (rounded100_x - center_x).abs() < d_center_x && (rounded100_y - center_y).abs() < d_center_y {
        (rounded100_x, rounded100_y)
    } else if (rounded10_x - center_x).abs() < d_center_x && (rounded10_y - center_y).abs() < d_center_y {
        (rounded10_x, rounded10_y)
    } else {
        (center_x, center_y)
    }
}
