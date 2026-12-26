// Port of KiCad 11.0.0-rc1 PCB_DRAW_PANEL_GAL::prepareGridSources (pcbnew/pcb_draw_panel_gal.cpp) and the grid sources of common/gal/opengl/opengl_gal.cpp.

use std::f64::consts::TAU;

use kelvin_engine::geom::V2;
use kelvin_engine::pcb::grid_item::{GridItem, grids};
use kelvin_engine::settings::layer_ids::{LAYER_POINTS, LAYER_SUBGRIDS};
use rune::{Color, El, LineCap, Shape, canvas};

use super::super::{State, View};
use super::{edit, editor, grid_view, per_point, screen, world};
use crate::shell::look::shown_color;

const MAX_MARKS: f64 = 10_000.0;
const LINE_PARTS: i64 = 64;

pub fn overlay(s: &State) -> Vec<El> {
    let Some(board) = s.board().filter(|_| s.ui.view == View::Board && s.appearance.visible(LAYER_SUBGRIDS)) else { return Vec::new() };
    shown(grids(board).fold(Shape::new(), |shape, grid| paint(s, shape, grid, edit::carried(s, grid.uuid), s.selected.contains(&grid.uuid))), "local-grids")
}

pub fn preview(s: &State, at: V2, to: V2) -> Vec<El> {
    let shape = if at == to { Shape::new() } else { paint(s, Shape::new(), &GridItem::spanning(at, to), V2::ZERO, true) };
    shown(shape, "draw")
}

fn shown(shape: Shape, key: &'static str) -> Vec<El> {
    if shape.is_empty() { Vec::new() } else { vec![canvas(shape).key(key).pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))] }
}

struct Axis {
    from: f64,
    to: f64,
    step: f64,
}

impl Axis {
    fn marks(&self) -> std::ops::RangeInclusive<i64> {
        (self.from / self.step).ceil() as i64..=(self.to / self.step + 1e-9).floor() as i64
    }

    fn count(&self) -> f64 {
        ((self.to - self.from) / self.step).max(0.0) + 1.0
    }
}

fn paint(s: &State, mut shape: Shape, grid: &GridItem, shift: V2, selected: bool) -> Shape {
    let (Some(window), Some(pcb)) = (grid_view::window(s), s.pcb.as_deref()) else { return shape };
    let color: Color = if selected { s.canvas_colors().accent } else { shown_color(&pcb.layer_color(LAYER_POINTS)) };
    let on_screen = |at: V2| screen(s, editor(s).mirror(s, at) + shift);
    let outline: Vec<_> = grid.outline().cpoints().iter().map(|at| on_screen(*at)).collect();
    shape = shape.stroke_with(outline, true, if selected { 2.0 } else { 1.0 }, LineCap::Butt, color);
    let extent = [f64::from(grid.extent.x), f64::from(grid.extent.y)];
    let mut axes = if grid.polar {
        [Axis { from: 0.0, to: extent[0], step: f64::from(grid.spacing.x) }, Axis { from: 0.0, to: grid.phi_max().min(TAU), step: grid.phi_spacing.to_radians() }]
    } else {
        let [width, height] = super::canvas(s).viewport();
        let view = [[0.0, 0.0], [width, 0.0], [0.0, height], [width, height]].map(|[x, y]| grid.to_local(editor(s).mirror(s, world(s, [x as f32, y as f32]) - shift)));
        let axis = |of: fn(&V2) -> i32, reach: f64, step: i32| {
            let seen = view.iter().map(of).fold((i32::MAX, i32::MIN), |(low, high), at| (low.min(at), high.max(at)));
            Axis { from: f64::from(seen.0).max(-reach), to: f64::from(seen.1).min(reach), step: f64::from(step) }
        };
        [axis(|at| at.x, extent[0], grid.spacing.x), axis(|at| at.y, extent[1], grid.spacing.y)]
    };
    let tick = if grid.tick_interval > 1 { i64::from(grid.tick_interval) } else { 10 };
    let least = window.grid.min_spacing.max(1.0) * per_point(s) * if window.grid.style == grid_view::STYLE_CROSSES { 2.0 } else { 1.0 };
    for (axis, reach) in axes.iter_mut().zip([1.0, if grid.polar { extent[0] } else { 1.0 }]) {
        while axis.step * reach <= least {
            axis.step *= tick as f64;
        }
    }
    let [a, b] = axes;
    if a.count() * b.count() > MAX_MARKS || a.from > a.to || b.from > b.to {
        return shape;
    }
    let at = |x: f64, y: f64| {
        let [x, y] = if grid.polar { [x * y.cos(), x * y.sin()] } else { [x, y] };
        on_screen(grid.world(V2::new(x.round() as i32, y.round() as i32)))
    };
    let heavy = |on: bool| window.grid.line_width.max(1.0) as f32 * if on && grid.tick_interval > 0 { 2.0 } else { 1.0 };
    if window.grid.style == grid_view::STYLE_LINES {
        for i in a.marks() {
            let along = (0..=LINE_PARTS).map(|part| at(i as f64 * a.step, b.from + (b.to - b.from) * part as f64 / LINE_PARTS as f64));
            shape = shape.stroke_with(along.collect::<Vec<_>>(), false, heavy(i % tick == 0), LineCap::Butt, color);
        }
        for j in b.marks() {
            shape = shape.line(at(a.from, j as f64 * b.step), at(a.to, j as f64 * b.step), heavy(j % tick == 0), LineCap::Butt, color);
        }
        return shape;
    }
    for i in a.marks() {
        for j in b.marks() {
            let [x, y] = at(i as f64 * a.step, j as f64 * b.step);
            let width = heavy(i % tick == 0 && j % tick == 0);
            shape = if window.grid.style == grid_view::STYLE_CROSSES {
                let arm = 2.0 * width;
                shape.line([x - arm, y], [x + arm, y], width, LineCap::Butt, color).line([x, y - arm], [x, y + arm], width, LineCap::Butt, color)
            } else {
                shape.line([x, y], [x + 0.01, y], width, LineCap::Round, color)
            };
        }
    }
    shape
}
