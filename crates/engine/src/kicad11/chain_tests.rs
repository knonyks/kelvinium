use std::path::PathBuf;

use serde_json::{Value, json};

use crate::core::checks::{DrcInput, erc_input, erc_report_file};
use crate::core::{Call, Engine};
use crate::pcb::drc::provider::RunOptions;
use crate::sch::erc::describe::Units;
use crate::sch::write_schematic;

use super::rc1_tests::folder;

const CODES: [&str; 6] = ["length_out_of_range", "skew_out_of_range", "net_chain_length", "net_chain_stub_length", "net_chain_return_path", "net_chain_tuning_profiles"];

pub(super) fn blocks(report: &str, codes: &[&str]) -> String {
    let mut found: Vec<String> = Vec::new();
    for line in report.lines() {
        if line.starts_with('[') || line.is_empty() {
            found.push(String::new());
        }
        if let Some(block) = found.last_mut().filter(|_| line.starts_with(['[', ' '])) {
            *block += line;
            block.push('\n');
        }
    }
    found.retain(|block| codes.iter().any(|code| block.starts_with(&format!("[{code}]"))));
    found.sort();
    found.concat()
}

fn findings(name: &str, change: impl Fn(String) -> String) -> (Engine, String) {
    let dir = folder(name);
    let data = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/data/kicad11/net_chains");
    for extension in ["kicad_pcb", "kicad_pro", "kicad_dru"] {
        let text = std::fs::read_to_string(data.join("net_chains").with_extension(extension)).expect("the test data");
        std::fs::write(dir.join("net_chains").with_extension(extension), change(text)).expect("the copy is written");
    }
    let engine = Engine::open(&dir.join("net_chains.kicad_pcb")).expect("the board opens");
    let options = RunOptions { units: crate::libeval::units::EdaUnits::Mm, report_all_track_errors: false, test_footprints: false };
    let severities = crate::jobs::RPT_SEVERITY_ERROR | crate::jobs::RPT_SEVERITY_WARNING;
    let report = DrcInput::new(&engine).expect("a board").report(options, severities, false, None).expect("a report").replace('\r', "");
    std::fs::remove_dir_all(&dir).ok();
    let found = blocks(&report, &CODES);
    (engine, found)
}

fn without_pads(text: String) -> String {
    text.split(" (terminal_pad ").enumerate().map(|(index, part)| if index == 0 { part } else { part.split_once(')').map_or(part, |(_, rest)| rest) }).collect()
}

#[test]
fn net_chain_rules_report_what_kicad_11_reports() {
    let (_, found) = findings("chains-rc1", without_pads);
    assert_eq!(found, include_str!("../../tests/data/kicad11/net_chains-rc1.txt"));
}

#[test]
fn net_chains_with_end_pads_are_measured_along_the_trunk_and_saved_whole() {
    let (mut engine, found) = findings("chains-pads", |text| text);
    let written = crate::pcb::write_board(engine.design().pcb());
    assert_eq!(written.matches("(terminal_pad").count(), 4, "{written}");
    let of = |code: &str| found.lines().filter(|line| line.starts_with(&format!("[{code}")) && line.contains("CLK_A")).map(str::to_owned).collect::<Vec<_>>();
    assert_eq!(
        of("net_chain_stub"),
        ["[net_chain_stub_length]: Stub length (4.0000 mm) out of range for net chain 'CLK_A'."],
        "{found}"
    );
    assert!(found.contains("(rule 'len' max length 50.0000 mm; actual 63.1600 mm)"), "{found}");

    let pad = |engine: &Engine, net: &str| {
        let board = engine.design().pcb();
        board.footprints.iter().flat_map(|footprint| &footprint.pads).find(|pad| board.nets[pad.net as usize] == net).expect("a pad").uuid
    };
    let ends = |engine: &Engine| engine.design().pcb().legacy.net_chains.iter().find(|chain| chain.name == "/bus/C").expect("the chain").pads;
    let end = pad(&engine, "C_1");
    let set = |end: &str| Call { command: "board.set_terminal_pad".to_owned(), args: json!({ "pad": pad(&engine, "C_1").to_string(), "end": end }) };
    let (first, second) = (set("a"), set("b"));
    engine.apply_batch(&[first]).expect("the end is set");
    assert_eq!(ends(&engine), [Some(end), None]);
    assert!(engine.apply_batch(&[second]).is_err());
    engine.undo();
    assert_eq!(ends(&engine), [None, None]);
}

#[test]
fn schematic_net_chains_reach_the_netlist_and_the_checks_as_in_kicad_11() {
    let data = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/data/kicad11");
    let file = data.join("sch_net_chains/chain.kicad_sch");
    let netlist = crate::sch::netlist::export_file(&file, crate::jobs::SchNetlistFormat::KicadSexpr, &[]).expect("a netlist").replace('\r', "");
    let nets = &netlist[netlist.find("\t(nets\n").expect("the nets")..];
    assert_eq!(nets, include_str!("../../tests/data/kicad11/sch_net_chains-rc1.net"));
    let engine = Engine::open(&file).expect("the schematic opens");
    let severities = crate::jobs::RPT_SEVERITY_ERROR | crate::jobs::RPT_SEVERITY_WARNING;
    let report = erc_report_file(&erc_input(&engine).expect("a schematic"), severities, Units::Mm, false, false, None).expect("a report").replace('\r', "");
    assert_eq!(blocks(&report, &["pin_to_pin", "power_pin_not_driven", "pin_not_driven"]), include_str!("../../tests/data/kicad11/sch_net_chains-rc1.txt"));
}

#[test]
fn updating_the_board_from_the_schematic_carries_the_net_chains_and_undo_takes_them_back() {
    let dir = folder("chains-update");
    let data = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/data/kicad11/sch_net_chains");
    for name in ["chain.kicad_sch", "sub.kicad_sch", "chain.kicad_pro"] {
        std::fs::copy(data.join(name), dir.join(name)).expect("the test data");
    }
    let id = |number: usize| format!("00000000-0000-4000-8000-{number:012}");
    let footprint = |(at, (reference, pads)): (usize, (&str, usize))| {
        let pads: String = (1..=pads).map(|pad| format!("(pad \"{pad}\" smd rect (at {pad} 0) (size 0.5 0.5) (layers \"F.Cu\") (uuid \"{}\"))", id(at * 10 + pad))).collect();
        format!("(footprint \"T:{reference}\" (layer \"F.Cu\") (uuid \"{}\") (at {} 0) (property \"Reference\" \"{reference}\" (at 0 0 0) (layer \"F.SilkS\")) (property \"Value\" \"\" (at 0 0 0) (layer \"F.Fab\")) {pads})\n", id(at * 10), at * 10)
    };
    let footprints: String = [("J1", 1), ("R1", 2), ("R2", 2), ("J2", 1)].into_iter().enumerate().map(footprint).collect();
    let board = format!("(kicad_pcb (version 20261031) (generator \"pcbnew\") (generator_version \"11.0\") (general (thickness 1.6)) (paper \"A4\") (layers (0 \"F.Cu\" signal) (2 \"B.Cu\" signal) (5 \"F.SilkS\" user) (35 \"F.Fab\" user)) (net 0 \"\")\n{footprints})\n");
    std::fs::write(dir.join("chain.kicad_pcb"), board).expect("the board is written");
    let mut engine = Engine::open(&dir.join("chain.kicad_pro")).expect("the project opens");
    let update = Call { command: "board.update_from_schematic".to_owned(), args: serde_json::json!({ "relink_footprints": true, "replace_footprints": false }) };
    engine.apply_batch(&[update]).expect("the board follows the schematic");
    let written = crate::pcb::write_board(engine.design().pcb()).split_whitespace().collect::<Vec<_>>().join(" ").replace("( ", "(").replace(" )", ")");
    let class = engine.project.as_ref().and_then(|project| project.file.get("net_settings.net_chain_netclasses.CLK")).cloned();
    let undone = engine.undo().is_some();
    std::fs::remove_dir_all(&dir).ok();
    let clock = format!("(net_chain (name \"CLK\") (members (net \"/A1\") (net \"Net-(J2-~)\") (net \"/A2\")) (terminal_pad \"{}\") (terminal_pad \"{}\"))", id(1), id(31));
    assert!(written.contains(&clock), "{written}");
    assert_eq!(class, Some("Fast".into()));
    assert!(undone && engine.design().pcb().legacy.net_chains.is_empty());
}

#[test]
fn net_chains_of_a_schematic_are_made_and_edited_and_undo_gives_the_file_back() {
    let dir = folder("chains-edit");
    let data = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/data/kicad11/sch_net_chains");
    for name in ["chain.kicad_sch", "sub.kicad_sch", "chain.kicad_pro"] {
        std::fs::copy(data.join(name), dir.join(name)).expect("the test data");
    }
    let file = dir.join("chain.kicad_sch");
    let mut engine = Engine::open(&dir.join("chain.kicad_pro")).expect("the project opens");
    let written = |engine: &Engine| write_schematic(&engine.design().schematic().screens[0].screen);
    let before = written(&engine);
    let chains = |engine: &Engine| engine.query("schematic.net_chains", &json!({})).expect("the net chains");
    let clock = chains(&engine)["chains"].as_array().expect("a list").iter().find(|chain| chain["name"] == "CLK").expect("the clock").clone();
    let call = |command: &str, args: Value| Call { command: command.to_owned(), args };

    engine.apply_batch(&[call("net_chain.delete", json!({ "name": "CLK" }))]).expect("the chain goes");
    let possible = chains(&engine)["possible"].as_array().expect("a list").iter().find(|chain| chain["from"] == clock["from"]).expect("the nets are free").clone();
    assert_eq!((&possible["name"], &possible["nets"], &possible["to"]), (&json!("A1"), &clock["nets"], &clock["to"]));
    let again = json!({ "from": clock["from"], "to": clock["to"], "name": "CLK", "net_class": clock["net_class"], "chain_class": clock["chain_class"], "color": clock["color"] });
    engine.apply_batch(&[call("net_chain.create", again.clone())]).expect("the chain is back");
    assert!(engine.apply_batch(&[call("net_chain.create", again)]).is_err());
    std::fs::write(&file, written(&engine)).expect("the schematic is written");
    let netlist = crate::sch::netlist::export_file(&file, crate::jobs::SchNetlistFormat::KicadSexpr, &[]).expect("a netlist").replace('\r', "");
    assert_eq!(&netlist[netlist.find("\t(nets\n").expect("the nets")..], include_str!("../../tests/data/kicad11/sch_net_chains-rc1.net"));

    engine.apply_batch(&[call("net_chain.edit", json!({ "name": "CLK", "new_name": "CLOCK", "to": "R2.1", "chain_class": "Slow" })), call("reference.rename", json!({ "names": { "J1": "J77" } }))]).expect("the chain changes");
    let text = written(&engine).split_whitespace().collect::<Vec<_>>().join(" ");
    assert!(text.contains("(net_chain \"CLOCK\" (from \"J77\" \"1\") (to \"R2\" \"1\")"), "{text}");
    let class = engine.project.as_ref().and_then(|project| project.file.get("net_settings.net_chain_classes")).cloned();
    assert_eq!(class.expect("the classes")["CLOCK"], "Slow");

    let last = clock["nets"].as_array().expect("nets").iter().find(|net| net.as_str().is_some_and(|net| net.starts_with("Net-"))).expect("the net of J2").clone();
    engine.apply_batch(&[call("net_chain.remove_net", json!({ "net": last }))]).expect("the net goes");
    assert!(written(&engine).contains("(passthrough block)"));
    assert!(!chains(&engine)["chains"].to_string().contains(last.as_str().expect("a name")));
    assert!(engine.apply_batch(&[call("net_chain.remove_net", json!({ "net": "/A1" }))]).is_err());

    while engine.undo().is_some() {}
    std::fs::remove_dir_all(&dir).ok();
    assert_eq!(written(&engine), before);
}
