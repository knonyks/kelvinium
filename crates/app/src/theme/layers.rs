use kelvin_engine::settings::layer_ids::{LAYER_3D_BOARD, LAYER_3D_COPPER_TOP, LAYER_3D_SILKSCREEN_BOTTOM, LAYER_3D_SILKSCREEN_TOP, LAYER_3D_SOLDERMASK_BOTTOM, LAYER_3D_SOLDERMASK_TOP, LAYER_3D_SOLDERPASTE};
use kelvin_engine::settings::color_settings::{ColorSettings, create_builtin_color_settings};
use kelvin_render::pcb::Palette;
use kelvin_render::pcb::kelvin::{oklch, oklcha};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum LayerPalette {
    Kelvin,
    KiCad,
    KiCadClassic,
    User,
}

impl LayerPalette {
    pub const ALL: [LayerPalette; 3] = [LayerPalette::Kelvin, LayerPalette::KiCad, LayerPalette::KiCadClassic];

    pub fn name(self) -> &'static str {
        match self {
            LayerPalette::Kelvin => "Kelvin",
            LayerPalette::KiCad => "KiCad",
            LayerPalette::KiCadClassic => "KiCad Classic",
            LayerPalette::User => "User",
        }
    }

    pub fn board(self) -> Palette {
        match self {
            LayerPalette::Kelvin => Palette::Standard,
            LayerPalette::KiCad | LayerPalette::User => Palette::KiCad,
            LayerPalette::KiCadClassic => Palette::KiCadClassic,
        }
    }

    pub fn solid(self, mut colors: ColorSettings) -> ColorSettings {
        let kicad = create_builtin_color_settings().remove(0).values;
        let mask = oklcha(0.3, 0.05, 162.0, 0.88);
        let silk = oklch(0.965, 0.004, 85.0);
        let own = [
            (LAYER_3D_BOARD, oklcha(0.46, 0.035, 98.0, 0.9)),
            (LAYER_3D_COPPER_TOP, oklch(0.67, 0.125, 74.0)),
            (LAYER_3D_SILKSCREEN_TOP, silk.clone()),
            (LAYER_3D_SILKSCREEN_BOTTOM, silk),
            (LAYER_3D_SOLDERMASK_TOP, mask.clone()),
            (LAYER_3D_SOLDERMASK_BOTTOM, mask),
            (LAYER_3D_SOLDERPASTE, oklch(0.74, 0.004, 85.0)),
        ];
        for (layer, own) in own {
            let (from, to) = if self == LayerPalette::Kelvin { (kicad.get_color(layer), own) } else { (own, kicad.get_color(layer)) };
            if colors.get_color(layer) == from {
                colors.set_color(layer, to);
            }
        }
        colors
    }
}
