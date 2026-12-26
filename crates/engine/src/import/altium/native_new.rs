use std::collections::BTreeMap;
use std::io::Write;
use std::path::Path;

use ecad_format::pcb::{self as ap, Common, PcbDoc, NO_INDEX};
use ecad_format::pcb_write::{self as w, ComponentPlacement, NewComponent};

use super::native::{alt, arc_record, point, unique_id, Origin, Writer};
use super::parser_pcb::layer as al;
use crate::geom::V2;
use crate::pcb::board::Board;
use crate::pcb::footprint::Footprint;
use crate::pcb::item::Drawing;
use crate::pcb::layer::*;
use crate::pcb::pad::{Pad, PadAttrib};
use crate::pcb::padstack::PadShape;
use crate::pcb::shape::{FillType, Shape, ShapeType};

#[derive(Debug)]
pub enum SaveNewError {
    Losses(Vec<String>),
    Failed(String),
}

fn altium_layer(layer: PcbLayerId) -> Option<u8> {
    Some(match layer {
        F_CU => al::TOP_LAYER,
        B_CU => al::BOTTOM_LAYER,
        F_SILKS => al::TOP_OVERLAY,
        B_SILKS => al::BOTTOM_OVERLAY,
        F_PASTE => al::TOP_PASTE,
        B_PASTE => al::BOTTOM_PASTE,
        F_MASK => al::TOP_SOLDER,
        B_MASK => al::BOTTOM_SOLDER,
        EDGE_CUTS => al::MECHANICAL_1,
        F_FAB => al::MECHANICAL_1 + 12,
        B_FAB => al::MECHANICAL_1 + 13,
        F_CRTYD | B_CRTYD => al::MECHANICAL_1 + 14,
        _ => return None,
    } as u8)
}

fn common(layer: u8, net: u16, component: u16) -> Common {
    Common { layer, flags: 0x0004, net, polygon: NO_INDEX, component }
}

struct New<'a> {
    writer: Writer<'a>,
    shift: V2,
    lost: BTreeMap<&'static str, usize>,
}

impl New<'_> {
    fn lose(&mut self, what: &'static str) {
        *self.lost.entry(what).or_default() += 1;
    }

    fn line(&mut self, a: V2, b: V2, width: i32, layer: u8, component: u16) {
        let track = ap::Track { common: common(layer, NO_INDEX, component), start: point(a - self.shift), end: point(b - self.shift), width: alt(width) };
        self.writer.edits.tracks.items.push((None, track));
    }

    fn shape(&mut self, shape: &Shape, component: u16) {
        let Some(layer) = altium_layer(shape.layer) else { return self.lose("graphics on layers Altium has no match for") };
        let s = &shape.base;
        let width = s.stroke.width.max(1);
        if s.fill != FillType::NoFill && !matches!(s.shape, ShapeType::Segment | ShapeType::Arc) {
            return self.lose("filled shapes");
        }
        match s.shape {
            ShapeType::Segment => self.line(s.start, s.end, width, layer, component),
            ShapeType::Rectangle => {
                let (a, b) = (s.start, s.end);
                let corners = [a, V2::new(b.x, a.y), b, V2::new(a.x, b.y), a];
                for pair in corners.windows(2) {
                    self.line(pair[0], pair[1], width, layer, component);
                }
            }
            ShapeType::Arc => {
                let arc = arc_record(s.start - self.shift, s.arc_mid() - self.shift, s.end - self.shift, width, common(layer, NO_INDEX, component));
                self.writer.edits.arcs.items.push((None, arc));
            }
            ShapeType::Circle => {
                let arc = ap::Arc { common: common(layer, NO_INDEX, component), center: point(s.start - self.shift), radius: alt((s.end - s.start).euclidean_norm()), start_angle: 0.0, end_angle: 360.0, width: alt(width) };
                self.writer.edits.arcs.items.push((None, arc));
            }
            ShapeType::Ellipse | ShapeType::EllipseArc => {
                let is_arc = s.shape == ShapeType::EllipseArc;
                let mut points = s.ellipse.polyline(is_arc, crate::geom::shape::ARC_HIGH_DEF);
                points.extend(points.first().copied().filter(|_| !is_arc));
                for pair in points.windows(2) {
                    self.line(pair[0], pair[1], width, layer, component);
                }
            }
            ShapeType::Poly => {
                for chain in s.poly.iter().filter_map(|polygon| polygon.first()) {
                    let mut points = chain.points.clone();
                    points.extend(points.first().copied());
                    for pair in points.windows(2) {
                        self.line(pair[0], pair[1], width, layer, component);
                    }
                }
            }
            ShapeType::Bezier => self.lose("curves"),
        }
    }

    fn drawing(&mut self, drawing: &Drawing, component: u16) {
        match drawing {
            Drawing::Shape(shape) => self.shape(shape, component),
            _ => self.lose("texts, dimensions and other drawings"),
        }
    }

    fn pad(&mut self, p: &Pad, component: u16) {
        let props = |layer| &p.padstack.copper_layer(layer).shape;
        let (top, bottom) = (props(F_CU), props(B_CU));
        let (Some(shape_top), Some(shape_bottom)) = (pad_shape(top.shape, top.round_rect_radius_ratio), pad_shape(bottom.shape, bottom.round_rect_radius_ratio)) else {
            return self.lose("pads of a shape Altium pads cannot take");
        };
        let size = |v: V2| ap::Point { x: alt(v.x), y: alt(v.y) };
        let drill = p.padstack.drill.size;
        let through = matches!(p.attribute, PadAttrib::Pth | PadAttrib::Npth);
        let layer = match (through, p.padstack.layer_set.contains(B_CU) && !p.padstack.layer_set.contains(F_CU)) {
            (true, _) => al::MULTI_LAYER,
            (false, true) => al::BOTTOM_LAYER,
            (false, false) => al::TOP_LAYER,
        } as u8;
        let (hole, hole_shape, hole_rotation) = match (through, drill.x == drill.y) {
            (false, _) => (0, ap::HoleShape::Round, 0.0),
            (true, true) => (alt(drill.x), ap::HoleShape::Round, 0.0),
            (true, false) => (alt(drill.x.min(drill.y)), ap::HoleShape::Slot { length: alt(drill.x.max(drill.y)) }, if drill.y > drill.x { 90.0 } else { 0.0 }),
        };
        let net = self.writer.net(p.net);
        let pad = ap::Pad {
            common: common(layer, net, component),
            name: p.number.clone(),
            pos: point(p.pos - self.shift),
            size_top: size(top.size),
            size_mid: size(top.size),
            size_bottom: size(bottom.size),
            shape_top,
            shape_mid: shape_top,
            shape_bottom,
            hole,
            hole_shape,
            hole_rotation,
            rotation: p.padstack.orientation.degrees(),
            plated: p.attribute != PadAttrib::Npth,
            paste_expansion: None,
            mask_expansion: None,
            assy_testpoint: (false, false),
        };
        self.writer.edits.pads.items.push((None, pad));
    }

    fn footprint(&mut self, f: &Footprint, component: u16) {
        self.writer.edits.components.push(placement(f, self.shift));
        for p in &f.pads {
            self.pad(p, component);
        }
        for drawing in &f.drawings {
            self.drawing(drawing, component);
        }
        for _ in &f.zones {
            self.lose("zones and copper pours");
        }
    }
}

fn pad_shape(shape: PadShape, ratio: f64) -> Option<ap::PadShape> {
    Some(match shape {
        PadShape::Circle | PadShape::Oval => ap::PadShape::Round,
        PadShape::Rectangle => ap::PadShape::Rect,
        PadShape::RoundRect => ap::PadShape::RoundRect((ratio * 200.0).round().clamp(0.0, 100.0) as u8),
        _ => return None,
    })
}

fn placement(f: &Footprint, shift: V2) -> ComponentPlacement {
    ComponentPlacement {
        pos: point(f.pos - shift),
        rotation: f.orient.degrees().rem_euclid(360.0),
        bottom: f.layer == B_CU,
        locked: f.locked,
        designator: f.reference().to_string(),
        deleted: false,
        new: Some(NewComponent { pattern: f.fpid.item.clone(), footprint_library: f.fpid.library.clone(), description: f.lib_description.clone(), unique_id: unique_id(), name_on: true, ..NewComponent::default() }),
        renamed_from: None,
    }
}

pub fn save_new(board: &Board, out: &Path, accept_losses: bool) -> Result<(), SaveNewError> {
    let failed = |e: &dyn std::fmt::Display| SaveNewError::Failed(e.to_string());
    let bbox = crate::pcb::board_bbox::board_edges_bbox(board);
    let shift = V2::new(bbox.x(), bbox.bottom());
    let blank = out.with_extension("kelvin-altium-blank");
    let tmp = out.with_extension("kelvin-altium");
    let result = (|| {
        w::blank_pcbdoc(&blank, (bbox.width() as f64 / 2.54).round() as i64, (bbox.height() as f64 / 2.54).round() as i64).map_err(|e| failed(&e))?;
        let doc = PcbDoc::open(&blank).map_err(|e| failed(&e))?;
        let origin = Origin { layers: [(F_CU, 1), (B_CU, 32)].into_iter().collect(), shift, ..Origin::default() };
        let mut new = New { writer: Writer::new(board, &origin, &doc), shift, lost: BTreeMap::new() };
        if board.copper_layer_count > 2 {
            new.lost.insert("inner copper layers", (board.copper_layer_count - 2) as usize);
        }
        for _ in &board.zones {
            new.lose("zones and copper pours");
        }
        for track in board.tracks.iter() {
            let outer = |layer| layer == F_CU || layer == B_CU;
            match track {
                crate::pcb::track::BoardTrack::Track(t) if !outer(t.layer) => new.lose("tracks on inner layers"),
                crate::pcb::track::BoardTrack::Via(v) if !outer(v.padstack.drill.start) || !outer(v.padstack.drill.end) => new.lose("blind and buried vias"),
                _ => new.writer.put(None, track),
            }
        }
        for drawing in board.drawings.iter() {
            new.drawing(drawing, NO_INDEX);
        }
        for (index, f) in board.footprints.iter().enumerate() {
            new.footprint(f, index as u16);
        }
        if !new.lost.is_empty() && !accept_losses {
            return Err(SaveNewError::Losses(new.lost.iter().map(|(what, count)| format!("{count} {what}")).collect()));
        }
        let edits = new.writer.finish().map_err(|e| failed(&e))?;
        w::write_patched(&blank, &tmp, &edits).map_err(|e| failed(&e))?;
        std::fs::read(&tmp).map_err(|e| failed(&e))
    })();
    let _ = std::fs::remove_file(&blank);
    let _ = std::fs::remove_file(&tmp);
    crate::atomic_file::write(out, &result?).map_err(|e| failed(&e))
}

fn block(text: &str) -> Vec<u8> {
    let bytes: Vec<u8> = text.chars().map(|c| if (c as u32) < 256 { c as u8 } else { b'?' }).take(255).collect();
    let mut out = ((bytes.len() + 1) as u32).to_le_bytes().to_vec();
    out.push(bytes.len() as u8);
    out.extend(bytes);
    out
}

fn props(text: &str) -> Vec<u8> {
    let mut out = ((text.len() + 1) as u32).to_le_bytes().to_vec();
    out.extend(text.as_bytes());
    out.push(0);
    out
}

fn footprint_records(f: &Footprint, scratch: &Path, lost: &mut BTreeMap<&'static str, usize>) -> Result<Vec<u8>, SaveNewError> {
    let failed = |e: &dyn std::fmt::Display| SaveNewError::Failed(e.to_string());
    let (blank, tmp) = (scratch.with_extension("kelvin-altium-blank"), scratch.with_extension("kelvin-altium"));
    let result = (|| {
        w::blank_pcbdoc(&blank, 0, 0).map_err(|e| failed(&e))?;
        let doc = PcbDoc::open(&blank).map_err(|e| failed(&e))?;
        let board = Board::default();
        let origin = Origin { layers: [(F_CU, 1), (B_CU, 32)].into_iter().collect(), ..Origin::default() };
        let mut new = New { writer: Writer::new(&board, &origin, &doc), shift: V2::default(), lost: std::mem::take(lost) };
        for p in &f.pads {
            new.pad(&Pad { net: 0, ..p.clone() }, NO_INDEX);
        }
        for drawing in &f.drawings {
            new.drawing(drawing, NO_INDEX);
        }
        for _ in &f.zones {
            new.lose("zones and copper pours");
        }
        *lost = std::mem::take(&mut new.lost);
        let edits = new.writer.finish().map_err(|e| failed(&e))?;
        w::write_patched(&blank, &tmp, &edits).map_err(|e| failed(&e))?;
        let mut written = ecad_format::Container::open(&tmp).map_err(|e| failed(&e))?;
        let mut data = block(&f.fpid.item);
        for stream in ["/Arcs6/Data", "/Pads6/Data", "/Tracks6/Data"] {
            data.extend(written.read(stream).unwrap_or_default());
        }
        Ok(data)
    })();
    let _ = std::fs::remove_file(&blank);
    let _ = std::fs::remove_file(&tmp);
    result
}

pub fn save_pcblib(footprints: &[Footprint], out: &Path, accept_losses: bool) -> Result<(), SaveNewError> {
    let failed = |e: &dyn std::fmt::Display| SaveNewError::Failed(e.to_string());
    let mut lost = BTreeMap::new();
    let mut storages: Vec<(String, &Footprint, Vec<u8>)> = Vec::new();
    for f in footprints {
        let name = &f.fpid.item;
        if storages.iter().any(|(_, other, _)| other.fpid.item == *name) {
            continue;
        }
        let storage: String = name.chars().map(|c| if c == '/' { '_' } else { c }).take(31).collect();
        let storage = match storages.iter().any(|(s, _, _)| *s == storage) {
            true => format!("{}{}", &storage[..storage.len().min(27)], storages.len()),
            false => storage,
        };
        let data = footprint_records(f, out, &mut lost)?;
        storages.push((storage, f, data));
    }
    if !lost.is_empty() && !accept_losses {
        return Err(SaveNewError::Losses(lost.iter().map(|(what, count)| format!("{count} {what}")).collect()));
    }
    let tmp = out.with_extension("kelvin-pcblib");
    let result = (|| -> std::io::Result<()> {
        let mut file = cfb::create(&tmp)?;
        file.create_stream("/FileHeader")?.write_all(&block("PCB 6.0 Binary Library File"))?;
        let blank = out.with_extension("kelvin-altium-blank");
        w::blank_pcbdoc(&blank, 0, 0).map_err(std::io::Error::other)?;
        let board6 = ecad_format::Container::open(&blank).and_then(|mut c| c.read("/Board6/Data")).map_err(std::io::Error::other);
        let _ = std::fs::remove_file(&blank);
        let mut library = board6?;
        library.extend((storages.len() as u32).to_le_bytes());
        for (_, f, _) in &storages {
            library.extend(block(&f.fpid.item));
        }
        file.create_storage("/Library")?;
        file.create_stream("/Library/Data")?.write_all(&library)?;
        for (storage, f, data) in &storages {
            file.create_storage(format!("/{storage}"))?;
            file.create_stream(format!("/{storage}/Data"))?.write_all(data)?;
            let parameters = format!("|PATTERN={}|HEIGHT=0mil|DESCRIPTION={}", f.fpid.item, f.lib_description.replace('|', " "));
            file.create_stream(format!("/{storage}/Parameters"))?.write_all(&props(&parameters))?;
        }
        file.flush()
    })();
    let bytes = result.and_then(|_| std::fs::read(&tmp)).map_err(|e| failed(&e));
    let _ = std::fs::remove_file(&tmp);
    crate::atomic_file::write(out, &bytes?).map_err(|e| failed(&e))
}
