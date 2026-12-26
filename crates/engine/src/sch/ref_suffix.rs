// Port of KiCad 11.0.0-rc1 SCH_SHEET::ResolveRefSuffix (eeschema/sch_sheet.cpp), stripRefSuffix and
// SCH_SHEET_PATH::ComposeRefSuffix (eeschema/sch_sheet_path.cpp), and SCHEMATIC::RefSuffixCollisions (eeschema/schematic.cpp).

use std::collections::{BTreeMap, BTreeSet};

use crate::drawing_sheet::increment::{alphabetic_from_index, index_from_alphabetic};
use crate::font::strings::{ExpandFlags, expand_text_vars, unescape_string};

use super::common::KiidPath;
use super::connectivity::design::ref_des_prefix;
use super::field::FieldId;
use super::hierarchy::Schematic;
use super::screen::SchItem;
use super::sheet::Sheet;
use super::symbol::Symbol;

const FIELD: &str = "Reference Suffix";
const MAX_DEPTH: i32 = 10;

pub type RefSuffixes = BTreeMap<KiidPath, String>;

fn sheets_on<'s>(schematic: &'s Schematic, path: &KiidPath) -> Vec<&'s Sheet> {
    let sheet = |depth: usize| {
        let parent = schematic.hierarchy.iter().find(|sheet| sheet.path.0 == path.0[..depth])?;
        schematic.screens[parent.screen].screen.sheets().find(|sheet| sheet.uuid == path.0[depth])
    };
    (1..path.0.len()).filter_map(sheet).collect()
}

fn text_of<'s>(sheet: &'s Sheet, name: &str) -> Option<&'s str> {
    sheet.fields.iter().find(|field| !field.id.is_mandatory() && field.name == name).map(|field| field.text.text.as_str())
}

fn expand(text: &str, sheets: &[&Sheet], depth: i32) -> String {
    let resolve = |token: &mut String| {
        let Some(found) = sheets.iter().rev().find_map(|sheet| text_of(sheet, token)).filter(|_| token != FIELD) else { return false };
        let value = unescape_string(found);
        *token = if value.contains("${") && depth < MAX_DEPTH { expand(&value, sheets, depth + 1) } else { value };
        true
    };
    expand_text_vars(text, Some(&resolve), ExpandFlags { for_erc_drc: true, ..ExpandFlags::default() }, depth)
}

fn compose(sheets: &[&Sheet]) -> String {
    (0..sheets.len()).filter_map(|at| text_of(sheets[at], FIELD).map(|text| expand(&unescape_string(text), &sheets[..=at], 0))).collect()
}

pub fn ref_suffixes(schematic: &Schematic, on: bool) -> RefSuffixes {
    schematic.hierarchy.iter().filter(|_| on).map(|sheet| (sheet.path.clone(), compose(&sheets_on(schematic, &sheet.path)))).collect()
}

fn next(suffix: &str, in_use: &BTreeSet<String>, taken: &dyn Fn(&str) -> bool) -> String {
    if suffix.is_empty() || !taken(suffix) {
        return suffix.to_owned();
    }
    let kinds: [fn(&u8) -> bool; 3] = [u8::is_ascii_digit, u8::is_ascii_uppercase, u8::is_ascii_lowercase];
    for (at, kind) in kinds.into_iter().enumerate() {
        let run = suffix.bytes().rev().take_while(kind).count();
        if run == 0 || (at > 0 && run > 2) {
            continue;
        }
        let stem = &suffix[..suffix.len() - run];
        let tails = in_use.iter().filter_map(|used| used.strip_prefix(stem)).filter(|tail| !tail.is_empty() && tail.bytes().all(|byte| kind(&byte)));
        let highest = match at {
            0 => tails.filter_map(|tail| tail.parse().ok()).max().unwrap_or(0),
            _ => tails.filter(|tail| tail.len() <= 2).map(|tail| index_from_alphabetic(&tail.to_ascii_uppercase())).max().unwrap_or(-1),
        };
        let candidate = |number: i64| match at {
            0 => Some(format!("{stem}{number:0run$}")),
            1 => alphabetic_from_index(number).map(|tail| format!("{stem}{tail}")),
            _ => alphabetic_from_index(number).map(|tail| format!("{stem}{}", tail.to_ascii_lowercase())),
        };
        return (highest.saturating_add(1)..).map_while(candidate).find(|candidate| !taken(candidate)).unwrap_or_else(|| suffix.to_owned());
    }
    suffix.to_owned()
}

pub struct UsedSuffixes {
    own: BTreeSet<String>,
    composed: BTreeSet<String>,
}

fn resolved(schematic: &Schematic, parent: &KiidPath, sheet: &Sheet, text: &str) -> (String, String) {
    let mut sheets = sheets_on(schematic, parent);
    let above = compose(&sheets);
    sheets.push(sheet);
    let own = expand(&unescape_string(text), &sheets, 0);
    (own.clone(), above + &own)
}

impl UsedSuffixes {
    pub fn on(schematic: &Schematic, parents: &[KiidPath], screen: usize) -> UsedSuffixes {
        let texts = schematic.screens[screen].screen.sheets().filter_map(|sheet| text_of(sheet, FIELD).map(|text| (sheet, text)));
        let own = texts.flat_map(|(sheet, text)| parents.iter().map(move |parent| resolved(schematic, parent, sheet, text).0).chain([text.to_owned()])).collect();
        UsedSuffixes { own, composed: ref_suffixes(schematic, true).into_values().collect() }
    }

    pub fn give_next(&mut self, schematic: &Schematic, parents: &[KiidPath], sheet: &mut Sheet, increment: bool) {
        let Some(at) = sheet.fields.iter().position(|field| !field.id.is_mandatory() && field.name == FIELD) else { return };
        let all = |text: &str| parents.iter().map(|parent| resolved(schematic, parent, sheet, text)).collect::<Vec<_>>();
        let taken = |text: &str| self.own.contains(text) || all(text).iter().any(|(own, composed)| self.own.contains(own) || self.composed.contains(composed));
        let mut text = sheet.fields[at].text.text.clone();
        if increment {
            text = next(&text, &self.own, &taken);
        }
        for (own, composed) in all(&text) {
            self.own.insert(own);
            self.composed.insert(composed);
        }
        self.own.insert(text.clone());
        sheet.fields[at].set_text(&text);
    }
}

pub fn strip<'r>(reference: &'r str, suffix: &str) -> Option<&'r str> {
    reference.strip_suffix(suffix).filter(|base| !suffix.is_empty() && !base.is_empty() && !reference.ends_with('?'))
}

pub fn base<'r>(reference: &'r str, suffixes: &RefSuffixes) -> &'r str {
    suffixes.values().filter_map(|suffix| strip(reference, suffix)).min_by_key(|base| base.len()).unwrap_or(reference)
}

pub fn take_off(symbol: &mut Symbol, suffixes: &RefSuffixes) {
    if suffixes.is_empty() {
        return;
    }
    for instance in &mut symbol.instances {
        instance.reference = base(&instance.reference, suffixes).to_owned();
    }
    let field = symbol.field_mut(FieldId::Reference);
    let text = base(&field.text.text, suffixes).to_owned();
    field.set_text(&text);
    symbol.update_prefix();
}

pub fn repair_prefixes(schematic: &mut Schematic, on: bool) {
    let suffixes = ref_suffixes(schematic, on);
    for loaded in schematic.screens.iter_mut().filter(|_| on) {
        for item in &mut loaded.screen.items {
            let SchItem::Symbol(symbol) = item else { continue };
            let prefix = ref_des_prefix(base(&symbol.prefix, &suffixes)).to_owned();
            if !prefix.is_empty() {
                symbol.prefix = prefix;
            }
        }
    }
}

pub fn collisions(schematic: &Schematic, suffixes: &RefSuffixes) -> Vec<(usize, usize)> {
    let mut first = BTreeMap::new();
    let mut found = Vec::new();
    for (at, sheet) in schematic.hierarchy.iter().enumerate() {
        let Some(suffix) = suffixes.get(&sheet.path) else { continue };
        let known = *first.entry((sheet.screen, suffix)).or_insert(at);
        if known != at {
            found.push((at, known));
        }
    }
    found
}
