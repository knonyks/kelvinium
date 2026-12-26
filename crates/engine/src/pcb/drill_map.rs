// Port of KiCad 11.0.0-rc1 pcbnew/pcb_drill_map.cpp and common/plotters/drill_markers.cpp (BuildMarker), with the drawing of PCB_PAINTER::drawDrillMarks and drawChartSymbols, parsePCB_DRILL_MAP and format( const PCB_DRILL_MAP* ).

use crate::geom::box2::Box2I;
use crate::geom::shape_line_chain::ShapeLineChain;
use crate::geom::shape_segment::ShapeSegment;
use crate::geom::util::ki_round;
use crate::geom::V2;
use crate::kiid::Kiid;
use crate::plot::plotter::MARKER_PATTERNS;

use super::board::Board;
use super::board_outline::board_polygon_outlines;
use super::drill_symbols::{assigned_groups, curated_shape, drill_operations, HoleFilter, Mark};
use super::export::gendrill_writer_base::DrillSpan;
use super::footprint_bbox::{compute_bounding_box, BoardVisibility};
use super::generated_table::documentation_layers;
use super::item::Drawing;
use super::layer::{PcbLayerId, DWGS_USER};
use super::lexer::{Result, Tok};
use super::out::{iu, quote, xy, Out};
use super::parser::Parser;
use super::shape::{LineStyle, Shape, ShapeType, Stroke};
use super::table::Table;
use super::text::{HAlign, Text, VAlign};
use super::trigo::{rotate_point, EdaAngle, ANGLE_90};

#[derive(Debug, Clone, PartialEq)]
pub struct DrillMap {
    pub offset: V2,
    pub size: i32,
    pub span: Option<DrillSpan>,
    pub outline_slots: bool,
    pub guide_cross: bool,
    pub layer: PcbLayerId,
    pub locked: bool,
    pub uuid: Kiid,
}

const ALL_SPANS: &str = "All spans";

pub enum Ink {
    Outline(Vec<V2>),
    Mark(V2, i32),
    Text(V2, String),
    Line(V2, V2),
    Slot(V2, V2, EdaAngle),
}

struct Pen {
    layer: PcbLayerId,
    width: i32,
    uuid: Kiid,
    drawn: Vec<Drawing>,
}

impl Pen {
    fn shape(&mut self, kind: ShapeType, set: impl FnOnce(&mut Shape)) {
        let mut shape = Shape::new(kind);
        shape.set_layer(self.layer);
        shape.uuid = self.uuid;
        shape.base.stroke = Stroke::new(self.width, LineStyle::Solid);
        set(&mut shape);
        self.drawn.push(Drawing::Shape(shape));
    }

    fn line(&mut self, start: V2, end: V2) {
        self.shape(ShapeType::Segment, |shape| (shape.base.start, shape.base.end) = (start, end));
    }

    fn closed(&mut self, points: &[V2]) {
        for (index, point) in points.iter().enumerate() {
            self.line(*point, points[(index + 1) % points.len()]);
        }
    }

    fn marker(&mut self, at: V2, radius: i32, shape: i32) {
        let pattern = MARKER_PATTERNS[curated_shape(shape) as usize];
        let point = |x: i32, y: i32| at + V2::new(x, y);
        for (bit, x, y) in [(0o001, radius, radius), (0o002, -radius, radius), (0o004, 0, radius), (0o010, radius, 0)] {
            if pattern & bit != 0 {
                self.line(point(-x, -y), point(x, y));
            }
        }
        if pattern & 0o020 != 0 {
            self.closed(&[point(0, radius), point(radius, 0), point(0, -radius), point(-radius, 0)]);
        }
        if pattern & 0o040 != 0 {
            let half = ki_round(f64::from(radius) / 1.4142);
            self.closed(&[point(half, half), point(half, -half), point(-half, -half), point(-half, half)]);
        }
        if pattern & 0o100 != 0 {
            self.shape(ShapeType::Circle, |shape| (shape.base.start, shape.base.end) = (at, point(radius, 0)));
        }
    }

    fn text(&mut self, at: V2, size: i32, text: String) {
        let mut item = Text::new_on_board();
        item.layer = self.layer;
        item.uuid = self.uuid;
        item.base.text = text;
        item.base.pos = at;
        item.base.size = V2::new(size, size);
        item.base.stroke_width = self.width;
        (item.base.h_align, item.base.v_align) = (HAlign::Center, VAlign::Center);
        self.drawn.push(Drawing::Text(Box::new(item)));
    }

    fn slot(&mut self, at: V2, size: V2, orientation: EdaAngle) {
        let (narrow, long, angle) = if size.x > size.y { (size.y, size.x, orientation + ANGLE_90) } else { (size.x, size.y, orientation) };
        let (radius, half) = (narrow / 2, (long - narrow) / 2);
        let point = |x: i32, y: i32| at + rotate_point(V2::new(x, y), angle);
        self.line(point(-radius, -half), point(-radius, half));
        self.line(point(radius, half), point(radius, -half));
        for side in [1, -1] {
            let ends = (point(-side * radius, side * half), point(0, side * (half + radius)), point(side * radius, side * half));
            self.shape(ShapeType::Arc, |shape| shape.base.set_arc_geometry(ends.0, ends.1, ends.2));
        }
    }
}

impl Ink {
    fn draw(&self, pen: &mut Pen, size: i32) {
        match self {
            Ink::Outline(points) => pen.closed(points),
            Ink::Mark(at, shape) => pen.marker(*at, size / 2, *shape),
            Ink::Text(at, text) => pen.text(*at, size, text.clone()),
            Ink::Line(start, end) => pen.line(*start, *end),
            Ink::Slot(at, slot, orientation) => pen.slot(*at, *slot, *orientation),
        }
    }
}

impl DrillMap {
    pub fn new(layer: PcbLayerId, size: i32) -> DrillMap {
        DrillMap { offset: V2::default(), size, span: None, outline_slots: true, guide_cross: false, layer, locked: false, uuid: Kiid::random() }
    }

    pub fn ink(&self, board: &Board) -> Vec<Ink> {
        let mut profile = board.design.drill_symbols.clone();
        assigned_groups(board, &mut profile, HoleFilter::default());
        let mut ink = Vec::new();
        if let (true, outlines) = board_polygon_outlines(board, false) {
            let moved = |chain: &ShapeLineChain| Ink::Outline(chain.cpoints().iter().map(|point| *point + self.offset).collect());
            ink.extend(outlines.cpolygons().iter().flatten().map(moved));
        }
        for (_, holes) in drill_operations(board).into_iter().filter(|(span, _)| self.span.is_none_or(|own| own == *span)) {
            for hole in holes {
                let at = hole.hole_pos + self.offset;
                let Some(assignment) = profile.assignments.get(&profile.group_key(&hole)) else { continue };
                ink.push(match &assignment.mark {
                    Mark::Shape(shape) => Ink::Mark(at, *shape),
                    Mark::Letter(letter) => Ink::Text(at, letter.clone()),
                    Mark::SizeText => Ink::Text(at, format!("{:.2}", f64::from(hole.hole_diameter) / 1e6)),
                });
                if self.guide_cross {
                    ink.extend([V2::new(self.size, 0), V2::new(0, self.size)].map(|reach| Ink::Line(at - reach, at + reach)));
                }
                if self.outline_slots && hole.hole_shape != 0 {
                    ink.push(Ink::Slot(at, hole.hole_size, hole.hole_orient));
                }
            }
        }
        ink
    }

    pub fn span_name(&self) -> String {
        let Some(span) = self.span else { return ALL_SPANS.to_owned() };
        let flags = [(span.is_backdrill, " (backdrill)"), (span.is_non_plated_file, " (npth)")];
        let flags: String = flags.iter().filter(|flag| flag.0).map(|flag| flag.1).collect();
        format!("{} - {}{flags}", span.start_layer.name(), span.end_layer.name())
    }

    pub fn span_of_name(name: &str) -> Option<Option<DrillSpan>> {
        if name == ALL_SPANS {
            return Some(None);
        }
        let (layers, backdrill) = name.strip_suffix(" (backdrill)").map_or((name, false), |layers| (layers, true));
        let (layers, npth) = layers.strip_suffix(" (npth)").map_or((layers, false), |layers| (layers, true));
        let (start, end) = layers.split_once(" - ")?;
        let layer = |name| PcbLayerId::name_to_layer(name).filter(|layer| layer.is_copper());
        Some(Some(DrillSpan::new(layer(start)?, layer(end)?, backdrill, npth)))
    }

    pub fn artwork(&self, board: &Board) -> Vec<Drawing> {
        let mut pen = Pen { layer: self.layer, width: board.design.drill_symbols.width, uuid: self.uuid, drawn: Vec::new() };
        self.ink(board).iter().for_each(|ink| ink.draw(&mut pen, self.size));
        pen.drawn
    }

    pub fn bounding_box(&self, board: &Board) -> Box2I {
        let mut bbox = Box2I::default();
        drill_operations(board).iter().flat_map(|(_, holes)| holes).for_each(|hole| {
            bbox.merge_point(hole.hole_pos);
        });
        bbox = bbox.inflated_by(self.size);
        bbox.merge(&compute_bounding_box(board, &BoardVisibility::default(), true, true));
        bbox.with_offset(self.offset)
    }

    pub fn hit_point(&self, board: &Board, position: V2, accuracy: i32) -> bool {
        let reach = self.size / 2 + accuracy;
        self.ink(board).iter().any(|ink| match ink {
            Ink::Mark(at, _) | Ink::Text(at, _) => (at.x - position.x).abs() <= reach && (at.y - position.y).abs() <= reach,
            Ink::Outline(points) => {
                let edges = points.iter().zip(points.iter().cycle().skip(1));
                edges.into_iter().any(|(start, end)| ShapeSegment::new(*start, *end, 0).collide_point(position, accuracy, None, None))
            }
            Ink::Line(..) | Ink::Slot(..) => false,
        })
    }
}

pub fn chart_ink(board: &Board, table: &Table) -> Vec<(V2, i32, i32)> {
    let Some(generated) = &table.generated else { return Vec::new() };
    let marks = generated.shape_cells(table.col_count.max(0) as usize).filter_map(|(index, shape)| {
        let bbox = table.cells.get(index)?.textbox.shape.bounding_box(0);
        let size = i64::from(board.design.drill_symbols.size).min(bbox.width().min(bbox.height()) * 2 / 3) as i32;
        (size > 0).then(|| (bbox.centre(), size, shape))
    });
    marks.collect()
}

pub fn chart_symbols(board: &Board, table: &Table) -> Vec<Drawing> {
    let mut pen = Pen { layer: table.layer, width: board.design.drill_symbols.width, uuid: table.uuid, drawn: Vec::new() };
    for (at, size, shape) in chart_ink(board, table) {
        Ink::Mark(at, shape).draw(&mut pen, size);
    }
    pen.drawn
}

impl Parser<'_> {
    pub fn parse_drill_map(&mut self) -> Result<DrillMap> {
        let size = self.board_mut().design.drill_symbols.size;
        let mut map = DrillMap::new(DWGS_USER, size);
        while self.next_list()? {
            match self.text().as_str() {
                "uuid" => map.uuid = self.parse_uuid()?,
                "locked" => map.locked = self.closing(Self::parse_bool)?,
                "layer" => map.layer = self.closing(Self::parse_board_item_layer)?,
                "offset" => map.offset = self.closing(Self::parse_xy_values)?,
                "size" => map.size = self.closing(|p| p.parse_board_units("drill map symbol size"))?.max(1),
                "span" => map.span = self.parse_drill_span()?,
                "outline_slots" => map.outline_slots = self.closing(Self::parse_bool)?,
                "guide_cross" => map.guide_cross = self.closing(Self::parse_bool)?,
                _ => self.skip_current()?,
            }
        }
        if !documentation_layers().contains(map.layer) {
            return Err(self.lx.error("Invalid drill map: not on a documentation layer"));
        }
        Ok(map)
    }

    fn parse_drill_span(&mut self) -> Result<Option<DrillSpan>> {
        let start = self.parse_text()?;
        if start == "all" {
            self.need_right()?;
            return Ok(None);
        }
        let end = self.parse_text()?;
        let (mut backdrill, mut npth) = (false, false);
        while self.next()? != Tok::Right {
            backdrill |= self.is("backdrill");
            npth |= self.is("npth");
        }
        let layer = |name: &str| PcbLayerId::name_to_layer(name).ok_or_else(|| self.lx.error(format!("Invalid drill map: unknown layer {name}")));
        Ok(Some(DrillSpan::new(layer(&start)?, layer(&end)?, backdrill, npth)))
    }
}

impl Out<'_> {
    pub fn format_drill_map(&mut self, map: &DrillMap) {
        self.print("(drill_map");
        self.format_uuid(&map.uuid);
        if map.locked || self.group_locked.contains(&map.uuid) {
            self.format_bool("locked", true);
        }
        self.format_layer(map.layer, false);
        self.print(&format!("(offset {})(size {})", xy(map.offset), iu(map.size)));
        let span = map.span.map_or_else(
            || "all".to_owned(),
            |span| {
                let flags = [(span.is_backdrill, " backdrill"), (span.is_non_plated_file, " npth")];
                let flags: String = flags.iter().filter(|flag| flag.0).map(|flag| flag.1).collect();
                format!("{} {}{flags}", quote(&span.start_layer.name()), quote(&span.end_layer.name()))
            },
        );
        self.print(&format!("(span {span})"));
        self.format_bool("outline_slots", map.outline_slots);
        self.format_bool("guide_cross", map.guide_cross);
        self.print(")");
    }
}
