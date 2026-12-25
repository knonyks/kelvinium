use rune::{Color, El, Key, KeyEvent, Span, Tx};

use super::super::super::{State, tools};
use super::super::menubar::{professional, menu_rows};
use super::{Menu, Row, SHEETS, first_item, open_level, pick};

pub fn caption(label: &str) -> (String, Option<(usize, usize)>) {
    let shown = crate::shell::chrome::ellipsis(label);
    let Some(at) = shown.find('&') else { return (shown, None) };
    let Some(letter) = shown[at + 1..].chars().next() else { return (shown, None) };
    let mut out = shown.clone();
    out.remove(at);
    (out, Some((at, at + letter.len_utf8())))
}

pub fn underlined(caption_el: El, range: Option<(usize, usize)>, color: Color) -> El {
    match range {
        Some((start, end)) => caption_el.spans(vec![Span::new(start, end).underline(color)]),
        None => caption_el,
    }
}

fn letter_of(label: &str) -> Option<char> {
    let (shown, range) = caption(label);
    range.and_then(|(start, _)| shown[start..].chars().next()).map(|c| c.to_ascii_lowercase())
}

fn row_letter(row: &Row) -> Option<char> {
    match row {
        Row::Item { label, .. } => letter_of(label),
        Row::Submenu { title, .. } => letter_of(title),
        _ => None,
    }
}

fn plain_letter(ev: &KeyEvent) -> Option<char> {
    if ev.mods.ctrl || ev.mods.alt || ev.mods.cmd || ev.mods.logo {
        return None;
    }
    let typed = match &ev.key {
        Key::Text(text) => text.chars().next().filter(|_| text.chars().count() == 1),
        Key::Command(c) => Some(*c),
        _ => None,
    }?;
    typed.is_ascii_alphanumeric().then(|| typed.to_ascii_lowercase())
}

fn rows_at(menu: &Menu, level: u8) -> Option<&[Row]> {
    fn open(rows: &[Row], at: Option<usize>) -> Option<&[Row]> {
        match at.and_then(|i| rows.get(i)) {
            Some(Row::Submenu { rows, .. }) => Some(rows.as_slice()),
            _ => None,
        }
    }
    match level {
        0 => Some(&menu.rows),
        1 => open(&menu.rows, menu.open),
        _ => open(open(&menu.rows, menu.open)?, menu.open_sub),
    }
}

pub(super) fn key(s: &mut State, level: u8, ev: &KeyEvent, tx: &mut Tx) -> bool {
    let Some(typed) = plain_letter(ev) else { return false };
    let Some(rows) = s.palette.menu.as_ref().and_then(|menu| rows_at(menu, level)) else { return false };
    let Some(i) = rows.iter().position(|row| row_letter(row) == Some(typed)) else { return false };
    let chosen = match &rows[i] {
        Row::Item { pick: choice, disabled: None, .. } => Some(choice.clone()),
        _ => None,
    };
    let opens = matches!(rows[i], Row::Submenu { .. }) && level < 2;
    if opens {
        open_level(s, level, i, tx);
    } else if let Some(choice) = chosen {
        pick(s, &choice, tx);
    }
    true
}

pub(in crate::shell) fn popup_key(s: &mut State, ev: &KeyEvent, tx: &mut Tx) -> bool {
    if !s.professional || tools::any_active(s) || s.palette.menu.is_some() {
        return false;
    }
    let Some((_, items)) = plain_letter(ev).and_then(|typed| professional::popup(s, typed)) else { return false };
    let rows = menu_rows(s, items);
    if rows.is_empty() {
        return false;
    }
    let at = s.ui.pointer_window.unwrap_or([0.0, 0.0]);
    tx.focus_when_shown(format!("{}-{}", SHEETS[0], first_item(&rows)), true);
    s.palette.menu = Some(Menu { at, rows, open: None, open_sub: None, clear: None, anchor: None });
    true
}

const BAR_KEYS: [&str; 12] = ["menu-bar-0", "menu-bar-1", "menu-bar-2", "menu-bar-3", "menu-bar-4", "menu-bar-5", "menu-bar-6", "menu-bar-7", "menu-bar-8", "menu-bar-9", "menu-bar-10", "menu-bar-11"];

pub(in crate::shell) fn open_bar_menu(s: &mut State, at: usize) -> Option<usize> {
    let menu = professional::bar(s)?.get(at)?;
    if s.palette.menu.as_ref().is_some_and(|open| open.anchor == Some(BAR_KEYS[at])) {
        s.palette.menu = None;
        return None;
    }
    let rows = menu_rows(s, menu.1);
    let first = first_item(&rows);
    s.palette.menu = Some(Menu { at: [0.0, 0.0], rows, open: None, open_sub: None, clear: None, anchor: Some(BAR_KEYS[at]) });
    Some(first)
}

fn open_from_bar(s: &mut State, at: usize, tx: &mut Tx) {
    if let Some(first) = open_bar_menu(s, at) {
        tx.focus_when_shown(format!("{}-{first}", SHEETS[0]), true);
    }
}

pub(in crate::shell) fn menu_bar(s: &State, menus: &'static [super::super::menubar::Menu]) -> El {
    use rune::{Cursor, row, text};
    let c = &s.theme.c;
    let items = menus.iter().zip(BAR_KEYS).enumerate().map(|(at, (menu, key))| {
        let (shown, underline) = caption(menu.0);
        let open = s.palette.menu.as_ref().is_some_and(|menu| menu.anchor == Some(key));
        row()
            .key(key)
            .h(crate::theme::space::ROW_H)
            .px(8.0)
            .items_center()
            .radius(crate::theme::radius::ROW)
            .fill(if open { c.active } else { Color::TRANSPARENT })
            .hover(c.hover)
            .press(c.pressed)
            .cursor(Cursor::Pointer)
            .role("menuitem")
            .label(shown.clone())
            .on_press_tx(move |s: &mut State, tx: &mut Tx| open_from_bar(s, at, tx))
            .child(underlined(text(shown).font(crate::theme::text::BODY).color(c.ink), underline, c.ink))
    });
    row().key("menu-bar-row").role("menubar").label("Menu").items_center().children(items)
}
