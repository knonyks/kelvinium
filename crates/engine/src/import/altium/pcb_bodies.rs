// Port of KiCad 11.0.0-rc1 pcbnew/pcb_io/altium/altium_pcb.cpp (HelperConvertShapedBodies without the KiCad 11 extruded
// body, HelperEmbedBody6Model) and pcbnew/exporters/step/step_shape_models.cpp (BuildStepModel without the fuse).

use crate::geom::V2;
use crate::geom::convert_basic_shapes_to_polygon::transform_circle_to_polygon;
use crate::geom::mmh3_hash::Mmh3Hash;
use crate::geom::shape::{ARC_HIGH_DEF, ErrorLoc};
use crate::geom::shape_line_chain::ShapeLineChain;
use crate::geom::shape_poly_set::ShapePolySet;
use crate::import::common::embedded_files::embed_model;
use crate::pcb::export::step::component::srgb_to_linear;
use crate::pcb::export::step::mesh::{Point, Triangle};
use crate::pcb::export::step::model::{Body, Material, Part, StepModel};
use crate::pcb::export::step::step_writer::{StepNames, write_step};
use crate::pcb::footprint::Footprint;
use crate::pcb::units::ki_round;

use super::parser_pcb_records::{AComponentBody6, body_kind};
use super::pcb::AltiumPcb;
use super::pcb_board::{iu_to_mm, placed_model};

const SPHERE_RINGS: usize = 12;
const PLASTIC: i32 = 0x33_3333;

fn sphere(center: [f64; 2], bottom: f64, radius: f64) -> Vec<Triangle> {
    let at = |ring: usize, turn: usize| -> Point {
        let (polar, around) = (std::f64::consts::PI * ring as f64 / SPHERE_RINGS as f64, std::f64::consts::PI * (turn % (2 * SPHERE_RINGS)) as f64 / SPHERE_RINGS as f64);
        let flat = if ring % SPHERE_RINGS == 0 { 0.0 } else { radius * polar.sin() };
        [center[0] + flat * around.cos(), center[1] + flat * around.sin(), bottom + radius - radius * polar.cos()]
    };
    let quads = (0..SPHERE_RINGS).flat_map(|ring| (0..2 * SPHERE_RINGS).map(move |turn| (ring, turn)));
    quads.flat_map(|(ring, turn)| {
        let [a, b, c, d] = [at(ring, turn), at(ring, turn + 1), at(ring + 1, turn + 1), at(ring + 1, turn)];
        [(ring > 0).then_some([a, b, c]), (ring + 1 < SPHERE_RINGS).then_some([a, c, d])]
    })
    .flatten()
    .collect()
}

fn solid_body(elem: &AComponentBody6, origin: V2) -> Option<Body> {
    let color = if elem.body_color_override && elem.body_color_3d >= 0 { elem.body_color_3d } else { PLASTIC };
    let [red, green, blue] = [color, color >> 8, color >> 16].map(|channel| srgb_to_linear((channel & 0xFF) as f32 / 255.0));
    let material = Material { name: "body", color: [red, green, blue, 1.0], metallic: 0.0, roughness: 0.5 };
    let center = position(elem) - origin;
    let mut outline = ShapePolySet::new();
    let (mut solids, mut parts) = (Vec::new(), Vec::new());
    let [bottom, top] = match elem.model_type {
        body_kind::EXTRUDED if elem.outline.len() >= 3 => {
            outline.add_outline(&ShapeLineChain::from_points(&elem.outline, true));
            outline.move_by(V2::new(-origin.x, -origin.y));
            outline.simplify();
            elem.extruded_z
        }
        body_kind::CYLINDER if elem.cylinder[0] > 0 => {
            transform_circle_to_polygon(&mut outline, center, elem.cylinder[0], ARC_HIGH_DEF, ErrorLoc::Inside);
            [elem.standoff_height, elem.standoff_height + elem.cylinder[1]]
        }
        body_kind::SPHERE if elem.sphere_radius > 0 => {
            let triangles = sphere([iu_to_mm(center.x), -iu_to_mm(center.y)], iu_to_mm(elem.standoff_height), iu_to_mm(elem.sphere_radius));
            parts.push(Part { material, triangles });
            [0, 0]
        }
        _ => return None,
    };
    if top > bottom {
        StepModel::make_shapes(&mut solids, &outline, iu_to_mm(top) - iu_to_mm(bottom), iu_to_mm(bottom));
    }
    (!solids.is_empty() || !parts.is_empty()).then(|| Body { name: "body".to_owned(), product: "body".to_owned(), label: "body", material, solids, parts, instance: None })
}

fn position(elem: &AComponentBody6) -> V2 {
    V2::new(ki_round(elem.model_position[0]), ki_round(elem.model_position[1]))
}

impl AltiumPcb<'_> {
    pub(super) fn convert_shaped_bodies(footprint: &mut Footprint, bodies: &[AComponentBody6], origin: V2, board_thickness: f64) {
        let Some(reference) = bodies.first() else { return };
        let built: Vec<Body> = bodies.iter().filter_map(|elem| solid_body(elem, position(reference))).collect();
        if built.is_empty() {
            return;
        }
        let step = write_step(&built, V2::default(), &StepNames { file_name: "body.step", product_name: "body" }, "Kelvin");
        let data = step.windows(6).position(|window| window == b"\nDATA;").unwrap_or_default();
        let mut hash = Mmh3Hash::new(0);
        hash.add_data(&step[data..]);
        let filename = embed_model(&mut footprint.embedded_files, &format!("body_{}.step", hash.digest().to_string_hex()), &step);
        let place = position(reference) - origin;
        let placed = AComponentBody6 { model_rotation: [0.0; 3], rotation: 0.0, ..reference.clone() };
        let model = placed_model(filename, &placed, [iu_to_mm(place.x), -iu_to_mm(place.y), 0.0], footprint, board_thickness);
        footprint.models.push(model);
    }
}
