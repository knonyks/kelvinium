// Port of KiCad 11.0.0-rc1 PCB_VIA_STITCH::ViewDraw (pcbnew/generators/pcb_via_stitch.cpp).

use kelvin_engine::geom::V2;
use kelvin_engine::settings::layer_ids::LAYER_ANCHOR;
use rune::{El, LineCap, Shape, canvas};

use super::super::{State, View};
use super::{edit, editor, per_point, screen};

const TICK_SPACING: f64 = 2_000_000.0;
const TICK_LENGTH: f64 = 500_000.0;
const LEAST_TICK_POINTS: f64 = 2.0;

pub fn overlay(s: &State) -> Vec<El> {
    let Some(board) = s.board().filter(|_| s.ui.view == View::Board) else { return Vec::new() };
    let Some(idle) = s.element_color(LAYER_ANCHOR) else { return Vec::new() };
    let colors = s.canvas_colors();
    let ticked = TICK_LENGTH / per_point(s) >= LEAST_TICK_POINTS;
    let mut shape = Shape::new();
    for area in &board.generators {
        let Some(corners) = area.stitch.as_ref().map(|stitch| &stitch.outline.points).filter(|corners| corners.len() > 2) else { continue };
        let selected = s.selected.contains(&area.uuid);
        let color = if selected { colors.accent } else { idle };
        let shift = edit::carried(s, area.uuid);
        let on_screen = |at: V2| screen(s, editor(s).mirror(s, at) + shift);
        shape = shape.stroke_with(corners.iter().map(|at| on_screen(*at)).collect::<Vec<_>>(), true, if selected { 2.0 } else { 1.0 }, LineCap::Butt, color);
        let count = corners.len() as f64;
        let middle = corners.iter().fold([0.0, 0.0], |[x, y], at| [x + f64::from(at.x) / count, y + f64::from(at.y) / count]);
        for (at, from) in corners.iter().enumerate().filter(|_| ticked) {
            let to = corners[(at + 1) % corners.len()];
            let [dx, dy] = [f64::from(to.x) - f64::from(from.x), f64::from(to.y) - f64::from(from.y)];
            let length = dx.hypot(dy);
            let inward = if (middle[1] - f64::from(from.y)) * dx - (middle[0] - f64::from(from.x)) * dy >= 0.0 { TICK_LENGTH } else { -TICK_LENGTH };
            for step in 1..(length / TICK_SPACING).ceil() as i32 {
                let along = f64::from(step) * TICK_SPACING / length;
                let base = [f64::from(from.x) + dx * along, f64::from(from.y) + dy * along];
                let tip = [base[0] - dy / length * inward, base[1] + dx / length * inward];
                let point = |[x, y]: [f64; 2]| on_screen(V2::new(x as i32, y as i32));
                shape = shape.stroke_with(vec![point(base), point(tip)], false, 1.0, LineCap::Butt, color);
            }
        }
    }
    if shape.is_empty() { Vec::new() } else { vec![canvas(shape).key("stitch-areas").pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))] }
}
