use kelvin_engine::pcb::board::Board;
use rune::{El, col, row, text};

use crate::shell::model::{LayerId, LayerRow, stackup_rank};
use crate::shell::pcb::visible_layers;
use crate::shell::tools::Active;
use crate::shell::{FOOTPRINT, State, View};
use crate::theme::{space, text as ty};

impl State {
    pub fn shown_layers(&self) -> &[LayerRow] {
        if self.ui.view == View::Footprint { &self.footprint_editor.layers } else { &self.doc.layers }
    }

    pub fn shown_layers_mut(&mut self) -> &mut Vec<LayerRow> {
        if self.ui.view == View::Footprint { &mut self.footprint_editor.layers } else { &mut self.doc.layers }
    }

    pub fn shown_stackup(&self) -> usize {
        if self.ui.view == View::Footprint { self.footprint_editor.layers.iter().filter(|layer| stackup_rank(layer.id).0 == 0).count() } else { self.doc.stackup }
    }

    pub fn shown_layer(&self, id: LayerId) -> Option<&LayerRow> {
        self.shown_layers().iter().find(|layer| layer.id == id)
    }

    pub fn active_layer(&self) -> LayerId {
        if self.ui.view == View::Footprint { self.footprint_editor.active_layer } else { self.doc.active_layer }
    }

    pub fn set_active_layer(&mut self, id: LayerId) {
        if self.ui.view == View::Footprint {
            self.footprint_editor.active_layer = id;
        } else {
            self.doc.active_layer = id;
        }
    }

    pub fn redraw_layers(&mut self) {
        if self.ui.view != View::Footprint {
            self.show_layers();
            return;
        }
        let palette = self.footprint_palette().board(self.theme.c.appearance);
        let theme = self.footprint_board_theme();
        let layers = visible_layers(&self.footprint_editor.layers);
        let active = i32::from(self.footprint_editor.active_layer.0);
        let fe = &mut self.footprint_editor;
        let (Some(pcb), Some(board)) = (fe.pcb.as_mut(), fe.board.as_ref()) else { return };
        pcb.show(&mut self.canvases[FOOTPRINT].scene, board, layers, active, palette, theme);
    }

    pub fn layer_changed(&mut self) {
        if matches!(self.tools.active, Some(Active::Draw(_)))
        {
            let active = self.active_layer();
            if let Some(row) = self.shown_layers_mut().iter_mut().find(|row| row.id == active) {
                row.visible = true;
            }
        }
        self.redraw_layers();
    }

    pub(crate) fn copper(&self) -> Vec<LayerId> {
        self.shown_layers().iter().map(|l| l.id).filter(|id| id.is_copper()).collect()
    }

    pub(crate) fn step_layer(&mut self, delta: isize) {
        let copper = self.copper();
        if copper.is_empty() {
            return;
        }
        let i = copper.iter().position(|&l| l == self.active_layer()).unwrap_or(0) as isize;
        self.set_active_layer(copper[(i + delta).rem_euclid(copper.len() as isize) as usize]);
    }
}

pub(super) fn rows(board: &Board, before: &[LayerRow]) -> Vec<LayerRow> {
    let mut rows: Vec<LayerRow> = board
        .enabled_layers
        .ui_order()
        .into_iter()
        .map(|layer| {
            let id = LayerId(layer.0 as u8);
            let name = board.layer_name(layer);
            let visible = before.iter().find(|row| row.id == id).is_none_or(|row| row.visible);
            LayerRow { id, name, visible, opacity: 100 }
        })
        .collect();
    rows.sort_by_key(|row| stackup_rank(row.id));
    rows
}

pub fn height(s: &State, room: f32) -> f32 {
    let count = s.footprint_editor.layers.len();
    if count == 0 {
        return 0.0;
    }
    (space::CONTROL + count as f32 * space::ROW_H + 4.0).min((room * 0.5).floor())
}

pub fn panel(s: &State, height: f32) -> El {
    let c = &s.theme.c;
    let header = row().h(space::CONTROL).px(12.0).items_center().child(text("Layers").font(ty::LABEL_STRONG).color(c.ink));
    let list = col().key("fp-layers-list").px(4.0).pb(4.0).preserve_focus_on_press(true).child(crate::shell::layers_panel::flat_rows(s));
    let list = crate::shell::chrome::scrolled(list.max_h((height - space::CONTROL).max(space::ROW_H)))
        .on_secondary_press(|s: &mut State, at, _| crate::shell::layers_panel::layer_menu::open(s, [at.x, at.y]));
    col().key("fp-layers").h(height).min_h(0.0).border_sides([0.5, 0.0, 0.0, 0.0], c.rule).child(header).child(list)
}
