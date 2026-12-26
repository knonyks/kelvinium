// Port of KiCad 10.0.8 pcbnew/plot_brditems_plotter.cpp (the PCB_TABLE_T cases of PlotBoardGraphicItem and
// PlotFootprintGraphicItems, PlotTableBorders) with pcbnew/pcb_table.cpp (DrawBorders).

use crate::font::{HAlign, Metrics, TextAttributes, VAlign};
use crate::geom::shape::Shape as GeomShape;
use crate::geom::shape_line_chain::ShapeLineChain;
use crate::geom::shape_segment::ShapeSegment;
use crate::geom::V2;
use crate::pcb::drill_map::{chart_ink, DrillMap, Ink};
use crate::pcb::drill_symbols::curated_shape;
use crate::pcb::item_polygons::geom_angle;
use crate::pcb::shape::LineStyle;
use crate::pcb::table::Table;
use crate::pcb::table_geom::draw_borders;
use crate::pcb::text_vars::table_cell_shown_text;
use crate::plot::gerber_metadata::{GbrMetadata, GBR_NETINFO_CMP};
use crate::plot::plotter::PlotTextMode;
use crate::plot::{FillT, USE_DEFAULT_LINE_WIDTH};

use super::brditems::{metadata, BrdItemsPlotter};
use super::stroke::stroke;

impl BrdItemsPlotter<'_> {
    pub fn plot_table(&mut self, table: &Table, footprint: Option<usize>) {
        self.out.p().set_text_mode(PlotTextMode::Stroke);
        let board = self.board;
        for (index, cell) in table.cells.iter().enumerate() {
            let shown = table_cell_shown_text(board, footprint.map(|i| &*board.footprints[i]), table, index, 0);
            self.plot_textbox_text(&cell.textbox, &shown);
        }
        self.plot_table_borders(table, footprint);
        self.plot_chart_symbols(table);
        self.out.p().set_text_mode(self.opts.text_mode);
    }

    fn plot_chart_symbols(&mut self, table: &Table) {
        let marks = chart_ink(self.board, table);
        if marks.is_empty() || !self.layer_mask.contains(table.layer) {
            return;
        }
        let color = self.get_color(table.layer.0);
        let out = self.out.p();
        out.set_color(&color);
        out.set_current_line_width(self.board.design.drill_symbols.width, None);
        for (at, size, shape) in marks {
            out.marker(at, size, curated_shape(shape));
        }
        out.set_current_line_width(USE_DEFAULT_LINE_WIDTH, None);
    }

    pub fn plot_drill_maps(&mut self, maps: &[&Box<DrillMap>]) {
        let Some(first) = maps.first() else { return };
        let color = self.get_color(first.layer.0);
        let width = self.board.design.drill_symbols.width;
        let gbr_metadata = GbrMetadata::default();
        let md = metadata(self.format, &gbr_metadata);
        let out = self.out.p();
        out.set_color(&color);
        out.set_current_line_width(width, None);
        for (map, ink) in maps.iter().flat_map(|map| map.ink(self.board).into_iter().map(move |ink| (map, ink))) {
            match ink {
                Ink::Outline(points) => {
                    out.plot_poly_chain(&ShapeLineChain::from_points(&points, true), FillT::NoFill, width, md);
                }
                Ink::Mark(at, shape) => out.marker(at, map.size, curated_shape(shape)),
                Ink::Text(at, text) => {
                    let attrs = TextAttributes { size: V2::new(map.size, map.size), stroke_width: width, halign: HAlign::Center, valign: VAlign::Center, ..TextAttributes::default() };
                    out.plot_text(at, &color, &text, &attrs, None, &Metrics::DEFAULT, None);
                }
                Ink::Line(start, end) => out.thick_segment(start, end, width, md),
                Ink::Slot(at, size, orientation) => out.thick_oval(at, size, geom_angle(orientation), width, md),
            }
        }
        out.set_current_line_width(USE_DEFAULT_LINE_WIDTH, None);
    }

    fn plot_table_borders(&mut self, table: &Table, footprint: Option<usize>) {
        if !self.layer_mask.contains(table.layer) {
            return;
        }
        let board = self.board;
        let mut gbr_metadata = GbrMetadata::default();
        if let Some(index) = footprint {
            gbr_metadata.set_cmp_reference(board.footprints[index].reference());
            gbr_metadata.set_net_attrib_type(GBR_NETINFO_CMP);
        }
        let md = metadata(self.format, &gbr_metadata);
        let settings = self.out.p().render_settings().clone();
        let out = &mut *self.out;
        for (a, b, line) in draw_borders(board, table) {
            let width = line.width;
            if matches!(line.style, LineStyle::Default | LineStyle::Solid) {
                out.p().thick_segment(a, b, width, md);
            } else {
                let segment = GeomShape::Segment(ShapeSegment::new(a, b, 0));
                stroke(&segment, line.style, width, &settings, &mut |p, q| out.p().thick_segment(p, q, width, md));
            }
        }
    }
}
