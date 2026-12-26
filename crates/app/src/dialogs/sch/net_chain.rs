// Port of KiCad 11.0.0-rc1 eeschema/dialogs/dialog_create_net_chain.cpp and panel_setup_net_chains.cpp, one net chain at a time.

use kelvin_engine::core::{ArgDef, ArgKind};
use serde_json::{Value, json};

use crate::dialogs::{Control, Dialog, Values, text};
use crate::shell::State;
use crate::shell::palette::form::Form;

const NAME: Control = Control::new(ArgDef::new("new_name", ArgKind::Text, "").required(), "Name", "").help("No spaces, quotes and round brackets.");
const NET_CLASS: Control = Control::new(ArgDef::new("net_class", ArgKind::Text, "").required(), "Net class", "");
const CHAIN_CLASS: Control = Control::new(ArgDef::new("chain_class", ArgKind::Text, ""), "Net chain class", "").help("Custom rules find it with inNetChainClass.");
const COLOR: Control = Control::new(ArgDef::new("color", ArgKind::Text, ""), "Color", "").help("#rrggbb, or empty for none.");

static CREATE_CONTROLS: [Control; 5] =
    [Control::new(ArgDef::new("chain", ArgKind::Text, "").required(), "Nets", "").help("Nets that series parts join in a line."), NAME, NET_CLASS, CHAIN_CLASS, COLOR];

static EDIT_CONTROLS: [Control; 7] = [
    Control::new(ArgDef::new("name", ArgKind::Text, "").required(), "Net chain", ""),
    NAME,
    Control::new(ArgDef::new("from", ArgKind::Text, "").required(), "First end pin", "").help("As reference.number, for example R1.2."),
    Control::new(ArgDef::new("to", ArgKind::Text, "").required(), "Other end pin", "").help("As reference.number, for example R1.2."),
    NET_CLASS,
    CHAIN_CLASS,
    COLOR,
];

pub static CREATE_NET_CHAIN: Dialog = Dialog {
    title: "Create Net Chain",
    command: "net_chain.create",
    controls: &CREATE_CONTROLS,
    args: create_args,
    renamed: &[("name", "new_name"), ("from", "chain"), ("to", "chain")],
    changed: |form, name| show(form, name, "chain"),
    apply: "Create",
    load: |s, form| load(s, form, "possible", "chain"),
    ..Dialog::PLAIN
};

pub static EDIT_NET_CHAIN: Dialog = Dialog {
    title: "Edit Net Chain",
    command: "net_chain.edit",
    controls: &EDIT_CONTROLS,
    changed: |form, name| show(form, name, "name"),
    apply: "Apply",
    load: |s, form| load(s, form, "chains", "name"),
    ..Dialog::PLAIN
};

fn load(s: &State, form: &mut Form, list: &str, choice: &str) {
    let Some(answer) = s.engine.as_ref().and_then(|engine| engine.query("schematic.net_chains", &json!({})).ok()) else { return };
    let chains = answer[list].as_array().cloned().unwrap_or_default();
    let named = |key: &str| chains.iter().map(|chain| chain[key].as_str().unwrap_or_default().to_owned()).collect::<Vec<_>>();
    let (names, from, to) = (named("name"), named("from"), named("to"));
    if let Some(field) = form.fields.iter_mut().find(|field| field.def.name == choice) {
        field.set_choices(&names, (!names.is_empty()).then_some(0));
        field.choice_labels = (0..names.len()).map(|at| format!("{} · {} – {}", names[at], from[at], to[at])).collect();
    }
    let project = s.engine.as_ref().and_then(|engine| engine.project.as_ref());
    let classes: Vec<String> = std::iter::once(String::new()).chain(project.into_iter().flat_map(|project| project.file.net_settings().classes).map(|class| class.name)).collect();
    if let Some(field) = form.fields.iter_mut().find(|field| field.def.name == "net_class") {
        field.set_choices(&classes, Some(0));
        field.choice_labels = classes.iter().map(|class| if class.is_empty() { "None".to_owned() } else { class.clone() }).collect();
    }
    form.pool = chains.iter().map(Value::to_string).collect();
    show(form, choice, choice);
}

fn chosen(form: &Form, choice: &str) -> Option<Value> {
    let values = form.values();
    let name = text(&values, choice);
    form.pool.iter().filter_map(|chain| serde_json::from_str::<Value>(chain).ok()).find(|chain| chain["name"] == name)
}

fn show(form: &mut Form, changed: &str, choice: &str) {
    let Some(chain) = (changed == choice).then(|| chosen(form, choice)).flatten() else { return };
    for (field, key) in [("new_name", "name"), ("from", "from"), ("to", "to"), ("chain_class", "chain_class"), ("color", "color")] {
        form.fill(field, chain[key].as_str().unwrap_or_default());
    }
    if let Some(field) = form.fields.iter_mut().find(|field| field.def.name == "net_class") {
        let classes: Vec<String> = field.choices().iter().filter_map(Value::as_str).map(str::to_owned).collect();
        field.set_choices(&classes, classes.iter().position(|class| *class == chain["net_class"]));
    }
    form.messages = chain["nets"].as_array().into_iter().flatten().filter_map(Value::as_str).map(|net| ("info".to_owned(), net.to_owned())).collect();
}

fn create_args(values: &Values, form: &Form) -> Values {
    let mut args = values.clone();
    args.remove("chain");
    let name = args.remove("new_name").unwrap_or_default();
    args.insert("name".into(), name);
    if let Some(chain) = chosen(form, "chain") {
        args.extend(["from", "to"].map(|key| (key.to_owned(), chain[key].clone())));
    }
    if text(values, "chain_class").is_empty() {
        args.remove("chain_class");
    }
    args
}
