// Port of KiCad 11.0.0-rc1 SCH_SCREEN::DeleteVariant, RenameVariant and CopyVariant (eeschema/sch_screen.cpp) for the variant tokens that KiCad 10 does not write.

use std::collections::HashMap;

use crate::kiid::Kiid;
use crate::sch::common::KiidPath;
use crate::sch::screen::{SchItem, Screen};
use crate::sexpr::{FormatMode, List, Writer};

type Current = HashMap<(Kiid, String), Vec<(String, String)>>;

pub(super) fn current(screen: &Screen) -> Current {
    let mut current = Current::new();
    for item in &screen.items {
        match item {
            SchItem::Symbol(symbol) => {
                for instance in &symbol.instances {
                    let kept = instance.variants.iter().filter_map(|(name, variant)| Some((name.clone(), variant.stored.clone()?)));
                    current.insert((symbol.uuid, instance.path.as_string()), kept.collect());
                }
            }
            SchItem::RuleArea(area) => {
                for variant in &area.variants {
                    current.entry((area.polyline.uuid, variant.path.as_string())).or_default().push((variant.name.clone(), variant.stored.clone()));
                }
                current.entry((area.polyline.uuid, String::new())).or_default();
            }
            _ => {}
        }
    }
    current
}

pub(super) fn follow(source: &str, current: &Current) -> String {
    let tree = super::view::tree(source).expect("the text parsed when the file was opened");
    let text = |list: &List| list.atom(0).map(|atom| atom.text().into_owned()).unwrap_or_default();
    let mut edits = Vec::new();
    for item in tree.children() {
        let owner = if item.name() == "rule_area" { item.child("polyline") } else { Some(item).filter(|item| item.name() == "symbol") };
        let Some(uuid) = owner.and_then(|owner| owner.child("uuid")).and_then(|uuid| Kiid::parse(&text(uuid))) else { continue };
        let projects = item.children().filter(|child| child.name() == "instances").flat_map(|instances| instances.children());
        for path in projects.flat_map(|project| project.children()).filter(|child| child.name() == "path") {
            let id = KiidPath::parse(&text(path)).as_string();
            let gone = Vec::new();
            let kept = match current.get(&(uuid, id)) {
                Some(kept) => kept,
                None if item.name() == "rule_area" && current.contains_key(&(uuid, String::new())) => &gone,
                None => continue,
            };
            let variants: Vec<(String, &List)> = path.children().filter(|child| child.name() == "variant").map(|variant| (variant.child("name").map(text).unwrap_or_default(), variant)).collect();
            for (stored, variant) in &variants {
                let names: Vec<&String> = kept.iter().filter(|(_, from)| from == stored).map(|(name, _)| name).collect();
                if names == [stored] {
                    continue;
                }
                let Some(name) = variant.child("name") else { continue };
                let copies = names.iter().map(|new| {
                    let mut written = Writer::new();
                    written.open("name").string(new).close();
                    source[variant.span.start..name.span.start].to_owned() + written.finish(FormatMode::Normal).trim_end() + &source[name.span.end..variant.span.end]
                });
                edits.push((variant.span.clone(), copies.collect::<Vec<_>>().join(" ")));
            }
        }
    }
    edits.sort_by_key(|(span, _)| span.start);
    let mut out = source.to_owned();
    for (span, text) in edits.into_iter().rev() {
        out.replace_range(span, &text);
    }
    out
}
