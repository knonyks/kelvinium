use crate::import::common::rc1_reference::{assert_same_board, data};
use crate::import::common::wx_log::WxLog;

#[test]
fn an_autotrax_board_gets_the_items_nets_and_warnings_of_kicad_11() {
    let data = data("autotrax");
    let read = |name: &str| std::fs::read_to_string(data.join(name)).expect("a KiCad 11 reference");
    let source = data.join("branches.PCB");
    assert!(super::can_read_board(&source));
    let mut log = WxLog::untimed();
    let board = super::load_board_file(&source, &mut log).expect("the sample loads");
    assert_same_board(&board, &read("branches-rc1.kicad_pcb"));
    let warnings: String = log.lines.iter().filter_map(|line| line.strip_prefix("Warning: ")).collect();
    assert_eq!(warnings, read("branches-rc1.txt"));
}
