// Port of KiCad 11.0.0-rc1 SCH_SYMBOL::GetVariantLibSymbol and GetEffectiveLibSymbol (eeschema/sch_symbol.cpp) and ValidateVariantSymbolCompatibility
// (eeschema/variant_symbol_utils.cpp) for alternate symbols held in the schematic's lib_symbols.

use std::collections::BTreeMap;

use crate::sch::common::KiidPath;
use crate::sch::field::FieldId;
use crate::sch::lib_symbol::{LibItem, LibSymbol, Pin};
use crate::sch::pin_type_token;
use crate::sch::screen::{SchItem, Screen};
use crate::sch::symbol::Symbol;

fn pins(symbol: &LibSymbol) -> Vec<&Pin> {
    symbol.items.iter().filter_map(|item| if let LibItem::Pin(pin) = item { Some(pin) } else { None }).collect()
}

pub fn problems(base: &LibSymbol, candidate: &LibSymbol) -> Vec<String> {
    let mut found = Vec::new();
    let (base_units, units) = (base.unit_count.max(1), candidate.unit_count.max(1));
    if units < base_units {
        found.push(format!("Candidate has {units} unit(s), base requires {base_units}"));
    }
    let (base_styles, styles) = (base.body_style_count(), candidate.body_style_count());
    if base_styles > 1 && styles < base_styles {
        found.push(format!("Candidate has {styles} body style(s), base requires {base_styles}"));
    }
    let mut left = pins(candidate);
    for pin in pins(base) {
        let place = format!("Unit {}, body style {}: pin '{}'", pin.unit, pin.body_style, pin.number);
        let slot = |other: &Pin| other.number == pin.number && other.unit == pin.unit && other.body_style == pin.body_style;
        let find = |position: bool, kind: bool| left.iter().position(|other| slot(other) && (!position || other.position == pin.position) && (!kind || other.kind == pin.kind));
        let Some(at) = find(true, true).or_else(|| find(true, false)).or_else(|| find(false, false)) else {
            found.push(format!("{place} not found in candidate"));
            continue;
        };
        let other = left.remove(at);
        if other.position != pin.position {
            found.push(format!("{place} position mismatch ({},{}) vs ({},{})", pin.position.x, pin.position.y, other.position.x, other.position.y));
        }
        if other.kind != pin.kind {
            found.push(format!("{place} type mismatch ('{}' vs '{}')", pin_type_token(pin.kind), pin_type_token(other.kind)));
        }
    }
    found.extend(left.iter().map(|pin| format!("Unit {}, body style {}: candidate has extra pin '{}'", pin.unit, pin.body_style, pin.number)));
    found
}

pub(crate) fn resolve(screen: &mut Screen) {
    let Some(origin) = screen.kicad11.clone() else { return };
    let maps = origin.pin_maps();
    let Screen { items, lib_symbols, .. } = screen;
    for item in items.iter_mut() {
        if let SchItem::RuleArea(area) = item {
            area.variants = origin.marks.rule_areas.get(&area.polyline.uuid).cloned().unwrap_or_default();
        }
        let SchItem::Symbol(symbol) = item else { continue };
        let (uuid, own_id) = (symbol.uuid, symbol.lib_id.format());
        let base = lib_symbols.get(&symbol.sch_symbol_library_name());
        for instance in &mut symbol.instances {
            for (name, variant) in &mut instance.variants {
                variant.stored = Some(name.clone());
                variant.symbol_override = maps.symbol_override(uuid, &instance.path, name).map(str::to_owned);
                let alternate = variant.symbol_override.as_ref().filter(|id| **id != own_id).and_then(|id| lib_symbols.get(id));
                variant.alternate = alternate
                    .filter(|alternate| base.is_none_or(|base| problems(base, alternate).is_empty()))
                    .map(|alternate| alternate.fields.iter().filter(|field| field.id != FieldId::Reference && !field.text.text.is_empty()).map(|field| (field.display_name().into_owned(), field.text.text.clone())).collect());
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
