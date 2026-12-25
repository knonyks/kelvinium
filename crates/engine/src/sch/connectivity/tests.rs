// Port of KiCad 10.0.8 qa/tests/eeschema/test_bus_parsing.cpp and qa/tests/eeschema/test_connectivity_algo.cpp.

use super::connection::{parse_bus_group, parse_bus_vector};
use super::netclass::for_each_bus_member;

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
