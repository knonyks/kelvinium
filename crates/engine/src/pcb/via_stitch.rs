// Port of KiCad 11.0.0-rc1 pcbnew/generators/pcb_via_stitch.cpp (cellForPosition, positionForCell, SampleGuardEnvelope,
// the layouts of buildPlacementCells and Update) with the points of POISSON_DISK::ToroidalUnitTile( 1 / 8, 0x542c21fc ).

use std::collections::{BTreeMap, BTreeSet};

use crate::geom::V2;
use crate::geom::box2::Box2I;
use crate::geom::seg::Seg;
use crate::geom::shape_poly_set::ShapePolySet;
use crate::kiid::Kiid;

use super::polyline::LineChain;
use super::track::Via;

const TILE_PITCHES: i32 = 8;

#[rustfmt::skip]
const POISSON_TILE: [[f64; 2]; 42] = [
    [0.5590860228985548, 0.404105210211128],
    [0.5803572975886563, 0.5442271011851255],
    [0.6821363872082389, 0.29922540609788395],
    [0.41571785506161973, 0.368523398908787],
    [0.3486905572390302, 0.5139256407900541],
    [0.30851250063808733, 0.6366944001492094],
    [0.08015629809296829, 0.7053951572193027],
    [0.4371047905128224, 0.7263584563317884],
    [0.14059689160960734, 0.5830732102964491],
    [0.5433151188698888, 0.13381473153184026],
    [0.5491145026831218, 0.2626207843144579],
    [0.5989056642927608, 0.6838477038606776],
    [0.5261205160798057, 0.823445652971977],
    [0.45221101335536684, 0.9448390418198351],
    [0.2705327501968989, 0.7718866562474],
    [0.6659957995326278, 0.7968188919018284],
    [0.7086157294827425, 0.9337922077815356],
    [0.8332115684127985, 0.888571737045635],
    [0.15006816339539228, 0.43577874664456834],
    [0.8029513552404632, 0.47229118418616867],
    [0.13681914551853708, 0.8868721113735087],
    [0.7253547080747784, 0.6695876141304601],
    [0.9434664213808963, 0.36199978909298114],
    [0.7367725059829884, 0.06013684770095096],
    [0.2989172041646388, 0.038051468922633225],
    [0.850143510512441, 0.6074129337884676],
    [0.8122136014108245, 0.20683496594874284],
    [0.9946675038293693, 0.5722707105754988],
    [0.9370149377440817, 0.13416300899948413],
    [0.42810052946621824, 0.1968438984888794],
    [0.14390596386840826, 0.19430990652733054],
    [0.6743429216869676, 0.4536967514761955],
    [0.9594593164124898, 0.7589411960338249],
    [0.835047113999473, 0.7374515966206939],
    [0.9543555386455392, 0.9516239217990271],
    [0.6754380603768937, 0.17247931282527174],
    [0.3806340598585623, 0.8380864879565463],
    [0.16785443810044054, 0.035617341501668315],
    [0.6121142681302489, 0.0224444998319564],
    [0.22196498783137236, 0.3144005813366023],
    [0.2721571771300796, 0.19779919998373804],
    [0.07674654116243822, 0.31440435353633955],
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum StitchLayout {
    #[default]
    Plain,
    Staggered,
    Poisson,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ViaStitch {
    pub outline: LineChain,
    pub pitch: i32,
    pub layout: StitchLayout,
    pub guards: bool,
    pub seed: u32,
    pub origin_offset: V2,
    pub net_name: String,
    pub guarded_net_name: String,
    pub excluded_cells: BTreeSet<V2>,
    pub excluded_positions: BTreeSet<V2>,
    pub via: Via,
}

pub struct StitchChange {
    pub remove: Vec<Kiid>,
    pub shift: Vec<(Kiid, V2)>,
    pub add: Vec<Via>,
}

impl StitchLayout {
    pub const ALL: [StitchLayout; 3] = [StitchLayout::Plain, StitchLayout::Staggered, StitchLayout::Poisson];
}

fn seed_shift(seed: u32) -> [f64; 2] {
    let mut state = vec![seed];
    for index in 1..624u32 {
        let last = state[index as usize - 1];
        state.push((last ^ (last >> 30)).wrapping_mul(1_812_433_253).wrapping_add(index));
    }
    [0, 1].map(|index| {
        let joined = (state[index] & 0x8000_0000) | (state[index + 1] & 0x7fff_ffff);
        let mut word = state[index + 397] ^ (joined >> 1) ^ if joined & 1 == 1 { 0x9908_b0df } else { 0 };
        word ^= word >> 11;
        word ^= (word << 7) & 0x9d2c_5680;
        word ^= (word << 15) & 0xefc6_0000;
        f64::from(word ^ (word >> 18)) / 4_294_967_296.0
    })
}

impl ViaStitch {
    pub fn uses_grid(&self) -> bool {
        self.layout != StitchLayout::Poisson && !self.guards
    }

    pub fn poly_set(&self) -> ShapePolySet {
        let mut chain = super::shape_geom::geom_chain(&self.outline);
        chain.set_closed(true);
        let mut poly = ShapePolySet::new();
        if chain.point_count() > 2 {
            poly.add_outline(&chain);
        }
        poly
    }

    fn row_shift(&self, row: i32) -> i32 {
        if self.layout == StitchLayout::Staggered && row.rem_euclid(2) != 0 { self.pitch / 2 } else { 0 }
    }

    pub fn cell_for(&self, at: V2) -> V2 {
        if !self.uses_grid() {
            return at;
        }
        let pitch = self.pitch.max(1);
        let nearest = |value: i32| if value >= 0 { (value + pitch / 2) / pitch } else { -((-value + pitch / 2) / pitch) };
        let row = nearest(at.y - self.origin_offset.y);
        V2::new(nearest(at.x - self.origin_offset.x - self.row_shift(row)), row)
    }

    pub fn position_for(&self, cell: V2) -> V2 {
        if !self.uses_grid() {
            return cell;
        }
        V2::new(cell.x * self.pitch + self.origin_offset.x + self.row_shift(cell.y), cell.y * self.pitch + self.origin_offset.y)
    }

    pub fn exclude(&mut self, at: V2) {
        let cell = self.cell_for(at);
        if self.uses_grid() { self.excluded_cells.insert(cell) } else { self.excluded_positions.insert(cell) };
    }

    pub fn set_layout(&mut self, layout: StitchLayout) {
        if layout != self.layout {
            self.layout = layout;
            self.clear_exclusions();
        }
    }

    pub fn set_guards(&mut self, guards: bool) {
        if guards != self.guards {
            self.guards = guards;
            self.clear_exclusions();
        }
    }

    pub fn clear_exclusions(&mut self) {
        self.excluded_cells.clear();
        self.excluded_positions.clear();
    }

    fn is_excluded(&self, cell: V2) -> bool {
        if self.guards {
            let near = i64::from(self.pitch / 4).pow(2);
            return self.excluded_positions.iter().any(|excluded| distance_sq(*excluded, cell) < near);
        }
        if self.uses_grid() { self.excluded_cells.contains(&cell) } else { self.excluded_positions.contains(&cell) }
    }

    pub fn grid_cells(&self, area: &Box2I, fits: &dyn Fn(V2) -> bool) -> BTreeSet<V2> {
        let pitch = self.pitch;
        let first = |from: i32, offset: i32| (f64::from(from - offset) / f64::from(pitch)).floor() as i32;
        let mut cells = BTreeSet::new();
        let mut row = first(area.y(), self.origin_offset.y);
        while row * pitch + self.origin_offset.y <= area.bottom() {
            let mut col = first(area.x(), self.origin_offset.x);
            while self.position_for(V2::new(col, row)).x <= area.right() {
                if fits(self.position_for(V2::new(col, row))) {
                    cells.insert(V2::new(col, row));
                }
                col += 1;
            }
            row += 1;
        }
        cells
    }

    pub fn poisson_cells(&self, area: &Box2I, fits: &dyn Fn(V2) -> bool) -> BTreeSet<V2> {
        let size = f64::from((self.pitch * TILE_PITCHES).max(1));
        let shift = seed_shift(self.seed).map(|part| part * size);
        let tiles = |low: i32, high: i32, shift: f64| ((f64::from(low) - shift) / size).floor() as i32..=((f64::from(high) - shift) / size).floor() as i32;
        let mut cells = BTreeSet::new();
        for ty in tiles(area.y(), area.bottom(), shift[1]) {
            for tx in tiles(area.x(), area.right(), shift[0]) {
                for [x, y] in POISSON_TILE {
                    let at = V2::new((shift[0] + (f64::from(tx) + x) * size).round() as i32, (shift[1] + (f64::from(ty) + y) * size).round() as i32);
                    if area.contains(at) && fits(at) {
                        cells.insert(at);
                    }
                }
            }
        }
        cells
    }

    pub fn follow_moved_via(&mut self, members: &[(Kiid, Via)]) {
        let Some(at) = members.iter().map(|(_, via)| via.pos).find(|at| self.uses_grid() && self.position_for(self.cell_for(*at)) != *at) else { return };
        let y = at.y.rem_euclid(self.pitch);
        let x = at.x - self.row_shift((at.y - y) / self.pitch);
        self.origin_offset = V2::new(x.rem_euclid(self.pitch), y);
    }

    pub fn update(&self, cells: &BTreeSet<V2>, net: i32, members: &[(Kiid, Via)]) -> StitchChange {
        let model = Via { net, is_free: true, ..self.via.clone() };
        let same = |via: &Via| *via == Via { pos: via.pos, uuid: via.uuid, locked: via.locked, zone_layer_overrides: via.zone_layer_overrides, ..model.clone() };
        let mut kept: BTreeMap<V2, &(Kiid, Via)> = BTreeMap::new();
        let mut change = StitchChange { remove: Vec::new(), shift: Vec::new(), add: Vec::new() };
        for member in members {
            let cell = self.cell_for(member.1.pos);
            let stays = cells.contains(&cell) && !self.is_excluded(cell) && same(&member.1) && !kept.contains_key(&cell);
            if stays {
                kept.insert(cell, member);
            } else {
                change.remove.push(member.0);
            }
        }
        for &cell in cells.iter().filter(|cell| !self.is_excluded(**cell)) {
            let at = self.position_for(cell);
            match kept.get(&cell) {
                Some((_, via)) if via.pos == at => {}
                Some((id, via)) => change.shift.push((*id, at - via.pos)),
                None => change.add.push(Via { pos: at, uuid: Kiid::random(), ..model.clone() }),
            }
        }
        change
    }
}

fn distance_sq(a: V2, b: V2) -> i64 {
    (i64::from(a.x) - i64::from(b.x)).pow(2) + (i64::from(a.y) - i64::from(b.y)).pow(2)
}

pub fn guard_positions(envelope: &ShapePolySet, guarded: &ShapePolySet, pitch: i32, fits: &dyn Fn(V2) -> bool) -> Vec<V2> {
    let mut accepted: Vec<V2> = Vec::new();
    let near = ((f64::from(pitch) * 0.7) as i64).pow(2);
    for index in 0..if pitch > 0 { envelope.outline_count() } else { 0 } {
        let chain = envelope.coutline(index);
        let (mut walked, mut next) = (0.0, f64::from(pitch) / 2.0);
        for segment in 0..chain.segment_count() {
            let seg = chain.csegment(segment);
            let (dx, dy) = (f64::from(seg.b.x) - f64::from(seg.a.x), f64::from(seg.b.y) - f64::from(seg.a.y));
            let length = (dx * dx + dy * dy).sqrt();
            if length < 1.0 {
                continue;
            }
            while next <= walked + length {
                let part = (next - walked) / length;
                let at = V2::new((f64::from(seg.a.x) + part * dx).round() as i32, (f64::from(seg.a.y) + part * dy).round() as i32);
                next += f64::from(pitch);
                let clear = |other: &V2| distance_sq(*other, at) >= near || guarded.collide_seg(&Seg::new(at, *other), 0, None, None);
                if fits(at) && accepted.iter().all(clear) {
                    accepted.push(at);
                }
            }
            walked += length;
        }
    }
    accepted
}
