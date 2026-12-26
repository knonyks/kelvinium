use std::path::PathBuf;

use serde_json::{Value, json};

use crate::core::checks::{erc_input, erc_report_file};
use crate::core::{Call, Engine};
use crate::sch::annotate::symbol_ref;
use crate::sch::erc::describe::Units;
use crate::sch::screen::SchItem;

use super::chain_tests::blocks;
use super::rc1_tests::folder;

const RIGHT: &str = "00000000-0000-4000-8000-000000000003";

fn references(engine: &Engine) -> Vec<Vec<String>> {
    let schematic = engine.design().schematic();
    let on = |path: &crate::sch::hierarchy::SheetPath| {
        let items = schematic.screens[path.screen].screen.items.iter();
        items.filter_map(|item| if let SchItem::Symbol(symbol) = item { Some(symbol_ref(symbol, &path.path)) } else { None }).collect::<Vec<_>>()
    };
    schematic.hierarchy.iter().map(on).filter(|list| !list.is_empty()).collect()
}

fn findings(engine: &Engine) -> String {
    let severities = crate::jobs::RPT_SEVERITY_ERROR | crate::jobs::RPT_SEVERITY_WARNING;
    let report = erc_report_file(&erc_input(engine).expect("a schematic"), severities, Units::Mm, false, false, None).expect("a report");
    blocks(&report.replace('\r', ""), &["ref_suffix_mismatch", "duplicate_sheet_suffix"])
}

#[test]
fn parts_of_a_reused_sheet_share_a_number_and_take_the_suffix_of_their_sheet() {
    let dir = folder("suffix");
    let data = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/data/kicad11/sheet_suffix");
    for name in ["suffix.kicad_sch", "part.kicad_sch", "suffix.kicad_pro"] {
        std::fs::copy(data.join(name), dir.join(name)).expect("the test data");
    }
    let mut engine = Engine::open(&dir.join("suffix.kicad_pro")).expect("the project opens");
    let call = |command: &str, args: Value| [Call { command: command.to_owned(), args }];
    let channel = |text: &str| call("field.set", json!({ "id": RIGHT, "field": "CH", "text": text }));
    let before = references(&engine);
    let mut found = findings(&engine).replace("Symbol R4 [", "Symbol R4_L [");

    engine.apply_batch(&call("schematic.annotate", json!({ "scope": "all" }))).expect("the parts are numbered");
    let [left, right] = &references(&engine)[..] else { panic!("two sheets") };
    assert_eq!(left, &["R1_L", "R2_L", "R4_L", "R3_L"]);
    assert_eq!(right, &["R1_R", "R2_R", "R4_R", "R3_R"]);
    assert_eq!(findings(&engine), "");

    engine.apply_batch(&channel("X9")).expect("the channel changes");
    assert_eq!(references(&engine)[1], ["R1_X9", "R2_X9", "R4_X9", "R3_X9"]);
    engine.apply_batch(&call("schematic.annotate", json!({ "scope": "all", "reset": true }))).expect("the parts are numbered again");
    assert_eq!(references(&engine), [["R1_L", "R2_L", "R3_L", "R4_L"], ["R1_X9", "R2_X9", "R3_X9", "R4_X9"]]);

    let series = json!({ "id": RIGHT, "field": "Reference Suffix", "text": "_M09" });
    let copy = call("item.duplicate", json!({ "ids": [RIGHT] }));
    engine.apply_batch(&[&call("field.set", series)[..], &copy].concat()).expect("the sheet is copied");
    assert_eq!(references(&engine)[2], ["R1_M10", "R2_M10", "R3_M10", "R4_M10"]);
    assert!(engine.undo().is_some());

    engine.apply_batch(&channel("L")).expect("the channel changes");
    found += &findings(&engine);
    assert_eq!(found, include_str!("../../tests/data/kicad11/sheet_suffix-rc1.txt"));
    assert!(engine.apply_batch(&call("schematic.annotate", json!({ "scope": "all" }))).is_err());

    engine.apply_batch(&call("schematic_annotation.set", json!({ "reused_sheet_suffixes": false }))).expect("the mode goes off");
    assert_eq!(references(&engine), [["R1", "R2", "R3", "R4"], ["R1", "R2", "R3", "R4"]]);
    while engine.undo().is_some() {}
    std::fs::remove_dir_all(&dir).ok();
    assert_eq!(references(&engine), before);
}
