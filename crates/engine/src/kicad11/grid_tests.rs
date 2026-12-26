use std::path::PathBuf;

use serde_json::{Value, json};

use crate::core::{Call, Engine};
use crate::geom::V2;
use crate::pcb::grid_item::{GridItem, GridRole, active_grid_at, frame_angle_at, frame_turn, grids, snap_to_grids};

const SMALL: &str = "11111111-1111-4111-8111-111111111111";
const TURNED: &str = "22222222-2222-4222-8222-222222222222";
const POLAR: &str = "33333333-3333-4333-8333-333333333333";

fn grid<'a>(engine: &'a Engine, id: &str) -> &'a GridItem {
    grids(engine.design().pcb()).find(|grid| grid.uuid.to_string() == id).expect("the grid")
}

#[test]
fn local_grids_are_kept_snapped_to_turned_and_dragged_as_kicad_11_does() {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/data/kicad11/grids.kicad_pcb");
    let mut engine = Engine::open(&path).expect("the board opens");
    let file = std::fs::read_to_string(&path).expect("the board").replace('\r', "");
    assert!(engine.design().pcb().unread().is_empty());
    assert_eq!(crate::pcb::write_board(engine.design().pcb()), file);

    let mm = |x: f64, y: f64| V2::new((x * 1e6).round() as i32, (y * 1e6).round() as i32);
    let board = engine.design().pcb();
    let active = |at: V2, role: GridRole| active_grid_at(board, at, role, |_| false).map(|grid| grid.uuid.to_string());
    assert_eq!(active(mm(41.0, 40.0), GridRole::Placement).as_deref(), Some(SMALL));
    assert_eq!(active(mm(41.0, 40.0), GridRole::Cursor).as_deref(), Some(TURNED));
    assert_eq!(active(mm(64.0, 40.0), GridRole::Routing), None);
    assert_eq!(active(mm(60.0, 30.0), GridRole::Cursor), None);
    assert_eq!(grid(&engine, TURNED).snap(mm(41.2, 39.9)), V2::new(41_116_025, 39_933_013));
    assert_eq!(grid(&engine, POLAR).snap(mm(64.3, 40.1)), mm(64.0, 40.0));
    let snapped = |at: V2| snap_to_grids(board, at, V2::ZERO, 300_000, |_| false);
    assert_eq!([mm(41.2, 39.9), mm(72.1, 40.0), mm(5.0, 5.0)].map(snapped), [V2::new(41_116_025, 39_933_013), mm(72.0, 40.0), V2::ZERO]);
    assert_eq!([(35.0, 40.0), (41.0, 40.0), (64.0, 40.0), (10.0, 10.0)].map(|(x, y)| frame_angle_at(board, mm(x, y)) + 0.0), [30.0, 0.0, 0.0, 0.0]);
    assert_eq!([frame_turn(0.0, 30.0, 90.0), frame_turn(0.0, 80.0, 90.0), frame_turn(0.0, 100.0, 45.0)], [30.0, -10.0, 10.0]);

    let mut run = |command: &str, args: Value| engine.apply_batch(&[Call { command: command.to_owned(), args }]).map(|_| ()).expect("the command runs");
    run("board_item.rotate", json!({ "ids": [TURNED], "angle": 90.0 }));
    run("board_item.flip", json!({ "ids": [SMALL], "direction": "left_right" }));
    run("item.set", json!({ "id": SMALL, "property": "Grid Type", "value": "Polar" }));
    run("item.set", json!({ "id": SMALL, "property": "Priority", "value": 0 }));
    run("item.set", json!({ "id": POLAR, "property": "Locked", "value": false }));
    run("board_item.move_point", json!({ "id": POLAR, "point": 2, "to": [60_000_000, 45_000_000] }));
    run("board.add_grid", json!({ "at": [0, 0], "to": [0, 5_000_000] }));
    assert_eq!(grid(&engine, TURNED).orientation, 120.0);
    assert_eq!((grid(&engine, SMALL).orientation, grid(&engine, SMALL).polar, grid(&engine, SMALL).priority), (180.0, true, 1));
    let dragged = grid(&engine, POLAR);
    assert_eq!((dragged.extent.x, dragged.phi_extent.round(), dragged.orientation), (5_000_000, 120.0, 30.0));
    let added = grids(engine.design().pcb()).last().expect("a grid");
    assert_eq!((added.extent, added.orientation), (V2::new(5_000_000, 5_000_000), 270.0));
    let written = crate::pcb::write_board(engine.design().pcb());
    let again = crate::pcb::parse_board(&written).expect("the board is read again");
    assert_eq!(crate::pcb::write_board(&again), written);
    let item = crate::core::pcb_item::BoardItem::Drawing(again.drawings.last().expect("a grid").clone());
    assert!(super::refuse_in_kicad10(&item, || false).is_some_and(|why| why.contains("local grids")));
}
