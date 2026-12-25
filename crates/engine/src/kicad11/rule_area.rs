// Port of KiCad 11.0.0-rc1 SCH_IO_KICAD_SEXPR_PARSER::parseSchRuleArea (eeschema/sch_io/kicad_sexpr/sch_io_kicad_sexpr_parser.cpp),
// the variants of its instances.

use std::collections::HashMap;

use crate::kiid::Kiid;
use crate::sch::common::KiidPath;
use crate::sch::items::RuleAreaVariant;
use crate::sexpr::List;

pub(super) fn read(tree: &List) -> HashMap<Kiid, Vec<RuleAreaVariant>> {
    let text = |list: &List| list.atom(0).map(|atom| atom.text().into_owned()).unwrap_or_default();
    let mut areas = HashMap::new();
    for area in tree.children().filter(|child| child.name() == "rule_area") {
        let Some(uuid) = area.child("polyline").and_then(|line| line.child("uuid")).and_then(|uuid| Kiid::parse(&text(uuid))) else { continue };
        let paths = area.children().filter(|child| child.name() == "instances").flat_map(|instances| instances.children()).flat_map(|project| project.children());
        let variants = paths.filter(|path| path.name() == "path").flat_map(|path| {
            path.children().filter(|child| child.name() == "variant").map(|variant| {
                let flag = |name: &str| variant.child(name).map(|flag| flag.atom(0).is_none_or(|atom| atom.raw == "yes"));
                let name = variant.child("name").map(text).unwrap_or_default();
                RuleAreaVariant {
                    path: KiidPath::parse(&text(path)),
                    stored: name.clone(),
                    name,
                    dnp: flag("dnp"),
                    excluded_from_sim: flag("exclude_from_sim"),
                    excluded_from_bom: flag("in_bom").map(|in_bom| !in_bom),
                }
            })
        });
        areas.insert(uuid, variants.collect());
    }
    areas
}
