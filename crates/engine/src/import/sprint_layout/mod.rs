// Port of KiCad 11.0.0-rc1 pcbnew/pcb_io/sprint_layout/pcb_io_sprint_layout.cpp: CanReadBoard, loadBoard,
// FootprintEnumerate and FootprintLoad, and IO_BASE::CanReadLibrary of common/io/io_base.cpp for a macro folder.

mod board;
mod outline;
mod parser;
#[cfg(test)]
mod tests;

use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

use crate::io_error::IoError;
use crate::pcb::board::Board;
use crate::pcb::footprint::Footprint;

const MACRO_EXTENSION: &str = "lmk";

fn has_extension(path: &Path, wanted: &str) -> bool {
    path.extension().is_some_and(|extension| extension.eq_ignore_ascii_case(wanted))
}

fn is_macro_file(path: &Path) -> bool {
    path.is_file() && has_extension(path, MACRO_EXTENSION)
}

fn read(path: &Path) -> Result<Vec<u8>, String> {
    fs::read(path).map_err(|_| format!("Cannot open file '{}'", path.display()))
}

pub fn can_read_board(path: &Path) -> bool {
    (has_extension(path, "lay6") || has_extension(path, "lay")) && fs::read(path).is_ok_and(|bytes| parser::has_board_header(&bytes))
}

pub fn load_board_file(path: &Path) -> Result<Board, IoError> {
    let file = parser::parse_board_file(&read(path)?)?;
    Ok(board::create_board(&file, 0))
}

pub fn can_read_library(path: &Path) -> bool {
    fs::read_dir(path).is_ok_and(|entries| entries.flatten().any(|entry| is_macro_file(&entry.path())))
}

fn macro_files(root: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    let mut visited = HashSet::new();
    let mut waiting = vec![root.to_path_buf()];
    while let Some(folder) = waiting.pop() {
        let Ok(real) = folder.canonicalize() else { continue };
        if !visited.insert(real) {
            continue;
        }
        for path in fs::read_dir(&folder).into_iter().flatten().flatten().map(|entry| entry.path()) {
            if path.is_dir() {
                waiting.push(path);
            } else if is_macro_file(&path) {
                found.push(path);
            }
        }
    }
    found.sort();
    found
}

pub fn footprint_enumerate(library: &Path) -> Vec<String> {
    if is_macro_file(library) {
        return library.file_stem().map(|name| name.to_string_lossy().into_owned()).into_iter().collect();
    }
    let relative = |path: PathBuf| path.strip_prefix(library).ok().map(|inner| inner.with_extension("").to_string_lossy().into_owned());
    macro_files(library).into_iter().filter_map(relative).collect()
}

pub fn footprint_load(library: &Path, name: &str) -> Result<Option<Footprint>, IoError> {
    let candidates = if is_macro_file(library) { vec![library.to_path_buf()] } else { vec![library.join(format!("{name}.LMK")), library.join(format!("{name}.lmk"))] };
    let Some(path) = candidates.into_iter().find(|path| path.is_file()) else { return Ok(None) };
    let macro_name = path.file_stem().map(|stem| stem.to_string_lossy().into_owned()).unwrap_or_default();
    let file = parser::parse_macro_file(&read(&path)?)?;
    Ok(Some(board::create_footprint(&file, &macro_name)))
}
