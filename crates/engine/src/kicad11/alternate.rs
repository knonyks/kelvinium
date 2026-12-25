// Port of KiCad 11.0.0-rc1 SCH_SYMBOL::GetVariantLibSymbol and GetEffectiveLibSymbol (eeschema/sch_symbol.cpp) and ValidateVariantSymbolCompatibility
// (eeschema/variant_symbol_utils.cpp) for alternate symbols held in the schematic's lib_symbols.

use std::collections::BTreeMap;

use crate::sch::common::KiidPath;
use crate::sch::field::FieldId;
use crate::sch::lib_symbol::{LibItem, LibSymbol, Pin};
use crate::sch::screen::{SchItem, Screen};
use crate::sch::symbol::Symbol;

fn pins(symbol: &LibSymbol) -> Vec<&Pin> {
    symbol.items.iter().filter_map(|item| if let LibItem::Pin(pin) = item { Some(pin) } else { None }).collect()
}

pub fn compatible(base: &LibSymbol, candidate: &LibSymbol) -> bool {
    if candidate.unit_count.max(1) < base.unit_count.max(1) || base.body_style_count() > 1 && candidate.body_style_count() < base.body_style_count() {
        return false;
    }
    let candidates = pins(candidate);
    let mut matched = vec![false; candidates.len()];
    for pin in pins(base) {
        let slot = |other: &Pin| other.number == pin.number && other.unit == pin.unit && other.body_style == pin.body_style;
        let find = |position: bool, kind: bool| {
            (0..candidates.len()).find(|&i| !matched[i] && slot(candidates[i]) && (!position || candidates[i].position == pin.position) && (!kind || candidates[i].kind == pin.kind))
        };
        let Some(at) = find(true, true).or_else(|| find(true, false)).or_else(|| find(false, false)) else { return false };
        matched[at] = true;
        if candidates[at].position != pin.position || candidates[at].kind != pin.kind {
            return false;
        }
    }
    matched.iter().all(|&found| found)
}

pub(crate) fn resolve(screen: &mut Screen) {
    let Some(origin) = screen.kicad11.clone() else { return };
    let maps = origin.pin_maps();
    let Screen { items, lib_symbols, .. } = screen;
    for item in items.iter_mut() {
        let SchItem::Symbol(symbol) = item else { continue };
        let (uuid, own_id) = (symbol.uuid, symbol.lib_id.format());
        let base = lib_symbols.get(&symbol.sch_symbol_library_name());
        for instance in &mut symbol.instances {
            for (name, variant) in &mut instance.variants {
                variant.symbol_override = maps.symbol_override(uuid, &instance.path, name).map(str::to_owned);
                let alternate = variant.symbol_override.as_ref().filter(|id| **id != own_id).and_then(|id| lib_symbols.get(id));
                variant.alternate = alternate
                    .filter(|alternate| base.is_none_or(|base| compatible(base, alternate)))
                    .map(|alternate| alternate.fields.iter().filter(|field| field.id != FieldId::Reference && !field.text.text.is_empty()).map(|field| (field.display_name(), field.text.text.clone())).collect());
            }
        }
    }
}

pub fn effective<'a>(lib_symbols: &'a BTreeMap<String, LibSymbol>, symbol: &Symbol, path: &KiidPath, variant: &str) -> Option<&'a LibSymbol> {
    let replaced = symbol.instance(path).and_then(|instance| instance.variants.get(variant)).filter(|found| !variant.is_empty() && found.alternate.is_some());
    match replaced.and_then(|found| found.symbol_override.as_ref()) {
        Some(id) => lib_symbols.get(id),
        None => lib_symbols.get(&symbol.sch_symbol_library_name()),
    }
}
