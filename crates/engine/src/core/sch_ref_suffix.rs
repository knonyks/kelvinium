// Port of KiCad 11.0.0-rc1 SCHEMATIC::RefreshRefSuffixes (eeschema/schematic.cpp) for references that hold their suffix.

use crate::kiid::Kiid;
use crate::sch::annotate::{AnnotationSettings, set_suffixed_ref, symbol_ref};
use crate::sch::common::KiidPath;
use crate::sch::field::FieldId;
use crate::sch::ref_suffix::{RefSuffixes, base, ref_suffixes, strip};
use crate::sch::screen::SchItem;

use super::CommandError;
use super::commit::Commit;
use super::design::{DocId, Item};

pub(super) fn current(commit: &Commit) -> RefSuffixes {
    let on = match commit.project_file() {
        Ok(file) => AnnotationSettings::of_project(file).reused_sheet_suffixes,
        Err(_) => commit.design().annotation.reused_sheet_suffixes,
    };
    commit.design().loaded_schematic().map(|schematic| ref_suffixes(schematic, on)).unwrap_or_default()
}

pub(super) fn follow_suffixes(commit: &mut Commit, before: &RefSuffixes) -> Result<(), CommandError> {
    let after = current(commit);
    if after.is_empty() && before.is_empty() {
        return Ok(());
    }
    let schematic = commit.design().loaded_schematic()?;
    let suffix = |suffixes: &'_ RefSuffixes, path: &KiidPath| suffixes.get(path).cloned().unwrap_or_default();
    let mut changes: Vec<(usize, Kiid, KiidPath, String, String)> = Vec::new();
    for sheet in &schematic.hierarchy {
        let (old, new) = (suffix(before, &sheet.path), suffix(&after, &sheet.path));
        let plain = |reference: &str| [&old, &new].into_iter().filter_map(|suffix| strip(reference, suffix)).min_by_key(|base| base.len()).unwrap_or(reference).to_owned();
        let fresh = !after.is_empty() && !before.is_empty() && !before.contains_key(&sheet.path);
        let older: Vec<&KiidPath> = schematic.hierarchy.iter().filter(|copy| fresh && copy.screen == sheet.screen && before.contains_key(&copy.path)).map(|copy| &copy.path).collect();
        for item in &schematic.screens[sheet.screen].screen.items {
            let SchItem::Symbol(symbol) = item else { continue };
            if symbol.instance(&sheet.path).is_none() {
                continue;
            }
            let reference = symbol_ref(symbol, &sheet.path);
            let copied = older.iter().map(|path| base(&symbol_ref(symbol, path), before).to_owned()).find(|copied| !copied.ends_with('?'));
            let plain = copied.unwrap_or_else(|| plain(&reference));
            if !plain.ends_with('?') && reference != format!("{plain}{new}") {
                changes.push((sheet.screen, symbol.uuid, sheet.path.clone(), plain, new.clone()));
            }
        }
    }
    for (screen, id, path, plain, suffix) in changes {
        commit.modify(DocId::Screen(screen), id, |item| {
            if let Item::Sch(SchItem::Symbol(symbol)) = item {
                let shown = symbol.fields.iter().any(|field| field.id == FieldId::Reference && field.text.text == symbol_ref(symbol, &path));
                set_suffixed_ref(symbol, &path, &plain, &suffix, shown);
            }
        })?;
    }
    Ok(())
}
