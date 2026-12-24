use crate::geom::V2;
use crate::import::common::wx_log::WxLog;
use crate::sch::screen::{SchItem, Screen};
use crate::test_ref::{reference, scratch};

use super::native_sch::save;
use super::sch_file::load_schematic_file;

const SHEET: &str = "qa/data/pcbnew/plugins/altium/eDP_adapter_dvt1_source/power.SchDoc";

fn load(path: &std::path::Path) -> Screen {
    let dir = scratch("altium-sch-load");
    let loaded = load_schematic_file(path, &dir, "power", &mut WxLog::default()).unwrap();
    (*loaded.schematic.screens[0].screen).clone()
}

#[test]
fn unchanged_sheet_saves_the_original_bytes() {
    let source = reference(SHEET);
    let screen = load(&source);
    let out = scratch("altium-sch").join("same.SchDoc");
    save(&screen, screen.altium.as_ref().unwrap(), &out).unwrap();
    assert_eq!(std::fs::read(&out).unwrap(), std::fs::read(&source).unwrap());
}

#[test]
fn moved_items_land_where_they_were_put() {
    let source = reference(SHEET);
    let mut screen = load(&source);
    let origin = screen.altium.clone().unwrap();
    let delta = V2::new(254_000, -127_000);
    let mapped = |item: &SchItem| origin.records.contains_key(&item.uuid());
    let label = screen.items.iter().position(|i| matches!(i, SchItem::Label(_)) && mapped(i));
    let symbol = screen.items.iter().position(|i| matches!(i, SchItem::Symbol(_)) && mapped(i)).unwrap();
    let junction = screen.items.iter().position(|i| matches!(i, SchItem::Junction(_)) && mapped(i));
    for at in [Some(symbol), label, junction].into_iter().flatten() {
        crate::core::sch_item::move_item(&mut screen.items[at], delta);
    }
    let removed = screen.items.iter().position(|i| matches!(i, SchItem::NoConnect(_)) && mapped(i)).map(|at| screen.items.remove(at));
    let out = scratch("altium-sch").join("moved.SchDoc");
    save(&screen, &origin, &out).unwrap();
    let again = load(&out);
    let position = |item: &SchItem| match item {
        SchItem::Symbol(s) => Some(s.position),
        SchItem::Label(l) => Some(l.text.pos),
        SchItem::Junction(j) => Some(j.position),
        _ => None,
    };
    for at in [Some(symbol), label, junction].into_iter().flatten() {
        let want = position(&screen.items[at]).unwrap();
        let kind = std::mem::discriminant(&screen.items[at]);
        assert!(again.items.iter().any(|i| std::mem::discriminant(i) == kind && position(i) == Some(want)), "{:?} at {want:?}", screen.items[at]);
    }
    if let Some(SchItem::NoConnect(n)) = removed {
        assert!(!again.items.iter().any(|i| matches!(i, SchItem::NoConnect(m) if m.position == n.position)));
    }
    let count = |s: &Screen| s.items.iter().filter(|i| matches!(i, SchItem::Symbol(_))).count();
    assert_eq!(count(&again), count(&screen));
}

#[test]
fn a_moved_wire_keeps_its_bends() {
    let source = reference(SHEET);
    let mut screen = load(&source);
    let origin = screen.altium.clone().unwrap();
    let mut by_record: std::collections::BTreeMap<i32, Vec<usize>> = Default::default();
    for (at, item) in screen.items.iter().enumerate() {
        if let (SchItem::Line(_), Some(&record)) = (item, origin.records.get(&item.uuid())) {
            by_record.entry(record).or_default().push(at);
        }
    }
    let segments = by_record.values().max_by_key(|s| s.len()).unwrap().clone();
    let delta = V2::new(0, 254_000);
    for &at in &segments {
        crate::core::sch_item::move_item(&mut screen.items[at], delta);
    }
    let out = scratch("altium-sch").join("wire.SchDoc");
    save(&screen, &origin, &out).unwrap();
    let again = load(&out);
    for &at in &segments {
        let SchItem::Line(want) = &screen.items[at] else { unreachable!() };
        assert!(again.items.iter().any(|i| matches!(i, SchItem::Line(l) if l.start == want.start && l.end == want.end)), "{want:?}");
    }
}

#[test]
fn an_altium_project_opens_its_documents_natively() {
    let engine = crate::core::Engine::open(&reference("qa/data/pcbnew/plugins/altium/eDP_adapter_dvt1_source/eDP_adapter_dvt1.PrjPcb")).unwrap();
    let design = engine.design();
    assert!(design.board.as_ref().unwrap().1.altium.is_some());
    let native: Vec<_> = design.schematic.as_ref().unwrap().screens.iter().filter(|s| s.screen.altium.is_some()).collect();
    assert!(!native.is_empty());
    assert!(native.iter().all(|s| s.file.extension().unwrap().eq_ignore_ascii_case("schdoc")));
}
