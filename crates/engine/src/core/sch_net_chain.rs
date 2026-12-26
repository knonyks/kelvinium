// Port of KiCad 11.0.0-rc1 eeschema/connectivity/conn_netchain_manager.cpp (CreateNetChainFromPotential,
// RenameCommittedNetChain, DeleteCommittedNetChain, ReplaceNetChainTerminalPin) and SCH_EDITOR_CONTROL::RemoveFromNetChain
// (eeschema/tools/sch_editor_control.cpp).

use std::collections::{BTreeMap, BTreeSet};

use serde_json::{Value, json};

use crate::core::ReadScope;
use crate::kicad11::{Passthrough, SavedChain};
use crate::kiid::Kiid;
use crate::sch::annotate::symbol_ref;
use crate::sch::common::KiidPath;
use crate::sch::connectivity::design::Design as Resolver;
use crate::sch::connectivity::net_chain::{NetChain, Survey, is_valid_name};
use crate::sch::screen::SchItem;

use super::args::{ArgDef, ArgKind, Args};
use super::commands::CommandDef;
use super::commit::Commit;
use super::design::{Design, DocId};
use super::queries::QueryDef;
use super::sch_connection::{Node, recalculate, resolve};
use super::{CommandError, Engine};

const CHAIN_CLASSES: &str = "net_settings.net_chain_classes";
const PIN: &str = "as reference.number, for example R1.2";

pub(super) const NET_CHAINS: QueryDef = QueryDef {
    name: "schematic.net_chains",
    effects: &[],
    scope: ReadScope::Schematic,
    title: "Net chains",
    description: "Returns the net chains of a KiCad 11 schematic, and the possible ones that no net chain takes: nets that series parts join in a line. \
                  Each has its name, nets and two end pins; net_chain.create makes a net chain of a possible one from its end pins.",
    args: &[],
    run: net_chains,
};

pub(super) const CREATE: CommandDef = CommandDef {
    name: "net_chain.create",
    effects: &[],
    title: "Create net chain",
    description: "Creates a net chain between two pins that series parts join, in a KiCad 11 schematic. The query schematic.net_chains lists the possible net chains and their end pins.",
    args: &[
        ArgDef::new("from", ArgKind::Text, "The first end pin, as reference.number, for example R1.2.").required(),
        ArgDef::new("to", ArgKind::Text, "The other end pin, as reference.number.").required(),
        ArgDef::new("name", ArgKind::Text, "Name without spaces, quotes and round brackets. Omitted: the name of a label on the net chain, or a numbered one."),
        ArgDef::new("net_class", ArgKind::Text, "Net class of the project that the nets of the net chain get."),
        ArgDef::new("chain_class", ArgKind::Text, "Net chain class, for design rules."),
        ArgDef::new("color", ArgKind::Text, "Color as #rrggbb, #rrggbbaa or default."),
    ],
    kicad_actions: &[],
    run: create,
};

pub(super) const EDIT: CommandDef = CommandDef {
    name: "net_chain.edit",
    effects: &[],
    title: "Edit net chain",
    description: "Changes a net chain of a KiCad 11 schematic: its name, end pins, classes and color. An omitted value stays.",
    args: &[
        ArgDef::new("name", ArgKind::Text, "The net chain.").required(),
        ArgDef::new("new_name", ArgKind::Text, "New name without spaces, quotes and round brackets."),
        ArgDef::new("from", ArgKind::Text, "New first end pin on a net of the net chain, as reference.number."),
        ArgDef::new("to", ArgKind::Text, "New other end pin on a net of the net chain, as reference.number."),
        ArgDef::new("net_class", ArgKind::Text, "Net class of the project that the nets of the net chain get; empty for none."),
        ArgDef::new("chain_class", ArgKind::Text, "Net chain class, for design rules; empty for none."),
        ArgDef::new("color", ArgKind::Text, "Color as #rrggbb, #rrggbbaa or default."),
    ],
    kicad_actions: &[],
    run: edit,
};

pub(super) const DELETE: CommandDef = CommandDef {
    name: "net_chain.delete",
    effects: &[],
    title: "Delete net chain",
    description: "Deletes a net chain of a KiCad 11 schematic and its net chain class. The nets and parts stay.",
    args: &[ArgDef::new("name", ArgKind::Text, "The net chain.").required()],
    kicad_actions: &[],
    run: delete,
};

pub(super) const REMOVE_NET: CommandDef = CommandDef {
    name: "net_chain.remove_net",
    effects: &[],
    title: "Remove net from net chain",
    description: "Takes a net out of its net chain: the parts that join it to the net chain get passthrough \"block\". Refuses a net between the end pins, as the net chain would fall apart.",
    args: &[ArgDef::new("net", ArgKind::Text, "Name of the net.").required()],
    kicad_actions: &[],
    run: remove_net,
};

pub(super) const SET_PASSTHROUGH: CommandDef = CommandDef {
    name: "symbol.set_passthrough",
    effects: &[],
    title: "Set net chain passthrough",
    description: "Sets whether net chains go through two-pin symbols of a KiCad 11 schematic, as the Symbol Properties dialog does.",
    args: &[
        ArgDef::new("ids", ArgKind::Ids, "Uuids of symbols of one sheet.").required(),
        ArgDef::new("mode", ArgKind::Text, "default: when both pins have wires in one line; block: never; force: whenever both pins have a wire.").values(&["default", "block", "force"]).required(),
    ],
    kicad_actions: &[],
    run: set_passthrough,
};

fn survey<R>(design: &Design, look: impl FnOnce(&Survey) -> R) -> Result<R, CommandError> {
    let resolver = Resolver::new(design.loaded_schematic()?, Vec::new(), design.text_vars.clone());
    let graph = recalculate(design, &resolver);
    Ok(look(&Survey::new(&graph)))
}

fn root(design: &Design) -> Result<usize, CommandError> {
    let root = design.loaded_schematic()?.hierarchy.first().map_or(0, |sheet| sheet.screen);
    kicad11(design, root).map(|()| root)
}

fn kicad11(design: &Design, screen: usize) -> Result<(), CommandError> {
    if design.schematic_is_kicad11(DocId::Screen(screen)) {
        return Ok(());
    }
    Err(CommandError::Refused("This is a KiCad 10 file, which cannot hold net chains. Open a KiCad 11 file instead.".to_owned()))
}

fn net_chains(engine: &Engine, _: &Args) -> Result<Value, CommandError> {
    let classes = engine.project.as_ref().and_then(|project| project.file.get(CHAIN_CLASSES)).cloned().unwrap_or_default();
    let written = |chain: &NetChain| {
        let end = |(reference, pin): &(String, String)| format!("{reference}.{pin}");
        let color = chain.color.map_or(String::new(), |channels| channels.iter().fold("#".to_owned(), |text, channel| format!("{text}{channel:02x}")));
        json!({
            "name": chain.name, "nets": chain.named_nets().collect::<Vec<_>>(), "from": end(&chain.ends[0]), "to": end(&chain.ends[1]),
            "net_class": chain.net_class, "chain_class": classes[&chain.name].as_str().unwrap_or_default(), "color": color,
        })
    };
    survey(engine.design(), |survey| json!({ "chains": survey.chains.iter().map(written).collect::<Vec<_>>(), "possible": survey.possible.iter().map(written).collect::<Vec<_>>() }))
}

fn pin(args: &Args, name: &str) -> Result<Option<(String, String)>, CommandError> {
    let Some(text) = args.opt_text(name) else { return Ok(None) };
    let (reference, number) = text.rsplit_once('.').filter(|(reference, number)| !reference.is_empty() && !number.is_empty()).ok_or_else(|| CommandError::argument(name, format!("{text:?} is not a pin {PIN}")))?;
    Ok(Some((reference.to_owned(), number.to_owned())))
}

fn check_name(name: &str, argument: &str, taken: &BTreeMap<String, SavedChain>) -> Result<(), CommandError> {
    if !is_valid_name(name) {
        return Err(CommandError::argument(argument, "a net chain needs a name without spaces, quotes and round brackets".to_owned()));
    }
    if taken.contains_key(name) {
        return Err(CommandError::argument(argument, format!("there is already a net chain {name:?}")));
    }
    Ok(())
}

fn change(commit: &mut Commit, edit: impl FnOnce(&mut BTreeMap<String, SavedChain>)) -> Result<(), CommandError> {
    let root = root(commit.design())?;
    commit.edit_screen_settings(root, |settings| {
        edit(&mut settings.net_chains.chains);
        Ok(())
    })
}

fn patch(commit: &Commit, chain: &mut SavedChain, args: &Args) -> Result<(), CommandError> {
    if let Some(class) = args.opt_text("net_class") {
        let known = commit.project().is_none_or(|project| project.file.net_settings().classes.iter().any(|known| known.name == class));
        if !class.is_empty() && !known {
            return Err(CommandError::argument("net_class", format!("the project has no net class {class:?}")));
        }
        chain.net_class = class.to_owned();
    }
    if let Some(color) = super::sch_global_edit::parse_color(args, "color")? {
        let channels = [color.r, color.g, color.b, color.a].map(|channel| (channel * 255.0).round() as u8);
        chain.color = (color.a > 0.0).then_some(channels);
    }
    Ok(())
}

fn set_chain_class(commit: &mut Commit, name: &str, class: Option<&str>) -> Result<(), CommandError> {
    commit.edit_project(|file| {
        let mut classes = file.get(CHAIN_CLASSES).and_then(Value::as_object).cloned().unwrap_or_default();
        let changed = match class.filter(|class| !class.is_empty()) {
            Some(class) => classes.insert(name.to_owned(), class.into()) != Some(class.into()),
            None => classes.remove(name).is_some(),
        };
        if changed {
            file.set(CHAIN_CLASSES, classes.into());
        }
        Ok(())
    })
}

fn create(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let taken = commit.design().screen_settings(root(commit.design())?).net_chains.chains;
    let [from, to] = ["from", "to"].map(|name| pin(args, name));
    let ends = [from?.expect("a required argument"), to?.expect("a required argument")];
    let found = survey(commit.design(), |survey| {
        let mut nets = Vec::new();
        for (end, name) in ends.iter().zip(["from", "to"]) {
            nets.push(survey.net_of(end).ok_or_else(|| CommandError::argument(name, format!("no single connected pin {}.{}", end.0, end.1)))?);
        }
        let joins = |chain: &&NetChain| nets.iter().all(|net| chain.nets.contains(*net));
        if let Some(chain) = survey.chains.iter().find(|chain| nets.iter().any(|net| chain.nets.contains(*net))) {
            return Err(CommandError::Refused(format!("The net chain {:?} already takes a net of these pins.", chain.name)));
        }
        survey.possible.iter().find(joins).cloned().ok_or_else(|| CommandError::Refused("No line of series parts joins these pins.".to_owned()))
    })??;
    if ends[0] == ends[1] {
        return Err(CommandError::argument("to", "a net chain ends at two different pins".to_owned()));
    }
    let name = args.opt_text("name").unwrap_or(&found.name).to_owned();
    check_name(&name, "name", &taken)?;
    let mut chain = SavedChain { ends: Some(ends), nets: found.named_nets().cloned().collect(), ..SavedChain::default() };
    patch(commit, &mut chain, args)?;
    if let Some(class) = args.opt_text("chain_class") {
        set_chain_class(commit, &name, Some(class))?;
    }
    commit.output(json!({ "name": name }));
    change(commit, |chains| {
        chains.insert(name, chain);
    })
}

fn saved(commit: &Commit, args: &Args) -> Result<(BTreeMap<String, SavedChain>, String, SavedChain), CommandError> {
    let mut chains = commit.design().screen_settings(root(commit.design())?).net_chains.chains;
    let name = args.text("name").to_owned();
    let chain = chains.remove(&name).ok_or_else(|| CommandError::argument("name", format!("the schematic has no net chain {name:?}")))?;
    Ok((chains, name, chain))
}

fn edit(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let (others, old, mut chain) = saved(commit, args)?;
    let new = args.opt_text("new_name").unwrap_or(&old).to_owned();
    if new != old {
        check_name(&new, "new_name", &others)?;
    }
    for (at, name) in ["from", "to"].into_iter().enumerate() {
        let Some(end) = pin(args, name)?.filter(|end| chain.ends.as_ref().is_none_or(|ends| ends[at] != *end)) else { continue };
        let on_chain = survey(commit.design(), |survey| {
            let found = survey.chains.iter().find(|chain| chain.name == old);
            survey.net_of(&end).zip(found).is_some_and(|(net, chain)| chain.nets.contains(net))
        })?;
        if !on_chain {
            return Err(CommandError::argument(name, format!("{}.{} is not a single pin on a net of the net chain", end.0, end.1)));
        }
        chain.ends.get_or_insert_default()[at] = end;
    }
    if chain.ends.as_ref().is_some_and(|[from, to]| from == to) {
        return Err(CommandError::argument("to", "a net chain ends at two different pins".to_owned()));
    }
    patch(commit, &mut chain, args)?;
    let class = commit.project().and_then(|project| project.file.get(CHAIN_CLASSES)?.get(&old)?.as_str().map(str::to_owned));
    let wanted = args.opt_text("chain_class").map(str::to_owned).or(class.clone());
    if new != old && class.is_some() {
        set_chain_class(commit, &old, None)?;
    }
    if (new != old || wanted != class) && wanted.is_some() {
        set_chain_class(commit, &new, wanted.as_deref())?;
    }
    change(commit, |chains| {
        chains.remove(&old);
        chains.insert(new, chain);
    })
}

fn delete(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let (_, name, _) = saved(commit, args)?;
    if commit.project().is_some() {
        set_chain_class(commit, &name, None)?;
    }
    change(commit, |chains| {
        chains.remove(&name);
    })
}

fn block(commit: &mut Commit, screen: usize, ids: &[Kiid], mode: Option<Passthrough>) -> Result<(), CommandError> {
    kicad11(commit.design(), screen)?;
    commit.edit_screen_settings(screen, |settings| {
        for id in ids {
            match mode {
                Some(mode) => settings.net_chains.passthrough.insert(*id, mode),
                None => settings.net_chains.passthrough.remove(id),
            };
        }
        Ok(())
    })
}

fn remove_net(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let net = args.text("net");
    let holds = |survey: &Survey| survey.chains.iter().find(|chain| chain.nets.contains(net)).cloned();
    let (chain, parts) = survey(commit.design(), |survey| holds(survey).map(|chain| (survey.parts_joining(&chain, net), chain)).map(|(parts, chain)| (chain, parts)))?
        .ok_or_else(|| CommandError::argument("net", format!("no net chain takes the net {net:?}")))?;
    for (screen, id) in parts {
        block(commit, screen, &[id], Some(Passthrough::Block))?;
    }
    if survey(commit.design(), |survey| holds(survey).is_some() || !survey.chains.iter().any(|left| left.name == chain.name))? {
        return Err(CommandError::Refused(format!("The net {net:?} lies between the end pins of the net chain {:?}. Move an end pin first.", chain.name)));
    }
    Ok(())
}

fn set_passthrough(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let ids = args.ids("ids");
    let (doc, nodes) = resolve(commit.design(), ids)?;
    let DocId::Screen(screen) = doc else { unreachable!("resolve returns a screen") };
    let symbols = |node: &Node| matches!(node, Node::Item(index) if matches!(commit.design().screen(doc).items[*index], SchItem::Symbol(_)));
    if nodes.len() < ids.len() || !nodes.iter().all(symbols) {
        return Err(CommandError::bad_argument("ids", "only symbols have a passthrough"));
    }
    block(commit, screen, ids, Passthrough::from_token(args.text("mode")))
}

type References = Vec<(KiidPath, Kiid, String)>;

pub(super) fn end_references(design: &Design) -> References {
    let Ok(schematic) = design.loaded_schematic() else { return References::new() };
    let chains = schematic.hierarchy.first().map(|sheet| &schematic.screens[sheet.screen].screen.net_chains.chains);
    let ends: BTreeSet<&str> = chains.into_iter().flatten().flat_map(|(_, chain)| chain.ends.iter().flatten()).map(|(reference, _)| reference.as_str()).collect();
    if ends.is_empty() {
        return References::new();
    }
    let mut found = References::new();
    for path in &schematic.hierarchy {
        for item in &schematic.screens[path.screen].screen.items {
            if let SchItem::Symbol(symbol) = item {
                let reference = symbol_ref(symbol, &path.path);
                if ends.contains(reference.as_str()) {
                    found.push((path.path.clone(), symbol.uuid, reference));
                }
            }
        }
    }
    found
}

pub(super) fn follow_references(commit: &mut Commit, before: References) -> Result<(), CommandError> {
    if before.is_empty() {
        return Ok(());
    }
    let schematic = commit.design().loaded_schematic()?;
    let mut renamed: BTreeMap<&str, BTreeSet<String>> = BTreeMap::new();
    for (sheet, uuid, old) in &before {
        let Some(path) = schematic.hierarchy.iter().find(|path| path.path == *sheet) else { continue };
        let symbol = schematic.screens[path.screen].screen.items.iter().find_map(|item| match item {
            SchItem::Symbol(symbol) if symbol.uuid == *uuid => Some(symbol),
            _ => None,
        });
        renamed.entry(old).or_default().extend(symbol.map(|symbol| symbol_ref(symbol, &path.path)));
    }
    let renamed: BTreeMap<&str, &String> = renamed.iter().filter(|(_, new)| new.len() == 1).filter_map(|(old, new)| new.first().map(|new| (*old, new))).filter(|(old, new)| old != new).collect();
    if renamed.is_empty() {
        return Ok(());
    }
    change(commit, |chains| {
        for (reference, _) in chains.values_mut().flat_map(|chain| chain.ends.iter_mut().flatten()) {
            if let Some(new) = renamed.get(reference.as_str()) {
                *reference = (*new).clone();
            }
        }
    })
}
