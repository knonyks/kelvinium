use kelvin_engine::pcb::item::Drawing;
use kelvin_engine::pcb::layer::{F_CU, F_FAB, F_SILKS};

use super::keymap::Action;
use super::model::LayerId;
use super::{State, View, tools};

fn opened() -> State {
    let mut s = crate::shell::test_support::opened(crate::test_ref::demo("pic_programmer/pic_programmer.kicad_pro"));
    s.set_view(crate::shell::View::Board);
    s
}

#[test]
fn the_footprint_editor_keeps_its_layers_apart_from_the_board_and_draws_on_its_own_active_layer() {
    let mut s = opened();
    let board = (s.doc.layers.clone(), s.doc.active_layer);
    s.show_footprint_editor();
    s.open_library_footprint("Package_SO:SOIC-8_3.9x4.9mm_P1.27mm".into(), true);
    assert_eq!(s.ui.view, View::Footprint);
    assert_eq!(s.active_layer(), LayerId(F_CU.0 as u8));

    let fab = LayerId(F_FAB.0 as u8);
    let silk = LayerId(F_SILKS.0 as u8);
    s.set_active_layer(fab);
    s.shown_layers_mut().iter_mut().find(|row| row.id == silk).expect("a silkscreen row").visible = false;
    s.redraw_layers();
    let shapes = |s: &State, layer| s.footprint_editor.board.as_ref().unwrap().footprints[0].drawings.iter().filter(|drawing| matches!(drawing, Drawing::Shape(shape) if shape.layer == layer)).count();
    let before = shapes(&s, F_FAB);
    tools::draw_scene(&mut s, "rectangle", "started");
    s.set_active_layer(fab);
    s.ui.pointer = Some([640.0, 360.0]);
    s.run(Action::CursorClick);
    assert_eq!(shapes(&s, F_FAB), before + 1, "the rectangle goes on the layer chosen in the footprint editor");
    assert!(!s.shown_layer(silk).unwrap().visible, "a hidden layer stays hidden after the edit rebuilds the canvas");

    s.run(Action::LayerBottom);
    assert_eq!(s.active_layer(), LayerId::B_CU);
    s.show_footprint_editor();
    assert_eq!((s.doc.layers.clone(), s.doc.active_layer), board, "the board keeps its visibility and active layer");
}
