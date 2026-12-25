use rune::{Color, Cursor, El, col, el, row, text};

use super::chrome::{Cut, pressable, scrolled};
use super::frame::{BAR_H, Frame};
use super::keymap::Action;
use super::{State, View, design_blocks, dock, hierarchy, layers_panel, tools};
use crate::theme::{radius, size, space, step, text as ty};

const TABS_H: f32 = space::ROW_H;
const FILTER_SHARE: f32 = 0.4;
const UNDERLINE: f32 = 2.0;
const RIGHT_MIN_W: f32 = 300.0;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum RightTab {
    #[default]
    Properties,
    ViewConfiguration,
}

pub fn arranges(s: &State) -> bool {
    s.professional && !s.manager.shown && matches!(s.ui.view, View::Board | View::Schematic)
}

pub fn messages_below(s: &State) -> bool {
    arranges(s) && dock::checks_open(s)
}

fn right_tab(s: &State) -> RightTab {
    if s.ui.view == View::Board { s.ui.pro_tab } else { RightTab::Properties }
}

pub fn tab_shown(s: &State, tab: RightTab) -> bool {
    dock::stored_open(s, dock::Side::Right) && s.ui.panels && right_tab(s) == tab
}

pub fn toggle_tab(s: &mut State, tab: RightTab) {
    let shown = tab_shown(s, tab);
    s.ui.pro_tab = tab;
    let via = dock::via_of(s);
    dock::set_open(s, dock::Side::Right, !shown, via);
}

pub fn above_canvas(s: &State) -> f32 {
    if s.professional && !s.manager.shown && !crate::project_manager::welcome_shown(s) && s.tour.is_none() { TABS_H } else { 0.0 }
}

pub fn right_width(s: &State, stored: f32) -> f32 {
    if arranges(s) { stored.max(RIGHT_MIN_W) } else { stored }
}

pub fn below_canvas(s: &State) -> f32 {
    if !arranges(s) || crate::project_manager::welcome_shown(s) {
        0.0
    } else if s.ui.view == View::Board && !s.doc.layers.is_empty() {
        space::RAIL_H + TABS_H
    } else {
        space::RAIL_H
    }
}

fn strip_tab(s: &State, key: String, label: &str, on: bool, swatch: Option<Color>, open: impl Fn(&mut State) + 'static) -> El {
    let c = &s.theme.c;
    let face = row().h(TABS_H - UNDERLINE).min_w(0.0).px(step::S2).gap(step::S1H).items_center()
        .children(swatch.map(|fill| el().size(size::STATUS_DOT, size::STATUS_DOT).radius(radius::MARK).fill(fill).a11y_hidden()))
        .child(Cut::Tail.text(label).font(if on { ty::LABEL_STRONG } else { ty::LABEL }).color(if on { c.ink } else { c.ink_muted }).min_w(0.0));
    pressable(col().key(key).h(TABS_H).min_w(0.0).fill(if on { c.overlay } else { c.substrate }), c)
        .cursor(Cursor::Pointer)
        .role("tab")
        .checked(on)
        .label(label.to_owned())
        .on_press_tx(move |s: &mut State, tx| {
            tx.instant();
            open(s);
        })
        .child(face)
        .child(el().h(UNDERLINE).w_full().fill(if on { c.accent } else { Color::TRANSPARENT }))
}

fn strip(s: &State, key: &'static str, label: &'static str, width: f32, tabs: Vec<El>) -> El {
    row().key(key).role("tablist").label(label).h(TABS_H).w(width).fill(s.theme.c.substrate).scroll_x().scroll_edge_fade(24.0).child(row().gap(step::HAIR).children(tabs))
}

pub fn document_tabs(s: &State, frame: &Frame) -> Option<El> {
    if above_canvas(s) <= 0.0 {
        return None;
    }
    let project = if s.doc.project.is_empty() { "Untitled" } else { s.doc.project.as_str() };
    let has_board = !s.doc.layers.is_empty();
    let mut documents: Vec<(View, String, Action)> = Vec::new();
    if s.sheets.is_some() {
        documents.push((View::Schematic, format!("{project}.kicad_sch"), Action::ViewSchematic));
    }
    if has_board {
        documents.push((View::Board, format!("{project}.kicad_pcb"), Action::ViewBoard));
        documents.push((View::Board3d, format!("{project} [3D]"), Action::View3d));
    }
    match s.ui.view {
        View::Gerber => documents.push((View::Gerber, "Gerber viewer".to_owned(), Action::ViewGerber)),
        View::Footprint => documents.push((View::Footprint, "Footprint library".to_owned(), Action::FootprintEditor)),
        View::Symbol => documents.push((View::Symbol, "Symbol library".to_owned(), Action::SymbolEditor)),
        _ => {}
    }
    let tabs = documents.into_iter().map(|(view, name, action)| {
        strip_tab(s, format!("document-tab-{}", view as usize), &name, s.ui.view == view, None, move |s| s.run(action))
    }).collect();
    let [x, y, w, _] = frame.free();
    Some(strip(s, "document-tabs", "Documents", w, tabs).pin(Some(x), Some(y - TABS_H), None, None))
}

pub fn layer_tabs(s: &State, frame: &Frame) -> Option<El> {
    if frame.rail <= space::RAIL_H || s.ui.view != View::Board {
        return None;
    }
    let active = s.doc.active_layer;
    let sets = strip_tab(s, "layer-tab-sets".to_owned(), "LS", false, None, |s| s.run(Action::LayerPresetSwitcher)).help("Layer sets");
    let layers = s.doc.layers.iter().filter(|layer| layer.visible || layer.id == active).map(|layer| {
        let id = layer.id;
        strip_tab(s, format!("layer-tab-{}", id.0), &layer.name, id == active, Some(s.layer_color(id)), move |s| layers_panel::activate(s, id))
    });
    let tabs = std::iter::once(sets).chain(layers).collect();
    let [x, _, w, _] = frame.free();
    Some(strip(s, "layer-tabs", "Layers", w, tabs).pin(Some(x), None, None, Some(space::RAIL_H)))
}

fn board_row(s: &State) -> El {
    let c = &s.theme.c;
    let on = s.ui.view == View::Board;
    let name = format!("{}.kicad_pcb", s.doc.project);
    pressable(row().key("project-board").h(space::ROW_H).mx(step::S1).px(space::ROW_PAD).items_center().radius(radius::ROW).fill(if on { c.accent_wash } else { Color::TRANSPARENT }), c)
        .cursor(Cursor::Pointer)
        .role("button")
        .label(format!("Open {name}"))
        .on_press(|s: &mut State| s.run(Action::ViewBoard))
        .child(Cut::Middle.text(name).font(if on { ty::LABEL_STRONG } else { ty::LABEL }).color(if on { c.ink } else { c.ink_muted }).min_w(0.0))
}

fn panel_title(s: &State, title: &str) -> El {
    let c = &s.theme.c;
    row().h(space::ROW_H).w_full().px(step::S3).items_center().fill(c.raised).child(text(title.to_owned()).font(ty::LABEL_STRONG).color(c.ink))
}

pub fn projects(s: &State, width: f32, height: f32) -> El {
    let boards = !s.doc.layers.is_empty();
    let used = 2.0 * space::ROW_H + if boards { space::ROW_H } else { 0.0 };
    let room = (height - used).max(0.0);
    let documents = if s.ui.view == View::Schematic && s.sheets.is_some() {
        dock::schematic_stack(s, width, room)
    } else {
        col().children(s.sheets.as_ref().map(|sheets| hierarchy::view_in(s, sheets, room))).children(design_blocks::view(s))
    };
    col().key("projects-panel").h(height).min_h(0.0).min_w(0.0)
        .child(panel_title(s, "Projects"))
        .child(row().h(space::ROW_H).px(step::S2).items_center().child(super::titlebar::title_button(s, width - 2.0 * step::S2)))
        .children(boards.then(|| board_row(s)))
        .child(scrolled(col().key("projects-documents").grow(1.0).min_h(0.0).min_w(0.0)).child(documents))
}

fn properties(s: &State, room: f32) -> El {
    col().h(room).min_h(0.0).min_w(0.0)
        .children(tools::route::inspector(s))
        .child(col().grow(1.0).min_h(0.0).min_w(0.0).child(dock::inspector_body(s)))
        .children(tools::filter::panel_in(s, s.ui.now, Some(room * FILTER_SHARE)))
}

fn view_configuration(s: &State, room: f32) -> El {
    let (upper, foot) = layers_panel::split(s, room);
    col().h(room).min_h(0.0).min_w(0.0)
        .child(col().grow(1.0).min_h(0.0).min_w(0.0).child(layers_panel::view(s, upper)))
        .child(layers_panel::foot(s, foot))
}

pub fn right(s: &State, height: f32) -> El {
    let shown = right_tab(s);
    let room = (height - space::ROW_H - TABS_H).max(0.0);
    let (title, body) = match shown {
        RightTab::Properties => ("Properties", properties(s, room)),
        RightTab::ViewConfiguration => ("View Configuration", view_configuration(s, room)),
    };
    let pick = |tab: RightTab, label: &str| strip_tab(s, format!("panel-tab-{label}"), label, shown == tab, None, move |s| s.ui.pro_tab = tab);
    let place = if s.ui.view == View::Board { Action::PlaceFootprint } else { Action::PlaceSymbol };
    let mut tabs = vec![pick(RightTab::Properties, "Properties"), strip_tab(s, "panel-tab-Components".to_owned(), "Components", false, None, move |s| s.run(place))];
    if s.ui.view == View::Board {
        tabs.push(pick(RightTab::ViewConfiguration, "View Configuration"));
    }
    col().key("professional-right").h(height).min_h(0.0).min_w(0.0)
        .child(panel_title(s, title))
        .child(body)
        .child(row().key("panel-tabs").role("tablist").label("Panels").h(TABS_H).w_full().min_w(0.0).gap(step::HAIR).fill(s.theme.c.substrate).children(tabs))
}

pub fn panels_button(s: &State) -> Option<El> {
    const ANCHOR: &str = "status-panels";
    if !arranges(s) {
        return None;
    }
    let c = &s.theme.c;
    let button = row().key(ANCHOR).h(space::RAIL_H - step::S1).px(step::S2).items_center().radius(radius::ROW);
    Some(pressable(button, c)
        .cursor(Cursor::Pointer)
        .role("button")
        .label("Panels")
        .on_press(|s: &mut State| {
            let view = if s.ui.view == View::Board { Action::ToggleLayers } else { Action::ToggleNetNavigator };
            super::palette::menu::toggle_flyout_after(s, ANCHOR, &[Action::ToggleLeftDock, Action::ToggleInspector, view, Action::ToggleChecks, Action::ToggleBottomDock], &[]);
        })
        .child(text("Panels").font(ty::LABEL).color(c.ink)))
}

pub fn side_height(frame: &Frame) -> f32 {
    (frame.window[1] - BAR_H).max(0.0)
}

pub fn bar_height(s: &State) -> f32 {
    if arranges(s) { space::CONTROL + space::BUTTON_GAP } else { 0.0 }
}

pub fn messages_tab(s: &State, on: bool) -> El {
    let c = &s.theme.c;
    pressable(row().key("bottom-tab-messages").h(space::ROW_H).items_center().radius(radius::ROW), c)
        .cursor(Cursor::Pointer)
        .role("button")
        .label("Messages")
        .on_press_tx(|s: &mut State, tx| dock::run_by_key(s, tx.by_keys(), Action::ToggleChecks))
        .child(text("Messages").font(if on { ty::BODY_STRONG } else { ty::BODY }).color(if on { c.ink } else { c.ink_muted }))
}

pub fn messages(s: &State, frame: &Frame) -> El {
    let width = frame.free()[2];
    let height = (frame.dock - space::HEADER_H).max(0.0);
    if s.xray_open() { super::xray::panel(s, width, height) } else { super::checks::right_panel(s, width, height) }
}
