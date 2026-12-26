use super::*;

pub fn status(s: &State, d: &Draw) -> String {
    let name = s.keymap.binding(d.kind.action()).name.clone();
    let Some((_, width)) = self::layer(s, d) else { return name };
    let width = dimension_label("", f64::from(width), units(s), true);
    let next = if d.kind.dimension() && d.committed && d.points.is_empty() {
        "click for another · Esc to finish"
    } else {
        match (d.kind, d.points.len()) {
            (_, 0) => d.kind.first(),
            (Kind::Polygon | Kind::Zone | Kind::RuleArea | Kind::ZoneCutout | Kind::ZoneSimilar | Kind::ViaStitching, _) => "click the next corner · double-click closes",
            (Kind::Line, _) => "click the next point · Esc ends",
            (Kind::Rectangle | Kind::TextBox | Kind::Table, _) => "click the opposite corner",
            (Kind::Grid, _) => "click the middle of one side",
            (Kind::Circle, _) => "click a point on the circle",
            (Kind::Arc, 1) => "click the start",
            (Kind::Arc, _) => "click the end · / flips",
            (Kind::DimAligned | Kind::DimOrthogonal, 1) => "click the second point to measure",
            (Kind::DimAligned | Kind::DimOrthogonal, _) => "click to place the dimension line",
            (Kind::DimCenter, _) => "click the end of an arm",
            (Kind::DimRadial, _) => "click a point on the circle",
            (Kind::DimLeader, _) => "click the end of the line · a form takes the text",
            (Kind::Bezier, 1) => "click the first control point",
            (Kind::Bezier, 2) => "click the end",
            (Kind::Bezier, _) => "click the second control point · double-click ends",
            (Kind::Text | Kind::Barcode | Kind::ViaStack | Kind::ReferenceImage | Kind::Via | Kind::Point | Kind::Characteristics | Kind::StackupTable | Kind::DrillChart | Kind::ImportGraphics, _) => d.kind.first(),
        }
    };
    if d.kind == Kind::Zone {
        let net = d.net.and_then(|code| s.doc.nets.iter().find(|n| n.code == code));
        return match net {
            Some(net) => format!("{name} · {} · {next}", net.label()),
            None if d.points.is_empty() => format!("{name} · no net · set at the first click"),
            None => format!("{name} · no net · {next}"),
        };
    }
    if d.kind == Kind::Via {
        return match super::super::via_card::via_pair(s) {
            Some((top, bottom)) => format!("{name} · {top}/{bottom} · {next}"),
            None => format!("{name} · {next}"),
        };
    }
    if d.kind == Kind::Barcode {
        let size = dimension_label("", 40_000_000.0, units(s), true);
        return format!("{name} · {size} \u{d7} {size} · {next}");
    }
    if matches!(d.kind, Kind::RuleArea | Kind::ZoneCutout | Kind::ZoneSimilar | Kind::ViaStitching | Kind::Text | Kind::Barcode | Kind::ViaStack | Kind::ReferenceImage | Kind::Via | Kind::Point | Kind::Grid | Kind::Table | Kind::TextBox | Kind::Characteristics | Kind::StackupTable | Kind::DrillChart | Kind::ImportGraphics) {
        return format!("{name} · {next}");
    }
    let snap = match (d.angle_snap && matches!(d.kind, Kind::Line | Kind::Arc), d.ortho && d.kind == Kind::Line) {
        (true, true) => " · constrained to H, V",
        (true, false) => " · constrained to H, V, 45",
        _ => "",
    };
    format!("{name} · {width}{snap} · {next}")
}
