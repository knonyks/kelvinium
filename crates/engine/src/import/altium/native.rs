use std::collections::{HashMap, HashSet};
use std::path::Path;

use altium_format::pcb::{self as ap, Common, PcbDoc, Point, NO_INDEX};
use altium_format::pcb_write::{self as w, ComponentPlacement, Edits, RegionGeom};

use crate::geom::V2;
use crate::kiid::Kiid;
use crate::pcb::board::Board;
use crate::pcb::footprint::Footprint;
use crate::pcb::item::Drawing;
use crate::pcb::layer::PcbLayerId;
use crate::pcb::track::{BoardTrack, Track, Via};
use crate::pcb::zone::Zone;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Kind {
    Track,
    Arc,
    Via,
}

#[derive(Debug, Clone, Default)]
pub struct Origin {
    pub bytes: std::sync::Arc<Vec<u8>>,
    pub records: HashMap<Kiid, (Kind, u32)>,
    pub base: HashMap<Kiid, BoardTrack>,
    pub layers: HashMap<PcbLayerId, u8>,
    pub nets: Vec<i32>,
    pub footprints: Vec<(Kiid, Footprint)>,
    pub base_footprints: HashMap<Kiid, Footprint>,
    pub shift: V2,
    pub drawings: HashMap<Kiid, Drawing>,
    pub zones: HashMap<Kiid, Zone>,
}

fn uuid(track: &BoardTrack) -> Kiid {
    match track {
        BoardTrack::Track(t) => t.uuid,
        BoardTrack::Via(v) => v.uuid,
    }
}

impl Origin {
    pub fn new(bytes: Vec<u8>, board: &Board, records: HashMap<Kiid, (Kind, u32)>, components: &[usize], layers: HashMap<PcbLayerId, u8>, nets: Vec<i32>, shift: V2) -> Origin {
        let mut count: HashMap<(Kind, u32), usize> = HashMap::new();
        for record in records.values() {
            *count.entry(*record).or_default() += 1;
        }
        let records = records.into_iter().filter(|(_, r)| count[r] == 1).collect();
        let base = board.tracks.iter().map(|t| (uuid(t), t.clone())).collect();
        let footprints = components.iter().map(|&i| (board.footprints[i].uuid, (*board.footprints[i]).clone())).collect();
        let base_footprints = board.footprints.iter().map(|f| (f.uuid, (**f).clone())).collect();
        let drawings = board.drawings.iter().map(|d| (d.uuid(), d.clone())).collect();
        let zones = board.zones.iter().map(|z| (z.uuid, unfilled(z))).collect();
        Origin { bytes: std::sync::Arc::new(bytes), records, base, layers, nets, footprints, base_footprints, shift, drawings, zones }
    }

    fn graphics_changed(&self, board: &Board) -> bool {
        board.drawings.len() != self.drawings.len()
            || board.drawings.iter().any(|d| self.drawings.get(&d.uuid()) != Some(d))
            || board.zones.len() != self.zones.len()
            || board.zones.iter().any(|z| self.zones.get(&z.uuid) != Some(&unfilled(z)))
    }

    pub fn unchanged(&self, board: &Board) -> bool {
        board.tracks.len() == self.base.len()
            && board.tracks.iter().all(|t| self.base.get(&uuid(t)) == Some(t))
            && board.footprints.len() == self.base_footprints.len()
            && board.footprints.iter().all(|f| self.base_footprints.get(&f.uuid) == Some(&**f))
            && !self.graphics_changed(board)
    }
}

fn unfilled(zone: &Zone) -> Zone {
    let mut zone = zone.clone();
    zone.un_fill();
    zone
}

pub(super) fn alt(v: i32) -> i32 {
    (v as f64 / 2.54).round() as i32
}

pub(super) fn point(p: V2) -> Point {
    Point { x: alt(p.x), y: alt(-p.y) }
}

pub(super) fn unique_id() -> String {
    Kiid::random().0.iter().take(8).map(|b| (b'A' + b % 26) as char).collect()
}

pub(super) fn arc_record(start: V2, mid: V2, end: V2, width: i32, common: Common) -> ap::Arc {
    let [s, m, e] = [start, mid, end].map(|p| (p.x as f64, -(p.y as f64)));
    let d = 2.0 * (s.0 * (m.1 - e.1) + m.0 * (e.1 - s.1) + e.0 * (s.1 - m.1));
    let q = |p: (f64, f64)| p.0 * p.0 + p.1 * p.1;
    let cx = (q(s) * (m.1 - e.1) + q(m) * (e.1 - s.1) + q(e) * (s.1 - m.1)) / d;
    let cy = (q(s) * (e.0 - m.0) + q(m) * (s.0 - e.0) + q(e) * (m.0 - s.0)) / d;
    let angle = |p: (f64, f64)| (p.1 - cy).atan2(p.0 - cx).to_degrees().rem_euclid(360.0);
    let (a0, am, a1) = (angle(s), angle(m), angle(e));
    let ccw = (am - a0).rem_euclid(360.0) < (a1 - a0).rem_euclid(360.0);
    let (start_angle, end_angle) = if ccw { (a0, a1) } else { (a1, a0) };
    let center = Point { x: (cx / 2.54).round() as i32, y: (cy / 2.54).round() as i32 };
    let radius = ((s.0 - cx).hypot(s.1 - cy) / 2.54).round() as i32;
    ap::Arc { common, center, radius, start_angle, end_angle, width: alt(width) }
}

pub(super) struct Writer<'a> {
    pub(super) origin: &'a Origin,
    pub(super) board: &'a Board,
    pub(super) doc: &'a PcbDoc,
    pub(super) edits: Edits,
    new_nets: Vec<i32>,
    pub(super) errors: Vec<String>,
}

impl<'a> Writer<'a> {
    pub(super) fn new(board: &'a Board, origin: &'a Origin, doc: &'a PcbDoc) -> Writer<'a> {
        Writer { origin, board, doc, edits: Edits::default(), new_nets: Vec::new(), errors: Vec::new() }
    }

    pub(super) fn finish(mut self) -> Result<Edits, String> {
        if !self.new_nets.is_empty() {
            self.edits.net_names = self.doc.nets.iter().map(|n| n.name.clone()).collect();
            self.edits.new_nets = self.new_nets.iter().map(|&code| (self.board.nets.get(code as usize).cloned().unwrap_or_default(), unique_id())).collect();
        }
        match self.errors.is_empty() {
            true => Ok(self.edits),
            false => Err(self.errors.join("\n")),
        }
    }

    fn point(&self, p: V2) -> Point {
        point(p - self.origin.shift)
    }

    fn layer(&mut self, layer: PcbLayerId) -> u8 {
        self.origin.layers.get(&layer).copied().unwrap_or_else(|| {
            self.errors.push(format!("layer {layer:?} has no Altium layer"));
            1
        })
    }

    pub(super) fn net(&mut self, code: i32) -> u16 {
        if code <= 0 {
            return NO_INDEX;
        }
        if let Some(index) = self.origin.nets.iter().position(|&c| c == code) {
            return index as u16;
        }
        let at = self.new_nets.iter().position(|&c| c == code).unwrap_or_else(|| {
            self.new_nets.push(code);
            self.new_nets.len() - 1
        });
        (self.doc.nets.len() + at) as u16
    }

    fn common(&mut self, base: Option<Common>, layer: PcbLayerId, net: i32, locked: bool) -> Common {
        let base = base.unwrap_or(Common { layer: 0, flags: 0, net: NO_INDEX, polygon: NO_INDEX, component: NO_INDEX });
        Common { layer: self.layer(layer), flags: if locked { base.flags & !0x0004 } else { base.flags | 0x0004 }, net: self.net(net), ..base }
    }

    fn track(&mut self, index: Option<u32>, t: &Track) {
        let base = index.and_then(|i| self.doc.tracks.get(i as usize));
        let common = self.common(base.map(|b| b.common), t.layer, t.net, t.locked);
        self.edits.tracks.items.push((index, ap::Track { common, start: self.point(t.start), end: self.point(t.end), width: alt(t.width) }));
    }

    fn arc(&mut self, index: Option<u32>, t: &Track, mid: V2) {
        let base = index.and_then(|i| self.doc.arcs.get(i as usize));
        let common = self.common(base.map(|b| b.common), t.layer, t.net, t.locked);
        let shift = self.origin.shift;
        self.edits.arcs.items.push((index, arc_record(t.start - shift, mid - shift, t.end - shift, t.width, common)));
    }

    fn via(&mut self, index: Option<u32>, v: &Via) {
        let base = index.and_then(|i| self.doc.vias.get(i as usize)).cloned();
        let drill = &v.padstack.drill;
        let common = self.common(base.as_ref().map(|b| b.common), crate::pcb::layer::F_CU, v.net, v.locked);
        let diameter = alt(v.padstack.copper_layer(crate::pcb::layer::F_CU).shape.size.x);
        let (start_layer, end_layer) = (self.layer(drill.start), self.layer(drill.end));
        let via = ap::Via {
            common: Common { layer: 74, ..common },
            pos: self.point(v.pos),
            diameter,
            hole: alt(drill.size.x),
            start_layer,
            end_layer,
            mask_expansion: base.as_ref().and_then(|b| b.mask_expansion),
            assy_testpoint: base.as_ref().map_or((false, false), |b| b.assy_testpoint),
        };
        self.edits.vias.items.push((index, via));
    }

    pub(super) fn put(&mut self, index: Option<u32>, track: &BoardTrack) {
        match track {
            BoardTrack::Track(t) => match t.mid {
                Some(mid) => self.arc(index, t, mid),
                None => self.track(index, t),
            },
            BoardTrack::Via(v) => self.via(index, v),
        }
    }
}

struct Move {
    from: (f64, f64),
    to: (f64, f64),
    sin: f64,
    cos: f64,
    degrees: f64,
}

impl Move {
    fn f(&self, p: (f64, f64)) -> (f64, f64) {
        let (x, y) = (p.0 - self.from.0, p.1 - self.from.1);
        (self.to.0 + x * self.cos - y * self.sin, self.to.1 + x * self.sin + y * self.cos)
    }

    fn point(&self, p: Point) -> Point {
        let (x, y) = self.f((p.x as f64, p.y as f64));
        Point { x: x.round() as i32, y: y.round() as i32 }
    }

    fn angle(&self, a: f64) -> f64 {
        (a + self.degrees).rem_euclid(360.0)
    }
}

impl Writer<'_> {
    fn footprint_edit_is_placement(&mut self, base: &Footprint, now: &Footprint, m: &Move) -> bool {
        if now.layer != base.layer {
            self.errors.push(format!("{}: moving a footprint to the other side is not written to Altium yet", now.reference()));
            return false;
        }
        let same_pads = now.pads.len() == base.pads.len()
            && now.pads.iter().zip(&base.pads).all(|(a, b)| {
                let bp = self.point(b.pos);
                let (x, y) = m.f((bp.x as f64, bp.y as f64));
                let moved = self.point(a.pos);
                a.number == b.number && a.net == b.net && a.padstack.drill == b.padstack.drill && (moved.x - x.round() as i32).abs() <= 1 && (moved.y - y.round() as i32).abs() <= 1
            });
        if !same_pads || now.drawings.len() != base.drawings.len() || now.zones.len() != base.zones.len() {
            self.errors.push(format!("{}: changes inside a footprint are not written to Altium yet", now.reference()));
            return false;
        }
        true
    }

    fn move_children(&mut self, component: u16, m: &Move) {
        let doc = self.doc;
        let mine = |c: &Common| c.component == component;
        for (i, r) in doc.tracks.iter().enumerate().filter(|(_, r)| mine(&r.common)) {
            self.edits.tracks.managed.insert(i as u32);
            self.edits.tracks.items.push((Some(i as u32), ap::Track { start: m.point(r.start), end: m.point(r.end), ..r.clone() }));
        }
        for (i, r) in doc.arcs.iter().enumerate().filter(|(_, r)| mine(&r.common)) {
            self.edits.arcs.managed.insert(i as u32);
            self.edits.arcs.items.push((Some(i as u32), ap::Arc { center: m.point(r.center), start_angle: m.angle(r.start_angle), end_angle: m.angle(r.end_angle), ..r.clone() }));
        }
        for (i, r) in doc.vias.iter().enumerate().filter(|(_, r)| mine(&r.common)) {
            self.edits.vias.managed.insert(i as u32);
            self.edits.vias.items.push((Some(i as u32), ap::Via { pos: m.point(r.pos), ..r.clone() }));
        }
        for (i, r) in doc.pads.iter().enumerate().filter(|(_, r)| mine(&r.common)) {
            self.edits.pads.managed.insert(i as u32);
            self.edits.pads.items.push((Some(i as u32), ap::Pad { pos: m.point(r.pos), rotation: m.angle(r.rotation), hole_rotation: r.hole_rotation, ..r.clone() }));
        }
        for (i, r) in doc.texts.iter().enumerate().filter(|(_, r)| mine(&r.common)) {
            self.edits.texts.managed.insert(i as u32);
            self.edits.texts.items.push((Some(i as u32), ap::Text { pos: m.point(r.pos), rotation: m.angle(r.rotation), ..r.clone() }));
        }
        for (i, r) in doc.fills.iter().enumerate().filter(|(_, r)| mine(&r.common)) {
            let c = Point { x: (r.p1.x + r.p2.x) / 2, y: (r.p1.y + r.p2.y) / 2 };
            let n = m.point(c);
            let shift = |p: Point| Point { x: p.x - c.x + n.x, y: p.y - c.y + n.y };
            self.edits.fills.managed.insert(i as u32);
            self.edits.fills.items.push((Some(i as u32), ap::Fill { p1: shift(r.p1), p2: shift(r.p2), rotation: m.angle(r.rotation), ..r.clone() }));
        }
        for (i, r) in doc.regions.iter().enumerate().filter(|(_, r)| mine(&r.common)) {
            let moved = |v: &Vec<(f64, f64)>| v.iter().map(|&p| m.f(p)).collect::<Vec<_>>();
            self.edits.regions.managed.insert(i as u32);
            self.edits.regions.items.push((Some(i as u32), RegionGeom { common: r.common, outline: moved(&r.outline), holes: r.holes.iter().map(moved).collect() }));
        }
        if doc.shape_regions.iter().any(|r| mine(&r.common)) {
            self.errors.push(format!("component {component}: its shape-based regions cannot be moved in Altium yet"));
        }
    }

    fn components(&mut self) {
        let origin = self.origin;
        let board = self.board;
        let doc = self.doc;
        let now: HashMap<Kiid, &Footprint> = board.footprints.iter().map(|f| (f.uuid, &**f)).collect();
        if board.footprints.iter().any(|f| !origin.base_footprints.contains_key(&f.uuid)) {
            self.errors.push("new footprints are not written to Altium yet".to_string());
        }
        for (id, base) in &origin.base_footprints {
            if !origin.footprints.iter().any(|(c, _)| c == id) && now.get(id).copied() != Some(base) {
                self.errors.push(format!("{}: this footprint has no Altium component, so its change cannot be written", base.reference()));
            }
        }
        let mut changed = false;
        let mut placements = Vec::new();
        for (i, (id, base)) in origin.footprints.iter().enumerate() {
            let Some(c) = doc.components.get(i) else {
                self.errors.push(format!("component {i} is missing from the document"));
                continue;
            };
            let mut p = ComponentPlacement { pos: c.pos, rotation: c.rotation, bottom: c.bottom, locked: base.locked, designator: c.designator.clone(), deleted: false, new: None, renamed_from: None };
            match now.get(id) {
                None => {
                    p.deleted = true;
                    changed = true;
                }
                Some(f) if **f == *base => {}
                Some(f) => {
                    changed = true;
                    let degrees = (f.orient - base.orient).degrees();
                    let (from, to) = (self.point(base.pos), self.point(f.pos));
                    let r = degrees.to_radians();
                    let m = Move { from: (from.x as f64, from.y as f64), to: (to.x as f64, to.y as f64), sin: r.sin(), cos: r.cos(), degrees };
                    if !self.footprint_edit_is_placement(base, f, &m) {
                        continue;
                    }
                    p.pos = m.point(c.pos);
                    p.rotation = m.angle(c.rotation);
                    p.locked = f.locked;
                    if f.reference() != base.reference() {
                        p.renamed_from = Some(c.designator.clone());
                        p.designator = f.reference().to_string();
                    }
                    if f.pos != base.pos || degrees != 0.0 {
                        self.move_children(i as u16, &m);
                    }
                }
            }
            placements.push(p);
        }
        if changed {
            self.edits.components = placements;
        }
    }
}

fn managed(edits: &mut Edits, kind: Kind) -> &mut HashSet<u32> {
    match kind {
        Kind::Track => &mut edits.tracks.managed,
        Kind::Arc => &mut edits.arcs.managed,
        Kind::Via => &mut edits.vias.managed,
    }
}

fn kind_of(track: &BoardTrack) -> Kind {
    match track {
        BoardTrack::Track(t) if t.mid.is_some() => Kind::Arc,
        BoardTrack::Track(_) => Kind::Track,
        BoardTrack::Via(_) => Kind::Via,
    }
}

pub fn edits(board: &Board, origin: &Origin, doc: &PcbDoc) -> Result<Edits, String> {
    let mut writer = Writer::new(board, origin, doc);
    let current: HashMap<Kiid, &BoardTrack> = board.tracks.iter().map(|t| (uuid(t), t)).collect();
    for (id, base) in &origin.base {
        let now = current.get(id).copied();
        if now == Some(base) {
            continue;
        }
        let Some(&(kind, index)) = origin.records.get(id) else {
            writer.errors.push(format!("{} {id} cannot be written back to Altium", if now.is_some() { "edited item" } else { "deleted item" }));
            continue;
        };
        managed(&mut writer.edits, kind).insert(index);
        match now {
            Some(track) if kind_of(track) == kind => writer.put(Some(index), track),
            Some(track) => writer.put(None, track),
            None => {}
        }
    }
    for track in board.tracks.iter().filter(|t| !origin.base.contains_key(&uuid(t))) {
        writer.put(None, track);
    }
    writer.components();
    if origin.graphics_changed(board) {
        writer.errors.push("changes to board graphics and zones are not written to Altium yet".to_string());
    }
    writer.finish()
}

pub fn save(board: &Board, origin: &Origin, out: &Path) -> Result<(), String> {
    if origin.unchanged(board) {
        return crate::atomic_file::write(out, &origin.bytes).map_err(|e| e.to_string());
    }
    let src = out.with_extension("kelvin-altium-source");
    let tmp = out.with_extension("kelvin-altium");
    let result = std::fs::write(&src, &*origin.bytes)
        .map_err(|e| e.to_string())
        .and_then(|_| PcbDoc::open(&src).map_err(|e| e.to_string()))
        .and_then(|doc| edits(board, origin, &doc))
        .and_then(|edits| w::write_patched(&src, &tmp, &edits).map_err(|e| e.to_string()))
        .and_then(|_| std::fs::read(&tmp).map_err(|e| e.to_string()));
    let _ = std::fs::remove_file(&src);
    let _ = std::fs::remove_file(&tmp);
    crate::atomic_file::write(out, &result?).map_err(|e| e.to_string())
}
