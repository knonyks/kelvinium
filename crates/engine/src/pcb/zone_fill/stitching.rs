// Port of KiCad 11.0.0-rc1 PCB_VIA_STITCH::buildPlacementCells (pcbnew/generators/pcb_via_stitch.cpp).

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::path::Path;

use crate::geom::V2;
use crate::geom::convert_basic_shapes_to_polygon::transform_oval_to_polygon;
use crate::geom::corner_strategy::CornerStrategy;
use crate::geom::shape::ErrorLoc;
use crate::geom::shape_line_chain::ShapeLineChain;
use crate::geom::shape_poly_set::ShapePolySet;
use crate::kiid::Kiid;
use crate::pcb::board::Board;
use crate::pcb::connectivity::ConnectivityData;
use crate::pcb::drc::cache::max_clearance_value;
use crate::libeval::drc_rule::DrcConstraintType;
use crate::pcb::drc::edge_clearance::ALL_BASIC_ITEMS;
use crate::pcb::drc::engine::DrcEngine;
use crate::pcb::drc::geometry::flash_layer;
use crate::pcb::drc::provider::for_each_geometry_item;
use crate::pcb::expr::item::ItemId;
use crate::properties::ItemRef;
use crate::pcb::item::PCB_ZONE_T;
use crate::pcb::layer::{F_CU, Lset, PcbLayerId, UNDEFINED_LAYER};
use crate::pcb::track::{BoardTrack, Via};
use crate::project::project_file::ProjectFile;
use crate::pcb::via_stitch::{StitchLayout, ViaStitch, guard_positions};

use super::memo::Pass;
use super::{FillReport, FillRules, ZoneInfo, expr_board, with_rules_texts, zone_infos};

const APPROXIMATION: i32 = 5_000;
const GUARD_MARGIN: i32 = APPROXIMATION + 2_000;

fn rectangle(bbox: &crate::geom::box2::Box2I) -> ShapePolySet {
    let corners = [V2::new(bbox.x(), bbox.y()), V2::new(bbox.right(), bbox.y()), V2::new(bbox.right(), bbox.bottom()), V2::new(bbox.x(), bbox.bottom())];
    let mut poly = ShapePolySet::new();
    poly.add_outline(&ShapeLineChain::from_points(&corners, true));
    poly
}

fn stitched_copper(stitch: &ViaStitch, zones: &[ZoneInfo<'_>], net: i32, via_layers: Lset) -> ShapePolySet {
    let area = stitch.poly_set();
    let bbox = area.bbox(0);
    let clip = rectangle(&bbox);
    let mut fills: BTreeMap<PcbLayerId, ShapePolySet> = BTreeMap::new();
    for info in zones.iter().filter(|info| !info.zone.is_rule_area && info.zone.net == net && info.bbox.intersects(&bbox)) {
        for layer in info.zone.layers.and(via_layers).seq() {
            let mut copper = if stitch.guards { info.outline().clone_drop_triangulation() } else { info.zone.fill_poly_set(layer) };
            copper.boolean_intersection(&clip);
            if copper.outline_count() > 0 {
                fills.entry(layer).or_default().boolean_add(&copper);
            }
        }
    }
    let mut joined = ShapePolySet::new();
    let mut covered = ShapePolySet::new();
    for fill in fills.values() {
        let mut overlap = fill.clone_drop_triangulation();
        overlap.boolean_intersection(&covered);
        joined.boolean_add(&overlap);
        covered.boolean_add(fill);
    }
    joined.boolean_intersection(&area);
    joined.deflate(stitch.via.width(F_CU) / 2, CornerStrategy::RoundAllCorners, APPROXIMATION);
    joined
}

pub fn stitch_cells(board: &Board, rules: &FillRules, stitch: &ViaStitch, net: i32, members: &[Kiid]) -> BTreeSet<V2> {
    let via_layers = stitch.via.layer_set(board.copper_layer_count, false, false).and(Lset::all_cu_mask(board.copper_layer_count));
    let mut allowed = stitched_copper(stitch, &zone_infos(board), net, via_layers);
    if net == 0 || allowed.outline_count() == 0 {
        return BTreeSet::new();
    }
    let mut board = board.clone();
    board.tracks.push(BoardTrack::Via(Via { net, is_free: true, uuid: Kiid::random(), ..stitch.via.clone() }));
    let probe = ItemId::Track(board.tracks.len() as u32 - 1);
    let connectivity = ConnectivityData::build_keeping_nets(&mut board);
    let expr = expr_board(&board, rules, &connectivity);
    let engine = DrcEngine::with_rules_text(&expr, rules.rules_text, rules.rules_name).0;
    let least = |ty, other, layer| engine.eval_rules(&expr, ty, Some(probe), Some(other), layer).value.min();
    let (radius, drill) = (stitch.via.width(F_CU) / 2, stitch.via.padstack.drill.size.x / 2);
    let same_net = |item: ItemId| match item.view(&board) {
        ItemRef::Track(track) => track.net == net,
        ItemRef::Via(via) => via.net == net,
        ItemRef::Pad(pad) => pad.net == net,
        ItemRef::PcbShape(shape) => shape.net == net,
        _ => false,
    };
    let reach = stitch.poly_set().bbox(0).inflated_by(max_clearance_value(&engine, &expr) + 2 * radius);
    let mine: HashSet<Kiid> = members.iter().copied().collect();
    let skipped = |item: ItemId| item == probe || item.view(&board).uuid().is_some_and(|id| mine.contains(&id)) || !expr.bounding_box(item).intersects(&reach);

    let mut obstacles = ShapePolySet::new();
    let mut holes = HashSet::new();
    let mut add_hole = |item: ItemId, layer: PcbLayerId, obstacles: &mut ShapePolySet| {
        let Some(hole) = expr.effective_hole_shape(item).filter(|hole| hole.width() > 0 && holes.insert(item)) else { return };
        let mut margin = drill + least(DrcConstraintType::HoleToHole, item, UNDEFINED_LAYER);
        if !same_net(item) {
            margin = margin.max(radius + least(DrcConstraintType::HoleClearance, item, layer));
        }
        let seg = hole.get_seg();
        transform_oval_to_polygon(obstacles, seg.a, seg.b, hole.width() + 2 * margin, APPROXIMATION, ErrorLoc::Outside, 0);
    };
    let kinds: Vec<i32> = ALL_BASIC_ITEMS.into_iter().filter(|kind| *kind != PCB_ZONE_T).collect();
    for layer in via_layers.seq() {
        for_each_geometry_item(&expr, &kinds, Lset::of(&[layer]), &mut |item| {
            if skipped(item) {
                return true;
            }
            add_hole(item, layer, &mut obstacles);
            let ours = same_net(item);
            match item.view(&board) {
                ItemRef::Pad(_) if !flash_layer(&expr, item, layer) => return true,
                ItemRef::Pad(_) | ItemRef::Via(_) => {}
                _ if ours => return true,
                _ => {}
            }
            let mut margin = radius + least(DrcConstraintType::Clearance, item, layer);
            if !ours {
                margin = margin.max(drill + least(DrcConstraintType::HoleClearance, item, layer));
            }
            expr.transform_shape_to_polygon(item, &mut obstacles, layer, margin, APPROXIMATION, ErrorLoc::Outside);
            true
        });
    }
    for (footprint, fp) in (0..).zip(board.footprints.iter()) {
        (0..fp.pads.len() as u32).map(|pad| ItemId::Pad { footprint, pad }).filter(|pad| !skipped(*pad)).for_each(|pad| add_hole(pad, F_CU, &mut obstacles));
    }
    obstacles.simplify();

    let clip = rectangle(&reach);
    for info in zone_infos(&board).iter().filter(|info| info.bbox.intersects(&reach)) {
        let layers = info.zone.layers.and(via_layers);
        if info.zone.is_rule_area {
            if info.zone.do_not_allow_vias && layers.any() {
                let mut area = info.outline().clone_drop_triangulation();
                area.boolean_intersection(&clip);
                area.inflate(radius, CornerStrategy::RoundAllCorners, APPROXIMATION, false);
                obstacles.boolean_add(&area);
            }
            continue;
        }
        for layer in layers.seq().into_iter().filter(|_| info.zone.net != net) {
            let mut near = info.zone.fill_poly_set(layer);
            near.boolean_intersection(&clip);
            if near.is_empty() {
                continue;
            }
            let margin = (radius + least(DrcConstraintType::Clearance, info.item, layer)).max(drill + least(DrcConstraintType::HoleClearance, info.item, layer));
            near.inflate(margin, CornerStrategy::RoundAllCorners, APPROXIMATION, false);
            near.boolean_subtract(info.outline());
            obstacles.boolean_add(&near);
        }
    }
    allowed.boolean_subtract(&obstacles);
    if allowed.outline_count() == 0 {
        return BTreeSet::new();
    }
    allowed.build_bbox_caches();
    let area = allowed.bbox(0);
    let fits = |at: V2| allowed.contains(at, -1, 0, true);
    if !stitch.guards {
        return if stitch.layout == StitchLayout::Poisson { stitch.poisson_cells(&area, &fits) } else { stitch.grid_cells(&area, &fits) };
    }

    let Some(guarded_net) = board.nets.iter().position(|name| *name == stitch.guarded_net_name).filter(|net| *net != 0) else { return BTreeSet::new() };
    let within = stitch.poly_set().bbox(0);
    let (mut envelope, mut guarded) = (ShapePolySet::new(), ShapePolySet::new());
    for (index, track) in (0..).zip(&board.tracks).filter(|(_, track)| track.net() == guarded_net as i32) {
        let item = ItemId::Track(index);
        if !expr.bounding_box(item).intersects(&within) {
            continue;
        }
        let layer = if matches!(track, BoardTrack::Via(_)) { F_CU } else { track.layer() };
        let margin = radius + least(DrcConstraintType::Clearance, item, layer) + GUARD_MARGIN;
        expr.transform_shape_to_polygon(item, &mut envelope, layer, margin, APPROXIMATION, ErrorLoc::Outside);
        expr.transform_shape_to_polygon(item, &mut guarded, layer, 0, APPROXIMATION, ErrorLoc::Outside);
    }
    envelope.simplify();
    guarded.simplify();
    guard_positions(&envelope, &guarded, stitch.pitch, &fits).into_iter().collect()
}

#[allow(clippy::too_many_arguments)]
pub fn cells_on_board(board: &Board, path: &Path, project: Option<&ProjectFile>, rules_text: Option<&str>, rules_name: &str, stitch: &ViaStitch, net: i32, members: &[Kiid]) -> BTreeSet<V2> {
    let mut cells = BTreeSet::new();
    with_rules_texts(Pass::Partial, &mut board.clone(), path, project, rules_text, rules_name, |board, rules| {
        cells = stitch_cells(board, rules, stitch, net, members);
        FillReport::done(true, Vec::new())
    });
    cells
}
