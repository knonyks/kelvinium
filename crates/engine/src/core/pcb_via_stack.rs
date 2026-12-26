// Port of KiCad 11.0.0-rc1 pcbnew/generators/pcb_via_stack.cpp, of GENERATOR_TOOL::MakeViaStackFromSelection in
// pcbnew/tools/generator_tool.cpp, of pcbnew/dialogs/dialog_microvia_stack.cpp and of the via_stack_presets
// parameter of pcbnew/board_design_settings.cpp.

use serde_json::{Value as Json, json};

use crate::geom::V2;
use crate::kiid::Kiid;
use crate::libeval::drc_rule::{DrcConstraintType, MinOptMax, Severity};
use crate::pcb::board::Board;
use crate::pcb::design_settings::BoardDesignSettings;
use crate::pcb::expr::item::ItemId;
use crate::pcb::generator::{Generator, TuningPattern};
use crate::pcb::item_hit::track_hit_point;
use crate::pcb::layer::{F_CU, PcbLayerId, UNDEFINED_LAYER};
use crate::pcb::net_settings::NetSettings;
use crate::pcb::pad::PadAttrib;
use crate::pcb::track::{BoardTrack, Track, Via};
use crate::pcb::via_stack::{ViaStack, hop_chain, span};
use crate::project::project_file::ProjectFile;
use crate::router::pcb_tuning_pattern::PatternEdit;
use crate::pcb::trigo::{EdaAngle, rotate_point_about};
use crate::pcb::units::mm_to_iu;

use super::CommandError;
use super::args::{ArgDef, ArgKind, Args};
use super::commands::CommandDef;
use super::commit::Commit;
use super::design::{DocId, Item};
use super::pcb_align::refuse_locked;
use super::pcb_edit::modify_board;
use super::pcb_item::BoardItem;
use super::pcb_route::copper_layer;
use super::pcb_via::current_via_size;
use super::pcb_via_drc::{violates_drc, with_drc_engine};

const MAX_PITCH: i32 = 25_000_000;
const NAME: &str = "Microvia Stack";
const LOOSE_SPAN: &str = "the two layers must be different copper layers of the board";

const START: ArgDef = ArgDef::new("start_layer", ArgKind::Text, "The copper layer the first via starts on.");
const END: ArgDef = ArgDef::new("end_layer", ArgKind::Text, "The copper layer the last via ends on.");
const STAGGERED: ArgDef = ArgDef::new("staggered", ArgKind::Bool, "Put the vias side by side, joined by short tracks, instead of one on top of the other.");
const PITCH: ArgDef = ArgDef::new("pitch", ArgKind::Integer, "Distance between the vias of a staggered stack in nanometres, 25000000 at most.");
const DIAMETER: ArgDef = ArgDef::new("diameter", ArgKind::Integer, "Via diameter in nanometres.");
const DRILL: ArgDef = ArgDef::new("drill", ArgKind::Integer, "Via drill in nanometres.");
const NETCLASS: ArgDef = ArgDef::new("use_netclass", ArgKind::Bool, "Take the microvia size of the net class instead of diameter and drill.");
const FILLED: ArgDef = ArgDef::new("filled", ArgKind::Bool, "Fill the vias with copper. The vias of a stack that is not staggered are always filled.");
const CAPPED: ArgDef = ArgDef::new("capped", ArgKind::Bool, "Cap the vias that reach an outer layer.");

pub(super) const PLACE: CommandDef = CommandDef {
    name: "board.place_via_stack",
    effects: &[],
    title: "Place microvia stack",
    description: "Joins two copper layers with a stack of microvias, one for each step between neighbouring layers, as KiCad \
                  11's Place Microvia Stack tool does. The stack stays one object: it moves as a whole and \
                  board.edit_via_stack changes it. The vias take the net of the copper at the first via. Only a KiCad 11 \
                  board can hold it. The output gives the id of the stack and the number of vias. \
                  Example: {\"at\":[100000000,80000000],\"start_layer\":\"F.Cu\",\"end_layer\":\"In2.Cu\"}.",
    args: &[
        ArgDef::new("at", ArgKind::Point, "The place [x, y] of the first via in nanometres.").required(),
        ArgDef::new("hops", ArgKind::Points, "The places of the further vias of a staggered stack. Where places are missing, the stack goes on in a straight line."),
        ArgDef::new("angle", ArgKind::Number, "Without hops: the direction in degrees in which a staggered stack leads away from its first via.").default("0"),
        ArgDef::new("preset", ArgKind::Text, "Start from this preset of the project."),
        START, END, STAGGERED, PITCH, DIAMETER, DRILL, NETCLASS, FILLED, CAPPED,
        ArgDef::new("net", ArgKind::Text, "The net of the vias, where the first via lands on no copper."),
        ArgDef::new("allow_drc_violations", ArgKind::Bool, "Place the stack even if it breaks a clearance rule.").default("false"),
    ],
    kicad_actions: &["pcbnew.InteractiveDrawing.viaStack"],
    run: place,
};

pub(super) const EDIT: CommandDef = CommandDef {
    name: "board.edit_via_stack",
    effects: &[],
    title: "Edit microvia stack",
    description: "Changes the settings of a microvia stack and builds its vias anew, as KiCad 11's Microvia Stack Properties \
                  dialog does. Settings that are not given stay. The output gives the number of vias.",
    args: &[ArgDef::new("id", ArgKind::Id, "The microvia stack.").required(), START, END, STAGGERED, PITCH, DIAMETER, DRILL, NETCLASS, FILLED, CAPPED],
    kicad_actions: &["pcbnew.InteractiveEdit.properties"],
    run: edit,
};

pub(super) const MAKE: CommandDef = CommandDef {
    name: "board.make_via_stack",
    effects: &[],
    title: "Create stack from selection",
    description: "Joins microvias that are already on the board into one microvia stack. They must have one net and one size \
                  and lead from layer to layer without a gap. Of the given tracks the stack takes those that join \
                  two of its vias. Only a KiCad 11 board can hold it.",
    args: &[ArgDef::new("ids", ArgKind::Ids, "Two or more microvias, and the tracks between them.").required()],
    kicad_actions: &["pcbnew.Generator.makeViaStack"],
    run: make,
};

pub(super) const PRESETS: CommandDef = CommandDef {
    name: "via_stack_presets.set",
    effects: &[],
    title: "Set microvia stack presets",
    description: "Replaces the list of microvia stack presets of the project, as the Microvia Stacks page of KiCad 11's Board \
                  Setup does. Only the project of a KiCad 11 board can hold them.",
    args: &[ArgDef::new("presets", ArgKind::Json, "A list of objects with a name of their own and any of start_layer, end_layer (layer names), staggered, use_netclass, filled, capped (true or false), pitch, diameter, drill (integer nm). Example: [{\"name\":\"Fanout\",\"start_layer\":\"F.Cu\",\"end_layer\":\"In2.Cu\",\"diameter\":300000,\"drill\":100000}].").required()],
    kicad_actions: &[],
    run: set_presets,
};

const PRESETS_KEY: &str = "board.design_settings.via_stack_presets";

fn set_presets(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    refuse_old_board(commit)?;
    let refuse = |reason: String| CommandError::argument("presets", reason);
    let given = args.json("presets").as_array().ok_or_else(|| refuse("it must be a list".to_string()))?;
    let copper = commit.design().pcb().copper_layer_count;
    let mut written: Vec<Json> = Vec::new();
    for preset in given {
        let name = preset["name"].as_str().map(str::trim).filter(|name| !name.is_empty()).ok_or_else(|| refuse("each preset needs a name".to_string()))?;
        if written.iter().any(|other| other["name"] == name) {
            return Err(refuse(format!("two presets have the name {name}")));
        }
        let mut entry = json!({ "name": name, "start_layer": "F.Cu", "end_layer": "In1.Cu", "staggered": false, "use_netclass": false, "filled": true, "capped": false, "pitch": 0.0, "via_size": 0.0, "via_drill": 0.0 });
        for (key, value) in preset.as_object().into_iter().flatten().filter(|(key, _)| *key != "name") {
            let slot = match key.as_str() { "diameter" => "via_size", "drill" => "via_drill", key => key };
            let limit = if slot == "pitch" { MAX_PITCH } else { i32::MAX };
            entry[slot] = match slot {
                "start_layer" | "end_layer" if value.is_string() => value.clone(),
                "staggered" | "use_netclass" | "filled" | "capped" if value.is_boolean() => value.clone(),
                "pitch" | "via_size" | "via_drill" => match value.as_i64().filter(|nm| (0..=i64::from(limit)).contains(nm)) {
                    Some(nm) => json!(nm as f64 / 1e6),
                    None => return Err(refuse(format!("{name}: {key} must be a whole number of nanometres from 0 to {limit}"))),
                },
                _ => return Err(refuse(format!("{name}: {key} is not a setting of a preset, or its value has the wrong type"))),
            };
        }
        let layer = |key: &str| entry[key].as_str().and_then(PcbLayerId::name_to_layer);
        if layer("start_layer").zip(layer("end_layer")).and_then(|(start, end)| span(copper, start, end)).is_none() {
            return Err(refuse(format!("{name}: {LOOSE_SPAN}")));
        }
        written.push(entry);
    }
    commit.edit_project(|file| {
        file.set(PRESETS_KEY, Json::Array(written));
        Ok(())
    })
}

pub struct ViaStackPreset {
    pub name: String,
    pub start: PcbLayerId,
    pub stack: ViaStack,
}

pub fn via_stack_presets(file: &ProjectFile) -> Vec<ViaStackPreset> {
    let mut presets: Vec<ViaStackPreset> = Vec::new();
    for entry in file.get(PRESETS_KEY).and_then(Json::as_array).into_iter().flatten() {
        let layer = |key: &str, usual| entry[key].as_str().and_then(PcbLayerId::name_to_layer).filter(|layer: &PcbLayerId| layer.is_copper()).unwrap_or(usual);
        let flag = |key: &str, usual| entry[key].as_bool().unwrap_or(usual);
        let mm = |key: &str| entry[key].as_f64().filter(|mm| (0.0..=f64::from(i32::MAX) / 1e6).contains(mm)).map_or(0, mm_to_iu);
        let name = entry["name"].as_str().unwrap_or_default().to_owned();
        let usual = ViaStack::default();
        if presets.iter().any(|preset| preset.name == name) {
            continue;
        }
        presets.push(ViaStackPreset {
            start: layer("start_layer", F_CU),
            stack: ViaStack {
                end: layer("end_layer", usual.end),
                staggered: flag("staggered", false),
                pitch: if mm("pitch") > MAX_PITCH { 0 } else { mm("pitch") },
                filled: flag("filled", true),
                capped: flag("capped", false),
                size: mm("via_size"),
                drill: mm("via_drill"),
                use_netclass: flag("use_netclass", false),
                preset: name.clone(),
                hops: None,
            },
            name,
        });
    }
    presets
}

fn stack_of(board: &Board, id: Kiid) -> Option<(&Generator, &ViaStack)> {
    board.generators.iter().find(|generator| generator.uuid == id).and_then(|generator| Some((generator, generator.stack.as_deref()?)))
}

pub(super) fn is_stack(commit: &Commit, id: Kiid) -> bool {
    stack_of(commit.design().pcb(), id).is_some()
}

fn net_at(board: &Board, at: V2, layers: &[PcbLayerId]) -> i32 {
    let max_error = board.design.max_error;
    layers.iter().map(|&layer| {
        let pads = board.footprints.iter().flat_map(|footprint| &footprint.pads);
        let pad = pads.filter(|pad| pad.attribute != PadAttrib::Npth && pad.padstack.layer_set.contains(layer)).find(|pad| pad.hit_test(at, 0, max_error)).map(|pad| pad.net);
        let track = || board.tracks.iter().find(|track| track.layer_set(board.copper_layer_count, true, true).contains(layer) && track_hit_point(track, at, 0)).map(BoardTrack::net);
        let zone = || board.zones.iter().find(|zone| !zone.is_rule_area && zone.layers.contains(layer) && zone.hit_test_filled_area(layer, at, 0)).map(|zone| zone.net);
        pad.or_else(track).or_else(zone).unwrap_or(0)
    }).find(|net| *net != 0).unwrap_or(0)
}

fn apply(start: &mut PcbLayerId, stack: &mut ViaStack, commit: &Commit, args: &Args) -> Result<(), CommandError> {
    let board = commit.design().pcb();
    let length = |name: &str| -> Result<Option<i32>, CommandError> {
        let refuse = || CommandError::bad_argument(name, "the length must be more than zero");
        args.opt_int(name).map(|value| i32::try_from(value).ok().filter(|value| *value > 0).ok_or_else(refuse)).transpose()
    };
    for (name, slot) in [("start_layer", &mut *start), ("end_layer", &mut stack.end)] {
        if let Some(layer) = args.opt_text(name) {
            *slot = copper_layer(board, layer)?;
        }
    }
    for (name, slot) in [("staggered", &mut stack.staggered), ("use_netclass", &mut stack.use_netclass), ("filled", &mut stack.filled), ("capped", &mut stack.capped)] {
        *slot = args.opt_bool(name).unwrap_or(*slot);
    }
    if stack.use_netclass {
        (stack.size, stack.drill) = (0, 0);
    }
    let (size, drill) = (length("diameter")?, length("drill")?);
    if size.is_some() || drill.is_some() {
        let usual = current_via_size(commit.project());
        stack.use_netclass = false;
        stack.size = size.unwrap_or(if stack.size > 0 { stack.size } else { usual.0 });
        stack.drill = drill.unwrap_or(if stack.drill > 0 { stack.drill } else { usual.1 });
        if stack.drill >= stack.size {
            return Err(CommandError::bad_argument("drill", "the drill must be smaller than the via"));
        }
    }
    stack.filled |= !stack.staggered;
    if span(board.copper_layer_count, *start, stack.end).is_none() {
        return Err(CommandError::Refused(LOOSE_SPAN.to_string()));
    }
    let pitch = length("pitch")?;
    if stack.staggered {
        let size = if stack.size > 0 { stack.size } else { current_via_size(commit.project()).0 };
        stack.pitch = pitch.unwrap_or(if stack.pitch > 0 { stack.pitch } else { 2 * size });
        if stack.pitch > MAX_PITCH {
            return Err(CommandError::bad_argument("pitch", "the pitch must be 25 mm or less"));
        }
    }
    Ok(())
}

fn build(commit: &Commit, start: PcbLayerId, stack: &ViaStack, origin: V2, net: i32) -> Result<Vec<BoardTrack>, CommandError> {
    let board = commit.design().pcb();
    let layers = span(board.copper_layer_count, start, stack.end).ok_or_else(|| CommandError::Refused(LOOSE_SPAN.to_string()))?;
    let project = commit.project();
    let file = project.map(|project| &project.file);
    let class = NetSettings::load(file, &board.legacy).effective_net_class(board.net_name(net));
    let usual = current_via_size(project);
    let size = if stack.use_netclass {
        (class.uvia_diameter.value.unwrap_or(usual.0), class.uvia_drill.value.unwrap_or(usual.1))
    } else {
        (if stack.size > 0 { stack.size } else { usual.0 }, if stack.drill > 0 { stack.drill } else { usual.1 })
    };
    let rules = commit.design().rules_source();
    let ruled = |item: BoardTrack, kind: DrcConstraintType, layers: &[PcbLayerId], strict: bool| {
        let mut board = board.clone();
        board.tracks.push(item);
        let item = ItemId::Track(board.tracks.len() as u32 - 1);
        with_drc_engine(board, project, &rules, |expr, engine| {
            let mut value = MinOptMax::<i32>::default();
            for layer in layers {
                let found = engine.eval_rules(expr, kind, Some(item), None, *layer);
                if strict && found.severity(engine) == Severity::Ignore {
                    continue;
                }
                let found = found.value;
                if found.has_min() && found.min() > value.min() {
                    value.set_min(found.min());
                }
                if found.has_max() && found.max() < value.max() {
                    value.set_max(found.max());
                }
                if found.has_opt() && !value.has_opt() {
                    value.set_opt(found.opt());
                }
            }
            value
        })
    };
    let pinned = |value: MinOptMax<i32>, usual: i32| if value.has_opt() { value.opt() } else { usual }.min(value.max()).max(value.min());
    let set = |via: &mut Via, (size, drill): (i32, i32)| {
        via.padstack.copper_layer_mut(F_CU).shape.size = V2::new(size, size);
        via.padstack.drill.size = V2::new(drill, drill);
    };
    let size_via = |via: &mut Via| {
        set(via, size);
        if stack.use_netclass {
            let probe = BoardTrack::Via(via.clone());
            let (top, bottom) = via.layer_pair();
            let diameter = ruled(probe.clone(), DrcConstraintType::ViaDiameter, &[top, bottom], false);
            let hole = ruled(probe, DrcConstraintType::HoleSize, &[UNDEFINED_LAYER], false);
            set(via, (pinned(diameter, size.0), pinned(hole, size.1)));
        }
    };
    let least = BoardDesignSettings::load(file, board).track_min_width;
    let width = |track: &Track| {
        let value = ruled(BoardTrack::Track(track.clone()), DrcConstraintType::TrackWidth, &[track.layer], true);
        pinned(value, if value.is_null() { class.track_width.get() } else { value.min() }).max(least)
    };
    Ok(stack.build(&layers, origin, net, size_via, width))
}

fn refuse_old_board(commit: &Commit) -> Result<(), CommandError> {
    match commit.design().loaded_board()?.kicad11 {
        Some(_) => Ok(()),
        None => Err(CommandError::Refused("a KiCad 10 board cannot hold a microvia stack".to_string())),
    }
}

fn generator(start: PcbLayerId, stack: ViaStack, origin: V2, members: Vec<Kiid>) -> Generator {
    Generator {
        uuid: Kiid::random(),
        locked: false,
        layer: start,
        name: NAME.to_string(),
        members,
        update_order: 0,
        pattern: TuningPattern { origin, ..TuningPattern::default() },
        stitch: None,
        stack: Some(Box::new(stack)),
    }
}

fn place(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    refuse_old_board(commit)?;
    let origin = args.v2("at");
    let mut points = vec![origin];
    if args.gives("hops") {
        points.extend(args.points_v2("hops"));
    }
    let (mut start, mut stack) = (F_CU, ViaStack::default());
    if let Some(name) = args.opt_text("preset") {
        let presets = via_stack_presets(commit.project_file()?);
        let preset = presets.into_iter().find(|preset| preset.name == name);
        let preset = preset.ok_or_else(|| CommandError::bad_argument("preset", "the project has no microvia stack preset of this name"))?;
        (start, stack) = (preset.start, preset.stack);
    }
    stack.staggered |= points.len() > 1;
    apply(&mut start, &mut stack, commit, args)?;
    let board = commit.design().pcb();
    let layers = span(board.copper_layer_count, start, stack.end).ok_or_else(|| CommandError::Refused(LOOSE_SPAN.to_string()))?;
    if points.len() >= layers.len() || (points.len() > 1 && !stack.staggered) {
        return Err(CommandError::bad_argument("hops", "the stack has fewer vias than places"));
    }
    if stack.staggered && points.len() == 1 && layers.len() > 2 {
        points.push(rotate_point_about(origin + V2::new(stack.pitch, 0), origin, EdaAngle(args.number("angle"))));
    }
    stack.hops = stack.staggered.then(|| hop_chain(points));
    let mut net = net_at(board, origin, &layers);
    if let Some(name) = args.opt_text("net").filter(|_| net == 0) {
        net = super::pcb_net_query::named_net(board, name).ok_or_else(|| super::pcb_net_query::missing_net(board, "net", name))?;
    }
    let members = build(commit, start, &stack, origin, net)?;
    if !args.bool("allow_drc_violations") {
        let rules = commit.design().rules_source();
        let vias = members.iter().filter_map(|member| if let BoardTrack::Via(via) = member { Some(via.clone()) } else { None });
        if let Some(cause) = vias.into_iter().find_map(|via| violates_drc(commit.design().pcb(), commit.project(), &rules, via)) {
            return Err(CommandError::Refused(format!("Microvia stack location violates DRC: {cause}; next: move the stack, or pass allow_drc_violations:true")));
        }
    }
    let generator = generator(start, stack, origin, Vec::new());
    let id = generator.uuid;
    commit.add(DocId::Board, Item::Board(BoardItem::Generator(generator)))?;
    let entry = put(commit, id, members)?;
    commit.output(entry);
    Ok(())
}

fn modify(commit: &mut Commit, id: Kiid, change: impl FnOnce(&mut Generator)) -> Result<(), CommandError> {
    modify_board(commit, id, |item| {
        if let BoardItem::Generator(generator) = item {
            change(generator);
        }
    })
}

fn edit(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let id = args.id("id");
    refuse_locked(commit, &[id])?;
    let Some((generator, stack)) = stack_of(commit.design().loaded_board()?, id) else {
        return Err(CommandError::argument("id", format!("{id} is not a microvia stack")));
    };
    let (mut start, mut stack) = (generator.layer, stack.clone());
    apply(&mut start, &mut stack, commit, args)?;
    stack.respace();
    modify(commit, id, |generator| {
        generator.layer = start;
        generator.stack = Some(Box::new(stack));
    })?;
    let entry = rebuild(commit, id)?;
    commit.output(entry);
    Ok(())
}

fn make(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    refuse_old_board(commit)?;
    let ids = args.ids("ids");
    refuse_locked(commit, ids)?;
    let board = commit.design().pcb();
    let picked: Vec<&BoardTrack> = board.tracks.iter().filter(|track| ids.contains(&track.uuid())).collect();
    if picked.len() != ids.len() {
        return Err(CommandError::bad_argument("ids", "a stack takes only vias and tracks"));
    }
    if board.generators.iter().any(|generator| generator.members.iter().any(|member| ids.contains(member))) {
        return Err(CommandError::bad_argument("ids", "one of them already belongs to a stack, a stitching area or a tuning pattern"));
    }
    let vias: Vec<&Via> = picked.iter().filter_map(|track| if let BoardTrack::Via(via) = track { Some(via) } else { None }).collect();
    let fills = board.design.fill_vias;
    let (start, stack) = ViaStack::from_vias(&vias, board.copper_layer_count, fills).map_err(|reason| CommandError::bad_argument("ids", reason))?;
    let layers = span(board.copper_layer_count, start, stack.end).ok_or_else(|| CommandError::Refused(LOOSE_SPAN.to_string()))?;
    let landing = &layers[1..layers.len() - 1];
    let on_via = |at: V2| vias.iter().any(|via| via.pos == at);
    let joins = |track: &&&BoardTrack| match track {
        BoardTrack::Via(_) => true,
        BoardTrack::Track(track) => landing.contains(&track.layer) && track.start != track.end && track.net == vias[0].net && on_via(track.start) && on_via(track.end),
    };
    let members: Vec<Kiid> = picked.iter().filter(joins).map(|track| track.uuid()).collect();
    let origin = vias.iter().find(|via| via.layer_pair().0 == start).map_or(vias[0].pos, |via| via.pos);
    let groups: Vec<Kiid> = board.groups.iter().filter(|group| group.members.iter().any(|member| members.contains(member))).map(|group| group.uuid).collect();
    let generator = generator(start, stack, origin, members.clone());
    let entry = json!({ "id": generator.uuid, "vias": vias.len() });
    for group in groups {
        modify_board(commit, group, |item| {
            if let BoardItem::Group(group) = item {
                group.members.retain(|member| !members.contains(member));
            }
        })?;
    }
    commit.add(DocId::Board, Item::Board(BoardItem::Generator(generator)))?;
    commit.output(entry);
    Ok(())
}

pub(super) fn run_edit(commit: &mut Commit, id: Kiid, edit: PatternEdit) -> Result<Json, CommandError> {
    match edit {
        PatternEdit::Rebuild => {}
        PatternEdit::Move(delta) => modify(commit, id, |generator| {
            generator.pattern.origin += delta;
            generator.chains().for_each(|chain| chain.translate(delta));
        })?,
        PatternEdit::MovePoint { .. } => return Err(CommandError::Refused("a microvia stack has no corners".to_string())),
    }
    rebuild(commit, id)
}

fn rebuild(commit: &mut Commit, id: Kiid) -> Result<Json, CommandError> {
    let board = commit.design().pcb();
    let (generator, stack) = stack_of(board, id).expect("the stack is on the board");
    let origin = generator.pattern.origin;
    let own = board.tracks.iter().find(|track| generator.members.contains(&track.uuid())).map_or(0, BoardTrack::net);
    let layers = span(board.copper_layer_count, generator.layer, stack.end).ok_or_else(|| CommandError::Refused(LOOSE_SPAN.to_string()))?;
    let net = if own != 0 { own } else { net_at(board, origin, &layers) };
    let members = build(commit, generator.layer, stack, origin, net)?;
    put(commit, id, members)
}

fn slot(track: &BoardTrack) -> (bool, PcbLayerId, PcbLayerId) {
    match track {
        BoardTrack::Via(via) => (true, via.layer_pair().0, via.layer_pair().1),
        BoardTrack::Track(track) => (false, track.layer, track.layer),
    }
}

fn put(commit: &mut Commit, id: Kiid, built: Vec<BoardTrack>) -> Result<Json, CommandError> {
    let board = commit.design().pcb();
    let (generator, _) = stack_of(board, id).expect("the stack is on the board");
    let mut old: Vec<BoardTrack> = board.tracks.iter().filter(|track| generator.members.contains(&track.uuid())).cloned().collect();
    let vias = built.iter().filter(|track| matches!(track, BoardTrack::Via(_))).count();
    let mut members = Vec::new();
    for track in built {
        if let Some(at) = old.iter().position(|kept| slot(kept) == slot(&track)) {
            let kept = old.swap_remove(at).uuid();
            members.push(kept);
            modify_board(commit, kept, |item| match (item, track) {
                (BoardItem::Track(BoardTrack::Via(via)), BoardTrack::Via(new)) => {
                    (via.pos, via.net) = (new.pos, new.net);
                    via.padstack.copper_layer_mut(F_CU).shape.size = new.padstack.copper_layer(F_CU).shape.size;
                    via.padstack.drill = new.padstack.drill;
                }
                (BoardItem::Track(BoardTrack::Track(track)), BoardTrack::Track(new)) => {
                    (track.start, track.end, track.width, track.net) = (new.start, new.end, new.width, new.net);
                }
                _ => {}
            })?;
        } else {
            members.push(track.uuid());
            commit.add(DocId::Board, Item::Board(BoardItem::Track(track)))?;
        }
    }
    for track in old {
        commit.remove(DocId::Board, track.uuid())?;
    }
    modify(commit, id, |generator| generator.members = members)?;
    Ok(json!({ "id": id, "vias": vias }))
}

pub(super) fn remove(commit: &mut Commit, id: Kiid) -> Result<(), CommandError> {
    let (generator, _) = stack_of(commit.design().pcb(), id).expect("the stack is on the board");
    for member in generator.members.clone() {
        commit.remove(DocId::Board, member)?;
    }
    commit.remove(DocId::Board, id)
}
