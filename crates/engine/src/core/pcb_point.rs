// Port of KiCad 10.0.8 pcbnew/tools/drawing_tool.cpp (POINT_PLACER::CreateItem and SnapItem, PlacePoint) and
// pcbnew/pcb_point.cpp (PCB_POINT, the default size), with PlaceSubGrid of KiCad 11.0.0-rc1.

use crate::geom::V2;
use crate::kiid::Kiid;
use crate::pcb::grid_item::GridItem;
use crate::pcb::item::Drawing;
use crate::pcb::point::Point;
use crate::pcb::units::mm_to_iu;

use super::args::{ArgDef, ArgKind, Args};
use super::commands::CommandDef;
use super::commit::Commit;
use super::design::{DocId, Item};
use super::footprint_edit::{footprint_document, modify_footprint};
use super::pcb_draw::{DOCUMENT, add_drawing, checked_point, drawing_layer};
use super::pcb_item::BoardItem;
use super::CommandError;

pub(super) const ADD_POINT: CommandDef = CommandDef {
    name: "board.add_point",
    effects: &[],
    title: "Place a point",
    description: "Places a reference point on a layer of the board, as KiCad's Place Point tool does: the default \
                  point size of 1 mm and no lock.",
    args: &[
        ArgDef::new("layer", ArgKind::Text, "The layer of the point: a layer name of the board, such as F.Cu.").required(),
        ArgDef::new("at", ArgKind::Point, "The position, [x, y] in nanometres.").required(),
        DOCUMENT,
    ],
    kicad_actions: &["pcbnew.InteractiveDrawing.placePoint"],
    run: add_point,
};

pub(super) const ADD_GRID: CommandDef = CommandDef {
    name: "board.add_grid",
    effects: &[],
    title: "Place a local grid",
    description: "Places a grid that covers a part of the board, as KiCad's Place Sub-Grid tool does from its two \
                  clicks: the centre, and a point that sets the reach and the turn. Parts, tracks and the cursor snap \
                  to it inside its area. Set the spacing, a polar form, the priority and what the grid affects with \
                  item.set. Only a KiCad 11 board holds one.",
    args: &[
        ArgDef::new("at", ArgKind::Point, "The centre, [x, y] in nanometres.").required(),
        ArgDef::new("to", ArgKind::Point, "The middle of one side, [x, y] in nanometres.").required(),
    ],
    kicad_actions: &["pcbnew.GridItem.place"],
    run: add_grid,
};

fn add_grid(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let at = checked_point("at", args.point("at"))?;
    let to = checked_point("to", args.point("to"))?;
    if to == at {
        return Err(CommandError::argument("to", "the point is the centre itself, so the grid would have no size".to_owned()));
    }
    add_drawing(commit, args, Drawing::Grid(Box::new(GridItem::spanning(at, to))))
}

fn add_point(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let layer = drawing_layer(commit, args)?;
    let pos: V2 = checked_point("at", args.point("at"))?;
    let point = Point { pos, size: mm_to_iu(1.0), layer, locked: false, uuid: Kiid::random() };
    let Some(name) = args.opt_text("document") else { return commit.add(DocId::Board, Item::Board(BoardItem::Point(point))) };
    let doc = footprint_document(commit.design(), name)?;
    modify_footprint(commit, doc, |footprint| {
        footprint.points.push(point);
        Ok(())
    })
}
