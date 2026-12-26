// Port of KiCad 11.0.0-rc1 pcbnew/pcb_generated_table.cpp and pcbnew/pcb_table.cpp (Autosize, ResizeCells).

use std::collections::{BTreeMap, HashMap, HashSet};

use crate::core::pcb_item::{move_text_box, shape_position};
use crate::core::pcb_text::is_back_layer;
use crate::font::Metrics;
use crate::geom::shape::ARC_LOW_DEF;
use crate::geom::shape_poly_set::ShapePolySet;
use crate::geom::util::ki_round;
use crate::geom::V2;
use crate::kiid::Kiid;
use crate::pcb::board::Board;
use crate::pcb::plot::brditems_text::draw_font;
use crate::pcb::plot::brditems_textbox::{textbox_text, textbox_text_to_poly_set};
use crate::pcb::table::{Table, TableCell};
use crate::pcb::text::{EdaText, VAlign};
use crate::pcb::text_vars::{table_cell_shown_text, table_cell_unwrapped_text};
use crate::pcb::textbox::TextBox;
use crate::pcb::units::mm_to_iu;

use super::{Content, Generated, GeneratedKind};

impl Generated {
    fn is_data_row(&self, row: usize, rows: usize) -> bool {
        if !self.row_keys.is_empty() {
            return self.row_keys.contains_key(&(row as i32));
        }
        let trailer = usize::from(self.kind == GeneratedKind::DrillChart && self.totals);
        row >= 1 && row + trailer < rows
    }

    fn grid(&self, content: &Content) -> Vec<Vec<String>> {
        let columns = self.shown().count();
        let trailer = content.trailer.iter().map(|text| {
            let mut row = vec![String::new(); columns];
            row[0].clone_from(text);
            row
        });
        let heading = self.shown().map(|column| column.heading.clone()).collect();
        std::iter::once(heading).chain(content.rows.iter().map(|row| row.1.clone())).chain(trailer).collect()
    }

    fn style_new(&self, cell: &mut TextBox, heading: bool) {
        if self.kind == GeneratedKind::Stackup {
            cell.text.size = V2::new(mm_to_iu(1.5), mm_to_iu(1.5));
            cell.text.stroke_width = mm_to_iu(if heading { 0.3 } else { 0.2 });
        }
    }
}

impl Table {
    pub(super) fn is_stale(&self, generated: &Generated, content: &Content) -> bool {
        let texts: Vec<String> = generated.grid(content).into_iter().flatten().collect();
        self.col_count as usize != generated.shown().count()
            || !self.cells.iter().map(|cell| &cell.textbox.text.text).eq(texts.iter())
            || !generated.row_keys.iter().eq(row_keys(content).iter())
            || generated.row_shapes != content.shapes
    }

    pub(super) fn rebuild(&mut self, board: &Board, content: Content) {
        let Some(mut generated) = self.generated.take() else { return };
        let grid = generated.grid(&content);
        let (rows, columns) = (grid.len(), generated.shown().count());
        let anchor = self.origin();
        let existing: HashSet<Kiid> = self.cells.iter().map(|cell| cell.textbox.uuid).collect();
        let keys = row_keys(&content);
        self.migrate_rows(board, &generated, rows, columns, &keys, content.rows.len());
        generated.row_keys = keys;
        let aligns: Vec<_> = generated.shown().map(|column| column.align.h_align()).collect();
        for (index, text) in grid.into_iter().flatten().enumerate() {
            let (row, column) = (index / columns, index % columns);
            if !existing.contains(&self.cells[index].textbox.uuid) {
                let donor = (row > 0).then(|| self.nearest_data_cell(&generated, row, column, &existing)).flatten();
                let cell = &mut self.cells[index].textbox;
                match donor {
                    Some(donor) => copy_style(cell, &donor),
                    None => generated.style_new(cell, row == 0),
                }
            }
            let cell = &mut self.cells[index].textbox.text;
            cell.text = text;
            cell.h_align = aligns[column];
            cell.render_cache = None;
        }
        self.col_widths.resize(columns, 0);
        self.row_heights.resize(rows, 0);
        self.widen_to(|table, column| (0..rows).map(|row| table.unwrapped_width(board, row * columns + column)).max().unwrap_or(0));
        self.autosize_generated(board, &generated);
        let authored: Vec<i32> = generated.shown().map(|column| column.width).collect();
        self.widen_to(|_, column| authored[column]);
        let shift = anchor - self.origin();
        for cell in &mut self.cells {
            move_text_box(&mut cell.textbox, shift);
        }
        let symbol_column = generated.shown().position(|column| column.id == "symbol").map_or(-1, |column| column as i32);
        generated.symbol_column = symbol_column;
        generated.row_shapes = content.shapes;
        self.generated = Some(generated);
    }

    fn origin(&self) -> V2 {
        self.cells.first().and_then(|cell| shape_position(&cell.textbox.shape)).unwrap_or_default()
    }

    fn new_cell(&self, board: &Board) -> TableCell {
        let mut textbox = TextBox { layer: self.layer, ..TextBox::default() };
        textbox.shape.end = V2::new(i32::MAX / 2, i32::MAX / 2);
        textbox.text.mirrored = is_back_layer(board, self.layer);
        TableCell { textbox, col_span: 1, row_span: 1 }
    }

    fn migrate_rows(&mut self, board: &Board, generated: &Generated, rows: usize, columns: usize, keys: &BTreeMap<i32, String>, data_rows: usize) {
        let (old_columns, old_rows) = (self.col_count.max(0) as usize, self.row_count());
        let mut source: Vec<Option<usize>> = vec![None; rows];
        let old_data: Vec<usize> = (1..old_rows).filter(|row| generated.is_data_row(*row, old_rows)).collect();
        let positional = generated.row_keys.is_empty();
        if old_rows > 0 && (positional || !old_data.is_empty()) {
            let (first, last) = if positional { (1, old_data.last().copied().unwrap_or(0)) } else { (old_data[0], old_data[old_data.len() - 1]) };
            source[0] = first.checked_sub(1);
            if positional {
                for (row, from) in source[1..=data_rows].iter_mut().zip(first..=last) {
                    *row = Some(from);
                }
            } else {
                let by_key: HashMap<&String, usize> = generated.row_keys.iter().map(|(row, key)| (key, *row as usize)).collect();
                for (row, key) in keys {
                    source[*row as usize] = by_key.get(key).copied().filter(|from| *from < old_rows);
                }
            }
            for (row, from) in source[1 + data_rows..].iter_mut().zip(last + 1..old_rows) {
                *row = Some(from);
            }
        }
        let mut old: Vec<Option<TableCell>> = std::mem::take(&mut self.cells).into_iter().map(Some).collect();
        self.row_heights = source.iter().map(|from| from.map_or(0, |from| self.row_height(from))).collect();
        self.cells = (0..rows * columns)
            .map(|index| {
                let (row, column) = (index / columns, index % columns);
                let carried = source[row].filter(|_| column < old_columns).and_then(|from| old[from * old_columns + column].take());
                carried.unwrap_or_else(|| self.new_cell(board))
            })
            .collect();
        self.col_count = columns as i32;
    }

    fn nearest_data_cell(&self, generated: &Generated, row: usize, column: usize, styled: &HashSet<Kiid>) -> Option<TextBox> {
        let rows = self.row_count();
        let near = (1..rows).flat_map(|distance| [row.checked_sub(distance), Some(row + distance)]).flatten();
        near.filter(|row| *row >= 1 && *row < rows && generated.is_data_row(*row, rows))
            .map(|row| &self.cells[row * self.col_count as usize + column].textbox)
            .find(|cell| styled.contains(&cell.uuid))
            .cloned()
    }

    fn widen_to(&mut self, width: impl Fn(&Table, usize) -> i32) {
        let widths: Vec<i32> = (0..self.col_widths.len()).map(|column| self.col_width(column).max(width(self, column))).collect();
        if widths != self.col_widths {
            self.col_widths = widths;
            self.normalize();
        }
    }

    fn unwrapped_width(&self, board: &Board, index: usize) -> i32 {
        let cell = &self.cells[index].textbox;
        let text = &cell.text;
        let pen = text.effective_pen_width();
        let shown = table_cell_unwrapped_text(board, None, self, index, 0);
        let extents = draw_font(text).string_boundary_limits(&shown, text.size, pen, text.bold, text.italic, &Metrics::DEFAULT);
        extents.x + pen + 2 * (cell.margin_left + cell.margin_right)
    }

    fn upright_glyphs(&self, board: &Board, index: usize) -> (ShapePolySet, V2) {
        let cell = &self.cells[index].textbox;
        let mut glyphs = textbox_text_to_poly_set(board, cell, &table_cell_shown_text(board, None, self, index, 0), ARC_LOW_DEF);
        let anchor = textbox_text(board, cell).base.pos;
        glyphs.rotate(crate::geom::eda_angle::EdaAngle::degrees(-cell.text.angle.0), anchor);
        (glyphs, anchor)
    }

    fn autosize_generated(&mut self, board: &Board, generated: &Generated) {
        let (rows, columns) = (self.row_count(), self.col_count as usize);
        let extents: Vec<V2> = (0..self.cells.len())
            .map(|index| {
                let bbox = self.upright_glyphs(board, index).0.bbox(0);
                V2::new(bbox.width() as i32, bbox.height() as i32)
            })
            .collect();
        for column in 0..columns {
            let width = |row: usize| {
                let cell = &self.cells[row * columns + column].textbox;
                (f64::from(extents[row * columns + column].x) + f64::from(cell.margin_left + cell.margin_right) * 1.5) as i32
            };
            self.col_widths[column] = (0..rows).map(width).max().unwrap_or(0);
        }
        self.normalize();
        let cell_height = |index: usize| {
            let cell = &self.cells[index].textbox;
            extents[index].y + cell.margin_top + cell.margin_bottom
        };
        let fit: Vec<i32> = (0..rows)
            .map(|row| {
                let indices = row * columns..(row + 1) * columns;
                let glyphs = indices.clone().map(cell_height).max().unwrap_or(0);
                let metric = indices.map(|index| self.metric_height(board, index)).max().unwrap_or(0);
                if generated.is_data_row(row, rows) { glyphs.max(metric) } else { glyphs }
            })
            .collect();
        let data: Vec<usize> = (1..rows).filter(|row| generated.is_data_row(*row, rows)).collect();
        let mut counts: BTreeMap<i32, usize> = BTreeMap::new();
        for height in data.iter().map(|row| self.row_height(*row)).filter(|height| *height > 0) {
            *counts.entry(height).or_default() += 1;
        }
        let common = counts.iter().max_by_key(|(height, count)| (**count, **height)).map(|(height, _)| *height);
        let common = common.unwrap_or_else(|| data.iter().map(|row| fit[*row]).max().unwrap_or(0));
        self.row_heights = (0..rows)
            .map(|row| {
                let held = self.row_height(row);
                let height = if held == 0 && data.contains(&row) { common } else { held };
                let least = || (row * columns..(row + 1) * columns).map(|index| self.least_height(board, index)).max().unwrap_or(0);
                if height > 0 && height >= least() { height } else { fit[row] }
            })
            .collect();
        self.normalize();
    }

    fn metric_height(&self, board: &Board, index: usize) -> i32 {
        let cell = &self.cells[index].textbox;
        let text: &EdaText = &cell.text;
        let lines = table_cell_shown_text(board, None, self, index, 0).matches('\n').count() as i32 + 1;
        let interline = ki_round(draw_font(text).interline(f64::from(text.size.y), &Metrics::DEFAULT) * text.line_spacing);
        lines * interline + text.effective_pen_width() + cell.margin_top + cell.margin_bottom
    }

    fn least_height(&self, board: &Board, index: usize) -> i32 {
        let (glyphs, anchor) = self.upright_glyphs(board, index);
        if glyphs.is_empty() {
            return 0;
        }
        let cell = &self.cells[index].textbox;
        let bbox = glyphs.bbox(0);
        let (above, below) = (anchor.y - bbox.top() as i32, bbox.bottom() as i32 - anchor.y);
        match cell.text.v_align {
            VAlign::Top => cell.margin_top + below,
            VAlign::Bottom => cell.margin_bottom + above,
            _ => 2 * above.max(below),
        }
    }
}

fn row_keys(content: &Content) -> BTreeMap<i32, String> {
    (1..).zip(content.rows.iter().map(|row| row.0.clone())).collect()
}

fn copy_style(cell: &mut TextBox, donor: &TextBox) {
    cell.text = EdaText { text: std::mem::take(&mut cell.text.text), pos: cell.text.pos, ..donor.text.clone() };
    cell.knockout = donor.knockout;
    (cell.margin_left, cell.margin_top, cell.margin_right, cell.margin_bottom) = (donor.margin_left, donor.margin_top, donor.margin_right, donor.margin_bottom);
}
