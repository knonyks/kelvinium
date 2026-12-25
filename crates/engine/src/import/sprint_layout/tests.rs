use crate::import::common::pcbnew_jobs_handler::saved_footprint;
use crate::import::common::rc1_test_reference::{assert_same_board, assert_same_footprint, data};

#[test]
fn sprint_layout_boards_of_every_version_and_a_macro_get_the_items_of_kicad_11() {
    let data = data("sprint_layout");
    let read = |name: &str| std::fs::read_to_string(data.join(name)).expect("a KiCad 11 reference");
    for sample in ["v1", "v2", "v3", "v4", "v5", "v6", "turned"] {
        let source = data.join(format!("{sample}.lay6"));
        assert!(super::can_read_board(&source));
        let board = super::load_board_file(&source).expect("the sample loads");
        assert_same_board(&board, &read(&format!("{sample}-rc1.kicad_pcb")));
    }
    let library = data.join("lib");
    assert!(super::can_read_library(&library));
    assert_eq!(super::footprint_enumerate(&library), ["macro"]);
    let footprint = super::footprint_load(&library, "macro").expect("the macro loads").expect("the macro exists");
    assert_same_footprint(&saved_footprint(footprint), &read("macro-rc1.kicad_mod"));
}
