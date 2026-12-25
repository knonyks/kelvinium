// Port of KiCad 11.0.0-rc1 ${PROPERTY.x} in pcbnew/footprint.cpp and eeschema/sch_symbol.cpp (ResolveTextVar), with common/diff_merge/kicad_diff_types.cpp (ToDisplayString).

use super::Origin;
use crate::libeval::units::{EdaDataType, EdaUnits, IuScale, PCB_IU_SCALE, SCH_IU_SCALE};
use crate::pcb::board::Board;
use crate::pcb::footprint::{FP_EXCLUDE_FROM_SIM, FP_SMD, FP_THROUGH_HOLE, Footprint};
use crate::pcb::layer::PcbLayerId;
use crate::properties::symbol_view::SymbolView;
use crate::properties::{Choices, Cx, Display, ItemRef, Value, ValueKind, find_for, get};
use crate::sch::common::KiidPath;
use crate::sch::field::FieldId;
use crate::sch::lib_symbol::LibSymbol;
use crate::sch::symbol::Symbol;
use crate::sch::variants::Attribute;

fn property_name(token: &str) -> Option<String> {
    Some(token.strip_prefix("PROPERTY.")?.replace('_', " "))
}

fn shown(cx: &Cx, item: &ItemRef, name: &str, scale: &IuScale, units: EdaUnits) -> Option<String> {
    let prop = find_for(cx, item, name)?.prop;
    let number = |value: f64| match prop.display {
        Display::Size | Display::Coord => crate::properties::units::string_from_value(scale, units, value, true, EdaDataType::Distance),
        Display::Degree => format!("{value:.1}°"),
        _ => crate::plot::fmt::general(value, 6),
    };
    match get(cx, item, name).ok()? {
        Value::Bool(value) => Some(value.to_string()),
        Value::Str(value) => Some(value),
        Value::Int(value) if prop.display == Display::Default => Some(value.to_string()),
        Value::Int(value) | Value::OptInt(Some(value)) => Some(number(f64::from(value))),
        Value::Double(value) | Value::OptDouble(Some(value)) => Some(number(value)),
        Value::Enum(value) => match prop.kind {
            ValueKind::Enum(Choices::Fixed(choices)) => choices.iter().find(|(choice, _)| *choice == value).map(|(_, label)| (*label).to_string()),
            _ => Some(PcbLayerId(value).name()),
        },
        _ => None,
    }
}

pub fn footprint(board: &Board, footprint: &Footprint, token: &str) -> Option<String> {
    let name = property_name(token)?;
    let origin = board.kicad11.as_ref()?;
    match name.to_ascii_lowercase().as_str() {
        "exclude from simulation" => return Some((footprint.attributes & FP_EXCLUDE_FROM_SIM != 0).to_string()),
        "height" => return Some(crate::properties::units::string_from_value(&PCB_IU_SCALE, EdaUnits::Mm, f64::from(footprint.height), true, EdaDataType::Distance)),
        "footprint type" => return Some(footprint_type(footprint).to_string()),
        _ => {}
    }
    let cx = Cx { has_board: true, ..Cx::default() };
    let field = || {
        let field = footprint.fields.iter().find(|field| field.name().eq_ignore_ascii_case(&name))?;
        let variant = footprint.variant(&board.current_variant).and_then(|variant| variant.fields.get(&field.name()));
        Some(variant.unwrap_or(&field.text.base.text).clone())
    };
    shown(&cx, &ItemRef::Footprint(footprint), &name, &PCB_IU_SCALE, EdaUnits::Mm)
        .or_else(field)
        .or_else(|| origin.custom_property(footprint.uuid, &name).map(str::to_owned))
}

pub fn symbol(origin: &Origin, symbol: &Symbol, lib: Option<&LibSymbol>, path: &KiidPath, variant: &str, token: &str) -> Option<String> {
    let name = property_name(token)?;
    let flag = |attribute| Some(symbol.get_attribute(attribute, Some(path), variant).to_string());
    match name.to_ascii_lowercase().as_str() {
        "exclude from simulation" => return flag(Attribute::ExcludedFromSim),
        "exclude from bill of materials" => return flag(Attribute::ExcludedFromBom),
        "exclude from board" => return flag(Attribute::ExcludedFromBoard),
        "exclude from position files" => return flag(Attribute::ExcludedFromPosFiles),
        "do not populate" => return flag(Attribute::Dnp),
        "locked" => return Some(origin.is_locked(symbol.uuid).to_string()),
        "private" => return Some(false.to_string()),
        "pin numbers" => return lib.map(|lib| lib.show_pin_numbers.to_string()),
        "pin names" => return lib.map(|lib| lib.show_pin_names.to_string()),
        _ => {}
    }
    if let Some(field) = symbol.fields.iter().find(|field| field.id != FieldId::Reference && field.display_name().eq_ignore_ascii_case(&name)) {
        let changed = symbol.instance(path).and_then(|instance| instance.variants.get(variant)).and_then(|variant| variant.field(&field.display_name()));
        return Some(changed.unwrap_or(&field.text.text).clone());
    }
    let view = lib.map(SymbolView::of);
    let cx = Cx {
        symbol: view.as_ref(),
        part: lib,
        sheet_path: Some(path),
        has_lib_part: lib.is_some(),
        parent_multi_unit: lib.is_some_and(|lib| lib.unit_count > 1),
        parent_multi_body_style: lib.is_some_and(LibSymbol::is_multi_body_style),
        ..Cx::default()
    };
    shown(&cx, &ItemRef::SchSymbol(symbol), &name, &SCH_IU_SCALE, EdaUnits::Mils).or_else(|| origin.custom_property(symbol.uuid, &name).map(str::to_owned))
}

fn footprint_type(footprint: &Footprint) -> &'static str {
    match footprint.attributes {
        attributes if attributes & FP_SMD != 0 => "SMD",
        attributes if attributes & FP_THROUGH_HOLE != 0 => "Through hole",
        _ => "Unspecified",
    }
}
