use std::path::Path;

use crate::import::common::wx_log::WxLog;
use crate::pcb::board::Board;

fn items(mut board: Board) -> Vec<String> {
    board.kicad11 = None;
    for footprint in &mut board.footprints {
        footprint.kicad11 = None;
    }
    let text: String = crate::pcb::write_board(&board).lines().filter(|line| !line.trim_start().starts_with("(uuid ")).flat_map(|line| [line, "\n"]).collect();
    let mut blocks: Vec<String> = text
        .split("\n\t(")
        .filter(|block| !block.starts_with("setup"))
        .map(|block| {
            let mut parts: Vec<&str> = block.trim_end_matches(['\n', '\t', ')']).split("\n\t\t(").collect();
            parts[1..].sort_unstable();
            parts.join("\n\t\t(")
        })
        .collect();
    blocks.sort_unstable();
    blocks
}

#[test]
fn an_autotrax_board_gets_the_items_nets_and_warnings_of_kicad_11() {
    let data = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/kicad11/autotrax");
    let source = data.join("branches.PCB");
    assert!(super::can_read_board(&source));
    let mut log = WxLog::untimed();
    let board = super::load_board_file(&source, &mut log).expect("the sample loads");
    let reference = std::fs::read_to_string(data.join("branches-rc1.kicad_pcb")).expect("the KiCad 11 board");
    let expected = items(crate::pcb::parse_board(&reference).expect("the KiCad 11 board parses"));
    let imported = items(board);
    assert_eq!(imported.len(), expected.len());
    for (ours, theirs) in imported.iter().zip(&expected) {
        assert_eq!(ours, theirs);
    }
    let warnings: String = log.lines.iter().filter_map(|line| line.strip_prefix("Warning: ")).collect();
    assert_eq!(warnings, std::fs::read_to_string(data.join("branches-rc1.txt")).expect("the KiCad 11 warnings"));
}
