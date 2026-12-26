// Port of KiCad 10.0.8 pcbnew/generators/pcb_tuning_pattern.cpp (GetProperties, SetProperties) and pcbnew/router/pns_meander.cpp (MEANDER_SETTINGS), with parseGENERATOR from pcbnew/pcb_io/kicad_sexpr/pcb_io_kicad_sexpr_parser.cpp and format( const PCB_GENERATOR* ) of pcb_io_kicad_sexpr.cpp.

use std::collections::{BTreeMap, HashMap};

use crate::geom::V2;
use crate::geom::point_shapes::PointShapes;
use crate::kiid::Kiid;

use super::layer::{Lset, PcbLayerId, F_CU};
use super::lexer::{Lexer, Result, Tok};
use super::out::{quote, xy, Out};
use super::parser::Parser;
use super::polyline::LineChain;
use super::sort::stable_sort_by_less;
use super::track::{BoardTrack, Via};
use super::via_stack::ViaStack;
use super::via_stitch::{StitchLayout, ViaStitch};
use super::units::{format_g, ki_round, mm_to_iu, IU_PER_MM};

pub const LENGTH_UNCONSTRAINED: i64 = 1_000_000 * 1_000_000;
pub const DEFAULT_LENGTH_TOLERANCE: i64 = 100_000;
pub const DELAY_UNCONSTRAINED: i64 = 1_000_000 * 1_000_000;
pub const DEFAULT_DELAY_TOLERANCE: i64 = 100_000;
pub const SKEW_UNCONSTRAINED: i32 = i32::MAX;

#[derive(Debug, Clone, PartialEq)]
pub struct Generator {
    pub uuid: Kiid,
    pub locked: bool,
    pub layer: PcbLayerId,
    pub name: String,
    pub members: Vec<Kiid>,
    pub update_order: i32,
    pub pattern: TuningPattern,
    pub stitch: Option<Box<ViaStitch>>,
    pub stack: Option<Box<ViaStack>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TuningMode {
    Single,
    DiffPair,
    DiffPairSkew,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MeanderSide {
    Default,
    Left,
    Right,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TuningStatus {
    TooLong,
    TooShort,
    Tuned,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MinOptMax<T> {
    pub min: T,
    pub opt: T,
    pub max: T,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TuningPattern {
    pub origin: V2,
    pub end: V2,
    pub tuning_mode: TuningMode,
    pub initial_side: MeanderSide,
    pub status: TuningStatus,
    pub is_time_domain: bool,
    pub corner_radius_percent: i32,
    pub single_sided: bool,
    pub rounded: bool,
    pub max_amplitude: i32,
    pub min_amplitude: i32,
    pub spacing: i32,
    pub target_length: MinOptMax<i64>,
    pub target_delay: MinOptMax<i64>,
    pub target_skew: MinOptMax<i32>,
    pub target_skew_delay: MinOptMax<i32>,
    pub track_width: i32,
    pub diff_pair_gap: i32,
    pub tuning_length: i64,
    pub last_net_name: String,
    pub override_custom_rules: bool,
    pub base_line: Option<LineChain>,
    pub base_line_coupled: Option<LineChain>,
}

pub fn target(opt: i64, unconstrained: i64, tolerance: i64) -> MinOptMax<i64> {
    if opt == unconstrained {
        MinOptMax { min: 0, opt, max: opt }
    } else {
        MinOptMax { min: opt - tolerance, opt, max: opt + tolerance }
    }
}

pub fn skew_target(opt: i32) -> MinOptMax<i32> {
    if opt == SKEW_UNCONSTRAINED {
        MinOptMax { min: 0, opt, max: opt }
    } else {
        let tolerance = DEFAULT_LENGTH_TOLERANCE as i32;
        MinOptMax { min: opt.wrapping_sub(tolerance), opt, max: opt.wrapping_add(tolerance) }
    }
}

impl Default for TuningPattern {
    fn default() -> TuningPattern {
        TuningPattern {
            origin: V2::default(),
            end: V2 { x: mm_to_iu(10.0), y: 0 },
            tuning_mode: TuningMode::Single,
            initial_side: MeanderSide::Left,
            status: TuningStatus::Tuned,
            is_time_domain: false,
            corner_radius_percent: 80,
            single_sided: false,
            rounded: true,
            max_amplitude: 1_000_000,
            min_amplitude: 200_000,
            spacing: 600_000,
            target_length: target(LENGTH_UNCONSTRAINED, LENGTH_UNCONSTRAINED, DEFAULT_LENGTH_TOLERANCE),
            target_delay: target(DELAY_UNCONSTRAINED, DELAY_UNCONSTRAINED, DEFAULT_DELAY_TOLERANCE),
            target_skew: skew_target(0),
            target_skew_delay: skew_target(0),
            track_width: 0,
            diff_pair_gap: 0,
            tuning_length: 0,
            last_net_name: String::new(),
            override_custom_rules: false,
            base_line: None,
            base_line_coupled: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
enum Property {
    Bool(bool),
    Number(f64),
    Text(String),
    Point(V2),
    Chain(LineChain),
    Cells(Vec<V2>),
}

struct Properties(BTreeMap<String, Property>);

impl Properties {
    fn text(&self, key: &str) -> Option<&str> {
        match self.0.get(key) {
            Some(Property::Text(value)) => Some(value),
            _ => None,
        }
    }

    fn bool_to(&self, key: &str, var: &mut bool) {
        if let Some(Property::Bool(value)) = self.0.get(key) {
            *var = *value;
        }
    }

    fn point_to(&self, key: &str, var: &mut V2) {
        if let Some(Property::Point(value)) = self.0.get(key) {
            *var = *value;
        }
    }

    fn chain(&self, key: &str) -> Option<LineChain> {
        match self.0.get(key) {
            Some(Property::Chain(value)) => Some(value.clone()),
            _ => None,
        }
    }

    fn copper_layer(&self, key: &str) -> Option<PcbLayerId> {
        self.text(key).and_then(PcbLayerId::name_to_layer).filter(|layer| layer.is_copper())
    }

    fn iu(&self, key: &str) -> Option<f64> {
        match self.0.get(key) {
            Some(Property::Number(value)) => Some(value * IU_PER_MM),
            _ => None,
        }
    }

    fn iu_to_i32(&self, key: &str, var: &mut i32) -> bool {
        self.iu(key).map(|value| *var = value as i32).is_some()
    }

    fn iu_to_i64(&self, key: &str, var: &mut i64) -> bool {
        self.iu(key).map(|value| *var = value as i64).is_some()
    }
}

impl TuningPattern {
    fn from_properties(props: &Properties) -> TuningPattern {
        let mut pattern = TuningPattern::default();
        props.point_to("origin", &mut pattern.origin);
        pattern.tuning_mode = match props.text("tuning_mode").unwrap_or("") {
            "diff_pair" => TuningMode::DiffPair,
            "diff_pair_skew" => TuningMode::DiffPairSkew,
            _ => TuningMode::Single,
        };
        pattern.initial_side = match props.text("initial_side").unwrap_or("") {
            "left" => MeanderSide::Left,
            "right" => MeanderSide::Right,
            _ => MeanderSide::Default,
        };
        pattern.status = match props.text("last_status").unwrap_or("") {
            "too_long" => TuningStatus::TooLong,
            "too_short" => TuningStatus::TooShort,
            _ => TuningStatus::Tuned,
        };
        props.bool_to("is_time_domain", &mut pattern.is_time_domain);
        props.point_to("end", &mut pattern.end);
        if let Some(Property::Number(value)) = props.0.get("corner_radius_percent") {
            pattern.corner_radius_percent = ki_round(*value);
        }
        props.bool_to("single_sided", &mut pattern.single_sided);
        let mut rounded = false;
        props.bool_to("rounded", &mut rounded);
        pattern.rounded = rounded;

        let mut val: i64 = 0;
        props.iu_to_i64("target_length", &mut val);
        pattern.target_length = target(val, LENGTH_UNCONSTRAINED, DEFAULT_LENGTH_TOLERANCE);
        if props.iu_to_i64("target_length_min", &mut val) {
            pattern.target_length.min = val;
        }
        if props.iu_to_i64("target_length_max", &mut val) {
            pattern.target_length.max = val;
        }
        props.iu_to_i64("target_delay", &mut val);
        pattern.target_delay = target(val, DELAY_UNCONSTRAINED, DEFAULT_DELAY_TOLERANCE);
        if props.iu_to_i64("target_delay_min", &mut val) {
            pattern.target_delay.min = val;
        }
        if props.iu_to_i64("target_delay_max", &mut val) {
            pattern.target_delay.max = val;
        }

        let mut int_val: i32 = 0;
        props.iu_to_i32("target_skew", &mut int_val);
        pattern.target_skew = skew_target(int_val);
        if props.iu_to_i32("target_skew_min", &mut int_val) {
            pattern.target_skew.min = int_val;
        }
        if props.iu_to_i32("target_skew_max", &mut int_val) {
            pattern.target_skew.max = int_val;
        }

        props.iu_to_i32("max_amplitude", &mut pattern.max_amplitude);
        props.iu_to_i32("min_amplitude", &mut pattern.min_amplitude);
        props.iu_to_i32("min_spacing", &mut pattern.spacing);
        props.iu_to_i32("last_track_width", &mut pattern.track_width);
        props.iu_to_i32("last_diff_pair_gap", &mut pattern.diff_pair_gap);
        props.iu_to_i64("last_tuning_length", &mut pattern.tuning_length);
        props.bool_to("override_custom_rules", &mut pattern.override_custom_rules);
        if let Some(name) = props.text("last_netname") {
            pattern.last_net_name = name.to_string();
        }
        pattern.base_line = props.chain("base_line").or(pattern.base_line);
        pattern.base_line_coupled = props.chain("base_line_coupled").or(pattern.base_line_coupled);
        pattern
    }

    fn properties(&self) -> Vec<(&'static str, Property)> {
        let mm = |value: f64| Property::Number(value / IU_PER_MM);
        let text = |value: &str| Property::Text(value.to_string());
        let mut props = vec![
            ("origin", Property::Point(self.origin)),
            (
                "tuning_mode",
                text(match self.tuning_mode {
                    TuningMode::Single => "single",
                    TuningMode::DiffPair => "diff_pair",
                    TuningMode::DiffPairSkew => "diff_pair_skew",
                }),
            ),
            (
                "initial_side",
                text(match self.initial_side {
                    MeanderSide::Default => "default",
                    MeanderSide::Left => "left",
                    MeanderSide::Right => "right",
                }),
            ),
            (
                "last_status",
                text(match self.status {
                    TuningStatus::TooLong => "too_long",
                    TuningStatus::TooShort => "too_short",
                    TuningStatus::Tuned => "tuned",
                }),
            ),
            ("is_time_domain", Property::Bool(self.is_time_domain)),
            ("end", Property::Point(self.end)),
            ("corner_radius_percent", Property::Number(f64::from(self.corner_radius_percent))),
            ("single_sided", Property::Bool(self.single_sided)),
            ("rounded", Property::Bool(self.rounded)),
            ("max_amplitude", mm(f64::from(self.max_amplitude))),
            ("min_amplitude", mm(f64::from(self.min_amplitude))),
            ("min_spacing", mm(f64::from(self.spacing))),
            ("target_length_min", mm(self.target_length.min as f64)),
            ("target_length", mm(self.target_length.opt as f64)),
            ("target_length_max", mm(self.target_length.max as f64)),
            ("target_delay_min", mm(self.target_delay.min as f64)),
            ("target_delay", mm(self.target_delay.opt as f64)),
            ("target_delay_max", mm(self.target_delay.max as f64)),
            ("target_skew_min", mm(f64::from(self.target_skew.min))),
            ("target_skew", mm(f64::from(self.target_skew.opt))),
            ("target_skew_max", mm(f64::from(self.target_skew.max))),
            ("last_track_width", mm(f64::from(self.track_width))),
            ("last_diff_pair_gap", mm(f64::from(self.diff_pair_gap))),
            ("last_tuning_length", mm(self.tuning_length as f64)),
            ("last_netname", text(&self.last_net_name)),
            ("override_custom_rules", Property::Bool(self.override_custom_rules)),
        ];
        if let Some(chain) = &self.base_line {
            props.push(("base_line", Property::Chain(chain.clone())));
        }
        if let Some(chain) = &self.base_line_coupled {
            props.push(("base_line_coupled", Property::Chain(chain.clone())));
        }
        props.sort_by(|a, b| a.0.cmp(b.0));
        props
    }
}

impl ViaStitch {
    fn from_properties(props: &Properties, via: Via) -> ViaStitch {
        let number = |key: &str| if let Some(Property::Number(value)) = props.0.get(key) { *value } else { 0.0 };
        let name = |key: &str| props.text(key).unwrap_or_default().to_owned();
        let (mut pitch, mut origin_offset) = (0, V2::default());
        props.iu_to_i32("pitch", &mut pitch);
        props.iu_to_i32("origin_offset_x", &mut origin_offset.x);
        props.iu_to_i32("origin_offset_y", &mut origin_offset.y);
        let cells = if let Some(Property::Cells(cells)) = props.0.get("excluded_grid_cells") { cells.iter().copied().collect() } else { Default::default() };
        ViaStitch {
            outline: LineChain { closed: true, ..props.chain("outline").unwrap_or_default() },
            pitch,
            layout: StitchLayout::ALL.get(number("layout") as usize).copied().unwrap_or_default(),
            guards: number("mode") == 1.0,
            seed: number("seed") as i32 as u32,
            origin_offset,
            net_name: name("net_name"),
            guarded_net_name: name("guarded_net_name"),
            excluded_cells: cells,
            excluded_positions: props.chain("excluded_positions").unwrap_or_default().points.into_iter().collect(),
            via: Via { is_free: true, ..via },
        }
    }

    fn properties(&self, origin: V2) -> Vec<(&'static str, Property)> {
        let mm = |value: i32| Property::Number(f64::from(value) / IU_PER_MM);
        let chain = |points: Vec<V2>| Property::Chain(LineChain { shapes: PointShapes::plain(points.len()), points, ..LineChain::default() });
        let mut props = Vec::new();
        if !self.excluded_cells.is_empty() {
            props.push(("excluded_grid_cells", Property::Cells(self.excluded_cells.iter().copied().collect())));
        }
        if !self.excluded_positions.is_empty() {
            props.push(("excluded_positions", chain(self.excluded_positions.iter().copied().collect())));
        }
        if !self.guarded_net_name.is_empty() {
            props.push(("guarded_net_name", Property::Text(self.guarded_net_name.clone())));
        }
        props.push(("layout", Property::Number(f64::from(self.layout as i32))));
        props.push(("mode", Property::Number(f64::from(self.guards as i32))));
        if !self.net_name.is_empty() {
            props.push(("net_name", Property::Text(self.net_name.clone())));
        }
        props.push(("origin", Property::Point(origin)));
        props.push(("origin_offset_x", mm(self.origin_offset.x)));
        props.push(("origin_offset_y", mm(self.origin_offset.y)));
        if !self.outline.points.is_empty() {
            props.push(("outline", Property::Chain(self.outline.clone())));
        }
        props.push(("pitch", mm(self.pitch)));
        props.push(("seed", Property::Number(f64::from(self.seed as i32))));
        props
    }
}

impl ViaStack {
    fn from_properties(props: &Properties) -> ViaStack {
        let mut stack = ViaStack { staggered: props.text("style") == Some("staggered"), ..ViaStack::default() };
        stack.end = props.copper_layer("end_layer").unwrap_or(stack.end);
        props.iu_to_i32("pitch", &mut stack.pitch);
        props.iu_to_i32("via_size", &mut stack.size);
        props.iu_to_i32("via_drill", &mut stack.drill);
        props.bool_to("filled", &mut stack.filled);
        props.bool_to("capped", &mut stack.capped);
        props.bool_to("use_netclass", &mut stack.use_netclass);
        stack.preset = props.text("preset").unwrap_or_default().to_owned();
        stack.hops = props.chain("hops");
        stack
    }

    fn properties(&self, start: PcbLayerId, origin: V2) -> Vec<(&'static str, Property)> {
        let mm = |value: i32| Property::Number(f64::from(value) / IU_PER_MM);
        let mut props = vec![("capped", Property::Bool(self.capped)), ("end_layer", Property::Text(self.end.name().to_string())), ("filled", Property::Bool(self.filled))];
        props.extend(self.hops.clone().map(|hops| ("hops", Property::Chain(hops))));
        props.extend([
            ("origin", Property::Point(origin)),
            ("pitch", mm(self.pitch)),
            ("preset", Property::Text(self.preset.clone())),
            ("start_layer", Property::Text(start.name().to_string())),
            ("style", Property::Text(if self.staggered { "staggered" } else { "stacked" }.to_string())),
            ("use_netclass", Property::Bool(self.use_netclass)),
            ("via_drill", mm(self.drill)),
            ("via_size", mm(self.size)),
        ]);
        props
    }
}

impl Generator {
    fn kinds(&self) -> (&'static str, &'static str) {
        match (&self.stitch, &self.stack) {
            (Some(_), _) => ("via_stitch", "Via Stitching"),
            (_, Some(_)) => ("via_stack", "Microvia Stack"),
            _ => ("tuning_pattern", "Tuning Pattern"),
        }
    }

    pub fn is_pattern(&self) -> bool {
        self.stitch.is_none() && self.stack.is_none()
    }

    pub fn chains(&mut self) -> impl Iterator<Item = &mut LineChain> {
        self.stitch.iter_mut().map(|stitch| &mut stitch.outline).chain(self.stack.iter_mut().filter_map(|stack| stack.hops.as_mut()))
    }

    pub fn kind(&self) -> &'static str {
        self.kinds().1
    }

    pub fn position(&self) -> V2 {
        self.stitch.as_ref().and_then(|stitch| stitch.outline.points.first().copied()).unwrap_or(self.pattern.origin)
    }

    pub fn layer_set(&self, items: &HashMap<Kiid, Lset>) -> Lset {
        self.members.iter().filter_map(|member| items.get(member)).fold(Lset::of(&[self.layer]), |set, layers| set.or(*layers))
    }
}

impl Parser<'_> {
    pub fn parse_generator(&mut self) -> Result<Option<Generator>> {
        self.need_left()?;
        self.next()?;
        if !self.is("uuid") && !self.is("id") {
            return Err(self.lx.expecting("uuid"));
        }
        let uuid = self.parse_uuid()?;
        let (mut generator_type, mut locked, mut layer, mut members) = (String::new(), false, F_CU, Vec::new());
        let mut props = BTreeMap::new();
        let mut via = Via::new();
        while self.next_list()? {
            let key = self.text();
            match key.as_str() {
                "type" => {
                    self.need_symbol()?;
                    generator_type = self.text();
                    self.need_right()?;
                }
                "name" => {
                    self.need_symbol()?;
                    self.need_right()?;
                }
                "locked" => {
                    self.next()?;
                    locked = self.is("yes");
                    self.need_right()?;
                }
                "layer" => layer = self.closing(Self::parse_board_item_layer)?,
                "members" => {
                    while self.next()? != Tok::Right {
                        members.push(self.cur_str_to_kiid());
                    }
                }
                "templates" => {
                    while self.next_list()? {
                        while self.next_list()? {
                            if self.is("via") { via = self.parse_via()? } else { self.skip_current()? }
                        }
                    }
                }
                _ => {
                    let value = self.parse_generator_property()?;
                    props.entry(key).or_insert(value);
                }
            }
        }
        if generator_type == "tuning_pattern" && members.is_empty() {
            return Ok(None);
        }
        let props = Properties(props);
        let stitch = (generator_type == "via_stitch").then(|| Box::new(ViaStitch::from_properties(&props, via)));
        let stack = (generator_type == "via_stack").then(|| Box::new(ViaStack::from_properties(&props)));
        if stack.is_some() {
            layer = props.copper_layer("start_layer").unwrap_or(F_CU);
        }
        if generator_type != "tuning_pattern" && stitch.is_none() && stack.is_none() {
            return Err(self.lx.error(format!("Cannot create generated object of type '{generator_type}'")));
        }
        let pattern = TuningPattern::from_properties(&props);
        let mut generator = Generator { uuid, locked, layer, name: String::new(), members, update_order: 0, pattern, stitch, stack };
        generator.name = generator.kind().to_string();
        Ok(Some(generator))
    }

    fn need_symbol(&mut self) -> Result<()> {
        if !Lexer::is_symbol(self.next()?) {
            return Err(self.lx.expecting("a symbol"));
        }
        Ok(())
    }

    fn parse_generator_property(&mut self) -> Result<Property> {
        let tok = self.next()?;
        let value = match tok {
            Tok::String => Property::Text(self.text()),
            Tok::Number => Property::Number(self.lx.parse_double_cur()?),
            Tok::Left => {
                self.need_symbol()?;
                if self.is("xy") {
                    let point = self.closing(Self::parse_xy_values)?;
                    Property::Point(point)
                } else if self.is("pts") {
                    let mut chain = LineChain::default();
                    while self.next()? != Tok::Right {
                        self.parse_outline_points(&mut chain)?;
                    }
                    Property::Chain(chain)
                } else if self.is("cells") {
                    let mut cells = Vec::new();
                    while self.next_list()? {
                        let mut index = || -> Result<i32> {
                            self.next()?;
                            Ok(self.lx.parse_double_cur()? as i32)
                        };
                        cells.push(V2 { x: index()?, y: index()? });
                        self.need_right()?;
                    }
                    Property::Cells(cells)
                } else {
                    return Err(self.lx.expecting("xy, pts or cells"));
                }
            }
            _ if self.is("yes") => Property::Bool(true),
            _ if self.is("no") => Property::Bool(false),
            _ => return Err(self.lx.expecting("a number, symbol, string or (")),
        };
        self.need_right()?;
        Ok(value)
    }
}

fn ptr_cmp_generators(a: &(&Generator, Lset), b: &(&Generator, Lset)) -> bool {
    if a.1 != b.1 {
        return a.1.seq().lt(b.1.seq());
    }
    a.0.uuid < b.0.uuid
}

impl Out<'_> {
    pub fn format_generators(&mut self, generators: &[Generator], items: &HashMap<Kiid, Lset>) {
        let mut sorted: Vec<(&Generator, Lset)> = generators.iter().map(|g| (g, g.layer_set(items))).collect();
        stable_sort_by_less(&mut sorted, &ptr_cmp_generators);
        for (generator, _) in sorted {
            self.format_generator(generator);
        }
    }

    fn format_generator(&mut self, generator: &Generator) {
        if generator.members.is_empty() && generator.is_pattern() {
            return;
        }
        self.print("(generated");
        self.format_uuid(&generator.uuid);
        self.print(&format!("(type {}) (name {}) (layer {})", generator.kinds().0, quote(&generator.name), quote(&generator.layer.name())));
        if generator.locked || self.group_locked.contains(&generator.uuid) {
            self.format_bool("locked", true);
        }
        let origin = generator.pattern.origin;
        let properties = match (&generator.stitch, &generator.stack) {
            (Some(stitch), _) => stitch.properties(origin),
            (_, Some(stack)) => stack.properties(generator.layer, origin),
            _ => generator.pattern.properties(),
        };
        for (key, value) in properties {
            match value {
                Property::Number(number) => self.print(&format!("({key} {})", format_g(number, 10))),
                Property::Bool(flag) => self.format_bool(key, flag),
                Property::Point(point) => self.print(&format!("({key} (xy {}))", xy(point))),
                Property::Chain(chain) => {
                    self.print(&format!("({key} "));
                    self.format_poly_pts(&chain, None);
                    self.print(")");
                }
                Property::Cells(cells) => {
                    self.print(&format!("({key} (cells"));
                    cells.iter().for_each(|cell| self.print(&format!("(ij {} {})", cell.x, cell.y)));
                    self.print("))");
                }
                Property::Text(text) => self.print(&format!("({key} {})", quote(&text))),
            }
        }
        if let Some(stitch) = &generator.stitch {
            self.print("(templates (template (name \"via\")");
            self.format_track(&BoardTrack::Via(stitch.via.clone()), &[]);
            self.print("))");
        }
        let mut ids: Vec<String> = generator.members.iter().map(Kiid::to_string).collect();
        ids.sort();
        self.print("(members");
        for id in &ids {
            self.print(&format!(" {}", quote(id)));
        }
        self.print("))");
    }
}
