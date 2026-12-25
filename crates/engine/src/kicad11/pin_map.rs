// Port of KiCad 11.0.0-rc1 include/pin_map.h, the pin map parts of eeschema/sch_io/kicad_sexpr/sch_io_kicad_sexpr_parser.cpp
// (parsePinMaps, parseAssociatedFootprints, parsePinMapOverride), SCH_SYMBOL::GetPinMapOverride (eeschema/sch_symbol.cpp)
// and SCH_PIN::GetEffectivePadNumber (eeschema/sch_pin.cpp) without a footprint's pad list.

use std::collections::HashMap;

use crate::kiid::Kiid;
use crate::sch::common::KiidPath;
use crate::sexpr::List;

pub type Entries = Vec<(String, String)>;
pub type Library = (Vec<(String, Entries)>, Vec<(String, String)>);

#[derive(Debug, Clone, PartialEq, Default)]
pub struct PinMaps {
    libs: HashMap<String, Library>,
    overrides: HashMap<Kiid, Override>,
    variants: HashMap<(Kiid, String, String), Override>,
    alternates: HashMap<(Kiid, String, String), String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub enum Mode {
    #[default]
    LibraryDefault,
    NamedMap,
    Identity,
    Delegate,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Override {
    pub mode: Mode,
    map: String,
    edits: Entries,
}

fn text(list: &List, index: usize) -> String {
    list.atom(index).map(|atom| atom.text().into_owned()).unwrap_or_default()
}

fn pairs<'a>(list: &'a List, name: &'a str) -> impl Iterator<Item = (String, String)> + 'a {
    list.children().filter(move |child| child.name() == name).map(|child| (text(child, 0), text(child, 1)))
}

fn parse_override(list: &List) -> Override {
    let mode = match list.child("mode").map(|mode| text(mode, 0)).as_deref() {
        Some("named_map") => Mode::NamedMap,
        Some("identity") => Mode::Identity,
        Some("delegate") => Mode::Delegate,
        _ => Mode::LibraryDefault,
    };
    Override { mode, map: list.child("map").map(|map| text(map, 0)).unwrap_or_default(), edits: pairs(list, "edit").collect() }
}

impl PinMaps {
    pub(super) fn read(tree: &List) -> PinMaps {
        let mut maps = PinMaps::default();
        for symbol in tree.child("lib_symbols").into_iter().flat_map(|libs| libs.children()).filter(|child| child.name() == "symbol") {
            let named = symbol.child("pin_maps").into_iter().flat_map(|set| set.children()).filter(|map| map.name() == "pin_map");
            let named: Vec<(String, Entries)> = named.fold(Vec::new(), |mut all, map| {
                let mut entries: Entries = Vec::new();
                for (pin, pad) in pairs(map, "entry") {
                    match entries.iter_mut().find(|(other, _)| *other == pin) {
                        Some(entry) => entry.1 = pad,
                        None => entries.push((pin, pad)),
                    }
                }
                all.retain(|(other, _)| *other != text(map, 0));
                all.push((text(map, 0), entries));
                all
            });
            let footprints = symbol.child("associated_footprints").into_iter().flat_map(|list| list.children());
            let footprints = footprints.map(|footprint| (text(footprint, 0), footprint.child("map").map(|map| text(map, 0)).unwrap_or_default())).collect();
            maps.libs.insert(text(symbol, 0), (named, footprints));
        }
        for symbol in tree.children().filter(|child| child.name() == "symbol") {
            let Some(uuid) = symbol.child("uuid").and_then(|uuid| Kiid::parse(&text(uuid, 0))) else { continue };
            if let Some(found) = symbol.child("pin_map_override") {
                maps.overrides.insert(uuid, parse_override(found));
            }
            let paths = symbol.child("instances").into_iter().flat_map(|instances| instances.children()).flat_map(|project| project.children());
            for path in paths.filter(|path| path.name() == "path") {
                for variant in path.children().filter(|variant| variant.name() == "variant") {
                    if let (Some(name), Some(found)) = (variant.child("name"), variant.child("symbol_override")) {
                        maps.alternates.insert((uuid, KiidPath::parse(&text(path, 0)).as_string(), text(name, 0)), text(found, 0));
                    }
                    if let (Some(name), Some(found)) = (variant.child("name"), variant.child("pin_map_override")) {
                        maps.variants.insert((uuid, KiidPath::parse(&text(path, 0)).as_string(), text(name, 0)), parse_override(found));
                    }
                }
            }
        }
        maps
    }

    pub fn is_empty(&self) -> bool {
        self.libs.values().all(|(named, _)| named.is_empty()) && self.overrides.is_empty() && self.variants.is_empty()
    }

    pub fn symbol_override(&self, symbol: Kiid, path: &KiidPath, variant: &str) -> Option<&str> {
        self.alternates.get(&(symbol, path.as_string(), variant.to_owned())).map(String::as_str)
    }

    pub fn override_of(&self, symbol: Kiid, path: &KiidPath, variant: &str) -> Override {
        let own = || self.overrides.get(&symbol).cloned().unwrap_or_default();
        if variant.is_empty() {
            return own();
        }
        self.variants.get(&(symbol, path.as_string(), variant.to_owned())).cloned().unwrap_or_else(own)
    }

    pub fn library(&self, lib: &str) -> Option<&Library> {
        self.libs.get(lib).filter(|(named, footprints)| !named.is_empty() || !footprints.is_empty())
    }

    pub fn pad_number(&self, lib: &str, found: &Override, footprint: &str, pin: &str) -> String {
        self.mapped_pad(lib, found, footprint, pin).unwrap_or_else(|| pin.to_owned())
    }

    pub fn mapped_pad(&self, lib: &str, found: &Override, footprint: &str, pin: &str) -> Option<String> {
        let (named, footprints) = self.libs.get(lib).map(|(named, footprints)| (named.as_slice(), footprints.as_slice())).unwrap_or_default();
        let by_name = |name: &str| named.iter().find(|(other, _)| other == name).map(|(_, entries)| entries);
        let mut map = if found.mode == Mode::NamedMap { by_name(&found.map) } else { None };
        if map.is_none() && found.mode != Mode::Identity {
            map = footprints.iter().find(|(id, _)| id == footprint).and_then(|(_, name)| by_name(name));
        }
        if found.mode != Mode::Identity
            && let Some((_, pad)) = found.edits.iter().find(|(other, _)| other == pin)
        {
            return Some(pad.clone());
        }
        map.and_then(|entries| entries.iter().find(|(other, _)| other == pin)).map(|(_, pad)| pad.clone())
    }
}
