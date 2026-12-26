// Port of KiCad 11.0.0-rc1 pcbnew/board_tables/{generated_table_schema,stackup_table_model,generated_table_refresh}.cpp, pcbnew/drill/drill_chart_template.cpp and pcbnew/pcb_drill_chart.cpp, with parseGeneratedTable and format( const PCB_GENERATED_TABLE* ).

use std::collections::{BTreeMap, HashSet};

use crate::core::pcb_table_board::initial_caps;
use crate::libeval::units::{EdaDataType, EdaUnits, IuScale};
use crate::properties::units::string_from_value;

use super::board::Board;
use super::board_stackup::{board_stackup, layer_distance, synchronize_with_board};
use super::drill_symbols::{assigned_groups, tokens, DrillSymbolProfile, HoleFilter, HoleGroup, Mark};
use super::export::gendrill_writer_base::DrillKind;
use super::item::Drawing;
use super::layer::*;
use super::lexer::Result;
use super::out::{iu, quote, Out};
use super::parser::Parser;
use super::setup::{Stackup, StackupItemType, NOT_SPECIFIED_PRM};
use super::table::Table;
use super::text::HAlign;

mod layout;

const NO_VALUE: &str = "\u{2014}";
const MAX_COLUMN_WIDTH: i32 = 1_000_000_000;
const MAX_TOTAL_WIDTH: i64 = 10_000_000_000;
const MAX_PRECISION: i32 = 6;
const DEFAULT_PRECISION: i32 = 3;
const UNITY_SCALE: IuScale = IuScale::new(1.0);

tokens!(GeneratedKind { DrillChart = "drill_chart", Stackup = "stackup_table" });
tokens!(TableUnits { Mm = "mm", Inch = "inch", Mils = "mils" });
tokens!(ColumnAlign { Left = "left", Center = "center", Right = "right" });

impl ColumnAlign {
    fn h_align(self) -> HAlign {
        match self {
            ColumnAlign::Left => HAlign::Left,
            ColumnAlign::Center => HAlign::Center,
            ColumnAlign::Right => HAlign::Right,
        }
    }
}

struct ColumnDef(&'static str, &'static str, ColumnAlign, bool);

const DRILL_CHART_COLUMNS: &[ColumnDef] = &[
    ColumnDef("symbol", "SYM", ColumnAlign::Center, true),
    ColumnDef("drill_diameter", "DRILL DIA", ColumnAlign::Right, true),
    ColumnDef("slot_size", "SLOT W x L", ColumnAlign::Right, true),
    ColumnDef("plating", "PLATED", ColumnAlign::Center, true),
    ColumnDef("operation_count", "OPS", ColumnAlign::Right, true),
    ColumnDef("site_count", "SITE COUNT", ColumnAlign::Right, false),
    ColumnDef("layer_span", "FROM / TO", ColumnAlign::Center, true),
    ColumnDef("operation", "OPERATION", ColumnAlign::Left, false),
    ColumnDef("protection", "PROTECTION", ColumnAlign::Left, false),
    ColumnDef("backdrill_stub", "BACKDRILL STUB", ColumnAlign::Right, false),
    ColumnDef("aspect_ratio", "ASPECT RATIO", ColumnAlign::Right, false),
    ColumnDef("description", "DESCRIPTION", ColumnAlign::Left, false),
];

const STACKUP_COLUMNS: &[ColumnDef] = &[
    ColumnDef("layer", "Layer Name", ColumnAlign::Left, true),
    ColumnDef("type", "Type", ColumnAlign::Left, true),
    ColumnDef("material", "Material", ColumnAlign::Left, true),
    ColumnDef("thickness", "Thickness", ColumnAlign::Right, true),
    ColumnDef("color", "Color", ColumnAlign::Left, true),
    ColumnDef("epsilon_r", "Epsilon R", ColumnAlign::Right, true),
    ColumnDef("loss_tangent", "Loss Tangent", ColumnAlign::Right, true),
];

#[derive(Debug, Clone, PartialEq)]
pub struct Column {
    pub id: &'static str,
    pub heading: String,
    pub align: ColumnAlign,
    pub width: i32,
    pub visible: bool,
}

impl Column {
    fn new(def: &ColumnDef) -> Column {
        Column { id: def.0, heading: def.1.to_owned(), align: def.2, width: 0, visible: true }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Generated {
    pub kind: GeneratedKind,
    pub columns: Vec<Column>,
    pub units: TableUnits,
    pub precision: i32,
    pub filter: HoleFilter,
    pub totals: bool,
    row_keys: BTreeMap<i32, String>,
    symbol_column: i32,
    row_shapes: BTreeMap<i32, i32>,
}

struct Content {
    rows: Vec<(String, Vec<String>)>,
    shapes: BTreeMap<i32, i32>,
    trailer: Vec<String>,
}

impl GeneratedKind {
    fn schema(self) -> &'static [ColumnDef] {
        match self {
            GeneratedKind::DrillChart => DRILL_CHART_COLUMNS,
            GeneratedKind::Stackup => STACKUP_COLUMNS,
        }
    }
}

impl TableUnits {
    fn length(self, value: i32, precision: i32) -> String {
        let (mm, digits) = (f64::from(value) / 1e6, precision as usize);
        match self {
            TableUnits::Mm => format!("{mm:.digits$} mm"),
            TableUnits::Inch => format!("{:.digits$}\u{2033}", mm / 25.4),
            TableUnits::Mils => format!("{:.digits$} mil", mm / 25.4 * 1000.0),
        }
    }
}

pub fn documentation_layers() -> Lset {
    Lset::user_defined_layers().or(Lset::of(&[DWGS_USER, CMTS_USER, ECO1_USER, ECO2_USER, F_FAB, B_FAB]))
}

impl Generated {
    pub fn new(kind: GeneratedKind) -> Generated {
        Generated {
            kind,
            columns: kind.schema().iter().filter(|def| def.3).map(Column::new).collect(),
            units: TableUnits::Mm,
            precision: DEFAULT_PRECISION,
            filter: HoleFilter::default(),
            totals: true,
            row_keys: BTreeMap::new(),
            symbol_column: -1,
            row_shapes: BTreeMap::new(),
        }
    }

    pub fn shape_cells(&self, columns: usize) -> impl Iterator<Item = (usize, i32)> {
        let column = usize::try_from(self.symbol_column).ok();
        self.row_shapes.iter().filter_map(move |(row, shape)| Some((usize::try_from(*row).ok()? * columns + column?, *shape)))
    }

    pub fn set_precision(&mut self, digits: i32) {
        self.precision = digits.clamp(0, MAX_PRECISION);
    }

    fn shown(&self) -> impl Iterator<Item = &Column> {
        self.columns.iter().filter(|column| column.visible)
    }

    fn validate(&mut self) -> bool {
        let mut seen = HashSet::new();
        self.columns.retain(|column| !column.id.is_empty() && seen.insert(column.id));
        for column in &mut self.columns {
            column.width = column.width.clamp(0, MAX_COLUMN_WIDTH);
        }
        self.shown().next().is_some() && self.columns.iter().map(|column| i64::from(column.width)).sum::<i64>() <= MAX_TOTAL_WIDTH
    }

    fn content(&self, board: &Board, profile: &mut DrillSymbolProfile) -> Content {
        match self.kind {
            GeneratedKind::DrillChart => self.drill_chart(board, profile),
            GeneratedKind::Stackup => Content { rows: self.stackup(board), shapes: BTreeMap::new(), trailer: Vec::new() },
        }
    }

    fn drill_chart(&self, board: &Board, profile: &mut DrillSymbolProfile) -> Content {
        let groups = assigned_groups(board, profile, self.filter);
        let stackup = board_stackup(board);
        let mut shapes = BTreeMap::new();
        for (row, group) in (1..).zip(&groups) {
            if let Mark::Shape(shape) = group.symbol.mark {
                shapes.insert(row, shape);
            }
        }
        let trailer = self.totals.then(|| {
            let sites: HashSet<_> = groups.iter().flat_map(|group| &group.sites).collect();
            format!("{} OPS / {} SITES", groups.iter().map(|group| group.operations).sum::<usize>(), sites.len())
        });
        let rows = groups.iter().map(|group| (group.key.clone(), self.shown().map(|column| self.drill_cell(board, &stackup, group, column.id)).collect())).collect();
        Content { rows, shapes, trailer: trailer.into_iter().collect() }
    }

    fn drill_cell(&self, board: &Board, stackup: &Stackup, group: &HoleGroup, column: &str) -> String {
        let hole = &group.first;
        let length = |value: i32| self.units.length(value, self.precision);
        match column {
            "symbol" => match &group.symbol.mark {
                Mark::Letter(letter) => letter.clone(),
                Mark::SizeText => length(hole.hole_diameter),
                Mark::Shape(_) => String::new(),
            },
            "drill_diameter" => length(hole.hole_diameter),
            "slot_size" if hole.hole_shape != 0 => format!("{} x {}", length(hole.hole_size.x), length(hole.hole_size.y)),
            "plating" => if hole.hole_not_plated { "No" } else { "Yes" }.to_owned(),
            "operation_count" => group.operations.to_string(),
            "site_count" => group.sites.len().to_string(),
            "layer_span" => format!("{} / {}", board.layer_name(hole.hole_top_layer), board.layer_name(hole.hole_bottom_layer)),
            "operation" if hole.kind != DrillKind::Primary => "Backdrill".to_owned(),
            "operation" => if hole.hole_shape != 0 { "Slot" } else { "Drill" }.to_owned(),
            "protection" => {
                let parts = [
                    (hole.hole_filled, "filled"),
                    (hole.hole_capped, "capped"),
                    (hole.hole_top_plugged || hole.hole_bot_plugged, "plugged"),
                    (hole.hole_top_covered || hole.hole_bot_covered, "covered"),
                    (hole.hole_top_tented || hole.hole_bot_tented, "tented"),
                ];
                let text = parts.iter().filter(|part| part.0).map(|part| part.1).collect::<Vec<_>>().join(",");
                if text.is_empty() { NO_VALUE.to_owned() } else { text }
            }
            "backdrill_stub" => hole.stub_length.map_or_else(|| NO_VALUE.to_owned(), length),
            "aspect_ratio" => {
                let depth = layer_distance(stackup, hole.hole_top_layer, hole.hole_bottom_layer);
                if depth > 0 && hole.hole_diameter > 0 { format!("{:.1}:1", f64::from(depth) / f64::from(hole.hole_diameter)) } else { NO_VALUE.to_owned() }
            }
            "description" => group.symbol.description.clone(),
            _ => NO_VALUE.to_owned(),
        }
    }

    fn stackup(&self, board: &Board) -> Vec<(String, Vec<String>)> {
        let unitless = |value: f64| string_from_value(&UNITY_SCALE, EdaUnits::Unscaled, value, false, EdaDataType::Unitless);
        let mut copper_above = UNDEFINED_LAYER;
        let mut rows = Vec::new();
        for item in &synchronize_with_board(board).items {
            if item.item_type == StackupItemType::Copper {
                copper_above = item.layer;
            }
            for (index, prms) in item.sublayers.iter().enumerate() {
                let dielectric = item.item_type == StackupItemType::Dielectric;
                let key = if dielectric { format!("D:{}:{index}", copper_above.standard_name()) } else { format!("L:{}", item.layer.standard_name()) };
                let cells = self.shown().map(|column| match column.id {
                    "layer" if !dielectric => board.layer_name(item.layer),
                    "layer" if item.sublayers.len() < 2 => format!("Dielectric {}", item.dielectric_layer_id),
                    "layer" => format!("Dielectric {} ({}/{})", item.dielectric_layer_id, index + 1, item.sublayers.len()),
                    "type" => initial_caps(&item.type_name),
                    "material" => prms.material.clone(),
                    "thickness" if !item.is_thickness_editable() => NOT_SPECIFIED_PRM.to_owned(),
                    "thickness" => self.units.length(prms.thickness, self.precision),
                    "color" => prms.color.clone(),
                    "epsilon_r" => unitless(prms.epsilon_r),
                    _ => unitless(prms.loss_tangent),
                });
                rows.push((key, cells.collect()));
            }
        }
        rows
    }
}

pub fn refresh_generated_tables(board: &Board) -> Option<(Vec<Table>, DrillSymbolProfile)> {
    let mut profile = board.design.drill_symbols.clone();
    let mut changed = Vec::new();
    for drawing in board.drawings.iter() {
        let Drawing::Table(table) = drawing else { continue };
        let Some(generated) = &table.generated else { continue };
        let content = generated.content(board, &mut profile);
        if table.is_stale(generated, &content) {
            let mut table = Table::clone(table);
            table.rebuild(board, content);
            changed.push(table);
        }
    }
    (!changed.is_empty() || profile != board.design.drill_symbols).then_some((changed, profile))
}

pub fn fill_table(board: &Board, table: &mut Table) {
    let Some(generated) = &table.generated else { return };
    let content = generated.content(board, &mut board.design.drill_symbols.clone());
    table.rebuild(board, content);
}

pub fn refresh_board(board: &mut Board) {
    let Some((tables, profile)) = refresh_generated_tables(board) else { return };
    board.design.drill_symbols = profile;
    for table in tables {
        if let Some(slot) = board.drawings.iter_mut().find(|item| item.uuid() == table.uuid) {
            *slot = Drawing::Table(Box::new(table));
        }
    }
}

impl Parser<'_> {
    pub(super) fn parse_generated_token(&mut self, generated: &mut Generated) -> Result<()> {
        match (self.text().as_str(), generated.kind) {
            ("units", _) => generated.units = TableUnits::from_token(&self.closing(Self::parse_text)?).unwrap_or(generated.units),
            ("precision", _) => generated.precision = self.closing(|p| p.parse_int("generated table precision"))?.clamp(0, MAX_PRECISION),
            ("column", kind) => {
                let column = self.parse_generated_column(kind)?;
                generated.columns.push(column);
            }
            ("row_keys", _) => {
                while self.next_list()? {
                    if self.is("key") {
                        let row = self.parse_int("row key row")?;
                        generated.row_keys.insert(row, self.parse_text()?);
                    }
                    self.need_right()?;
                }
            }
            ("filter", GeneratedKind::DrillChart) => {
                while self.next_list()? {
                    let filter = &mut generated.filter;
                    let flag = match self.text().as_str() {
                        "plated" => &mut filter.plated,
                        "npth" => &mut filter.non_plated,
                        "vias" => &mut filter.vias,
                        "slots" => &mut filter.slots,
                        "backdrill" => &mut filter.backdrills,
                        "castellated" => &mut filter.castellated,
                        _ => {
                            self.skip_current()?;
                            continue;
                        }
                    };
                    *flag = self.closing(Self::parse_bool)?;
                }
            }
            ("totals", GeneratedKind::DrillChart) => generated.totals = self.closing(Self::parse_bool)?,
            ("row_shapes", GeneratedKind::DrillChart) => {
                while self.next_list()? {
                    if self.is("column") {
                        generated.symbol_column = self.parse_int("symbol column")?;
                    } else if self.is("shape") {
                        let row = self.parse_int("row shape row")?;
                        generated.row_shapes.insert(row, self.parse_int("row shape index")?);
                    }
                    self.need_right()?;
                }
            }
            _ => self.skip_current()?,
        }
        Ok(())
    }

    fn parse_generated_column(&mut self, kind: GeneratedKind) -> Result<Column> {
        let mut column = Column { id: "", heading: String::new(), align: ColumnAlign::Left, width: 0, visible: true };
        while self.next_list()? {
            match self.text().as_str() {
                "id" => {
                    let id = self.closing(Self::parse_text)?;
                    if let Some(def) = kind.schema().iter().find(|def| def.0 == id) {
                        column = Column { width: column.width, visible: column.visible, ..Column::new(def) };
                    }
                }
                "name" => column.heading = self.closing(Self::parse_text)?,
                "justify" => column.align = ColumnAlign::from_token(&self.closing(Self::parse_text)?).unwrap_or(column.align),
                "width" => column.width = self.closing(|p| p.parse_board_units("generated table column width"))?,
                "hide" => column.visible = !self.closing(Self::parse_bool)?,
                _ => self.skip_current()?,
            }
        }
        Ok(column)
    }

    pub(super) fn finish_generated(&mut self, mut generated: Generated, table: &Table) -> Result<Generated> {
        if generated.columns.is_empty() {
            generated.columns = Generated::new(generated.kind).columns;
        }
        if table.col_count < 1 || !generated.validate() {
            return Err(self.lx.error(format!("Invalid {}: bad column set", generated.kind.token())));
        }
        if !documentation_layers().contains(table.layer) {
            return Err(self.lx.error(format!("Invalid {}: not on a documentation layer", generated.kind.token())));
        }
        Ok(generated)
    }

    pub(super) fn empty_generated(kind: GeneratedKind) -> Generated {
        Generated { columns: Vec::new(), ..Generated::new(kind) }
    }
}

impl Out<'_> {
    pub(super) fn format_generated(&mut self, generated: &Generated) {
        if generated.units != TableUnits::Mm {
            self.print(&format!("(units {})", generated.units.token()));
        }
        if generated.precision != DEFAULT_PRECISION {
            self.print(&format!("(precision {})", generated.precision));
        }
        for column in &generated.columns {
            let def = generated.kind.schema().iter().find(|def| def.0 == column.id);
            self.print(&format!("(column (id {})", column.id));
            if def.is_none_or(|def| def.1 != column.heading) {
                self.print(&format!("(name {})", quote(&column.heading)));
            }
            if def.is_none_or(|def| def.2 != column.align) {
                self.print(&format!("(justify {})", column.align.token()));
            }
            if column.width > 0 {
                self.print(&format!("(width {})", iu(column.width)));
            }
            if !column.visible {
                self.format_bool("hide", true);
            }
            self.print(")");
        }
        if !generated.row_keys.is_empty() {
            let keys: String = generated.row_keys.iter().map(|(row, key)| format!("(key {row} {})", quote(key))).collect();
            self.print(&format!("(row_keys{keys})"));
        }
        if generated.filter != HoleFilter::default() {
            let filter = generated.filter;
            self.print("(filter");
            for (name, value) in [
                ("plated", filter.plated),
                ("npth", filter.non_plated),
                ("vias", filter.vias),
                ("slots", filter.slots),
                ("backdrill", filter.backdrills),
                ("castellated", filter.castellated),
            ] {
                self.format_bool(name, value);
            }
            self.print(")");
        }
        if !generated.totals {
            self.format_bool("totals", false);
        }
        if generated.symbol_column >= 0 && !generated.row_shapes.is_empty() {
            let shapes: String = generated.row_shapes.iter().map(|(row, shape)| format!("(shape {row} {shape})")).collect();
            self.print(&format!("(row_shapes (column {}){shapes})", generated.symbol_column));
        }
    }
}
