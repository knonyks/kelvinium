// Port of KiCad 11.0.0-rc1 REPLACE_TERMINAL_PAD_MENU (pcbnew/tools/pcb_selection_tool.cpp) and
// BOARD_INSPECTION_TOOL::ReplaceTerminalPad (pcbnew/tools/board_inspection_tool.cpp), as a change that undo takes back.

use super::CommandError;
use super::args::{ArgDef, ArgKind, Args};
use super::commands::CommandDef;
use super::commit::Commit;

pub(super) const SET_TERMINAL_PAD: CommandDef = CommandDef {
    name: "board.set_terminal_pad",
    effects: &[],
    title: "Set terminal pad",
    description: "Makes a pad one of the two ends of the net chain that its net belongs to, as KiCad 11's Set Terminal \
                  Pad does. The length and stub checks of the chain measure from the two ends. An update from the \
                  schematic sets them again from the pins of the chain there.",
    args: &[
        ArgDef::new("pad", ArgKind::Id, "The pad.").required(),
        ArgDef::new("end", ArgKind::Text, "The end of the chain that the pad becomes: a is the first end, b the second.").values(&["a", "b"]).required(),
    ],
    kicad_actions: &["pcbnew.EditorControl.setTerminalPad"],
    run: set_terminal_pad,
};

fn set_terminal_pad(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let (id, end) = (args.id("pad"), usize::from(args.text("end") == "b"));
    let board = commit.design().pcb();
    let pad = board.footprints.iter().flat_map(|footprint| &footprint.pads).find(|pad| pad.uuid == id);
    let pad = pad.ok_or_else(|| CommandError::argument("pad", format!("{id} is not a pad of the board")))?;
    let name = board.net_chain(pad.net).map(|chain| chain.name.clone());
    let name = name.ok_or_else(|| CommandError::argument("pad", "the net of the pad is in no net chain".to_owned()))?;
    let mut chains = board.legacy.net_chains.clone();
    for chain in chains.iter_mut().filter(|chain| chain.name == name) {
        if chain.pads[1 - end] == Some(id) {
            return Err(CommandError::argument("pad", "the pad is already the other end of the chain".to_owned()));
        }
        chain.pads[end] = Some(id);
    }
    commit.set_net_chains(chains);
    Ok(())
}
