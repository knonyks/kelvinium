// Port of KiCad 11.0.0-rc1 eeschema/sim/sim_model_multiunit.cpp.

use std::collections::{BTreeMap, BTreeSet, HashSet};

use crate::io_error::IoError;
use super::migrate::tokenize;
use super::model::{SimModel, SimModelPin};
use super::types::Type;

pub const SIM_DECOMPOSITION_FIELD: &str = "Sim.Decomposition";

pub struct UnitPins {
    pub unit: i32,
    pub pins: Vec<(String, String)>,
}

pub fn repeated_shared_pins(field: &str) -> Option<Vec<String>> {
    let tokens = tokenize(field, " \t\r\n", false);
    let repeat = tokens.iter().any(|token| token.strip_prefix("mode=").is_some_and(|mode| mode.eq_ignore_ascii_case("repeat")));
    repeat.then(|| tokens.iter().filter_map(|token| token.strip_prefix("shared=")).flat_map(|pins| tokenize(pins, ",", false)).map(str::to_string).collect())
}

pub fn unit_pins(pins: &str, reference: &str) -> Result<Vec<(String, String)>, IoError> {
    let mut pairs: Vec<(String, String)> = Vec::new();
    for token in tokenize(pins, " \t\r\n", false) {
        let Some((symbol_pin, model_pin)) = token.split_once('=').filter(|(symbol_pin, model_pin)| !symbol_pin.is_empty() && !model_pin.is_empty()) else {
            return Err(IoError::new(format!("Symbol '{reference}' has a malformed Sim.Pins entry '{token}'.")));
        };
        match pairs.iter().find(|(seen, _)| seen == symbol_pin) {
            Some((_, seen)) if seen != model_pin => {
                return Err(IoError::new(format!("Symbol '{reference}' maps pin '{symbol_pin}' to both '{seen}' and '{model_pin}'.")));
            }
            Some(_) => {}
            None => pairs.push((symbol_pin.to_string(), model_pin.to_string())),
        }
    }
    Ok(pairs)
}

fn identifier(raw: &str) -> String {
    raw.bytes().map(|c| if c.is_ascii_alphanumeric() { char::from(c).to_string() } else { format!("_{c:02X}") }).collect()
}

fn node(symbol_pin: &str) -> String {
    format!("n{}", identifier(symbol_pin))
}

fn stable_hash(text: &str) -> u64 {
    text.bytes().fold(14695981039346656037, |hash, c| (hash ^ u64::from(c)).wrapping_mul(1099511628211))
}

pub fn wrap(base: &SimModel, base_name: &str, unit_maps: &[UnitPins], shared_pins: &[String]) -> Result<(SimModel, String), IoError> {
    let fail = |message: String| Err(IoError::new(message));
    if (0..base.get_param_count()).any(|index| base.get_param(index).info.is_spice_instance_param) {
        return fail(format!("Repeat-per-unit decomposition does not support model '{base_name}' because it has subcircuit parameters."));
    }
    let base_pins: Vec<String> = base.get_pins().iter().map(|pin| pin.model_pin_name.clone()).collect();
    if let Some(shared) = shared_pins.iter().find(|shared| !base_pins.contains(shared)) {
        return fail(format!("Shared pin '{shared}' is not a pin of model '{base_name}'."));
    }
    let mut units: Vec<BTreeMap<&str, &str>> = Vec::new();
    for UnitPins { unit, pins } in unit_maps {
        let mut to_symbol: BTreeMap<&str, &str> = BTreeMap::new();
        for (symbol_pin, model_pin) in pins {
            if !base_pins.contains(model_pin) {
                return fail(format!("Unit {unit} maps to unknown pin '{model_pin}' of model '{base_name}'."));
            }
            let seen = *to_symbol.entry(model_pin).or_insert(symbol_pin);
            if seen != symbol_pin {
                return fail(format!("Unit {unit} maps model pin '{model_pin}' to both symbol pins '{seen}' and '{symbol_pin}'."));
            }
        }
        units.push(to_symbol);
    }
    let mut shared: BTreeMap<&str, &str> = BTreeMap::new();
    for pin in shared_pins {
        let symbol_pins: BTreeSet<&str> = units.iter().filter_map(|unit| unit.get(pin.as_str()).copied()).collect();
        match symbol_pins.first() {
            None => return fail(format!("Shared pin '{pin}' is not connected on any unit.")),
            Some(_) if symbol_pins.len() > 1 => return fail(format!("Shared pin '{pin}' resolves to more than one net.")),
            Some(symbol_pin) => shared.insert(pin, symbol_pin),
        };
    }
    if let Some(pin) = base_pins.iter().find(|pin| !shared.contains_key(pin.as_str()) && !units.iter().any(|unit| unit.contains_key(pin.as_str()))) {
        return fail(format!("Model '{base_name}' pin '{pin}' is neither shared nor assigned to any unit."));
    }
    units.retain(|unit| unit.keys().any(|pin| !shared.contains_key(pin)));
    if units.is_empty() {
        return fail("Repeat-per-unit decomposition produced no instances.".to_string());
    }
    let own = base_pins.iter().filter(|pin| !shared.contains_key(pin.as_str()));
    let outer = units.iter().flat_map(|unit| own.clone().filter_map(|pin| unit.get(pin.as_str()).copied()));
    let outer = outer.chain(base_pins.iter().filter_map(|pin| shared.get(pin.as_str()).copied()));
    let mut model = SimModel::create_type(Type::Subckt);
    let mut added = HashSet::new();
    for symbol_pin in outer.filter(|pin| added.insert(node(pin))) {
        model.add_pin(SimModelPin::new(&node(symbol_pin), symbol_pin));
    }
    let instances: Vec<Vec<String>> = units
        .iter()
        .enumerate()
        .map(|(index, unit)| {
            let nodes = base_pins.iter().map(|pin| shared.get(pin.as_str()).or_else(|| unit.get(pin.as_str())).map_or_else(|| format!("nc_{index}_{}", identifier(pin)), |pin| node(pin)));
            nodes.collect()
        })
        .collect();
    let header: Vec<&str> = model.model_pins.iter().map(|pin| pin.model_pin_name.as_str()).collect();
    let mut canon = format!("{base_name}|{}|", header.iter().map(|pin| format!("{pin},")).collect::<String>());
    for nodes in &instances {
        canon.push_str(&nodes.iter().map(|node| format!("{node},")).collect::<String>());
        canon.push(';');
    }
    let name = format!("kicad_mu_{}_{}u_{:016x}", identifier(base_name), instances.len(), stable_hash(&canon));
    let mut spice_code = format!(".subckt {name} {}\n", header.join(" "));
    for (index, nodes) in instances.iter().enumerate() {
        spice_code.push_str(&format!("X{} {} {base_name}\n", index + 1, nodes.join(" ")));
    }
    spice_code.push_str(".ends\n");
    model.spice_code = spice_code;
    Ok((model, name))
}
