// Port of KiCad 11.0.0-rc1 pcbnew/drc/drc_test_provider_via_stitch.cpp.

use super::super::expr::item::ItemId;
use super::code::DrcCode;
use super::provider::DrcRun;

pub fn run(run: &mut DrcRun) -> bool {
    let board = run.board.board;
    let areas: Vec<_> = (0..).zip(&board.generators).filter_map(|(index, generator)| Some((ItemId::Generator(index), generator.layer, generator.stitch.as_deref()?))).collect();
    for (at, (item, layer, stitch)) in areas.iter().enumerate().filter(|(_, (_, _, stitch))| !stitch.net_name.is_empty()) {
        for (other, _, crossed) in areas[at + 1..].iter().filter(|(_, _, other)| other.net_name == stitch.net_name) {
            let mut shared = stitch.poly_set();
            shared.boolean_intersection(&crossed.poly_set());
            if shared.outline_count() > 0 {
                run.report_violation(run.item(DrcCode::ViaStitchOverlap, &[*item, *other], shared.bbox(0).centre(), *layer));
            }
        }
    }
    true
}
