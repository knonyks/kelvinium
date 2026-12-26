// Port of KiCad 11.0.0-rc1 pcbnew/pcb_drill_map.cpp, pcbnew/pcb_generated_table.cpp and pcbnew/pcb_drill_chart.cpp: the getters and setters of PCB_DRILL_MAP, PCB_GENERATED_TABLE and PCB_DRILL_CHART.

use crate::geom::V2;
use crate::pcb::drill_map::DrillMap;
use crate::pcb::drill_symbols::HoleFilter;
use crate::pcb::generated_table::{Generated, TableUnits};

use super::access::*;
use super::core::Accessor;
use super::item::{ItemMut, ItemRef};
use super::value::{PropError, Value};

pub fn accessor(class: &str, name: &str) -> Option<Accessor> {
    match class {
        "PCB_DRILL_MAP" => drill_map(name),
        "PCB_GENERATED_TABLE" => generated_table(name),
        "PCB_DRILL_CHART" => drill_chart(name),
        _ => None,
    }
}

fn map<'a>(item: &'a ItemRef) -> &'a DrillMap {
    match item {
        ItemRef::DrillMap(map) => map,
        _ => wrong_item(),
    }
}

fn map_mut<'a>(item: &'a mut ItemMut) -> &'a mut DrillMap {
    match item {
        ItemMut::DrillMap(map) => map,
        _ => wrong_item(),
    }
}

fn generated<'a>(item: &'a ItemRef) -> &'a Generated {
    match item {
        ItemRef::PcbTable(table) => table.generated.as_deref().unwrap_or_else(|| wrong_item()),
        _ => wrong_item(),
    }
}

fn generated_mut<'a>(item: &'a mut ItemMut) -> &'a mut Generated {
    match item {
        ItemMut::PcbTable(table) => table.generated.as_deref_mut().unwrap_or_else(|| wrong_item()),
        _ => wrong_item(),
    }
}

macro_rules! field {
    ($of:ident, $mut:ident, $field:ident, $value:path, $read:ident) => {
        read_write(|_, i| Ok($value($of(i).$field)), |_, i, v| {
            $mut(i).$field = $read(v);
            Ok(())
        })
    };
}

macro_rules! includes {
    ($field:ident) => {
        read_write(|_, i| Ok(Value::Bool(generated(i).filter.$field)), |_, i, v| {
            let table = generated_mut(i);
            table.filter = HoleFilter { $field: boolean(v), ..table.filter };
            Ok(())
        })
    };
}

fn drill_map(name: &str) -> Option<Accessor> {
    match name {
        "Offset X" => read_write(|_, i| Ok(Value::Int(map(i).offset.x)), |_, i, v| {
            map_mut(i).offset.x = int(v);
            Ok(())
        }),
        "Offset Y" => read_write(|_, i| Ok(Value::Int(map(i).offset.y)), |_, i, v| {
            map_mut(i).offset.y = int(v);
            Ok(())
        }),
        "Symbol Size" => read_write(|_, i| Ok(Value::Int(map(i).size)), |_, i, v| {
            map_mut(i).size = int(v).max(1);
            Ok(())
        }),
        "Hole Span" => read_write(|_, i| Ok(Value::Str(map(i).span_name())), |_, i, v| {
            let Value::Str(name) = v else { wrong_item() };
            let wrong = || PropError::Invalid(format!("{name:?} is not a hole span. Write \"All spans\", or two copper layers such as \"F.Cu - B.Cu\", with \"(backdrill)\" or \"(npth)\" after them"));
            map_mut(i).span = DrillMap::span_of_name(&name).ok_or_else(wrong)?;
            Ok(())
        }),
        "Outline Slots" => field!(map, map_mut, outline_slots, Value::Bool, boolean),
        "Guide Cross" => field!(map, map_mut, guide_cross, Value::Bool, boolean),
        _ => None,
    }
}

fn generated_table(name: &str) -> Option<Accessor> {
    match name {
        "Units" => read_write(|_, i| Ok(Value::Enum(generated(i).units as i32)), |_, i, v| {
            generated_mut(i).units = TableUnits::ALL[int(v) as usize];
            Ok(())
        }),
        "Decimal Places" => read_write(|_, i| Ok(Value::Int(generated(i).precision)), |_, i, v| {
            generated_mut(i).set_precision(int(v));
            Ok(())
        }),
        "Column Separators" => super::acc_table::pcb_table_class("Cell Separators"),
        "Font Size" => read_write(
            |_, i| match i {
                ItemRef::PcbTable(table) => Ok(Value::Int(table.cells.first().map_or(0, |cell| cell.textbox.text.size.y))),
                _ => wrong_item(),
            },
            |_, i, v| {
                let ItemMut::PcbTable(table) = i else { wrong_item() };
                let size = int(v);
                for cell in &mut table.cells {
                    cell.textbox.text.size = V2::new(size, size);
                    cell.textbox.text.render_cache = None;
                }
                Ok(())
            },
        ),
        _ => None,
    }
}

fn drill_chart(name: &str) -> Option<Accessor> {
    match name {
        "Show Totals" => field!(generated, generated_mut, totals, Value::Bool, boolean),
        "Plated Holes" => includes!(plated),
        "Non-plated Holes" => includes!(non_plated),
        "Vias" => includes!(vias),
        "Slots" => includes!(slots),
        "Backdrills" => includes!(backdrills),
        "Castellated" => includes!(castellated),
        _ => None,
    }
}
