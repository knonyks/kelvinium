mod alternate;
mod bold;
mod library;
mod merge;
mod net_chain;
mod pin_map;
mod property;
mod rule_area;
mod scale;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod body_tests;
#[cfg(test)]
mod chain_tests;
#[cfg(test)]
mod thieving_tests;
#[cfg(test)]
mod drill_tests;
mod unseen;
mod variants;
mod view;

use crate::pcb::export::{Reporter, Severity};
use crate::sexpr::{FormatMode, ParseError};
use std::borrow::Cow;

pub const SEXPR_BOARD_FILE_VERSION_11: i32 = 20261217;
pub const SEXPR_SCHEMATIC_FILE_VERSION_11: i32 = 20261130;
pub const SEXPR_SYMBOL_LIB_FILE_VERSION_11: i32 = 20261130;

pub use net_chain::{Passthrough, SavedChain, SavedChains};
pub use pin_map::{Mode as PinMapMode, Override as PinMapOverride, PinMaps};
pub use unseen::{Gap, Output, Unseen, incomplete_check, notice, refusal};
pub(crate) use alternate::resolve as resolve_variants;
pub use alternate::effective as effective_lib_symbol;
pub(crate) use property::footprint as footprint_property;
pub use property::symbol as symbol_property;
pub(crate) use alternate::problems as variant_symbol_problems;
pub(crate) use bold::base_width;
pub(crate) use view::Kind;

#[derive(Debug, Clone, PartialEq)]
pub struct Origin {
    kind: Kind,
    library: Option<String>,
    original: String,
    renamed: String,
    base: String,
    bold: bool,
    unseen: Vec<Unseen>,
    marks: Marks,
}

type Custom = std::collections::HashMap<crate::kiid::Kiid, Vec<(String, String)>>;

#[derive(Debug, Clone, PartialEq, Default)]
struct Marks {
    custom: Custom,
    locked: std::collections::HashSet<crate::kiid::Kiid>,
    pin_maps: PinMaps,
    net_chains: SavedChains,
    rule_areas: std::collections::HashMap<crate::kiid::Kiid, Vec<crate::sch::items::RuleAreaVariant>>,
}

fn read_marks(list: &crate::sexpr::List, marks: &mut Marks) {
    if let Some(uuid) = list.child("uuid").and_then(|uuid| uuid.atom(0)).and_then(|uuid| crate::kiid::Kiid::parse(&uuid.text())) {
        let pairs: Vec<_> = list
            .children()
            .filter(|child| child.name() == "custom_property")
            .filter_map(|child| Some((child.atom(0)?.text().into_owned(), child.atom(1)?.text().into_owned())))
            .collect();
        if !pairs.is_empty() {
            marks.custom.insert(uuid, pairs);
        }
        if list.child("locked").is_some_and(|locked| locked.atom(0).is_none_or(|atom| atom.raw == "yes")) {
            marks.locked.insert(uuid);
        }
    }
    list.children().for_each(|child| read_marks(child, marks));
}

// Forced by KiCad: on Windows it writes CRLF, and Kelvin's text writer turns each newline of its own output into CRLF.
fn lf(source: &str) -> String {
    source.replace("\r\n", "\n")
}

pub(crate) struct View {
    pub text: String,
    kind: Kind,
    unwrapped: Option<String>,
    renamed: String,
    bold: bool,
    unseen: Vec<Unseen>,
    marks: Marks,
}

impl View {
    pub(crate) fn of(source: &str, kind: Kind) -> Result<Option<View>, ViewError> {
        let Some(version) = header_version(source) else { return Ok(None) };
        let (ten, eleven) = kind.versions();
        if version <= ten || version > eleven {
            return Ok(None);
        }
        let file = lf(source);
        let unwrapped = if kind == Kind::Footprint { library::unwrap(&file)? } else { None };
        let renamed = view::rename(unwrapped.as_deref().unwrap_or(&file), kind)?;
        let mut text = view::hide(&renamed, kind, ten)?;
        let bold = version >= bold::VERSION;
        if bold {
            text = bold::bake(&text, kind);
        }
        let tree = view::tree(&renamed)?;
        let unseen = unseen::collect(&tree, kind, version);
        let mut marks = Marks::default();
        read_marks(&tree, &mut marks);
        marks.pin_maps = PinMaps::read(&tree);
        marks.net_chains = SavedChains::read(&tree);
        marks.rule_areas = rule_area::read(&tree);
        Ok(Some(View { text, kind, unwrapped, renamed, bold, unseen, marks }))
    }

    pub(crate) fn origin(self, source: &str, base: String) -> Origin {
        let (original, library) = match self.unwrapped {
            Some(unwrapped) => (unwrapped, Some(lf(source))),
            None => (lf(source), None),
        };
        Origin { kind: self.kind, library, original, renamed: self.renamed, base, bold: self.bold, unseen: self.unseen, marks: self.marks }
    }
}

impl Origin {
    pub fn unseen(&self) -> &[Unseen] {
        &self.unseen
    }

    pub fn pin_maps(&self) -> &PinMaps {
        &self.marks.pin_maps
    }

    pub fn net_chains(&self) -> &SavedChains {
        &self.marks.net_chains
    }

    pub fn is_locked(&self, uuid: crate::kiid::Kiid) -> bool {
        self.marks.locked.contains(&uuid)
    }

    pub fn custom_property(&self, uuid: crate::kiid::Kiid, key: &str) -> Option<&str> {
        self.marks.custom.get(&uuid)?.iter().find(|(name, _)| name.eq_ignore_ascii_case(key)).map(|(_, value)| value.as_str())
    }

    pub(crate) fn save(&self, written: String, mode: FormatMode) -> String {
        if written == self.base {
            return self.library.as_ref().unwrap_or(&self.original).clone();
        }
        self.merged(&self.renamed, &self.base, &written, mode)
    }

    pub(crate) fn save_schematic(&self, written: String, screen: &crate::sch::screen::Screen) -> String {
        let current = variants::current(screen);
        let (renamed, base) = (variants::follow(&self.renamed, &current), variants::follow(&self.base, &current));
        if renamed == self.renamed && base == self.base {
            return self.save(written, FormatMode::Normal);
        }
        self.merged(&renamed, &base, &written, FormatMode::Normal)
    }

    fn merged(&self, renamed: &str, base: &str, written: &str, mode: FormatMode) -> String {
        let stored = |text: &str| if self.bold { bold::unbake(text, self.kind) } else { text.to_owned() };
        let merged = merge::merge(renamed, &stored(base), &stored(written), self.kind, mode)
            .expect("the original and both written texts parsed when the file was opened or written");
        let restored = view::restore(&merged, &self.original, self.kind, mode).expect("the merged text is balanced");
        if self.library.is_some() { library::wrap(&restored, mode).expect("the restored text is balanced") } else { restored }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum ViewError {
    Syntax(ParseError),
    ScaledFootprint,
    FootprintCount(usize),
}

impl std::fmt::Display for ViewError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ViewError::Syntax(error) => write!(f, "syntax error: {error}"),
            ViewError::FootprintCount(count) => write!(f, "this KiCad 11 footprint file holds {count} footprints, and Kelvin reads files that hold one"),
            ViewError::ScaledFootprint => write!(f, "this KiCad 11 file has a scaled footprint with a text box, dimension, table, barcode, ellipse, trapezoid or custom pad, or padstack, which Kelvin cannot scale yet"),
        }
    }
}

impl From<ParseError> for ViewError {
    fn from(error: ParseError) -> Self {
        ViewError::Syntax(error)
    }
}

pub fn header_version(source: &str) -> Option<i32> {
    let mut rest = source.trim_start_matches('\u{feff}');
    loop {
        rest = rest.trim_start();
        if !rest.starts_with('#') {
            break;
        }
        rest = rest.split_once('\n')?.1;
    }
    let after = rest.strip_prefix('(')?.trim_start();
    let mut after = after.split_once(|c: char| c.is_whitespace())?.1.trim_start();
    if let Some(name) = after.strip_prefix('"') {
        after = name.split_once('"')?.1.trim_start();
    }
    let digits = after.strip_prefix("(version")?.trim_start();
    digits.split(|c: char| !c.is_ascii_digit()).next()?.parse().ok()
}

pub fn unseen(origin: &Option<std::sync::Arc<Origin>>) -> &[Unseen] {
    origin.as_deref().map_or(&[], Origin::unseen)
}

pub fn unread(origin: &Option<std::sync::Arc<Origin>>, written: impl FnOnce() -> String) -> Cow<'_, [Unseen]> {
    let Some(origin) = origin.as_deref().filter(|origin| !origin.unseen.is_empty()) else { return Cow::Borrowed(&[]) };
    match View::of(&written(), origin.kind) {
        Ok(Some(view)) => Cow::Owned(view.unseen),
        _ => Cow::Borrowed(&origin.unseen),
    }
}

pub const RULES_NOTE: &str = "Kelvin checked this KiCad 11 file with KiCad 10's rules, so KiCad 11 may report different items.";

pub fn rules_note(origin: &Option<std::sync::Arc<Origin>>) -> Option<&'static str> {
    origin.is_some().then_some(RULES_NOTE)
}

pub fn refused(unread: &[Unseen], output: Output, reporter: &mut Reporter) -> bool {
    let Some(message) = refusal(unread, output) else { return false };
    reporter.report(format!("{message}\n"), Severity::Error);
    true
}
