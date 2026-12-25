use crate::import::common::pcbnew_jobs_handler::run;
use crate::import::common::rc1_test_reference::{assert_same_board, data};
use crate::import::common::wx_log::WxLog;
use crate::jobs::{Job, PcbImport};
use crate::pcb::export::jobs::OK;
use crate::test_ref::scratch;

#[test]
fn an_autotrax_board_gets_the_items_nets_and_warnings_of_kicad_11_and_opens_with_an_odd_layer_count() {
    let data = data("autotrax");
    let read = |name: &str| std::fs::read_to_string(data.join(name)).expect("a KiCad 11 reference");
    let source = data.join("branches.PCB");
    assert!(super::can_read_board(&source));
    let mut log = WxLog::untimed();
    let board = super::load_board_file(&source, &mut log).expect("the sample loads");
    assert_same_board(&board, &read("branches-rc1.kicad_pcb"));
    let warnings: String = log.lines.iter().filter_map(|line| line.strip_prefix("Warning: ")).collect();
    assert_eq!(warnings, read("branches-rc1.txt"));
    let dir = scratch("autotrax-odd-layer-count");
    let odd = dir.join("odd.pcb");
    std::fs::write(&odd, "PCB FILE 4\nFT\n100 100 900 100 10 2\nENDPCB\n").expect("a scratch file");
    let job = PcbImport { input_file: odd.display().to_string(), ..PcbImport::default() };
    assert_eq!(run(&Job::PcbImport(job)).map(|outcome| outcome.code), Some(OK));
    let written = std::fs::read_to_string(odd.with_extension("kicad_pcb")).expect("the imported board");
    assert_eq!(crate::pcb::parse_board(&written).expect("the imported board opens").copper_layer_count, 4);
}
