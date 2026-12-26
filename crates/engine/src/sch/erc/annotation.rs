// Port of KiCad 10.0.8 eeschema/annotate.cpp (SCH_EDIT_FRAME::CheckAnnotate with ANNOTATE_ALL), the annotation
// error handler of DIALOG_ERC::OnRunERCClick in eeschema/dialogs/dialog_erc.cpp, and the warnings of JobExportNetlist
// and JobExportPythonBom in eeschema/eeschema_jobs_handler.cpp.

use std::collections::HashSet;

use crate::sch::annotate::{AnnotationErrorKind, AnnotationSettings, Reference, SymbolFilter, check_annotation, sheet_symbols};
use crate::sch::field::FieldId;
use crate::sch::netlist::Netlist;
use crate::sch::ref_suffix::ref_suffixes;
use crate::sch::screen::SchItem;

use super::describe::shown_text;
use super::item::{ErcCode, ErcItem, ItemRef, Marker};

pub fn project_annotation_settings(netlist: &Netlist) -> AnnotationSettings {
    netlist.loaded.project.as_ref().map(AnnotationSettings::of_project).unwrap_or_default()
}

pub fn annotation_markers(netlist: &Netlist, settings: &AnnotationSettings) -> Vec<Marker> {
    let mut references = hierarchy_symbols(netlist);
    if references.is_empty() {
        return Vec::new();
    }
    let symbol_ref = |reference: &Reference| {
        let items = &netlist.design.screen(reference.screen).items;
        let index = items.iter().position(|item| item.uuid() == reference.symbol).expect("a reference names a symbol of its screen");
        ItemRef::whole(reference.screen, index)
    };
    check_annotation(&mut references, settings, &ref_suffixes(&netlist.loaded.schematic, settings.reused_sheet_suffixes))
        .into_iter()
        .map(|error| {
            let code = match error.kind {
                AnnotationErrorKind::Unannotated => ErcCode::Unannotated,
                AnnotationErrorKind::ExtraUnits => ErcCode::ExtraUnits,
                AnnotationErrorKind::DuplicateReference => ErcCode::DuplicateReference,
                AnnotationErrorKind::DifferentUnitValue => ErcCode::DifferentUnitValue,
            };
            let item = ErcItem::new(code).message(error.message).items(Some(symbol_ref(&error.first)), error.second.as_ref().map(symbol_ref));
            Marker { item, position: error.first.position, screen: error.first.screen, excluded: false, comment: String::new() }
        })
        .collect()
}

fn hierarchy_symbols(netlist: &Netlist) -> Vec<Reference> {
    let schematic = &netlist.loaded.schematic;
    let mut references = Vec::new();
    for &sheet in &netlist.loaded.hierarchy {
        sheet_symbols(&mut references, schematic, &schematic.hierarchy[sheet], SymbolFilter::All, false);
    }
    references
}

pub fn is_annotated(netlist: &Netlist) -> bool {
    let settings = project_annotation_settings(netlist);
    check_annotation(&mut hierarchy_symbols(netlist), &settings, &ref_suffixes(&netlist.loaded.schematic, settings.reused_sheet_suffixes)).is_empty()
}

pub fn export_job_warnings(netlist: &mut Netlist) -> Vec<&'static str> {
    let mut warnings = Vec::new();
    if !is_annotated(netlist) {
        warnings.push("Warning: schematic has annotation errors, please use the schematic editor to fix them");
    }
    if has_duplicate_sheet_names(netlist) {
        warnings.push("Warning: duplicate sheet names.");
    }
    warnings
}

pub fn has_duplicate_sheet_names(netlist: &Netlist) -> bool {
    let design = netlist.design;
    (0..design.schematic.screens.len()).any(|screen| {
        let Some(text_sheet) = (0..design.sheets.len()).find(|&sheet| design.sheets[sheet].screen == screen) else { return false };
        let mut names = HashSet::new();
        design.screen(screen).items.iter().enumerate().filter(|(_, item)| matches!(item, SchItem::Sheet(_))).any(|(index, _)| {
            let sheet = design.sheet_item(screen, index);
            let name = sheet.field(FieldId::SheetName).map_or(String::new(), |field| shown_text(design, &field.text.text, text_sheet));
            !names.insert(name.to_lowercase())
        })
    })
}
