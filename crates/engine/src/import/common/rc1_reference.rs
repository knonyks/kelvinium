use std::collections::HashMap;
use std::path::PathBuf;

use crate::pcb::board::Board;
use crate::pcb::footprint::Footprint;

pub fn data(folder: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/data/kicad11").join(folder)
}

fn quoted(text: &str) -> Vec<&str> {
    text.split('"').skip(1).step_by(2).collect()
}

fn describe(id: &str, contents: &HashMap<&str, String>, members: &HashMap<&str, Vec<&str>>) -> String {
    match members.get(id) {
        Some(inner) => {
            let mut inner: Vec<String> = inner.iter().map(|id| describe(id, contents, members)).collect();
            inner.sort_unstable();
            format!("group of [{}]", inner.join("; "))
        }
        None => contents.get(id).cloned().unwrap_or_else(|| format!("an item outside the file: {id}")),
    }
}

fn items(text: &str) -> Vec<String> {
    let mut contents = HashMap::new();
    let mut members = HashMap::new();
    let mut plain = Vec::new();
    let mut ids = Vec::new();
    for block in text.trim_end().trim_end_matches(')').split("\n\t(").filter(|block| !block.starts_with("setup")) {
        let id = block.lines().find_map(|line| line.strip_prefix("\t\t(uuid \"")).and_then(|rest| rest.split('"').next());
        if let Some((_, list)) = block.split_once("(members") {
            members.insert(id.expect("a group has an id"), quoted(list));
        } else {
            let kept: Vec<&str> = block.lines().filter(|line| !line.trim_start().starts_with("(uuid ")).collect();
            let kept = kept.join("\n");
            let mut parts: Vec<&str> = kept.trim_end_matches(['\n', '\t', ')']).split("\n\t\t(").collect();
            parts[1..].sort_unstable();
            let content = parts.join("\n\t\t(");
            if let Some(id) = id {
                contents.insert(id, content.clone());
            }
            plain.push(content);
        }
        ids.extend(id);
    }
    plain.extend(ids.iter().filter(|id| members.contains_key(*id)).map(|id| describe(id, &contents, &members)));
    plain.sort_unstable();
    plain
}

fn assert_same_items(ours: &str, theirs: &str) {
    let (ours, theirs) = (items(ours), items(theirs));
    for (ours, theirs) in ours.iter().zip(&theirs) {
        assert_eq!(ours, theirs);
    }
    assert_eq!(ours.len(), theirs.len());
}

pub fn assert_same_board(imported: &Board, reference: &str) {
    let mut expected = crate::pcb::parse_board(reference).expect("the KiCad 11 board parses");
    expected.kicad11 = None;
    for footprint in &mut expected.footprints {
        footprint.kicad11 = None;
    }
    assert_same_items(&crate::pcb::write_board(imported), &crate::pcb::write_board(&expected));
}

pub fn assert_same_footprint(imported: &Footprint, reference: &str) {
    let mut expected = crate::pcb::parse_footprint(reference).expect("the KiCad 11 footprint parses");
    expected.kicad11 = None;
    assert_same_items(&crate::pcb::write_footprint(imported), &crate::pcb::write_footprint(&expected));
}
