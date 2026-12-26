use std::path::PathBuf;

use crate::core::{Call, Engine};
use crate::core::checks::{DrcInput, erc_input, erc_report_file};
use crate::jobs::{ExportPcbGerbers, ExportPcbIpc2581, ExportPcbIpcd356, ExportPcbOdb, ExportPcbStats, Job, JobBase, OdbCompression};
use crate::pcb::drc::provider::RunOptions;
use crate::pcb::layer::{B_CU, F_CU};
use crate::sch::erc::describe::Units;

use super::{Output, refusal};

const HIDDEN: &str = "22222222-2222-2222-2222-222222222222";

fn board_with_a_drill_map() -> String {
    format!(
        r#"(kicad_pcb (version 20261031) (generator "pcbnew") (generator_version "11.0")
(general (thickness 1.6)) (paper "A4")
(layers (0 "F.Cu" signal) (2 "B.Cu" signal) (25 "Edge.Cuts" user))
(setup (pad_to_mask_clearance 0))
(gr_line (start 0 0) (end 10 0) (stroke (width 0.1) (type solid)) (layer "F.Cu") (uuid "11111111-1111-1111-1111-111111111111"))
(gr_line (start 0 5) (end 10 5) (stroke (width 0.1) (type solid)) (layer "F.Cu") (uuid "33333333-3333-3333-3333-333333333333"))
(drill_map (uuid "{HIDDEN}") (layer "F.Cu") (offset 0 0) (size 1))
(group "G" (uuid "44444444-4444-4444-4444-444444444444") (members "11111111-1111-1111-1111-111111111111" "{HIDDEN}"))
)
"#
    )
}

fn folder(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("kelvin-kicad11-{}-{name}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("a scratch folder");
    dir
}

#[test]
fn a_hidden_copper_item_blocks_that_layers_outputs_only() {
    let board = crate::pcb::parse_board(&board_with_a_drill_map()).expect("the view parses");
    let found = &board.unread();
    let front = refusal(found, Output::Plot(&[F_CU])).expect("the front copper plot lacks the drill map");
    assert!(front.contains("drill charts and drill maps on F.Cu (1 on the board)"), "{front}");
    assert!(refusal(found, Output::Fabrication).is_some());
    assert_eq!(refusal(found, Output::Plot(&[B_CU])), None);
    assert_eq!(refusal(found, Output::DrillFiles), None);
}

#[test]
fn the_gerber_job_writes_no_file_for_a_board_it_cannot_draw() {
    let dir = folder("gerber");
    let file = dir.join("b.kicad_pcb");
    std::fs::write(&file, board_with_a_drill_map()).expect("the board is written");
    let mut job = ExportPcbGerbers::default();
    job.plot.filename = file.to_string_lossy().into_owned();
    job.base.output_path = format!("{}/", dir.join("out").display());
    let outcome = crate::pcb::plot::jobs::run(&Job::ExportPcbGerbers(job)).expect("a plot job");
    let written = std::fs::read_dir(dir.join("out")).map_or(0, Iterator::count);
    std::fs::remove_dir_all(&dir).ok();
    assert_ne!(outcome.code, 0);
    assert_eq!(written, 0, "{:?}", outcome.reporter.messages);
}

#[test]
fn a_drc_report_of_a_board_with_hidden_items_is_never_clean() {
    let dir = folder("drc");
    let file = dir.join("b.kicad_pcb");
    std::fs::write(&file, board_with_a_drill_map()).expect("the board is written");
    let engine = Engine::open(&file).expect("the board opens");
    let options = RunOptions { units: crate::libeval::units::EdaUnits::Mm, report_all_track_errors: false, test_footprints: false };
    let report = DrcInput::new(&engine).expect("a board").report(options, crate::jobs::RPT_SEVERITY_ERROR, false, None).expect("a report");
    let notices = engine.unread_notices().join(" ");
    std::fs::remove_dir_all(&dir).ok();
    assert!(report.contains("This check is incomplete"), "{report}");
    assert!(notices.contains("Kelvin cannot save it as KiCad 10"), "{notices}");
}

#[test]
fn an_erc_report_names_what_the_schematic_hides() {
    let dir = folder("erc");
    let file = dir.join("s.kicad_sch");
    let source = r#"(kicad_sch (version 20261130) (generator "eeschema") (generator_version "11.0") (uuid "55555555-5555-5555-5555-555555555555") (paper "A4")
(lib_symbols (symbol "d:P" (symbol "P_1_1" (pin passive line (at 0 0 0) (length 2.54) (name "A") (number "1")))))
(symbol (lib_id "d:P") (at 50 50 0) (unit 1) (uuid "77777777-7777-7777-7777-777777777777") (instances (project "p" (path "/55555555-5555-5555-5555-555555555555" (reference "U1") (unit 1) (variant (name "V") (symbol_override "d:Q"))))))
(polyline (pts (xy 10 10) (xy 20 10)) (stroke (width 0) (type default)) (start_shape arrow (length 1) (width 1)) (fill (type none)) (uuid "66666666-6666-6666-6666-666666666666"))
(net_chain "N")
(sheet_instances (path "/" (page "1")))
)
"#;
    std::fs::write(&file, source).expect("the schematic is written");
    let engine = Engine::open(&file).expect("the schematic opens");
    let report = erc_report_file(&erc_input(&engine).expect("a schematic"), crate::jobs::RPT_SEVERITY_ERROR, Units::Mm, false, false, None).expect("a report");
    std::fs::remove_dir_all(&dir).ok();
    assert!(report.contains("This check is incomplete"), "{report}");
}

#[test]
fn a_group_keeps_its_hidden_member_when_its_members_change() {
    let mut board = crate::pcb::parse_board(&board_with_a_drill_map()).expect("the view parses");
    let second = board.drawings.iter().map(|drawing| drawing.uuid()).nth(1).expect("two lines");
    board.groups[0].members.push(second);
    let written = crate::pcb::write_board(&board);
    let group = &written[written.find("(group").expect("a group")..];
    assert!(group.contains(HIDDEN), "{group}");
    assert!(group.contains("33333333-3333-3333-3333-333333333333"), "{group}");
}

#[test]
fn a_rewritten_footprint_attribute_keeps_exclude_from_sim() {
    let source = r#"(footprint "X" (version 20261031) (generator "pcbnew") (layer "F.Cu") (attr smd exclude_from_sim))
"#;
    let mut footprint = crate::pcb::parse_footprint(source).expect("the view parses");
    footprint.attributes |= crate::pcb::footprint::FP_BOARD_ONLY;
    let changed = crate::pcb::write_footprint(&footprint);
    assert!(changed.contains("board_only") && changed.contains("exclude_from_sim"), "{changed}");
    footprint.attributes = crate::pcb::footprint::FP_EXCLUDE_FROM_SIM;
    let cleared = crate::pcb::write_footprint(&footprint);
    assert!(cleared.contains("(attr exclude_from_sim)"), "{cleared}");
}

#[test]
fn a_footprint_excluded_from_simulation_shows_it_per_variant_and_a_kicad_10_board_never_gets_the_mark() {
    use crate::pcb::footprint::FP_EXCLUDE_FROM_SIM;
    let source = r#"(kicad_pcb (version 20261031) (generator "pcbnew") (general (thickness 1.6)) (paper "A4")
(layers (0 "F.Cu" signal) (2 "B.Cu" signal) (25 "Edge.Cuts" user)) (setup)
(footprint "X" (layer "F.Cu") (uuid "11111111-1111-4111-8111-111111111111") (at 10 10) (property "Reference" "R1" (at 0 0 0) (layer "F.SilkS") (uuid "11111111-1111-4111-8111-111111111112"))
(attr smd exclude_from_sim) (variant (name "V") (exclude_from_sim no))))
"#;
    let mut board = crate::pcb::parse_board(source).expect("a board");
    let shown = |board: &crate::pcb::board::Board| {
        let mut token = "EXCLUDE_FROM_SIM".to_owned();
        crate::pcb::text_vars::footprint_resolve(board, &board.footprints[0], &mut token, 0).then_some(token)
    };
    assert_eq!(shown(&board).as_deref(), Some("Excluded from simulation"));
    board.current_variant = "V".to_owned();
    assert_eq!(shown(&board).as_deref(), Some(""));
    assert!(board.unread().is_empty());
    let mut changed = (*board.footprints[0]).clone();
    changed.attributes &= !FP_EXCLUDE_FROM_SIM;
    changed.variants[0].excluded_from_sim = true;
    board.footprints[0] = changed.into();
    let marks = |text: &str| text.split_whitespace().collect::<Vec<_>>().join(" ").matches("exclude_from_sim").count();
    let written = crate::pcb::write_board(&board);
    assert!(written.contains("(attr smd)") && written.contains("(exclude_from_sim yes)") && marks(&written) == 1, "{written}");
    board.kicad11 = None;
    assert_eq!(marks(&crate::pcb::write_board(&board)), 0);
}

#[test]
fn a_footprint_with_a_hidden_drawn_item_is_not_added_to_a_board() {
    let dir = folder("place");
    std::fs::create_dir_all(dir.join("t.pretty")).expect("a library folder");
    let file = dir.join("b.kicad_pcb");
    std::fs::write(&file, "(kicad_pcb (version 20260206) (generator \"pcbnew\") (generator_version \"10.0\") (layers (0 \"F.Cu\" signal) (2 \"B.Cu\" signal)))\n").expect("the board is written");
    std::fs::write(dir.join("b.kicad_pro"), "{}").expect("the project is written");
    std::fs::write(dir.join("fp-lib-table"), "(fp_lib_table (version 7) (lib (name \"t\") (type \"KiCad\") (uri \"${KIPRJMOD}/t.pretty\") (options \"\") (descr \"\")))\n").expect("the table is written");
    std::fs::write(dir.join("t.pretty/E.kicad_mod"), "(footprint \"E\" (version 20261031) (generator \"pcbnew\") (layer \"F.Cu\") (zone (net 0) (layer \"F.Cu\") (uuid \"77777777-7777-7777-7777-777777777777\") (hatch edge 0.5) (connect_pads (clearance 0)) (min_thickness 0.25) (fill (thermal_gap 0.5) (thermal_bridge_width 0.5) (thieving (mode dots))) (polygon (pts (xy 0 0) (xy 1 0) (xy 1 1)))))\n").expect("the footprint is written");
    let mut engine = Engine::open(&file).expect("the board opens");
    let call = Call { command: "board.place_footprint".to_owned(), args: serde_json::json!({ "footprint": "t:E", "at": [0, 0] }) };
    let placed = engine.apply_batch(&[call]).map(|_| ());
    let footprints = engine.design().board.as_ref().map_or(0, |(_, board)| board.footprints.len());
    std::fs::remove_dir_all(&dir).ok();
    let refused = placed.expect_err("the thieving fill would be lost");
    let refused = format!("{refused:?}");
    assert!(refused.contains("copper thieving zone fills on F.Cu"), "{refused}");
    assert_eq!(footprints, 0);
}

#[test]
fn a_refill_keeps_the_saved_fill_of_a_zone_with_unread_copper_on_its_layer() {
    let zone = |layer: &str, uuid: &str| {
        format!(
            "(zone (net \"GND\") (layer \"{layer}\") (uuid \"{uuid}\") (hatch edge 0.5) (connect_pads (clearance 0.5)) (min_thickness 0.25) (fill yes (thermal_gap 0.5) (thermal_bridge_width 0.5))\n(polygon (pts (xy 0 0) (xy 20 0) (xy 20 20) (xy 0 20)))\n(filled_polygon (layer \"{layer}\") (pts (xy 1 1) (xy 2 1) (xy 2 2))))\n"
        )
    };
    let front = "88888888-8888-8888-8888-888888888888";
    let back = "99999999-9999-9999-9999-999999999999";
    let edge = "(gr_rect (start -1 -1) (end 21 21) (stroke (width 0.1) (type solid)) (fill no) (layer \"Edge.Cuts\") (uuid \"aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa\"))\n";
    let source = board_with_a_drill_map().replace("(group \"G\"", &format!("{edge}{}{}(group \"G\"", zone("F.Cu", front), zone("B.Cu", back)));
    let dir = folder("fill");
    let file = dir.join("b.kicad_pcb");
    std::fs::write(&file, &source).expect("the board is written");
    let mut board = crate::pcb::parse_board(&source).expect("the view parses");
    let saved = board.zones[0].clone();
    let other = board.zones[1].clone();
    let report = crate::pcb::zone_fill::fill_board_zones(&mut board, &file);
    std::fs::remove_dir_all(&dir).ok();
    assert_eq!(report.refused.iter().map(ToString::to_string).collect::<Vec<_>>(), [front]);
    assert_eq!(board.zones[0], saved);
    assert_ne!(board.zones[1], other);
    let said = crate::pcb::zone_fill::kept_zone_warning(&board, board.zones[0].uuid);
    assert!(said.contains("drill charts and drill maps on F.Cu"), "{said}");
}

#[test]
fn routing_and_stitching_are_refused_around_unread_copper() {
    let dir = folder("route");
    let file = dir.join("b.kicad_pcb");
    std::fs::write(&file, board_with_a_drill_map()).expect("the board is written");
    let mut engine = Engine::open(&file).expect("the board opens");
    let refused = ["board.autoroute", "board.stitch_vias"].map(|command| {
        let call = Call { command: command.to_owned(), args: serde_json::json!({}) };
        format!("{:?}", engine.apply_batch(&[call]).map(|_| ()))
    });
    std::fs::remove_dir_all(&dir).ok();
    for reply in refused {
        assert!(reply.contains("drill charts and drill maps on F.Cu"), "{reply}");
    }
}

#[test]
fn non_component_pads_are_checked_exported_counted_and_saved_as_kicad_11_does_and_a_kicad_10_board_refuses_them() {
    gerber_matches_kicad_11("non_component", true);
    let data = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/data/kicad11");
    let dir = folder("non_component_out");
    let file = dir.join("b.kicad_pcb");
    std::fs::copy(data.join("non_component.kicad_pcb"), &file).expect("the board is copied");
    let mut engine = Engine::open(&file).expect("the board opens");
    let options = RunOptions { units: crate::libeval::units::EdaUnits::Mm, report_all_track_errors: false, test_footprints: false };
    let severities = crate::jobs::RPT_SEVERITY_ERROR | crate::jobs::RPT_SEVERITY_WARNING;
    let report = DrcInput::new(&engine).expect("a board").report(options, severities, false, None).expect("a report");
    let mut found: Vec<String> = report.lines().filter(|line| line.contains("Non-component pad")).map(|line| format!("{}\n", line.split_once("]: ").map_or(line, |(_, text)| text))).collect();
    found.sort();
    let output = |name: &str| JobBase { output_path: dir.join(name).to_string_lossy().into_owned(), ..JobBase::new(false) };
    let netlist = ExportPcbIpcd356 { filename: file.to_string_lossy().into_owned(), base: output("b.d356"), ..Default::default() };
    let statistics = ExportPcbStats { filename: file.to_string_lossy().into_owned(), base: output("b.rpt"), ..Default::default() };
    for job in [Job::ExportPcbIpcd356(netlist), Job::ExportPcbStats(statistics)] {
        assert_eq!(crate::pcb::export::jobs::run(&job).expect("an export job").code, 0);
    }
    let [netlist, statistics] = ["b.d356", "b.rpt"].map(|name| std::fs::read_to_string(dir.join(name)).expect("the export").replace('\r', ""));
    let ten = std::fs::read_to_string(&file).expect("the board").replace("20261031", "20260206").replace("non_component", "connect");
    std::fs::remove_dir_all(&dir).ok();
    found.extend(netlist.lines().filter(|line| line.starts_with("327")).map(|line| format!("{line}\n")));
    let pads = statistics.find("Pads\n").expect("the pad counts");
    found.push(statistics[pads..statistics.find("\nVias").expect("the via counts")].to_owned());
    assert_eq!(found.concat(), std::fs::read_to_string(data.join("non_component-rc1.txt")).expect("the KiCad 11 results"));

    let mut footprint = engine.design().pcb().footprints[0].clone();
    footprint.pads[0].number = "9".to_owned();
    let id = footprint.pads[0].uuid.to_string();
    let written = crate::pcb::write_footprint(&footprint);
    assert!(written.contains("\"9\" connect rect"), "a KiCad 10 footprint file cannot hold the type: {written}");
    let call = |kind: &str| Call { command: "board.set_pad_properties".into(), args: serde_json::json!({"selection": [id], "type": kind, "number": kind}) };
    engine.apply_batch(&[call("smd")]).expect("the type changes");
    engine.apply_batch(&[call("non_component")]).expect("a KiCad 11 board takes the type");
    let written = crate::pcb::write_board(engine.design().pcb());
    assert!(written.contains("\"non_component\" non_component rect"), "{written}");
    let dir = folder("non_component_ten");
    std::fs::write(dir.join("b.kicad_pcb"), ten).expect("the board is written");
    let mut engine = Engine::open(&dir.join("b.kicad_pcb")).expect("the KiCad 10 board opens");
    let refused = format!("{:?}", engine.apply_batch(&[call("non_component")]).map(|_| ()));
    std::fs::remove_dir_all(&dir).ok();
    assert!(refused.contains("a KiCad 10 file cannot hold a non-component pad"), "{refused}");
}

#[test]
fn schematic_parity_reports_what_kicad_11_reports_and_follows_the_current_variant() {
    use crate::pcb::drc::{job::schematic_netlist, schematic_parity::test_netlist};
    let data = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/data/kicad11");
    let dir = folder("parity");
    let file = dir.join("parity.kicad_pcb");
    for name in ["parity.kicad_pcb", "parity.kicad_sch", "parity.kicad_pro"] {
        std::fs::copy(data.join("parity").join(name), dir.join(name)).expect("the project is copied");
    }
    let engine = Engine::open(&file).expect("the board opens");
    let options = RunOptions { units: crate::libeval::units::EdaUnits::Mm, report_all_track_errors: false, test_footprints: true };
    let severities = crate::jobs::RPT_SEVERITY_ERROR | crate::jobs::RPT_SEVERITY_WARNING;
    let report = DrcInput::new(&engine).expect("a board").report(options, severities, false, None).expect("a report").replace('\r', "");
    let netlist = schematic_netlist(&dir.join("parity.kicad_sch"));
    std::fs::remove_dir_all(&dir).ok();
    let (_, parity) = report.split_once("Footprint errors **\n").expect("the parity section");
    let (parity, _) = parity.split_once("** Ignored checks").expect("the end of the section");
    assert_eq!(parity.trim(), std::fs::read_to_string(data.join("parity-rc1.txt")).expect("the KiCad 11 report").trim());

    let netlist = netlist.expect("a netlist");
    let mut board = engine.design().pcb().clone();
    board.set_current_variant("v");
    let found = |board: &crate::pcb::board::Board| {
        test_netlist(board, &netlist).into_iter().map(|violation| violation.message).filter(|message| !message.starts_with("Pad missing net")).collect::<Vec<_>>()
    };
    let simulation = "Footprint attributes don't match symbol: 'Exclude from simulation' settings differ";
    let mut first = (*board.footprints[0]).clone();
    first.add_variant("V").expect("a variant").fields.insert("Value".to_owned(), "VV".to_owned());
    board.footprints[0] = first.into();
    assert_eq!(
        found(&board),
        [
            "Value (22k) doesn't match symbol value (10k)",
            "FP:R doesn't match footprint given by symbol (FP:V2)",
            "Footprint attributes don't match symbol: 'Do not populate' settings differ",
            simulation,
        ]
    );
    let mut swapped = (*board.footprints[1]).clone();
    swapped.fpid = crate::pcb::footprint::LibId::parse("FP:V2");
    swapped.add_variant("V").expect("a variant").dnp = true;
    board.footprints.push(swapped.into());
    assert_eq!(found(&board), ["", "Value (22k) doesn't match symbol value (10k)", simulation]);
}

#[test]
fn knockout_table_cells_are_exported_saved_and_set_as_in_kicad_11_and_a_kicad_10_board_refuses_them() {
    let data = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/data/kicad11");
    let expected = |name: &str| std::fs::read_to_string(data.join(name)).expect("the KiCad 11 export");
    let gerber = front_copper_gerber("knockout_cells", true);
    assert!(is_within(&gerber, &expected("knockout_cells-F_Cu.gtl"), 1.0), "{gerber}");
    let dir = folder("knockout_cells_out");
    let file = dir.join("b.kicad_pcb");
    std::fs::copy(data.join("knockout_cells.kicad_pcb"), &file).expect("the board is copied");
    let output = |name: &str| JobBase { output_path: dir.join(name).to_string_lossy().into_owned(), ..JobBase::new(false) };
    let filename = file.to_string_lossy().into_owned();
    let ipc = ExportPcbIpc2581 { filename: filename.clone(), base: output("b.xml"), ..Default::default() };
    let odb = ExportPcbOdb { filename, base: output("odb"), compression_mode: OdbCompression::None, ..Default::default() };
    for job in [Job::ExportPcbIpc2581(ipc), Job::ExportPcbOdb(odb)] {
        let outcome = crate::pcb::export::jobs::run(&job).expect("an export job");
        assert_eq!(outcome.code, 0, "{:?}", outcome.reporter.messages);
    }
    let [xml, features] = ["b.xml", "odb/steps/pcb/layers/f.cu/features"].map(|name| std::fs::read_to_string(dir.join(name)).expect("the export").replace('\r', ""));
    let mut engine = Engine::open(&file).expect("the board opens");
    let ten = std::fs::read_to_string(&file).expect("the board").replace("20261031", "20260206").replace("(knockout yes)", "").replace("(knockout no)", "");
    std::fs::write(&file, ten).expect("the board is written");
    let mut old = Engine::open(&file).expect("the KiCad 10 board opens");
    std::fs::remove_dir_all(&dir).ok();
    assert_eq!(drawn_in_ipc_2581(&xml), expected("knockout_cells-ipc.txt"));
    let empty_cells = 1;
    assert_eq!(features.matches("\nS P ").count(), gerber.matches("G36*").count() - empty_cells, "KiCad leaves empty text out of ODB++");

    assert!(engine.design().pcb().unread().is_empty());
    let crate::pcb::item::Drawing::Table(table) = &engine.design().pcb().drawings[1] else { panic!("a table") };
    let id = table.cells[1].textbox.uuid.to_string();
    let call = Call { command: "item.set".into(), args: serde_json::json!({"id": id, "property": "Knockout", "value": true}) };
    let marks = |engine: &Engine| crate::pcb::write_board(engine.design().pcb()).matches("(knockout yes)").count();
    assert_eq!(marks(&engine), 10);
    engine.apply_batch(std::slice::from_ref(&call)).expect("a KiCad 11 board takes the flag");
    assert_eq!(marks(&engine), 11);
    assert!(old.apply_batch(&[call]).is_err());
    assert_eq!(marks(&old), 0);
}

#[test]
fn an_unread_drill_map_on_the_edge_refuses_hyperlynx_and_statistics() {
    let dir = folder("outline");
    let file = dir.join("b.kicad_pcb");
    let ask = |source: &str| {
        std::fs::write(&file, source).expect("the board is written");
        let engine = Engine::open(&file).expect("the board opens");
        ["board.export_hyperlynx", "board.statistics"].map(|query| engine.query(query, &serde_json::json!({})).is_ok())
    };
    let on_copper = ask(&board_with_a_drill_map());
    let on_edge = ask(&board_with_a_drill_map().replace("(layer \"F.Cu\") (offset", "(layer \"Edge.Cuts\") (offset"));
    std::fs::remove_dir_all(&dir).ok();
    assert_eq!(on_copper, [true, true]);
    assert_eq!(on_edge, [false, false]);
}

#[test]
fn bold_text_of_a_kicad_11_file_is_drawn_1_6_times_as_thick_and_saved_at_its_base_width() {
    let source = "(footprint \"X\" (version 20261031) (generator \"pcbnew\") (layer \"F.Cu\") (fp_text user \"A\" (at 0 0) (layer \"F.SilkS\") (uuid \"cccccccc-cccc-cccc-cccc-cccccccccccc\") (effects (font (size 1 1) (thickness 0.15) (bold yes)))))\n";
    let mut footprint = crate::pcb::parse_footprint(source).expect("the view parses");
    let crate::pcb::item::Drawing::Text(label) = &mut footprint.drawings[0] else { panic!("a text") };
    assert_eq!(label.base.effective_pen_width(), 240_000);
    assert_eq!(crate::pcb::text_polygons::attributes(&label.base, label.base.angle).stroke_width, 150_000);
    label.base.stroke_width = 320_000;
    let written = crate::pcb::write_footprint(&footprint);
    assert!(written.contains("(thickness 0.2)"), "{written}");
}

#[test]
fn a_board_with_drill_tolerances_saves_unchanged_and_refuses_the_outputs_that_would_drop_them() {
    let source = r#"(kicad_pcb (version 20261217) (generator "pcbnew") (generator_version "11.0")
(general (thickness 1.6)) (paper "A4")
(layers (0 "F.Cu" signal) (2 "B.Cu" signal) (25 "Edge.Cuts" user))
(setup (pad_to_mask_clearance 0) (drill_symbol_profile (size 1) (width 0.1) (freeze_assignments yes) (tolerance (plated 0.076 0.076) (non_plated 0.05 0.05))))
)
"#;
    let board = crate::pcb::parse_board(source).expect("the view parses");
    assert_eq!(crate::pcb::write_board(&board), source);
    let refused = refusal(&board.unread(), Output::Fabrication).expect("IPC-2581 and ODB++ quote the tolerance");
    assert!(refused.contains("drill hole tolerances"), "{refused}");
    assert_eq!(refusal(&board.unread(), Output::Plot(&[F_CU])), None);
}

#[test]
fn a_replaced_teardrop_without_a_uuid_keeps_one_net_when_the_file_lists_teardrops_in_another_order() {
    let zone = |net: &str, x: u32| format!("(zone (net \"{net}\") (layer \"F.Cu\") (attr (teardrop (type padvia))) (polygon (pts (xy {x} 0) (xy {x} 1) (xy 9 9))))\n");
    let board = |zones: &[String]| format!("(kicad_pcb (version 20261031) (generator \"pcbnew\")\n{})\n", zones.concat());
    let original = board(&[zone("a", 1), zone("b", 2)]);
    let base = board(&[zone("b", 2), zone("a", 1)]);
    let new = board(&[zone("b", 2), zone("c", 3)]);
    let merged = super::merge::merge(&original, &base, &new, super::Kind::Board, crate::sexpr::FormatMode::Normal).expect("three boards");
    let root = crate::sexpr::parse(&merged).expect("the merged text parses");
    let zones: Vec<Vec<&str>> = root.children().filter(|child| child.name() == "zone").map(|zone| zone.children().filter(|child| child.name() == "net").filter_map(|net| net.atom(0)).map(|net| net.raw).collect()).collect();
    assert_eq!(zones, [vec!["b"], vec!["c"]], "{merged}");
}

#[test]
fn a_footprint_zone_and_point_stored_relative_to_the_footprint_are_read_where_kicad_10_has_them_and_saved_relative_again() {
    let source = r#"(kicad_pcb (version 20261031) (generator "pcbnew") (generator_version "11.0")
(general (thickness 1.6)) (paper "A4")
(layers (0 "F.Cu" signal) (2 "B.Cu" signal) (25 "Edge.Cuts" user))
(setup (pad_to_mask_clearance 0))
(footprint "X" (layer "F.Cu") (uuid "dddddddd-dddd-dddd-dddd-dddddddddddd") (transform (translate 169.12 104.98) (rotate -90) (scale 1 1))
(point (at 3.81 1) (size 1) (layer "F.Cu") (uuid "eeeeeeee-eeee-eeee-eeee-eeeeeeeeeeee"))
(zone (layer "F.Cu") (uuid "ffffffff-ffff-ffff-ffff-ffffffffffff") (hatch edge 0.5) (connect_pads (clearance 0)) (min_thickness 0.25) (keepout (tracks allowed) (vias not_allowed) (pads allowed) (copperpour not_allowed) (footprints allowed)) (fill (thermal_gap 0.5) (thermal_bridge_width 0.5))
(polygon (pts (xy 5.5 -2.4) (xy 5.5 -8.4) (xy -5.5 -8.4)))))
)
"#;
    let mut board = crate::pcb::parse_board(source).expect("the view parses");
    let outline: Vec<[i32; 2]> = board.footprints[0].zones[0].outline.iter().flat_map(|chain| chain.points.iter()).map(|point| [point.x, point.y]).collect();
    assert_eq!(outline, [[171_520_000, 110_480_000], [177_520_000, 110_480_000], [177_520_000, 99_480_000]]);
    let mut added = board.footprints[0].clone();
    added.uuid = crate::kiid::Kiid::parse("12121212-1212-1212-1212-121212121212").expect("an id");
    board.footprints.push(added);
    let written = crate::pcb::write_board(&board);
    for relative in ["(xy 5.5 -2.4) (xy 5.5 -8.4) (xy -5.5 -8.4)", "(at 3.81 1)", "(translate 169.12 104.98)"] {
        assert_eq!(written.matches(relative).count(), 2, "{relative} in {written}");
    }
}

#[test]
fn a_file_with_crlf_lines_is_written_with_plain_newlines_for_the_text_writer_to_convert() {
    let source = board_with_a_drill_map().replace('\n', "\r\n");
    let mut board = crate::pcb::parse_board(&source).expect("the view parses");
    assert_eq!(crate::pcb::write_board(&board), board_with_a_drill_map());
    board.drawings.remove(1);
    let edited = crate::pcb::write_board(&board);
    assert!(!edited.contains('\r') && edited.contains("drill_map"), "{edited:?}");
}

fn front_copper_gerber_matches_kicad_11(name: &str) {
    gerber_matches_kicad_11(name, false);
}

fn drawn_in_ipc_2581(xml: &str) -> String {
    let tags = ["<Line ", "<Arc ", "<PolyBegin ", "<PolyStepSegment ", "<PolyStepCurve "];
    xml.split('<').skip(1).map(|tag| format!("<{tag}")).filter(|tag| tags.iter().any(|t| tag.starts_with(t))).map(|tag| format!("{}\n", &tag[..=tag.find('>').unwrap()])).collect()
}

fn is_within(written: &str, expected: &str, tolerance: f64) -> bool {
    let words = |text: &str| text.split(|c: char| c.is_whitespace() || "XYD*".contains(c)).map(str::to_owned).collect::<Vec<_>>();
    let near = |a: &str, b: &str| a.len() > 4 && b.len() > 4 && matches!((a.parse::<f64>(), b.parse::<f64>()), (Ok(a), Ok(b)) if (a - b).abs() <= tolerance);
    let (written, expected) = (words(written), words(expected));
    written.len() == expected.len() && written.iter().zip(&expected).all(|(a, b)| a == b || near(a, b))
}

fn gerber_matches_kicad_11(name: &str, attributes: bool) {
    let expected = std::fs::read_to_string(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!("tests/data/kicad11/{name}-F_Cu.gtl"))).expect("the KiCad 11 plot");
    assert_eq!(front_copper_gerber(name, attributes), expected);
}

fn front_copper_gerber(name: &str, attributes: bool) -> String {
    let data = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/data/kicad11");
    let dir = folder(name);
    let mut job = ExportPcbGerbers::default();
    job.plot.filename = data.join(format!("{name}.kicad_pcb")).to_string_lossy().into_owned();
    job.plot.arg_layers = Some("F.Cu".to_owned());
    job.gerber.use_x2_format = attributes;
    job.gerber.precision = 6;
    job.create_jobs_file = false;
    job.base.output_path = format!("{}/", dir.display());
    let outcome = crate::pcb::plot::jobs::run(&Job::ExportPcbGerbers(job)).expect("a plot job");
    let plotted = std::fs::read_to_string(dir.join(format!("{name}-F_Cu.gtl"))).unwrap_or_default();
    std::fs::remove_dir_all(&dir).ok();
    assert_eq!(outcome.code, 0, "{:?}", outcome.reporter.messages);
    plotted.lines().filter(|line| !line.starts_with("G04") && !line.starts_with("%TF.")).map(|line| format!("{line}\n")).collect()
}

#[test]
fn board_and_footprint_ellipses_plot_as_kicad_11_draws_them_and_save_as_ellipses() {
    front_copper_gerber_matches_kicad_11("ellipses");
    let data = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/data/kicad11");
    let source = std::fs::read_to_string(data.join("ellipses.kicad_pcb")).expect("the board");
    let mut board = crate::pcb::parse_board(&source).expect("the board parses");
    assert!(crate::pcb::footprint_rotate::rotate_footprint(&mut board.footprints[0], crate::pcb::trigo::EdaAngle(90.0), board.design.max_error));
    let written = crate::pcb::write_board(&board).split_whitespace().collect::<Vec<_>>().join(" ");
    assert!(written.contains("(fp_ellipse (center 2 0) (major_radius 1.5) (minor_radius 0.5) (rotation_angle 15)"), "{written}");
    assert!(written.contains("(gr_ellipse_arc (center 10 20) (major_radius 4) (minor_radius 2) (rotation_angle 0) (start_angle 30) (end_angle 250)"), "{written}");
}

#[test]
fn line_end_shapes_plot_as_kicad_11_draws_them_save_unchanged_and_stay_out_of_ipc_2581_as_there() {
    front_copper_gerber_matches_kicad_11("line_endings");
    let source = std::fs::read_to_string(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/data/kicad11/line_endings.kicad_pcb")).expect("the board");
    let mut board = crate::pcb::parse_board(&source).expect("the board parses");
    let crate::pcb::item::Drawing::Shape(arc) = &mut board.drawings[2] else { panic!("an arc") };
    crate::pcb::footprint_flip::flip_eda_shape(&mut arc.base, crate::geom::V2::default());
    let written = crate::pcb::write_board(&board).split_whitespace().collect::<Vec<_>>().join(" ").replace(" )", ")");
    assert!(written.contains("(start_shape square (stroke (width 0.05) (type solid))) (end_shape arrow (length 1.5) (width 1))"), "{written}");
    assert!(written.contains("(end_shape circle (length 1.2) (width 0.8))"), "{written}");
    let data = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/data/kicad11");
    let dir = folder("line_endings_ipc");
    let mut job = ExportPcbIpc2581::default();
    job.filename = data.join("line_endings.kicad_pcb").to_string_lossy().into_owned();
    job.base.output_path = dir.join("out.xml").to_string_lossy().into_owned();
    let outcome = crate::pcb::export::jobs::run(&Job::ExportPcbIpc2581(job)).expect("an export job");
    let xml = std::fs::read_to_string(dir.join("out.xml")).unwrap_or_default();
    std::fs::remove_dir_all(&dir).ok();
    assert_eq!(outcome.code, 0, "{:?}", outcome.reporter.messages);
    assert_eq!(drawn_in_ipc_2581(&xml), std::fs::read_to_string(data.join("line_endings-ipc.txt")).expect("the KiCad 11 export"));
}

#[test]
fn line_end_shapes_shorten_the_body_and_fill_the_arrow_in_the_3d_view() {
    use crate::pcb::model3d::viewer::object_2d::Object2d;
    let source = std::fs::read_to_string(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/data/kicad11/line_endings.kicad_pcb")).expect("the board");
    let board = std::sync::Arc::new(crate::pcb::parse_board(&source).expect("the board parses"));
    assert_eq!(refusal(&board.unread(), Output::Model3d), None);
    let crate::pcb::item::Drawing::Shape(line) = &board.drawings[0] else { panic!("a line") };
    let adapter = crate::pcb::model3d::viewer::board_adapter::BoardAdapter::new(board.clone(), Default::default(), |_, _| Vec::new(), Default::default());
    let mut drawn = Vec::new();
    adapter.add_shape(line, &mut drawn, F_CU, None);
    let (start, end) = line.base.shortened_segment(line.base.width()).expect("a body is left");
    let bodies: Vec<_> = drawn.iter().filter_map(|object| if let Object2d::RoundSegment(body) = object { Some((body.start, body.end)) } else { None }).collect();
    assert_eq!(bodies.first(), Some(&(adapter.to_sfvec2f(start), adapter.to_sfvec2f(end))));
    assert_ne!(start, line.base.start);
    assert!(drawn.iter().any(|object| matches!(object, Object2d::Triangle(_))), "the arrow is filled");
}

#[test]
fn a_locked_schematic_item_and_a_group_that_holds_one_are_not_moved_or_deleted() {
    let dir = folder("locked");
    let file = dir.join("s.kicad_sch");
    let source = r#"(kicad_sch (version 20261130) (generator "eeschema") (generator_version "11.0") (uuid "55555555-5555-5555-5555-555555555555") (paper "A4")
(lib_symbols)
(text "L" (exclude_from_sim no) (at 10 10 0) (effects (font (size 1.27 1.27))) (locked yes) (uuid "77777777-7777-7777-7777-777777777777"))
(text "F" (exclude_from_sim no) (at 20 10 0) (effects (font (size 1.27 1.27))) (uuid "88888888-8888-8888-8888-888888888888"))
(group "G" (uuid "99999999-9999-9999-9999-999999999999") (members "77777777-7777-7777-7777-777777777777"))
(sheet_instances (path "/" (page "1")))
)
"#;
    std::fs::write(&file, source).expect("the schematic is written");
    let mut engine = Engine::open(&file).expect("the schematic opens");
    let mut reply = |command: &str, id: &str| {
        let mut args = serde_json::json!({ "ids": [id] });
        if command == "item.move" {
            args["dx"] = 12700.into();
        }
        let call = Call { command: command.to_owned(), args };
        format!("{:?}", engine.apply_batch(&[call]).map(|_| ()))
    };
    let replies = [
        reply("item.move", "77777777-7777-7777-7777-777777777777"),
        reply("item.delete", "77777777-7777-7777-7777-777777777777"),
        reply("item.rotate", "99999999-9999-9999-9999-999999999999"),
        reply("item.move", "88888888-8888-8888-8888-888888888888"),
    ];
    std::fs::remove_dir_all(&dir).ok();
    for refused in &replies[..3] {
        assert!(refused.contains("is locked"), "{refused}");
    }
    assert!(replies[3].starts_with("Ok"), "{}", replies[3]);
}

#[test]
fn netlists_of_a_schematic_with_pin_maps_name_the_pads_that_kicad_11_names() {
    use crate::jobs::SchNetlistFormat;
    let data = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/data/kicad11");
    let file = data.join("pin_maps.kicad_sch");
    let dated = ["(source", "(date", "(tool", "(Source:", "(Date:", "created", "pin_maps.kicad_sch"];
    let undated = |text: &str| text.lines().filter(|line| !dated.iter().any(|mark| line.contains(mark))).map(|line| format!("{line}\n")).collect::<String>();
    for (format, variants, expected) in [
        (SchNetlistFormat::KicadSexpr, vec![], "pin_maps.net"),
        (SchNetlistFormat::KicadSexpr, vec!["V".to_owned()], "pin_maps.net"),
        (SchNetlistFormat::Allegro, vec!["V".to_owned()], "pin_maps-V.allegro"),
        (SchNetlistFormat::OrcadPcb2, vec!["V".to_owned()], "pin_maps-V.orcadpcb2"),
    ] {
        let written = crate::sch::netlist::export_file(&file, format, &variants).expect("a netlist");
        assert_eq!(undated(&written), undated(&std::fs::read_to_string(data.join(expected)).expect("the KiCad 11 netlist")), "{expected}");
    }
}

#[test]
fn netlists_of_a_kicad_11_schematic_resolve_the_chosen_variant_as_kicad_11_does() {
    use crate::jobs::SchNetlistFormat;
    let data = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/data/kicad11");
    let dated = ["(source", "(date", "(tool", "<source>", "<date>", "<tool>", ".kicad_sch"];
    let undated = |text: &str| text.lines().filter(|line| !dated.iter().any(|mark| line.contains(mark))).map(|line| format!("{line}\n")).collect::<String>();
    let v = || vec!["V".to_owned()];
    let cases = [
        ("variants", SchNetlistFormat::KicadXml, v(), "variants-V.xml"),
        ("variants", SchNetlistFormat::KicadSexpr, vec![], "variants.net"),
        ("variants", SchNetlistFormat::Pads, v(), "variants-V.asc"),
        ("sym_override", SchNetlistFormat::KicadXml, v(), "sym_override-V.xml"),
        ("sym_override", SchNetlistFormat::KicadSexpr, vec![], "sym_override.net"),
        ("rule_areas", SchNetlistFormat::KicadXml, v(), "rule_areas-V.xml"),
        ("rule_areas", SchNetlistFormat::KicadSexpr, vec![], "rule_areas.net"),
    ];
    for (name, format, variants, expected) in cases {
        let file = data.join(format!("{name}.kicad_sch"));
        let written = crate::sch::netlist::export_file(&file, format, &variants).expect("a netlist");
        assert_eq!(undated(&written), undated(&std::fs::read_to_string(data.join(expected)).expect("the KiCad 11 netlist")), "{expected}");
    }
}

#[test]
fn spice_netlists_follow_the_order_the_variant_and_the_grounds_of_the_kicad_version_that_wrote_the_file() {
    use crate::jobs::SchNetlistFormat;
    let data = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/data/kicad11");
    for (name, variants, expected) in [("spice", vec!["V".to_owned()], "spice-V.cir"), ("spice", vec![], "spice.cir"), ("spice_10", vec!["V".to_owned()], "spice_10-V.cir")] {
        let written = crate::sch::netlist::export_file(&data.join(format!("{name}.kicad_sch")), SchNetlistFormat::Spice, &variants).expect("a netlist");
        assert_eq!(written, std::fs::read_to_string(data.join(expected)).expect("the KiCad netlist"), "{expected}");
    }
}

#[test]
fn a_library_footprint_keeps_the_header_of_kicad_11_and_every_line_that_was_not_edited() {
    let source = include_str!("../../tests/data/kicad11/R_0402_1005Metric.kicad_mod");
    let mut footprint = crate::pcb::parse_footprint(source).expect("a footprint");
    assert_eq!((footprint.pads.len(), footprint.file_format_version_at_load), (2, 20261031));
    assert_eq!(crate::pcb::write_footprint(&footprint), source);
    footprint.keywords = "changed".to_owned();
    assert_eq!(crate::pcb::write_footprint(&footprint), source.replace("(tags \"resistor\")", "(tags \"changed\")"));
    let two = source.trim_end().strip_suffix(')').expect("the end").to_owned() + "(footprint \"B\"))";
    assert!(crate::pcb::parse_footprint(&two).is_err());
}

#[test]
fn a_package_that_repeats_its_model_for_each_unit_gets_the_wrapper_subcircuit_of_kicad_11() {
    use crate::sch::netlist::spice::{OPTION_SIM_COMMAND, SpiceExporter};
    let data = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/data/kicad11");
    let (written, errors) = crate::sch::netlist::with_netlist(&data.join("spice_units.kicad_sch"), |netlist| {
        let mut exporter = SpiceExporter::new(netlist, false);
        Ok((exporter.write_netlist(OPTION_SIM_COMMAND), exporter.reporter.messages.into_iter().map(|(_, text)| text).collect::<Vec<_>>()))
    })
    .expect("a schematic");
    assert_eq!(errors, ["Shared pin 'XX' is not a pin of model 'OPA'."]);
    let include = format!("{}/spice_units.lib", data.display()).replace('\\', "/");
    assert_eq!(written.replace(&include, "spice_units.lib"), std::fs::read_to_string(data.join("spice_units.cir")).expect("the KiCad netlist"));
}

#[test]
fn renamed_copied_and_deleted_variants_keep_the_replacement_symbols_pin_maps_and_rule_area_flags_of_kicad_11() {
    let source = include_str!("../../tests/data/kicad11/rule_areas.kicad_sch");
    let instance = r#"(reference "R1") (unit 1)"#;
    let hidden = r#"(pin_map_override (mode identity)) (symbol_override "d:R2")"#;
    let source = source.replace(instance, &format!(r#"{instance} (variant (name "V") {hidden}) (variant (name "W") (dnp yes))"#));
    let dir = folder("variant-names");
    let file = dir.join("rule_areas.kicad_sch");
    std::fs::write(&file, &source).expect("the schematic is written");
    let mut engine = Engine::open(&file).expect("the schematic opens");
    let saved = |engine: &mut Engine, command: &str, args: serde_json::Value| {
        engine.apply_batch(&[Call { command: command.to_owned(), args }]).expect("the variants change");
        engine.save().expect("the schematic saves");
        let text = std::fs::read_to_string(&file).unwrap_or_default();
        let tree = crate::sexpr::parse(&text).expect("a schematic");
        let mut found = Vec::new();
        for path in tree.children().filter(|item| matches!(item.name(), "symbol" | "rule_area")).filter_map(|item| item.child("instances")?.child("project")?.child("path")) {
            found.extend(path.children().filter(|child| child.name() == "variant").map(|variant| text[variant.span.clone()].split_whitespace().collect::<Vec<_>>().join(" ").replace("( ", "(").replace(" )", ")")));
        }
        found
    };
    let area = |name: &str| [format!(r#"(variant (name "{name}") (dnp yes) (exclude_from_sim yes) (in_bom no))"#), format!(r#"(variant (name "{name}") (dnp no) (in_bom yes))"#)];
    let symbol = |name: &str| format!(r#"(variant (name "{name}") {hidden})"#);
    let (w, w_area) = (r#"(variant (name "W") (dnp yes))"#.to_owned(), r#"(variant (name "W") (exclude_from_sim yes))"#.to_owned());
    let [x1, x2] = area("X");
    let renamed = saved(&mut engine, "variant.rename", serde_json::json!({ "editor": "schematic", "name": "V", "new_name": "X" }));
    assert_eq!(renamed, [symbol("X"), w.clone(), x1.clone(), w_area.clone(), x2.clone()]);
    let copied = saved(&mut engine, "variant.copy", serde_json::json!({ "editor": "schematic", "name": "X", "new_name": "Y" }));
    let [y1, y2] = area("Y");
    assert_eq!(copied, [symbol("X"), symbol("Y"), w.clone(), x1, y1.clone(), w_area.clone(), x2, y2.clone()]);
    let deleted = saved(&mut engine, "variant.delete", serde_json::json!({ "editor": "schematic", "name": "X" }));
    assert_eq!(deleted, [symbol("Y"), w, y1, w_area, y2]);
    while engine.undo().is_some() {}
    engine.save().expect("the schematic saves");
    assert_eq!(std::fs::read_to_string(&file).unwrap_or_default(), source);
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn a_bill_of_materials_shows_the_flags_of_the_symbols_and_not_of_their_rule_areas_as_kicad_11_does() {
    use crate::jobs::{ExportSchBom, Job};
    let dir = folder("rule-area-bom");
    let mut job = ExportSchBom::default();
    job.filename = format!("{}/tests/data/kicad11/rule_areas.kicad_sch", env!("CARGO_MANIFEST_DIR"));
    job.fields_ordered = ["Reference", "Value", "${DNP}", "${EXCLUDE_FROM_BOM}", "${EXCLUDE_FROM_SIM}", "${EXCLUDE_FROM_BOARD}"].map(str::to_owned).to_vec();
    job.field_delimiter = ",".to_owned();
    job.string_delimiter = "\"".to_owned();
    job.sort_field = "Reference".to_owned();
    job.variant_names = vec!["W".to_owned()];
    job.base.output_path = dir.join("bom.csv").to_string_lossy().into_owned();
    crate::jobs::sch_bom::run(&Job::ExportSchBom(job)).expect("a bill of materials");
    let written = std::fs::read_to_string(dir.join("bom.csv")).unwrap_or_default();
    std::fs::remove_dir_all(&dir).ok();
    assert_eq!(written.lines().skip(1).collect::<Vec<_>>(), [r#""R1","10k","","","","""#, r#""R3","10k","","","","""#]);
}

#[test]
fn a_variant_plots_its_replacement_symbols_and_sheet_fields_as_kicad_11_draws_them() {
    use crate::jobs::{ExportSchPlot, SchPlotFormat};
    let data = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/data/kicad11");
    let dir = folder("sym-override-plot");
    for name in ["sym_override", "sheet_variant", "sheet_variant_child"] {
        std::fs::copy(data.join(name).with_extension("kicad_sch"), dir.join(name).with_extension("kicad_sch")).expect("the schematic is copied");
    }
    let norm = |svg: String| svg.lines().filter(|line| !line.starts_with("<title>")).map(|line| line.replace("stroke-opacity:1.0000;", "stroke-opacity:1;").replace("stroke-opacity:0.8500;", "stroke-opacity:1;").replace("stroke-dasharray:none;", "") + "\n").collect::<String>();
    for name in ["sym_override", "sheet_variant"] {
        let mut job = ExportSchPlot::new(SchPlotFormat::Svg);
        job.plot.filename = dir.join(name).with_extension("kicad_sch").to_string_lossy().into_owned();
        job.plot.plot_drawing_sheet = false;
        job.plot.variant = "V".to_owned();
        job.base.output_path = format!("{}/", dir.display());
        crate::sch::plot::job::run_export(&job).expect("an SVG plot");
        let written = norm(std::fs::read_to_string(dir.join(name).with_extension("svg")).unwrap_or_default());
        assert_eq!(written, norm(std::fs::read_to_string(data.join(format!("{name}-V.svg"))).expect("the KiCad 11 plot")));
    }
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn schematic_and_symbol_ellipses_plot_as_kicad_11_draws_them_and_save_as_ellipses_after_a_turn() {
    use crate::jobs::{ExportSchPlot, SchPlotFormat};
    let data = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/data/kicad11");
    let dir = folder("sch-ellipses");
    let file = dir.join("sch_ellipses.kicad_sch");
    std::fs::copy(data.join("sch_ellipses.kicad_sch"), &file).expect("the schematic is copied");
    let mut job = ExportSchPlot::new(SchPlotFormat::Svg);
    job.plot.filename = file.to_string_lossy().into_owned();
    job.plot.plot_drawing_sheet = false;
    job.base.output_path = format!("{}/", dir.display());
    crate::sch::plot::job::run_export(&job).expect("an SVG plot");
    let svg = std::fs::read_to_string(dir.join("sch_ellipses.svg")).unwrap_or_default();
    let points: String = svg.lines().filter(|line| line.starts_with("d=\"") || line.starts_with(|c: char| c == '-' || c == 'Z' || c.is_ascii_digit())).map(|line| format!("{line}\n")).collect();
    let mut engine = Engine::open(&file).expect("the schematic opens");
    let call = Call { command: "item.rotate".to_owned(), args: serde_json::json!({ "ids": ["66666666-6666-6666-6666-666666666666"] }) };
    engine.apply_batch(&[call]).expect("the ellipse turns");
    engine.save().expect("the schematic saves");
    let saved = std::fs::read_to_string(&file).unwrap_or_default().split_whitespace().collect::<Vec<_>>().join(" ");
    std::fs::remove_dir_all(&dir).ok();
    assert_eq!(points, std::fs::read_to_string(data.join("sch_ellipses-points.txt")).expect("the KiCad 11 plot"));
    assert!(saved.contains("(major_radius 10) (minor_radius 5) (rotation_angle -70)"), "{saved}");
    assert!(saved.contains("(ellipse_arc private") || saved.contains("(ellipse_arc (center -1 0)"), "{saved}");
}

#[test]
fn schematic_line_end_shapes_plot_as_kicad_11_draws_them_and_stay_with_their_points_after_a_mirror() {
    use crate::jobs::{ExportSchPlot, SchPlotFormat};
    let data = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/data/kicad11");
    let dir = folder("sch-endings");
    let file = dir.join("sch_endings.kicad_sch");
    std::fs::copy(data.join("sch_endings.kicad_sch"), &file).expect("the schematic is copied");
    let mut job = ExportSchPlot::new(SchPlotFormat::Svg);
    job.plot.filename = file.to_string_lossy().into_owned();
    job.plot.plot_drawing_sheet = false;
    job.base.output_path = format!("{}/", dir.display());
    crate::sch::plot::job::run_export(&job).expect("an SVG plot");
    let svg = std::fs::read_to_string(dir.join("sch_endings.svg")).unwrap_or_default();
    let points: String = svg.lines().filter(|line| line.starts_with("d=\"") || line.starts_with(|c: char| c == '-' || c == 'Z' || c.is_ascii_digit())).map(|line| format!("{line}\n")).collect();
    let mut engine = Engine::open(&file).expect("the schematic opens");
    let call = Call { command: "item.mirror".to_owned(), args: serde_json::json!({ "ids": ["40404040-4040-4040-4040-404040404040"], "flip": "left_right" }) };
    engine.apply_batch(&[call]).expect("the arc mirrors");
    engine.save().expect("the schematic saves");
    let saved = std::fs::read_to_string(&file).unwrap_or_default().split_whitespace().collect::<Vec<_>>().join(" ");
    std::fs::remove_dir_all(&dir).ok();
    assert_eq!(points, std::fs::read_to_string(data.join("sch_endings-points.txt")).expect("the KiCad 11 plot"));
    assert!(saved.contains("(start 60 20) (mid 70 30) (end 80 20) (stroke (width 0.3) (type default) ) (start_shape square) (end_shape arrow)"), "{saved}");
    assert!(saved.contains("(start_shape square (stroke (width 0.1) (type solid) ) ) (end_shape arrow (length 2) (width 1.2) )"), "{saved}");
}

#[test]
fn stacked_pin_numbers_plot_in_their_kicad_11_display_mode_and_save_it() {
    use crate::jobs::{ExportSchPlot, SchPlotFormat};
    let data = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/data/kicad11");
    let dir = folder("pin-display");
    let file = dir.join("pin_display.kicad_sch");
    std::fs::copy(data.join("pin_display.kicad_sch"), &file).expect("the schematic is copied");
    let mut job = ExportSchPlot::new(SchPlotFormat::Svg);
    job.plot.filename = file.to_string_lossy().into_owned();
    job.plot.plot_drawing_sheet = false;
    job.base.output_path = format!("{}/", dir.display());
    crate::sch::plot::job::run_export(&job).expect("an SVG plot");
    let svg = std::fs::read_to_string(dir.join("pin_display.svg")).unwrap_or_default();
    let points: String = svg.lines().filter(|line| line.starts_with("<path d=\"") || line.starts_with("<rect") || line.starts_with(|c: char| c == '-' || c == 'Z' || c.is_ascii_digit())).map(|line| format!("{line}\n")).collect();
    let mut engine = Engine::open(&file).expect("the schematic opens");
    let call = Call { command: "item.move".to_owned(), args: serde_json::json!({ "ids": ["77777777-7777-7777-7777-777777777777"], "dx": 2_540_000, "dy": 0 }) };
    engine.apply_batch(&[call]).expect("the symbol moves");
    engine.save().expect("the schematic saves");
    let saved = std::fs::read_to_string(&file).unwrap_or_default().split_whitespace().collect::<Vec<_>>().join(" ");
    std::fs::remove_dir_all(&dir).ok();
    assert_eq!(points, std::fs::read_to_string(data.join("pin_display-points.txt")).expect("the KiCad 11 plot"));
    for kept in ["(number_display first_and_icon) (stack_icon_on_name yes)", "(number_display first_and_count)", "(number_display icon_only)", "(number_display first)"] {
        assert!(saved.contains(kept), "{kept} in {saved}");
    }
}

#[test]
fn images_plot_at_their_kicad_11_size_and_quarter_turn_and_mirror_their_turn_on_save() {
    use crate::jobs::{ExportSchPlot, SchPlotFormat};
    let data = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/data/kicad11");
    let dir = folder("sch-images");
    let file = dir.join("sch_images.kicad_sch");
    std::fs::copy(data.join("sch_images.kicad_sch"), &file).expect("the schematic is copied");
    let mut job = ExportSchPlot::new(SchPlotFormat::Svg);
    job.plot.filename = file.to_string_lossy().into_owned();
    job.plot.plot_drawing_sheet = false;
    job.base.output_path = format!("{}/", dir.display());
    crate::sch::plot::job::run_export(&job).expect("an SVG plot");
    let svg = std::fs::read_to_string(dir.join("sch_images.svg")).unwrap_or_default();
    let images = svg.find("<image").zip(svg.rfind("preserveAspectRatio")).and_then(|(start, last)| svg[last..].find("/>").map(|end| svg[start..last + end + 2].to_owned()));
    let mut engine = Engine::open(&file).expect("the schematic opens");
    let call = Call { command: "item.mirror".to_owned(), args: serde_json::json!({ "ids": ["a0a0a0a0-0000-4000-8000-000000000001"], "flip": "left_right" }) };
    engine.apply_batch(&[call]).expect("the image mirrors");
    engine.save().expect("the schematic saves");
    let saved = std::fs::read_to_string(&file).unwrap_or_default().split_whitespace().collect::<Vec<_>>().join(" ");
    std::fs::remove_dir_all(&dir).ok();
    assert_eq!(images.as_deref(), Some(std::fs::read_to_string(data.join("sch_images-images.txt")).expect("the KiCad 11 plot").as_str()));
    assert!(saved.contains("(rotate -90) (scale 10)") && saved.contains("(rotate 270) (scale 10)"), "{saved}");
}

#[test]
fn board_images_size_by_the_kicad_11_density_and_keep_their_turn_and_opacity_after_a_move() {
    let png = std::fs::read_to_string(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/data/kicad11/sch_images.kicad_sch")).expect("the schematic");
    let data = png.split("(data \"").nth(1).and_then(|rest| rest.split('"').next()).expect("the image data").to_owned();
    let board = format!(
        "(kicad_pcb (version 20261031) (generator \"pcbnew\") (generator_version \"11.0\")\n(general (thickness 1.6)) (paper \"A4\")\n(layers (0 \"F.Cu\" signal) (2 \"B.Cu\" signal) (25 \"Edge.Cuts\" user) (37 \"F.SilkS\" user \"F.Silkscreen\"))\n(setup (pad_to_mask_clearance 0))\n(image (at 50 50) (layer \"F.SilkS\") (rotate 90) (scale 10) (opacity 0.5) (data \"{data}\") (uuid \"b0b0b0b0-0000-4000-8000-000000000001\"))\n)\n"
    );
    let parsed = crate::pcb::parse_board(&board).expect("the board parses");
    let crate::pcb::item::Drawing::ReferenceImage(image) = &parsed.drawings[0] else { panic!("an image") };
    let size = crate::pcb::footprint_bbox::reference_image_bbox(image).size();
    assert_eq!((size.x, size.y), (5_291_667, 7_937_500));
    assert!(parsed.kicad11.as_ref().is_some_and(|origin| origin.unseen().is_empty()));
    let dir = folder("board-images");
    let file = dir.join("images.kicad_pcb");
    std::fs::write(&file, &board).expect("the board is written");
    let mut engine = Engine::open(&file).expect("the board opens");
    let call = Call { command: "item.move".to_owned(), args: serde_json::json!({ "ids": ["b0b0b0b0-0000-4000-8000-000000000001"], "dx": 1_000_000, "dy": 0 }) };
    engine.apply_batch(&[call]).expect("the image moves");
    engine.save().expect("the board saves");
    let saved = std::fs::read_to_string(&file).unwrap_or_default().split_whitespace().collect::<Vec<_>>().join(" ");
    std::fs::remove_dir_all(&dir).ok();
    assert!(saved.contains("(image (at 51 50) (layer \"F.SilkS\") (rotate 90) (scale 10) (opacity 0.5)"), "{saved}");
}

#[test]
fn scaled_footprints_plot_as_kicad_11_draws_them_and_keep_their_scale_when_another_footprint_turns() {
    front_copper_gerber_matches_kicad_11("scaled");
    let source = std::fs::read_to_string(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/data/kicad11/scaled.kicad_pcb")).expect("the board");
    let mut board = crate::pcb::parse_board(&source).expect("the board parses");
    assert!(crate::pcb::footprint_rotate::rotate_footprint(&mut board.footprints[2], crate::pcb::trigo::EdaAngle(90.0), board.design.max_error));
    let flat = |text: &str| text.split_whitespace().collect::<Vec<_>>().join(" ").replace(" )", ")");
    let written = flat(&crate::pcb::write_board(&board));
    for kept in source.lines().skip(5).take(21) {
        assert!(written.contains(&flat(kept).trim_end_matches(')').to_owned()), "{kept} in {written}");
    }
    assert!(written.contains("(scale 1 1)") && written.contains("fp_ellipse"), "{written}");
}

#[test]
fn erc_checks_pin_maps_as_kicad_11_checks_them() {
    erc_matches_kicad_11("pin_erc", "pin_map");
}

#[test]
fn erc_checks_the_replacement_symbols_of_variants_as_kicad_11_checks_them() {
    erc_matches_kicad_11("variant_erc", "variant_symbol");
}

fn erc_matches_kicad_11(name: &str, checks: &str) {
    let data = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/data/kicad11");
    let engine = Engine::open(&data.join(format!("{name}/{name}.kicad_sch"))).expect("the schematic opens");
    let severities = crate::jobs::RPT_SEVERITY_ERROR | crate::jobs::RPT_SEVERITY_WARNING;
    let report = erc_report_file(&erc_input(&engine).expect("a schematic"), severities, Units::Mm, true, false, None).expect("a report");
    let report: serde_json::Value = serde_json::from_str(&report).expect("a JSON report");
    let mut rows: Vec<String> = Vec::new();
    for violation in report["sheets"].as_array().into_iter().flatten().flat_map(|sheet| sheet["violations"].as_array().into_iter().flatten()) {
        let kind = violation["type"].as_str().unwrap_or_default();
        if !kind.starts_with(checks) {
            continue;
        }
        for item in violation["items"].as_array().into_iter().flatten() {
            let position = |axis: &str| item["pos"][axis].as_f64().unwrap_or_default();
            rows.push(format!(
                "{kind} {} {} | {} ({}, {})\n",
                violation["severity"].as_str().unwrap_or_default(),
                violation["description"].as_str().unwrap_or_default(),
                item["description"].as_str().unwrap_or_default(),
                position("x"),
                position("y")
            ));
        }
    }
    rows.sort();
    assert_eq!(rows.concat(), std::fs::read_to_string(data.join(format!("{name}-rc1.txt"))).expect("the KiCad 11 report"));
}

#[test]
fn property_variables_show_built_in_fields_and_custom_properties_as_kicad_11_shows_them() {
    use crate::jobs::{ExportSchPlot, SchPlotFormat};
    let data = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/data/kicad11");
    let expected = |name: &str| std::fs::read_to_string(data.join(name)).expect("the KiCad 11 texts");
    let sorted = |mut texts: Vec<String>| {
        texts.sort_by_key(|text| text.to_lowercase());
        texts
    };
    let lines = |text: String| sorted(text.lines().map(str::to_owned).collect());
    let board = crate::pcb::parse_board(&std::fs::read_to_string(data.join("properties.kicad_pcb")).expect("the board")).expect("the board parses");
    let footprint = &board.footprints[0];
    let texts = footprint.drawings.iter().filter_map(|item| match item {
        crate::pcb::item::Drawing::Text(text) => Some(crate::pcb::text_vars::shown_text(&board, Some(footprint), text, 0)),
        _ => None,
    });
    assert_eq!(sorted(texts.collect()), lines(expected("properties-pcb.txt")));
    let dir = folder("properties");
    let mut job = ExportSchPlot::new(SchPlotFormat::Svg);
    job.plot.filename = data.join("properties.kicad_sch").to_string_lossy().into_owned();
    job.plot.plot_drawing_sheet = false;
    job.base.output_path = format!("{}/", dir.display());
    crate::sch::plot::job::run_export(&job).expect("an SVG plot");
    let svg = std::fs::read_to_string(dir.join("properties.svg")).unwrap_or_default();
    std::fs::remove_dir_all(&dir).ok();
    let mut shown: Vec<String> = svg.split('[').skip(1).filter_map(|rest| Some(format!("[{}]", rest.split_once(']')?.0))).collect();
    shown.sort();
    shown.dedup();
    assert_eq!(sorted(shown), lines(expected("properties-sch.txt")));
}

#[test]
fn a_footprint_height_is_saved_and_stops_only_the_idf_export() {
    let dir = folder("height");
    let file = dir.join("b.kicad_pcb");
    std::fs::copy(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/data/kicad11/properties.kicad_pcb"), &file).expect("the board is copied");
    let engine = Engine::open(&file).expect("the board opens");
    std::fs::remove_dir_all(&dir).ok();
    let mut board = engine.design().pcb().clone();
    assert_eq!(refusal(&board.unread(), Output::Fabrication), None);
    let reply = format!("{:?}", engine.query("board.export_idf", &serde_json::json!({})));
    assert!(reply.contains("R1 has a height"), "{reply}");
    board.footprints[0].height = 4_250_000;
    assert!(crate::pcb::write_board(&board).contains("(height 4.25)"));
    board.kicad11 = None;
    assert!(!crate::pcb::write_board(&board).contains("(height"));
}
