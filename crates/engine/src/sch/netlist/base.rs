// Port of KiCad 10.0.8 eeschema/netlist_exporters/netlist_exporter_base.cpp, with resolvePadNumbers of KiCad 11.0.0-rc1 and
// SCH_SYMBOL::resolveDelegatedPinMapOverride (eeschema/sch_symbol.cpp).

use std::collections::HashSet;

use crate::sch::connectivity::design::Design;
use crate::sch::connectivity::graph::wx_less;
use crate::kicad11::{PinMapMode, PinMapOverride, PinMaps};
use crate::sch::connectivity::items::{ItemType, expand_stacked_pin_notation, symbol_pins};
use crate::sch::field::FieldId;
use crate::sch::lib_symbol::{LibSymbol, PowerKind, str_num_cmp_ignore_case};
use crate::sch::screen::SchItem;
use crate::sch::std_sort;
use crate::sch::symbol::Symbol;

use super::Netlist;

pub type SymbolRef<'a> = (usize, usize, &'a Symbol);

pub struct PinInfo {
    pub num: String,
    pub net_name: String,
    src_pin: String,
}

pub fn field_text(symbol: &Symbol, id: FieldId) -> &str {
    symbol.fields.iter().find(|f| f.id == id).map_or("", |f| f.text.text.as_str())
}

impl<'a> Netlist<'a> {
    pub fn sheet_symbols(&self, sheet: usize) -> Vec<SymbolRef<'a>> {
        let d = self.design;
        let screen = d.sheets[sheet].screen;
        let items = &d.screen(screen).items;
        self.graph.item_orders[screen]
            .iter()
            .filter_map(|&index| match &items[index] {
                SchItem::Symbol(symbol) => Some((screen, index, symbol)),
                _ => None,
            })
            .collect()
    }

    pub fn sheet_symbols_by_uuid(&self, sheet: usize) -> Vec<SymbolRef<'a>> {
        let mut symbols = self.sheet_symbols(sheet);
        std_sort::sort_by(&mut symbols, |a, b| a.2.uuid < b.2.uuid);
        symbols
    }

    pub fn reference(&self, (screen, _, symbol): SymbolRef<'a>, sheet: usize) -> String {
        self.design.symbol_ref(screen, symbol, sheet, false)
    }

    pub fn footprint(&self, s: SymbolRef<'a>, sheet: usize) -> String {
        self.design.symbol_text_in_variant(s.0, s.2, &self.raw_field(s, sheet, FieldId::Footprint), sheet, self.export_variant(), 0)
    }

    pub fn value(&self, s: SymbolRef<'a>, sheet: usize) -> String {
        self.design.symbol_text_in_variant(s.0, s.2, &self.raw_field(s, sheet, FieldId::Value), sheet, self.export_variant(), 0)
    }

    pub fn export_variant(&self) -> &str {
        if self.is_kicad11() { self.loaded.schematic.variants.get_current_variant() } else { "" }
    }

    pub fn variant_text(&self, s: SymbolRef<'a>, sheet: usize, field: &crate::sch::field::Field) -> String {
        match self.export_variant() {
            "" => None,
            variant => s.2.get_field_text(&field.display_name(), Some(&self.design.sheets[sheet].path), variant),
        }
        .unwrap_or_else(|| field.text.text.clone())
    }

    pub fn raw_field(&self, s: SymbolRef<'a>, sheet: usize, id: FieldId) -> String {
        s.2.fields.iter().find(|field| field.id == id).map_or_else(|| field_text(s.2, id).to_owned(), |field| self.variant_text(s, sheet, field))
    }

    pub fn excluded_from_board_in_export(&self, s: SymbolRef<'a>, sheet: usize) -> bool {
        s.2.get_attribute(crate::sch::variants::Attribute::ExcludedFromBoard, Some(&self.design.sheets[sheet].path), self.export_variant())
    }

    pub fn find_next_symbol(&self, references_found: &mut HashSet<String>, s: SymbolRef<'a>, sheet: usize) -> Option<&'a LibSymbol> {
        let reference = self.reference(s, sheet);
        if reference.starts_with('#') {
            return None;
        }
        let (screen, _, symbol) = s;
        let lib = self.design.screen(screen).lib_symbols.get(&symbol.sch_symbol_library_name())?;
        if lib.unit_count > 1 && !references_found.insert(reference) {
            return None;
        }
        Some(lib)
    }

    pub fn create_pin_list(&self, s: SymbolRef<'a>, sheet: usize) -> Vec<PinInfo> {
        let reference = self.reference(s, sheet);
        let Some(lib) = self.design.lib_symbol(s.0, s.2) else { return Vec::new() };
        if reference.starts_with('#') || lib.power != PowerKind::Normal {
            return Vec::new();
        }
        let mut pins = Vec::new();
        if lib.unit_count > 1 {
            for other_sheet in self.hierarchy() {
                for s2 in self.sheet_symbols(other_sheet) {
                    if self.reference(s2, other_sheet).eq_ignore_ascii_case(&reference) {
                        self.push_pins(&mut pins, s2, other_sheet);
                    }
                }
            }
        } else {
            self.push_pins(&mut pins, s, sheet);
        }
        std_sort::sort_by(&mut pins, |a, b| str_num_cmp_ignore_case(&a.num, &b.num).is_lt());
        erase_duplicate_pins(&mut pins);
        pins
    }

    pub fn sorted_net_pins(&self, net_name: impl Fn(&str) -> String, keep: impl Fn(SymbolRef<'a>, usize) -> bool) -> Vec<(String, Vec<(String, String)>)> {
        let graph = &self.graph;
        let d = self.design;
        let mut all_nets = Vec::new();
        for ((name, _), subgraphs) in graph.net_map.iter() {
            let mut sorted_items: Vec<(String, String)> = Vec::new();
            for &sg in subgraphs {
                let sheet = graph.subgraphs[sg].sheet;
                for &item in &graph.subgraphs[sg].items {
                    let g = graph.item(item);
                    if g.ty != ItemType::Pin {
                        continue;
                    }
                    let symbol = d.symbol(g.screen, g.index);
                    if keep((g.screen, g.index, symbol), sheet) {
                        let number = g.pin.as_ref().expect("a pin item has pin data").number.clone();
                        sorted_items.push((d.symbol_ref(g.screen, symbol, sheet, false), number));
                    }
                }
            }
            std_sort::sort_by(&mut sorted_items, |a, b| if a.0 == b.0 { wx_less(&a.1, &b.1) } else { wx_less(&a.0, &b.0) });
            sorted_items.dedup();
            all_nets.push((net_name(name), sorted_items));
        }
        std_sort::sort_by(&mut all_nets, |a, b| wx_less(&a.0, &b.0));
        all_nets
    }

    fn push_pins(&self, pins: &mut Vec<PinInfo>, (screen, index, symbol): SymbolRef<'a>, sheet: usize) {
        let graph = &self.graph;
        for id in symbol_pins(&graph.table, self.design, screen, index, symbol, sheet) {
            let Some(conn) = graph.connection(id, sheet) else { continue };
            let net_name = graph.conns.name(conn, false);
            let number = &graph.item(id).pin.as_ref().expect("a pin item has pin data").number;
            let src_pin = if self.design.screen(screen).kicad11.is_some() { number.clone() } else { String::new() };
            for num in self.pad_numbers(screen, index, sheet, number, self.loaded.schematic.variants.get_current_variant()) {
                pins.push(PinInfo { num, net_name: net_name.to_string(), src_pin: src_pin.clone() });
            }
        }
    }
}

fn erase_duplicate_pins(pins: &mut [PinInfo]) {
    let is_auto_generated = |name: &str| name.starts_with("unconnected-(") || name.starts_with("Net-(");
    for ii in 0..pins.len() {
        if pins[ii].num.is_empty() {
            continue;
        }
        let mut best = ii;
        for jj in ii + 1..pins.len() {
            if pins[jj].num.is_empty() {
                continue;
            }
            if pins[best].num != pins[jj].num {
                break;
            }
            let (best_pin, other) = (&pins[best], &pins[jj]);
            if best_pin.net_name != other.net_name && !best_pin.src_pin.is_empty() && !other.src_pin.is_empty() && best_pin.src_pin != other.src_pin {
                continue;
            }
            if is_auto_generated(&pins[best].net_name) && !is_auto_generated(&pins[jj].net_name) {
                pins[best].num.clear();
                best = jj;
            } else {
                pins[jj].num.clear();
            }
        }
    }
}

impl<'a> Netlist<'a> {
    pub fn pads_by_pin(&self) -> std::collections::HashMap<(String, String), Vec<String>> {
        let graph = &self.graph;
        let mut pads = std::collections::HashMap::new();
        for subgraph in &graph.subgraphs {
            for &item in &subgraph.items {
                let g = graph.item(item);
                let Some(pin) = g.pin.as_ref().filter(|_| g.ty == ItemType::Pin && self.design.screen(g.screen).kicad11.is_some()) else { continue };
                let reference = self.design.symbol_ref(g.screen, self.design.symbol(g.screen, g.index), subgraph.sheet, false);
                pads.entry((reference, pin.number.clone())).or_insert_with(|| self.pad_numbers(g.screen, g.index, subgraph.sheet, &pin.number, self.loaded.schematic.variants.get_current_variant()));
            }
        }
        pads
    }

    pub fn pad_numbers(&self, screen: usize, index: usize, sheet: usize, pin: &str, variant: &str) -> Vec<String> {
        expand_stacked_pin_notation(&self.design.pad_number(screen, index, sheet, pin, variant).unwrap_or_else(|| pin.to_owned())).0
    }

    pub fn pin_map_override(&self, screen: usize, index: usize, sheet: usize, variant: &str) -> Option<(&'a PinMaps, PinMapOverride)> {
        self.design.pin_map_override(screen, index, sheet, variant)
    }
}

impl Design<'_> {
    pub fn pad_number(&self, screen: usize, index: usize, sheet: usize, pin: &str, variant: &str) -> Option<String> {
        let (maps, found) = self.pin_map_override(screen, index, sheet, variant)?;
        let symbol = self.symbol(screen, index);
        let changed = if variant.is_empty() { None } else { symbol.get_field_text("Footprint", Some(&self.sheets[sheet].path), variant) };
        let footprint = self.symbol_text_in_variant(screen, symbol, changed.as_deref().unwrap_or(field_text(symbol, FieldId::Footprint)), sheet, variant, 0);
        Some(maps.pad_number(&symbol.sch_symbol_library_name(), &found, &footprint, pin))
    }

    pub fn pin_map_override(&self, screen: usize, index: usize, sheet: usize, variant: &str) -> Option<(&PinMaps, PinMapOverride)> {
        let maps = self.screen(screen).kicad11.as_deref().map(|origin| origin.pin_maps()).filter(|maps| !maps.is_empty())?;
        let symbol = self.symbol(screen, index);
        let mut found = maps.override_of(symbol.uuid, &self.sheets[sheet].path, symbol.stored_variant(&self.sheets[sheet].path, variant));
        if found.mode == PinMapMode::Delegate {
            found = self.unit_one_override(symbol, sheet, variant);
        }
        Some((maps, found))
    }

    fn unit_one_override(&self, symbol: &Symbol, sheet: usize, variant: &str) -> PinMapOverride {
        let d = self;
        let reference = symbol.instance(&d.sheets[sheet].path).map(|instance| instance.reference.to_lowercase()).unwrap_or_default();
        for (other_sheet, info) in d.sheets.iter().enumerate() {
            for item in &d.screen(info.screen).items {
                let SchItem::Symbol(sibling) = item else { continue };
                let same = sibling.instance(&info.path).is_some_and(|instance| instance.reference.to_lowercase() == reference);
                if std::ptr::eq(sibling, symbol) || d.unit_selection(sibling, other_sheet) != 1 || !same {
                    continue;
                }
                let Some(maps) = d.screen(info.screen).kicad11.as_deref().map(|origin| origin.pin_maps()) else { return PinMapOverride::default() };
                let unit_one = maps.override_of(sibling.uuid, &info.path, sibling.stored_variant(&info.path, variant));
                return if unit_one.mode == PinMapMode::Delegate { PinMapOverride::default() } else { unit_one };
            }
        }
        PinMapOverride::default()
    }
}
