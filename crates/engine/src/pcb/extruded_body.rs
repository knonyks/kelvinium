// Port of KiCad 11.0.0-rc1 3d-viewer/3d_rendering/3d_placeholder_utils.cpp (GetExtrusionOutline, GetExtrusionPinOutlines, ApplyExtrusionTransform)
// and pcbnew/exporters/step (EXPORTER_STEP::buildFootprint3DShapes, AddExtrudedBody, AddExtrudedPins).

use crate::geom::{V2, eda_angle};
use crate::geom::box2::Box2I;
use crate::geom::convert_basic_shapes_to_polygon::transform_circle_to_polygon;
use crate::geom::shape::{ARC_HIGH_DEF, ErrorLoc, FlipDirection};
use crate::geom::shape_line_chain::ShapeLineChain;
use crate::geom::shape_poly_set::ShapePolySet;
use crate::geom::vector2d::V2L;
use crate::import::common::embedded_files::embed_model;

use super::board::Board;
use super::board_outline::convert_outline_reporting;
use super::export::step::component::srgb_to_linear;
use super::export::step::model::{Body, Material, StepModel};
use super::export::step::step_writer::{StepNames, write_step};
use super::footprint::{BodyMaterial, BodyOutline, ExtrudedBody, Footprint, Model3d};
use super::footprint_bbox::{BoardVisibility, footprint_bbox, pcb_text_bbox};
use super::footprint_courtyard::courtyard;
use super::footprint_hull::transform_hole_to_polygon;
use super::item::Drawing;
use super::layer::*;
use super::pad::PadAttrib;
use super::plot::brditems_text::poly_set;
use super::shape::ShapeType;
use super::trigo::rotate_point;
use super::units::mm_to_iu;

const PIN_PROTRUSION_MM: f64 = 1.0;
const PIN: Material = Material { name: "extruded_pin", color: [0.75, 0.75, 0.75, 1.0], metallic: 0.6, roughness: 0.3 };

fn pad_box(board: &Board, footprint: &Footprint) -> Box2I {
    let frame = footprint.frame();
    let mut local = Box2I::default();
    for pad in &footprint.pads {
        for layer in pad.padstack.unique_layers() {
            let size = pad.size(layer);
            local.merge(&Box2I::new(pad.fp_relative_position(Some(&frame)) - size / 2.0, V2L::new(i64::from(size.x), i64::from(size.y))));
        }
    }
    if !footprint.pads.is_empty() {
        return local;
    }
    let max_error = board.design.max_error;
    let mut found = false;
    for drawing in footprint.drawings.iter().filter(|drawing| [F_FAB, B_FAB, F_CRTYD, B_CRTYD, F_SILKS, B_SILKS].contains(&drawing.layer())) {
        let bounds = match drawing {
            Drawing::Shape(shape) => shape.base.bounding_box(max_error),
            Drawing::TextBox(textbox) => textbox.shape.bounding_box(max_error),
            Drawing::Text(text) => pcb_text_bbox(board, Some(footprint), text),
            _ => continue,
        };
        found = true;
        for corner in corners(&bounds) {
            local.merge_point(rotate_point(corner - footprint.pos, -footprint.orient));
        }
    }
    if found {
        return local;
    }
    let bounds = footprint_bbox(board, &BoardVisibility::default(), footprint, false);
    let size = bounds.width().min(bounds.height());
    Box2I::new(V2::new((-size / 2) as i32, (-size / 2) as i32), V2L::new(size, size))
}

fn corners(bounds: &Box2I) -> [V2; 4] {
    [V2::new(bounds.left(), bounds.top()), V2::new(bounds.right(), bounds.top()), V2::new(bounds.right(), bounds.bottom()), V2::new(bounds.left(), bounds.bottom())]
}

fn pads_outline(board: &Board, footprint: &Footprint) -> Option<ShapePolySet> {
    let bounds = pad_box(board, footprint);
    (bounds.width() > 0 && bounds.height() > 0).then(|| {
        let points = corners(&bounds).map(|corner| rotate_point(corner, footprint.orient) + footprint.pos);
        ShapePolySet::from_outline(&ShapeLineChain::from_points(&points, true))
    })
}

fn drawn_outline(footprint: &Footprint, layer: PcbLayerId) -> Option<ShapePolySet> {
    let shapes = footprint.drawings.iter().filter_map(|drawing| match drawing {
        Drawing::Shape(shape) if shape.layer == layer => Some(&shape.base),
        _ => None,
    });
    let (closed, open): (Vec<_>, Vec<_>) = shapes.partition(|shape| matches!(shape.shape, ShapeType::Circle | ShapeType::Rectangle | ShapeType::Poly));
    let max_error = mm_to_iu(0.005);
    let mut outline = ShapePolySet::new();
    if !open.is_empty() && !(convert_outline_reporting(&open, &mut outline, max_error, max_error, mm_to_iu(0.02), true, None) && !outline.is_empty()) {
        let mut strokes = ShapePolySet::new();
        for shape in open {
            shape.transform_shape_to_polygon(&mut strokes, 0, max_error, ErrorLoc::Inside, false);
        }
        strokes.simplify();
        outline = ShapePolySet::new();
        for polygon in strokes.cpolygons() {
            outline.add_outline(&polygon[0]);
        }
    }
    for shape in closed {
        match shape.shape {
            ShapeType::Circle => transform_circle_to_polygon(&mut outline, shape.start, shape.radius(), ARC_HIGH_DEF, ErrorLoc::Inside),
            ShapeType::Rectangle => {
                outline.add_outline(&ShapeLineChain::from_points(&shape.rect_corners(), true));
            }
            _ => outline.append_set(&poly_set(&shape.poly)),
        }
    }
    outline.simplify();
    (!outline.is_empty()).then_some(outline)
}

fn body_outline(board: &Board, footprint: &Footprint, outline: BodyOutline) -> Option<ShapePolySet> {
    let side = |front, back| if footprint.layer == B_CU { back } else { front };
    let drawn_courtyard = || Some(courtyard(footprint, side(F_CRTYD, B_CRTYD))).filter(|found| !found.is_empty());
    let fab = || drawn_outline(footprint, side(F_FAB, B_FAB));
    let silk = || drawn_outline(footprint, side(F_SILKS, B_SILKS));
    match outline {
        BodyOutline::Pads => pads_outline(board, footprint),
        BodyOutline::Auto => drawn_courtyard().or_else(fab).or_else(silk).or_else(|| pads_outline(board, footprint)),
        BodyOutline::Layer(F_CRTYD | B_CRTYD) => drawn_courtyard(),
        BodyOutline::Layer(F_FAB | B_FAB) => fab(),
        BodyOutline::Layer(F_SILKS | B_SILKS) => silk(),
        BodyOutline::Layer(layer) if layer.0 >= USER_1.0 && (layer.0 - USER_1.0) % 2 == 0 => drawn_outline(footprint, layer),
        BodyOutline::Layer(_) => None,
    }
}

fn place(outline: &mut ShapePolySet, body: &ExtrudedBody, centre: V2) {
    if body.rotation[2] != 0.0 {
        outline.rotate(eda_angle::EdaAngle::degrees(body.rotation[2]), centre);
    }
    if body.scale[0] != 1.0 || body.scale[1] != 1.0 {
        outline.scale(body.scale[0], body.scale[1], centre);
    }
    outline.move_by(V2::new(mm_to_iu(body.offset[0]), mm_to_iu(body.offset[1])));
}

fn material(body: &ExtrudedBody) -> Material {
    let (default, metallic, roughness) = match body.material {
        BodyMaterial::Plastic => ([0.2, 0.2, 0.2, 1.0], 0.0, 0.6),
        BodyMaterial::Matte => ([0.4, 0.4, 0.4, 1.0], 0.0, 0.9),
        BodyMaterial::Metal => ([0.7, 0.7, 0.7, 1.0], 0.8, 0.3),
        BodyMaterial::Copper => ([0.72, 0.45, 0.2, 1.0], 1.0, 0.4),
    };
    let color = body.color.unwrap_or(default).map(|channel| f32::from((channel * 255.0) as u8) / 255.0);
    Material { name: "extruded_body", color, metallic, roughness }
}

pub fn extruded_bodies(board: &Board, footprint: &Footprint, board_thickness_mm: f64, to_slab: impl Fn(&mut ShapePolySet, [f64; 2]) -> f64) -> Vec<Body> {
    let Some(body) = footprint.body.as_ref().filter(|body| body.show) else { return Vec::new() };
    let Some(mut outline) = body_outline(board, footprint, body.outline) else { return Vec::new() };
    place(&mut outline, body, footprint.pos);
    let mm = |iu: i32| f64::from(iu) / 1e6;
    let bottom = mm(body.standoff) + body.offset[2];
    let top = bottom + mm(body.height - body.standoff) * body.scale[2];
    let slab = |outline: &mut ShapePolySet, [bottom, top]: [f64; 2]| {
        let mut solids = Vec::new();
        if top > bottom {
            let z = to_slab(outline, [bottom, top]);
            StepModel::make_shapes(&mut solids, outline, top - bottom, z);
        }
        solids
    };
    let mut solids = slab(&mut outline, [bottom, top]);
    let mut pins = Vec::new();
    if bottom > 0.0 {
        let mut holes = [ShapePolySet::new(), ShapePolySet::new()];
        for pad in &footprint.pads {
            let into = &mut holes[usize::from(pad.attribute == PadAttrib::Npth)];
            transform_hole_to_polygon(pad, into, -pad.padstack.drill.size.x / 20, ARC_HIGH_DEF, ErrorLoc::Inside);
        }
        let range = [body.offset[2] - board_thickness_mm - PIN_PROTRUSION_MM, bottom];
        let [made_pins, pegs] = holes.map(|mut outline| {
            place(&mut outline, body, footprint.pos);
            slab(&mut outline, range)
        });
        pins = made_pins;
        solids.extend(pegs);
    }
    let name = footprint.reference();
    let made = |suffix: &str, label, material, solids| Body { name: name.to_owned(), product: format!("{name}{suffix}"), label, material, solids, parts: Vec::new(), instance: None };
    [made("_body", "Component", material(body), solids), made("_pin", "Component", PIN, pins)].into_iter().filter(|body| !body.solids.is_empty()).collect()
}

pub fn with_bodies_as_models(board: &Board) -> Option<Board> {
    if !board.footprints.iter().any(|footprint| footprint.body.is_some()) {
        return None;
    }
    let mut shown = board.clone();
    let thickness = f64::from(board.design.board_thickness) / 1e6;
    for (footprint, target) in board.footprints.iter().zip(&mut shown.footprints) {
        let mut bodies = extruded_bodies(board, footprint, thickness, |outline, [bottom, _]| {
            outline.rotate(eda_angle::EdaAngle::degrees(-footprint.orient.degrees()), footprint.pos);
            outline.move_by(V2::new(-footprint.pos.x, -footprint.pos.y));
            if footprint.layer == B_CU {
                outline.mirror(V2::default(), FlipDirection::TopBottom);
            }
            bottom
        });
        let Some(opacity) = bodies.first().map(|body| f64::from(body.material.color[3])) else { continue };
        for body in &mut bodies {
            for channel in &mut body.material.color[..3] {
                *channel = srgb_to_linear(*channel);
            }
        }
        let step = write_step(&bodies, V2::default(), &StepNames { file_name: "body.step", product_name: "body" }, "Kelvin");
        let filename = embed_model(&mut target.embedded_files, &format!("extruded_{}.step", footprint.uuid), &step);
        target.models.push(Model3d { filename, offset: [0.0; 3], scale: [1.0; 3], rotation: [0.0; 3], opacity, show: true });
    }
    Some(shown)
}
