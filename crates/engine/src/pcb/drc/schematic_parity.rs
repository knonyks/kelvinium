// Port of KiCad 10.0.8 pcbnew/drc/drc_test_provider_schematic_parity.cpp and, for KiCad 11 boards, of the same file in
// 11.0.0-rc1 (variants, shown text, simulation mark).

use std::borrow::Cow;
use std::collections::{BTreeMap, HashMap};

use crate::geom::vector2d::V2;
use crate::libeval::units::wild_compare_string;

use super::super::board::Board;
use super::super::footprint::{FP_BOARD_ONLY, Footprint};
use super::super::layer::UNDEFINED_LAYER;
use super::super::netlist_reader::{ComponentNet, Netlist};
use super::super::text::FieldId;
use super::super::text_vars::field_shown_text;
use super::code::DrcCode;
use super::provider::DrcRun;
use super::report::{MarkerLayer, Violation};

pub fn run(run: &mut DrcRun) -> bool {
    if !run.options.test_footprints {
        return true;
    }
    let Some(netlist) = &run.state.netlist else { return true };
    for violation in test_netlist(run.board.board, netlist) {
        run.report_violation(violation);
    }
    true
}

pub fn test_netlist(board: &Board, netlist: &Netlist) -> Vec<Violation> {
    let mut out = Vec::new();
    let marker = |code: DrcCode, items: Vec<crate::kiid::Kiid>, position: V2, message: String| {
        let mut violation = Violation::new(code, items, position, MarkerLayer::Board(UNDEFINED_LAYER));
        violation.message = message;
        violation
    };

    let mut by_reference: BTreeMap<String, usize> = BTreeMap::new();
    for (index, footprint) in board.footprints.iter().enumerate() {
        let key = footprint.reference().to_lowercase();
        match by_reference.get(&key) {
            Some(&first) if footprint.attributes & FP_BOARD_ONLY == 0 => {
                let items = vec![footprint.uuid, board.footprints[first].uuid];
                out.push(marker(DrcCode::DuplicateFootprint, items, footprint.pos, String::new()));
            }
            Some(_) => {}
            None => {
                by_reference.insert(key, index);
            }
        }
    }

    let kicad11 = board.kicad11.is_some();
    let variant = if kicad11 { board.get_current_variant() } else { "" };
    for component in &netlist.components {
        let component = &if kicad11 { Cow::Owned(component.for_variant(variant)) } else { Cow::Borrowed(component) };
        let named = || board.footprints.iter().filter(|footprint| footprint.reference() == component.reference);
        let swapped = named().find(|footprint| kicad11 && footprint.fpid == component.fpid);
        let Some(footprint) = swapped.or_else(|| named().next()) else {
            let message = format!("Missing footprint {} ({})", component.reference, component.value);
            out.push(marker(DrcCode::MissingFootprint, Vec::new(), V2::default(), message));
            continue;
        };
        let at = footprint.pos;
        let item = vec![footprint.uuid];
        let (value, differing) = if kicad11 {
            let value = footprint.fields.iter().find(|field| field.id == FieldId::Value).map_or_else(String::new, |field| field_shown_text(board, footprint, field, 0));
            (value.clone(), [value, component.value.clone()])
        } else {
            (footprint.value().to_owned(), [footprint.reference().to_owned(), footprint.value().to_owned()])
        };
        if component.value != value {
            let message = format!("Value ({}) doesn't match symbol value ({})", differing[0], differing[1]);
            out.push(marker(DrcCode::SchematicParity, item.clone(), at, message));
        }
        let fp_id = footprint.fpid.format();
        if component.fpid.format() != fp_id {
            let message = format!("{fp_id} doesn't match footprint given by symbol ({})", component.fpid.format());
            out.push(marker(DrcCode::SchematicParity, item.clone(), at, message));
        }

        let lib_id_lower = fp_id.to_lowercase();
        let fp_name_lower = footprint.fpid.item.to_lowercase();
        let found = component.footprint_filters.is_empty()
            || component.footprint_filters.iter().any(|filter| {
                let filter = filter.to_lowercase();
                let text = if filter.contains(':') { &lib_id_lower } else { &fp_name_lower };
                wild_compare_string(&filter, text, true)
            });
        if !found {
            let message =
                format!("{fp_id} doesn't match symbol's footprint filters ({})", wx_join(&component.footprint_filters, ' '));
            out.push(marker(DrcCode::FootprintFilters, item.clone(), at, message));
        }

        let simulation = kicad11.then(|| ("exclude_from_sim", footprint.excluded_from_sim_for_variant(variant), "Exclude from simulation"));
        for (property, set, setting) in [
            ("dnp", footprint.dnp_for_variant(variant), "Do not populate"),
            ("exclude_from_bom", footprint.excluded_from_bom_for_variant(variant), "Exclude from bill of materials"),
        ]
        .into_iter()
        .chain(simulation)
        {
            if component.properties.contains_key(property) != set {
                let message = format!("{}: '{setting}' settings differ", DrcCode::SchematicParity.title());
                out.push(marker(DrcCode::SchematicParity, item.clone(), at, message));
            }
        }

        if let Some(message) = field_mismatch(board, footprint, &component.fields) {
            out.push(marker(DrcCode::SchematicFieldsParity, item.clone(), at, message));
        }

        let empty = ComponentNet::default();
        for (p, pad) in footprint.pads.iter().enumerate() {
            if !pad.can_have_number() {
                continue;
            }
            let sch_net = component.net(&pad.number).unwrap_or(&empty);
            let pcb_netname = board.net_name(pad.net);
            let message = if !pcb_netname.is_empty() && sch_net.pin_name.is_empty() {
                Some("No corresponding pin found in schematic".to_string())
            } else if pcb_netname.is_empty() && !sch_net.net_name.is_empty() {
                Some(format!("Pad missing net given by schematic ({})", sch_net.net_name))
            } else if pcb_netname != sch_net.net_name
                && !(pcb_netname.starts_with("unconnected-") && pcb_netname.starts_with(sch_net.net_name.as_str()))
                && !(pad.pin_type.contains("no_connect") && pcb_netname.starts_with(&format!("{}_", sch_net.net_name)))
            {
                Some(format!("Pad net ({pcb_netname}) doesn't match net given by schematic ({})", sch_net.net_name))
            } else {
                None
            };
            if let Some(message) = message {
                out.push(marker(DrcCode::NetConflict, vec![footprint.pads[p].uuid], at, message));
            }
        }

        for sch_net in &component.nets {
            if footprint.pads.iter().any(|pad| pad.number == sch_net.pin_name) {
                continue;
            }
            let pin = if sch_net.net_name.starts_with("unconnected-") {
                sch_net.pin_name.clone()
            } else {
                format!("{} ({})", sch_net.pin_name, sch_net.net_name)
            };
            out.push(marker(DrcCode::NetConflict, item.clone(), at, format!("No pad found for pin {pin} in schematic")));
        }
    }

    for footprint in &board.footprints {
        if footprint.attributes & FP_BOARD_ONLY != 0 {
            continue;
        }
        if netlist.component_by_reference(footprint.reference()).is_none() {
            out.push(marker(DrcCode::ExtraFootprint, vec![footprint.uuid], footprint.pos, String::new()));
        }
    }
    out
}

fn field_mismatch(board: &Board, footprint: &Footprint, component_fields: &[(String, String)]) -> Option<String> {
    let kicad11 = board.kicad11.is_some();
    let mut fp_fields: HashMap<String, String> = footprint
        .fields
        .iter()
        .filter(|field| !matches!(field.id, FieldId::Reference | FieldId::Value) && field.name() != "Component Class")
        .map(|field| (field.name(), if kicad11 { field_shown_text(board, footprint, field, 0) } else { field.text.base.text.clone() }))
        .collect();
    if let Some(variant) = footprint.variant(board.get_current_variant()).filter(|_| kicad11) {
        fp_fields.extend(variant.fields.iter().map(|(name, value)| (name.clone(), value.clone())));
    }
    let is_blank = |text: &str| text.is_empty() || text == "~";
    for (name, value) in component_fields {
        if matches!(name.as_str(), "Reference" | "Value" | "Footprint" | "Component Class") {
            continue;
        }
        let Some(text) = fp_fields.get(name) else {
            return Some(format!("Missing symbol field '{name}' in footprint"));
        };
        if name == "Datasheet" && is_blank(text) && is_blank(value) {
            continue;
        }
        if text != value {
            return Some(format!("Field '{name}' differs (PCB: '{text}', Schematic: '{value}')"));
        }
    }
    None
}

fn wx_join(items: &[String], separator: char) -> String {
    let escape = |item: &String| {
        let mut out = String::with_capacity(item.len());
        for c in item.chars() {
            if c == separator || c == '\\' {
                out.push('\\');
            }
            out.push(c);
        }
        out
    };
    items.iter().map(escape).collect::<Vec<_>>().join(&separator.to_string())
}
