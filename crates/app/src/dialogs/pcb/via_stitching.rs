// Port of KiCad 11.0.0-rc1 pcbnew/dialogs/dialog_via_stitch_properties.cpp.

use kelvin_engine::core::{ArgDef, ArgKind};
use kelvin_engine::pcb::layer::F_CU;
use kelvin_engine::pcb::via_stitch::StitchLayout;
use serde_json::Value;

use super::LENGTH;
use crate::dialogs::{Control, Dialog, Picker, Values, text};
use crate::shell::State;
use crate::shell::palette::form::Form;

const NET: Control = Control::new(ArgDef::new("net", ArgKind::Text, "").required(), "Net", "").picker(Picker::Net(""));
const MODE: Control = Control::new(ArgDef::new("mode", ArgKind::Text, "").values(&["area", "guard"]).default("\"area\""), "Place vias", "").choices(&["All over the area", "Along a guarded net"]);
const GUARDED: Control = Control::new(ArgDef::new("guarded_net", ArgKind::Text, ""), "Guarded net", "").picker(Picker::Net(""));
const LAYOUT: Control = Control::new(ArgDef::new("layout", ArgKind::Text, "").values(&["plain", "staggered", "poisson"]).default("\"plain\""), "Pattern", "").choices(&["Plain grid", "Staggered grid", "Scattered"]);
const SEED: Control = Control::new(ArgDef::new("seed", ArgKind::Integer, "").default("0"), "Seed", "").help("Another number gives another scatter.");
const PITCH: Control = Control::new(ArgDef::new("pitch", ArgKind::Integer, LENGTH), "Pitch", "").help("Empty: 2 mm, or twice the via diameter if that is more.");
const DIAMETER: Control = Control::new(ArgDef::new("diameter", ArgKind::Integer, LENGTH), "Via diameter", "").help("Empty: the via of the default net class.");
const DRILL: Control = Control::new(ArgDef::new("drill", ArgKind::Integer, LENGTH), "Via hole", "").help("Empty: the hole of the default net class.");

static PLACE_CONTROLS: [Control; 8] = [NET, MODE, GUARDED, LAYOUT, SEED, PITCH, DIAMETER, DRILL];
static EDIT_CONTROLS: [Control; 9] =
    [NET, MODE, GUARDED, LAYOUT, SEED, PITCH, DIAMETER, DRILL, Control::new(ArgDef::new("clear_exclusions", ArgKind::Bool, "").default("false"), "Put deleted vias back", "")];

pub static PLACE_VIA_STITCHING: Dialog = Dialog {
    title: "Via Stitching",
    command: "board.place_via_stitching",
    controls: &PLACE_CONTROLS,
    args,
    shown,
    apply: "Draw the area",
    load: |s, form| {
        let net = form.creating.as_ref().map_or(0, |creating| creating.net);
        form.fill("net", s.doc.nets.iter().find(|known| net > 0 && known.code == net).map_or("", |known| known.name.as_str()));
    },
    ..Dialog::PLAIN
};

pub static EDIT_VIA_STITCHING: Dialog = Dialog {
    title: "Via Stitching Properties",
    command: "board.edit_via_stitching",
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
    let guards = text(values, "mode") == "guard";
    match name {
        "guarded_net" => guards,
        "layout" => !guards,
        "seed" => !guards && text(values, "layout") == "poisson",
        _ => true,
    }
}

fn args(values: &Values, _: &Form) -> Values {
    let mut args: Values = values.iter().filter(|(name, value)| *name != "mode" && !value.is_null() && **value != "").map(|(name, value)| (name.clone(), value.clone())).collect();
    if text(values, "mode") != "guard" {
        args.insert("guarded_net".into(), Value::from(""));
    }
    args
}

fn load(s: &State, form: &mut Form) {
    let Some(board) = s.board() else { return };
    let Some(stitch) = board.generators.iter().find(|area| form.ids.contains(&area.uuid.to_string())).and_then(|area| area.stitch.as_deref()) else { return };
    form.fill("net", &stitch.net_name);
    form.choose("mode", if stitch.guards { "guard" } else { "area" });
    form.fill("guarded_net", &stitch.guarded_net_name);
    form.choose("layout", match stitch.layout {
        StitchLayout::Plain => "plain",
        StitchLayout::Staggered => "staggered",
        StitchLayout::Poisson => "poisson",
    });
    form.fill("seed", &stitch.seed.to_string());
    form.fill_length("pitch", i64::from(stitch.pitch));
    form.fill_length("diameter", i64::from(stitch.via.width(F_CU)));
    form.fill_length("drill", i64::from(stitch.via.padstack.drill.size.x));
}
