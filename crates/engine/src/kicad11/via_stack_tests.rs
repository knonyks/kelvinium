use std::path::PathBuf;

use crate::core::Engine;
use crate::core::checks::DrcInput;
use crate::pcb::drc::code::DrcCode;
use crate::pcb::drc::provider::RunOptions;

use super::chain_tests::blocks;

#[test]
fn stacked_microvias_and_deep_holes_are_reported_as_in_kicad_11() {
    let file = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/data/kicad11/via_stacks/via_stacks.kicad_pcb");
    let engine = Engine::open(&file).expect("the board opens");
    let options = RunOptions { units: crate::libeval::units::EdaUnits::Mm, report_all_track_errors: false, test_footprints: false };
    let severities = crate::jobs::RPT_SEVERITY_ERROR | crate::jobs::RPT_SEVERITY_WARNING;
    let report = DrcInput::new(&engine).expect("a board").report(options, severities, false, None).expect("a report").replace('\r', "");
    assert_eq!(blocks(&report, &DrcCode::VIA_STACKS.map(DrcCode::settings_key)), include_str!("../../tests/data/kicad11/via_stacks-rc1.txt"));
}
