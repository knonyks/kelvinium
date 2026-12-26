// Port of KiCad 11.0.0-rc1 pcbnew/zone_filler.cpp (ZONE_FILLER::addCopperThievingPattern).

use crate::geom::V2;
use crate::geom::convert_basic_shapes_to_polygon::{transform_circle_to_polygon, transform_trapezoid_to_polygon};
use crate::geom::corner_strategy::CornerStrategy;
use crate::geom::eda_angle::EdaAngle;
use crate::geom::shape::ErrorLoc;
use crate::geom::shape_line_chain::ShapeLineChain;
use crate::geom::shape_poly_set::ShapePolySet;
use crate::geom::trigo::rotate_point;

use super::super::layer::PcbLayerId;
use super::super::zone::{Thieving, ThievingPattern};
use super::Filler;

fn grid_start(edge: i32, stride: i32, shift: i32, reach: i32) -> i32 {
    let mut start = edge - edge % stride + shift;
    while start - reach > edge {
        start -= stride;
    }
    start
}

impl Filler<'_> {
    pub(super) fn add_copper_thieving_pattern(&self, zone: usize, layer: PcbLayerId, settings: Thieving, fill: &mut ShapePolySet) {
        let z = self.zones[zone].zone;
        let hatch = settings.pattern == ThievingPattern::Hatch;
        if settings.gap <= 0 || (if hatch { settings.line_width } else { settings.element_size }) <= 0 || fill.is_empty() {
            *fill = ShapePolySet::new();
            return;
        }
        let orientation = EdaAngle::degrees(settings.orientation);
        let mut region = fill.clone_drop_triangulation();
        let default_offset = self.board().design.zone_layer_properties.get(&layer).copied().flatten();
        let mut offset = z.layer_properties.get(&layer).copied().flatten().or(default_offset).unwrap_or_default();
        if !orientation.is_zero() {
            region.rotate(-orientation, V2::default());
            rotate_point(&mut offset, -orientation);
        }
        let bbox = region.bbox(0);

        if hatch {
            let void_reach = (settings.gap + z.min_thickness) / 2;
            let stride = settings.line_width + settings.gap;
            let mut interior = fill.clone_drop_triangulation();
            interior.deflate(settings.line_width, CornerStrategy::ChamferAllCorners, self.max_error);
            if interior.is_empty() {
                return;
            }
            let start = V2::new(grid_start(bbox.left(), stride, offset.x + stride / 2, void_reach), grid_start(bbox.top(), stride, offset.y + stride / 2, void_reach));
            let end = settings.gap + z.min_thickness;
            let mut voids = ShapePolySet::new();
            for y in (start.y..=bbox.bottom() + end).step_by(stride as usize) {
                for x in (start.x..=bbox.right() + end).step_by(stride as usize) {
                    let corners = [(-1, -1), (1, -1), (1, 1), (-1, 1)].map(|(dx, dy)| V2::new(x + dx * void_reach, y + dy * void_reach));
                    voids.add_outline(&ShapeLineChain::from_points(&corners, true));
                }
            }
            if !orientation.is_zero() {
                voids.rotate(orientation, V2::default());
            }
            voids.boolean_intersection(&interior);
            fill.boolean_subtract(&voids);
            return;
        }

        let stride = settings.element_size + settings.gap;
        let radius = (settings.element_size / 2 - z.min_thickness / 2).max(1);
        let side = (settings.element_size - z.min_thickness).max(1);
        let squares = settings.pattern == ThievingPattern::Squares;
        region.deflate(if squares { side / 2 } else { radius } + 1, CornerStrategy::ChamferAllCorners, self.max_error);
        region.build_bbox_caches();
        let start = V2::new(grid_start(bbox.left(), stride, offset.x, 0), grid_start(bbox.top(), stride, offset.y, 0));
        let mut stamps = ShapePolySet::new();
        for (row, y) in (start.y..=bbox.bottom() + radius).step_by(stride as usize).enumerate() {
            let shift = if settings.stagger && row % 2 == 1 { stride / 2 } else { 0 };
            for x in (start.x + shift..=bbox.right() + radius).step_by(stride as usize) {
                let center = V2::new(x, y);
                if !region.contains(center, -1, 0, true) {
                    continue;
                }
                if squares {
                    transform_trapezoid_to_polygon(&mut stamps, center, V2::new(side, side), EdaAngle::degrees(0.0), 0, 0, 0, self.max_error, ErrorLoc::Outside);
                } else {
                    transform_circle_to_polygon(&mut stamps, center, radius, self.max_error, ErrorLoc::Outside);
                }
            }
        }
        if !orientation.is_zero() {
            stamps.rotate(orientation, V2::default());
        }
        *fill = stamps;
    }
}
