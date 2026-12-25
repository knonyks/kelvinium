// Port of KiCad 11.0.0-rc1 pcbnew/pcb_io/sprint_layout/sprint_layout_parser.cpp: mapLayer, sprintToKicadCoord,
// sprintToKicadPos, convertString, layerHasGroundPlane, resolveItemNet, CreateBoard, CreateFootprint, processPad,
// processLine, processSegment, processPoly, processCircle, processText, processItemGroups and resolveGroups.

use std::collections::{BTreeMap, HashMap};

use crate::core::pcb_item::{move_drawing, move_footprint, move_zone};
use crate::geom::V2;
use crate::geom::box2::Box2I;
use crate::geom::eda_angle::EdaAngle as GeomAngle;
use crate::import::easyedapro::pcb_board::auto_position_fields;
use crate::import::pcad::xnode::from_cp1251;
use crate::kiid::Kiid;
use crate::pcb::board::Board;
use crate::pcb::footprint::Footprint;
use crate::pcb::footprint_bbox::{BoardVisibility, compute_bounding_box, pcb_text_bbox};
use crate::pcb::footprint_hull::bounding_hull;
use crate::pcb::group::Group;
use crate::pcb::item::Drawing;
use crate::pcb::layer::*;
use crate::pcb::pad::{Pad, PadAttrib};
use crate::pcb::padstack::PadShape;
use crate::pcb::polyline::LineChain;
use crate::pcb::shape::{FillType, Shape, ShapeType};
use crate::pcb::text::{FieldId, HAlign, Text, VAlign};
use crate::pcb::trigo::{ANGLE_0, ANGLE_180, ANGLE_90, EdaAngle, rotate_point};
use crate::pcb::units::{ki_round, mils_to_iu, mm_to_iu};
use crate::pcb::zone::{IslandRemovalMode, Zone, ZoneConnection};

use super::outline::build_outline;
use super::parser::{self, BoardData, FileData, Object, ObjectType, Point};

const RECT_CHAMFER_ALL: i32 = 15;
const GND_PLANE: &str = "GND_PLANE";
const IN2_CU: PcbLayerId = PcbLayerId(IN1_CU.0 + 2);

const THT_SHAPE_OCT: u8 = 2;
const THT_SHAPE_SQUARE: u8 = 3;
const THT_SHAPE_H_ROUND: u8 = 4;
const THT_SHAPE_H_CHAMFER: u8 = 5;
const THT_SHAPE_H_RECT: u8 = 6;
const THT_SHAPE_V_ROUND: u8 = 7;
const THT_SHAPE_V_CHAMFER: u8 = 8;
const THT_SHAPE_V_RECT: u8 = 9;

const TEXT_IS_REFERENCE: u8 = 1;
const TEXT_IS_VALUE: u8 = 2;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Container {
    Board,
    Footprint(usize),
}

struct GroupMember {
    item: Kiid,
    owned_by_container: bool,
}

struct Builder<'a> {
    version: u8,
    data: &'a BoardData,
    is_macro: bool,
    board: Board,
    footprints: Vec<Footprint>,
    outline_segments: Vec<Vec<V2>>,
    ground_plane_net: Option<i32>,
    group_members: BTreeMap<u32, Vec<GroupMember>>,
}

fn convert_string(text: &[u8]) -> String {
    if let Ok(text) = std::str::from_utf8(text) {
        return text.to_owned();
    }
    let is_german = |byte: u8| [0xC4, 0xD6, 0xDC, 0xE4, 0xF6, 0xFC, 0xDF].contains(&byte);
    if text.iter().any(|&byte| byte >= 0x80 && !is_german(byte)) {
        from_cp1251(text)
    } else {
        text.iter().take_while(|&&byte| byte != 0).map(|&byte| char::from(byte)).collect()
    }
}

fn set_field(footprint: &mut Footprint, id: FieldId, text: String) {
    if let Some(field) = footprint.fields.iter_mut().find(|field| field.id == id) {
        field.text.base.text = text;
    }
}

fn mean(points: impl Iterator<Item = (f32, f32)>) -> Option<(f32, f32)> {
    let (mut x, mut y, mut count) = (0.0, 0.0, 0usize);
    for point in points {
        x += f64::from(point.0);
        y += f64::from(point.1);
        count += 1;
    }
    (count > 0).then(|| ((x / count as f64) as f32, (y / count as f64) as f32))
}

fn pad_angle(object: &Object, points: &[V2]) -> EdaAngle {
    let angle = match points.len() {
        2 => {
            let angle = GeomAngle::from_vector(points[1] - points[0]);
            let is_upright = object.kind == ObjectType::ThtPad && object.tht_shape == THT_SHAPE_V_ROUND;
            if is_upright { angle - GeomAngle::degrees(90.0) } else { angle }
        }
        4 => GeomAngle::from_vector(points[1] - points[0]),
        8 => GeomAngle::from_vector(points[2] - points[1]),
        _ => GeomAngle::degrees(0.0),
    };
    EdaAngle(angle.round(2).as_degrees())
}

fn tht_pad_shape(shape: u8) -> PadShape {
    match shape {
        THT_SHAPE_H_ROUND | THT_SHAPE_V_ROUND => PadShape::Oval,
        THT_SHAPE_OCT | THT_SHAPE_H_CHAMFER | THT_SHAPE_V_CHAMFER => PadShape::ChamferedRect,
        THT_SHAPE_SQUARE | THT_SHAPE_H_RECT | THT_SHAPE_V_RECT => PadShape::Rectangle,
        _ => PadShape::Circle,
    }
}

fn point_on_circle(center: V2, radius: i32, radians: f64) -> V2 {
    let radius = f64::from(radius);
    V2::new(center.x.wrapping_add((radians.cos() * radius) as i32), center.y.wrapping_sub((radians.sin() * radius) as i32))
}

fn circle_points(center: V2, radius: i32) -> Vec<V2> {
    (0..=24).map(|step| point_on_circle(center, radius, f64::from(step) / 24.0 * 2.0 * std::f64::consts::PI)).collect()
}

fn arc_points(center: V2, radius: i32, start_deg: f64, end_deg: f64) -> Vec<V2> {
    let start = (start_deg * 1000.0) as i32;
    let end = (end_deg * 1000.0) as i32;
    let end = if end <= start { end.wrapping_add(360_000) } else { end };
    let at = |millidegrees: i32| point_on_circle(center, radius, f64::from(millidegrees) / 1000.0 * std::f64::consts::PI / 180.0);
    (start..=end).step_by(15_000).chain([end]).map(at).collect()
}

fn stroked(kind: ShapeType, layer: PcbLayerId, width: i32) -> Shape {
    let mut shape = Shape::new(kind);
    shape.set_layer(layer);
    shape.base.stroke.width = width;
    shape
}

impl<'a> Builder<'a> {
    fn new(file: &'a FileData, data: &'a BoardData, is_macro: bool) -> Builder<'a> {
        Builder {
            version: file.version,
            data,
            is_macro,
            board: Board::default(),
            footprints: Vec::new(),
            outline_segments: Vec::new(),
            ground_plane_net: None,
            group_members: BTreeMap::new(),
        }
    }

    fn map_layer(&self, layer: u8) -> PcbLayerId {
        let is_current = self.version >= 4;
        let is_flipped = self.version < 3;
        match layer {
            parser::LAYER_C1 if is_flipped => B_CU,
            parser::LAYER_S1 => F_SILKS,
            parser::LAYER_C2 if !is_flipped => B_CU,
            parser::LAYER_S2 => B_SILKS,
            parser::LAYER_I1 => if is_current { IN1_CU } else { B_CU },
            parser::LAYER_I2 => if is_current { IN2_CU } else { F_SILKS },
            parser::LAYER_O => EDGE_CUTS,
            _ => F_CU,
        }
    }

    fn to_coord(&self, value: f32) -> i32 {
        let nanometres = f64::from(value) * if self.version >= 6 { 100.0 } else { 10_000.0 };
        let limit = f64::from(mm_to_iu(500.0));
        ki_round(nanometres.clamp(-limit, limit))
    }

    fn to_pos(&self, x: f32, y: f32) -> V2 {
        V2::new(self.to_coord(x), self.to_coord(-y))
    }

    fn to_positions(&self, points: &[Point]) -> Vec<V2> {
        points.iter().map(|point| self.to_pos(point.x, point.y)).collect()
    }

    fn stroke_width(&self, object: &Object) -> i32 {
        self.to_coord(object.line_width as f32)
    }

    fn board_size(&self) -> V2 {
        V2::new(self.to_coord(self.data.size_x as f32), self.to_coord(self.data.size_y as f32))
    }

    fn ground_plane_layers(&self) -> &'static [(usize, PcbLayerId)] {
        if self.version >= 5 { &[(0, F_CU), (2, B_CU), (4, IN1_CU), (5, IN2_CU)] } else { &[(0, F_CU), (1, B_CU)] }
    }

    fn layer_has_ground_plane(&self, layer: PcbLayerId) -> bool {
        self.ground_plane_layers().iter().any(|&(index, plane)| plane == layer && self.data.ground_plane[index])
    }

    fn resolve_item_net(&self, object: &Object, layer: PcbLayerId) -> Option<i32> {
        let net = self.ground_plane_net.filter(|_| self.layer_has_ground_plane(layer))?;
        let is_pad = matches!(object.kind, ObjectType::ThtPad | ObjectType::SmdPad);
        let has_thermal_relief = self.version >= 5 && is_pad && object.mirror_h;
        (object.clearance == 0 || has_thermal_relief).then_some(net)
    }

    fn note_groups(&mut self, item: Kiid, owned_by_container: bool, object: &Object) {
        for &gid in &object.groups {
            let members = self.group_members.entry(gid).or_default();
            if members.iter().all(|member| member.item != item) {
                members.push(GroupMember { item, owned_by_container });
            }
        }
    }

    fn is_group_owner(&self, container: Container) -> bool {
        self.is_macro || container == Container::Board
    }

    fn add_shape(&mut self, container: Container, shape: Shape, object: &Object) {
        self.note_groups(shape.uuid, self.is_group_owner(container), object);
        let drawing = Drawing::Shape(shape);
        match container {
            Container::Board => self.board.drawings.push(drawing),
            Container::Footprint(index) => self.footprints[index].drawings.push(drawing),
        }
    }

    fn add_ground_plane(&mut self) {
        let layers: Vec<PcbLayerId> = self.ground_plane_layers().iter().filter(|&&(index, _)| self.data.ground_plane[index]).map(|&(_, layer)| layer).collect();
        if layers.is_empty() {
            return;
        }
        self.board.nets.push(GND_PLANE.to_owned());
        let net = self.board.nets.len() as i32 - 1;
        self.ground_plane_net = Some(net);
        let V2 { x: w, y: h } = self.board_size();
        let mut outline = LineChain::default();
        for corner in [V2::ZERO, V2::new(w, 0), V2::new(w, h), V2::new(0, h)] {
            outline.append(corner);
        }
        outline.set_closed(true);
        let mut zone = Zone::new();
        zone.set_layer_set(Lset::of(&layers));
        zone.name = GND_PLANE.to_owned();
        zone.clearance = mm_to_iu(0.3);
        zone.island_removal_mode = IslandRemovalMode::Never;
        zone.net = net;
        zone.outline = vec![outline];
        self.board.zones.push(zone.into());
    }

    fn create_component(&self, object: &Object) -> Footprint {
        let mut footprint = Footprint::new();
        let is_stroke_text = object.kind == ObjectType::StrokeText;
        if is_stroke_text && !object.text.is_empty() {
            set_field(&mut footprint, FieldId::Reference, convert_string(&object.text));
        } else {
            set_field(&mut footprint, FieldId::Reference, format!("U{}", object.component_id));
            for field in &mut footprint.fields {
                field.text.base.visible = false;
            }
        }
        if let Some(component) = object.component.as_ref().filter(|_| is_stroke_text) {
            if !component.comment.is_empty() {
                let comment = convert_string(&component.comment);
                set_field(&mut footprint, FieldId::Description, comment.clone());
                set_field(&mut footprint, FieldId::Value, comment);
            } else if !object.identifier.is_empty() {
                set_field(&mut footprint, FieldId::Value, convert_string(&object.identifier));
            }
            if !component.package.is_empty() {
                footprint.lib_description = convert_string(&component.package);
            }
            footprint.set_orientation(EdaAngle(component.rotation));
        }
        footprint.layer = if [B_CU, B_SILKS].contains(&self.map_layer(object.layer)) { B_CU } else { F_CU };
        footprint
    }

    fn create_components(&mut self) -> HashMap<u16, usize> {
        let mut components = HashMap::new();
        let data = self.data;
        let described = data.objects.iter().filter(|object| object.component.is_some());
        for object in described.filter(|object| object.component_id > 0) {
            self.component_container(object, &mut components);
        }
        components
    }

    fn component_container(&mut self, object: &Object, components: &mut HashMap<u16, usize>) -> Container {
        if object.component_id == 0 {
            return Container::Board;
        }
        let index = *components.entry(object.component_id).or_insert_with(|| {
            let footprint = self.create_component(object);
            self.footprints.push(footprint);
            self.footprints.len() - 1
        });
        Container::Footprint(index)
    }

    fn process(&mut self, container: Container, object: &Object) {
        match object.kind {
            ObjectType::ThtPad | ObjectType::SmdPad => self.process_pad(container, object),
            ObjectType::Segment => self.process_segment(container, object),
            ObjectType::Line => self.process_line(container, object),
            ObjectType::Poly => self.process_poly(container, object),
            ObjectType::Circle => self.process_circle(container, object),
            ObjectType::OutlineText | ObjectType::StrokeText => self.process_text(container, object),
        }
    }

    fn process_pad(&mut self, container: Container, object: &Object) {
        let (index, is_standalone) = match container {
            Container::Footprint(index) => (index, false),
            Container::Board => {
                let mut footprint = Footprint::new();
                set_field(&mut footprint, FieldId::Reference, format!("PAD{}", self.footprints.len()));
                for field in footprint.fields.iter_mut().filter(|field| field.id == FieldId::Reference) {
                    field.text.base.visible = false;
                }
                self.footprints.push(footprint);
                (self.footprints.len() - 1, true)
            }
        };
        let layer = self.map_layer(object.layer);
        let points = self.to_positions(&object.points);
        let mut pad = Pad::new(self.footprints[index].pos, self.board.copper_layer_count);
        pad.pos = self.to_pos(object.x, object.y);
        let is_through_hole = object.kind == ObjectType::ThtPad;
        let is_plated = is_through_hole && (object.plated || (self.version <= 3 && object.layer == parser::LAYER_I1));
        if is_through_hole {
            self.shape_tht_pad(&mut pad, object, layer, is_plated);
        } else {
            self.shape_smd_pad(&mut pad, object, layer);
        }
        if is_standalone && !is_plated && layer.is_back() {
            self.footprints[index].layer = B_CU;
        }
        pad.set_orientation(self.footprints[index].orient);
        let center = pad.pos;
        pad.rotate(center, -pad_angle(object, &points));
        if !object.soldermask {
            pad.padstack.front_mask = Some(false);
            pad.padstack.back_mask = Some(false);
        }
        self.set_plane_connection(&mut pad, object);
        if let Some(net) = self.resolve_item_net(object, self.pad_net_layer(object, layer)) {
            pad.net = net;
        }
        let footprint = &mut self.footprints[index];
        pad.number = (footprint.pads.len() + 1).to_string();
        let pad_id = pad.uuid;
        if is_standalone {
            for field in &mut footprint.fields {
                field.text.base.pos = pad.pos;
            }
        }
        footprint.pads.push(pad);
        if is_standalone {
            let footprint_id = footprint.uuid;
            self.note_groups(footprint_id, true, object);
        } else {
            self.note_groups(pad_id, self.is_group_owner(container), object);
        }
    }

    fn shape_tht_pad(&self, pad: &mut Pad, object: &Object, layer: PcbLayerId, is_plated: bool) {
        let outer = self.to_coord(object.outer * 2.0);
        let drill = self.to_coord(object.inner * 2.0);
        if !is_plated {
            pad.set_attribute(if drill > 0 { PadAttrib::Npth } else { PadAttrib::Smd });
            pad.padstack.layer_set = match layer {
                F_CU => Lset::of(&[F_CU, F_MASK]),
                B_CU => Lset::of(&[B_CU, B_MASK]),
                _ => Lset::of(&[layer]),
            };
        }
        let mut size = V2::new(outer, outer);
        match object.tht_shape {
            THT_SHAPE_H_ROUND | THT_SHAPE_H_CHAMFER | THT_SHAPE_H_RECT => size.x = size.x.wrapping_mul(2),
            THT_SHAPE_V_ROUND | THT_SHAPE_V_CHAMFER | THT_SHAPE_V_RECT => size.y = size.y.wrapping_mul(2),
            _ => {}
        }
        pad.padstack.set_size(size, F_CU);
        pad.padstack.drill.size = V2::new(drill, drill);
        let props = &mut pad.padstack.copper_layer_mut(F_CU).shape;
        props.shape = tht_pad_shape(object.tht_shape);
        if props.shape == PadShape::ChamferedRect {
            props.chamfered_rect_ratio = 0.25;
            props.chamfered_rect_positions = RECT_CHAMFER_ALL;
        }
    }

    fn shape_smd_pad(&self, pad: &mut Pad, object: &Object, layer: PcbLayerId) {
        pad.set_attribute(PadAttrib::Smd);
        pad.padstack.layer_set = match layer {
            F_CU => Lset::of(&[F_CU, F_PASTE, F_MASK]),
            B_CU => Lset::of(&[B_CU, B_PASTE, B_MASK]),
            _ => Lset::of(&[layer]),
        };
        pad.padstack.copper_layer_mut(F_CU).shape.shape = PadShape::Rectangle;
        let width = self.to_coord(object.outer);
        let height = self.to_coord(object.inner);
        pad.padstack.set_size(V2::new(width, if height <= 0 { width } else { height }), F_CU);
        if let Some((x, y)) = mean(object.points.iter().map(|point| (point.x, point.y))) {
            pad.pos = self.to_pos(x, y);
        }
    }

    fn set_plane_connection(&self, pad: &mut Pad, object: &Object) {
        let clearance = (object.clearance > 0).then(|| self.to_coord(object.clearance as f32));
        let copper = pad.padstack.copper_layer_mut(F_CU);
        copper.clearance = clearance;
        copper.thermal_gap = clearance;
        if self.version < 5 || !object.mirror_h {
            copper.zone_connection = Some(ZoneConnection::Full as i32);
            copper.thermal_spoke_angle = Some(ANGLE_90);
            return;
        }
        copper.thermal_spoke_width = Some(object.rotation.wrapping_mul(10_000) / 2);
        let spokes = object.start_angle as u32;
        if spokes == 0 {
            copper.zone_connection = Some(ZoneConnection::None as i32);
            return;
        }
        copper.zone_connection = Some(ZoneConnection::Thermal as i32);
        copper.thermal_spoke_angle = Some(if spokes & 0x5555_5555 != 0 { ANGLE_90 } else { EdaAngle(45.0) });
    }

    fn pad_net_layer(&self, object: &Object, layer: PcbLayerId) -> PcbLayerId {
        if object.kind != ObjectType::ThtPad || !object.plated || self.layer_has_ground_plane(layer) {
            return layer;
        }
        let planes = [(0, F_CU), (2, B_CU), (4, IN1_CU), (5, IN2_CU)];
        planes.into_iter().find(|&(index, _)| self.data.ground_plane[index]).map_or(layer, |(_, plane)| plane)
    }

    fn process_line(&mut self, container: Container, object: &Object) {
        let points = self.to_positions(&object.points);
        if points.len() < 2 {
            return;
        }
        let layer = self.map_layer(object.layer);
        if layer == EDGE_CUTS {
            self.outline_segments.push(points);
            return;
        }
        let width = Some(self.stroke_width(object)).filter(|&width| width > 0).unwrap_or(mm_to_iu(0.25));
        for pair in points.windows(2) {
            let mut shape = stroked(ShapeType::Segment, layer, width);
            shape.base.start = pair[0];
            shape.base.end = pair[1];
            shape.net = self.resolve_item_net(object, layer).unwrap_or(shape.net);
            self.add_shape(container, shape, object);
        }
    }

    fn process_segment(&mut self, container: Container, object: &Object) {
        let layer = self.map_layer(object.layer);
        let start = self.to_pos(object.x, object.y);
        let end = self.to_pos(object.outer, object.inner);
        if layer == EDGE_CUTS {
            self.outline_segments.push(vec![start, end]);
            return;
        }
        if object.line_width == 0 && start == end {
            return;
        }
        let mut shape = stroked(ShapeType::Segment, layer, self.stroke_width(object));
        shape.base.start = start;
        shape.base.end = end;
        self.add_shape(container, shape, object);
    }

    fn process_poly(&mut self, container: Container, object: &Object) {
        let mut points = self.to_positions(&object.points);
        if points.len() < 2 {
            return;
        }
        let layer = self.map_layer(object.layer);
        if layer == EDGE_CUTS {
            points.push(points[0]);
            self.outline_segments.push(points);
            return;
        }
        if points.len() < 3 {
            return;
        }
        let mut outline = LineChain::default();
        for point in points {
            outline.append(point);
        }
        outline.set_closed(true);
        if object.keepout && layer.is_copper() {
            let mut zone = Zone::new();
            zone.set_layer_set(Lset::of(&[layer]));
            zone.is_rule_area = true;
            zone.do_not_allow_zone_fills = true;
            zone.do_not_allow_tracks = false;
            zone.do_not_allow_vias = false;
            zone.do_not_allow_pads = false;
            zone.do_not_allow_footprints = false;
            zone.outline = vec![outline];
            self.note_groups(zone.uuid, self.is_group_owner(container), object);
            match container {
                Container::Board => self.board.zones.push(zone.into()),
                Container::Footprint(index) => self.footprints[index].zones.insert(0, zone),
            }
            return;
        }
        let width = Some(self.stroke_width(object)).filter(|&width| width >= 0).unwrap_or(mm_to_iu(0.25));
        let mut shape = stroked(ShapeType::Poly, layer, width);
        shape.base.fill = FillType::FilledShape;
        shape.base.poly = vec![vec![outline]];
        shape.net = self.resolve_item_net(object, layer).unwrap_or(shape.net);
        self.add_shape(container, shape, object);
    }

    fn circle_angles(&self, object: &Object) -> Option<(f64, f64)> {
        if self.version < 3 {
            return None;
        }
        let (mut start, mut end) = (f64::from(object.start_angle), f64::from(object.line_width));
        if self.version >= 6 && (start.abs() > 1000.0 || end.abs() > 1000.0) {
            start /= 1000.0;
            end /= 1000.0;
        }
        (start != end && end - start < 360.0).then_some((start, end))
    }

    fn process_circle(&mut self, container: Container, object: &Object) {
        let layer = self.map_layer(object.layer);
        let center = self.to_pos(object.x, object.y);
        let radius = self.to_coord((object.outer + object.inner) / 2.0);
        let angles = self.circle_angles(object);
        if layer == EDGE_CUTS {
            self.outline_segments.push(match angles {
                None => circle_points(center, radius),
                Some((start, end)) => arc_points(center, radius, start, end),
            });
            return;
        }
        let width = Some(self.to_coord(object.outer - object.inner)).filter(|&width| width > 0).unwrap_or(mm_to_iu(0.25));
        let mut shape = stroked(ShapeType::Circle, layer, width);
        if let Some((start, end)) = angles {
            shape.base.shape = ShapeType::Arc;
            shape.base.arc_center = center;
            shape.base.start = point_on_circle(center, radius, start * std::f64::consts::PI / 180.0);
            let end = if end < start { end + 360.0 } else { end };
            shape.base.set_arc_angle_and_end(EdaAngle(start - end), true);
        } else {
            shape.base.start = center;
            shape.base.end = V2::new(center.x.wrapping_add(radius), center.y);
        }
        shape.net = self.resolve_item_net(object, layer).unwrap_or(shape.net);
        self.add_shape(container, shape, object);
    }

    fn text_children_center(&self, object: &Object) -> V2 {
        let ends = object.text_children.iter().flat_map(|child| match child.kind {
            ObjectType::Line => child.points.iter().map(|point| (point.x, point.y)).collect(),
            ObjectType::Segment => vec![(child.x, child.y), (child.outer, child.inner)],
            _ => Vec::new(),
        });
        mean(ends).map_or(V2::ZERO, |(x, y)| self.to_pos(x, y))
    }

    fn size_text(&self, text: &mut Text, object: &Object) {
        let three_quarters = |size: i32| (f64::from(size) * 0.75) as i32;
        let base = &mut text.base;
        if object.kind == ObjectType::StrokeText {
            let height = Some(three_quarters(self.to_coord(object.outer))).filter(|&height| height > 0).unwrap_or(mm_to_iu(1.0));
            let width_scale = 0.8 + 0.2 * f64::from(object.line_width);
            base.set_text_size(V2::new((f64::from(height) * width_scale) as i32, height));
            let thickness = (f64::from(height) * (0.06 + 0.05 * f64::from(object.inner))) as i32;
            base.stroke_width = if thickness <= 0 { (height / 8).max(1) } else { thickness };
        } else {
            let normalized = object.line_width.wrapping_abs().wrapping_mul(100) / 133;
            let height = three_quarters(self.to_coord(normalized as f32));
            if object.line_width < 0 {
                base.v_align = VAlign::Top;
            }
            base.set_text_size(V2::new(height, height));
            base.stroke_width = height / 8;
        }
    }

    fn process_text(&mut self, container: Container, object: &Object) {
        let layer = self.map_layer(object.layer);
        if layer == EDGE_CUTS {
            return;
        }
        let owner = match container {
            Container::Board => None,
            Container::Footprint(index) => Some(index),
        };
        let field = match object.tht_shape {
            TEXT_IS_REFERENCE => Some(FieldId::Reference),
            TEXT_IS_VALUE => Some(FieldId::Value),
            _ => None,
        };
        let field = field.filter(|_| object.component_id > 0 && object.kind == ObjectType::StrokeText);
        let field = owner.zip(field);
        let mut text = match field {
            Some((index, id)) => self.footprints[index].field(id).text.clone(),
            None if object.text.is_empty() => return,
            None => {
                let mut text = Text::new_on_board();
                text.base.set_text_angle(owner.map_or(ANGLE_0, |index| self.footprints[index].orient.normalized()));
                text
            }
        };
        text.layer = layer;
        text.base.text = convert_string(&object.text);
        text.base.h_align = HAlign::Left;
        text.base.v_align = VAlign::Bottom;
        text.base.keep_upright = false;
        text.base.visible = object.component_id == 0 || object.filled;
        self.size_text(&mut text, object);
        text.base.pos = self.to_pos(object.x, object.y);
        text.base.pos = if object.text_children.is_empty() {
            pcb_text_bbox(&self.board, owner.map(|index| &self.footprints[index]), &text).centre()
        } else {
            self.text_children_center(object)
        };
        text.base.v_align = VAlign::Center;
        text.base.h_align = HAlign::Center;
        let center = text.base.pos;
        let rotation = if self.version == 4 { object.start_angle.wrapping_mul(90) } else { object.rotation };
        let is_mirrored = object.mirror_h != object.mirror_v;
        text.base.mirrored |= is_mirrored;
        if object.mirror_v {
            text.rotate(center, ANGLE_180);
        }
        text.rotate(center, EdaAngle(f64::from(if is_mirrored { rotation } else { rotation.wrapping_neg() })));
        self.note_groups(text.uuid, self.is_group_owner(container), object);
        match (field, owner) {
            (Some((index, id)), _) => {
                for field in self.footprints[index].fields.iter_mut().filter(|field| field.id == id) {
                    field.text = text.clone();
                }
            }
            (None, Some(index)) => self.footprints[index].drawings.push(Drawing::Text(Box::new(text))),
            (None, None) => self.board.drawings.push(Drawing::Text(Box::new(text))),
        }
    }

    fn resolve_groups(&mut self) -> Vec<Group> {
        let new_group = || Group { name: String::new(), uuid: Kiid::random(), locked: false, lib_id: None, members: Vec::new() };
        let mut groups: BTreeMap<u32, Group> = self.group_members.keys().map(|&gid| (gid, new_group())).collect();
        let mut by_size: Vec<(usize, u32)> = self.group_members.iter().map(|(&gid, members)| (members.len(), gid)).collect();
        by_size.sort_unstable();
        let mut parents: HashMap<Kiid, u32> = HashMap::new();
        for (_, gid) in by_size {
            for member in &self.group_members[&gid] {
                let added = match parents.get(&member.item) {
                    Some(&parent) if parent == gid => continue,
                    Some(parent) => groups[parent].uuid,
                    None if member.owned_by_container => member.item,
                    None => continue,
                };
                if let Some(previous) = parents.insert(added, gid).and_then(|previous| groups.get_mut(&previous)) {
                    previous.members.retain(|&item| item != added);
                }
                if let Some(group) = groups.get_mut(&gid) {
                    group.members.push(added);
                }
            }
        }
        groups.into_values().collect()
    }

    fn hull_box(&self, footprint: &Footprint) -> Option<Box2I> {
        bounding_hull(&self.board, footprint).map(|hull| hull.bbox(0))
    }

    fn anchor_footprints(&mut self) {
        for index in 0..self.footprints.len() {
            let Some(anchor) = self.hull_box(&self.footprints[index]).map(|hull| hull.centre()) else { continue };
            let footprint = &mut self.footprints[index];
            move_footprint(footprint, anchor - footprint.pos);
            let shift = rotate_point(rotate_point(-anchor, footprint.orient), -footprint.orient);
            move_footprint(footprint, shift);
            footprint.pos = anchor;
        }
    }

    fn center_on_page(&mut self) {
        let bbox = compute_bounding_box(&self.board, &BoardVisibility::default(), true, false);
        if bbox.width() <= 0 || bbox.height() <= 0 {
            return;
        }
        let page = V2::new(mils_to_iu(self.board.page.width_mils), mils_to_iu(self.board.page.height_mils));
        let offset = V2::new(page.x / 2, page.y / 2) - bbox.centre();
        for footprint in &mut self.footprints {
            move_footprint(footprint, offset);
        }
        for zone in &mut self.board.zones {
            move_zone(zone, offset);
        }
        for drawing in self.board.drawings.iter_mut() {
            move_drawing(drawing, offset);
        }
    }
}

pub fn create_board(file: &FileData, index: usize) -> Board {
    let data = &file.boards[index];
    let mut builder = Builder::new(file, data, false);
    let has_inner_layers = data.objects.iter().any(|object| [parser::LAYER_I1, parser::LAYER_I2].contains(&object.layer));
    builder.board.set_copper_layer_count(if has_inner_layers || data.is_multilayer { 4 } else { 2 });
    builder.add_ground_plane();
    let mut components = builder.create_components();
    for object in &data.objects {
        let container = builder.component_container(object, &mut components);
        builder.process(container, object);
    }
    builder.board.groups = builder.resolve_groups();
    builder.anchor_footprints();
    let chains = std::mem::take(&mut builder.outline_segments);
    for (start, end) in build_outline(chains, builder.board_size()) {
        let mut shape = stroked(ShapeType::Segment, EDGE_CUTS, mm_to_iu(0.1));
        shape.base.start = start;
        shape.base.end = end;
        builder.board.drawings.push(Drawing::Shape(shape));
    }
    builder.center_on_page();
    let Builder { mut board, mut footprints, .. } = builder;
    for footprint in &mut footprints {
        footprint.pads.reverse();
        footprint.drawings.reverse();
    }
    board.drawings.reverse();
    board.footprints = footprints.into_iter().rev().map(Into::into).collect();
    board
}

pub fn create_footprint(file: &FileData, name: &str) -> Footprint {
    let data = &file.boards[0];
    let mut builder = Builder::new(file, data, true);
    let mut footprint = Footprint::new();
    footprint.fpid.item = name.to_owned();
    set_field(&mut footprint, FieldId::Reference, "REF**".to_owned());
    set_field(&mut footprint, FieldId::Value, name.to_owned());
    builder.footprints.push(footprint);
    for object in &data.objects {
        builder.process(Container::Footprint(0), object);
    }
    let mut groups = builder.resolve_groups();
    groups.reverse();
    let mut footprint = builder.footprints.remove(0);
    footprint.groups = groups;
    footprint.pads.reverse();
    footprint.drawings.reverse();
    auto_position_fields(&builder.board, &mut footprint);
    if let Some(mut courtyard) = builder.hull_box(&footprint) {
        courtyard.inflate_by(mm_to_iu(0.25));
        let mut shape = stroked(ShapeType::Rectangle, F_CRTYD, mm_to_iu(0.05));
        shape.base.start = courtyard.position();
        shape.base.end = courtyard.end();
        footprint.drawings.push(Drawing::Shape(shape));
    }
    footprint
}
