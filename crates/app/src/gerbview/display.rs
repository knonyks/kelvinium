// Port of KiCad 10.0.8 gerbview/tools/gerbview_control.cpp (DisplayControl, ClearLayer, ClearAllLayers), gerbview/gerbview_frame.cpp (setupUIConditions, SetElementVisibility of LAYER_DCODES) and gerbview/tools/gerbview_inspection_tool.cpp (ShowSource).

use std::path::Path;
use std::process::Command;

use kelvin_engine::plot::fmt::fixed;
use kelvin_engine::drawing_sheet::{PageInfo, PageSizeType};
use kelvin_engine::geom::V2;
use kelvin_engine::gerber::IU_PER_MM;
use kelvin_engine::project::drawing_sheet::{CornerAnchor, DrawingSheet, DsItem, DsItemKind};
use kelvin_engine::settings::layer_ids::{LAYER_DCODES, LAYER_GERBVIEW_DRAWINGSHEET, LAYER_GERBVIEW_PAGE_LIMITS};
use kelvin_render::Rgb;
use kelvin_render::gerber::{PageLook, SheetVars, view_scale};

use super::super::keymap::Action;
use super::super::{GERBER, State, View};
use super::load::Loaded;
use super::{GERBER_DRAWLAYERS_COUNT, Gerbview, Highlight, rgba, to_rgb};
use crate::shell::{dock, feedback::Kind, status_flash};
use crate::theme::{LayerPalette, schematic::to_color4d};
use rune::{LiveRegion, Tx};

const MILS_TO_MM: f64 = 0.0254;

pub enum Cleared {
    Layer { slot: usize, file: Loaded },
    All { files: Vec<Loaded>, slots: Vec<Option<usize>>, active: usize },
}

pub(super) struct Restored {
    pub slot: Option<usize>,
    words: String,
    until: Option<f64>,
}

impl State {
    pub(super) fn poll_gerber_restore(&mut self, tx: &mut Tx) -> bool {
        let Some(restored) = &mut self.gerbview.restored else { return false };
        let until = *restored.until.get_or_insert_with(|| {
            tx.announce(restored.words.clone(), LiveRegion::Polite);
            let hold = if let Some(slot) = restored.slot {
                tx.scroll_into_view(format!("gerber-layer{slot}"));
                status_flash::HOLD
            } else {
                3.0
            };
            self.ui.now + hold
        });
        if self.ui.now < until {
            tx.wake_at(until);
            return false;
        }
        self.gerbview.restored = None;
        true
    }

    pub(in crate::shell) fn gerber_restore_notice(&self) -> Option<&str> {
        let restored = self.gerbview.restored.as_ref()?;
        restored.slot.is_none().then_some(&restored.words)
    }
}

pub(in crate::shell) fn page_size_of(a: Action) -> Option<PageSizeType> {
    Some(match a {
        Action::GerbPageA4 => PageSizeType::A4,
        Action::GerbPageA3 => PageSizeType::A3,
        Action::GerbPageA2 => PageSizeType::A2,
        Action::GerbPageA => PageSizeType::A,
        Action::GerbPageB => PageSizeType::B,
        Action::GerbPageC => PageSizeType::C,
        Action::GerbPageFull => PageSizeType::Gerber,
        _ => return None,
    })
}

pub(in crate::shell) fn page_label(size: PageSizeType) -> String {
    let page = PageInfo::standard(size, false);
    let name = size.name();
    match size {
        PageSizeType::Gerber => format!("Full size {}×{} in", page.height_mils / 1000.0, page.width_mils / 1000.0),
        PageSizeType::A | PageSizeType::B | PageSizeType::C | PageSizeType::D | PageSizeType::E => {
            format!("{name} (ANSI) {}×{} in", page.height_mils / 1000.0, page.width_mils / 1000.0)
        }
        _ => format!("{name} {}×{} mm", fixed(page.height_mm(), 0), fixed(page.width_mm(), 0)),
    }
}

impl Gerbview {
    pub(super) fn sketch_all(&self) -> bool {
        !self.display.lines_fill && !self.display.flashed_items_fill && !self.display.polygons_fill
    }
}

pub fn dcode_color(theme: &std::collections::HashMap<i32, kelvin_engine::settings::color4d::Color4d>) -> Rgb {
    to_rgb(&theme[&LAYER_DCODES])
}

impl State {
    pub(super) fn display_control(&mut self, a: Action) -> bool {
        let g = &mut self.gerbview;
        match a {
            Action::GerbSketchLines => g.display.lines_fill = !g.display.lines_fill,
            Action::GerbSketchFlashed => g.display.flashed_items_fill = !g.display.flashed_items_fill,
            Action::GerbSketchPolygons => g.display.polygons_fill = !g.display.polygons_fill,
            Action::GerbDcodeDisplay => {
                g.show_dcodes = !g.show_dcodes;
                self.show_gerbers();
                self.repaint_gerber_detail();
                return true;
            }
            Action::GerbFlipView => {
                g.flip = !g.flip;
                let flip = g.flip;
                self.mirror_about_free_middle(flip);
                self.show_gerbers();
                self.repaint_gerber_detail();
                return true;
            }
            Action::GerbZoomPage => {
                if self.gerbview.page_sheet {
                    self.zoom_to_page();
                }
                return true;
            }
            Action::GerbPageLimits | Action::GerbBorderTitleBlock | Action::GerbPageFull | Action::GerbPageA4 | Action::GerbPageA3 | Action::GerbPageA2 | Action::GerbPageA | Action::GerbPageB | Action::GerbPageC => {
                match a {
                    Action::GerbPageLimits => g.page_limits = !g.page_limits,
                    Action::GerbBorderTitleBlock => g.page_sheet = !g.page_sheet,
                    size => g.page_size = page_size_of(size).expect("a page size action"),
                }
                self.show_gerbers();
                return true;
            }
            _ => return false,
        }
        self.rebuild_gerbers();
        true
    }

    pub(super) fn page_look(&self) -> Option<PageLook> {
        let g = &self.gerbview;
        g.page_sheet.then(|| {
            let classic = self.gerber_palette() == LayerPalette::KiCadClassic;
            let (line, limits_color) = match (self.ui.layer_colors, classic) {
                (LayerPalette::Kelvin, false) => (rgba(&to_color4d(self.canvas_colors().ink)), rgba(&to_color4d(self.canvas_colors().ink_muted.alpha(0.6)))),
                _ => (rgba(&g.theme[&LAYER_GERBVIEW_DRAWINGSHEET]), rgba(&g.theme[&LAYER_GERBVIEW_PAGE_LIMITS])),
            };
            let mut border = DsItem::new(DsItemKind::Rect);
            border.pos.anchor = CornerAnchor::LtCorner;
            let sheet = DrawingSheet { default_line_width: 0.15, items: vec![border], ..DrawingSheet::default() };
            PageLook { sheet: Some(sheet.into()), info: PageInfo::standard(g.page_size, false), vars: SheetVars::default(), iu_per_mm: IU_PER_MM, limits: g.page_limits, mirrored: g.flip, line, limits_color }
        })
    }

    fn zoom_to_page(&mut self) {
        let page = PageInfo::standard(self.gerbview.page_size, false);
        let iu = |mils: f64| (mils * IU_PER_MM * MILS_TO_MM).round() as i32;
        let insets = self.panel_insets(View::Gerber);
        self.canvases[GERBER].fit(V2::ZERO, V2::new(iu(page.width_mils), iu(page.height_mils)), insets);
    }

    fn mirror_about_free_middle(&mut self, mirror: bool) {
        let [left, _, right, _] = self.panel_insets(View::Gerber);
        let canvas = &mut self.canvases[GERBER];
        let middle = [(left + canvas.viewport()[0] - right) / 2.0, canvas.viewport()[1] / 2.0];
        let kept = canvas.world_at(middle);
        canvas.scene.mirror = mirror;
        let moved = canvas.world_at(middle);
        canvas.center[0] += kept[0] - moved[0];
    }

    pub fn repaint_gerber_detail(&mut self) -> bool {
        let g = &mut self.gerbview;
        let active = g.slots.get(g.active).copied().flatten().filter(|&file| g.sketch_all() && g.files[file].visible);
        let Some(drawn) = g.drawn.as_mut() else { return false };
        let canvas = &mut self.canvases[GERBER];
        let scale = g.show_dcodes.then(|| view_scale(canvas.points_per_nm));
        let width = (2.0 / canvas.points_per_nm).round().max(1.0) as i32;
        drawn.set_sketch_stroke(&mut canvas.scene, active, width) | drawn.show_dcodes(&mut canvas.scene, scale, g.flip)
    }

    pub fn gerbview_checked(&self, a: Action) -> Option<bool> {
        let g = &self.gerbview;
        Some(match a {
            Action::GerbSketchFlashed => !g.display.flashed_items_fill,
            Action::GerbSketchLines => !g.display.lines_fill,
            Action::GerbSketchPolygons => !g.display.polygons_fill,
            Action::GerbNegative => g.ghost,
            Action::GerbDcodeDisplay => g.show_dcodes,
            Action::GerbForceOpacity => g.force_opacity,
            Action::HighContrastToggle => g.high_contrast,
            Action::GerbMeasure => g.measure.is_some(),
            Action::GerbXor => g.xor,
            Action::GerbFlipView => g.flip,
            Action::GerbPageLimits => g.page_limits,
            Action::GerbBorderTitleBlock => g.page_sheet,
            Action::GerbPageFull | Action::GerbPageA4 | Action::GerbPageA3 | Action::GerbPageA2 | Action::GerbPageA | Action::GerbPageB | Action::GerbPageC => Some(g.page_size) == page_size_of(a),
            Action::GerbToggleLayers => self.ui.layers_open,
            _ => return None,
        })
    }

    pub(super) fn show_source(&mut self) {
        let layer = self.gerbview.active;
        let Some(file) = self.gerbview.file_at(layer) else {
            self.say(Kind::Refusal { near: None }, "Show Source", format!("No file loaded on the active layer \"{}\".", self.gerbview.display_name(layer, true)));
            return;
        };
        let path = Path::new(&file.name).to_path_buf();
        self.launch_source(&crate::project_manager::tree_ops::text_editor().unwrap_or_default(), &path);
    }

    pub(super) fn launch_source(&mut self, editor: &str, path: &Path) {
        let Some((program, arguments)) = editor_command(editor, path) else {
            self.manager.prompt = Some(crate::project_manager::Prompt::ChooseEditor { files: vec![path.to_path_buf()] });
            return;
        };
        if !path.is_file() {
            self.say(Kind::Refusal { near: None }, "Show Source", format!("Source file '{}' not found.", path.display()));
        } else if let Err(error) = Command::new(program).args(arguments).spawn() {
            self.say(Kind::Refusal { near: None }, "Show Source", format!("{editor}: {error}"));
        }
    }

    pub(super) fn clear_current_layer(&mut self) {
        let slot = self.gerbview.active;
        let name = self.gerbview.display_name(slot, true);
        let Some(file) = self.gerbview.remove_slot(slot) else { return };
        self.gerbview.cleared = Some(Cleared::Layer { slot, file });
        self.rebuild_gerbers();
        self.say(Kind::HiddenEdit { undo: true }, format!("Layer \"{name}\" cleared"), "");
    }

    pub(super) fn clear_all_layers(&mut self) {
        let g = &mut self.gerbview;
        let count = g.loaded();
        let cleared = Cleared::All { files: std::mem::take(&mut g.files), slots: std::mem::replace(&mut g.slots, vec![None; GERBER_DRAWLAYERS_COUNT]), active: g.active };
        g.clear_all();
        g.highlight = Highlight { dcode: -1, ..Highlight::default() };
        if count > 0 {
            g.cleared = Some(cleared);
            self.say(Kind::HiddenEdit { undo: true }, "All layers cleared", if count == 1 { "1 file".to_owned() } else { format!("{count} files") });
        }
        self.rebuild_gerbers();
    }

    pub(super) fn undo_clear(&mut self) {
        let g = &mut self.gerbview;
        let slot = match g.cleared.take() {
            Some(Cleared::Layer { slot, file }) if g.slots.last().is_some_and(Option::is_none) => {
                g.files.push(file);
                g.slots[slot..].rotate_right(1);
                g.slots[slot] = Some(g.files.len() - 1);
                g.active = slot;
                Some(slot)
            }
            Some(Cleared::All { files, slots, active }) if g.loaded() == 0 => {
                g.files = files;
                g.slots = slots;
                g.active = active;
                None
            }
            _ => return,
        };
        g.reload = None;
        let words = match slot {
            Some(slot) => format!("{} restored", g.role_name(slot)),
            None if g.loaded() == 1 => "1 Gerber file restored".to_owned(),
            None => format!("{} Gerber files restored", g.loaded()),
        };
        g.restored = Some(Restored { slot, words, until: None });
        if slot.is_some() && !self.ui.layers_open {
            let via = dock::via_of(self);
            dock::set_open(self, dock::Side::Left, true, via);
        }
        self.ui.toasts.retain(|t| !t.undo);
        self.rebuild_gerbers();
    }
}

pub(super) fn editor_command(editor: &str, path: &Path) -> Option<(String, Vec<String>)> {
    let mut words = editor.split_whitespace();
    let program = words.next()?.to_owned();
    Some((program, words.map(str::to_owned).chain([path.to_string_lossy().into_owned()]).collect()))
}
