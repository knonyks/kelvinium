// Port of KiCad 11.0.0-rc1 pcbnew/pcb_io/kicad_sexpr/pcb_io_kicad_sexpr.cpp (FormatFootprintLibFile) and
// pcb_io_kicad_sexpr_parser.cpp (parseFOOTPRINT_LIB): the header around the footprint of a library file.

use super::ViewError;
use super::view::{apply, tree};
use crate::sexpr::{FormatMode, List, prettify};

const HEADER: [&str; 3] = ["version", "generator", "generator_version"];

fn header(source: &str, holder: &List) -> String {
    HEADER.iter().filter_map(|name| holder.child(name)).map(|entry| &source[entry.span.clone()]).collect::<Vec<_>>().join("\n")
}

pub(super) fn unwrap(source: &str) -> Result<Option<String>, ViewError> {
    if !source.contains("(kicad_footprint_lib") {
        return Ok(None);
    }
    let library = tree(source)?;
    if library.name() != "kicad_footprint_lib" {
        return Ok(None);
    }
    let footprints: Vec<&List> = library.children().filter(|child| child.name() == "footprint").collect();
    let [footprint] = footprints[..] else { return Err(ViewError::FootprintCount(footprints.len())) };
    let span = &footprint.span;
    let name_end = footprint.atom(0).map_or(span.start + "(footprint".len(), |name| name.span().end);
    Ok(Some(format!("{}{}\n{}{}\n", &source[..library.span.start], &source[span.start..name_end], header(source, &library), &source[name_end..span.end])))
}

pub(super) fn wrap(text: &str, mode: FormatMode) -> Result<String, ViewError> {
    let footprint = tree(text)?;
    let start = footprint.span.start;
    let moved = HEADER.iter().filter_map(|name| footprint.child(name)).map(|entry| (entry.span.clone(), String::new())).collect();
    let body = apply(text, moved);
    Ok(format!("{}{}", &text[..start], prettify(&format!("(kicad_footprint_lib {} {})", header(text, &footprint), &body[start..]), mode)))
}
