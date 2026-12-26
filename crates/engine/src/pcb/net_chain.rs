// Port of KiCad 11.0.0-rc1 pcbnew/pcb_io/kicad_sexpr/pcb_io_kicad_sexpr_parser.cpp (parseNET_CHAINS_SECTION) with the
// net chain section of pcb_io_kicad_sexpr.cpp, and pcbnew/net_chain_bridging.cpp.

use crate::geom::V2;
use crate::jobs::bom_strings::value_string_compare;
use crate::kiid::Kiid;

use super::board::Board;
use super::expr::item::ItemId;
use super::lexer::Result;
use super::out::{quote, Out};
use super::parser::Parser;

#[derive(Debug, Clone, PartialEq, Default)]
pub struct NetChain {
    pub name: String,
    pub nets: Vec<String>,
    pub pads: [Option<Kiid>; 2],
}

pub(crate) struct Bridge {
    pub pads: [ItemId; 2],
    pub length: f64,
}

impl Board {
    pub fn net_chain(&self, net: i32) -> Option<&NetChain> {
        let name = self.nets.get(usize::try_from(net).ok()?)?;
        self.legacy.net_chains.iter().find(|chain| !chain.name.is_empty() && chain.nets.contains(name))
    }

    pub(crate) fn in_net_chain(&self, net: i32, chain: &str) -> bool {
        self.net_chain(net).is_some_and(|found| found.name == chain)
    }

    pub fn chain_nets(&self, chain: &str) -> Vec<i32> {
        (0..self.nets.len() as i32).filter(|&net| self.in_net_chain(net, chain)).collect()
    }

    pub(crate) fn chain_bridges(&self, chain: &str) -> Vec<Vec<Bridge>> {
        let nets = self.chain_nets(chain);
        let of_footprint = |(footprint, data): (u32, &super::shared::Shared<super::footprint::Footprint>)| {
            let pads: Vec<(u32, i32, V2)> = (0..).zip(&data.pads).filter(|(_, pad)| nets.contains(&pad.net)).map(|(index, pad)| (index, pad.net, pad.pos)).collect();
            let ends = pads.iter().enumerate().flat_map(|(first, a)| pads[first + 1..].iter().map(move |b| (a, b)));
            ends.filter(|(a, b)| a.1 != b.1)
                .map(|(a, b)| Bridge {
                    pads: [a.0, b.0].map(|pad| ItemId::Pad { footprint, pad }),
                    length: f64::from(a.2.x - b.2.x).hypot(f64::from(a.2.y - b.2.y)),
                })
                .collect()
        };
        (0..).zip(&self.footprints).map(of_footprint).filter(|bridges: &Vec<Bridge>| !bridges.is_empty()).collect()
    }
}

impl Parser<'_> {
    pub(super) fn parse_net_chains(&mut self) -> Result<()> {
        while self.next_list()? {
            if !self.is("net_chain") {
                self.skip_current()?;
                continue;
            }
            let mut chain = NetChain::default();
            let mut pads = Vec::new();
            while self.next_list()? {
                match self.text().as_str() {
                    "name" => chain.name = self.closing(Self::parse_text)?,
                    "members" => self.parse_chain_members(&mut chain.nets)?,
                    "terminal_pad" => pads.push(self.parse_uuid()?),
                    _ => self.skip_current()?,
                }
            }
            for (slot, pad) in chain.pads.iter_mut().zip(pads) {
                *slot = Some(pad);
            }
            let chains = &mut self.board_mut().legacy.net_chains;
            for earlier in chains.iter_mut() {
                earlier.nets.retain(|net| !chain.nets.contains(net));
            }
            match chains.iter_mut().find(|earlier| earlier.name == chain.name) {
                Some(earlier) => earlier.nets.append(&mut chain.nets),
                None => chains.push(chain),
            }
        }
        Ok(())
    }

    fn parse_chain_members(&mut self, nets: &mut Vec<String>) -> Result<()> {
        while self.next_list()? {
            let wrapped = self.is("member");
            if wrapped {
                self.next_list()?;
            }
            if self.is("net") {
                let name = self.closing(Self::parse_text)?;
                let known = &self.board_mut().nets;
                let by_code = || name.parse::<usize>().ok().and_then(|code| known.get(code).cloned());
                nets.extend(if known.contains(&name) { Some(name) } else { by_code() });
            } else {
                self.skip_current()?;
            }
            if wrapped {
                self.need_right()?;
            }
        }
        Ok(())
    }
}

impl Out<'_> {
    pub(super) fn format_net_chains(&mut self, board: &Board) {
        let mut chains: Vec<(&str, Vec<&String>, Vec<Kiid>)> = Vec::new();
        for chain in &board.legacy.net_chains {
            let nets: Vec<&String> = board.nets.iter().filter(|net| chain.nets.contains(net)).collect();
            let known = |pad: &Kiid| board.footprints.iter().flat_map(|footprint| &footprint.pads).any(|found| found.uuid == *pad);
            let pads: Vec<Kiid> = chain.pads.iter().flatten().copied().filter(known).collect();
            if !chain.name.is_empty() && !nets.is_empty() {
                chains.push((&chain.name, nets, pads));
            } else if !pads.is_empty() {
                chains.extend(nets.into_iter().map(|net| (net.as_str(), vec![net], pads.clone())));
            }
        }
        if chains.is_empty() {
            return;
        }
        chains.sort_by(|a, b| value_string_compare(a.0, b.0).cmp(&0));
        self.print("(net_chains");
        for (name, nets, pads) in chains {
            self.print(&format!(" (net_chain (name {}) (members", quote(name)));
            nets.iter().for_each(|net| self.print(&format!(" (net {})", quote(net))));
            self.print(")");
            pads.iter().for_each(|pad| self.print(&format!(" (terminal_pad {})", quote(&pad.to_string()))));
            self.print(")");
        }
        self.print(")");
    }
}
