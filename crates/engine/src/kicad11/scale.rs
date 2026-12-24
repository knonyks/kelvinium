// Port of KiCad 11.0.0-rc1 pcbnew/pad.cpp (scaleInChildFrame, derivePadBoardSize, derivePadBoardDrill,
// derivePadBoardOffset; corner radii and chamfers stay those of the library size), pcbnew/pcb_shape.cpp (GetWidth, rebakeFromTransform for lines, polygons, circles and arcs),
// pcbnew/pcb_text.cpp (GetTextSize, GetTextThickness, with the parser of KiCad 11.0.0-rc1 that sets them through the
// transform before it stores them as library values) and libs/kimath/src/geometry/transform_trs.cpp (Apply), applied
// to the text of a footprint whose transform scales it.

use std::ops::Range;

use crate::geom::V2;
use crate::pcb::trigo::calc_arc_center;
use crate::pcb::units::format_internal_units;
use crate::sexpr::{List, Node};

use super::ViewError;

#[derive(Clone, Copy)]
pub(super) struct Scale {
    pub x: f64,
    pub y: f64,
    pub degrees: f64,
}

type Edits = Vec<(Range<usize>, String)>;

fn nm(text: &str) -> Option<i32> {
    text.parse::<f64>().ok().map(|mm| (mm * 1e6).round() as i32)
}

fn mm(value: f64) -> String {
    format_internal_units(value.round() as i32)
}

fn number(list: &List, index: usize) -> Option<i32> {
    list.atom(index).and_then(|atom| nm(atom.raw))
}

impl Scale {
    pub(super) fn of(transform: &List) -> Option<Scale> {
        let scale = transform.child("scale")?;
        let factor = |index: usize| scale.atom(index).and_then(|atom| atom.f64()).filter(|f| f.is_finite() && *f > 0.0).unwrap_or(1.0);
        let (x, y) = (factor(0), factor(1));
        let degrees = transform.child("rotate").and_then(|rotate| rotate.atom(0)).and_then(|atom| atom.f64()).unwrap_or(0.0);
        (x != 1.0 || y != 1.0).then_some(Scale { x, y, degrees })
    }

    fn uniform(self) -> bool {
        self.x == self.y
    }

    fn mean(self) -> f64 {
        (self.x.abs() + self.y.abs()) * 0.5
    }

    fn in_child_frame(self, degrees: f64) -> (f64, f64) {
        let (s, c) = degrees.to_radians().sin_cos();
        (self.x * c * c + self.y * s * s, self.x * s * s + self.y * c * c)
    }

    fn point(self, list: &List, edits: &mut Edits) {
        self.pair(list, (self.x, self.y), edits);
    }

    fn pair(self, list: &List, (fx, fy): (f64, f64), edits: &mut Edits) {
        for (index, factor) in [(0, fx), (1, fy)] {
            if let (Some(atom), Some(value)) = (list.atom(index), number(list, index)) {
                edits.push((atom.span(), mm(f64::from(value) * factor)));
            }
        }
    }

    fn length(self, list: &List, index: usize, factor: f64, edits: &mut Edits) {
        if let (Some(atom), Some(value)) = (list.atom(index), number(list, index)) {
            edits.push((atom.span(), mm(f64::from(value) * factor)));
        }
    }

    fn stroke(self, shape: &List, edits: &mut Edits) {
        if let Some(width) = shape.child("stroke").and_then(|stroke| stroke.child("width")).or_else(|| shape.child("width")) {
            self.length(width, 0, (self.x + self.y) * 0.5, edits);
        }
    }

    fn pad(self, pad: &List, edits: &mut Edits) -> Result<(), ViewError> {
        if pad.child("primitives").is_some() || pad.child("rect_delta").is_some() || pad.child("padstack").is_some() {
            return Err(ViewError::ScaledFootprint);
        }
        let circle = pad.atom(2).is_some_and(|atom| atom.raw == "circle");
        let relative = pad.child("at").and_then(|at| at.atom(2)).and_then(|atom| atom.f64()).unwrap_or(0.0) - self.degrees;
        let local = self.in_child_frame(relative);
        if let Some(at) = pad.child("at") {
            self.point(at, edits);
        }
        if let Some(size) = pad.child("size") {
            let factors = if circle { (self.mean(), self.mean()) } else { local };
            self.pair(size, factors, edits);
            let lib = (number(size, 0).unwrap_or(0), number(size, 1).unwrap_or(0));
            let board = (f64::from(lib.0) * factors.0).round().min((f64::from(lib.1) * factors.1).round());
            let kept = f64::from(lib.0.min(lib.1)) / board;
            for ratio in pad.children().filter(|child| matches!(child.name(), "roundrect_rratio" | "chamfer_ratio")) {
                if let (Some(atom), Some(value)) = (ratio.atom(0), ratio.atom(0).and_then(|atom| atom.f64())) {
                    edits.push((atom.span(), crate::pcb::units::format_double2str(value * kept)));
                }
            }
        }
        if let Some(drill) = pad.child("drill") {
            let oval = drill.atom(0).is_some_and(|atom| atom.raw == "oval");
            let first = usize::from(oval);
            let factors = if oval { local } else { (self.mean(), self.mean()) };
            self.length(drill, first, factors.0, edits);
            if drill.atom(first + 1).is_some() {
                self.length(drill, first + 1, factors.1, edits);
            }
            if let Some(offset) = drill.child("offset") {
                self.pair(offset, local, edits);
            }
        }
        Ok(())
    }

    fn text(self, text: &List, edits: &mut Edits) {
        if let Some(at) = text.child("at") {
            self.point(at, edits);
        }
        let parsed = |value: i32, factor: f64| (((f64::from(value) / factor).round() * factor).round() * factor).round();
        if let Some(font) = text.child("effects").and_then(|effects| effects.child("font")) {
            let lengths = [("size", 0, self.y.abs()), ("size", 1, self.x.abs()), ("thickness", 0, self.mean())];
            for (name, index, factor) in lengths {
                let Some(list) = font.child(name) else { continue };
                if let (Some(atom), Some(value)) = (list.atom(index), number(list, index)) {
                    edits.push((atom.span(), mm(parsed(value, factor))));
                }
            }
        }
    }

    fn lib_point(list: &List, name: &str) -> Option<V2> {
        let point = list.child(name)?;
        Some(V2::new(number(point, 0)?, number(point, 1)?))
    }

    fn applied(self, point: V2) -> String {
        format!("{} {}", mm(f64::from(point.x) * self.x), mm(f64::from(point.y) * self.y))
    }

    fn ellipse(self, shape: &List, edits: &mut Edits) -> Option<()> {
        let arc = shape.name() == "fp_arc";
        let (center, radius, angles) = if arc {
            let (start, mid, end) = (Self::lib_point(shape, "start")?, Self::lib_point(shape, "mid")?, Self::lib_point(shape, "end")?);
            let center = calc_arc_center(start, mid, end);
            let angle = |p: V2| f64::from(p.y - center.y).atan2(f64::from(p.x - center.x)).to_degrees().rem_euclid(360.0);
            let (mut first, middle, mut last) = (angle(start), angle(mid), angle(end));
            let wrap = |a: f64, base: f64| if a < base { a + 360.0 } else { a };
            if wrap(middle, first) > wrap(last, first) {
                std::mem::swap(&mut first, &mut last);
            }
            while last < first {
                last += 360.0;
            }
            (center, f64::from(start.x - center.x).hypot(f64::from(start.y - center.y)).round(), Some((first, last)))
        } else {
            let (center, end) = (Self::lib_point(shape, "center")?, Self::lib_point(shape, "end")?);
            (center, f64::from(end.x - center.x).hypot(f64::from(end.y - center.y)).round(), None)
        };
        let (mut major, mut minor) = ((radius * self.x).round().abs(), (radius * self.y).round().abs());
        let mut rotation = 0.0;
        let mut angles = angles;
        if minor > major {
            std::mem::swap(&mut major, &mut minor);
            rotation += 90.0;
            angles = angles.map(|(first, last)| (first - 90.0, last - 90.0));
        }
        let mut body = format!(
            "(center {}) (major_radius {}) (minor_radius {}) (rotation_angle {})",
            self.applied(center),
            mm(major),
            mm(minor),
            crate::pcb::units::format_double2str(rotation)
        );
        if let Some((first, last)) = angles {
            body += &format!(" (start_angle {}) (end_angle {})", crate::pcb::units::format_double2str(first), crate::pcb::units::format_double2str(last));
        }
        let name = shape.items.first().and_then(Node::as_atom)?;
        edits.push((name.span(), if arc { "fp_ellipse_arc" } else { "fp_ellipse" }.to_owned()));
        let geometry: Vec<&List> = shape.children().filter(|child| matches!(child.name(), "start" | "mid" | "end" | "center")).collect();
        let (first, last) = (geometry.first()?, geometry.last()?);
        edits.push((first.span.start..last.span.end, body));
        Some(())
    }

    pub(super) fn bake(self, footprint: &List, edits: &mut Edits) -> Result<(), ViewError> {
        for child in footprint.children() {
            match child.name() {
                "pad" => self.pad(child, edits)?,
                "property" | "fp_text" => self.text(child, edits),
                "fp_line" | "fp_rect" | "fp_poly" | "fp_curve" => {
                    for point in child.children().filter(|point| matches!(point.name(), "start" | "end")) {
                        self.point(point, edits);
                    }
                    for point in child.child("pts").into_iter().flat_map(|pts| pts.children()) {
                        self.point(point, edits);
                    }
                    self.stroke(child, edits);
                }
                "fp_circle" | "fp_arc" if self.uniform() => {
                    for point in child.children().filter(|point| matches!(point.name(), "start" | "mid" | "end" | "center")) {
                        self.point(point, edits);
                    }
                    self.stroke(child, edits);
                }
                "fp_circle" | "fp_arc" => {
                    self.ellipse(child, edits).ok_or(ViewError::ScaledFootprint)?;
                    self.stroke(child, edits);
                }
                "fp_text_box" | "dimension" | "table" | "barcode" | "fp_ellipse" | "fp_ellipse_arc" => return Err(ViewError::ScaledFootprint),
                _ => {}
            }
        }
        Ok(())
    }

    pub(super) fn local(self, local: V2) -> V2 {
        V2::new((f64::from(local.x) * self.x).round() as i32, (f64::from(local.y) * self.y).round() as i32)
    }
}
