use std::path::PathBuf;

use serde_json::json;

use crate::core::{Call, Engine};
use crate::geom::shape_line_chain::ShapeLineChain;
use crate::geom::shape_poly_set::ShapePolySet;
use crate::pcb::layer::PcbLayerId;
use crate::pcb::zone::{ThievingPattern, Zone, ZoneFillMode};

const MAX_DIFFERENCE: f64 = 1e8;

fn source() -> String {
    let file = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/data/kicad11/thieving.kicad_pcb");
    std::fs::read_to_string(file).expect("the reference board").replace('\r', "")
}

fn copper(zone: &Zone, layer: PcbLayerId) -> ShapePolySet {
    let mut all = ShapePolySet::new();
    for chain in &zone.fills[&layer].outlines {
        all.add_outline(&ShapeLineChain::from_points(&chain.points, true));
    }
    all
}

#[test]
fn copper_thieving_is_kept_filled_and_joined_to_no_net_as_kicad_11_does() {
    let source = source();
    let mut board = crate::pcb::parse_board(&source).expect("the board parses");
    assert!(board.unread().is_empty());
    let settings = |text: &str| text.split("(thieving").skip(1).map(|rest| rest.split_whitespace().take(12).collect::<Vec<_>>().join(" ")).collect::<Vec<_>>();
    assert_eq!(settings(&source).len(), 8);
    assert_eq!(settings(&crate::pcb::write_board(&board)), settings(&source));

    let expected = board.zones.clone();
    for zone in &mut board.zones {
        zone.fills.clear();
    }
    let report = crate::pcb::zone_fill::fill_board_zones(&mut board, &PathBuf::from("thieving.kicad_pcb"));
    assert!(report.refused.is_empty());
    for (zone, expected) in board.zones.iter().zip(&expected) {
        let layer = zone.first_layer();
        assert_eq!(zone.fills[&layer].outlines.len(), expected.fills[&layer].outlines.len(), "{}", zone.uuid);
        assert_eq!(zone.fills[&layer].islands, expected.fills[&layer].islands, "{}", zone.uuid);
        let (ours, theirs) = (copper(zone, layer), copper(expected, layer));
        let mut missing = theirs.clone_drop_triangulation();
        missing.boolean_subtract(&ours);
        let mut extra = ours.clone_drop_triangulation();
        extra.boolean_subtract(&theirs);
        assert!(missing.area() + extra.area() < MAX_DIFFERENCE, "{}: {} missing, {} extra", zone.uuid, missing.area(), extra.area());
    }
    let via = board.tracks.iter().find_map(|track| match track {
        crate::pcb::track::BoardTrack::Via(via) => Some(via.net),
        _ => None,
    });
    assert_eq!(via.map(|net| board.net_name(net)), Some("GND"));
}

#[test]
fn a_zone_becomes_copper_thieving_on_a_kicad_11_board_and_never_on_a_kicad_10_board() {
    let zone = "00000000-0000-4000-8000-0000000000a0";
    let dir = super::tests::folder("thieving");
    let file = dir.join("b.kicad_pcb");
    let solid = r#"(zone (net "GND") (layers "F.Cu" "B.Cu") (uuid "00000000-0000-4000-8000-0000000000a0") (hatch edge 0.5) (connect_pads (clearance 0.5)) (min_thickness 0.25) (fill (thermal_gap 0.5) (thermal_bridge_width 0.5)) (polygon (pts (xy 0 0) (xy 20 0) (xy 20 20) (xy 0 20))))"#;
    let board = |version: &str| format!("(kicad_pcb (version {version}) (generator \"pcbnew\") (generator_version \"x\") (layers (0 \"F.Cu\" signal) (2 \"B.Cu\" signal)) (net 0 \"\") (net 1 \"GND\")\n{solid}\n)\n");
    let change = json!({ "selection": [zone], "fill_mode": "thieving" });
    let call = |command: &str, args: serde_json::Value| Call { command: command.to_owned(), args };

    std::fs::write(&file, board("20261031")).expect("the board is written");
    let mut engine = Engine::open(&file).expect("the board opens");
    engine.apply_batch(&[call("board.edit_zone", change.clone())]).expect("the zone changes");
    let changed = engine.design().pcb().zones[0].clone();
    engine.apply_batch(&[call("board.edit_zone", json!({ "selection": [zone], "net": "GND", "layers": ["F.Cu", "B.Cu"] }))]).expect("the zone changes");
    let kept = engine.design().pcb().zones[0].clone();
    let text = crate::pcb::write_board(engine.design().pcb());

    std::fs::write(&file, board("20260206")).expect("the board is written");
    let mut engine = Engine::open(&file).expect("the board opens");
    let refused = format!("{:?}", engine.apply_batch(&[call("board.edit_zone", change)]).map(|_| ()).expect_err("KiCad 10 has no thieving"));
    let unchanged = engine.design().pcb().zones[0].fill_mode;
    std::fs::remove_dir_all(&dir).ok();

    for zone in [&changed, &kept] {
        let settings = zone.thieving().expect("a thieving zone");
        assert_eq!((settings.pattern, settings.element_size, settings.gap, settings.line_width), (ThievingPattern::Dots, 500_000, 1_000_000, 300_000));
        assert_eq!((zone.net, zone.layers.seq().count()), (0, 1));
    }
    assert!(text.contains("(mode thieving)"), "{text}");
    assert!(refused.contains("KiCad 11 board"), "{refused}");
    assert_eq!(unchanged, ZoneFillMode::Polygons);
}
