// Port of KiCad 11.0.0-rc1 eeschema/connectivity/conn_netchain_manager.cpp (buildBridgeAdjacency, GetBridgeSymbols,
// and the parts of rebuild that name the possible net chains and restore those saved in the file) and SCH_NETCHAIN::MakeKey (eeschema/sch_netchain.cpp).

use std::collections::{BTreeMap, BTreeSet, HashMap};

use crate::geom::V2;
use crate::kicad11::{Passthrough, SavedChain};
use crate::kiid::Kiid;
use crate::sch::label::LabelKind;
use crate::sch::screen::SchItem;

use super::graph::ConnectionGraph;
use super::items::{ItemType, symbol_pins};

const SYNTHETIC: &str = "__SG_";
const KEPT_NETS: usize = 4;

#[derive(Debug, Clone, PartialEq)]
pub struct NetChain {
    pub name: String,
    pub nets: BTreeSet<String>,
    pub ends: [(String, String); 2],
    pub net_class: String,
    pub color: Option<[u8; 4]>,
}

impl NetChain {
    pub fn named_nets(&self) -> impl Iterator<Item = &String> {
        self.nets.iter().filter(|net| !net.starts_with(SYNTHETIC))
    }
}

struct Pin {
    position: V2,
    power: bool,
    number: String,
    name: String,
    key: String,
}

struct Part {
    uuid: Kiid,
    reference: String,
    screen: usize,
    passthrough: Option<Passthrough>,
    pins: Vec<Pin>,
}

type Adjacency = BTreeMap<String, Vec<String>>;

fn parts(graph: &ConnectionGraph) -> Vec<Part> {
    let design = graph.design;
    let mut parts = Vec::new();
    for (sheet, info) in design.sheets.iter().enumerate() {
        let screen = design.screen(info.screen);
        for (index, item) in screen.items.iter().enumerate() {
            let SchItem::Symbol(symbol) = item else { continue };
            let pin = |id: usize| {
                let item = graph.item(id);
                let data = item.pin.as_ref().expect("a pin item has pin data");
                let (name, key) = match graph.connection(id, sheet) {
                    Some(connection) => {
                        let name = graph.conns.name(connection, false).to_owned();
                        let code = graph.subgraph_for_item(id).map_or(0, |subgraph| graph.subgraphs[subgraph].code);
                        let key = if name.is_empty() || name.contains("<NO NET>") { format!("{SYNTHETIC}{code}") } else { name.clone() };
                        (name, key)
                    }
                    None => Default::default(),
                };
                let power = data.is_power() || data.parent_global_power || data.parent_local_power;
                Pin { position: item.start, power, number: data.number.clone(), name, key }
            };
            parts.push(Part {
                uuid: symbol.uuid,
                reference: design.symbol_ref(info.screen, symbol, sheet, false),
                screen: info.screen,
                passthrough: screen.net_chains.passthrough.get(&symbol.uuid).copied(),
                pins: symbol_pins(&graph.table, design, info.screen, index, symbol, sheet).into_iter().map(pin).collect(),
            });
        }
    }
    parts
}

fn wires_at<'w>(wires: &'w [(V2, V2)], pin: &Pin) -> impl Iterator<Item = &'w (V2, V2)> {
    let at = pin.position;
    wires.iter().filter(move |(start, end)| {
        (start.y == end.y && at.y == start.y && at.x >= start.x.min(end.x) && at.x <= start.x.max(end.x))
            || (start.x == end.x && at.x == start.x && at.y >= start.y.min(end.y) && at.y <= start.y.max(end.y))
    })
}

fn bridges(part: &Part, wires: &[(V2, V2)]) -> bool {
    let [a, b] = part.pins.as_slice() else { return false };
    if part.passthrough == Some(Passthrough::Block) || a.key.is_empty() || b.key.is_empty() || a.key == b.key {
        return false;
    }
    let (at_a, at_b): (Vec<_>, Vec<_>) = (wires_at(wires, a).collect(), wires_at(wires, b).collect());
    if part.passthrough == Some(Passthrough::Force) {
        return !at_a.is_empty() && !at_b.is_empty();
    }
    let in_line = |a: &(V2, V2), b: &(V2, V2)| (a.0.x == a.1.x && b.0.x == b.1.x && a.0.x == b.0.x) || (a.0.y == a.1.y && b.0.y == b.1.y && a.0.y == b.0.y);
    !a.power && !b.power && at_a.iter().any(|a| at_b.iter().any(|b| in_line(a, b)))
}

fn without(adjacency: Adjacency, removed: &BTreeSet<String>) -> Adjacency {
    let kept = adjacency.into_iter().filter(|(net, _)| !removed.contains(net));
    kept.map(|(net, others)| (net, others.into_iter().filter(|other| !removed.contains(other)).collect::<Vec<_>>())).filter(|(_, others)| !others.is_empty()).collect()
}

fn bridging<'p>(graph: &ConnectionGraph, parts: &'p [Part]) -> Vec<&'p Part> {
    let mut wires: HashMap<usize, Vec<(V2, V2)>> = HashMap::new();
    for item in graph.table.items.iter().filter(|item| item.ty == ItemType::Wire) {
        wires.entry(item.screen).or_default().push((item.start, item.end));
    }
    parts.iter().filter(|part| wires.get(&part.screen).is_some_and(|wires| bridges(part, wires))).collect()
}

fn adjacency(graph: &ConnectionGraph, parts: &[Part]) -> Adjacency {
    let power: BTreeSet<&str> = parts.iter().flat_map(|part| &part.pins).filter(|pin| pin.power).map(|pin| pin.key.as_str()).collect();
    let mut adjacency = Adjacency::new();
    let mut beside_power = BTreeSet::new();
    for part in bridging(graph, parts) {
        let [a, b] = [0, 1].map(|end| part.pins[end].key.as_str());
        if power.contains(a) || power.contains(b) {
            beside_power.extend([a, b].into_iter().filter(|net| !power.contains(net)));
            continue;
        }
        adjacency.entry(a.to_owned()).or_default().push(b.to_owned());
        adjacency.entry(b.to_owned()).or_default().push(a.to_owned());
    }
    if adjacency.len() > 2 && beside_power.len() > 2 {
        let mut degree: BTreeMap<&str, usize> = adjacency.iter().map(|(net, others)| (net.as_str(), others.len())).collect();
        let mut queue: Vec<&str> = degree.iter().filter(|(net, degree)| **degree <= 1 && beside_power.contains(*net)).map(|(net, _)| *net).collect();
        let mut removed = BTreeSet::new();
        while let Some(net) = queue.pop() {
            if !removed.insert(net.to_owned()) {
                continue;
            }
            for other in adjacency[net].iter().filter(|other| !removed.contains(*other)) {
                let left = degree.get_mut(other.as_str()).expect("a neighbour is a net");
                *left = left.saturating_sub(1);
                if *left <= 1 && beside_power.contains(other.as_str()) {
                    queue.push(other);
                }
            }
        }
        adjacency = without(adjacency, &removed);
    }
    adjacency
}

fn components(adjacency: &Adjacency) -> Vec<BTreeSet<String>> {
    let mut found: Vec<BTreeSet<String>> = Vec::new();
    for start in adjacency.keys() {
        if found.iter().any(|component| component.contains(start)) {
            continue;
        }
        let mut component = BTreeSet::from([start.clone()]);
        let mut queue = vec![start];
        while let Some(net) = queue.pop() {
            queue.extend(adjacency[net].iter().filter(|other| component.insert((*other).clone())));
        }
        found.push(component);
    }
    found
}

fn candidates(graph: &ConnectionGraph, parts: &[Part]) -> Vec<BTreeSet<String>> {
    let adjacency = adjacency(graph, parts);
    let mut stubs = BTreeSet::new();
    for component in components(&adjacency).into_iter().filter(|component| component.len() > KEPT_NETS) {
        let mut leaves: Vec<&String> = component.iter().filter(|net| matches!(adjacency[*net].as_slice(), [only] if adjacency[only].len() > 2)).collect();
        leaves.sort_by_key(|net| net.to_lowercase());
        stubs.extend(leaves.into_iter().take(component.len() - KEPT_NETS).cloned());
    }
    components(&without(adjacency, &stubs))
}

pub fn is_valid_name(name: &str) -> bool {
    !name.is_empty() && !name.contains(['"', '\'', '(', ')', ' '])
}

pub struct Survey<'g> {
    pub chains: Vec<NetChain>,
    pub possible: Vec<NetChain>,
    graph: &'g ConnectionGraph<'g>,
    parts: Vec<Part>,
}

pub fn net_chains(graph: &ConnectionGraph) -> Vec<NetChain> {
    let root = graph.design.sheets.first().map(|sheet| graph.design.screen(sheet.screen));
    let Some(saved) = root.map(|root| &root.net_chains.chains).filter(|chains| !chains.is_empty()) else { return Vec::new() };
    let parts = parts(graph);
    restored(saved, &parts, &candidates(graph, &parts))
}

impl<'g> Survey<'g> {
    pub fn new(graph: &'g ConnectionGraph<'g>) -> Survey<'g> {
        let parts = parts(graph);
        let candidates = candidates(graph, &parts);
        let saved = graph.design.sheets.first().map(|sheet| &graph.design.screen(sheet.screen).net_chains.chains);
        let chains = saved.map(|saved| restored(saved, &parts, &candidates)).unwrap_or_default();
        let taken: BTreeSet<&str> = saved.into_iter().flatten().map(|(name, _)| name.as_str()).collect();
        let free = candidates.into_iter().filter(|nets| !chains.iter().any(|chain| !chain.nets.is_disjoint(nets))).collect();
        let possible = possible(graph, &parts, free, &taken);
        Survey { chains, possible, graph, parts }
    }

    pub fn net_of(&self, end: &(String, String)) -> Option<&str> {
        let parts = self.parts.iter().filter(|part| part.reference == end.0);
        let mut pins = parts.flat_map(|part| &part.pins).filter(|pin| pin.number == end.1);
        pins.next().filter(|_| pins.next().is_none()).map(|pin| pin.key.as_str()).filter(|net| !net.is_empty())
    }

    pub fn parts_joining(&self, chain: &NetChain, net: &str) -> Vec<(usize, Kiid)> {
        let joins = |part: &&Part| part.pins.iter().any(|pin| pin.key == net) && part.pins.iter().all(|pin| chain.nets.contains(&pin.key));
        bridging(self.graph, &self.parts).into_iter().filter(joins).map(|part| (part.screen, part.uuid)).collect()
    }
}

fn possible(graph: &ConnectionGraph, parts: &[Part], free: Vec<BTreeSet<String>>, taken: &BTreeSet<&str>) -> Vec<NetChain> {
    let mut names = vec![None::<String>; free.len()];
    for (sheet, info) in graph.design.sheets.iter().enumerate() {
        for (index, item) in graph.design.screen(info.screen).items.iter().enumerate() {
            let SchItem::Label(label) = item else { continue };
            let connection = graph.table.first[info.screen][index].and_then(|id| graph.connection(id, sheet));
            let Some(connection) = connection.filter(|_| label.kind == LabelKind::Local) else { continue };
            let Some(at) = free.iter().position(|nets| nets.contains(graph.conns.name(connection, false))) else { continue };
            let name = label.text.text.strip_prefix('/').unwrap_or(&label.text.text);
            if is_valid_name(name) && !taken.contains(name) && names[at].as_deref().is_none_or(|known| name < known) {
                names[at] = Some(name.to_owned());
            }
        }
    }
    let mut numbered = (1..).map(|number| format!("NetChain{number}")).filter(|name| !taken.contains(name.as_str()));
    let mut chains = Vec::new();
    for (nets, name) in free.into_iter().zip(names) {
        let pins: Vec<(&Part, &Pin)> = parts.iter().flat_map(|part| part.pins.iter().map(move |pin| (part, pin))).filter(|(_, pin)| nets.contains(&pin.key)).collect();
        let mut farthest = None;
        for (at, (part, pin)) in pins.iter().enumerate() {
            for (other_part, other) in &pins[at + 1..] {
                let (x, y) = (i64::from(pin.position.x - other.position.x), i64::from(pin.position.y - other.position.y));
                let distance = x * x + y * y;
                if farthest.as_ref().is_none_or(|(best, _)| distance > *best) {
                    farthest = Some((distance, [(part, pin), (other_part, other)].map(|(part, pin)| (part.reference.clone(), pin.number.clone()))));
                }
            }
        }
        let Some((_, ends)) = farthest else { continue };
        let name = name.unwrap_or_else(|| numbered.next().expect("the numbers do not end"));
        chains.push(NetChain { name, nets, ends, net_class: String::new(), color: None });
    }
    chains
}

fn restored(saved: &BTreeMap<String, SavedChain>, parts: &[Part], candidates: &[BTreeSet<String>]) -> Vec<NetChain> {
    let ends_of = |saved: &SavedChain| {
        let ends = saved.ends.clone()?;
        let [a, b] = [0, 1].map(|end: usize| {
            let (reference, number) = &ends[end];
            let mut pins = parts.iter().filter(|part| part.reference == *reference).flat_map(|part| &part.pins).filter(|pin| pin.number == *number);
            pins.next().filter(|_| pins.next().is_none())
        });
        Some((ends, a?.key.as_str(), b?.key.as_str()))
    };
    let mut chains: Vec<NetChain> = Vec::new();
    let chain = |name: &str, nets: BTreeSet<String>, ends, saved: &SavedChain| NetChain { name: name.to_owned(), nets, ends, net_class: saved.net_class.clone(), color: saved.color };
    for (name, saved) in saved {
        let Some((ends, a, b)) = ends_of(saved).filter(|(_, a, b)| !a.is_empty() && !b.is_empty()) else { continue };
        if let Some(nets) = candidates.iter().find(|nets| nets.contains(a) && nets.contains(b)) {
            chains.push(chain(name, nets.clone(), ends, saved));
        }
    }
    for (name, saved) in saved {
        let known = chains.iter().any(|chain| chain.name == *name || chain.nets.iter().any(|net| saved.nets.contains(net)));
        if known || !is_valid_name(name) || !parts.iter().flat_map(|part| &part.pins).any(|pin| saved.nets.contains(&pin.name)) {
            continue;
        }
        if let Some((ends, ..)) = ends_of(saved).filter(|(_, a, b)| !a.is_empty() && !b.is_empty()) {
            chains.push(chain(name, saved.nets.clone(), ends, saved));
        }
    }
    chains
}
