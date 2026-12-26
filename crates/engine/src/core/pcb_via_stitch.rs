// Port of KiCad 11.0.0-rc1 pcbnew/generators/via_stitch_tool.cpp, of ZONE_MODE::STITCH in
// pcbnew/tools/zone_create_helper.cpp, of pcbnew/dialogs/dialog_via_stitch_properties.cpp and of
// ZONE_FILLER_TOOL::RegenerateDirtyGenerators in pcbnew/tools/zone_filler_tool.cpp.

use serde_json::{Value as Json, json};

use crate::geom::V2;
use crate::geom::point_shapes::PointShapes;
use crate::kiid::Kiid;
use crate::pcb::board::{Board, indices};
use crate::pcb::drc::geometry::zone_outline_poly_set;
use crate::pcb::generator::{Generator, TuningPattern};
use crate::pcb::layer::F_CU;
use crate::pcb::polyline::LineChain;
use crate::pcb::track::{BoardTrack, Via};
use crate::pcb::via_stitch::{StitchLayout, ViaStitch};
use crate::pcb::zone_fill::stitching::cells_on_board;
use crate::router::pcb_tuning_pattern::PatternEdit;

use super::CommandError;
use super::args::{ArgDef, ArgKind, Args};
use super::commands::CommandDef;
use super::commit::Commit;
use super::design::{DocId, Item};
use super::pcb_align::refuse_locked;
use super::pcb_edit::modify_board;
use super::pcb_item::BoardItem;

const LAYOUTS: [&str; 3] = ["plain", "staggered", "poisson"];

const PITCH: ArgDef = ArgDef::new("pitch", ArgKind::Integer, "Distance between the vias in nanometres.");
const LAYOUT: ArgDef = ArgDef::new("layout", ArgKind::Text, "How the vias are laid out: on a grid, on a grid with every second row shifted by half a pitch, or scattered.").values(&LAYOUTS);
const GUARDED: ArgDef = ArgDef::new("guarded_net", ArgKind::Text, "Put the vias along the tracks of this net, instead of all over the area. Empty text goes back to the whole area.");
const SEED: ArgDef = ArgDef::new("seed", ArgKind::Integer, "Another number gives another scatter of the poisson layout.");
const DIAMETER: ArgDef = ArgDef::new("diameter", ArgKind::Integer, "Via diameter in nanometres.");
const DRILL: ArgDef = ArgDef::new("drill", ArgKind::Integer, "Via drill in nanometres.");

pub(super) const PLACE: CommandDef = CommandDef {
    name: "board.place_via_stitching",
    effects: &[],
    title: "Stitch an area with vias",
    description: "Fills an area with vias of one net, as KiCad 11's Draw Via Stitching Areas tool does. A via goes only where \
                  zones of the net are filled on two copper layers or more, and where it keeps the clearances to \
                  everything else, so fill the zones first. The area remembers its settings: filling the zones again, moving \
                  the area or board.edit_via_stitching puts the vias anew. Only a KiCad 11 board can hold it. The output \
                  gives the id of the area and the number of vias. \
                  Example: {\"net\":\"GND\",\"points\":[[100000000,80000000],[120000000,80000000],[120000000,95000000]]}.",
    args: &[
        ArgDef::new("points", ArgKind::Points, "The corners of the area [x, y] in nanometres, three or more.").required(),
        ArgDef::new("net", ArgKind::Text, "The net of the vias.").required(),
        PITCH, LAYOUT, GUARDED, SEED, DIAMETER, DRILL,
    ],
    kicad_actions: &["pcbnew.InteractiveDrawing.drawViaStitchArea"],
    run: place,
};

pub(super) const EDIT: CommandDef = CommandDef {
    name: "board.edit_via_stitching",
    effects: &[],
    title: "Edit via stitching",
    description: "Changes the settings of a via stitching area and puts its vias anew, as KiCad 11's Via Stitching Properties \
                  dialog does. exclude leaves the places of the given vias empty from now on, and \
                  clear_exclusions fills such places again. Another layout, or switching guarded_net on or off, forgets \
                  the empty places. Settings that are not given stay. The output gives the number of vias.",
    args: &[
        ArgDef::new("id", ArgKind::Id, "The via stitching area.").required(),
        ArgDef::new("net", ArgKind::Text, "The net of the vias."),
        PITCH, LAYOUT, GUARDED, SEED, DIAMETER, DRILL,
        ArgDef::new("exclude", ArgKind::Ids, "Vias of the area whose places stay empty."),
        ArgDef::new("clear_exclusions", ArgKind::Bool, "Fill the places that were left empty.").default("false"),
    ],
    kicad_actions: &["pcbnew.InteractiveEdit.properties", "pcbnew.Generator.excludeStitchVia", "pcbnew.Generator.clearStitchViaExclusions"],
    run: edit,
};

fn net_named(board: &Board, name: &str) -> Option<i32> {
    board.nets.iter().position(|net| net == name).filter(|net| *net != 0).map(|net| net as i32)
}

fn apply(stitch: &mut ViaStitch, board: &Board, args: &Args) -> Result<(), CommandError> {
    let length = |name: &str| -> Result<Option<i32>, CommandError> {
        let refuse = || CommandError::bad_argument(name, "the length must be more than zero");
        args.opt_int(name).map(|value| i32::try_from(value).ok().filter(|value| *value > 0).ok_or_else(refuse)).transpose()
    };
    let net = |name: &str| net_named(board, name).map(|_| name.to_owned()).ok_or_else(|| CommandError::Refused(format!("the board has no net {name}")));
    if let Some(name) = args.opt_text("net") {
        stitch.net_name = net(name)?;
    }
    if let Some(name) = args.opt_text("guarded_net") {
        stitch.set_guards(!name.is_empty());
        if stitch.guards {
            stitch.guarded_net_name = net(name)?;
        }
    }
    if let Some(layout) = args.opt_text("layout").and_then(|name| LAYOUTS.iter().position(|layout| *layout == name)).map(|at| StitchLayout::ALL[at]) {
        stitch.set_layout(layout);
    }
    if let Some(seed) = args.opt_int("seed") {
        stitch.seed = u32::try_from(seed).map_err(|_| CommandError::bad_argument("seed", "the seed must be from 0 to 4294967295"))?;
    }
    if let Some(diameter) = length("diameter")? {
        stitch.via.padstack.copper_layer_mut(F_CU).shape.size = V2::new(diameter, diameter);
    }
    if let Some(drill) = length("drill")? {
        stitch.via.padstack.drill.size = V2::new(drill, drill);
    }
    let usual = if stitch.pitch > 0 { stitch.pitch } else { (2 * stitch.via.width(F_CU)).max(2_000_000) };
    stitch.pitch = length("pitch")?.unwrap_or(usual);
    check(stitch)
}

fn check(stitch: &ViaStitch) -> Result<(), CommandError> {
    let diameter = stitch.via.width(F_CU);
    let drill = stitch.via.padstack.drill.size.x;
    if drill <= 0 || drill >= diameter {
        return Err(CommandError::bad_argument("drill", "the drill must be more than zero and smaller than the via"));
    }
    if stitch.pitch < diameter {
        return Err(CommandError::bad_argument("pitch", "the vias would overlap: the pitch must not be less than their diameter"));
    }
    Ok(())
}

fn place(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let board = commit.design().loaded_board()?;
    if board.kicad11.is_none() {
        return Err(CommandError::Refused("a KiCad 10 board cannot hold via stitching".to_string()));
    }
    let points = args.points_v2("points");
    if points.len() < 3 {
        return Err(CommandError::bad_argument("points", "an area needs three corners or more"));
    }
    let (diameter, drill) = super::pcb_via::current_via_size(commit.project());
    let mut via = Via::new();
    via.net = 0;
    via.is_free = true;
    via.padstack.copper_layer_mut(F_CU).shape.size = V2::new(1, 1) * if diameter > 0 { diameter } else { 600_000 };
    via.padstack.drill.size = V2::new(1, 1) * if drill > 0 { drill } else { 300_000 };
    let outline = LineChain { shapes: PointShapes::plain(points.len()), points, closed: true, ..LineChain::default() };
    let mut stitch = ViaStitch {
        outline,
        pitch: 0,
        layout: StitchLayout::Plain,
        guards: false,
        seed: 0,
        origin_offset: V2::ZERO,
        net_name: String::new(),
        guarded_net_name: String::new(),
        excluded_cells: Default::default(),
        excluded_positions: Default::default(),
        via,
    };
    apply(&mut stitch, board, args)?;
    let uuid = Kiid::random();
    let generator = Generator {
        uuid,
        locked: false,
        layer: F_CU,
        name: "Via Stitching".to_string(),
        members: Vec::new(),
        update_order: 0,
        pattern: TuningPattern::default(),
        stitch: Some(Box::new(stitch)),
        stack: None,
    };
    commit.add(DocId::Board, Item::Board(BoardItem::Generator(generator)))?;
    let entry = regenerate(commit, uuid)?;
    commit.output(entry);
    Ok(())
}

fn stitch_of(board: &Board, id: Kiid) -> Option<(&Generator, &ViaStitch)> {
    board.generators.iter().find(|generator| generator.uuid == id).and_then(|generator| Some((generator, generator.stitch.as_deref()?)))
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
    let board = commit.design().loaded_board()?;
    let Some((generator, stitch)) = stitch_of(board, id) else {
        return Err(CommandError::argument("id", format!("{id} is not a via stitching area")));
    };
    let mut changed = stitch.clone();
    let vias = members(board, generator);
    changed.follow_moved_via(&vias);
    for via in args.opt_ids("exclude").unwrap_or_default() {
        let Some((_, via)) = vias.iter().find(|(member, _)| member == via) else {
            return Err(CommandError::argument("exclude", format!("{via} is not a via of the area")));
        };
        changed.exclude(via.pos);
    }
    if args.bool("clear_exclusions") {
        changed.clear_exclusions();
    }
    apply(&mut changed, board, args)?;
    modify(commit, id, |generator| generator.stitch = Some(Box::new(changed)))?;
    let entry = put_vias(commit, id)?;
    commit.output(entry);
    Ok(())
}

fn members(board: &Board, generator: &Generator) -> Vec<(Kiid, Via)> {
    let mut vias: Vec<(Kiid, Via)> = board
        .tracks
        .iter()
        .filter_map(|track| match track {
            BoardTrack::Via(via) if generator.members.contains(&via.uuid) => Some((via.uuid, via.clone())),
            _ => None,
        })
        .collect();
    vias.sort_by_key(|(id, _)| *id);
    vias
}

pub(super) fn is_stitching(commit: &Commit, id: Kiid) -> bool {
    stitch_of(commit.design().pcb(), id).is_some()
}

pub(super) fn run_edit(commit: &mut Commit, id: Kiid, edit: PatternEdit) -> Result<Json, CommandError> {
    match edit {
        PatternEdit::Rebuild => return regenerate(commit, id),
        PatternEdit::Move(delta) => modify(commit, id, |generator| {
            generator.pattern.origin += delta;
            generator.chains().for_each(|chain| chain.translate(delta));
        })?,
        PatternEdit::MovePoint { index, to } => modify(commit, id, |generator| {
            generator.stitch.iter_mut().for_each(|stitch| stitch.outline.set_point(index as i32, to));
        })?,
    }
    put_vias(commit, id)
}

pub(super) fn regenerate(commit: &mut Commit, id: Kiid) -> Result<Json, CommandError> {
    let board = commit.design().pcb();
    let (generator, stitch) = stitch_of(board, id).expect("the area is on the board");
    let mut followed = stitch.clone();
    followed.follow_moved_via(&members(board, generator));
    if followed != *stitch {
        modify(commit, id, |generator| generator.stitch = Some(Box::new(followed)))?;
    }
    put_vias(commit, id)
}

fn put_vias(commit: &mut Commit, id: Kiid) -> Result<Json, CommandError> {
    let (path, board) = commit.design().board.as_ref().expect("the area is on the board");
    let (generator, stitch) = stitch_of(board, id).expect("the area is on the board");
    let vias = members(board, generator);
    let known = net_named(board, &stitch.net_name);
    let net = known.or_else(|| vias.first().map(|(_, via)| via.net)).unwrap_or(0);
    let renamed = known.is_none() && net != 0;
    let net_name = board.nets.get(net as usize).cloned().unwrap_or_default();
    let rules = commit.design().rules_source();
    let own: Vec<Kiid> = vias.iter().map(|(member, _)| *member).collect();
    let cells = cells_on_board(board, path, commit.project_file().ok(), rules.text, &rules.name, stitch, net, &own);
    let change = stitch.update(&cells, net, &vias);
    let count = vias.len() - change.remove.len() + change.add.len();
    let changed = !(change.remove.is_empty() && change.shift.is_empty() && change.add.is_empty());
    let added: Vec<Kiid> = change.add.iter().map(|via| via.uuid).collect();
    for via in &change.remove {
        commit.remove(DocId::Board, *via)?;
    }
    for (via, delta) in change.shift {
        modify_board(commit, via, |item| super::pcb_item::move_item(item, delta))?;
    }
    for via in change.add {
        commit.add(DocId::Board, Item::Board(BoardItem::Track(BoardTrack::Via(via))))?;
    }
    if changed || renamed {
        modify(commit, id, |generator| {
            generator.members.retain(|member| !change.remove.contains(member));
            generator.members.extend(added);
            if let Some(stitch) = generator.stitch.as_mut().filter(|_| renamed) {
                stitch.net_name = net_name;
            }
        })?;
    }
    Ok(json!({ "id": id, "vias": count, "changed": changed }))
}

pub(super) fn settings_changed(commit: &mut Commit, id: Kiid) -> Result<(), CommandError> {
    let Some((_, stitch)) = commit.design().board.as_ref().and_then(|(_, board)| stitch_of(board, id)) else { return Ok(()) };
    check(stitch)?;
    put_vias(commit, id).map(|_| ())
}

pub(super) fn remove(commit: &mut Commit, id: Kiid) -> Result<(), CommandError> {
    let (generator, _) = stitch_of(commit.design().pcb(), id).expect("the area is on the board");
    for member in generator.members.clone() {
        commit.remove(DocId::Board, member)?;
    }
    commit.remove(DocId::Board, id)
}

pub(super) fn exclude_deleted(commit: &mut Commit, deleted: &[Kiid]) -> Result<(), CommandError> {
    let Some((_, board)) = &commit.design().board else { return Ok(()) };
    let holes: Vec<(Kiid, Vec<V2>)> = board
        .generators
        .iter()
        .filter(|generator| generator.stitch.is_some() && !deleted.contains(&generator.uuid))
        .map(|generator| (generator.uuid, members(board, generator).into_iter().filter(|(id, _)| deleted.contains(id)).map(|(_, via)| via.pos).collect()))
        .filter(|(_, places): &(_, Vec<V2>)| !places.is_empty())
        .collect();
    for (id, places) in holes {
        modify(commit, id, |generator| {
            for stitch in generator.stitch.iter_mut() {
                places.iter().for_each(|place| stitch.exclude(*place));
            }
        })?;
    }
    Ok(())
}

pub(super) fn follow_moved(commit: &mut Commit, moved: &[Kiid]) -> Result<(), CommandError> {
    let Some((_, board)) = &commit.design().board else { return Ok(()) };
    let pulled = |generator: &&Generator| generator.stitch.is_some() && !moved.contains(&generator.uuid) && generator.members.iter().any(|member| moved.contains(member));
    let areas: Vec<Kiid> = board.generators.iter().filter(pulled).map(|generator| generator.uuid).collect();
    areas.into_iter().try_for_each(|area| regenerate(commit, area).map(|_| ()))
}

pub(super) fn follow_fill(commit: &mut Commit) -> Result<(), CommandError> {
    let ids: Vec<Kiid> = commit.design().pcb().generators.iter().filter(|generator| generator.stitch.is_some()).map(|generator| generator.uuid).collect();
    let mut crossed = Vec::new();
    for id in ids {
        if regenerate(commit, id)?["changed"] == json!(true) {
            let board = commit.design().pcb();
            let (_, stitch) = stitch_of(board, id).expect("the area is on the board");
            let area = stitch.poly_set().bbox(0);
            let net = net_named(board, &stitch.net_name);
            crossed.extend(indices(&board.zones).filter(|&at| {
                let zone = board.zone(at);
                !zone.is_rule_area && Some(zone.net) != net && zone_outline_poly_set(zone).bbox(0).intersects(&area)
            }));
        }
    }
    crossed.sort_unstable();
    crossed.dedup();
    if crossed.is_empty() { Ok(()) } else { super::pcb_zone_tools::fill_indices(commit, &crossed) }
}
