use std::path::PathBuf;

use serde_json::{Value, json};

use crate::core::checks::DrcInput;
use crate::core::{Call, Engine};
use crate::geom::V2;
use crate::pcb::drc::provider::RunOptions;
use crate::pcb::layer::F_CU;
use crate::pcb::track::{BoardTrack, Via};

use super::chain_tests::blocks;

const STACKED: &str = "06e04b75-4d2b-42d9-b957-17eeb4bbba74";
const STAGGERED: &str = "6b256304-2daa-4e85-a4e2-1c3184456dfa";

fn open(name: &str) -> Engine {
    Engine::open(&PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/data/kicad11/microvia_stacks").join(name)).expect("the board opens")
}

fn run(engine: &mut Engine, command: &str, args: Value) -> Result<(), crate::core::BatchError> {
    engine.apply_batch(&[Call { command: command.to_owned(), args }]).map(|_| ())
}

fn vias(engine: &Engine, id: &str) -> Vec<Via> {
    let board = engine.design().pcb();
    let generator = board.generators.iter().find(|generator| generator.uuid.to_string() == id).expect("the stack");
    let via = |track: &BoardTrack| match track {
        BoardTrack::Via(via) if generator.members.contains(&via.uuid) => Some(via.clone()),
        _ => None,
    };
    let mut vias: Vec<Via> = board.tracks.iter().filter_map(via).collect();
    vias.sort_by_key(|via| via.layer_pair());
    vias
}

fn newest(engine: &Engine) -> String {
    engine.design().pcb().generators.last().expect("a stack").uuid.to_string()
}

#[test]
fn microvia_stacks_are_kept_and_built_as_kicad_11_builds_them() {
    let mut engine = open("via_stacks.kicad_pcb");
    let file = std::fs::read_to_string(engine.design().board.as_ref().expect("a board").0.clone()).expect("the board").replace('\r', "");
    let written = crate::pcb::write_board(engine.design().pcb());
    assert_eq!(written, file);
    run(&mut engine, "board.regenerate_generators", json!({})).expect("the stacks are built");
    assert_eq!(crate::pcb::write_board(engine.design().pcb()), file);

    let engine = open("gap.kicad_pcb");
    let options = RunOptions { units: crate::libeval::units::EdaUnits::Mm, report_all_track_errors: false, test_footprints: false };
    let report = DrcInput::new(&engine).expect("a board").report(options, crate::jobs::RPT_SEVERITY_ERROR, false, None).expect("a report").replace('\r', "");
    assert_eq!(blocks(&report, &["malformed_microvia_stack_span"]), include_str!("../../tests/data/kicad11/microvia_stacks/gap-rc1.txt"));
}

#[test]
fn a_microvia_stack_is_placed_edited_moved_joined_from_vias_and_deleted_as_one_object() {
    let dir = super::rc1_tests::folder("microvia_presets");
    let data = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/data/kicad11/microvia_stacks/via_stacks.kicad_pcb");
    std::fs::copy(data, dir.join("b.kicad_pcb")).expect("the board is copied");
    std::fs::write(dir.join("b.kicad_pro"), "{}").expect("the project is written");
    let mut engine = Engine::open(&dir.join("b.kicad_pro")).expect("the project opens");
    run(&mut engine, "board.edit_via_stack", json!({ "id": STAGGERED, "pitch": 600_000, "diameter": 300_000 })).expect("the stack changes");
    let hops = vias(&engine, STAGGERED);
    assert_eq!(hops.iter().map(|via| (via.pos.x, via.width(F_CU))).collect::<Vec<_>>(), [(40_000_000, 300_000), (40_600_000, 300_000)]);
    run(&mut engine, "item.move", json!({ "ids": [STAGGERED], "dx": 1_000_000 })).expect("the stack moves");
    run(&mut engine, "board.regenerate_generators", json!({ "ids": [STAGGERED] })).expect("the stack is built");
    assert_eq!(vias(&engine, STAGGERED).iter().map(|via| via.pos.x).collect::<Vec<_>>(), [41_000_000, 41_600_000]);
    run(&mut engine, "board.edit_via_stack", json!({ "id": STACKED, "end_layer": "In3.Cu" })).expect("the stack grows");
    assert_eq!(vias(&engine, STACKED).len(), 3);
    assert!(run(&mut engine, "board.edit_via_stack", json!({ "id": STACKED, "end_layer": "F.Cu" })).is_err());

    let preset = json!([{ "name": "Fan", "start_layer": "F.Cu", "end_layer": "In3.Cu", "staggered": true, "pitch": 500_000, "diameter": 300_000, "drill": 100_000 }]);
    run(&mut engine, "via_stack_presets.set", json!({ "presets": preset })).expect("the preset is kept");
    run(&mut engine, "board.place_via_stack", json!({ "preset": "Fan", "at": [60_000_000, 20_000_000], "angle": -90 })).expect("a stack is placed");
    let id = newest(&engine);
    let hops = vias(&engine, &id);
    assert_eq!(hops.iter().map(|via| via.pos).collect::<Vec<_>>(), [20_000_000, 20_500_000, 21_000_000].map(|y| V2::new(60_000_000, y)));
    assert_eq!(engine.design().pcb().generators.last().map(|stack| stack.members.len()), Some(5));
    let on_top = |allow: bool| json!({ "start_layer": "F.Cu", "end_layer": "In2.Cu", "at": [60_100_000, 20_000_000], "allow_drc_violations": allow });
    assert!(run(&mut engine, "board.place_via_stack", on_top(false)).is_err());
    run(&mut engine, "board.place_via_stack", on_top(true)).expect("the check can be passed over");
    let count = engine.design().pcb().tracks.len();
    run(&mut engine, "board_item.delete", json!({ "ids": [id] })).expect("the stack is deleted");
    assert_eq!(engine.design().pcb().tracks.len(), count - 5);
}

#[test]
fn loose_microvias_become_the_stack_they_were_and_a_gap_is_refused() {
    let source = open("via_stacks.kicad_pcb");
    let stacks = source.design().pcb().generators.clone();
    let mut bare = source.design().pcb().clone();
    bare.generators.clear();
    let path = super::rc1_tests::folder("microvias").join("loose.kicad_pcb");
    std::fs::write(&path, crate::pcb::write_board(&bare)).expect("the board is written");
    let mut engine = Engine::open(&path).expect("the board opens");
    for known in &stacks {
        let ids: Vec<String> = known.members.iter().map(|member| member.to_string()).collect();
        assert!(run(&mut engine, "board.make_via_stack", json!({ "ids": ids[..1] })).is_err());
        run(&mut engine, "board.make_via_stack", json!({ "ids": ids })).expect("the vias become a stack");
        let made = engine.design().pcb().generators.last().expect("a stack");
        let settings = |generator: &crate::pcb::generator::Generator| {
            let stack = generator.stack.as_deref().expect("a stack");
            (generator.layer, generator.pattern.origin, stack.end, stack.staggered, stack.pitch, stack.filled, stack.size, stack.drill, stack.hops.clone())
        };
        assert_eq!(settings(made), settings(known));
        assert_eq!(made.members.len(), known.members.len());
    }
    let mixed: Vec<String> = stacks.iter().map(|stack| stack.members[0].to_string()).collect();
    assert!(run(&mut engine, "board.make_via_stack", json!({ "ids": mixed })).is_err());
}
