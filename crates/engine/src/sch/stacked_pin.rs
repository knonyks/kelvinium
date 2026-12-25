// Port of KiCad 11.0.0-rc1 eeschema/sch_pin.cpp (StackedPinIconSize, StackedPinIconExtents, BuildStackedPinIconBars, SummarizeStackedPinForDisplay, LayoutStackedPinSummary, FormatStackedPinForDisplay, IsStackedNotation, ShowsStackIconInline, ShowsStackIconOnName).

use crate::font::{self, Font};
use crate::geom::box2::Box2I;
use crate::geom::{V2, V2L};
use crate::sch::connectivity::items::{split_stacked_pin_display_items, summarize_stacked_pin_notation};
use crate::sch::lib_symbol::{NumberDisplay, Pin};

const MILS: i32 = 254;

pub struct Summary {
    pub head: String,
    pub tail: String,
}

pub struct SummaryLayout {
    pub extents: V2,
    pub head_start: i32,
    pub icon_centre: i32,
    pub tail_start: i32,
    pub tail_size: i32,
    pub tail_drop: i32,
    pub outward_shift: i32,
}

pub fn icon_size(pin: &Pin) -> i32 {
    let size = [pin.number_text_size, pin.name_text_size].into_iter().find(|size| *size > 0).unwrap_or(50 * MILS);
    size.min(15_000)
}

pub fn icon_extents(size: i32) -> V2 {
    let thickness = (size / 8).max(1);
    V2::new(size * 4 / 5, 2 * (size * 3 / 10) + thickness)
}

pub fn icon_bars(size: i32, vertical: bool) -> [Box2I; 3] {
    let thickness = (size / 8).max(1);
    let (pitch, length) = (size * 3 / 10, size * 4 / 5);
    [-1, 0, 1].map(|bar| if vertical { Box2I::by_center(V2::new(bar * pitch, 0), V2L::new(thickness.into(), length.into())) } else { Box2I::by_center(V2::new(0, bar * pitch), V2L::new(length.into(), thickness.into())) })
}

pub fn is_stacked_notation(number: &str) -> bool {
    summarize_stacked_pin_notation(number).is_some_and(|(_, count)| count > 1)
}

pub fn shows_icon_on_name(pin: &Pin) -> bool {
    pin.stack_icon_on_name && is_stacked_notation(&pin.number)
}

pub fn summary(number: &str, display: NumberDisplay) -> Option<Summary> {
    if !matches!(display, NumberDisplay::FirstAndIcon | NumberDisplay::FirstAndCount | NumberDisplay::IconOnly) || !number.starts_with('[') || !number.ends_with(']') {
        return None;
    }
    let (first, count) = summarize_stacked_pin_notation(number).filter(|(_, count)| *count >= 2)?;
    Some(match display {
        NumberDisplay::IconOnly => Summary { head: String::new(), tail: String::new() },
        NumberDisplay::FirstAndIcon => Summary { head: first, tail: String::new() },
        _ => Summary { head: first, tail: count.to_string() },
    })
}

pub fn layout(summary: &Summary, text_size: i32, icon_size: i32, pin_length: i32, font: &Font, metrics: &font::Metrics) -> SummaryLayout {
    let icon = icon_extents(icon_size);
    let (head_gap, tail_gap) = (icon_size / 4, icon_size / 8);
    let tail_size = (text_size * 3 / 5).max(0);
    let measure = |text: &str, size: i32| if text.is_empty() || size <= 0 { V2::ZERO } else { font.string_boundary_limits(text, V2::new(size, size), font::text::pen_size_for_normal(size), false, false, metrics) };
    let head = measure(&summary.head, text_size);
    let tail = measure(&summary.tail, tail_size);
    let head_span = if head.x > 0 { head.x + head_gap } else { 0 };
    let tail_span = if tail.x > 0 { tail.x + tail_gap } else { 0 };
    let width = head_span + icon.x + tail_span;
    let tail_drop = if tail.x > 0 { text_size / 5 } else { 0 };
    let tail_reach = if tail.x > 0 { 2 * (tail_drop + tail.y / 2) } else { 0 };
    let head_start = -width / 2;
    SummaryLayout {
        extents: V2::new(width, head.y.max(icon.y).max(text_size).max(tail_reach)),
        head_start,
        icon_centre: head_start + head_span + icon.x / 2,
        tail_start: head_start + head_span + icon.x + tail_gap,
        tail_size: if tail.x > 0 { tail_size } else { 0 },
        tail_drop,
        outward_shift: ((width - pin_length) / 2).max(0),
    }
}

pub fn format_for_display(number: &str, pin_length: i32, text_size: i32, font: &Font, metrics: &font::Metrics, display: NumberDisplay) -> String {
    if !number.starts_with('[') || !number.ends_with(']') {
        return number.to_string();
    }
    if display == NumberDisplay::First {
        if let Some((first, _)) = summarize_stacked_pin_notation(number) {
            return first;
        }
    } else if let Some(summary) = summary(number, display) {
        return summary.head;
    }
    let parts: Vec<String> = split_stacked_pin_display_items(&number[1..number.len() - 1]).iter().map(|part| part.trim_matches([' ', '\t', '\r', '\n']).to_string()).collect();
    let single_line = format!("[{}]", parts.join(","));
    let extents = font.string_boundary_limits(&single_line, V2::new(text_size, text_size), font::text::pen_size_for_normal(text_size), false, false, metrics);
    if extents.x <= pin_length.max(50 * MILS) {
        return single_line;
    }
    format!("[{}]", parts.join("\n"))
}
