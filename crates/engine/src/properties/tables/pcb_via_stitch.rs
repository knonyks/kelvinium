// Port of KiCad 11.0.0-rc1 pcbnew/generators/pcb_via_stitch.cpp (the property registrations).

use crate::pcb::via_stitch::{StitchLayout, ViaStitch};
use crate::properties::prelude::*;

pub static PCB_VIA_STITCH: Class = Class {
    name: "PCB_VIA_STITCH",
    bases: &["PCB_GENERATOR", "BOARD_ITEM"],
    props: &[
        Property { name: "Size", kind: K::Int, display: Display::Size, ..D },
        Property { name: "Drill", kind: K::Int, display: Display::Size, ..D },
        Property { name: "Pitch", kind: K::Int, display: Display::Size, ..D },
        Property { name: "Layout", kind: K::Enum(Choices::Fixed(crate::properties::enums::VIA_STITCH_LAYOUT)), avail: Some(|_, item| stitch_of(item).is_some_and(|stitch| !stitch.guards)), ..D },
        Property { name: "Mode", kind: K::Enum(Choices::Fixed(crate::properties::enums::VIA_STITCH_MODE)), ..D },
        Property { name: "Seed", kind: K::Int, avail: Some(|_, item| stitch_of(item).is_some_and(|stitch| !stitch.guards && stitch.layout == StitchLayout::Poisson)), ..D },
        Property { name: "Net", kind: K::Enum(Choices::Nets), display: Display::Net, ..D },
        Property { name: "Guarded Net", kind: K::Enum(Choices::Nets), display: Display::Net, avail: Some(|_, item| stitch_of(item).is_some_and(|stitch| stitch.guards)), ..D },
    ],
    replaced: &[],
    masked: &[("BOARD_ITEM", "Layer")],
    avail_overrides: &[],
    write_overrides: &[],
};

pub fn stitch_of<'a>(item: &'a ItemRef) -> Option<&'a ViaStitch> {
    if let ItemRef::TuningPattern(area) = item { area.stitch.as_deref() } else { None }
}
