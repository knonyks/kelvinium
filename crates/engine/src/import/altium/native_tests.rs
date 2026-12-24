use altium_format::Container;

use crate::pcb::track::BoardTrack;
use crate::test_ref::{reference, scratch};

use super::designer::load_board;
use super::native::save;

const BOARD: &str = "qa/data/pcbnew/plugins/altium/eDP_adapter_dvt1_source/eDP_adapter_dvt1.PcbDoc";

fn streams(path: &std::path::Path) -> Vec<(String, Vec<u8>)> {
    let mut c = Container::open(path).unwrap();
    c.streams().into_iter().map(|s| (s.path.clone(), c.read(&s.path).unwrap())).collect()
}

#[test]
fn unchanged_board_saves_the_original_bytes() {
    let source = reference(BOARD);
    let board = load_board(&source, &mut Default::default()).unwrap();
    let out = scratch("altium-native").join("same.PcbDoc");
    save(&board, board.altium.as_ref().unwrap(), &out).unwrap();
    assert_eq!(std::fs::read(&out).unwrap(), std::fs::read(&source).unwrap());
    let mut edited = board.clone();
    edited.drawings.pop();
    assert!(save(&edited, board.altium.as_ref().unwrap(), &out).is_err());
}

#[test]
fn edits_reach_the_file_and_nothing_else_changes() {
    let source = reference(BOARD);
    let mut board = load_board(&source, &mut Default::default()).unwrap();
    let origin = board.altium.clone().unwrap();
    let (moved, gone) = {
        let mut mapped = board.tracks.iter().filter_map(|t| match t {
            BoardTrack::Track(t) if t.mid.is_none() && origin.records.contains_key(&t.uuid) => Some(t.uuid),
            _ => None,
        });
        (mapped.next().unwrap(), mapped.next().unwrap())
    };
    let count = board.tracks.len();
    let tracks = &mut *board.tracks;
    tracks.retain(|t| !matches!(t, BoardTrack::Track(t) if t.uuid == gone));
    let mut added = None;
    for t in tracks.iter_mut() {
        if let BoardTrack::Track(t) = t
            && t.uuid == moved
        {
            t.start.x += 254_000;
            t.end.x += 254_000;
            let mut copy = t.clone();
            copy.uuid = crate::kiid::Kiid::random();
            copy.start.y += 508_000;
            copy.end.y += 508_000;
            added = Some(copy);
        }
    }
    let added = added.unwrap();
    tracks.push(BoardTrack::Track(added.clone()));
    let out = scratch("altium-native").join("edited.PcbDoc");
    save(&board, &origin, &out).unwrap();

    let again = load_board(&out, &mut Default::default()).unwrap();
    assert_eq!(again.tracks.len(), count);
    let has = |want: &crate::pcb::track::Track| {
        again.tracks.iter().any(|t| matches!(t, BoardTrack::Track(t) if t.start == want.start && t.end == want.end && t.width == want.width && t.layer == want.layer && t.net == want.net))
    };
    let moved_now = board.tracks.iter().find_map(|t| match t { BoardTrack::Track(t) if t.uuid == moved => Some(t.clone()), _ => None }).unwrap();
    assert!(has(&moved_now));
    assert!(has(&added));

    let (before, after) = (streams(&source), streams(&out));
    assert_eq!(before.len(), after.len());
    for ((name, a), (_, b)) in before.iter().zip(&after) {
        if !name.starts_with("/Tracks6/") {
            assert_eq!(a, b, "{name}");
        }
    }
}

#[test]
fn a_moved_and_rotated_component_takes_its_pads_along() {
    let source = reference(BOARD);
    let mut board = load_board(&source, &mut Default::default()).unwrap();
    let origin = board.altium.clone().unwrap();
    let id = origin.footprints.iter().map(|(id, _)| *id).find(|id| board.footprints.iter().any(|f| f.uuid == *id && f.pads.len() > 1 && f.layer == crate::pcb::layer::F_CU)).unwrap();
    let edited = {
        let f = &mut **board.footprints.iter_mut().find(|f| f.uuid == id).unwrap();
        crate::core::pcb_item::move_footprint(f, crate::geom::V2::new(1_270_000, -2_540_000));
        assert!(crate::pcb::footprint_rotate::rotate_footprint(f, crate::pcb::trigo::EdaAngle(90.0), 1000));
        f.clone()
    };
    let out = scratch("altium-native").join("moved.PcbDoc");
    save(&board, &origin, &out).unwrap();
    let again = load_board(&out, &mut Default::default()).unwrap();
    let f = again.footprints.iter().find(|f| f.reference() == edited.reference()).unwrap();
    assert!((f.pos - edited.pos).euclidean_norm() <= 13, "{:?} vs {:?}", f.pos, edited.pos);
    assert_eq!(f.pads.len(), edited.pads.len());
    for (a, b) in f.pads.iter().zip(&edited.pads) {
        assert!((a.pos - b.pos).euclidean_norm() <= 13, "pad {}: {:?} vs {:?}", a.number, a.pos, b.pos);
    }
}
