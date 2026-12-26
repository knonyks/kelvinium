// Port of KiCad 11.0.0-rc1 pcbnew/drc/drc_test_provider_matched_length.cpp (chainTopologyFor, zoneUnionFor,
// checkStubLengths, checkReturnPath and the net chain part of runInternal) and
// pcbnew/drc/drc_test_provider_net_chain_tuning_profiles.cpp.

use std::collections::{BTreeMap, BTreeSet};

use crate::geom::corner_strategy::CornerStrategy;
use crate::geom::shape::{ErrorLoc, ARC_HIGH_DEF};
use crate::geom::shape_poly_set::ShapePolySet;
use crate::geom::V2;
use crate::libeval::drc_rule::{DrcConstraintType, Severity};
use crate::libeval::units::wild_compare_string;

use super::super::expr::item::ItemId;
use super::super::expr::ExprBoard;
use super::super::layer::UNDEFINED_LAYER;
use super::super::net_chain::NetChain;
use super::chain_topology::{Measure, Topology};
use super::code::DrcCode;
use super::describe::item_position;
use super::engine::Constraint;
use super::geometry::zone_outline_poly_set;
use super::matched_length::{check_lengths, data_type, find_constraint, is_time_domain, length_records, Connection};
use super::provider::{BoardState, DrcRun};
use super::report::{MarkerLayer, Violation};

pub(super) const OF_CHAINS: [DrcConstraintType; 3] = [DrcConstraintType::NetChainLength, DrcConstraintType::NetChainStubLength, DrcConstraintType::NetChainReturnPath];

pub(super) struct ChainChecks<'a> {
    measure: Measure<'a>,
    topologies: BTreeMap<String, Option<Topology>>,
}

fn constraint_of(run: &DrcRun, rule: usize, ty: DrcConstraintType) -> Option<Constraint> {
    find_constraint(run, rule, ty).filter(|constraint| constraint.severity(run.engine) != Severity::Ignore)
}

fn chains_of<'b>(board: &ExprBoard<'b>, connections: &[Connection]) -> BTreeMap<&'b str, &'b NetChain> {
    connections.iter().filter_map(|connection| board.board.net_chain(connection.netcode)).map(|chain| (chain.name.as_str(), chain)).collect()
}

impl<'a> ChainChecks<'a> {
    pub fn new(board: &'a ExprBoard<'a>, state: &'a BoardState) -> ChainChecks<'a> {
        let records = length_records(board, std::iter::empty());
        ChainChecks { measure: Measure { board, calc: &state.length_calculation, records, bridge_delays: &state.chain_bridge_delays }, topologies: BTreeMap::new() }
    }

    fn topology(&mut self, chain: &NetChain) -> Option<&Topology> {
        if !self.topologies.contains_key(&chain.name) {
            let pcb = self.measure.board.board;
            let pads = (0..).zip(&pcb.footprints).flat_map(|(footprint, data)| (0..data.pads.len() as u32).map(move |pad| ItemId::Pad { footprint, pad }));
            let copper = (0..pcb.tracks.len() as u32).map(ItemId::Track).chain(pads);
            let items: Vec<ItemId> = copper.filter(|item| item.net(pcb).is_some_and(|net| pcb.in_net_chain(net, &chain.name))).collect();
            self.measure.records = length_records(self.measure.board, items.iter());
            let found = self.measure.topology(chain, &items);
            self.topologies.insert(chain.name.clone(), found);
        }
        self.topologies[&chain.name].as_ref()
    }

    pub fn lengths(&mut self, run: &mut DrcRun, rule: usize, connections: &[Connection]) {
        let Some(constraint) = constraint_of(run, rule, DrcConstraintType::NetChainLength) else { return };
        let pcb = run.board.board;
        for (name, chain) in chains_of(run.board, connections) {
            let members: Vec<&Connection> = connections.iter().filter(|connection| pcb.in_net_chain(connection.netcode, name)).collect();
            let mut whole = members[0].clone();
            whole.netname = name.to_owned();
            whole.items = members.iter().flat_map(|member| &member.items).copied().collect();
            whole.items.sort_by_key(|item| item.uuid(pcb));
            (whole.total, whole.total_delay) = match self.topology(chain) {
                Some(topology) => (topology.length, topology.delay),
                None => {
                    let bridging = self.measure.bridging(chain);
                    members.iter().fold(bridging, |(total, delay), member| (total + member.total, delay + member.total_delay))
                }
            };
            check_lengths(run, &constraint, &[whole]);
        }
    }

    pub fn stubs(&mut self, run: &mut DrcRun, rule: usize, connections: &[Connection]) {
        let Some(constraint) = constraint_of(run, rule, DrcConstraintType::NetChainStubLength) else { return };
        let pcb = run.board.board;
        let value = constraint.value;
        let out_of_range = |measured: f64| (value.has_max() && measured > f64::from(value.max())) || (value.has_min() && measured < f64::from(value.min()));
        let mut found: Vec<(Vec<ItemId>, V2, super::super::layer::PcbLayerId, f64, String)> = Vec::new();
        let mut handled = BTreeSet::new();
        for (name, chain) in chains_of(run.board, connections) {
            let Some(topology) = self.topology(chain) else { continue };
            handled.insert(name);
            for stub in &topology.stubs {
                let measured = if is_time_domain(&constraint) { stub.delay } else { stub.length };
                found.push((stub.items.clone(), stub.at, stub.layer, measured, format!("net chain '{name}'")));
            }
        }
        for connection in connections {
            let Some(chain) = pcb.net_chain(connection.netcode).filter(|chain| !handled.contains(chain.name.as_str())) else { continue };
            let ends = chain.pads.iter().flatten().filter_map(|pad| run.board.item_by_uuid(pad)?.net(pcb));
            if ends.into_iter().any(|net| net == connection.netcode) {
                continue;
            }
            let first = connection.items[0];
            let place = format!("net chain '{}' on net '{}'", chain.name, connection.netname);
            found.push((connection.items.clone(), item_position(run.board, first), first.layer(pcb), connection.measure(&constraint), place));
        }
        for (items, at, layer, measured, place) in found.into_iter().filter(|stub| out_of_range(stub.3)) {
            let mut violation = run.item(DrcCode::NetChainStubTooLong, &items, at, layer);
            violation.message = format!("Stub length ({}) out of range for {place}.", run.message_text_of(measured, data_type(&constraint)));
            violation.rule = run.violating_rule(&constraint);
            run.report_violation(violation);
        }
    }

    pub fn return_paths(&self, run: &mut DrcRun, rule: usize, connections: &[Connection]) {
        let Some(constraint) = constraint_of(run, rule, DrcConstraintType::NetChainReturnPath) else { return };
        let Some([layer_name, net]) = run.engine.rules[rule].find_constraint(DrcConstraintType::NetChainReturnPath).and_then(|source| source.reference.as_deref()) else { return };
        let Some(layer) = run.board.layer_choices.layer_id(layer_name) else { return };
        let pcb = run.board.board;
        let mut copper = ShapePolySet::new();
        for zone in pcb.zones.iter().filter(|zone| zone.layers.contains(layer) && !zone.is_rule_area) {
            if net.is_empty() || wild_compare_string(net, pcb.net_name(zone.net), false) {
                let filled = zone.fill_poly_set(layer);
                copper.boolean_add(&if filled.outline_count() > 0 { filled } else { zone_outline_poly_set(zone) });
            }
        }
        copper.simplify();
        for name in chains_of(run.board, connections).into_keys() {
            let mut bare: Vec<(ItemId, ShapePolySet)> = Vec::new();
            let mut items: Vec<ItemId> = connections.iter().filter(|connection| pcb.in_net_chain(connection.netcode, name)).flat_map(|connection| connection.items.clone()).collect();
            items.retain(|item| matches!(item.view(pcb), crate::properties::ItemRef::Track(_)));
            items.sort();
            for item in items {
                let mut shape = ShapePolySet::new();
                run.board.transform_shape_to_polygon(item, &mut shape, item.layer(pcb), 0, ARC_HIGH_DEF, ErrorLoc::Inside);
                shape.boolean_subtract(&copper);
                shape.simplify();
                bare.extend((0..shape.outline_count()).map(|index| (item, ShapePolySet::from_polygon(shape.cpolygon(index)))));
            }
            for group in touching(&bare) {
                let mut region = ShapePolySet::new();
                group.iter().for_each(|&index| region.boolean_add(&bare[index].1));
                region.simplify();
                let items: BTreeSet<ItemId> = group.iter().map(|&index| bare[index].0).collect();
                let items: Vec<ItemId> = items.into_iter().collect();
                let mut violation = run.item(DrcCode::NetChainReturnPathBreak, &items, region.bbox(0).centre(), items[0].layer(pcb));
                violation.message = format!("Net chain '{name}' has no copper return path on reference layer '{layer_name}'.");
                if !net.is_empty() {
                    violation.message += &format!(" (net '{net}')");
                }
                violation.rule = run.violating_rule(&constraint);
                run.report_violation(violation);
            }
        }
    }
}

fn touching(regions: &[(ItemId, ShapePolySet)]) -> Vec<Vec<usize>> {
    let mut groups: Vec<Vec<usize>> = Vec::new();
    for (index, (_, region)) in regions.iter().enumerate() {
        let mut grown = region.clone();
        grown.inflate(1, CornerStrategy::RoundAllCorners, ARC_HIGH_DEF, false);
        let meets = |&other: &usize| {
            let mut shared = grown.clone();
            shared.boolean_intersection(&regions[other].1);
            shared.outline_count() > 0
        };
        let (joined, apart): (Vec<_>, Vec<_>) = groups.into_iter().partition(|group| group.iter().any(meets));
        groups = apart;
        groups.push(joined.into_iter().flatten().chain([index]).collect());
    }
    groups
}

pub(super) fn check_tuning_profiles(run: &mut DrcRun) {
    let pcb = run.board.board;
    let mut profiles: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
    for (net, class) in (0..).zip(&run.board.net_classes) {
        if let Some(chain) = pcb.net_chain(net) {
            profiles.entry(&chain.name).or_default().insert(&class.tuning_profile);
        }
    }
    for (chain, _) in profiles.into_iter().filter(|(_, profiles)| profiles.len() > 1) {
        let mut violation = Violation::new(DrcCode::NetChainTuningProfiles, Vec::new(), V2::ZERO, MarkerLayer::Board(UNDEFINED_LAYER));
        violation.message = format!("Net chain {chain} nets have multiple tuning profiles assigned");
        run.report_violation(violation);
    }
}
