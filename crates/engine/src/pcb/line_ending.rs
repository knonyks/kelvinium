// Port of KiCad 11.0.0-rc1 common/line_ending.cpp, the line ending parts of common/eda_shape.cpp (GetEndingTangents, GetLineEndingEndpoints, Shorten*ForEndings, ShortenedBezier*, makeShortenedBodyShapes, MakeLineEndingEffectiveShapes, TransformWithLineEndingsToPolygon), BEZIER::SubCurve of libs/kimath/include/bezier_curves.h and parseLineEnding of pcbnew/pcb_io/kicad_sexpr/pcb_io_kicad_sexpr_parser.cpp.

use crate::font::bezier;
use crate::geom::convert_basic_shapes_to_polygon::{transform_arc_to_polygon, transform_oval_to_polygon};
use crate::geom::corner_strategy::CornerStrategy;
use crate::geom::shape::{ErrorLoc, Shape as GeomShape};
use crate::geom::shape_arc::ShapeArc;
use crate::geom::shape_line_chain::ShapeLineChain;
use crate::geom::shape_poly_set::ShapePolySet;
use crate::geom::shape_segment::ShapeSegment;
use crate::geom::shape_simple::ShapeSimple;
use crate::geom::vector2d::V2D;
use crate::geom::V2;

use super::lexer::{Result, Tok};
use super::out::{iu, Out};
use super::parser::Parser;
use super::shape::{EdaShape, LineStyle, ShapeType, Stroke};
use super::shape_geom::geom_angle;
use super::trigo::{rotate_point, rotate_point_about, EdaAngle, ANGLE_0, ANGLE_180, ANGLE_90};
use super::units::ki_round;
use super::zone_fill::items::shape_to_polygon;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum EndingStyle {
    Arrow,
    Circle,
    Square,
    ArrowOpen,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LineEnding {
    pub style: EndingStyle,
    pub length: i32,
    pub width: i32,
    pub stroke: Stroke,
}

impl LineEnding {
    fn size(&self, line_width: i32) -> (i32, i32) {
        let auto = ki_round(line_width as f64 * 5.0);
        let pick = |own: i32, other: i32| if own > 0 { own } else if other > 0 { other } else { auto };
        (pick(self.length, self.width), pick(self.width, self.length))
    }

    pub fn shorten_depth(&self, line_width: i32) -> i32 {
        let (length, _) = self.size(line_width);
        let raw = match self.style {
            EndingStyle::Arrow => length,
            EndingStyle::ArrowOpen => 0,
            _ => length / 2,
        };
        if self.stroke.width > 0 { (raw - self.stroke.width / 2).max(0) } else { raw }
    }

    pub fn polygon(&self, point: V2, tangent: EdaAngle, line_width: i32) -> Vec<V2> {
        let (x, y) = self.size(line_width);
        let (hx, hy) = (x / 2, y / 2);
        let local: Vec<V2> = match self.style {
            EndingStyle::Arrow => vec![V2::new(0, 0), V2::new(-x, hy), V2::new(-x, -hy), V2::new(0, 0)],
            EndingStyle::ArrowOpen => vec![V2::new(-x, -hy), V2::new(0, 0), V2::new(-x, hy)],
            EndingStyle::Circle => (0..=32)
                .map(|i| {
                    let angle = 2.0 * std::f64::consts::PI * i as f64 / 32.0;
                    V2::new(ki_round(hx as f64 * angle.cos()), ki_round(hy as f64 * angle.sin()))
                })
                .collect(),
            EndingStyle::Square => vec![V2::new(hx, hy), V2::new(hx, -hy), V2::new(-hx, -hy), V2::new(-hx, hy), V2::new(hx, hy)],
        };
        local.into_iter().map(|p| rotate_point(p, -tangent) + point).collect()
    }

    pub fn token(&self) -> &'static str {
        match self.style {
            EndingStyle::Arrow => "arrow",
            EndingStyle::Circle => "circle",
            EndingStyle::Square => "square",
            EndingStyle::ArrowOpen => "arrow_open",
        }
    }

    pub fn format(&self, out: &mut Out, key: &str) {
        out.print(&self.text(key, iu));
    }

    pub fn text(&self, key: &str, unit: impl Fn(i32) -> String) -> String {
        let mut text = format!("({key} {}", self.token());
        if self.length > 0 {
            text += &format!(" (length {})", unit(self.length));
        }
        if self.width > 0 {
            text += &format!(" (width {})", unit(self.width));
        }
        if self.stroke.width > 0 {
            text += &format!(" (stroke (width {}) (type {}))", unit(self.stroke.width), self.stroke.style.token());
        }
        text + ")"
    }

    fn effective_shapes(&self, point: V2, tangent: EdaAngle, line_width: i32, shapes: &mut Vec<GeomShape>) {
        let polygon = self.polygon(point, tangent, line_width);
        if self.style == EndingStyle::ArrowOpen {
            let width = if self.stroke.width > 0 { self.stroke.width } else { line_width }.max(0);
            shapes.push(GeomShape::Segment(ShapeSegment::new(polygon[0], polygon[1], width)));
            shapes.push(GeomShape::Segment(ShapeSegment::new(polygon[1], polygon[2], width)));
            return;
        }
        let outline = closed_chain(&polygon);
        if outline.point_count() >= 3 {
            shapes.push(GeomShape::Simple(Box::new(ShapeSimple::from_line_chain(&outline))));
        }
        if self.stroke.width > 0 {
            for ii in 0..outline.segment_count() {
                shapes.push(GeomShape::Segment(ShapeSegment::from_seg(outline.csegment(ii), self.stroke.width)));
            }
        }
    }

    fn to_polygon(&self, buffer: &mut ShapePolySet, point: V2, tangent: EdaAngle, clearance: i32, error: i32, error_loc: ErrorLoc, line_width: i32) {
        let polygon = self.polygon(point, tangent, line_width);
        let mut stroked = |a: V2, b: V2, stroke: i32| {
            let width = stroke.max(0) + 2 * clearance;
            if width > 0 {
                transform_oval_to_polygon(buffer, a, b, width, error, error_loc, 0);
            }
        };
        if self.style == EndingStyle::ArrowOpen {
            let stroke = if self.stroke.width > 0 { self.stroke.width } else { line_width };
            stroked(polygon[0], polygon[1], stroke);
            stroked(polygon[1], polygon[2], stroke);
            return;
        }
        let outline = closed_chain(&polygon);
        let segments: Vec<_> = (0..outline.segment_count()).map(|ii| outline.csegment(ii)).collect();
        if self.stroke.width > 0 {
            for seg in &segments {
                stroked(seg.a, seg.b, self.stroke.width);
            }
        }
        if outline.point_count() >= 3 {
            let mut fill = ShapePolySet::new();
            fill.new_outline();
            for &pt in outline.cpoints() {
                fill.append(pt, -1, -1);
            }
            if clearance > 0 {
                let inflate = clearance + if error_loc == ErrorLoc::Outside { error } else { 0 };
                fill.inflate(inflate, CornerStrategy::RoundAllCorners, error, false);
            }
            buffer.append_set(&fill);
        }
    }
}

fn closed_chain(polygon: &[V2]) -> ShapeLineChain {
    let mut points = polygon.to_vec();
    if points.len() > 1 && points.last() == points.first() {
        points.pop();
    }
    ShapeLineChain::from_points(&points, true)
}

fn depth(ending: &Option<LineEnding>, line_width: i32) -> i32 {
    ending.as_ref().map_or(0, |ending| ending.shorten_depth(line_width))
}

#[derive(Debug, Clone, Copy)]
struct Curve([V2D; 4]);

impl Curve {
    fn point_at(&self, t: f64) -> V2D {
        let [a, b, c, d] = self.0;
        let u = 1.0 - t;
        a * (u * u * u) + b * (3.0 * t * u * u) + c * (3.0 * t * t * u) + d * (t * t * t)
    }

    fn split(&self, t: f64) -> (Curve, Curve) {
        let [a, b, c, d] = self.0;
        let lerp = |p: V2D, q: V2D| p + (q - p) * t;
        let (ab, bc, cd) = (lerp(a, b), lerp(b, c), lerp(c, d));
        let (left, right) = (lerp(ab, bc), lerp(bc, cd));
        let shared = lerp(left, right);
        (Curve([a, ab, left, shared]), Curve([shared, right, cd, d]))
    }

    fn sub_curve(&self, t0: f64, t1: f64) -> Curve {
        let (t0, t1) = (t0.clamp(0.0, 1.0), t1.clamp(0.0, 1.0));
        if t1 <= t0 {
            return Curve([self.point_at(t0); 4]);
        }
        match (t0 == 0.0, t1 == 1.0) {
            (true, true) => *self,
            (true, false) => self.split(t1).0,
            (false, true) => self.split(t0).1,
            (false, false) => self.split(t1).0.split(t0 / t1).1,
        }
    }

    fn speed(&self, t: f64) -> f64 {
        let [a, b, c, d] = self.0;
        let u = 1.0 - t;
        ((b - a) * (3.0 * u * u) + (c - b) * (6.0 * u * t) + (d - c) * (3.0 * t * t)).euclidean_norm()
    }

    fn length(&self, t0: f64, t1: f64) -> f64 {
        const NODES: [f64; 8] = [0.0950125098376374, 0.2816035507792590, 0.4580167776572274, 0.6178762444026438, 0.7554044083550030, 0.8656312023878318, 0.9445750230732326, 0.9894009349916499];
        const WEIGHTS: [f64; 8] = [0.1894506104550685, 0.1826034150449236, 0.1691565193950025, 0.1495959888165767, 0.1246289712555339, 0.0951585116824928, 0.0622535239386479, 0.0271524594117541];
        if t1 <= t0 {
            return 0.0;
        }
        let (half, center) = ((t1 - t0) / 2.0, (t0 + t1) / 2.0);
        half * NODES.iter().zip(WEIGHTS).map(|(node, weight)| weight * (self.speed(center - half * node) + self.speed(center + half * node))).sum::<f64>()
    }

    fn t_at_length(&self, target: f64, total: f64) -> f64 {
        if target <= 0.0 {
            return 0.0;
        }
        if target >= total {
            return 1.0;
        }
        let (mut low, mut high) = (0.0, 1.0);
        for _ in 0..24 {
            let mid = (low + high) / 2.0;
            if self.length(0.0, mid) < target { low = mid } else { high = mid }
        }
        (low + high) / 2.0
    }
}

fn to_v2(point: V2D) -> V2 {
    point.to_v2()
}

fn angle_of(delta: V2D) -> EdaAngle {
    EdaAngle::from_vector(delta.x, delta.y)
}

impl EdaShape {
    pub fn has_line_ending(&self) -> bool {
        self.start_ending.is_some() || self.end_ending.is_some()
    }

    fn shortens(&self, line_width: i32) -> bool {
        depth(&self.start_ending, line_width) > 0 || depth(&self.end_ending, line_width) > 0
    }

    fn curve(&self) -> Curve {
        Curve([self.start.to_v2d(), self.bezier_c1.to_v2d(), self.bezier_c2.to_v2d(), self.end.to_v2d()])
    }

    fn is_closed_curve(&self, max_error: i32) -> bool {
        let points = self.bezier_points(max_error);
        points.len() >= 3 && points.first() == points.last()
    }

    pub fn line_ending_points(&self, max_error: i32) -> Option<(V2, V2)> {
        match self.shape {
            ShapeType::Segment | ShapeType::Arc => Some((self.start, self.end)),
            ShapeType::Poly => {
                if let Some(ellipse) = self.ellipse().filter(|ellipse| ellipse.arc.is_some()) {
                    let points = ellipse.polyline().points;
                    return Some((points[0], *points.last()?));
                }
                let outline = &self.poly.first()?.first()?.points;
                (outline.len() >= 2).then(|| (outline[0], outline[outline.len() - 1]))
            }
            ShapeType::Bezier => {
                let points = self.bezier_points(max_error);
                (points.len() >= 2).then(|| (points[0], points[points.len() - 1]))
            }
            _ => None,
        }
    }

    pub fn line_ending_tangents(&self, line_width: i32, max_error: i32) -> (EdaAngle, EdaAngle) {
        match self.shape {
            ShapeType::Segment => {
                let line = angle_of((self.end - self.start).to_v2d());
                (line + ANGLE_180, line)
            }
            ShapeType::Arc => {
                let (start, end) = self.calc_arc_angles();
                if self.arc_angle() < ANGLE_0 { (start + ANGLE_90, end - ANGLE_90) } else { (start - ANGLE_90, end + ANGLE_90) }
            }
            ShapeType::Poly => {
                if let Some(ellipse) = self.ellipse() {
                    if let Some((start, end)) = ellipse.arc {
                        let (sin, cos) = ellipse.rotation.to_radians().sin_cos();
                        let outward = |theta: f64, sign: f64| {
                            let (dx, dy) = (-ellipse.major as f64 * theta.to_radians().sin() * sign, ellipse.minor as f64 * theta.to_radians().cos() * sign);
                            angle_of(V2D::new(dx * cos - dy * sin, dx * sin + dy * cos))
                        };
                        return (outward(start, -1.0), outward(end, 1.0));
                    }
                }
                match self.poly.first().and_then(|polygon| polygon.first()).map(|chain| &chain.points) {
                    Some(points) if points.len() >= 2 => {
                        let n = points.len();
                        (angle_of((points[0] - points[1]).to_v2d()), angle_of((points[n - 1] - points[n - 2]).to_v2d()))
                    }
                    _ => (ANGLE_0, ANGLE_0),
                }
            }
            ShapeType::Bezier => self.bezier_tangents(line_width, max_error),
            _ => (ANGLE_0, ANGLE_0),
        }
    }

    fn bezier_tangents(&self, line_width: i32, max_error: i32) -> (EdaAngle, EdaAngle) {
        let points = self.bezier_points(max_error);
        let fallback_start = || match () {
            _ if self.start != self.bezier_c1 => angle_of((self.start - self.bezier_c1).to_v2d()),
            _ if points.len() >= 2 => angle_of((points[0] - points[1]).to_v2d()),
            _ => ANGLE_0,
        };
        let fallback_end = || match () {
            _ if self.end != self.bezier_c2 => angle_of((self.end - self.bezier_c2).to_v2d()),
            _ if points.len() >= 2 => angle_of((points[points.len() - 1] - points[points.len() - 2]).to_v2d()),
            _ => ANGLE_0,
        };
        let (mut start, mut end) = match self.shortened_bezier(line_width, max_error) {
            Some(curve) => {
                let start_delta = self.start.to_v2d() - curve.0[0];
                let end_delta = self.end.to_v2d() - curve.0[3];
                (
                    if start_delta.euclidean_norm() > 0.0 { angle_of(start_delta) } else { fallback_start() },
                    if end_delta.euclidean_norm() > 0.0 { angle_of(end_delta) } else { fallback_end() },
                )
            }
            None => (fallback_start(), fallback_end()),
        };
        let source = self.curve();
        let flex = |ending: &Option<LineEnding>, at_start: bool| -> Option<EdaAngle> {
            let ending = ending.as_ref().filter(|ending| ending.style == EndingStyle::ArrowOpen)?;
            let depth = ending.size(line_width).0;
            let total = source.length(0.0, 1.0);
            if depth <= 0 || total <= 0.0 {
                return None;
            }
            let along = (depth as f64).min(total);
            let sample = source.point_at(source.t_at_length(if at_start { along } else { total - along }, total));
            let delta = if at_start { self.start } else { self.end }.to_v2d() - sample;
            (delta.euclidean_norm() > 0.0).then(|| angle_of(delta))
        };
        if let Some(angle) = flex(&self.start_ending, true) {
            start = angle;
        }
        if let Some(angle) = flex(&self.end_ending, false) {
            end = angle;
        }
        (start, end)
    }

    pub fn shortened_segment(&self, line_width: i32) -> Option<(V2, V2)> {
        let (mut start, mut end) = (self.start, self.end);
        let delta = (end - start).to_v2d();
        let length = delta.euclidean_norm();
        let (start_depth, end_depth) = (depth(&self.start_ending, line_width), depth(&self.end_ending, line_width));
        let total = start_depth.max(0) + end_depth.max(0);
        if length == 0.0 || total <= 0 {
            return Some((start, end));
        }
        if total as f64 >= length {
            return None;
        }
        let direction = delta / length;
        if start_depth > 0 {
            start = start + V2::new(ki_round(direction.x * start_depth as f64), ki_round(direction.y * start_depth as f64));
        }
        if end_depth > 0 {
            end = end - V2::new(ki_round(direction.x * end_depth as f64), ki_round(direction.y * end_depth as f64));
        }
        Some((start, end))
    }

    pub fn shortened_arc(&self, line_width: i32) -> Option<(EdaAngle, EdaAngle)> {
        let (start, end) = self.calc_arc_angles();
        self.shorten_arc_for_endings(start, end - start, self.radius() as f64, line_width)
    }

    pub fn shorten_arc_for_endings(&self, mut start: EdaAngle, mut angle: EdaAngle, radius: f64, line_width: i32) -> Option<(EdaAngle, EdaAngle)> {
        let (start_depth, end_depth) = (depth(&self.start_ending, line_width), depth(&self.end_ending, line_width));
        let total = start_depth.max(0) + end_depth.max(0);
        if radius <= 0.0 || total <= 0 {
            return Some((start, angle));
        }
        if total as f64 >= (radius * angle.as_radians()).abs() {
            return None;
        }
        let start_offset = EdaAngle((start_depth.max(0) as f64 / radius).to_degrees());
        let total_offset = EdaAngle((total as f64 / radius).to_degrees());
        if angle > ANGLE_0 {
            start = start + start_offset;
            angle = angle - total_offset;
        } else {
            start = start - start_offset;
            angle = angle + total_offset;
        }
        Some((start, angle))
    }

    fn shortened_bezier(&self, line_width: i32, max_error: i32) -> Option<Curve> {
        let curve = self.curve();
        if self.is_closed_curve(max_error) {
            return Some(curve);
        }
        let (start_depth, end_depth) = (depth(&self.start_ending, line_width), depth(&self.end_ending, line_width));
        if start_depth <= 0 && end_depth <= 0 {
            return Some(curve);
        }
        let total = curve.length(0.0, 1.0);
        if total <= 0.0 || (start_depth + end_depth) as f64 >= total {
            return None;
        }
        let t0 = curve.t_at_length(start_depth as f64, total);
        let t1 = curve.t_at_length(total - end_depth as f64, total);
        (t1 > t0).then(|| curve.sub_curve(t0, t1))
    }

    pub fn shortened_bezier_points(&self, line_width: i32, max_error: i32) -> Option<([V2; 4], Vec<V2>)> {
        let curve = self.shortened_bezier(line_width, max_error)?;
        let points = bezier::flatten(curve.0.iter().map(|p| crate::font::geometry::V2D::new(p.x, p.y)).collect(), max_error.max(1) as f64);
        Some((curve.0.map(to_v2), points.into_iter().map(|p| V2::new(p.x as i32, p.y as i32)).collect()))
    }

    pub fn shortened_poly_points(&self, outline: &[V2], closed: bool, line_width: i32) -> Option<Vec<V2>> {
        if outline.len() < 2 {
            return None;
        }
        let mut points = outline.to_vec();
        if closed {
            return Some(points);
        }
        let (start_depth, end_depth) = (depth(&self.start_ending, line_width), depth(&self.end_ending, line_width));
        let total = start_depth.max(0) + end_depth.max(0);
        if total <= 0 {
            return Some(points);
        }
        let n = points.len();
        let (mut first, mut last) = (points[0].to_v2d(), points[n - 1].to_v2d());
        let (second, penultimate) = (points[1].to_v2d(), points[n - 2].to_v2d());
        let (start_length, end_length) = ((second - first).euclidean_norm(), (last - penultimate).euclidean_norm());
        if second == last && penultimate == first && start_length <= total as f64 {
            return None;
        }
        if start_depth > 0 {
            first = if start_length > start_depth as f64 { first + (second - first) * (start_depth as f64 / start_length) } else { second };
        }
        if end_depth > 0 {
            last = if end_length > end_depth as f64 { last - (last - penultimate) * (end_depth as f64 / end_length) } else { penultimate };
        }
        points[0] = to_v2(first);
        points[n - 1] = to_v2(last);
        Some(points)
    }

    fn ellipse_arc_points(&self) -> Option<Vec<V2>> {
        self.ellipse().filter(|ellipse| ellipse.arc.is_some()).map(|ellipse| ellipse.polyline().points)
    }

    fn shortened_body_shapes(&self, line_width: i32, edge_only: bool, max_error: i32) -> Vec<GeomShape> {
        if !self.shortens(line_width) {
            return self.make_effective_shapes(edge_only, false, max_error);
        }
        let width = self.width();
        let segments = |points: &[V2], closed: bool| -> Vec<GeomShape> {
            let mut shapes: Vec<GeomShape> = points.windows(2).map(|pair| GeomShape::Segment(ShapeSegment::new(pair[0], pair[1], width))).collect();
            if closed {
                shapes.push(GeomShape::Segment(ShapeSegment::new(points[points.len() - 1], points[0], width)));
            }
            shapes
        };
        match self.shape {
            ShapeType::Segment => self.shortened_segment(line_width).map(|(a, b)| GeomShape::Segment(ShapeSegment::new(a, b, width))).into_iter().collect(),
            ShapeType::Arc => {
                let original = self.calc_arc_angles().0;
                self.shortened_arc(line_width)
                    .map(|(start, angle)| {
                        let point = rotate_point_about(self.start, self.arc_center, -(start - original));
                        GeomShape::Arc(Box::new(ShapeArc::from_center(self.arc_center, point, geom_angle(angle), width)))
                    })
                    .into_iter()
                    .collect()
            }
            ShapeType::Bezier => self.shortened_bezier_points(line_width, max_error).map_or_else(Vec::new, |(_, points)| segments(&points, false)),
            ShapeType::Poly => match self.ellipse_arc_points() {
                Some(points) => self.shortened_poly_points(&points, false, width).map_or_else(Vec::new, |points| segments(&points, false)),
                None if !edge_only && self.is_any_fill() || self.poly.is_empty() => self.make_effective_shapes(edge_only, false, max_error),
                None => self
                    .poly
                    .iter()
                    .filter_map(|polygon| polygon.first())
                    .enumerate()
                    .filter_map(|(index, chain)| self.shortened_poly_points(&chain.points, chain.closed || index != 0, line_width).map(|points| segments(&points, chain.closed)))
                    .flatten()
                    .collect(),
            },
            _ => self.make_effective_shapes(edge_only, false, max_error),
        }
    }

    fn ending_shapes(&self, line_width: i32, max_error: i32) -> Vec<GeomShape> {
        let mut shapes = Vec::new();
        let Some((start, end)) = self.line_ending_points(max_error).filter(|_| self.has_line_ending()) else { return shapes };
        let (start_tangent, end_tangent) = self.line_ending_tangents(line_width, max_error);
        if let Some(ending) = &self.start_ending {
            ending.effective_shapes(start, start_tangent, line_width, &mut shapes);
        }
        if let Some(ending) = &self.end_ending {
            ending.effective_shapes(end, end_tangent, line_width, &mut shapes);
        }
        shapes
    }

    pub fn effective_shapes_with_endings(&self, max_error: i32) -> Vec<GeomShape> {
        let width = self.width();
        let mut shapes = self.shortened_body_shapes(width, false, max_error);
        shapes.extend(self.ending_shapes(width, max_error));
        shapes
    }

    pub fn stroking_shapes(&self, line_width: i32, max_error: i32) -> Option<Vec<GeomShape>> {
        if !self.shortens(line_width) {
            return None;
        }
        Some(match self.shape {
            ShapeType::Bezier => {
                let points = self.shortened_bezier_points(line_width, max_error).map_or_else(Vec::new, |(_, points)| points);
                vec![GeomShape::LineChain(Box::new(ShapeLineChain::from_points(&points, false)))]
            }
            _ => self.shortened_body_shapes(line_width, true, max_error),
        })
    }

    pub fn line_ending_polygons(&self, line_width: i32, max_error: i32) -> Vec<(LineEnding, Vec<V2>)> {
        let Some((start, end)) = self.line_ending_points(max_error).filter(|_| self.has_line_ending()) else { return Vec::new() };
        let (start_tangent, end_tangent) = self.line_ending_tangents(line_width, max_error);
        [(self.start_ending, start, start_tangent), (self.end_ending, end, end_tangent)]
            .into_iter()
            .filter_map(|(ending, point, tangent)| ending.map(|ending| (ending, ending.polygon(point, tangent, line_width))))
            .collect()
    }

    pub fn transform_with_endings_to_polygon(&self, buffer: &mut ShapePolySet, clearance: i32, error: i32, error_loc: ErrorLoc, ignore_line_width: bool) {
        let line_width = if ignore_line_width { 0 } else { self.width() };
        if !self.shortens(line_width) {
            shape_to_polygon(self, buffer, clearance, error, error_loc, ignore_line_width);
        } else {
            let width = line_width + 2 * clearance;
            let oval = |buffer: &mut ShapePolySet, points: &[V2]| {
                for pair in points.windows(2) {
                    transform_oval_to_polygon(buffer, pair[0], pair[1], width, error, error_loc, 0);
                }
            };
            match self.shape {
                ShapeType::Segment => {
                    if let Some((a, b)) = self.shortened_segment(line_width) {
                        oval(buffer, &[a, b]);
                    }
                }
                ShapeType::Arc => {
                    if let Some((start, angle)) = self.shortened_arc(line_width) {
                        let original = self.calc_arc_angles().0;
                        let first = rotate_point_about(self.start, self.arc_center, -(start - original));
                        let arc = ShapeArc::from_center(self.arc_center, first, geom_angle(angle), 0);
                        transform_arc_to_polygon(buffer, arc.p0(), arc.arc_mid(), arc.p1(), width, error, error_loc);
                    }
                }
                ShapeType::Bezier => {
                    if let Some((_, points)) = self.shortened_bezier_points(line_width, error) {
                        oval(buffer, &points);
                    }
                }
                ShapeType::Poly => match self.ellipse_arc_points() {
                    Some(points) => {
                        if let Some(points) = self.shortened_poly_points(&points, false, line_width) {
                            oval(buffer, &points);
                        }
                    }
                    None => shape_to_polygon(self, buffer, clearance, error, error_loc, ignore_line_width),
                },
                _ => shape_to_polygon(self, buffer, clearance, error, error_loc, ignore_line_width),
            }
        }
        let Some((start, end)) = self.line_ending_points(error).filter(|_| self.has_line_ending()) else { return };
        let (start_tangent, end_tangent) = self.line_ending_tangents(line_width, error);
        if let Some(ending) = &self.start_ending {
            ending.to_polygon(buffer, start, start_tangent, clearance, error, error_loc, line_width);
        }
        if let Some(ending) = &self.end_ending {
            ending.to_polygon(buffer, end, end_tangent, clearance, error, error_loc, line_width);
        }
    }
}

impl Parser<'_> {
    pub fn parse_line_ending(&mut self) -> Result<Option<LineEnding>> {
        self.next()?;
        let style = match self.lx.text() {
            "arrow" => Some(EndingStyle::Arrow),
            "circle" => Some(EndingStyle::Circle),
            "square" => Some(EndingStyle::Square),
            "arrow_open" => Some(EndingStyle::ArrowOpen),
            "none" => None,
            _ => return Err(self.lx.expecting("arrow, circle, square, arrow_open, or none")),
        };
        let mut ending = LineEnding { style: style.unwrap_or(EndingStyle::Arrow), length: 0, width: 0, stroke: Stroke::new(0, LineStyle::Default) };
        while self.next()? != Tok::Right {
            if self.lx.cur_tok() != Tok::Left {
                return Err(self.lx.expecting("("));
            }
            self.next()?;
            match self.lx.text() {
                "length" => {
                    ending.length = self.parse_board_units("length")?;
                    self.need_right()?;
                }
                "width" => {
                    ending.width = self.parse_board_units("width")?;
                    self.need_right()?;
                }
                "stroke" => self.parse_stroke(&mut ending.stroke)?,
                _ => return Err(self.lx.expecting("length, width, or stroke")),
            }
        }
        Ok(style.map(|_| ending))
    }
}

impl EdaShape {
    pub fn bounding_box_with_endings(&self, max_error: i32) -> crate::geom::box2::Box2I {
        let mut bbox = self.bounding_box(max_error);
        let line_width = self.width();
        for (ending, polygon) in self.line_ending_polygons(line_width, max_error) {
            let mut ending_box = crate::geom::box2::Box2I::from_size(polygon[0], V2::new(0, 0));
            for &point in &polygon {
                ending_box.merge_point(point);
            }
            let stroke = if ending.style == EndingStyle::ArrowOpen && ending.stroke.width <= 0 { line_width } else { ending.stroke.width };
            ending_box.inflate_by(stroke.max(0) / 2);
            bbox.merge(&ending_box);
        }
        bbox.normalize();
        bbox
    }
}
