// Port of KiCad 11.0.0-rc1 eeschema/erc/erc.cpp (the net chain parts of testCapturedPinToPin).

use crate::sch::connectivity::items::{ItemId, ItemType};
use crate::sch::lib_symbol::{PinType, str_num_cmp};

use super::Erc;
use super::describe::pin_type_text;
use super::item::{ErcCode, ErcItem};
use super::settings::PinError;

impl Erc<'_, '_> {
    fn pins_of_net(&self, name: &str) -> Vec<(ItemId, usize)> {
        let graph = &self.netlist.graph;
        let subgraphs = graph.net_map.iter().filter(|((net, _), _)| net == name).flat_map(|(_, subgraphs)| subgraphs);
        subgraphs.flat_map(|&subgraph| graph.subgraphs[subgraph].items.iter().map(move |&item| (item, graph.subgraphs[subgraph].sheet))).filter(|&(item, _)| graph.item(item).ty == ItemType::Pin).collect()
    }

    pub(super) fn is_driven_through_chain(&self, net: &str) -> bool {
        let chain = self.netlist.net_chains.iter().find(|chain| chain.nets.contains(net));
        chain.is_some_and(|chain| {
            chain.nets.iter().filter(|name| *name != net).any(|name| {
                self.pins_of_net(name).iter().any(|&(pin, _)| self.netlist.graph.item(pin).pin.as_ref().is_some_and(|pin| pin.electrical == PinType::PowerOut))
            })
        })
    }

    pub(super) fn test_pins_across_chains(&mut self) {
        let (graph, design) = (&self.netlist.graph, self.netlist.design);
        let mut markers = Vec::new();
        for chain in &self.netlist.net_chains {
            let mut pins = Vec::new();
            for net in &chain.nets {
                for (id, sheet) in self.pins_of_net(net) {
                    let item = graph.item(id);
                    let data = item.pin.as_ref().expect("a pin item has pin data");
                    let reference = design.symbol_ref(item.screen, design.symbol(item.screen, item.index), sheet, false);
                    pins.push((reference, &data.number, data.electrical, id, sheet, net));
                }
            }
            pins.sort_by(|a, b| str_num_cmp(&a.0, &b.0).then_with(|| str_num_cmp(a.1, b.1)).then_with(|| (a.4, a.3).cmp(&(b.4, b.3))));
            for (index, a) in pins.iter().enumerate() {
                for b in pins[index + 1..].iter().filter(|b| b.5 != a.5) {
                    let code = match self.settings.pin_map_value(a.2, b.2) {
                        PinError::Ok => continue,
                        PinError::Warning => ErcCode::PinToPinWarning,
                        _ => ErcCode::PinToPinError,
                    };
                    if !self.settings.is_test_enabled(code) {
                        continue;
                    }
                    let message = format!("Pins of type {} and {} are connected via net chain {}", pin_type_text(a.2), pin_type_text(b.2), chain.name);
                    let item = ErcItem::new(code).items(Some(graph.item_ref(a.3)), Some(graph.item_ref(b.3))).sheet_specific(a.4).sheets(a.4, Some(b.4)).message(message);
                    markers.push((item, graph.item(a.3).start, design.sheets[a.4].screen));
                }
            }
        }
        for (item, position, screen) in markers {
            self.add_marker(item, position, screen);
        }
    }
}
