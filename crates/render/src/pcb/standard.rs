use std::collections::HashMap;

use kelvin_engine::settings::builtin_color_themes::default_theme;
use kelvin_engine::settings::color4d::Color4d;
use kelvin_engine::settings::layer_ids::*;

use super::layers::is_copper_layer;

const MID_LAYERS: [u32; 30] = [
    0xBC8E00, 0x70DBFA, 0x00CC66, 0x9966FF, 0x00FFFF, 0x800080, 0xFF00FF, 0x808000, 0xFFFF00, 0x808080, 0xFFFFFF, 0x800080, 0x008080, 0xC0C0C0, 0x800000, 0x008000, 0x00FF00, 0x000080,
    0x00FFFF, 0x800080, 0xFF00FF, 0x808000, 0xFFFF00, 0x808080, 0xFFFFFF, 0x800080, 0x008080, 0xC0C0C0, 0x800000, 0x008000,
];
const MECHANICAL: [u32; 4] = [0xFF00FF, 0x800080, 0x008000, 0x808000];
const MULTI_LAYER: u32 = 0xC0C0C0;
const PAD_HOLE: u32 = 0x009190;
const VIA_HOLE: u32 = 0x816200;

fn code(code: u32) -> Color4d {
    let part = |shift: u32| f64::from((code >> shift) & 0xff) / 255.0;
    Color4d::new(part(16), part(8), part(0), 1.0)
}

pub fn multi_layer() -> Color4d {
    code(MULTI_LAYER)
}

pub fn ground() -> Color4d {
    Color4d::BLACK
}

fn board_layer(layer: i32) -> Color4d {
    match layer {
        F_CU => code(0xFF0000),
        B_CU => code(0x0000FF),
        l if is_copper_layer(l) => code(MID_LAYERS[((l - IN1_CU) / 2) as usize % MID_LAYERS.len()]),
        F_SILKS => code(0xFFFF00),
        B_SILKS => code(0x808000),
        F_PASTE => code(0x808080),
        B_PASTE => code(0x800000),
        F_MASK => code(0x800080).with_alpha(0.35),
        B_MASK => code(0xFF00FF).with_alpha(0.35),
        EDGE_CUTS | MARGIN => code(0xFF00FF),
        F_ADHES | F_CRTYD => code(MECHANICAL[2]),
        B_ADHES | B_CRTYD => code(MECHANICAL[3]),
        F_FAB => code(MULTI_LAYER).with_alpha(0.5),
        B_FAB => code(0x808080).with_alpha(0.5),
        l => code(MECHANICAL[(l / 2) as usize % MECHANICAL.len()]),
    }
}

pub fn theme() -> HashMap<i32, Color4d> {
    let mut theme: HashMap<i32, Color4d> = default_theme().into_iter().collect();
    for l in 0..PCB_LAYER_ID_COUNT {
        theme.insert(l, board_layer(l));
    }
    theme.insert(LAYER_PCB_BACKGROUND, ground());
    theme.insert(LAYER_BOARD_OUTLINE_AREA, ground());
    theme.insert(LAYER_PAD_PLATEDHOLES, code(PAD_HOLE));
    theme.insert(LAYER_VIA_HOLES, code(VIA_HOLE));
    theme.insert(LAYER_NON_PLATEDHOLES, code(PAD_HOLE));
    theme.insert(LAYER_VIA_HOLEWALLS, multi_layer());
    theme.insert(LAYER_DRAWINGSHEET, code(0x808080));
    theme.insert(LAYER_PAGE_LIMITS, code(0x606060));
    theme.insert(LAYER_RATSNEST, multi_layer().with_alpha(0.6));
    theme.insert(NETNAMES_LAYER_ID_START, Color4d::WHITE);
    theme.insert(LAYER_VIA_NETNAMES, Color4d::BLACK);
    theme
}
