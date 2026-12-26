// Port of KiCad 10.0.8 pcbnew/tools/pcb_selection_tool.cpp (SelectUnconnected, GrabUnconnected, DeselectNet): the footprints at the ends of the ratsnest lines join the selection, the nearest ones are grabbed and moved, and the items of the selected nets leave the selection.

use kelvin_engine::kiid::Kiid;
use serde_json::json;

use super::{board, select, start_move};
use crate::shell::{State, View};

fn footprints(s: &State, query: &str) -> Vec<Kiid> {
    let Some(engine) = s.engine.as_ref() else { return Vec::new() };
    let ids: Vec<String> = s.selected.iter().map(ToString::to_string).collect();
    let Ok(reply) = engine.query(query, &json!({ "ids": ids })) else { return Vec::new() };
    reply["items"].as_array().into_iter().flatten().filter_map(|id| id.as_str().and_then(Kiid::parse)).collect()
}

pub fn select(s: &mut State) {
    if s.ui.view != View::Board {
        return;
    }
    let mut selection = std::collections::HashSet::clone(&s.selected);
    selection.extend(footprints(s, "board.select_unconnected"));
    s.set_selection(selection);
}

pub fn grab(s: &mut State) {
    if s.ui.view != View::Board || s.tools.active.is_some() {
        return;
    }
    let grabbed = footprints(s, "board.grab_unconnected");
    if grabbed.is_empty() {
        return;
    }
    s.set_selection(grabbed.into_iter().collect());
    start_move(s);
}

pub fn deselect_net(s: &mut State) {
    if s.ui.view != View::Board {
        return;
    }
    if s.shown_selection().is_empty()
        && let Some(point) = s.ui.pointer
    {
        select::select_point(s, point, select::Modifiers::default());
    }
    let ids = board::net_items(s, false);
    let mut selection = std::collections::HashSet::clone(&s.selected);
    selection.retain(|id| !ids.contains(id));
    s.set_selection(selection);
}
