// Port of KiCad 11.0.0-rc1 pcbnew/pcb_grid_item.cpp and libs/kimath/src/geometry/grid_geometry.cpp, with GRID_POINT_EDIT_BEHAVIOR, parsePCB_GRID_ITEM and format( const PCB_GRID_ITEM* ).

use std::f64::consts::TAU;

use crate::geom::box2::Box2I;
use crate::geom::eda_angle::EdaAngle;
use crate::geom::shape_line_chain::ShapeLineChain;
use crate::geom::trigo::{get_rotated, rotate_point_d};
use crate::geom::util::ki_round;
use crate::geom::{V2, V2D};
use crate::kiid::Kiid;

use super::board::Board;
use super::item::Drawing;
use super::lexer::{Result, Tok};
use super::out::{iu, xy, Out};
use super::parser::Parser;
use super::point_editor::{EditPoints, Edited};
use super::units::{format_angle, mm_to_iu};

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum GridRole {
    Cursor,
    Routing,
    Placement,
}

#[derive(Debug, Clone, PartialEq)]
pub struct GridItem {
    pub polar: bool,
    pub pos: V2,
    pub extent: V2,
    pub spacing: V2,
    pub orientation: f64,
    pub phi_extent: f64,
    pub phi_spacing: f64,
    pub priority: u32,
    pub tick_interval: u32,
    pub cursor: bool,
    pub routing: bool,
    pub placement: bool,
    pub locked: bool,
    pub uuid: Kiid,
}

const ARC_SEGMENTS: i32 = 32;

impl GridItem {
    pub fn new(pos: V2) -> GridItem {
        let mm = |size: f64| V2::new(mm_to_iu(size), mm_to_iu(size));
        GridItem {
            polar: false,
            pos,
            extent: mm(5.0),
            spacing: mm(1.0),
            orientation: 0.0,
            phi_extent: 360.0,
            phi_spacing: 10.0,
            priority: 1,
            tick_interval: 0,
            cursor: true,
            routing: true,
            placement: true,
            locked: false,
            uuid: Kiid::random(),
        }
    }

    pub fn spanning(pos: V2, to: V2) -> GridItem {
        let reach = to - pos;
        let length = ki_round(reach.to_v2d().euclidean_norm());
        let mut grid = GridItem { extent: V2::new(length, length), ..GridItem::new(pos) };
        grid.set_orientation(-EdaAngle::from_vector(reach).as_degrees());
        grid
    }

    pub fn affects(&self, role: GridRole) -> bool {
        match role {
            GridRole::Cursor => self.cursor,
            GridRole::Routing => self.routing,
            GridRole::Placement => self.placement,
        }
    }

    pub fn set_extent(&mut self, extent: V2) {
        self.extent = V2::new(extent.x.saturating_abs(), extent.y.saturating_abs());
    }

    pub fn set_spacing(&mut self, spacing: V2) {
        self.spacing = V2::new(spacing.x.max(1), spacing.y.max(1));
    }

    pub fn set_orientation(&mut self, degrees: f64) {
        self.orientation = EdaAngle::degrees(degrees).normalized().as_degrees() + 0.0;
    }

    pub fn set_phi_extent(&mut self, degrees: f64) {
        self.phi_extent = degrees.abs().max(0.001);
    }

    pub fn set_phi_spacing(&mut self, degrees: f64) {
        self.phi_spacing = degrees.abs().max(0.001);
    }

    pub fn set_priority(&mut self, priority: u32) {
        self.priority = priority.max(1);
    }

    pub fn angle(&self) -> EdaAngle {
        EdaAngle::degrees(self.orientation)
    }

    pub fn phi_max(&self) -> f64 {
        self.phi_extent.to_radians()
    }

    pub fn is_wedge(&self) -> bool {
        self.polar && self.phi_max() + 1e-9 < TAU
    }

    fn local(&self, point: V2) -> V2D {
        let mut local = (point - self.pos).to_v2d();
        rotate_point_d(&mut local, -self.angle());
        local
    }

    pub fn world(&self, local: V2) -> V2 {
        get_rotated(local, self.angle()) + self.pos
    }

    pub fn to_local(&self, world: V2) -> V2 {
        get_rotated(world - self.pos, -self.angle())
    }

    pub fn on_circle(&self, phi: f64) -> V2 {
        let radius = f64::from(self.extent.x);
        self.world(V2::new(ki_round(radius * phi.cos()), ki_round(radius * phi.sin())))
    }

    pub fn corners(&self) -> [V2; 4] {
        [(-1, -1), (1, -1), (1, 1), (-1, 1)].map(|(x, y)| self.world(V2::new(x * self.extent.x, y * self.extent.y)))
    }

    pub fn snap(&self, point: V2) -> V2 {
        let local = self.local(point);
        let (step, limit) = (self.spacing.to_v2d(), self.extent.to_v2d());
        let mut candidate = if self.polar {
            let (phi_step, phi_max) = (self.phi_spacing.to_radians(), self.phi_max());
            let radius = (local.x.hypot(local.y) / step.x).round().clamp(0.0, (limit.x / step.x).trunc()) * step.x;
            let phi = (local.y.atan2(local.x).rem_euclid(TAU) / phi_step).round().clamp(0.0, (phi_max / phi_step).trunc()) * phi_step;
            V2D::new(radius * phi.cos(), radius * phi.sin())
        } else {
            let nearest = |value: f64, step: f64, limit: f64| {
                let count = (limit / step).trunc();
                (value / step).round().clamp(-count, count) * step
            };
            V2D::new(nearest(local.x, step.x, limit.x), nearest(local.y, step.y, limit.y))
        };
        rotate_point_d(&mut candidate, self.angle());
        let origin = self.pos.to_v2d();
        V2::new(ki_round(candidate.x + origin.x), ki_round(candidate.y + origin.y))
    }

    pub fn hit_point(&self, point: V2, accuracy: i32) -> bool {
        let (local, tolerance) = (self.local(point), f64::from(accuracy));
        let limit = self.extent.to_v2d();
        if self.polar {
            return local.x.hypot(local.y) <= limit.x + tolerance && local.y.atan2(local.x).rem_euclid(TAU) <= self.phi_max();
        }
        local.x.abs() <= limit.x + tolerance && local.y.abs() <= limit.y + tolerance
    }

    fn area(&self) -> f64 {
        let limit = self.extent.to_v2d();
        if self.polar { 0.5 * limit.x * limit.x * self.phi_max() } else { 4.0 * limit.x * limit.y }
    }

    pub fn outline(&self) -> ShapeLineChain {
        let mut points = Vec::new();
        if self.polar {
            if self.is_wedge() {
                points.push(self.pos);
            }
            points.extend((0..=ARC_SEGMENTS).map(|index| self.on_circle(self.phi_max() * f64::from(index) / f64::from(ARC_SEGMENTS))));
        } else {
            points.extend(self.corners());
        }
        let mut outline = ShapeLineChain::default();
        points.into_iter().for_each(|point| outline.append(point, false));
        outline.set_closed(true);
        outline
    }

    pub fn bounding_box(&self) -> Box2I {
        self.outline().bbox(0)
    }

    pub fn orientation_at(&self, point: V2) -> f64 {
        let offset = (point - self.pos).to_v2d();
        if !self.polar || point == self.pos {
            return self.orientation;
        }
        -offset.y.atan2(offset.x).to_degrees()
    }

    pub fn reflect(&mut self, pos: V2, axis: f64) {
        self.pos = pos;
        self.set_orientation(2.0 * axis - self.orientation);
    }
}

pub fn grids(board: &Board) -> impl Iterator<Item = &GridItem> {
    board.drawings.iter().filter_map(|drawing| match drawing {
        Drawing::Grid(grid) => Some(&**grid),
        _ => None,
    })
}

pub fn active_grid_at(board: &Board, point: V2, role: GridRole, left_out: impl Fn(Kiid) -> bool) -> Option<&GridItem> {
    let covering = grids(board).filter(|grid| grid.affects(role) && grid.hit_point(point, 0) && !left_out(grid.uuid));
    covering.reduce(|best, grid| {
        let wins = if grid.priority == best.priority { grid.area() < best.area() } else { grid.priority > best.priority };
        if wins { grid } else { best }
    })
}

pub fn snap_to_grids(board: &Board, point: V2, aligned: V2, range: i32, left_out: impl Fn(Kiid) -> bool) -> V2 {
    if let Some(active) = active_grid_at(board, point, GridRole::Cursor, &left_out) {
        return active.snap(point);
    }
    let candidates = grids(board).filter(|grid| grid.cursor && !left_out(grid.uuid)).map(|grid| grid.snap(point));
    let distance = |at: &V2| (*at - point).to_v2d().euclidean_norm();
    candidates.filter(|at| distance(at) < f64::from(range)).min_by(|a, b| distance(a).total_cmp(&distance(b))).unwrap_or(aligned)
}

pub fn frame_angle_at(board: &Board, point: V2) -> f64 {
    active_grid_at(board, point, GridRole::Placement, |_| false).map_or(0.0, |grid| grid.orientation_at(point))
}

pub fn frame_turn(from: f64, to: f64, step: f64) -> f64 {
    let (period, turn) = (step.min(90.0), to - from);
    if period <= 0.0 { 0.0 } else { turn - period * f64::from(ki_round(turn / period)) }
}

pub fn make_grid_points(grid: &GridItem) -> EditPoints {
    let mut points = EditPoints::default();
    points.add_point(grid.pos);
    if grid.polar {
        [0.0, grid.phi_max(), grid.phi_max() / 2.0].into_iter().for_each(|phi| points.add_point(grid.on_circle(phi)));
    } else {
        grid.corners().into_iter().for_each(|corner| points.add_point(corner));
    }
    points
}

pub fn update_grid(grid: &mut GridItem, edited: Edited, to: V2) {
    let offset = (to - grid.pos).to_v2d();
    if edited == Edited::Point(0) {
        grid.pos = to;
    } else if grid.polar {
        let (drag, turn, phi_max) = (offset.y.atan2(offset.x), grid.angle().as_radians(), grid.phi_max());
        match edited {
            Edited::Point(1) => {
                grid.set_orientation(-drag.to_degrees());
                grid.set_phi_extent((phi_max - turn - drag).rem_euclid(TAU).to_degrees());
            }
            Edited::Point(2) => grid.set_phi_extent((drag + turn).rem_euclid(TAU).to_degrees()),
            _ => grid.set_orientation((phi_max / 2.0 - drag).to_degrees()),
        }
        grid.extent.x = ki_round(offset.x.hypot(offset.y)).max(1);
    } else {
        let local = grid.to_local(to);
        grid.extent = V2::new(local.x.abs().max(1), local.y.abs().max(1));
    }
}

impl Parser<'_> {
    pub fn parse_grid_item(&mut self) -> Result<GridItem> {
        let mut grid = GridItem::new(V2::default());
        while self.next()? != Tok::Right {
            if self.lx.cur_tok() == Tok::Left {
                self.next()?;
            }
            if self.is("xy") {
                grid.polar = false;
            } else if self.is("polar") {
                grid.polar = true;
            } else if self.is("uuid") {
                grid.uuid = self.parse_uuid()?;
            } else if self.is("affects") {
                (grid.cursor, grid.routing, grid.placement) = (false, false, false);
                while self.next()? != Tok::Right {
                    self.next()?;
                    let target = if self.is("cursor") {
                        &mut grid.cursor
                    } else if self.is("routing") {
                        &mut grid.routing
                    } else if self.is("placement") {
                        &mut grid.placement
                    } else {
                        return Err(self.lx.expecting("cursor, routing or placement"));
                    };
                    *target = self.parse_bool()?;
                    self.need_right()?;
                }
            } else {
                self.parse_grid_setting(&mut grid)?;
                self.need_right()?;
            }
        }
        Ok(grid)
    }

    fn parse_grid_setting(&mut self, grid: &mut GridItem) -> Result<()> {
        if self.is("at") {
            grid.pos = V2::new(self.parse_board_units("grid_item x position")?, self.parse_board_units("grid_item y position")?);
        } else if self.is("spacing") {
            let first = self.parse_board_units("grid_item spacing")?;
            if grid.polar {
                grid.spacing.x = first.max(1);
                grid.set_phi_spacing(self.parse_double("grid_item phi spacing")?);
            } else {
                grid.set_spacing(V2::new(first, self.parse_board_units("grid_item y spacing")?));
            }
        } else if self.is("extent") {
            let first = self.parse_board_units("grid_item extent")?;
            if grid.polar {
                grid.extent.x = first.saturating_abs();
                grid.set_phi_extent(self.parse_double("grid_item phi extent")?);
            } else {
                grid.set_extent(V2::new(first, self.parse_board_units("grid_item y extent")?));
            }
        } else if self.is("angle") {
            grid.set_orientation(self.parse_double("grid_item orientation")?);
        } else if self.is("priority") {
            grid.set_priority(self.parse_int("grid_item priority")? as u32);
        } else if self.is("tick_interval") {
            grid.tick_interval = self.parse_int("grid_item tick_interval")? as u32;
        } else if self.is("locked") {
            grid.locked = self.parse_bool()?;
        } else {
            return Err(self.lx.expecting("xy, polar, at, spacing, extent, angle, priority, tick_interval, affects, locked or uuid"));
        }
        Ok(())
    }
}

impl Out<'_> {
    pub fn format_grid_item(&mut self, grid: &GridItem) {
        let kind = if grid.polar { "polar" } else { "xy" };
        self.print(&format!("(grid_item {kind} (at {})", xy(grid.pos)));
        if grid.polar {
            self.print(&format!("(extent {} {})", iu(grid.extent.x), format_angle(grid.phi_extent)));
            self.print(&format!("(spacing {} {})", iu(grid.spacing.x), format_angle(grid.phi_spacing)));
        } else {
            self.print(&format!("(extent {})(spacing {})", xy(grid.extent), xy(grid.spacing)));
        }
        if grid.orientation != 0.0 {
            self.print(&format!("(angle {})", format_angle(grid.orientation)));
        }
        self.print(&format!("(priority {})", grid.priority));
        if grid.tick_interval > 0 {
            self.print(&format!("(tick_interval {})", grid.tick_interval));
        }
        self.print("(affects");
        for (name, on) in [("cursor", grid.cursor), ("routing", grid.routing), ("placement", grid.placement)] {
            self.format_bool(name, on);
        }
        self.print(")");
        if grid.locked || self.group_locked.contains(&grid.uuid) {
            self.format_bool("locked", true);
        }
        self.format_uuid(&grid.uuid);
        self.print(")");
    }
}
