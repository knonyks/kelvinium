// Port of KiCad 11.0.0-rc1 pcbnew/netlist_reader/board_netlist_updater.cpp (ApplyChainAssignments, ApplyChainNetclasses
// and the terminal pad part of UpdateNetlist).

use std::collections::BTreeSet;

use serde_json::Value;

use crate::core::CommandError;
use crate::core::commit::Commit;
use crate::kiid::Kiid;
use crate::pcb::item_bbox::footprint_bbox;
use crate::pcb::net_chain::NetChain;
use crate::pcb::netlist_reader::{Netlist, NetlistChain};

use super::board_netlist_updater::{ReportRow, Severity, Updater};

impl Updater<'_> {
    pub(super) fn update_net_chains(&mut self, netlist: &Netlist) {
        if self.board.kicad11.is_none() {
            return;
        }
        let of_net = |net: &str| netlist.net_chains.iter().rfind(|chain| chain.nets.iter().any(|name| name == net));
        let old = std::mem::take(&mut self.board.legacy.net_chains);
        let old_chain = |net: &str| old.iter().find(|chain| chain.nets.iter().any(|name| name == net));
        for net in &self.board.nets.clone() {
            if let Some(previous) = old_chain(net).filter(|_| of_net(net).is_none()) {
                let message = format!("Net chain assignment '{}' on net '{net}' cleared by netlist update.", previous.name);
                self.report(ReportRow::new(Severity::Warning, "clear_net_chain", message).change(previous.name.clone(), ""));
            }
        }
        let mut chains = Vec::new();
        for chain in &netlist.net_chains {
            let nets: Vec<String> = self.board.nets.iter().filter(|net| of_net(net).is_some_and(|found| found.name == chain.name)).cloned().collect();
            let holds = |pad: Kiid| self.board.footprints.iter().flat_map(|footprint| &footprint.pads).any(|found| found.uuid == pad && nets.iter().any(|net| net == self.net_name(found.net)));
            let kept = old.iter().find(|previous| previous.name == chain.name).map(|previous| previous.pads).unwrap_or_default();
            let pads = [0, 1].map(|end| self.end_pad(chain, end).filter(|&pad| holds(pad)).or(kept[end].filter(|&pad| holds(pad))));
            if !nets.is_empty() {
                chains.push(NetChain { name: chain.name.clone(), nets, pads });
            }
        }
        self.board.legacy.net_chains = chains;
    }

    fn end_pad(&self, chain: &NetlistChain, end: usize) -> Option<Kiid> {
        let (reference, number) = chain.ends.get(end)?;
        let footprint = self.board.footprints.iter().find(|footprint| footprint.reference() == reference)?;
        let area = footprint_bbox(&self.board, footprint, true)?;
        let to_edge = |at: crate::geom::V2| [at.x - area.left(), area.right() - at.x, at.y - area.top(), area.bottom() - at.y].into_iter().min();
        footprint.pads.iter().filter(|pad| pad.number == *number).min_by_key(|pad| (to_edge(pad.pos), pad.uuid)).map(|pad| pad.uuid)
    }
}

pub(super) fn stage_chain_classes(commit: &mut Commit, netlist: &Netlist) -> Result<(), CommandError> {
    let known: BTreeSet<&str> = commit.design().pcb().legacy.net_chains.iter().map(|chain| chain.name.as_str()).collect();
    if commit.design().pcb().kicad11.is_none() || commit.project().is_none() || (known.is_empty() && netlist.net_chains.is_empty()) {
        return Ok(());
    }
    let of_chains = |class: fn(&NetlistChain) -> &String| -> Value {
        netlist.net_chains.iter().filter(|chain| !class(chain).is_empty()).map(|chain| (chain.name.clone(), Value::from(class(chain).clone()))).collect::<serde_json::Map<_, _>>().into()
    };
    let (classes, net_classes) = (of_chains(|chain| &chain.class), of_chains(|chain| &chain.net_class));
    commit.edit_project(|file| {
        for (key, value) in [("net_settings.net_chain_classes", classes), ("net_settings.net_chain_netclasses", net_classes)] {
            if file.get(key).is_some() || value.as_object().is_some_and(|value| !value.is_empty()) {
                file.set(key, value);
            }
        }
        Ok(())
    })
}
