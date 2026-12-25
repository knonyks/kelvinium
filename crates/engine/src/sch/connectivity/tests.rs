// Port of KiCad 10.0.8 qa/tests/eeschema/test_bus_parsing.cpp and qa/tests/eeschema/test_connectivity_algo.cpp.

use std::collections::BTreeMap;
use std::path::PathBuf;

use super::connection::{parse_bus_group, parse_bus_vector};
use super::design::Design;
use super::items::ItemType;
use super::netclass::for_each_bus_member;
use crate::sch::eeschema_helpers::{LoadedSchematic, load_schematic};
use crate::sch::netlist::Netlist;
use crate::sch::screen::SchItem;

fn parsed(name: &str, members: &[&str]) -> Option<(String, Vec<String>)> {
    Some((name.to_string(), members.iter().map(|m| m.to_string()).collect()))
}

fn bus_members(pattern: &str) -> Vec<String> {
    let mut members = Vec::new();
    for_each_bus_member(pattern, &mut |member| members.push(member.to_string()));
    members
}

#[test]
fn parses_bus_vectors() {
    assert_eq!(parse_bus_vector("D_{[1..2]}"), parsed("D", &["D1", "D2"]));
    assert_eq!(parse_bus_vector("Data Bus[1..4]"), None);
    assert_eq!(parse_bus_vector("Data\\ Bus[1..2]"), parsed("Data Bus", &["Data Bus1", "Data Bus2"]));
    assert_eq!(parse_bus_vector("\"Data Bus\"[1..2]"), parsed("Data Bus", &["Data Bus1", "Data Bus2"]));
    assert_eq!(parse_bus_vector("bus_~{label}[0..2]"), parsed("bus_~{label}", &["bus_~{label}0", "bus_~{label}1", "bus_~{label}2"]));
    assert_eq!(parse_bus_vector("bus_^{label}[0..2]"), parsed("bus_^{label}", &["bus_^{label}0", "bus_^{label}1", "bus_^{label}2"]));
    assert_eq!(parse_bus_vector("bus__{label}[0..2]"), parsed("bus__{label}", &["bus__{label}0", "bus__{label}1", "bus__{label}2"]));
    assert_eq!(parse_bus_vector("I^{2}C[0..1]"), parsed("I^{2}C", &["I^{2}C0", "I^{2}C1"]));
}

#[test]
fn parses_bus_groups() {
    assert_eq!(parse_bus_group("MEM{D_{[1..2]} ~{LATCH}}"), parsed("MEM", &["D_{[1..2]}", "~{LATCH}"]));
    assert_eq!(parse_bus_group("My Bus{NET1 NET2}"), None);
    assert_eq!(parse_bus_group("My\\ Bus{NET1 NET2}"), parsed("My Bus", &["NET1", "NET2"]));
    assert_eq!(parse_bus_group("\"My Bus\"{NET1 NET2}"), parsed("My Bus", &["NET1", "NET2"]));
    assert_eq!(parse_bus_group("BUS{Net\\ One Net\\ Two}"), parsed("BUS", &["Net\\ One", "Net\\ Two"]));
    assert_eq!(parse_bus_group("BUS{\"Net One\" \"Net Two\"}"), parsed("BUS", &["Net\\ One", "Net\\ Two"]));
    assert_eq!(parse_bus_group("BUS{\"Net One\" Net\\ Two PLAIN}"), parsed("BUS", &["Net\\ One", "Net\\ Two", "PLAIN"]));
    assert_eq!(parse_bus_group("bus_~{label}{net1 net2}"), parsed("bus_~{label}", &["net1", "net2"]));
    assert_eq!(parse_bus_group("bus_^{label}{net1 net2}"), parsed("bus_^{label}", &["net1", "net2"]));
    assert_eq!(parse_bus_group("bus__{label}{net1 net2}"), parsed("bus__{label}", &["net1", "net2"]));
    assert_eq!(parse_bus_group("MEM{~{CAS} ~{RAS} ~{WE} A[2..0]}"), parsed("MEM", &["~{CAS}", "~{RAS}", "~{WE}", "A[2..0]"]));
    assert_eq!(parse_bus_group("I^{2}C{SDA SCL}"), parsed("I^{2}C", &["SDA", "SCL"]));
}

#[test]
fn expands_bus_members() {
    assert_eq!(bus_members("BUS{\"Data Bus\"[1..2] PLAIN}"), ["Data Bus1", "Data Bus2", "PLAIN"]);
    assert_eq!(bus_members("BUS{Data\\ Bus[1..2] PLAIN}"), ["Data Bus1", "Data Bus2", "PLAIN"]);
    assert_eq!(bus_members("MEM{~{CAS} ~{RAS} A[0..1]}"), ["~{CAS}", "~{RAS}", "A0", "A1"]);
    assert_eq!(bus_members("I^{2}C{SDA SCL}"), ["SDA", "SCL"]);
}

fn load(file: &str) -> LoadedSchematic {
    let reference = std::env::var("KELVIN_REF").expect("KELVIN_REF names the reference directory");
    let path: PathBuf = [reference.as_str(), "kicad/qa/data/eeschema", file].iter().collect();
    load_schematic(&path).expect("the test schematic loads")
}

#[test]
fn issue17771_implicit_bus_members_connect_across_the_hierarchy() {
    let loaded = load("issue17771/issue1771.kicad_sch");
    let design = Design::new(&loaded.schematic, loaded.top_names.clone(), BTreeMap::new());
    let netlist = Netlist::new(&loaded, &design);
    let graph = &netlist.graph;
    let mut net_codes: BTreeMap<String, i32> = BTreeMap::new();
    for ((_, code), subgraphs) in graph.net_map.iter() {
        for &sg in subgraphs {
            let sheet = graph.subgraphs[sg].sheet;
            for &item in &graph.subgraphs[sg].items {
                let g = graph.item(item);
                if g.ty == ItemType::Pin {
                    let reference = design.symbol_ref(g.screen, design.symbol(g.screen, g.index), sheet, false);
                    if ["TP101", "TP102", "TP401", "TP402"].contains(&reference.as_str()) {
                        net_codes.insert(reference, *code);
                    }
                }
            }
        }
    }
    assert_eq!(net_codes.len(), 4);
    assert_eq!(net_codes["TP101"], net_codes["TP401"]);
    assert_eq!(net_codes["TP102"], net_codes["TP402"]);
}

#[test]
fn operating_point_pins_follow_the_simulation_model() {
    use crate::sch::plot::xref_tests::OPERATING_POINT_CASES;
    let loaded = load("spice_netlists/npn_ce_amp/npn_ce_amp.kicad_sch");
    let design = Design::new(&loaded.schematic, loaded.top_names.clone(), BTreeMap::new());
    let sheet = loaded.hierarchy[0];
    let screen = design.sheets[sheet].screen;
    for (reference, token, expected) in OPERATING_POINT_CASES {
        let symbol = loaded.schematic.screens[screen]
            .screen
            .items
            .iter()
            .find_map(|item| match item {
                SchItem::Symbol(symbol) if design.symbol_ref(screen, symbol, sheet, false) == reference => Some(symbol),
                _ => None,
            })
            .expect("the schematic places the symbol");
        let mut token_text = token.to_string();
        assert!(design.resolve_symbol_var(screen, symbol, sheet, &mut token_text, 0));
        assert_eq!(token_text, expected, "{reference} ${{{token}}}");
    }
}

#[test]
fn stacked_pin_numbers_keep_escaped_commas_dashes_and_brackets_as_kicad_11_reads_them() {
    let expand = |name: &str| super::items::expand_stacked_pin_notation(name);
    let owned = |names: &[&str]| names.iter().map(|name| name.to_string()).collect::<Vec<_>>();
    assert_eq!(expand(r"[1\,2, 3]"), (owned(&["1,2", "3"]), true));
    assert_eq!(expand(r"[A\-1,B\]]"), (owned(&["A-1", "B]"]), true));
    assert_eq!(expand(r"[A\B,C]"), (owned(&[r"A\B", "C"]), true));
    assert_eq!(expand(r"[P1-P3,\\]"), (owned(&["P1", "P2", "P3", r"\"]), true));
    assert_eq!(expand("[3-1]"), (owned(&["[3-1]"]), false));
    let data = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/data/kicad11");
    let written = crate::sch::netlist::export_file(&data.join("stacked_escapes.kicad_sch"), crate::jobs::SchNetlistFormat::KicadSexpr, &[]).expect("a netlist");
    let nets = &written[written.find("\t(nets").expect("the nets")..];
    assert_eq!(nets, std::fs::read_to_string(data.join("stacked_escapes-nets.txt")).expect("the KiCad 11 nets"));
}
