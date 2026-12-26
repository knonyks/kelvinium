use crate::sexpr::{List, Node};

use super::view::{self, Kind};

const IMAGE_SCALE_VERSION: i32 = 20260623;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Gap {
    DrillTolerance,
    LinkedPlacement,
    Image,
    PinMap,
    VariantOverride,
    Constraint,
    NetChain,
    PadSimulation,
    Dielectric,
    Generator,
    CustomProperty,
    Locked,
    GridItem,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Output {
    Fabrication,
    SchematicPlot,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Unseen {
    pub gap: Gap,
    pub place: String,
    pub count: usize,
}

impl Gap {
    fn label(self) -> &'static str {
        match self {
            Gap::DrillTolerance => "drill hole tolerances",
            Gap::LinkedPlacement => "links between placement rule areas",
            Gap::Image => "faded images or images turned by other than quarter turns (the schematic plot cannot show them)",
            Gap::PinMap => "pin-to-pad maps (shown and used by netlists and checks; Kelvin cannot edit them)",
            Gap::VariantOverride => "symbol replacements in variants (shown and used by netlists and checks; Kelvin cannot edit them)",
            Gap::Constraint => "geometric constraints",
            Gap::NetChain => "net chains (used by netlists and checks; Kelvin cannot edit them)",
            Gap::PadSimulation => "pad simulation settings",
            Gap::Dielectric => "frequency-dependent dielectric settings",
            Gap::Generator => "via generators",
            Gap::CustomProperty => "custom properties",
            Gap::Locked => "locks (Kelvin refuses to move, turn or delete a locked item, but does not show the lock)",
            Gap::GridItem => "grid items",
        }
    }

    fn matters_to_checks(self) -> bool {
        self == Gap::Generator
    }
}

impl Unseen {
    pub fn changes(&self, output: Output) -> bool {
        self.gap
            == match output {
                Output::Fabrication => Gap::DrillTolerance,
                Output::SchematicPlot => Gap::Image,
            }
    }
}

fn describe<'a>(items: impl Iterator<Item = &'a Unseen>) -> String {
    let parts: Vec<String> = items
        .map(|item| format!("{} ({} {})", item.gap.label(), item.count, item.place))
        .collect();
    parts.join("; ")
}

pub fn notice(unseen: &[Unseen]) -> Option<String> {
    (!unseen.is_empty()).then(|| format!("Kelvin does not show everything in this KiCad 11 file. It does not read: {}. These stay in the file when you save. The file stays a KiCad 11 file: Kelvin cannot save it as KiCad 10.", describe(unseen.iter())))
}

pub fn refusal(unseen: &[Unseen], output: Output) -> Option<String> {
    let changing: Vec<&Unseen> = unseen.iter().filter(|item| item.changes(output)).collect();
    (!changing.is_empty()).then(|| {
        format!("Kelvin cannot make this output, because it would be wrong: it does not read these items of the KiCad 11 file: {}. Nothing was written. Make this output in KiCad 11.", describe(changing.into_iter()))
    })
}

pub fn incomplete_check(unseen: &[Unseen]) -> Option<String> {
    let relevant: Vec<&Unseen> = unseen.iter().filter(|item| item.gap.matters_to_checks()).collect();
    (!relevant.is_empty()).then(|| format!("This check is incomplete: Kelvin does not read these items of the KiCad 11 file, so it did not check them: {}. Run the check in KiCad 11 too.", describe(relevant.into_iter())))
}

pub(super) fn collect(root: &List, kind: Kind, version: i32) -> Vec<Unseen> {
    let mut found = Vec::new();
    let whole = match kind {
        Kind::Board => "on the board",
        Kind::Footprint => "in the footprint",
        Kind::Schematic => "on the sheet",
        Kind::SymbolLib => "in the library",
    };
    walk(root, "", kind, version, whole, &mut found);
    found
}

fn walk(list: &List, parent: &str, kind: Kind, version: i32, place: &str, found: &mut Vec<Unseen>) {
    let name = list.name();
    let named = named_place(list);
    let place = named.as_deref().unwrap_or(place);
    if let Some(gap) = gap_of(list, parent, kind, version) {
        add(found, gap, place);
    }
    for node in &list.items {
        match node {
            Node::List(child) => walk(child, name, kind, version, place, found),
            Node::Atom(_) => {}
        }
    }
}

fn add(found: &mut Vec<Unseen>, gap: Gap, place: &str) {
    match found.iter_mut().find(|item| item.gap == gap && item.place == place) {
        Some(item) => item.count += 1,
        None => found.push(Unseen { gap, place: place.to_owned(), count: 1 }),
    }
}

fn named_place(list: &List) -> Option<String> {
    let text = |list: &List, index: usize| list.atom(index).map(|atom| atom.raw.to_owned());
    match list.name() {
        "footprint" | "symbol" => {
            let reference = list.children().find(|child| child.name() == "property" && text(child, 0).as_deref() == Some("Reference")).and_then(|property| text(property, 1));
            let name = reference.filter(|reference| !reference.is_empty() && !reference.ends_with('?')).or_else(|| text(list, 0));
            name.map(|name| format!("{} {name}", list.name()))
        }
        _ => None,
    }
}

fn gap_of(list: &List, parent: &str, kind: Kind, version: i32) -> Option<Gap> {
    let name = list.name();
    if view::is_hidden(kind, parent, list) {
        return Some(match name {
            "custom_property" => Gap::CustomProperty,
            "constraint" => Gap::Constraint,
            "link" => Gap::LinkedPlacement,
            "grid_item" => Gap::GridItem,
            "net_chain" | "passthrough" => Gap::NetChain,
            "sim_electrical_type" => Gap::PadSimulation,
            "instances" => return None,
            "generated" => Gap::Generator,
            "locked" => Gap::Locked,
            "pin_maps" | "associated_footprints" | "pin_map_override" => Gap::PinMap,
            "symbol_override" => Gap::VariantOverride,
            "spec_frequency" => return None,
            "dielectric_model" if list.atom(0).is_some_and(|model| model.raw == "constant") => return None,
            "dielectric_model" => Gap::Dielectric,
            other => unreachable!("{other} is hidden without a label"),
        });
    }
    match name {
        "tolerance" if parent == "drill_symbol_profile" => Some(Gap::DrillTolerance),
        "image" if version >= IMAGE_SCALE_VERSION && kind == Kind::Schematic && !plots_as_kicad_11(list) => Some(Gap::Image),
        _ => None,
    }
}

fn plots_as_kicad_11(image: &List) -> bool {
    let number = |name| image.child(name).and_then(|child| child.atom(0)).and_then(|atom| atom.raw.parse::<f64>().ok());
    number("rotate").is_none_or(|angle| angle.rem_euclid(90.0) == 0.0) && number("opacity").is_none_or(|opacity| opacity >= 1.0)
}
