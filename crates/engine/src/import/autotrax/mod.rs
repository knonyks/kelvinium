// Port of KiCad 11.0.0-rc1 pcbnew/pcb_io/autotrax/pcb_io_autotrax.cpp: CanReadBoard, readFile and loadBoard.

mod board;
mod parser;
#[cfg(test)]
mod tests;

use std::fs;
use std::path::Path;

use crate::import::common::wx_log::WxLog;
use crate::io_error::IoError;
use crate::pcb::board::Board;

const SNIFFED_BYTES: usize = 4096;

fn decode(bytes: &[u8]) -> String {
    std::str::from_utf8(bytes).map_or_else(|_| bytes.iter().map(|&byte| char::from(byte)).collect(), str::to_owned)
}

pub fn can_read_board(path: &Path) -> bool {
    if !path.extension().is_some_and(|extension| extension.eq_ignore_ascii_case("pcb")) {
        return false;
    }
    let Ok(bytes) = fs::read(path) else { return false };
    parser::sniff(&decode(&bytes[..bytes.len().min(SNIFFED_BYTES)]))
}

pub fn load_board_file(path: &Path, log: &mut WxLog) -> Result<Board, IoError> {
    let bytes = fs::read(path).map_err(|_| format!("Could not read file '{}'.", path.display()))?;
    let data = parser::parse(&decode(&bytes), log).ok_or_else(|| format!("'{}' is not a valid Protel Autotrax file.", path.display()))?;
    Ok(board::build_board(&data, log))
}
