// Port of KiCad 11.0.0-rc1 pcbnew/dialogs/dialog_microvia_stack.cpp.

use kelvin_engine::core::{ArgDef, ArgKind};
use serde_json::Value;

use super::LENGTH;
use crate::dialogs::{Control, Dialog, Picker, Values, text};
use crate::shell::State;
use crate::shell::palette::form::Form;

const START: Control = Control::new(ArgDef::new("start_layer", ArgKind::Text, "").required(), "Start layer", "").picker(Picker::Copper(""));
const END: Control = Control::new(ArgDef::new("end_layer", ArgKind::Text, "").required(), "End layer", "").picker(Picker::Copper(""));
const STYLE: Control = Control::new(ArgDef::new("style", ArgKind::Text, "").values(&["stacked", "staggered"]).default("\"stacked\""), "Type", "").choices(&["Stacked", "Staggered"]);
const PITCH: Control = Control::new(ArgDef::new("pitch", ArgKind::Integer, LENGTH), "Pitch", "").help("Empty: twice the via diameter.");
const NETCLASS: Control = Control::new(ArgDef::new("use_netclass", ArgKind::Bool, "").default("false"), "Use net class values", "");
const DIAMETER: Control = Control::new(ArgDef::new("diameter", ArgKind::Integer, LENGTH), "Via diameter", "").help("Empty: the via of the default net class.");
const DRILL: Control = Control::new(ArgDef::new("drill", ArgKind::Integer, LENGTH), "Via hole", "").help("Empty: the hole of the default net class.");
const FILLED: Control = Control::new(ArgDef::new("filled", ArgKind::Bool, "").default("true"), "Copper-filled", "");
const CAPPED: Control = Control::new(ArgDef::new("capped", ArgKind::Bool, "").default("false"), "Capped", "");
const AT: Control = Control::new(ArgDef::new("at", ArgKind::Point, "").required(), "Position", "");
const ANGLE: Control = Control::new(ArgDef::new("angle", ArgKind::Number, "").default("0"), "Direction", "").help("Degrees. The vias lead away from the first one this way.");

static PLACE_CONTROLS: [Control; 11] = [AT, START, END, STYLE, PITCH, ANGLE, NETCLASS, DIAMETER, DRILL, FILLED, CAPPED];
static EDIT_CONTROLS: [Control; 9] = [START, END, STYLE, PITCH, NETCLASS, DIAMETER, DRILL, FILLED, CAPPED];

pub static PLACE_VIA_STACK: Dialog = Dialog {
    title: "Microvia Stack",
    command: "board.place_via_stack",
    controls: &PLACE_CONTROLS,
    args,
    shown,
    apply: "Place",
    load: |s, form| {
        let Some(board) = s.board() else { return };
        let layers = kelvin_engine::pcb::layer::copper_stack(board.copper_layer_count);
        form.fill("start_layer", &board.layer_name(layers[0]));
        form.fill("end_layer", &board.layer_name(layers[2.min(layers.len() - 1)]));
    },
    ..Dialog::PLAIN
};

pub static EDIT_VIA_STACK: Dialog = Dialog {
    title: "Microvia Stack Properties",
    command: "board.edit_via_stack",
    controls: &EDIT_CONTROLS,
    args: |values, form| {
        let mut args = args(values, form);
        args.insert("id".into(), Value::from(form.ids.first().cloned().unwrap_or_default()));
        args
    },
    shown,
    apply: "Apply",
    selection: true,
    load,
    ..Dialog::PLAIN
};

fn shown(values: &Values, name: &str) -> bool {
    match name {
        "pitch" | "angle" | "filled" => text(values, "style") == "staggered",
        "diameter" | "drill" => values.get("use_netclass") != Some(&Value::Bool(true)),
        _ => true,
    }
}

fn args(values: &Values, _: &Form) -> Values {
    let mut args: Values = values.iter().filter(|(name, value)| *name != "style" && !value.is_null() && **value != "" && shown(values, name)).map(|(name, value)| (name.clone(), value.clone())).collect();
    args.insert("staggered".into(), Value::from(text(values, "style") == "staggered"));
    args
}

fn load(s: &State, form: &mut Form) {
    let Some(board) = s.board() else { return };
    let Some(generator) = board.generators.iter().find(|stack| form.ids.contains(&stack.uuid.to_string())) else { return };
    let Some(stack) = generator.stack.as_deref() else { return };
    form.fill("start_layer", &board.layer_name(generator.layer));
    form.fill("end_layer", &board.layer_name(stack.end));
    form.choose("style", if stack.staggered { "staggered" } else { "stacked" });
    for (name, length) in [("pitch", stack.pitch), ("diameter", stack.size), ("drill", stack.drill)] {
        if length > 0 {
            form.fill_length(name, i64::from(length));
        }
    }
    for (name, on) in [("use_netclass", stack.use_netclass), ("filled", stack.filled), ("capped", stack.capped)] {
        form.toggle(name, on);
    }
}
