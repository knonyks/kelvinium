use std::path::PathBuf;

use serde_json::json;

use crate::core::{Call, Engine};
use crate::jobs::{ExportPcbGerbers, Job};
use crate::pcb::board::Board;
use crate::pcb::drill_map::DrillMap;
use crate::pcb::generated_table::refresh_board;
use crate::pcb::item::Drawing;
use crate::pcb::table::Table;

fn data(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/data/kicad11").join(name)
}

fn board(name: &str) -> Board {
    let text = std::fs::read_to_string(data(name)).expect("the board");
    crate::pcb::parse_board(&text).expect("the board parses")
}

fn tables(board: &Board) -> Vec<&Table> {
    let table = |item| match item {
        &Drawing::Table(ref table) => Some(&**table),
        _ => None,
    };
    board.drawings.iter().filter_map(table).collect()
}

fn maps(board: &Board) -> Vec<&DrillMap> {
    let map = |item| match item {
        &Drawing::DrillMap(ref map) => Some(&**map),
        _ => None,
    };
    let mut maps: Vec<_> = board.drawings.iter().filter_map(map).collect();
    maps.sort_by_key(|map| map.uuid);
    maps
}

#[test]
fn drill_charts_and_stackup_tables_fill_themselves_as_in_kicad_11() {
    let expected = board("drill-rc1.kicad_pcb");
    let mut filled = board("drill.kicad_pcb");
    assert!(filled.unread().is_empty());
    refresh_board(&mut filled);
    assert_eq!(filled.design.drill_symbols, expected.design.drill_symbols);
    assert_eq!(tables(&filled).len(), 3);
    for (ours, theirs) in tables(&filled).into_iter().zip(tables(&expected)) {
        let texts = |table: &Table| table.cells.iter().map(|cell| (cell.textbox.text.text.clone(), cell.textbox.text.h_align)).collect::<Vec<_>>();
        assert_eq!(texts(ours), texts(theirs));
        assert_eq!(ours.col_widths, theirs.col_widths);
        assert_eq!(ours.row_heights, theirs.row_heights);
        assert_eq!(ours.generated, theirs.generated);
        let corners = |table: &Table| table.cells.iter().map(|cell| (cell.textbox.shape.start, cell.textbox.shape.end)).collect::<Vec<_>>();
        assert_eq!(corners(ours), corners(theirs));
    }
    assert_eq!(maps(&filled).len(), 2);
    assert_eq!(maps(&filled), maps(&expected));
    let mut again = expected.clone();
    refresh_board(&mut again);
    let written = crate::pcb::write_board(&again);
    assert_eq!(written, crate::pcb::write_board(&expected));
    let words = |text: &str| text.split_whitespace().map(str::to_owned).collect::<Vec<_>>();
    assert_eq!(words(&written), words(&std::fs::read_to_string(data("drill-rc1.kicad_pcb")).expect("the RC1 board")));
}

#[test]
fn a_drill_map_plots_as_kicad_11_draws_it() {
    let dir = std::env::temp_dir().join(format!("kelvin-drill-map-{}", std::process::id()));
    let mut job = ExportPcbGerbers::default();
    job.plot.filename = data("drill.kicad_pcb").to_string_lossy().into_owned();
    job.plot.arg_layers = Some("Eco1.User".to_owned());
    job.gerber.use_x2_format = false;
    job.gerber.precision = 6;
    job.create_jobs_file = false;
    job.base.output_path = format!("{}/", dir.display());
    let outcome = crate::pcb::plot::jobs::run(&Job::ExportPcbGerbers(job)).expect("a plot job");
    assert_eq!(outcome.code, 0, "{:?}", outcome.reporter.messages);
    let file = std::fs::read_dir(&dir).expect("the folder").next().expect("one plot").expect("a file").path();
    let plotted = std::fs::read_to_string(file).expect("the plot");
    std::fs::remove_dir_all(&dir).ok();
    let plotted: String = plotted.lines().filter(|line| !line.starts_with("G04") && !line.starts_with("%TF.")).map(|line| format!("{line}\n")).collect();
    assert_eq!(plotted, std::fs::read_to_string(data("drill-Eco1.gbr")).expect("the KiCad 11 plot"));
}

fn text_of(engine: &Engine, column: &str) -> Vec<String> {
    let board = engine.design().pcb();
    let table = tables(board)[0];
    let columns = table.col_count as usize;
    let heading = table.cells[..columns].iter().position(|cell| cell.textbox.text.text == column).expect("the column");
    table.cells.chunks(columns).map(|row| row[heading].textbox.text.text.clone()).collect()
}

fn run(engine: &mut Engine, command: &str, args: serde_json::Value) -> Result<(), String> {
    engine.apply_batch(&[Call { command: command.into(), args }]).map(|_| ()).map_err(|error| error.to_string())
}

#[test]
fn a_drill_chart_follows_the_holes_and_a_kicad_10_board_takes_no_chart_or_map() {
    let dir = std::env::temp_dir().join(format!("kelvin-drill-chart-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("a folder");
    let source = std::fs::read_to_string(data("drill.kicad_pcb")).expect("the board");
    let kept: Vec<&str> = source.lines().filter(|line| !["(drill_chart", "(drill_map", "(stackup_table"].iter().any(|item| line.starts_with(item))).collect();
    let file = dir.join("live.kicad_pcb");
    std::fs::write(&file, kept.join("\n")).expect("the board is written");
    let mut engine = Engine::open(&file).expect("the board opens");

    run(&mut engine, "board.add_drill_chart", json!({ "layer": "Dwgs.User", "at": [50_000_000, 0] })).expect("the chart");
    run(&mut engine, "board.add_drill_map", json!({ "layer": "Dwgs.User" })).expect("the map");
    assert!(run(&mut engine, "board.add_drill_map", json!({ "layer": "Dwgs.User" })).unwrap_err().contains("already has a drill map"));
    assert!(run(&mut engine, "board.add_drill_map", json!({ "layer": "F.Cu" })).unwrap_err().contains("not a documentation layer"));
    let before = text_of(&engine, "OPS");
    let marks = maps(engine.design().pcb())[0].artwork(engine.design().pcb()).len();
    run(&mut engine, "board.add_via", json!({ "at": [30_000_000, 5_000_000], "diameter": 900_000, "drill": 550_000 })).expect("a via");
    assert_eq!(text_of(&engine, "OPS").len(), before.len() + 1);
    assert!(text_of(&engine, "DRILL DIA").contains(&"0.550 mm".to_owned()));
    assert!(maps(engine.design().pcb())[0].artwork(engine.design().pcb()).len() > marks);
    let picked = |layer: &str| {
        let found = engine.query("board.select_point", &json!({ "point": [30_000_000, 5_000_000], "pixel": 10_000, "layer": layer })).expect("a click");
        let id = found["ids"][0].as_str().expect("one item").to_owned();
        (found["ids"].as_array().map(Vec::len), engine.design().pcb().tracks.iter().any(|track| track.uuid().to_string() == id))
    };
    assert_eq!(picked("F.Cu"), (Some(1), true));
    assert_eq!(picked("Dwgs.User"), (Some(1), false));
    engine.undo();
    assert_eq!(text_of(&engine, "OPS"), before);

    std::fs::write(&file, "(kicad_pcb (version 20241229) (generator \"pcbnew\") (general (thickness 1.6)) (paper \"A4\") (layers (0 \"F.Cu\" signal) (2 \"B.Cu\" signal) (17 \"Dwgs.User\" user)) (net 0 \"\"))").expect("the board is written");
    let mut engine = Engine::open(&file).expect("the board opens");
    for command in ["board.add_drill_chart", "board.add_drill_map"] {
        let args = if command.ends_with("map") { json!({ "layer": "Dwgs.User" }) } else { json!({ "layer": "Dwgs.User", "at": [0, 0] }) };
        assert!(run(&mut engine, command, args).unwrap_err().contains("KiCad 10"));
    }
    std::fs::remove_dir_all(&dir).ok();
}
