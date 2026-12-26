// Port of KiCad 11.0.0-rc1 eeschema/sch_io/kicad_sexpr/sch_io_kicad_sexpr_parser.cpp (parseSchNetChain and the
// passthrough token of a symbol).

use std::collections::{BTreeMap, BTreeSet, HashMap};

use crate::kiid::Kiid;
use crate::sexpr::List;

#[derive(Debug, Clone, PartialEq, Default)]
pub struct SavedChain {
    pub ends: Option<[(String, String); 2]>,
    pub net_class: String,
    pub color: Option<[u8; 4]>,
    pub nets: BTreeSet<String>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Passthrough {
    Block,
    Force,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct SavedChains {
    pub chains: BTreeMap<String, SavedChain>,
    pub passthrough: HashMap<Kiid, Passthrough>,
}

fn text(list: &List, index: usize) -> String {
    list.atom(index).map(|atom| atom.text().into_owned()).unwrap_or_default()
}

fn color(list: &List) -> Option<[u8; 4]> {
    let value = |index: usize| text(list, index).parse::<f64>().unwrap_or_default();
    let color = [value(0), value(1), value(2), value(3) * 255.0].map(|channel| channel.round() as u8);
    (color != [0; 4]).then_some(color)
}

impl SavedChains {
    pub(super) fn read(tree: &List) -> SavedChains {
        let mut saved = SavedChains::default();
        for chain in tree.children().filter(|child| child.name() == "net_chain") {
            let entry = saved.chains.entry(text(chain, 0)).or_default();
            let end = |name: &str| chain.child(name).map(|end| (text(end, 0), text(end, 1))).filter(|(reference, _)| !reference.is_empty());
            entry.ends = end("from").zip(end("to")).map(|(from, to)| [from, to]).or(entry.ends.take());
            if let Some(class) = chain.child("net_class") {
                entry.net_class = text(class, 0);
            }
            entry.color = chain.child("color").and_then(color).or(entry.color);
            if let Some(nets) = chain.child("nets") {
                entry.nets = (0..).map_while(|index| nets.atom(index)).map(|net| net.text().into_owned()).collect();
            }
        }
        for symbol in tree.children().filter(|child| child.name() == "symbol") {
            let uuid = symbol.child("uuid").and_then(|uuid| Kiid::parse(&text(uuid, 0)));
            let mode = symbol.child("passthrough").and_then(|mode| match text(mode, 0).to_lowercase().as_str() {
                "block" => Some(Passthrough::Block),
                "force" => Some(Passthrough::Force),
                _ => None,
            });
            saved.passthrough.extend(uuid.zip(mode));
        }
        saved
    }
}
