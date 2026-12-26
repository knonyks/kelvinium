// Port of KiCad 11.0.0-rc1 pcbnew/drc/drc_chain_topology.cpp.

use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};

use crate::geom::seg::Seg;
use crate::geom::shape_arc::ShapeArc;
use crate::geom::V2;
use crate::project::project_file::NetClass as ProjectNetClass;
use crate::properties::ItemRef;
use crate::router::pns_kicad_iface::length_calculation_item;
use crate::router::pns_topology_dp::TuningBoardItems;

use super::super::expr::item::ItemId;
use super::super::expr::ExprBoard;
use super::super::layer::{PcbLayerId, UNDEFINED_LAYER};
use super::super::length_delay::length_delay_calculation::{LengthDelayCalculation, LengthDelayDomainOpt, LengthDelayLayerOpt, LengthDelayStats, PathOptimisations};
use super::super::net_chain::NetChain;
use super::super::units::IU_PER_MM;
use super::provider::cn_item;

pub(super) struct Stub {
    pub at: V2,
    pub layer: PcbLayerId,
    pub items: Vec<ItemId>,
    pub length: f64,
    pub delay: f64,
}

pub(super) struct Topology {
    pub length: f64,
    pub delay: f64,
    pub stubs: Vec<Stub>,
}

pub(super) struct Measure<'a> {
    pub board: &'a ExprBoard<'a>,
    pub calc: &'a LengthDelayCalculation,
    pub records: TuningBoardItems,
    pub bridge_delays: &'a BTreeMap<String, i32>,
}

struct Edge {
    ends: [usize; 2],
    length: f64,
    delay: f64,
    item: Option<ItemId>,
    layer: PcbLayerId,
}

#[derive(Default)]
struct Graph {
    nodes: Vec<(V2, PcbLayerId)>,
    index: HashMap<(i32, i32, i32), usize>,
    edges: Vec<Edge>,
    near: Vec<Vec<usize>>,
    pads: BTreeMap<ItemId, Vec<usize>>,
}

impl Edge {
    fn other(&self, node: usize) -> usize {
        self.ends[usize::from(self.ends[0] == node)]
    }
}

impl Graph {
    fn node(&mut self, at: V2, layer: PcbLayerId) -> usize {
        let next = self.nodes.len();
        let node = *self.index.entry((at.x, at.y, layer.0)).or_insert(next);
        if node == next {
            self.nodes.push((at, layer));
            self.near.push(Vec::new());
        }
        node
    }

    fn edge(&mut self, edge: Edge) {
        let [a, b] = edge.ends;
        if a != b {
            self.near[a].push(self.edges.len());
            self.near[b].push(self.edges.len());
            self.edges.push(edge);
        }
    }

    fn pad(&mut self, board: &ExprBoard, item: ItemId) {
        let ItemRef::Pad(pad) = item.view(board.board) else { return };
        if !self.pads.contains_key(&item) {
            let nodes = pad.padstack.layer_set.cu_stack().into_iter().map(|layer| self.node(pad.pos, layer)).collect();
            self.pads.insert(item, nodes);
        }
    }

    fn split_at_junctions(&mut self, board: &ExprBoard) {
        let track = |item: Option<ItemId>| match item?.view(board.board) {
            ItemRef::Track(track) if track.mid.is_none() => Some(track),
            _ => None,
        };
        let tracks: Vec<usize> = (0..self.edges.len()).filter(|&edge| track(self.edges[edge].item).is_some()).collect();
        for (source, side) in tracks.into_iter().flat_map(|edge| [(edge, 0), (edge, 1)]) {
            let end = self.edges[source].ends[side];
            let (at, layer) = self.nodes[end];
            let mut index = 0;
            while index < self.edges.len() {
                let other = &self.edges[index];
                index += 1;
                let Some(copper) = track(other.item).filter(|_| index - 1 != source && other.layer == layer) else { continue };
                let [a, b] = other.ends;
                let (from, to) = (self.nodes[a].0, self.nodes[b].0);
                let (dx, dy) = (f64::from(to.x) - f64::from(from.x), f64::from(to.y) - f64::from(from.y));
                let t = ((f64::from(at.x) - f64::from(from.x)) * dx + (f64::from(at.y) - f64::from(from.y)) * dy) / (dx * dx + dy * dy);
                if !(t > 1e-4 && t < 1.0 - 1e-4) {
                    continue;
                }
                let foot = V2::new((f64::from(from.x) + dx * t).round() as i32, (f64::from(from.y) + dy * t).round() as i32);
                let reach = i64::from((copper.width + 1) / 2);
                let distance = Seg::new(copper.start, copper.end).squared_distance(at);
                if distance != 0 && distance >= reach * reach && f64::from(foot.x - at.x).hypot(f64::from(foot.y - at.y)) > 1.0 {
                    continue;
                }
                let junction = self.node(foot, layer);
                if junction == a || junction == b {
                    continue;
                }
                let edge = &mut self.edges[index - 1];
                let half = Edge { ends: [junction, b], length: edge.length * (1.0 - t), delay: edge.delay * (1.0 - t), item: edge.item, layer };
                (edge.ends, edge.length, edge.delay) = ([a, junction], edge.length * t, edge.delay * t);
                self.near[b].retain(|&near| near != index - 1);
                self.near[junction].push(index - 1);
                self.edge(half);
                self.edge(Edge { ends: [end, junction], length: 0.0, delay: 0.0, item: None, layer });
            }
        }
    }

    fn tree(&self, root: usize) -> Option<Vec<Option<Option<usize>>>> {
        let mut reached: Vec<Option<Option<usize>>> = vec![None; self.nodes.len()];
        let mut stack = vec![(root, None)];
        let mut cycle = false;
        while let Some((node, from)) = stack.pop() {
            if reached[node].is_some() {
                continue;
            }
            reached[node] = Some(from);
            for &edge in self.near[node].iter().filter(|&&edge| Some(edge) != from) {
                let next = self.edges[edge].other(node);
                if reached[next].is_some() {
                    cycle = true;
                } else {
                    stack.push((next, Some(edge)));
                }
            }
        }
        (!cycle).then_some(reached)
    }

    fn stub(&self, start: usize, trunk: &BTreeSet<usize>, seen: &mut [bool]) -> (BTreeSet<usize>, Stub) {
        let mut stub = Stub { at: V2::ZERO, layer: UNDEFINED_LAYER, items: Vec::new(), length: 0.0, delay: 0.0 };
        let (mut touched, mut used, mut queue) = (BTreeSet::new(), BTreeSet::new(), VecDeque::from([start]));
        seen[start] = true;
        while let Some(node) = queue.pop_front() {
            for &index in &self.near[node] {
                let edge = &self.edges[index];
                if used.insert(index) {
                    stub.length += edge.length;
                    stub.delay += edge.delay;
                    stub.items.extend(edge.item);
                    if stub.layer == UNDEFINED_LAYER {
                        stub.layer = edge.layer;
                    }
                }
                let next = edge.other(node);
                if trunk.contains(&next) {
                    touched.insert(next);
                } else if !std::mem::replace(&mut seen[next], true) {
                    queue.push_back(next);
                }
            }
        }
        (touched, stub)
    }
}

impl Measure<'_> {
    fn stats(&self, item: ItemId) -> LengthDelayStats {
        let plain = PathOptimisations { optimise_vias: false, merge_tracks: false, optimise_traces_in_pads: false, infer_via_in_pad: false };
        let net_class = project_net_class(self.board, item);
        let record = length_calculation_item(self.board.board, &self.records, self.board.connectivity, cn_item(item).expect("copper"), Some(&net_class));
        self.calc.calculate_length_details(&mut [record], plain, None, None, LengthDelayLayerOpt::NoLayerDetail, LengthDelayDomainOpt::WithDelayDetail)
    }

    pub fn bridge_delay_per_mm(&self, chain: &NetChain) -> f64 {
        let board = self.board;
        let classes = (0..board.board.tracks.len() as u32).map(ItemId::Track).filter(|item| item.net(board.board).is_some_and(|net| board.board.in_net_chain(net, &chain.name)));
        let profile = classes.map(|item| board.effective_net_class(item)).find(|class| class.has_tuning_profile());
        profile.and_then(|class| self.bridge_delays.get(&class.tuning_profile)).map_or(0.0, |&delay| f64::from(delay))
    }

    pub fn bridging(&self, chain: &NetChain) -> (f64, f64) {
        let bridges = self.board.board.chain_bridges(&chain.name);
        let length: f64 = bridges.iter().map(|part| part.iter().map(|bridge| bridge.length).fold(0.0, f64::max)).sum();
        (length, self.bridge_delay_per_mm(chain) * length / IU_PER_MM)
    }

    pub fn topology(&self, chain: &NetChain, items: &[ItemId]) -> Option<Topology> {
        let board = self.board;
        let pcb = board.board;
        let [first, last] = chain.pads.map(|pad| board.item_by_uuid(&pad?).filter(|item| matches!(item, ItemId::Pad { .. })));
        let (first, last) = (first?, last?);
        let mut graph = Graph::default();
        graph.pad(board, first);
        graph.pad(board, last);
        for &item in items {
            match item.view(pcb) {
                ItemRef::Track(track) => {
                    let ends = [track.start, track.end].map(|end| graph.node(end, track.layer));
                    let stats = self.stats(item);
                    let straight = f64::from(track.start.x - track.end.x).hypot(f64::from(track.start.y - track.end.y));
                    let length = track.mid.map_or(straight, |mid| ShapeArc::new(track.start, mid, track.end, track.width).length());
                    graph.edge(Edge { ends, length, delay: stats.track_delay as f64, item: Some(item), layer: track.layer });
                }
                ItemRef::Via(via) => {
                    let stack = via.layer_set(pcb.copper_layer_count, false, false).cu_stack();
                    let stats = self.stats(item);
                    let heights: Vec<f64> = stack.windows(2).map(|pair| f64::from(self.calc.stackup_height(pair[0], pair[1]))).collect();
                    let total = if stats.via_length > 0 { f64::from(stats.via_length) } else { heights.iter().sum() };
                    for (pair, &length) in stack.windows(2).zip(&heights) {
                        let share = if total > 0.0 { length / total } else { 1.0 / heights.len() as f64 };
                        let ends = [pair[0], pair[1]].map(|layer| graph.node(via.pos, layer));
                        graph.edge(Edge { ends, length, delay: stats.via_delay as f64 * share, item: Some(item), layer: pair[0] });
                    }
                }
                _ => graph.pad(board, item),
            }
        }
        let per_mm = self.bridge_delay_per_mm(chain);
        for bridge in pcb.chain_bridges(&chain.name).into_iter().flatten() {
            bridge.pads.iter().for_each(|&pad| graph.pad(board, pad));
            let common = bridge.pads[0].layer_set(pcb).and(bridge.pads[1].layer_set(pcb)).cu_stack();
            let placed = bridge.pads[0].parent_footprint().map(|footprint| pcb.footprints[footprint].layer);
            let Some(layer) = placed.filter(|layer| common.contains(layer)).or(common.first().copied()) else { continue };
            let ends = bridge.pads.map(|pad| graph.node(super::describe::item_position(board, pad), layer));
            graph.edge(Edge { ends, length: bridge.length, delay: per_mm * bridge.length / IU_PER_MM, item: None, layer });
        }
        graph.split_at_junctions(board);
        for nodes in graph.pads.values().cloned().collect::<Vec<_>>() {
            for &node in nodes.iter().skip(1) {
                let layer = graph.nodes[node].1;
                graph.edge(Edge { ends: [nodes[0], node], length: 0.0, delay: 0.0, item: None, layer });
            }
        }
        let (root, target) = (*graph.pads[&first].first()?, *graph.pads[&last].first()?);
        let reached = graph.tree(root)?;
        let mut found = Topology { length: 0.0, delay: 0.0, stubs: Vec::new() };
        let mut trunk = BTreeSet::from([target]);
        let mut at = target;
        while at != root {
            let edge = &graph.edges[reached[at]??];
            found.length += edge.length;
            found.delay += edge.delay;
            at = edge.other(at);
            trunk.insert(at);
        }
        let mut seen = vec![false; graph.nodes.len()];
        for start in 0..graph.nodes.len() {
            if reached[start].is_none() || trunk.contains(&start) || seen[start] {
                continue;
            }
            let (touched, mut stub) = graph.stub(start, &trunk, &mut seen);
            let Some(&branch) = touched.first() else { continue };
            stub.at = graph.nodes[branch].0;
            if stub.layer == UNDEFINED_LAYER {
                stub.layer = graph.nodes[branch].1;
            }
            found.stubs.push(stub);
        }
        Some(found)
    }
}

pub(super) fn project_net_class(board: &ExprBoard, item: ItemId) -> ProjectNetClass {
    let effective = board.effective_net_class(item);
    ProjectNetClass {
        name: effective.name(),
        tuning_profile: effective.has_tuning_profile().then(|| effective.tuning_profile.clone()),
        ..ProjectNetClass::default()
    }
}
