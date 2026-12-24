// Port of KiCad 11.0.0-rc1 eeschema/erc/erc.cpp (TestPinMap) with ExtractPinMapFacts and the pin map candidates of
// eeschema/connectivity/conn_facts.cpp, ENGINE::UnmappedPinCandidates of eeschema/connectivity/conn_engine_erc.cpp
// and SCH_PIN::HasIdentityPad of eeschema/sch_pin.cpp.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use crate::sch::connectivity::items::{expand_stacked_pin_notation, symbol_pins};
use crate::sch::field::FieldId;
use crate::sch::lib_symbol::{LibItem, PinType};

use super::Erc;
use super::item::{ErcCode, ErcItem, ItemRef};
use super::library::Libraries;

fn has_identity_pad(pin: &str, pads: &BTreeSet<String>) -> bool {
    let (numbers, valid) = expand_stacked_pin_notation(pin);
    pads.contains(pin) || valid && numbers.iter().any(|number| pads.contains(number))
}

impl Erc<'_, '_> {
    pub(super) fn test_pin_map(&mut self, libraries: &mut Libraries) {
        let design = self.netlist.design;
        let mut pad_cache: HashMap<String, BTreeSet<String>> = HashMap::new();
        let mut pads_of = |footprint: &str| pad_cache.entry(footprint.to_owned()).or_insert_with(|| libraries.footprint_pads(footprint)).clone();
        let mut screens = Vec::new();
        for &sheet in &self.netlist.loaded.hierarchy {
            let screen = design.sheets[sheet].screen;
            if !screens.contains(&screen) {
                screens.push(screen);
            }
        }
        for screen in screens {
            let Some(maps) = design.screen(screen).kicad11.as_deref().map(|origin| origin.pin_maps()) else { continue };
            let mut markers = Vec::new();
            for index in self.screen_symbols(screen) {
                let symbol = design.symbol(screen, index);
                let (Some((named, footprints)), Some(lib)) = (maps.library(&symbol.sch_symbol_library_name()), design.lib_symbol(screen, symbol)) else { continue };
                let pin_numbers: BTreeSet<&str> = lib.items.iter().filter_map(|item| if let LibItem::Pin(pin) = item { Some(pin.number.as_str()) } else { None }).collect();
                let jumpered = |a: &str, b: &str| lib.jumper_pin_groups.iter().any(|group| group.contains(a) && group.contains(b));
                let mut add = |code: ErcCode, message: String| markers.push((ErcItem::new(code).message(message).item(ItemRef::whole(screen, index)), symbol.position));
                for (name, entries) in named {
                    if self.enabled(ErcCode::PinMapStalePin) {
                        for (pin, _) in entries.iter().filter(|(pin, _)| !pin_numbers.contains(pin.as_str())) {
                            add(ErcCode::PinMapStalePin, format!("Pin map '{name}' references unknown symbol pin '{pin}'"));
                        }
                    }
                    if self.enabled(ErcCode::PinMapDuplicatePad) {
                        let mut pad_to_pin: BTreeMap<String, &str> = BTreeMap::new();
                        for &pin in pin_numbers.iter().filter(|&&pin| !entries.iter().any(|(other, _)| other == pin)) {
                            pad_to_pin.insert(pin.to_owned(), pin);
                        }
                        for (pin, pads) in entries {
                            for pad in expand_stacked_pin_notation(pads).0 {
                                match pad_to_pin.get(&pad) {
                                    None => {
                                        pad_to_pin.insert(pad, pin);
                                    }
                                    Some(&other) if other != pin && !jumpered(other, pin) => {
                                        add(ErcCode::PinMapDuplicatePad, format!("Symbol pins '{other}' and '{pin}' both map to pad '{pad}'"));
                                    }
                                    Some(_) => {}
                                }
                            }
                        }
                    }
                }
                if self.enabled(ErcCode::PinMapBadPad) {
                    for (footprint, map_name) in footprints {
                        let Some((_, entries)) = named.iter().find(|(name, _)| name == map_name) else { continue };
                        let pads = pads_of(footprint);
                        if pads.is_empty() {
                            continue;
                        }
                        for (_, pad_text) in entries {
                            for pad in expand_stacked_pin_notation(pad_text).0.into_iter().filter(|pad| !pads.contains(pad)) {
                                add(ErcCode::PinMapBadPad, format!("Pin map '{map_name}' references pad '{pad}' not present on footprint '{footprint}'"));
                            }
                        }
                    }
                }
            }
            for (item, position) in markers {
                self.add_marker(item, position, screen);
            }
        }
        if !self.enabled(ErcCode::PinMapUnmappedPin) {
            return;
        }
        let variant = self.netlist.loaded.schematic.variants.get_current_variant().to_owned();
        for &sheet in &self.netlist.loaded.hierarchy {
            let screen = design.sheets[sheet].screen;
            let mut markers = Vec::new();
            for index in self.screen_symbols(screen) {
                let symbol = design.symbol(screen, index);
                let library_name = symbol.sch_symbol_library_name();
                let Some((maps, found)) = self.netlist.pin_map_override(screen, index, sheet, &variant) else { continue };
                if maps.library(&library_name).is_none_or(|(_, footprints)| footprints.is_empty()) {
                    continue;
                }
                let Some(field) = symbol.fields.iter().find(|field| field.id == FieldId::Footprint) else { continue };
                let footprint = design.symbol_field_text(screen, symbol, field, sheet);
                if footprint.is_empty() {
                    continue;
                }
                let graph = &self.netlist.graph;
                for pin in symbol_pins(&graph.table, design, screen, index, symbol, sheet) {
                    let data = graph.table.items[pin].pin.as_ref().expect("a pin item has pin data");
                    if maps.mapped_pad(&library_name, &found, &footprint, &data.number).is_some() {
                        continue;
                    }
                    let ignores_dangling = matches!(data.electrical, PinType::Nc | PinType::Nic);
                    if !ignores_dangling && self.dangling.start[pin] {
                        continue;
                    }
                    let pads = pads_of(&footprint);
                    if pads.is_empty() || has_identity_pad(&data.number, &pads) {
                        continue;
                    }
                    let message = format!("Pin '{}' is connected but maps to no pad on footprint '{footprint}'", data.number);
                    let item = ErcItem::new(ErcCode::PinMapUnmappedPin).message(message).item(graph.item_ref(pin)).sheet_specific(sheet).sheets(sheet, None);
                    markers.push((item, graph.table.items[pin].start));
                }
            }
            for (item, position) in markers {
                self.add_marker(item, position, screen);
            }
        }
    }
}
