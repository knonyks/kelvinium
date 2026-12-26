// Port of KiCad 11.0.0-rc1 ERC_TESTER::TestDuplicateSheetSuffixes and ERC_TESTER::TestRefSuffixMismatch (eeschema/erc/erc.cpp).

use std::collections::HashMap;

use crate::sch::annotate::symbol_ref;
use crate::sch::ref_suffix::{collisions, ref_suffixes, strip};
use crate::sch::screen::SchItem;

use super::Erc;
use super::annotation::project_annotation_settings;
use super::item::{ErcCode, ErcItem, ItemRef};

impl Erc<'_, '_> {
    pub(super) fn test_reused_sheet_suffixes(&mut self) {
        let schematic = &self.netlist.loaded.schematic;
        let suffixes = ref_suffixes(schematic, project_annotation_settings(self.netlist).reused_sheet_suffixes);
        if suffixes.is_empty() {
            return;
        }
        let mut found = Vec::new();
        let place = |sheet: usize| {
            let (own, parent) = schematic.hierarchy[sheet].path.0.split_last()?;
            let parent = schematic.hierarchy.iter().position(|sheet| sheet.path.0 == parent)?;
            let screen = schematic.hierarchy[parent].screen;
            let index = schematic.screens[screen].screen.items.iter().position(|item| item.uuid() == *own)?;
            Some((parent, screen, index))
        };
        for (sheet, first) in collisions(schematic, &suffixes) {
            let Some(((parent, screen, index), (other_parent, other_screen, other))) = place(sheet).zip(place(first)) else { continue };
            let SchItem::Sheet(symbol) = &schematic.screens[screen].screen.items[index] else { continue };
            let items = (Some(ItemRef::whole(screen, index)), Some(ItemRef::whole(other_screen, other)));
            found.push((ErcItem::new(ErcCode::DuplicateSheetSuffix).items(items.0, items.1).sheet_specific(parent).sheets(parent, Some(other_parent)), symbol.position, screen));
        }
        let mut first_use = HashMap::new();
        for (at, sheet) in schematic.hierarchy.iter().enumerate() {
            let first = &schematic.hierarchy[*first_use.entry(sheet.screen).or_insert(at)];
            for (index, item) in schematic.screens[sheet.screen].screen.items.iter().enumerate() {
                let SchItem::Symbol(symbol) = item else { continue };
                let Some(instance) = symbol.instance(&sheet.path) else { continue };
                let (reference, first_reference) = (symbol_ref(symbol, &sheet.path), symbol_ref(symbol, &first.path));
                if reference.ends_with('?') {
                    continue;
                }
                let suffix = &suffixes[&sheet.path];
                let base = strip(&reference, suffix);
                let same_units = symbol.instance(&first.path).is_none_or(|first| first.unit == instance.unit);
                let message = if base.is_none() && !suffix.is_empty() {
                    format!("Reference {reference} was saved without the suffix {suffix}")
                } else if same_units && !reference.starts_with('#') && !first_reference.ends_with('?') && base.unwrap_or(&reference) != strip(&first_reference, &suffixes[&first.path]).unwrap_or(&first_reference) {
                    format!("Reference {reference} does not share the base of {first_reference}")
                } else {
                    continue;
                };
                let item = ErcItem::new(ErcCode::RefSuffixMismatch).message(message).items(Some(ItemRef::whole(sheet.screen, index)), None);
                found.push((item.sheet_specific(at).sheets(at, None), symbol.position, sheet.screen));
            }
        }
        for (item, position, screen) in found {
            if self.enabled(item.code) {
                self.add_marker(item, position, screen);
            }
        }
    }
}
