// Port of KiCad 11.0.0-rc1 eeschema/sch_shape.cpp (the line endings of SCH_SHAPE::Plot), eeschema/sch_line.cpp (the line
// endings of SCH_LINE::Plot), the shortened bodies that eeschema/sch_painter.cpp draws and common/line_ending.cpp
// (LINE_ENDING::Plot).

use crate::geom::shape::Shape as GeomShape;
use crate::geom::{V2, V2D};
use crate::pcb::line_ending::{EndingStyle, LineEnding};
use crate::pcb::polyline::{LineChain, ShapeArc};
use crate::pcb::shape::{EdaShape, ShapeType};
use crate::pcb::trigo::{EdaAngle, rotate_point_about};
use crate::plot::Plotter;
use crate::plot::plotter::FillT;
use crate::sch::items::Line;
use crate::sch::shape::{ELLIPSE_MAX_ERROR, Endings, Shape, ShapeKind};

use super::shape::Frame;

fn eda(kind: ShapeType, endings: &Endings) -> EdaShape {
    let mut eda = EdaShape::new(kind);
    eda.start_ending = endings[0];
    eda.end_ending = endings[1];
    eda
}

fn segment(start: V2, end: V2, endings: &Endings) -> EdaShape {
    let mut eda = eda(ShapeType::Segment, endings);
    eda.start = start;
    eda.end = end;
    eda
}

fn poly(points: &[V2], endings: &Endings) -> EdaShape {
    let mut chain = LineChain::default();
    points.iter().for_each(|&point| chain.append(point));
    let mut eda = eda(ShapeType::Poly, endings);
    eda.poly = vec![vec![chain]];
    eda
}

pub fn line_shape(line: &Line) -> EdaShape {
    segment(line.start, line.end, &line.endings)
}

pub fn shape_eda(shape: &Shape, width: i32) -> EdaShape {
    let mut eda = match shape.kind {
        ShapeKind::Arc => {
            let mut eda = eda(ShapeType::Arc, &shape.endings);
            (eda.start, eda.end, eda.arc_center) = (shape.start, shape.end, shape.arc_center);
            eda
        }
        ShapeKind::Bezier => {
            let mut eda = eda(ShapeType::Bezier, &shape.endings);
            (eda.start, eda.bezier_c1, eda.bezier_c2, eda.end) = (shape.start, shape.bezier_c1, shape.bezier_c2, shape.end);
            eda
        }
        _ => match shape.ellipse() {
            Some(ellipse) => {
                let mut eda = eda(ShapeType::Poly, &shape.endings);
                eda.set_ellipse(ellipse);
                eda
            }
            None => poly(&shape.points, &shape.endings),
        },
    };
    eda.stroke.width = width;
    eda
}

pub fn body_chains(eda: &EdaShape, width: i32) -> Vec<Vec<V2>> {
    let parts = eda.stroking_shapes(width, ELLIPSE_MAX_ERROR).unwrap_or_else(|| eda.make_effective_shapes(true, false, ELLIPSE_MAX_ERROR));
    parts
        .iter()
        .filter_map(|part| match part {
            GeomShape::Segment(seg) => Some(vec![seg.get_start(), seg.get_end()]),
            GeomShape::Arc(arc) => Some(arc.convert_to_polyline(ELLIPSE_MAX_ERROR, None).cpoints().to_vec()),
            GeomShape::LineChain(chain) => Some(chain.cpoints().to_vec()),
            _ => None,
        })
        .collect()
}

pub fn has_endings(endings: &Endings) -> bool {
    endings.iter().any(Option::is_some)
}

fn plot_ending(plotter: &mut dyn Plotter, ending: &Option<LineEnding>, point: V2, tangent: EdaAngle, width: i32) {
    let Some(ending) = ending else { return };
    let polygon = ending.polygon(point, tangent, width);
    match (ending.style, ending.stroke.width) {
        (EndingStyle::ArrowOpen, stroke) => plotter.plot_poly(&polygon, FillT::NoFill, if stroke > 0 { stroke } else { width }, None),
        (_, stroke) => plotter.plot_poly(&polygon, FillT::FilledShape, stroke.max(0), None),
    }
}

fn plot_endings(plotter: &mut dyn Plotter, shape: &EdaShape, endings: &Endings, (start, end): (V2, V2), width: i32) {
    let (start_tangent, end_tangent) = shape.line_ending_tangents(width, ELLIPSE_MAX_ERROR);
    plot_ending(plotter, &endings[0], start, start_tangent, width);
    plot_ending(plotter, &endings[1], end, end_tangent, width);
}

pub fn shortened_line(line: &Line, width: i32) -> Option<(V2, V2)> {
    line_shape(line).shortened_segment(width)
}

pub fn plot_line_endings(plotter: &mut dyn Plotter, line: &Line, width: i32) {
    plot_endings(plotter, &line_shape(line), &line.endings, (line.start, line.end), width);
}

pub fn plot_shape_with_endings(plotter: &mut dyn Plotter, shape: &Shape, frame: &Frame, fill: FillT, width: i32) {
    let endings = &shape.endings;
    let at = |point: V2| frame.point(point);
    let d = |point: V2| V2D::new(point.x as f64, point.y as f64);
    match shape.kind {
        ShapeKind::Arc => {
            let (start, mid, end) = (at(shape.start), at(shape.arc_mid()), at(shape.end));
            let arc = ShapeArc::new(start, mid, end);
            let original = arc.start_angle();
            let ending_shape = eda(ShapeType::Arc, endings);
            if let Some((first, angle)) = ending_shape.shorten_arc_for_endings(original, arc.central_angle(), arc.radius, width) {
                let first_point = rotate_point_about(start, arc.center, original - first);
                let last = rotate_point_about(first_point, arc.center, -angle);
                let middle = rotate_point_about(first_point, arc.center, EdaAngle(-angle.0 / 2.0));
                plotter.arc_3pt(d(first_point), d(middle), d(last), fill, width);
            }
            let mut ending_shape = ending_shape;
            ending_shape.set_arc_geometry(start, mid, end);
            plot_endings(plotter, &ending_shape, endings, (start, end), width);
        }
        ShapeKind::Bezier => {
            let source = {
                let mut source = eda(ShapeType::Bezier, endings);
                (source.start, source.bezier_c1, source.bezier_c2, source.end) = (shape.start, shape.bezier_c1, shape.bezier_c2, shape.end);
                source
            };
            if let Some((curve, points)) = source.shortened_bezier_points(width, ELLIPSE_MAX_ERROR) {
                if plotter.plotter_type() == crate::plot::PlotFormat::Svg {
                    plotter.bezier_curve(at(curve[0]), at(curve[1]), at(curve[2]), at(curve[3]), ELLIPSE_MAX_ERROR, width);
                } else {
                    plotter.plot_poly(&points.into_iter().map(at).collect::<Vec<_>>(), fill, width, None);
                }
            }
            let mut ending_shape = source;
            (ending_shape.start, ending_shape.bezier_c1, ending_shape.bezier_c2, ending_shape.end) = (at(shape.start), at(shape.bezier_c1), at(shape.bezier_c2), at(shape.end));
            let ends = (ending_shape.start, ending_shape.end);
            plot_endings(plotter, &ending_shape, endings, ends, width);
        }
        ShapeKind::Poly => {
            let points: Vec<V2> = shape.points.iter().map(|&point| at(point)).collect();
            let shortened = poly(&[], endings).shortened_poly_points(&points, false, width);
            if let Some(shortened) = &shortened {
                plotter.plot_poly(shortened, fill, width, None);
            }
            let (Some(&first), Some(&last)) = (points.first(), points.last()) else { return };
            let ending_shape = match shape.ellipse() {
                Some(ellipse) => {
                    let mut ending_shape = eda(ShapeType::Poly, endings);
                    ending_shape.set_ellipse(ellipse);
                    ending_shape
                }
                None => poly(shortened.as_deref().filter(|points| points.len() >= 2).unwrap_or(&points), endings),
            };
            plot_endings(plotter, &ending_shape, endings, (first, last), width);
        }
        ShapeKind::Circle | ShapeKind::Rectangle => {}
    }
}
