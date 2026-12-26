// Port of KiCad 11.0.0-rc1 pcbnew/drc/drc_test_provider_via_stack.cpp and
// PCB_VIA::CollectMicroviaColumns of pcbnew/pcb_track.cpp.

use std::collections::{HashMap, HashSet};

use crate::geom::vector2d::V2;
use crate::libeval::drc_rule::{DrcConstraintType, Severity};
use crate::pcb::board::indices;
use crate::properties::ItemRef;

use super::super::board_stackup::board_stackup;
use super::super::expr::item::ItemId;
use super::super::layer::{B_CU, F_CU, PcbLayerId, UNDEFINED_LAYER};
use super::super::pad::PadAttrib;
use super::super::setup::{StackupItem, StackupItemType};
use super::super::track::{BoardTrack, Via, ViaType};
use super::super::via_stack::span;
use super::code::DrcCode;
use super::provider::DrcRun;

pub fn run(run: &mut DrcRun) -> bool {
    if run.board.board.kicad11.is_none() {
        return true;
    }
    check_spans(run);
    if !(run.is_error_limit_exceeded(DrcCode::MicroviaStackNotFilled) && run.is_error_limit_exceeded(DrcCode::MicroviaStackDepth)) {
        for column in microvia_columns(run) {
            check_column(run, &column);
        }
    }
    let ratio = run.engine.has_rules_for_constraint_type(DrcConstraintType::HoleAspectRatio);
    if ratio || !(run.is_error_limit_exceeded(DrcCode::MicroviaCrossesCore) && run.is_error_limit_exceeded(DrcCode::MicroviaSpansDielectrics)) {
        check_construction(run, ratio);
    }
    true
}

fn check_spans(run: &mut DrcRun) {
    let board = run.board.board;
    for (index, generator) in (0..).zip(&board.generators) {
        let Some(stack) = &generator.stack else { continue };
        let hops: Vec<(PcbLayerId, PcbLayerId)> = board
            .tracks
            .iter()
            .filter_map(|track| match track {
                BoardTrack::Via(via) if via.via_type == ViaType::Micro && generator.members.contains(&via.uuid) => Some(via.layer_pair()),
                _ => None,
            })
            .collect();
        let whole = span(board.copper_layer_count, generator.layer, stack.end).is_some_and(|layers| {
            let steps: HashSet<_> = layers.windows(2).map(|pair| (pair[0], pair[1])).flat_map(|(a, b)| [(a, b), (b, a)]).collect();
            hops.len() == layers.len() - 1 && hops.iter().all(|hop| steps.contains(hop)) && hops.iter().collect::<HashSet<_>>().len() == hops.len()
        });
        if !hops.is_empty() && !whole {
            run.report_violation(run.item(DrcCode::MalformedMicroviaStackSpan, &[ItemId::Generator(index)], generator.pattern.origin, generator.layer));
        }
    }
}

fn vias<'a>(run: &DrcRun<'a>) -> Vec<(ItemId, &'a Via)> {
    let board = run.board.board;
    let via = |index| match ItemId::Track(index).view(board) {
        ItemRef::Via(via) => Some((ItemId::Track(index), via)),
        _ => None,
    };
    indices(&board.tracks).filter_map(via).collect()
}

struct Hop {
    item: ItemId,
    pos: V2,
    drill: i32,
    upper: usize,
    lower: usize,
}

fn microvia_columns(run: &DrcRun) -> Vec<Vec<ItemId>> {
    let layers = run.board.board.enabled_layers.cu_stack();
    let ordinal = |layer| layers.iter().position(|&other| other == layer);
    let hops: Vec<Hop> = vias(run)
        .into_iter()
        .filter(|(_, via)| via.via_type == ViaType::Micro)
        .filter_map(|(item, via)| {
            let (top, bottom) = via.layer_pair();
            let (a, b) = (ordinal(top)?, ordinal(bottom)?);
            (a != b).then(|| Hop { item, pos: via.pos, drill: run.via_drill_value(via, item), upper: a.min(b), lower: a.max(b) })
        })
        .collect();
    let cell = hops.iter().map(|hop| hop.drill).max().unwrap_or(1).max(1);
    let cell_of = |hop: &Hop| (hop.pos.x.div_euclid(cell), hop.pos.y.div_euclid(cell));
    let mut by_cell: HashMap<(usize, i32, i32), Vec<usize>> = HashMap::new();
    for (index, hop) in hops.iter().enumerate() {
        let (x, y) = cell_of(hop);
        by_cell.entry((hop.upper, x, y)).or_default().push(index);
    }
    let touches = |a: &Hop, b: &Hop| f64::from(a.pos.x - b.pos.x).hypot(f64::from(a.pos.y - b.pos.y)) <= f64::from(a.drill + b.drill) / 2.0;
    let below: Vec<Option<usize>> = hops
        .iter()
        .map(|hop| {
            let (x, y) = cell_of(hop);
            let near = (-1..=1).flat_map(|dx| (-1..=1).map(move |dy| (hop.lower, x + dx, y + dy)));
            near.filter_map(|key| by_cell.get(&key)).flatten().copied().find(|&other| touches(hop, &hops[other]))
        })
        .collect();
    let carried: HashSet<usize> = below.iter().flatten().copied().collect();
    let (mut columns, mut taken) = (Vec::new(), HashSet::new());
    for top in (0..hops.len()).filter(|index| !carried.contains(index)) {
        let (mut column, mut step, mut lands_on_another) = (Vec::new(), Some(top), false);
        while let Some(index) = step {
            if !taken.insert(index) {
                lands_on_another = true;
                break;
            }
            column.push(hops[index].item);
            step = below[index];
        }
        if column.len() > 1 || lands_on_another {
            columns.push(column);
        }
    }
    columns
}

fn check_column(run: &mut DrcRun, column: &[ItemId]) {
    let board = run.board.board;
    let top = column[0];
    let constraint = run.engine.eval_rules(run.board, DrcConstraintType::MicroviaStackDepth, Some(top), None, top.layer(board));
    if constraint.severity(run.engine) != Severity::Ignore && constraint.value.has_max() && column.len() as i32 > constraint.value.max() && !run.is_error_limit_exceeded(DrcCode::MicroviaStackDepth) {
        let mut violation = run.item(DrcCode::MicroviaStackDepth, &[top], position(run, top), top.layer(board));
        violation.message = format!("Stack is {} hops deep, limit is {}", column.len(), constraint.value.max());
        violation.rule = run.violating_rule(&constraint);
        run.report_violation(violation);
    }
    if run.is_error_limit_exceeded(DrcCode::MicroviaStackNotFilled) {
        return;
    }
    for &item in column {
        let ItemRef::Via(via) = item.view(board) else { continue };
        if !via.padstack.drill.is_filled.unwrap_or(board.design.fill_vias) {
            run.report_violation(run.item(DrcCode::MicroviaStackNotFilled, &[item], via.pos, item.layer(board)));
        }
    }
}

fn position(run: &DrcRun, item: ItemId) -> V2 {
    super::describe::item_position(run.board, item)
}

fn thickness(items: &[StackupItem]) -> i32 {
    let counts = |item: &&StackupItem| matches!(item.item_type, StackupItemType::Copper | StackupItemType::Dielectric);
    items.iter().filter(counts).flat_map(|item| &item.sublayers).map(|sublayer| sublayer.thickness).sum()
}

fn check_construction(run: &mut DrcRun, ratio: bool) {
    let board = run.board.board;
    let stack = board_stackup(board).items;
    for (item, via) in vias(run) {
        let (top, bottom) = via.layer_pair();
        let mut ends = (0..stack.len()).filter(|&index| stack[index].item_type == StackupItemType::Copper && [top, bottom].contains(&stack[index].layer));
        let (Some(first), Some(last)) = (ends.next(), ends.next_back()) else { continue };
        if via.via_type == ViaType::Micro {
            check_dielectrics(run, item, via, &stack[first + 1..last]);
        }
        let drill = run.via_drill_value(via, item);
        if !ratio || drill <= 0 {
            continue;
        }
        let external = |index: usize| matches!(stack[index].layer, F_CU | B_CU);
        let (near, far) = if external(last) && !external(first) { (last, first) } else { (first, last) };
        let mut depth = thickness(&stack[first + 1..last]) + thickness(&stack[near..=near]);
        if via.via_type != ViaType::Micro && external(first) == external(last) {
            depth += thickness(&stack[far..=far]);
        }
        check_ratio(run, item, depth, drill);
    }
    if !ratio {
        return;
    }
    let depth = thickness(&stack);
    for footprint in indices(&board.footprints) {
        for pad in indices(&board.footprint(footprint).pads) {
            let item = ItemId::Pad { footprint, pad };
            let ItemRef::Pad(pad) = item.view(board) else { continue };
            let drill = pad.padstack.drill.size.x.min(pad.padstack.drill.size.y);
            if pad.attribute == PadAttrib::Pth && drill > 0 {
                check_ratio(run, item, depth, drill);
            }
        }
    }
}

fn check_dielectrics(run: &mut DrcRun, item: ItemId, via: &Via, between: &[StackupItem]) {
    let (top, bottom) = via.layer_pair();
    let (top, bottom) = (top.name(), bottom.name());
    let dielectrics: Vec<_> = between.iter().filter(|item| item.item_type == StackupItemType::Dielectric).collect();
    let core = dielectrics.iter().any(|item| item.type_name == "core").then(|| format!("The stackup gives the dielectric between {top} and {bottom} as core"));
    let several = (dielectrics.len() > 1).then(|| format!("The stackup gives {} dielectrics between {top} and {bottom}", dielectrics.len()));
    for (code, message) in [(DrcCode::MicroviaCrossesCore, core), (DrcCode::MicroviaSpansDielectrics, several)] {
        let Some(message) = message.filter(|_| !run.is_error_limit_exceeded(code)) else { continue };
        let mut violation = run.item(code, &[item], via.pos, item.layer(run.board.board));
        violation.message = message;
        run.report_violation(violation);
    }
}

fn check_ratio(run: &mut DrcRun, item: ItemId, depth: i32, drill: i32) {
    if run.is_error_limit_exceeded(DrcCode::HoleAspectRatio) {
        return;
    }
    let constraint = run.engine.eval_rules(run.board, DrcConstraintType::HoleAspectRatio, Some(item), None, UNDEFINED_LAYER);
    if constraint.severity(run.engine) == Severity::Ignore || !constraint.value.has_max() || constraint.value.max() <= 0 {
        return;
    }
    let (ratio, limit) = (f64::from(depth) / f64::from(drill), f64::from(constraint.value.max()) / 1000.0);
    if ratio <= limit {
        return;
    }
    let mut violation = run.item(DrcCode::HoleAspectRatio, &[item], position(run, item), item.layer(run.board.board));
    violation.message = format!("Aspect ratio {ratio:.2} exceeds the {limit:.2} limit");
    violation.rule = run.violating_rule(&constraint);
    run.report_violation(violation);
}
