// Port of KiCad 11.0.0-rc1 pcbnew/pcb_io/autotrax/pcb_io_autotrax.cpp: mapLayer, reportGaps, getNet, emitTrack, emitArc,
// emitVia, emitPad, emitFill, applyText, emitText, buildComponent, assignNets and buildBoard.

use std::collections::{BTreeSet, HashMap};
use std::f64::consts::PI;

use crate::geom::box2::Box2D;
use crate::geom::{V2, V2D};
use crate::import::common::board::set_layer_name;
use crate::import::common::wx_log::WxLog;
use crate::kiid::Kiid;
use crate::pcb::board::Board;
use crate::pcb::board_connected_item::ORPHANED;
use crate::pcb::footprint::Footprint;
use crate::pcb::item::Drawing;
use crate::pcb::layer::*;
use crate::pcb::pad::{Pad, PadAttrib};
use crate::pcb::padstack::PadShape;
use crate::pcb::polyline::LineChain;
use crate::pcb::shape::{FillType, Shape, ShapeType};
use crate::pcb::text::{FieldId, Text};
use crate::pcb::track::{BoardTrack, Track, Via, ViaType};
use crate::pcb::trigo::EdaAngle;
use crate::pcb::units::ki_round;
use crate::pcb::zone::Zone;

use super::parser::{self, BoardData, Component, NetNode, Primitives};

const RECT_CHAMFER_ALL: i32 = 15;

struct Builder<'a> {
    board: Board,
    log: &'a mut WxLog,
    max_y: i32,
    keepout_layer: PcbLayerId,
    target_pads: usize,
    off_layer_pads: usize,
    plane_pads: usize,
    unmapped_items: usize,
    footprints_by_ref: HashMap<String, Vec<usize>>,
}

struct ArcSpan {
    start_deg: f64,
    delta_deg: f64,
}

fn to_iu(mils: f64) -> i32 {
    ki_round(mils * 25400.0)
}

fn span_box(x1: f64, y1: f64, x2: f64, y2: f64) -> Box2D {
    let mut span = Box2D::default();
    span.merge_point(V2D::new(x1, y1));
    span.merge_point(V2D::new(x2, y2));
    span
}

fn contains(outer: &Box2D, inner: &Box2D) -> bool {
    let holds = |point: V2D| {
        let (x, y) = (point.x - outer.position().x, point.y - outer.position().y);
        x >= 0.0 && y >= 0.0 && x <= outer.size().x && y <= outer.size().y
    };
    holds(inner.position()) && holds(inner.end())
}

fn arc_spans_from_segments(segments: i32) -> Vec<ArcSpan> {
    if segments <= 0 || segments >= 15 {
        return vec![ArcSpan { start_deg: 0.0, delta_deg: 360.0 }];
    }
    let is_set = |quadrant: i32| (segments >> ((quadrant + 4) % 4)) & 1 == 1;
    let mut spans = Vec::new();
    for quadrant in 0..4 {
        if !is_set(quadrant) || is_set(quadrant - 1) {
            continue;
        }
        let mut length = 1;
        while is_set(quadrant + length) {
            length += 1;
        }
        spans.push(ArcSpan { start_deg: 90.0 * f64::from(quadrant), delta_deg: 90.0 * f64::from(length) });
    }
    spans
}

fn point_on(arc: &parser::Arc, deg: f64) -> V2D {
    let rad = deg * PI / 180.0;
    V2D::new(arc.center_x + arc.radius * rad.cos(), arc.center_y + arc.radius * rad.sin())
}

fn arc_box(arc: &parser::Arc) -> Box2D {
    let mut out = Box2D::default();
    for span in arc_spans_from_segments(arc.segments) {
        let mut deg = span.start_deg;
        while deg <= span.start_deg + span.delta_deg {
            out.merge_point(point_on(arc, deg));
            deg += 90.0;
        }
    }
    out
}

fn field_text(footprint: &mut Footprint, id: FieldId) -> &mut Text {
    let field = footprint.fields.iter_mut().find(|field| field.id == id);
    &mut field.expect("a new footprint has its mandatory fields").text
}

fn pad_shape(pad: &parser::Pad) -> PadShape {
    match pad.shape {
        2 => PadShape::Rectangle,
        3 => PadShape::ChamferedRect,
        4 => PadShape::RoundRect,
        _ if pad.x_size == pad.y_size => PadShape::Circle,
        _ => PadShape::Oval,
    }
}

impl Builder<'_> {
    fn to_board(&self, x: f64, y: f64) -> V2 {
        V2::new(to_iu(x), self.max_y.wrapping_sub(to_iu(y)))
    }

    fn map_layer(&self, layer: i32, in_footprint: bool) -> Option<PcbLayerId> {
        let inner = |index: i32| PcbLayerId(IN1_CU.0 + 2 * index);
        Some(match layer {
            parser::LAYER_TOP_COPPER | parser::LAYER_MULTI => F_CU,
            parser::LAYER_MID1 => inner(0),
            parser::LAYER_MID2 => inner(1),
            parser::LAYER_MID3 => inner(2),
            parser::LAYER_MID4 => inner(3),
            parser::LAYER_BOTTOM_COPPER => B_CU,
            parser::LAYER_TOP_SILK => F_SILKS,
            parser::LAYER_BOTTOM_SILK => B_SILKS,
            parser::LAYER_GND_PLANE => inner(4),
            parser::LAYER_POWER_PLANE => inner(5),
            parser::LAYER_BOARD => EDGE_CUTS,
            parser::LAYER_KEEPOUT if in_footprint => USER_1,
            parser::LAYER_KEEPOUT => self.keepout_layer,
            _ => return None,
        })
    }

    fn mapped_layer(&mut self, layer: i32, in_footprint: bool) -> Option<PcbLayerId> {
        let mapped = self.map_layer(layer, in_footprint);
        self.unmapped_items += usize::from(mapped.is_none());
        mapped
    }

    fn report_gaps(&mut self) {
        let gaps = [
            (self.target_pads, "pad(s) with a target shape were skipped."),
            (self.off_layer_pads, "pad(s) on unsupported layers were skipped."),
            (self.plane_pads, "pad(s) ask for a ground or power plane connection, which is not imported."),
            (self.unmapped_items, "item(s) on a layer with no KiCad equivalent were skipped."),
        ];
        for (count, message) in gaps {
            if count > 0 {
                self.log.warning(&format!("Autotrax import: {count} {message}"));
            }
        }
    }

    fn get_net(&mut self, net_name: &str) -> i32 {
        self.board.find_net_by_name(net_name).unwrap_or_else(|| {
            self.board.nets.push(net_name.to_owned());
            self.board.nets.len() as i32 - 1
        })
    }

    fn add_shape(&mut self, shape: Shape, footprint: Option<&mut Footprint>) {
        match footprint {
            Some(footprint) => footprint.drawings.insert(0, Drawing::Shape(shape)),
            None => self.board.drawings.push(Drawing::Shape(shape)),
        }
    }

    fn emit_track(&mut self, track: &parser::Track, footprint: Option<&mut Footprint>) {
        let Some(layer) = self.mapped_layer(track.layer, footprint.is_some()) else { return };
        let start = self.to_board(track.x1, track.y1);
        let end = self.to_board(track.x2, track.y2);
        let width = to_iu(track.width).max(1);
        if layer.is_copper() && footprint.is_none() {
            self.board.tracks.push(BoardTrack::Track(Track {
                start,
                mid: None,
                end,
                width,
                layer,
                has_solder_mask: false,
                local_solder_mask_margin: None,
                net: ORPHANED,
                locked: false,
                uuid: Kiid::random(),
            }));
            return;
        }
        let mut shape = Shape::new(ShapeType::Segment);
        shape.set_layer(layer);
        shape.base.start = start;
        shape.base.end = end;
        shape.base.stroke.width = width;
        self.add_shape(shape, footprint);
    }

    fn emit_arc(&mut self, arc: &parser::Arc, mut footprint: Option<&mut Footprint>) {
        let Some(layer) = self.mapped_layer(arc.layer, footprint.is_some()) else { return };
        let radius = to_iu(arc.radius);
        let center = self.to_board(arc.center_x, arc.center_y);
        for span in arc_spans_from_segments(arc.segments) {
            let mut shape = Shape::new(ShapeType::Segment);
            shape.set_layer(layer);
            shape.base.stroke.width = to_iu(arc.width).max(1);
            if span.delta_deg >= 360.0 {
                shape.base.shape = ShapeType::Circle;
                shape.base.start = center;
                shape.base.end = V2::new(center.x.wrapping_add(radius), center.y);
            } else {
                let point_at = |deg: f64| {
                    let point = point_on(arc, deg);
                    self.to_board(point.x, point.y)
                };
                shape.base.shape = ShapeType::Arc;
                shape.base.set_arc_geometry(
                    point_at(span.start_deg),
                    point_at(span.start_deg + span.delta_deg / 2.0),
                    point_at(span.start_deg + span.delta_deg),
                );
            }
            self.add_shape(shape, footprint.as_deref_mut());
        }
    }

    fn emit_via(&mut self, via: &parser::Via, footprint: Option<&mut Footprint>) {
        if footprint.is_some() {
            let pad = parser::Pad {
                x: via.x,
                y: via.y,
                x_size: via.diameter,
                y_size: via.diameter,
                shape: 1,
                drill: via.drill,
                plane_flags: 0,
                layer: parser::LAYER_MULTI,
                name: String::new(),
            };
            self.emit_pad(&pad, footprint);
            return;
        }
        let drill = to_iu(via.drill).max(1);
        let diameter = to_iu(via.diameter).max(drill.wrapping_add(2));
        let mut item = Via::new();
        item.pos = self.to_board(via.x, via.y);
        item.padstack.drill.size = V2::new(drill, drill);
        item.padstack.set_size(V2::new(diameter, diameter), F_CU);
        item.via_type = ViaType::Through;
        item.padstack.drill.start = F_CU;
        item.padstack.drill.end = B_CU;
        item.sanitize_layers(self.board.copper_layer_count);
        item.net = ORPHANED;
        self.board.tracks.push(BoardTrack::Via(item));
    }

    fn emit_pad(&mut self, pad: &parser::Pad, footprint: Option<&mut Footprint>) {
        if pad.shape == 5 || pad.shape == 6 {
            self.target_pads += 1;
            return;
        }
        self.plane_pads += usize::from(pad.plane_flags > 1);
        if ![parser::LAYER_TOP_COPPER, parser::LAYER_BOTTOM_COPPER, parser::LAYER_MULTI].contains(&pad.layer) {
            self.off_layer_pads += 1;
            return;
        }
        let pos = self.to_board(pad.x, pad.y);
        let mut item = Pad::new(pos, self.board.copper_layer_count);
        item.number = pad.name.clone();
        item.padstack.set_size(V2::new(to_iu(pad.x_size).max(1), to_iu(pad.y_size).max(1)), F_CU);
        let props = &mut item.padstack.copper_layer_mut(F_CU).shape;
        props.shape = pad_shape(pad);
        if props.shape == PadShape::ChamferedRect {
            props.chamfered_rect_ratio = 0.25;
            props.chamfered_rect_positions = RECT_CHAMFER_ALL;
        }
        let drill = to_iu(pad.drill);
        if drill > 0 {
            item.padstack.drill.size = V2::new(drill, drill);
        } else {
            item.set_attribute(PadAttrib::Smd);
            item.padstack.layer_set = Lset::of(&if pad.layer == parser::LAYER_BOTTOM_COPPER { [B_CU, B_PASTE, B_MASK] } else { [F_CU, F_PASTE, F_MASK] });
        }
        match footprint {
            Some(footprint) => footprint.pads.insert(0, item),
            None => {
                let mut owner = Footprint::new();
                owner.set_position(pos);
                owner.pads.push(item);
                self.board.footprints.push(owner.into());
            }
        }
    }

    fn emit_fill(&mut self, fill: &parser::Fill, footprint: Option<&mut Footprint>) {
        let Some(layer) = self.mapped_layer(fill.layer, footprint.is_some()) else { return };
        let p1 = self.to_board(fill.x1, fill.y1);
        let p2 = self.to_board(fill.x2, fill.y2);
        let min = V2::new(p1.x.min(p2.x), p1.y.min(p2.y));
        let max = V2::new(p1.x.max(p2.x), p1.y.max(p2.y));
        if layer.is_copper() && footprint.is_none() {
            let mut outline = LineChain { closed: true, ..LineChain::default() };
            for corner in [min, V2::new(max.x, min.y), max, V2::new(min.x, max.y)] {
                outline.append(corner);
            }
            let mut zone = Zone::new();
            zone.set_layer_set(Lset::of(&[layer]));
            zone.outline = vec![outline];
            self.board.zones.push(zone.into());
            return;
        }
        let mut shape = Shape::new(ShapeType::Rectangle);
        shape.set_layer(layer);
        shape.base.start = min;
        shape.base.end = max;
        shape.base.fill = FillType::FilledShape;
        shape.base.stroke.width = 0;
        self.add_shape(shape, footprint);
    }

    fn apply_text(&mut self, text: &parser::Text, target: &mut Text, in_footprint: bool) -> bool {
        let Some(layer) = self.mapped_layer(text.layer, in_footprint) else { return false };
        target.layer = layer;
        target.base.pos = self.to_board(text.x, text.y);
        let height = to_iu(text.height).max(1);
        target.base.set_text_size(V2::new(height, height));
        target.base.stroke_width = to_iu(text.width).max(1);
        let angle = 90.0 * f64::from(text.direction);
        target.base.set_text_angle(EdaAngle(if text.mirrored { -angle } else { angle }).normalized());
        target.base.mirrored = text.mirrored;
        target.base.keep_upright = false;
        true
    }

    fn emit_text(&mut self, text: &parser::Text, footprint: Option<&mut Footprint>) {
        let mut target = footprint.as_ref().map_or_else(Text::new_on_board, |footprint| Text::new_in_footprint(footprint.pos, footprint.layer));
        target.base.text = text.text.clone();
        if !self.apply_text(text, &mut target, footprint.is_some()) {
            return;
        }
        let drawing = Drawing::Text(Box::new(target));
        match footprint {
            Some(footprint) => footprint.drawings.insert(0, drawing),
            None => self.board.drawings.push(drawing),
        }
    }

    fn emit_items(&mut self, items: &Primitives, mut footprint: Option<&mut Footprint>) {
        for track in &items.tracks {
            self.emit_track(track, footprint.as_deref_mut());
        }
        for arc in &items.arcs {
            self.emit_arc(arc, footprint.as_deref_mut());
        }
        for via in &items.vias {
            self.emit_via(via, footprint.as_deref_mut());
        }
        for pad in &items.pads {
            self.emit_pad(pad, footprint.as_deref_mut());
        }
        for fill in &items.fills {
            self.emit_fill(fill, footprint.as_deref_mut());
        }
        for text in &items.texts {
            self.emit_text(text, footprint.as_deref_mut());
        }
    }

    fn build_component(&mut self, component: &Component) {
        let mut footprint = Footprint::new();
        footprint.set_position(self.to_board(component.x, component.y));
        if !component.refdes.is_empty() {
            field_text(&mut footprint, FieldId::Reference).base.text = component.refdes.clone();
        }
        if !component.value.is_empty() {
            field_text(&mut footprint, FieldId::Value).base.text = component.value.clone();
        }
        if !component.name.is_empty() {
            footprint.fpid.item = component.name.clone();
        }
        for (id, label, visible) in [
            (FieldId::Reference, &component.refdes_text, component.refdes_visible),
            (FieldId::Value, &component.value_text, component.value_visible),
        ] {
            let target = field_text(&mut footprint, id);
            let placed = label.as_ref().is_none_or(|label| self.apply_text(label, target, true));
            target.base.visible = visible && placed;
        }
        self.emit_items(&component.items, Some(&mut footprint));
        self.footprints_by_ref.entry(component.refdes.clone()).or_default().push(self.board.footprints.len());
        self.board.footprints.push(footprint.into());
    }

    fn assign_nets(&mut self, nodes: &[NetNode]) {
        for NetNode { net_name, node } in nodes {
            let net = self.get_net(net_name);
            let mut owners = BTreeSet::new();
            let mut pads = Vec::new();
            for (dash, _) in node.match_indices('-') {
                let pad_name = &node[dash + 1..];
                if pad_name.is_empty() {
                    continue;
                }
                for &owner in self.footprints_by_ref.get(&node[..dash]).into_iter().flatten() {
                    for (index, _) in self.board.footprints[owner].pads.iter().enumerate().filter(|(_, pad)| pad.number == pad_name) {
                        pads.push((owner, index));
                        owners.insert(owner);
                    }
                }
            }
            match owners.len() {
                0 => self.log.warning(&format!("Autotrax import: net '{net_name}' node '{node}' matches no pad.")),
                1 => {
                    for (owner, index) in pads {
                        self.board.footprints[owner].pads[index].net = net;
                    }
                }
                _ => self.log.warning(&format!("Autotrax import: net '{net_name}' node '{node}' matches pads in more than one footprint and was not connected.")),
            }
        }
    }
}

#[derive(Default)]
struct Survey {
    inner_needed: i32,
    max_y_mils: f64,
    board_layer_used: bool,
    free_keepout_used: bool,
    component_keepout_used: bool,
    keepout_box: Box2D,
    drilled_box: Box2D,
}

impl Survey {
    fn note_layer(&mut self, layer: i32, free: bool) {
        let inner = match layer {
            parser::LAYER_MID1 => 1,
            parser::LAYER_MID2 => 2,
            parser::LAYER_MID3 => 3,
            parser::LAYER_MID4 => 4,
            parser::LAYER_GND_PLANE => 5,
            parser::LAYER_POWER_PLANE => 6,
            _ => 0,
        };
        self.inner_needed = self.inner_needed.max(inner);
        self.board_layer_used |= layer == parser::LAYER_BOARD;
        self.free_keepout_used |= free && layer == parser::LAYER_KEEPOUT;
        self.component_keepout_used |= !free && layer == parser::LAYER_KEEPOUT;
    }

    fn note_outline(&mut self, layer: i32, free: bool, outline: &Box2D) {
        self.note_layer(layer, free);
        if free && layer == parser::LAYER_KEEPOUT {
            self.keepout_box.merge(outline);
        }
    }

    fn note_text(&mut self, text: &parser::Text, free: bool) {
        self.note_layer(text.layer, free);
        self.max_y_mils = self.max_y_mils.max(text.y);
    }

    fn scan(&mut self, items: &Primitives, free: bool) {
        for t in &items.tracks {
            self.note_outline(t.layer, free, &span_box(t.x1, t.y1, t.x2, t.y2));
            self.max_y_mils = self.max_y_mils.max(t.y1).max(t.y2);
        }
        for a in &items.arcs {
            self.note_outline(a.layer, free, &arc_box(a));
            self.max_y_mils = self.max_y_mils.max(a.center_y + a.radius);
        }
        for (x, y) in items.vias.iter().map(|v| (v.x, v.y)).chain(items.pads.iter().map(|p| (p.x, p.y))) {
            self.drilled_box.merge_point(V2D::new(x, y));
            self.max_y_mils = self.max_y_mils.max(y);
        }
        for f in &items.fills {
            self.note_outline(f.layer, free, &span_box(f.x1, f.y1, f.x2, f.y2));
            self.max_y_mils = self.max_y_mils.max(f.y1).max(f.y2);
        }
        for text in &items.texts {
            self.note_text(text, free);
        }
    }
}

pub fn build_board(data: &BoardData, log: &mut WxLog) -> Board {
    let mut survey = Survey::default();
    survey.scan(&data.items, true);
    for component in &data.components {
        survey.scan(&component.items, false);
        for label in [&component.refdes_text, &component.value_text].into_iter().flatten() {
            survey.note_text(label, false);
        }
    }
    let mut board = Board::default();
    let copper_layers = 2 + survey.inner_needed;
    if board.copper_layer_count < copper_layers {
        board.set_copper_layer_count(copper_layers);
    }
    let keepout_is_edge = survey.keepout_box.is_valid() && !survey.board_layer_used && (!survey.drilled_box.is_valid() || contains(&survey.keepout_box, &survey.drilled_box));
    if keepout_is_edge {
        log.message("Autotrax import: keepout layer used as the board outline.");
    }
    if survey.component_keepout_used || (survey.free_keepout_used && !keepout_is_edge) {
        let mut enabled = board.enabled_layers;
        enabled.set(USER_1);
        board.set_enabled_layers(enabled);
        set_layer_name(&mut board, USER_1, "Keepout");
    }
    let mut builder = Builder {
        board,
        log,
        max_y: to_iu(survey.max_y_mils),
        keepout_layer: if keepout_is_edge { EDGE_CUTS } else { USER_1 },
        target_pads: 0,
        off_layer_pads: 0,
        plane_pads: 0,
        unmapped_items: 0,
        footprints_by_ref: HashMap::new(),
    };
    builder.emit_items(&data.items, None);
    for component in &data.components {
        builder.build_component(component);
    }
    builder.assign_nets(&data.net_nodes);
    builder.report_gaps();
    builder.board
}
