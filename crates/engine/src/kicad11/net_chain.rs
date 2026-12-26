// Port of KiCad 11.0.0-rc1 eeschema/sch_io/kicad_sexpr/sch_io_kicad_sexpr_parser.cpp (parseSchNetChain and the
// passthrough token of a symbol) and sch_io_kicad_sexpr.cpp (the net chains and the passthrough token that it writes).

use std::collections::{BTreeMap, BTreeSet, HashMap};

use crate::kiid::Kiid;
use crate::sexpr::{FormatMode, List, ParseError, Writer, prettify};

use super::view;

#[derive(Debug, Clone, PartialEq, Default)]
pub struct SavedChain {
    pub ends: Option<[(String, String); 2]>,
    pub net_class: String,
    pub color: Option<[u8; 4]>,
    pub nets: BTreeSet<String>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Passthrough {
    Block,
    Force,
}

impl Passthrough {
    pub fn token(self) -> &'static str {
        match self {
            Passthrough::Block => "block",
            Passthrough::Force => "force",
        }
    }

    pub fn from_token(token: &str) -> Option<Passthrough> {
        [Passthrough::Block, Passthrough::Force].into_iter().find(|mode| token.eq_ignore_ascii_case(mode.token()))
    }
}

impl SavedChain {
    fn text(&self, name: &str) -> String {
        let mut w = Writer::new();
        w.open("net_chain").string(name);
        let ends = self.ends.clone().unwrap_or_default();
        for (token, (reference, pin)) in ["from", "to"].into_iter().zip(&ends) {
            w.open(token).string(reference).string(pin).close();
        }
        if !self.net_class.is_empty() {
            w.open("net_class").string(&self.net_class).close();
        }
        if let Some([r, g, b, a]) = self.color {
            w.open("color");
            for channel in [r, g, b] {
                w.sym(&channel.to_string());
            }
            w.sym(&crate::sch::format::format_double(f64::from(a) / 255.0)).close();
        }
        if !self.nets.is_empty() {
            w.open("nets");
            for net in &self.nets {
                w.string(net);
            }
            w.close();
        }
        w.close();
        w.finish(FormatMode::Normal) + " "
    }
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct SavedChains {
    pub chains: BTreeMap<String, SavedChain>,
    pub passthrough: HashMap<Kiid, Passthrough>,
}

fn text_of(list: &List, index: usize) -> String {
    list.atom(index).map(|atom| atom.text().into_owned()).unwrap_or_default()
}

fn color(list: &List) -> Option<[u8; 4]> {
    let value = |index: usize| text_of(list, index).parse::<f64>().unwrap_or_default();
    let color = [value(0), value(1), value(2), value(3) * 255.0].map(|channel| channel.round() as u8);
    (color != [0; 4]).then_some(color)
}

impl SavedChains {
    pub(super) fn read(tree: &List) -> SavedChains {
        let mut saved = SavedChains::default();
        for chain in tree.children().filter(|child| child.name() == "net_chain") {
            let entry = saved.chains.entry(text_of(chain, 0)).or_default();
            let end = |name: &str| chain.child(name).map(|end| (text_of(end, 0), text_of(end, 1))).filter(|(reference, _)| !reference.is_empty());
            entry.ends = end("from").zip(end("to")).map(|(from, to)| [from, to]).or(entry.ends.take());
            if let Some(class) = chain.child("net_class") {
                entry.net_class = text_of(class, 0);
            }
            entry.color = chain.child("color").and_then(color).or(entry.color);
            if let Some(nets) = chain.child("nets") {
                entry.nets = (0..).map_while(|index| nets.atom(index)).map(|net| net.text().into_owned()).collect();
            }
        }
        for symbol in tree.children().filter(|child| child.name() == "symbol") {
            let uuid = symbol.child("uuid").and_then(|uuid| Kiid::parse(&text_of(uuid, 0)));
            let mode = symbol.child("passthrough").and_then(|mode| Passthrough::from_token(&text_of(mode, 0)));
            saved.passthrough.extend(uuid.zip(mode));
        }
        saved
    }

    pub(super) fn write(&self, was: &SavedChains, text: &str, mode: FormatMode) -> Result<String, ParseError> {
        if self == was {
            return Ok(text.to_owned());
        }
        let tree = view::tree(text)?;
        let mut edits = Vec::new();
        if self.chains != was.chains {
            edits.extend(tree.children().filter(|child| child.name() == "net_chain").map(|child| (child.span.clone(), String::new())));
            let end = tree.children().find(|child| matches!(child.name(), "sheet_instances" | "embedded_fonts" | "embedded_files")).map_or(tree.span.end - 1, |child| child.span.start);
            edits.push((end..end, self.chains.iter().map(|(name, chain)| chain.text(name)).collect()));
        }
        for symbol in tree.children().filter(|child| child.name() == "symbol") {
            let Some(uuid) = symbol.child("uuid") else { continue };
            let id = Kiid::parse(&text_of(uuid, 0));
            let mode = id.and_then(|id| self.passthrough.get(&id));
            if mode == id.and_then(|id| was.passthrough.get(&id)) {
                continue;
            }
            let written = mode.map_or(String::new(), |mode| format!("(passthrough {}) ", mode.token()));
            let span = symbol.child("passthrough").map(|mode| mode.span.clone()).unwrap_or_else(|| {
                let next = symbol.children().find(|child| matches!(child.name(), "locked" | "fields_autoplaced" | "uuid")).expect("the symbol has an identifier");
                next.span.start..next.span.start
            });
            edits.push((span, written));
        }
        Ok(prettify(&view::apply(text, edits), mode))
    }
}
