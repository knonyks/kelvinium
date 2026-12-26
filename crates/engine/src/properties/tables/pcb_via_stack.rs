// Port of KiCad 11.0.0-rc1 pcbnew/generators/pcb_via_stack.cpp (the property registrations).

use crate::properties::prelude::*;

pub static PCB_VIA_STACK: Class = Class {
    name: "PCB_VIA_STACK",
    bases: &["PCB_GENERATOR", "BOARD_ITEM"],
    props: &[
        Property { name: "Start Layer", group: "Microvia Stack Properties", kind: K::Enum(Choices::AllLayers), read_only: true, ..D },
        Property { name: "End Layer", group: "Microvia Stack Properties", kind: K::Enum(Choices::AllLayers), read_only: true, ..D },
        Property { name: "Style", group: "Microvia Stack Properties", kind: K::Enum(Choices::Fixed(crate::properties::enums::VIA_STACK_STYLE)), read_only: true, ..D },
        Property { name: "Use Netclass Values", group: "Microvia Stack Properties", kind: K::Bool, read_only: true, ..D },
        Property { name: "Via Diameter", group: "Microvia Stack Properties", kind: K::Int, display: Display::Size, read_only: true, ..D },
        Property { name: "Via Hole", group: "Microvia Stack Properties", kind: K::Int, display: Display::Size, read_only: true, ..D },
        Property { name: "Pitch", group: "Microvia Stack Properties", kind: K::Int, display: Display::Size, avail: Some(|_, item| matches!(item, ItemRef::TuningPattern(area) if area.stack.as_ref().is_some_and(|stack| stack.staggered))), read_only: true, ..D },
        Property { name: "Copper-filled", group: "Microvia Stack Properties", kind: K::Bool, read_only: true, ..D },
        Property { name: "Capped", group: "Microvia Stack Properties", kind: K::Bool, read_only: true, ..D },
    ],
    replaced: &[],
    masked: &[("BOARD_ITEM", "Layer")],
    avail_overrides: &[],
    write_overrides: &[],
};
