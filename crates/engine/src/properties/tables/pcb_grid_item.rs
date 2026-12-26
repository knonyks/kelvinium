// Port of KiCad 11.0.0-rc1 pcbnew/pcb_grid_item.cpp (the property registrations).

use crate::pcb::grid_item::GridItem;
use crate::properties::prelude::*;

pub static PCB_GRID_ITEM: Class = Class {
    name: "PCB_GRID_ITEM",
    bases: &["BOARD_ITEM"],
    props: &[
        Property { name: "Grid Type", kind: K::Enum(Choices::Fixed(crate::properties::enums::GRID_TYPE)), ..D },
        Property { name: "Orientation", kind: K::Double, display: Display::Degree, ..D },
        Property { name: "Extent X", kind: K::Int, display: Display::Size, avail: Some(is_square), ..D },
        Property { name: "Extent Y", kind: K::Int, display: Display::Size, avail: Some(is_square), ..D },
        Property { name: "Spacing X", kind: K::Int, display: Display::Size, avail: Some(is_square), ..D },
        Property { name: "Spacing Y", kind: K::Int, display: Display::Size, avail: Some(is_square), ..D },
        Property { name: "Radius Extent", kind: K::Int, display: Display::Size, avail: Some(is_polar), ..D },
        Property { name: "Radius Spacing", kind: K::Int, display: Display::Size, avail: Some(is_polar), ..D },
        Property { name: "Phi Extent", kind: K::Double, display: Display::Degree, avail: Some(is_polar), ..D },
        Property { name: "Phi Spacing", kind: K::Double, display: Display::Degree, avail: Some(is_polar), ..D },
        Property { name: "Priority", kind: K::Uint, ..D },
        Property { name: "Tick Interval", kind: K::Uint, ..D },
        Property { name: "Affects Cursor Snap", kind: K::Bool, ..D },
        Property { name: "Affects Routing", kind: K::Bool, ..D },
        Property { name: "Affects Placement", kind: K::Bool, ..D },
    ],
    replaced: &[],
    masked: &[("BOARD_ITEM", "Layer")],
    avail_overrides: &[],
    write_overrides: &[],
};

pub fn grid_of<'a>(item: &'a ItemRef) -> Option<&'a GridItem> {
    if let ItemRef::Grid(grid) = item { Some(grid) } else { None }
}

fn is_square(_: &Cx, item: &ItemRef) -> bool {
    grid_of(item).is_some_and(|grid| !grid.polar)
}

fn is_polar(_: &Cx, item: &ItemRef) -> bool {
    grid_of(item).is_some_and(|grid| grid.polar)
}
