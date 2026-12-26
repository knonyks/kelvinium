// Port of KiCad 11.0.0-rc1 pcbnew/generators/pcb_via_stack.cpp.

use crate::geom::V2;
use crate::geom::point_shapes::PointShapes;
use crate::kiid::Kiid;

use super::layer::{F_CU, IN1_CU, PcbLayerId, copper_stack, is_copper_layer_lower_than};
use super::polyline::LineChain;
use super::track::{BoardTrack, Track, Via, ViaType};

#[derive(Debug, Clone, PartialEq)]
pub struct ViaStack {
    pub end: PcbLayerId,
    pub staggered: bool,
    pub pitch: i32,
    pub filled: bool,
    pub capped: bool,
    pub size: i32,
    pub drill: i32,
    pub use_netclass: bool,
    pub preset: String,
    pub hops: Option<LineChain>,
}

impl Default for ViaStack {
    fn default() -> ViaStack {
        ViaStack { end: IN1_CU, staggered: false, pitch: 0, filled: true, capped: false, size: 0, drill: 0, use_netclass: false, preset: String::new(), hops: None }
    }
}

pub fn span(copper_layers: i32, start: PcbLayerId, end: PcbLayerId) -> Option<Vec<PcbLayerId>> {
    let order = copper_stack(copper_layers);
    let at = |layer| order.iter().position(|candidate| *candidate == layer);
    let (from, to) = (at(start)?, at(end)?);
    match from.cmp(&to) {
        std::cmp::Ordering::Less => Some(order[from..=to].to_vec()),
        std::cmp::Ordering::Greater => Some(order[to..=from].iter().rev().copied().collect()),
        std::cmp::Ordering::Equal => None,
    }
}

pub fn hop_chain(points: Vec<V2>) -> LineChain {
    LineChain { shapes: PointShapes::plain(points.len()), points, ..LineChain::default() }
}

impl ViaStack {
    pub fn hop(&self, origin: V2, index: usize) -> V2 {
        if !self.staggered {
            return origin;
        }
        let hops = self.hops.as_ref().map_or(&[][..], |hops| &hops.points);
        if let Some(hop) = hops.get(index) {
            return *hop;
        }
        if let [.., before, last] = hops {
            let step = (*last - *before).resize(self.pitch);
            if step != V2::ZERO {
                return *last + step * (index - (hops.len() - 1)) as i32;
            }
        }
        origin + V2::new(self.pitch * index as i32, 0)
    }

    pub fn build(&self, layers: &[PcbLayerId], origin: V2, net: i32, mut size_via: impl FnMut(&mut Via), mut width: impl FnMut(&Track) -> i32) -> Vec<BoardTrack> {
        let mut members = Vec::new();
        for (index, pair) in layers.windows(2).enumerate() {
            let mut via = Via::new();
            via.net = net;
            via.via_type = ViaType::Micro;
            (via.padstack.drill.start, via.padstack.drill.end) = if is_copper_layer_lower_than(pair[1], pair[0]) { (pair[0], pair[1]) } else { (pair[1], pair[0]) };
            via.pos = self.hop(origin, index);
            size_via(&mut via);
            let capped = self.capped && pair.iter().any(|layer| layer.is_external_copper());
            via.padstack.drill.is_filled = Some(!self.staggered || self.filled || capped);
            via.padstack.drill.is_capped = Some(capped);
            members.push(BoardTrack::Via(via));
        }
        for (index, layer) in layers.iter().enumerate().take(layers.len() - 1).skip(1).filter(|_| self.staggered) {
            let (start, end) = (self.hop(origin, index - 1), self.hop(origin, index));
            if start != end {
                let mut trace = Track { start, mid: None, end, width: 0, layer: *layer, has_solder_mask: false, local_solder_mask_margin: None, net, locked: false, uuid: Kiid::random() };
                trace.width = width(&trace);
                members.push(BoardTrack::Track(trace));
            }
        }
        members
    }

    pub fn respace(&mut self) {
        let Some(hops) = self.hops.as_mut().filter(|hops| self.staggered && hops.points.len() > 1) else { return };
        let mut points = vec![hops.points[0]];
        for pair in hops.points.windows(2) {
            let step = pair[1] - pair[0];
            let last = points[points.len() - 1];
            points.push(last + if step.euclidean_norm() > 0 { step.resize(self.pitch) } else { step });
        }
        *hops = hop_chain(points);
    }

    pub fn from_vias(vias: &[&Via], copper_layers: i32, fills_vias: bool) -> Result<(PcbLayerId, ViaStack), &'static str> {
        const LOOSE: &str = "the vias must be microvias of one net that lead from layer to layer without a gap";
        let order = copper_stack(copper_layers);
        let first = vias.first().ok_or(LOOSE)?;
        if vias.len() < 2 || vias.iter().any(|via| via.via_type != ViaType::Micro || via.net != first.net) {
            return Err(LOOSE);
        }
        if vias.iter().any(|via| via.width(F_CU) != first.width(F_CU) || via.padstack.drill.size.x != first.padstack.drill.size.x) {
            return Err("the vias have different diameters or holes, and a stack uses one size for all of them");
        }
        let mut hops = Vec::new();
        for via in vias {
            let (top, bottom) = via.layer_pair();
            let at = |layer| order.iter().position(|candidate| *candidate == layer);
            let (Some(top), Some(bottom)) = (at(top), at(bottom)) else { return Err(LOOSE) };
            if top.abs_diff(bottom) != 1 {
                return Err(LOOSE);
            }
            hops.push((top.min(bottom), *via));
        }
        hops.sort_by_key(|(upper, _)| *upper);
        if hops.windows(2).any(|pair| pair[1].0 != pair[0].0 + 1) {
            return Err(LOOSE);
        }
        let (top, via) = hops[0];
        let staggered = vias.iter().any(|other| other.pos != via.pos);
        let points: Vec<V2> = hops.iter().map(|(_, via)| via.pos).collect();
        let outer = |(top, bottom): (PcbLayerId, PcbLayerId)| top.is_external_copper() || bottom.is_external_copper();
        let capped = |via: &&Via| outer(via.layer_pair()) && via.padstack.drill.is_capped == Some(true);
        let stack = ViaStack {
            end: order[hops[hops.len() - 1].0 + 1],
            staggered,
            pitch: if staggered { (points[1] - points[0]).euclidean_norm() } else { 0 },
            filled: !staggered || via.padstack.drill.is_filled.unwrap_or(fills_vias),
            capped: vias.iter().any(capped),
            size: via.width(F_CU),
            drill: via.padstack.drill.size.x,
            hops: staggered.then(|| hop_chain(points)),
            ..ViaStack::default()
        };
        Ok((order[top], stack))
    }
}
