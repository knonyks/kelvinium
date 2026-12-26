// Port of KiCad 11.0.0-rc1 pcbnew/drill/{drill_symbol_profile,drill_symbol_assigner,drill_chart_model,drill_enumerator}.cpp, with parseDrillSymbolProfile and formatDrillSymbolProfile.

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::fmt::Write as _;
use std::path::Path;

use super::board::Board;
use super::export::gendrill_writer_base::{is_covered, is_plugged, is_tented, DrillKind, DrillSpan, GendrillWriterBase, HoleAttribute, HoleInfo, HoleParent};
use super::export::BoardFile;
use super::layer::*;
use super::lexer::{Result, Tok};
use super::out::{iu, quote, Out};
use super::padstack::PostMachiningMode;
use super::parser::Parser;
use super::setup::Stackup;
use super::track::is_copper_layer_lower_than;
use super::units::mm_to_iu;

const CURATED_SHAPES: [u32; 12] = [0, 1, 2, 3, 4, 5, 6, 8, 9, 10, 12, 16];
const LETTER_COUNT: usize = 26 * 27;

macro_rules! tokens {
    ($name:ident { $($variant:ident = $token:literal),* $(,)? }) => {
        #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
        pub enum $name {
            $($variant),*
        }

        impl $name {
            pub const ALL: &[$name] = &[$($name::$variant),*];

            pub fn token(self) -> &'static str {
                match self {
                    $($name::$variant => $token),*
                }
            }

            pub fn from_token(token: &str) -> Option<$name> {
                Self::ALL.iter().copied().find(|value| value.token() == token)
            }
        }
    };
}
pub(super) use tokens;

tokens!(GroupKey {
    Size = "size",
    Slot = "slot",
    Plating = "plating",
    Span = "span",
    Operation = "operation",
    HoleFunction = "hole_function",
    Protection = "protection",
    PostMachining = "post_machining",
});

tokens!(MarkPolicy { Shapes = "shapes", Letters = "letters", ShapesThenLetters = "shapes_then_letters", SizeText = "size_text" });

#[derive(Debug, Clone, PartialEq)]
pub enum Mark {
    Shape(i32),
    Letter(String),
    SizeText,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Assignment {
    pub mark: Mark,
    pub description: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct DrillSymbolProfile {
    pub name: String,
    pub group_by: BTreeSet<GroupKey>,
    pub policy: MarkPolicy,
    pub size: i32,
    pub width: i32,
    pub freeze: bool,
    pub assignments: BTreeMap<String, Assignment>,
}

impl Default for DrillSymbolProfile {
    fn default() -> DrillSymbolProfile {
        DrillSymbolProfile {
            name: String::new(),
            group_by: [GroupKey::Size, GroupKey::Slot, GroupKey::Plating, GroupKey::Span, GroupKey::Operation, GroupKey::PostMachining].into(),
            policy: MarkPolicy::ShapesThenLetters,
            size: mm_to_iu(1.5),
            width: mm_to_iu(0.15),
            freeze: true,
            assignments: BTreeMap::new(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HoleFilter {
    pub plated: bool,
    pub non_plated: bool,
    pub vias: bool,
    pub slots: bool,
    pub backdrills: bool,
    pub castellated: bool,
}

impl Default for HoleFilter {
    fn default() -> HoleFilter {
        HoleFilter { plated: true, non_plated: true, vias: true, slots: true, backdrills: true, castellated: true }
    }
}

impl HoleFilter {
    fn accepts(&self, hole: &HoleInfo) -> bool {
        let is_via = matches!(hole.hole_attribute, HoleAttribute::ViaThrough | HoleAttribute::ViaBuried);
        (if hole.hole_not_plated { self.non_plated } else { self.plated })
            && (self.slots || hole.hole_shape == 0)
            && (self.backdrills || hole.kind == DrillKind::Primary)
            && (self.castellated || hole.hole_attribute != HoleAttribute::PadCastellated)
            && (self.vias || !is_via)
    }
}

#[derive(Debug, Clone)]
pub struct HoleGroup {
    pub key: String,
    pub first: HoleInfo,
    pub operations: usize,
    pub sites: HashSet<(i32, i32)>,
    pub symbol: Assignment,
}

pub fn curated_shape(index: i32) -> u32 {
    usize::try_from(index).ok().and_then(|index| CURATED_SHAPES.get(index)).copied().unwrap_or(0)
}

fn copper_ordinal(layer: PcbLayerId) -> i32 {
    match layer {
        F_CU => 0,
        B_CU => 31,
        _ => (layer.0 - B_CU.0) / 2,
    }
}

impl DrillSymbolProfile {
    pub fn group_key(&self, hole: &HoleInfo) -> String {
        let machining = |mode: Option<PostMachiningMode>, size: i32, depth: i32, angle: i32| {
            let mode = match mode {
                None => 0,
                Some(PostMachiningMode::Counterbore) => 2,
                Some(PostMachiningMode::Countersink) => 3,
            };
            format!("{mode}:{size}:{depth}:{angle}")
        };
        let mut key = String::from("v1");
        for part in &self.group_by {
            let text = match part {
                GroupKey::Size => format!("|d{}", hole.hole_diameter),
                GroupKey::Slot if hole.hole_shape != 0 => format!("|s{}x{}", hole.hole_size.x, hole.hole_size.y),
                GroupKey::Slot => "|s-".to_owned(),
                GroupKey::Plating => format!("|p{}", i32::from(!hole.hole_not_plated)),
                GroupKey::Span => format!("|L{}-{}", copper_ordinal(hole.hole_top_layer), copper_ordinal(hole.hole_bottom_layer)),
                GroupKey::Operation => format!("|k{}", hole.kind as i32),
                GroupKey::HoleFunction => format!("|a{}", hole.hole_attribute as i32),
                GroupKey::Protection => {
                    let flags = [
                        hole.hole_filled,
                        hole.hole_capped,
                        hole.hole_top_covered,
                        hole.hole_bot_covered,
                        hole.hole_top_plugged,
                        hole.hole_bot_plugged,
                        hole.hole_top_tented,
                        hole.hole_bot_tented,
                    ];
                    flags.iter().fold(String::from("|r"), |text, flag| text + if *flag { "1" } else { "0" })
                }
                GroupKey::PostMachining => format!(
                    "|m{}/{}",
                    machining(hole.front_post_machining, hole.front_post_machining_size, hole.front_post_machining_depth, hole.front_post_machining_angle),
                    machining(hole.back_post_machining, hole.back_post_machining_size, hole.back_post_machining_depth, hole.back_post_machining_angle),
                ),
            };
            key.push_str(&text);
        }
        key
    }

    fn assign(&mut self, groups: &mut [HoleGroup]) {
        let mut shapes = BTreeSet::new();
        let mut letters = BTreeSet::new();
        let frozen = if self.freeze { self.assignments.clone() } else { BTreeMap::new() };
        for assignment in groups.iter().filter_map(|group| frozen.get(&group.key)) {
            match &assignment.mark {
                Mark::Shape(index) => drop(shapes.insert(*index)),
                Mark::Letter(letter) => drop(letters.insert(letter.clone())),
                Mark::SizeText => {}
            }
        }
        for group in groups {
            if let Some(assignment) = frozen.get(&group.key) {
                group.symbol = assignment.clone();
                continue;
            }
            let shape = (0..CURATED_SHAPES.len() as i32).find(|index| !shapes.contains(index));
            let mark = match (self.policy, shape) {
                (MarkPolicy::SizeText, _) => Mark::SizeText,
                (MarkPolicy::Shapes | MarkPolicy::ShapesThenLetters, Some(index)) => Mark::Shape(index),
                (MarkPolicy::Shapes, None) => Mark::Shape(0),
                (MarkPolicy::Letters | MarkPolicy::ShapesThenLetters, _) => Mark::Letter(free_letter(&letters)),
            };
            match &mark {
                Mark::Shape(index) => drop(shapes.insert(*index)),
                Mark::Letter(letter) => drop(letters.insert(letter.clone())),
                Mark::SizeText => {}
            }
            group.symbol = Assignment { mark, description: String::new() };
            self.assignments.insert(group.key.clone(), group.symbol.clone());
        }
    }
}

fn free_letter(used: &BTreeSet<String>) -> String {
    let letter = |index: usize| char::from(b'A' + index as u8);
    (0..LETTER_COUNT)
        .map(|index| if index < 26 { letter(index).to_string() } else { format!("{}{}", letter(index / 26 - 1), letter(index % 26)) })
        .find(|candidate| !used.contains(candidate))
        .unwrap_or_else(|| "?".to_owned())
}

pub fn drill_spans(board: &Board) -> Vec<DrillSpan> {
    GendrillWriterBase::new(board, BoardFile::new(Path::new(""))).get_unique_layer_pairs()
}

pub fn drill_operations(board: &Board) -> Vec<(DrillSpan, Vec<HoleInfo>)> {
    let mut writer = GendrillWriterBase::new(board, BoardFile::new(Path::new("")));
    writer.merge_pth_npth = true;
    let mut found = Vec::new();
    for span in writer.get_unique_layer_pairs() {
        writer.build_holes_list(&span, false);
        let mut holes = std::mem::take(&mut writer.hole_list_buffer);
        holes.sort_by_key(|hole| match hole.item_parent {
            HoleParent::Via(index) => (0, 0, index, hole.kind),
            HoleParent::Pad { footprint, pad } => (1, footprint, pad, hole.kind),
        });
        for hole in &mut holes {
            protect(board, &writer, hole);
        }
        found.push((span, holes));
    }
    found
}

fn protect(board: &Board, writer: &GendrillWriterBase, hole: &mut HoleInfo) {
    let HoleParent::Via(index) = hole.item_parent else { return };
    let padstack = &writer.via(index).padstack;
    let design = &board.design;
    let backdrill = hole.kind != DrillKind::Primary;
    let (top, bottom) = (!backdrill && hole.hole_top_layer == F_CU, !backdrill && hole.hole_bottom_layer == B_CU);
    hole.hole_top_covered = top && padstack.front_covering.map_or(design.cover_vias_front, |_| is_covered(padstack, F_CU));
    hole.hole_bot_covered = bottom && padstack.back_covering.map_or(design.cover_vias_back, |_| is_covered(padstack, B_CU));
    hole.hole_top_plugged = top && padstack.front_plugging.map_or(design.plug_vias_front, |_| is_plugged(padstack, F_CU));
    hole.hole_bot_plugged = bottom && padstack.back_plugging.map_or(design.plug_vias_back, |_| is_plugged(padstack, B_CU));
    hole.hole_top_tented = top && padstack.front_mask.map_or(design.tent_vias_front, |_| is_tented(padstack, F_CU));
    hole.hole_bot_tented = bottom && padstack.back_mask.map_or(design.tent_vias_back, |_| is_tented(padstack, B_CU));
    if backdrill {
        hole.stub_length = Some(drill_depth(&design.stackup, hole.drill_start, hole.drill_end));
    } else {
        hole.hole_filled = padstack.drill.is_filled.unwrap_or(design.fill_vias);
        hole.hole_capped = padstack.drill.is_capped.unwrap_or(design.cap_vias);
    }
}

fn drill_depth(stackup: &Stackup, first: PcbLayerId, second: PcbLayerId) -> i32 {
    let downwards = is_copper_layer_lower_than(second, first);
    let items = stackup.items.iter().filter(|item| item.layer == UNDEFINED_LAYER || item.layer.is_copper());
    let ordered: Vec<_> = if downwards { items.collect() } else { items.rev().collect() };
    let (mut total, mut half) = (0, false);
    for item in ordered {
        for sublayer in &item.sublayers {
            total += if half { sublayer.thickness / 2 } else { sublayer.thickness };
        }
        if half {
            break;
        }
        half = item.layer == second;
    }
    total
}

pub fn hole_groups(board: &Board, profile: &DrillSymbolProfile, filter: HoleFilter) -> Vec<HoleGroup> {
    let mut groups: BTreeMap<String, HoleGroup> = BTreeMap::new();
    for hole in drill_operations(board).into_iter().flat_map(|(_, holes)| holes).filter(|hole| filter.accepts(hole)) {
        let key = profile.group_key(&hole);
        let site = (hole.hole_pos.x, hole.hole_pos.y);
        let group = groups.entry(key).or_insert_with_key(|key| HoleGroup {
            key: key.clone(),
            first: hole,
            operations: 0,
            sites: HashSet::new(),
            symbol: Assignment { mark: Mark::Shape(0), description: String::new() },
        });
        group.operations += 1;
        group.sites.insert(site);
    }
    let mut groups: Vec<HoleGroup> = groups.into_values().collect();
    groups.sort_by_key(|group| (group.first.hole_not_plated, group.first.hole_diameter));
    groups
}

pub fn assigned_groups(board: &Board, profile: &mut DrillSymbolProfile, filter: HoleFilter) -> Vec<HoleGroup> {
    let mut groups = hole_groups(board, profile, filter);
    profile.assign(&mut groups);
    groups
}

impl Parser<'_> {
    pub(super) fn parse_drill_symbol_profile(&mut self) -> Result<DrillSymbolProfile> {
        let mut profile = DrillSymbolProfile { group_by: BTreeSet::new(), ..DrillSymbolProfile::default() };
        while self.next_list()? {
            match self.text().as_str() {
                "name" => profile.name = self.closing(Self::parse_text)?,
                "group_by" => {
                    while self.next()? != Tok::Right {
                        profile.group_by.extend(GroupKey::from_token(&self.text()));
                    }
                }
                "default_marks" => profile.policy = MarkPolicy::from_token(&self.closing(Self::parse_text)?).unwrap_or(profile.policy),
                "size" => profile.size = self.closing(|p| p.parse_board_units("drill symbol size"))?,
                "width" => profile.width = self.closing(|p| p.parse_board_units("drill symbol line width"))?,
                "freeze_assignments" => profile.freeze = self.closing(Self::parse_bool)?,
                "assignment" => {
                    let (key, assignment) = self.parse_drill_assignment()?;
                    if !key.is_empty() {
                        profile.assignments.insert(key, assignment);
                    }
                }
                _ => self.skip_current()?,
            }
        }
        Ok(profile)
    }

    fn parse_drill_assignment(&mut self) -> Result<(String, Assignment)> {
        let mut key = String::new();
        let mut assignment = Assignment { mark: Mark::Shape(0), description: String::new() };
        while self.next_list()? {
            match self.text().as_str() {
                "key" => key = self.closing(Self::parse_text)?,
                "mark" => {
                    assignment.mark = match self.parse_text()?.as_str() {
                        "letter" => Mark::Letter(self.parse_text()?),
                        "size_text" => Mark::SizeText,
                        _ => Mark::Shape(self.parse_int("drill symbol shape")?),
                    };
                    self.need_right()?;
                }
                "descr" => assignment.description = self.closing(Self::parse_text)?,
                _ => self.skip_current()?,
            }
        }
        Ok((key, assignment))
    }
}

impl Out<'_> {
    pub(super) fn format_drill_symbol_profile(&mut self, profile: &DrillSymbolProfile) {
        if !self.kicad11 || *profile == DrillSymbolProfile::default() {
            return;
        }
        let mut text = String::from("(drill_symbol_profile");
        if !profile.name.is_empty() {
            write!(text, "(name {})", quote(&profile.name)).ok();
        }
        text.push_str("(group_by");
        for key in &profile.group_by {
            write!(text, " {}", key.token()).ok();
        }
        write!(text, ")(default_marks {})(size {})(width {})", profile.policy.token(), iu(profile.size), iu(profile.width)).ok();
        self.print(&text);
        self.format_bool("freeze_assignments", profile.freeze);
        for (key, assignment) in &profile.assignments {
            let mark = match &assignment.mark {
                Mark::Shape(index) => format!("shape {index}"),
                Mark::Letter(letter) => format!("letter {}", quote(letter)),
                Mark::SizeText => "size_text".to_owned(),
            };
            let description = if assignment.description.is_empty() { String::new() } else { format!("(descr {})", quote(&assignment.description)) };
            self.print(&format!("(assignment (key {}) (mark {mark}){description})", quote(key)));
        }
        self.print(")");
    }
}
