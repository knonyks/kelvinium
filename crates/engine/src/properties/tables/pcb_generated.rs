// Port of KiCad 11.0.0-rc1 pcbnew/pcb_drill_map.cpp, pcbnew/pcb_generated_table.cpp and pcbnew/pcb_drill_chart.cpp (the property registrations).

use crate::properties::prelude::*;

const MAP: &str = "Drill Map Properties";
const HOLES: &str = "Include Holes";

pub static PCB_DRILL_MAP: Class = Class {
    name: "PCB_DRILL_MAP",
    bases: &["BOARD_ITEM"],
    props: &[
        Property { name: "Offset X", group: MAP, kind: K::Int, display: Display::Coord, coord: CoordType::RelX, ..D },
        Property { name: "Offset Y", group: MAP, kind: K::Int, display: Display::Coord, coord: CoordType::RelY, ..D },
        Property { name: "Symbol Size", group: MAP, kind: K::Int, display: Display::Size, ..D },
        Property { name: "Hole Span", group: MAP, kind: K::Str, ..D },
        Property { name: "Outline Slots", group: MAP, kind: K::Bool, ..D },
        Property { name: "Guide Cross", group: MAP, kind: K::Bool, ..D },
    ],
    replaced: &[],
    masked: &[("BOARD_ITEM", "Position X"), ("BOARD_ITEM", "Position Y")],
    avail_overrides: &[],
    write_overrides: &[],
};

pub static PCB_GENERATED_TABLE: Class = Class {
    name: "PCB_GENERATED_TABLE",
    bases: &["PCB_TABLE"],
    props: &[
        Property { name: "Units", group: "Table Generator", kind: K::Enum(Choices::Fixed(crate::properties::enums::TABLE_UNITS)), ..D },
        Property { name: "Decimal Places", group: "Table Generator", kind: K::Int, ..D },
        Property { name: "Column Separators", group: "Table Properties", kind: K::Bool, ..D },
        Property { name: "Font Size", group: "Font", kind: K::Int, display: Display::Size, ..D },
    ],
    replaced: &[],
    masked: &[("PCB_TABLE", "Border Color"), ("PCB_TABLE", "Separators Color"), ("PCB_TABLE", "Cell Separators")],
    avail_overrides: &[],
    write_overrides: &[],
};

pub static PCB_DRILL_CHART: Class = Class {
    name: "PCB_DRILL_CHART",
    bases: &["PCB_GENERATED_TABLE"],
    props: &[
        Property { name: "Show Totals", group: "Drill Chart Properties", kind: K::Bool, ..D },
        Property { name: "Plated Holes", group: HOLES, kind: K::Bool, ..D },
        Property { name: "Non-plated Holes", group: HOLES, kind: K::Bool, ..D },
        Property { name: "Vias", group: HOLES, kind: K::Bool, ..D },
        Property { name: "Slots", group: HOLES, kind: K::Bool, ..D },
        Property { name: "Backdrills", group: HOLES, kind: K::Bool, ..D },
        Property { name: "Castellated", group: HOLES, kind: K::Bool, ..D },
    ],
    replaced: &[],
    masked: &[],
    avail_overrides: &[],
    write_overrides: &[],
};

pub static PCB_STACKUP_TABLE: Class = Class {
    name: "PCB_STACKUP_TABLE",
    bases: &["PCB_GENERATED_TABLE"],
    props: &[],
    replaced: &[],
    masked: &[],
    avail_overrides: &[],
    write_overrides: &[],
};
