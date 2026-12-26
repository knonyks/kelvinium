use std::collections::HashSet;

use kelvin_engine::core::Call;
use kelvin_engine::geom::V2;
use kelvin_engine::kiid::Kiid;
use kelvin_engine::pcb::footprint::Footprint;
use rune::Mods;
use serde_json::json;

use super::super::keymap::Action;
use super::super::{State, View, select_footprints};
use super::{Active, edit};

fn project() -> State {
    let path = std::path::Path::new(crate::test_ref::demo("pic_programmer/pic_programmer.kicad_pro"));
    crate::shell::test_support::opened(path)
}

fn board() -> State {
    let mut s = project();
    s.ui.view = View::Board;
    s
}

fn footprints(s: &State) -> Vec<Footprint> {
    s.engine.as_ref().unwrap().design().pcb().footprints.iter().map(|footprint| Footprint::clone(footprint)).collect()
}

fn named(s: &State, reference: &str) -> Footprint {
    footprints(s).into_iter().find(|footprint| footprint.reference() == reference).unwrap()
}

fn depth(s: &State) -> usize {
    s.engine.as_ref().unwrap().undo_depth()
}

fn duplicate_u1(s: &mut State) {
    select_footprints(s, &["U1"]);
    s.ui.pointer = Some([700.0, 400.0]);
    s.run(Action::Command("common.Interactive.duplicate"));
    assert!(matches!(s.tools.active, Some(Active::Move(_))), "the copy follows the pointer");
}

fn click_at(s: &mut State, point: [f32; 2]) {
    edit::moved(s, point, Mods::default());
    edit::commit(s);
}

fn added(before: &[Footprint], s: &State) -> Vec<Footprint> {
    footprints(s).into_iter().filter(|footprint| !before.iter().any(|old| old.uuid == footprint.uuid)).collect()
}

#[test]
fn redo_and_a_history_scrub_do_nothing_while_items_follow_the_pointer() {
    let mut s = board();
    let before = footprints(&s);
    let start = depth(&s);
    duplicate_u1(&mut s);
    s.scrub_to(start);
    assert_eq!(footprints(&s).len(), before.len() + 1, "the copy still follows the pointer");
    s.run(Action::Redo);
    assert_eq!(footprints(&s).len(), before.len() + 1);
    click_at(&mut s, [820.0, 470.0]);
    assert_eq!(added(&before, &s).len(), 1);
    assert_eq!(depth(&s), start + 1);
}

fn nudge(s: &mut State, reference: &str) -> V2 {
    let footprint = named(s, reference);
    s.engine.as_mut().unwrap().apply_batch(&[Call { command: "item.move".into(), args: json!({ "ids": [footprint.uuid.to_string()], "dx": 1_000_000, "dy": 0 }) }]).unwrap();
    V2::new(footprint.pos.x + 1_000_000, footprint.pos.y)
}

#[test]
fn an_edit_from_elsewhere_during_a_carry_survives_the_click_and_escape() {
    let mut s = board();
    let before = footprints(&s);
    duplicate_u1(&mut s);
    let moved_to = nudge(&mut s, "P1");
    click_at(&mut s, [820.0, 470.0]);
    assert_eq!(added(&before, &s).len(), 1, "one copy");
    assert_eq!(named(&s, "P1").pos, moved_to, "the other edit stays");

    let before = footprints(&s);
    duplicate_u1(&mut s);
    let moved_to = nudge(&mut s, "P1");
    super::cancel(&mut s);
    assert_eq!(footprints(&s).len(), before.len(), "Esc removes the carried copy");
    assert_eq!(named(&s, "P1").pos, moved_to, "the other edit stays");
}

#[test]
fn a_point_drag_never_undoes_an_edit_that_it_did_not_make() {
    let mut s = board();
    s.canvases[super::super::BOARD].set_viewport([1200.0, 800.0]);
    s.engine_apply(Call { command: "board.add_line".into(), args: json!({ "layer": "F.SilkS", "start": [60_000_000, 60_000_000], "end": [80_000_000, 60_000_000] }) }).unwrap();
    let line: Kiid = s.last_added[0];
    s.set_selection(HashSet::from([line]));
    let zoom = s.canvases[super::super::BOARD].destination().1;
    s.canvases[super::super::BOARD].jump_to(([70_000_000.0, 60_000_000.0], zoom));
    let end = super::screen(&s, V2::new(80_000_000, 60_000_000));
    assert!(super::point_edit::begin(&mut s, end), "the end of the line is a handle");
    assert!(super::point_edit::moved(&mut s, [end[0] + 40.0, end[1] + 30.0], Mods::default()));
    let moved_to = nudge(&mut s, "P1");
    assert!(super::point_edit::moved(&mut s, [end[0] + 80.0, end[1] + 60.0], Mods::default()));
    super::point_edit::cancel(&mut s);
    assert_eq!(named(&s, "P1").pos, moved_to, "Esc takes back the drag and nothing else");
}

#[test]
fn escape_of_a_move_individually_never_undoes_an_edit_that_it_did_not_make() {
    let mut s = board();
    select_footprints(&mut s, &["U1", "U2"]);
    s.ui.pointer = Some(super::screen(&s, named(&s, "U1").pos));
    s.run(Action::MoveIndividually);
    let from = s.ui.pointer.unwrap();
    click_at(&mut s, [from[0] + 90.0, from[1]]);
    let moved_to = nudge(&mut s, "P1");
    super::cancel(&mut s);
    assert_eq!(named(&s, "P1").pos, moved_to, "the other edit stays");
}

#[test]
fn a_part_carried_onto_a_turned_local_grid_turns_with_it_and_lands_on_its_points() {
    let mut s = crate::shell::test_support::opened(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../engine/tests/data/kicad11/drill.kicad_pcb"));
    s.ui.view = View::Board;
    let part = footprints(&s).remove(0);
    let centre = part.pos + V2::new(60_000_000, 0);
    s.engine.as_mut().unwrap().apply_batch(&[Call { command: "board.add_grid".into(), args: json!({ "at": [centre.x, centre.y], "to": [centre.x + 8_660_254, centre.y - 5_000_000] }) }]).unwrap();
    s.finish_edit();
    let start = depth(&s);
    s.set_selection(HashSet::from([part.uuid]));
    let from = super::screen(&s, part.pos);
    edit::start_with_reference(&mut s, from, part.pos, false);
    let to = super::screen(&s, centre + V2::new(1_732_051, -1_000_000));
    edit::moved(&mut s, to, Mods { shift: true, ..Mods::default() });
    edit::commit(&mut s);
    let moved = footprints(&s).into_iter().find(|footprint| footprint.uuid == part.uuid).unwrap();
    assert_eq!((moved.orient.degrees() - part.orient.degrees()).round(), 30.0);
    assert_eq!(moved.pos, centre + V2::new(1_732_051, -1_000_000));
    assert_eq!(depth(&s), start + 1);
}

#[test]
fn a_net_chain_is_selected_and_highlighted_as_a_whole() {
    let mut s = crate::shell::test_support::opened(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../engine/tests/data/kicad11/net_chains/net_chains.kicad_pcb"));
    s.ui.view = View::Board;
    let board = s.board().unwrap();
    let chain = board.legacy.net_chains[0].clone();
    let nets = board.chain_nets(&chain.name);
    let on_chain: HashSet<Kiid> = board.tracks.iter().filter(|track| nets.contains(&track.net())).map(|track| track.uuid()).collect();
    assert!(nets.len() > 1 && on_chain.len() > 1);
    s.set_selection(on_chain.iter().take(1).copied().collect());
    s.run(Action::HighlightNetChain);
    assert_eq!(s.net.into_iter().chain(s.also_nets.iter().copied()).collect::<Vec<_>>(), nets);
    s.run(Action::SelectNetChain);
    assert!(on_chain.is_subset(&s.selected));
    s.run(Action::HighlightNetChain);
    assert_eq!(s.net, None);
}
