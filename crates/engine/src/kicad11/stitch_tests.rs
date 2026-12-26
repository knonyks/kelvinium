use std::collections::BTreeSet;
use std::path::PathBuf;

use serde_json::{Value, json};

use crate::core::checks::DrcInput;
use crate::core::{Call, Engine};
use crate::geom::V2;
use crate::kiid::Kiid;
use crate::pcb::drc::provider::RunOptions;
use crate::pcb::track::{BoardTrack, Via};

use super::chain_tests::blocks;

const AREA: &str = "130c265f-9b69-4b91-90aa-258955818fd2";
const OTHER: &str = "00000000-0000-4000-8000-000000000001";

fn file() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/data/kicad11/via_stitch/via_stitch.kicad_pcb")
}

fn vias(engine: &Engine, id: &str) -> Vec<Via> {
    let board = engine.design().pcb();
    let generator = board.generators.iter().find(|generator| generator.uuid.to_string() == id).expect("the area");
    let via = |track: &BoardTrack| match track {
        BoardTrack::Via(via) if generator.members.contains(&via.uuid) => Some(via.clone()),
        _ => None,
    };
    board.tracks.iter().filter_map(via).collect()
}

fn places(engine: &Engine, id: &str) -> BTreeSet<V2> {
    vias(engine, id).iter().map(|via| via.pos).collect()
}

fn run(engine: &mut Engine, command: &str, args: Value) -> Result<(), crate::core::BatchError> {
    engine.apply_batch(&[Call { command: command.to_owned(), args }]).map(|_| ())
}

#[test]
fn a_stitched_area_is_kept_and_its_vias_are_put_where_kicad_11_puts_them() {
    let source = std::fs::read_to_string(file()).expect("the board").replace('\r', "");
    let areas = |text: &str| text[text.find("(generated").expect("an area")..].to_owned();
    let mut engine = Engine::open(&file()).expect("the board opens");
    assert_eq!(areas(&crate::pcb::write_board(engine.design().pcb())), areas(&source));

    let options = RunOptions { units: crate::libeval::units::EdaUnits::Mm, report_all_track_errors: false, test_footprints: false };
    let report = DrcInput::new(&engine).expect("a board").report(options, crate::jobs::RPT_SEVERITY_ERROR, false, None).expect("a report").replace('\r', "");
    assert_eq!(blocks(&report, &["via_stitch_overlap"]), include_str!("../../tests/data/kicad11/via_stitch-rc1.txt"));

    let before = vias(&engine, AREA);
    let expected = places(&engine, AREA);
    assert_eq!(expected.len(), 73);
    run(&mut engine, "board.regenerate_generators", json!({ "ids": [AREA] })).expect("the vias are put");
    assert_eq!(places(&engine, AREA), expected);
    assert!(vias(&engine, AREA).iter().all(|via| before.contains(via)));
}

#[test]
fn a_stitched_area_follows_its_settings_its_place_and_its_deleted_vias() {
    let mut engine = Engine::open(&file()).expect("the board opens");
    run(&mut engine, "board.regenerate_generators", json!({ "ids": [AREA] })).expect("the vias are put");
    let all = places(&engine, AREA);
    let gone = vias(&engine, AREA)[5].clone();
    run(&mut engine, "board_item.delete", json!({ "ids": [gone.uuid.to_string()] })).expect("a via is deleted");
    run(&mut engine, "zone.fill", json!({})).expect("the zones are filled");
    let without: BTreeSet<V2> = all.iter().copied().filter(|at| *at != gone.pos).collect();
    assert_eq!(places(&engine, AREA), without);

    run(&mut engine, "board.edit_via_stitching", json!({ "id": AREA, "clear_exclusions": true })).expect("the place is free again");
    assert_eq!(places(&engine, AREA), all);

    let pulled = vias(&engine, AREA)[0].uuid.to_string();
    run(&mut engine, "item.move", json!({ "ids": [pulled], "dx": 200_000 })).expect("a via is moved");
    let moved = places(&engine, AREA);
    assert!(moved.len() > 20 && moved.iter().all(|at| at.x % 1_000_000 == 200_000 && at.y % 1_000_000 == 0), "{moved:?}");
    let pulled = vias(&engine, AREA)[0].uuid.to_string();
    run(&mut engine, "item.move", json!({ "ids": [pulled], "dx": -200_000 })).expect("a via is moved back");
    assert_eq!(places(&engine, AREA), all);

    run(&mut engine, "item.set", json!({ "id": AREA, "property": "Size", "value": 500_000 })).expect("the size changes");
    run(&mut engine, "item.set", json!({ "id": AREA, "property": "Layout", "value": "Staggered grid" })).expect("the layout changes");
    assert!(vias(&engine, AREA).iter().all(|via| via.width(crate::pcb::layer::F_CU) == 500_000));
    let staggered = places(&engine, AREA);
    let shifted = |at: &V2| (at.y / 1_000_000 % 2 == 1) == (at.x % 1_000_000 == 500_000);
    assert!(staggered.len() > 20 && staggered.iter().all(shifted), "{staggered:?}");

    run(&mut engine, "board.edit_via_stitching", json!({ "id": AREA, "layout": "poisson" })).expect("the layout changes");
    let scattered: Vec<V2> = places(&engine, AREA).into_iter().collect();
    let far = |a: V2, b: V2| f64::from(a.x - b.x).hypot(f64::from(a.y - b.y)) > 999_000.0;
    assert!(scattered.len() > 20 && scattered.iter().enumerate().all(|(at, a)| scattered[at + 1..].iter().all(|b| far(*a, *b))));

    run(&mut engine, "board.move_tuning_pattern", json!({ "id": AREA, "dx": 200_000_000 })).expect("the area moves off the copper");
    assert!(places(&engine, AREA).is_empty());
    assert!(run(&mut engine, "board.edit_via_stitching", json!({ "id": AREA, "pitch": 100_000 })).is_err());
    run(&mut engine, "board_item.delete", json!({ "ids": [AREA, OTHER] })).expect("the areas are deleted");
    assert!(engine.design().pcb().generators.is_empty());
}

#[test]
fn guard_vias_stand_on_both_sides_of_the_guarded_track_and_clear_of_it() {
    let text = std::fs::read_to_string(file()).expect("the board");
    let track = "(segment (start 101 105) (end 109 105) (width 0.3) (layer \"F.Cu\") (net \"SIG\") (uuid \"00000000-0000-4000-8000-000000000003\"))\n";
    let pour = |layer: &str, id: u8| {
        let corners = "(xy 100 100) (xy 110 100) (xy 110 110) (xy 100 110)";
        format!("(zone (net \"GND\") (layer \"{layer}\") (uuid \"00000000-0000-4000-8000-00000000001{id}\") (hatch edge 0.5) (connect_pads (clearance 0.2)) (min_thickness 0.25) (fill yes) (polygon (pts {corners})))\n")
    };
    let dir = super::rc1_tests::folder("stitch");
    let path = dir.join("guard.kicad_pcb");
    let bare = crate::pcb::write_board(&crate::pcb::parse_board(&text).map(|mut board| {
        board.footprints.clear();
        board.zones.clear();
        board.tracks.clear();
        board.generators.clear();
        board
    }).expect("the board parses"));
    let end = bare.rfind(')').expect("the end");
    std::fs::write(&path, format!("{}{track}{}{})", &bare[..end], pour("F.Cu", 1), pour("B.Cu", 2))).expect("the board is written");
    let mut engine = Engine::open(&path).expect("the board opens");
    let outline = json!([[100_000_000, 100_000_000], [110_000_000, 100_000_000], [110_000_000, 110_000_000], [100_000_000, 110_000_000]]);
    run(&mut engine, "board.place_via_stitching", json!({ "points": outline, "net": "GND", "guarded_net": "SIG", "pitch": 1_500_000 })).expect("the track is guarded");
    let id: Kiid = engine.design().pcb().generators[0].uuid;
    let at = places(&engine, &id.to_string());
    let above = at.iter().filter(|at| at.y < 105_000_000).count();
    assert!(above >= 5 && at.len() - above >= 5, "{at:?}");
    let off = |at: &V2| f64::from((at.x - at.x.clamp(101_000_000, 109_000_000)).abs()).hypot(f64::from((at.y - 105_000_000).abs()));
    assert!(at.iter().all(|at| (650_000.0..=665_000.0).contains(&off(at))), "{at:?}");
    assert!(engine.undo().is_some() && engine.design().pcb().generators.is_empty() && engine.design().pcb().tracks.len() == 1);
}
