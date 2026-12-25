use crate::container::{Container, Error as CfbError};
use crate::records::{binary_records, prop_records, Body, Props, Reader, RecordError};
use std::path::Path;

pub const UNITS_PER_MM: f64 = 10_000.0 / 0.0254;
pub const NO_INDEX: u16 = 0xFFFF;

#[derive(Debug, thiserror::Error)]
pub enum PcbError {
    #[error(transparent)]
    Container(#[from] CfbError),
    #[error("{stream}: {source}")]
    Record { stream: &'static str, source: RecordError },
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Point {
    pub x: i32,
    pub y: i32,
}

#[derive(Debug, Clone, Copy)]
pub struct Common {
    pub layer: u8,
    pub flags: u16,
    pub net: u16,
    pub polygon: u16,
    pub component: u16,
}

impl Common {
    fn read(b: &[u8]) -> Self {
        Self { layer: b.u8_at(0), flags: b.u16_at(1), net: b.u16_at(3), polygon: b.u16_at(5), component: b.u16_at(7) }
    }
    pub fn locked(&self) -> bool {
        self.flags & 0x0004 == 0
    }
    pub fn is_keepout(&self) -> bool {
        self.flags & 0x0200 != 0
    }
    pub fn is_polygon_outline(&self) -> bool {
        self.flags & 0x0002 != 0
    }
    pub fn fab_testpoint(&self) -> (bool, bool) {
        (self.flags & 0x0080 != 0, self.flags & 0x0100 != 0)
    }
}

#[derive(Debug, Clone)]
pub struct Track {
    pub common: Common,
    pub start: Point,
    pub end: Point,
    pub width: i32,
}

#[derive(Debug, Clone)]
pub struct Arc {
    pub common: Common,
    pub center: Point,
    pub radius: i32,
    pub start_angle: f64,
    pub end_angle: f64,
    pub width: i32,
}

#[derive(Debug, Clone)]
pub struct Via {
    pub common: Common,
    pub pos: Point,
    pub diameter: i32,
    pub hole: i32,
    pub start_layer: u8,
    pub end_layer: u8,
    pub mask_expansion: Option<i32>,
    pub assy_testpoint: (bool, bool),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PadShape {
    Round,
    Rect,
    Octagon,
    RoundRect(u8),
    Unknown(u8),
}

impl PadShape {
    fn from_byte(b: u8) -> Self {
        match b {
            1 => Self::Round,
            2 => Self::Rect,
            3 => Self::Octagon,
            other => Self::Unknown(other),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HoleShape {
    Round,
    Square,
    Slot { length: i32 },
}

#[derive(Debug, Clone)]
pub struct Pad {
    pub common: Common,
    pub name: String,
    pub pos: Point,
    pub size_top: Point,
    pub size_mid: Point,
    pub size_bottom: Point,
    pub shape_top: PadShape,
    pub shape_mid: PadShape,
    pub shape_bottom: PadShape,
    pub hole: i32,
    pub hole_shape: HoleShape,
    pub hole_rotation: f64,
    pub rotation: f64,
    pub plated: bool,
    pub paste_expansion: Option<i32>,
    pub mask_expansion: Option<i32>,
    pub assy_testpoint: (bool, bool),
}

#[derive(Debug, Clone)]
pub struct Fill {
    pub common: Common,
    pub p1: Point,
    pub p2: Point,
    pub rotation: f64,
}

#[derive(Debug, Clone)]
pub struct Region {
    pub common: Common,
    pub props: Props,
    pub outline: Vec<(f64, f64)>,
    pub holes: Vec<Vec<(f64, f64)>>,
}

impl Region {
    pub fn kind(&self) -> i64 {
        self.props.int("KIND").unwrap_or(0)
    }
    pub fn is_board_cutout(&self) -> bool {
        self.props.bool("ISBOARDCUTOUT")
    }
}

#[derive(Debug, Clone)]
pub struct Text {
    pub common: Common,
    pub pos: Point,
    pub height: i32,
    pub rotation: f64,
    pub mirrored: bool,
    pub stroke_width: i32,
    pub is_designator: bool,
    pub is_comment: bool,
    pub font_type: u8,
    pub stroke_font: u16,
    pub frame: Option<(i32, i32, u8)>,
    pub font_name: String,
    pub bold: bool,
    pub italic: bool,
    pub text: String,
}

#[derive(Debug, Clone)]
pub struct Component {
    pub props: Props,
    pub pos: Point,
    pub rotation: f64,
    pub bottom: bool,
    pub designator: String,
    pub pattern: String,
}

impl Component {
    pub fn source_designator(&self) -> &str {
        self.props.str("SOURCEDESIGNATOR")
    }
    pub fn source_unique_id(&self) -> &str {
        self.props.str("SOURCEUNIQUEID")
    }
}

#[derive(Debug, Clone)]
pub struct Net {
    pub name: String,
}

#[derive(Debug, Clone, Copy)]
pub enum OutlineSeg {
    Line { from: (f64, f64) },
    Arc { from: (f64, f64), center: (f64, f64), radius: f64, start_angle: f64, end_angle: f64 },
}

#[derive(Debug, Default)]
pub struct PcbDoc {
    pub board: Props,
    pub board_outline: Vec<OutlineSeg>,
    pub nets: Vec<Net>,
    pub components: Vec<Component>,
    pub tracks: Vec<Track>,
    pub arcs: Vec<Arc>,
    pub vias: Vec<Via>,
    pub pads: Vec<Pad>,
    pub fills: Vec<Fill>,
    pub regions: Vec<Region>,
    pub shape_regions: Vec<Region>,
    pub texts: Vec<Text>,
    pub rules: Vec<Props>,
    pub waivers: Vec<Props>,
    pub classes: Vec<Props>,
    pub polygons: Vec<Props>,
    pub extended: Vec<Props>,
    pub raw: RawPrims,
}

#[derive(Debug, Clone, Default)]
pub struct RawPrims {
    pub tracks: Vec<Vec<Vec<u8>>>,
    pub arcs: Vec<Vec<Vec<u8>>>,
    pub vias: Vec<Vec<Vec<u8>>>,
    pub pads: Vec<Vec<Vec<u8>>>,
    pub fills: Vec<Vec<Vec<u8>>>,
    pub texts: Vec<Vec<Vec<u8>>>,
}

fn pt(b: &[u8], off: usize) -> Point {
    Point { x: b.i32_at(off), y: b.i32_at(off + 4) }
}

fn string_block(b: &[u8]) -> String {
    match b.split_first() {
        Some((&n, rest)) => rest.iter().take(n as usize).map(|&c| c as char).collect(),
        None => String::new(),
    }
}

pub(crate) fn track(b: &[u8]) -> Track {
    Track { common: Common::read(b), start: pt(b, 13), end: pt(b, 21), width: b.i32_at(29) }
}

pub(crate) fn arc(b: &[u8]) -> Arc {
    Arc { common: Common::read(b), center: pt(b, 13), radius: b.i32_at(21), start_angle: b.f64_at(25), end_angle: b.f64_at(33), width: b.i32_at(41) }
}

pub(crate) fn via(b: &[u8]) -> Via {
    Via { common: Common::read(b), pos: pt(b, 13), diameter: b.i32_at(21), hole: b.i32_at(25), start_layer: b.u8_at(29), end_layer: b.u8_at(30), mask_expansion: (b.len() > 66 && b.u8_at(66) == 2).then(|| b.i32_at(54)), assy_testpoint: flag_pair(b, 207) }
}

fn flag_pair(b: &[u8], at: usize) -> (bool, bool) {
    (b.len() > at && b[at] != 0, b.len() > at + 1 && b[at + 1] != 0)
}

pub(crate) fn fill(b: &[u8]) -> Fill {
    Fill { common: Common::read(b), p1: pt(b, 13), p2: pt(b, 21), rotation: b.f64_at(29) }
}

pub(crate) fn pad(s: &[&[u8]]) -> Pad {
    let b = s[4];
    let sr6 = s[5];
    let mut shape_top = PadShape::from_byte(b.u8_at(49));
    let mut shape_mid = PadShape::from_byte(b.u8_at(50));
    let mut shape_bottom = PadShape::from_byte(b.u8_at(51));
    let mut hole_shape = HoleShape::Round;
    let mut hole_rotation = 0.0;
    if sr6.len() >= 596 {
        hole_shape = match sr6.u8_at(262) {
            1 => HoleShape::Square,
            2 => HoleShape::Slot { length: sr6.i32_at(263) },
            _ => HoleShape::Round,
        };
        hole_rotation = sr6.f64_at(267);
        if sr6.u8_at(531) != 0 {
            let alt = |i: usize| match sr6.u8_at(532 + i) {
                9 => Some(PadShape::RoundRect(sr6.u8_at(564 + i))),
                0 => None,
                x => Some(PadShape::from_byte(x)),
            };
            if let Some(s) = alt(0) {
                shape_top = s;
            }
            if let Some(s) = alt(1) {
                shape_mid = s;
            }
            if let Some(s) = alt(31) {
                shape_bottom = s;
            }
        }
    }
    Pad {
        common: Common::read(b),
        name: string_block(s[0]),
        pos: pt(b, 13),
        size_top: pt(b, 21),
        size_mid: pt(b, 29),
        size_bottom: pt(b, 37),
        hole: b.i32_at(45),
        shape_top,
        shape_mid,
        shape_bottom,
        hole_shape,
        hole_rotation,
        rotation: b.f64_at(52),
        plated: b.u8_at(60) != 0,
        paste_expansion: (b.u8_at(101) == 2).then(|| b.i32_at(86)),
        mask_expansion: (b.u8_at(102) == 2).then(|| b.i32_at(90)),
        assy_testpoint: flag_pair(b, 118),
    }
}

fn utf16_name(b: &[u8]) -> String {
    let units: Vec<u16> = b.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).take_while(|&u| u != 0).collect();
    String::from_utf16_lossy(&units)
}

pub(crate) fn text(s: &[&[u8]], wide: &std::collections::HashMap<u32, String>) -> Text {
    let b = s[0];
    let long = b.len() >= 123;
    let mut text = string_block(s[1]);
    if long {
        if let Some(w) = wide.get(&b.u32_at(115)) {
            text = w.clone();
        }
    }
    Text {
        common: Common::read(b),
        pos: pt(b, 13),
        height: b.i32_at(21),
        rotation: b.f64_at(27),
        mirrored: b.u8_at(35) != 0,
        stroke_width: b.i32_at(36),
        is_comment: long && b.u8_at(40) != 0,
        is_designator: long && b.u8_at(41) != 0,
        font_type: if b.len() > 160 { b.u8_at(160) } else if long { b.u8_at(43) } else { 0 },
        stroke_font: b.u16_at(25),
        frame: (b.len() > 230 && b.u8_at(230) != 0).then(|| (b.i32_at(124), b.i32_at(128), b.u8_at(132))),
        font_name: if long { utf16_name(&b[46..110]) } else { String::new() },
        bold: long && b.u8_at(44) != 0,
        italic: long && b.u8_at(45) != 0,
        text: text.replace("\r\n", "\n"),
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum MaskMode {
    Rule,
    Manual(i32),
}

impl PcbDoc {
    pub fn mask_modes(&self) -> std::collections::HashMap<(String, u32), (Option<MaskMode>, Option<MaskMode>)> {
        let mut m = std::collections::HashMap::new();
        for p in self.extended.iter().filter(|p| p.str("TYPE").eq_ignore_ascii_case("Mask")) {
            let Some(index) = p.int("PRIMITIVEINDEX").filter(|&i| i >= 0) else { continue };
            let mode = |k: &str, v: &str| match p.str(k) {
                x if x.eq_ignore_ascii_case("Rule") => Some(MaskMode::Rule),
                x if x.eq_ignore_ascii_case("Manual") => Some(MaskMode::Manual(p.coord(v).unwrap_or(0) as i32)),
                _ => None,
            };
            let modes = (mode("SOLDERMASKEXPANSIONMODE", "SOLDERMASKEXPANSION_MANUAL"), mode("PASTEMASKEXPANSIONMODE", "PASTEMASKEXPANSION_MANUAL"));
            m.insert((p.str("PRIMITIVEOBJECTID").to_ascii_lowercase(), index as u32), modes);
        }
        m
    }
}

pub(crate) fn region(b: &[u8], extended: bool) -> Result<Region, RecordError> {
    let common = Common::read(b);
    let hole_count = b.u16_at(14) as usize;
    let mut r = Reader::new(b);
    r.pos = 18;
    let plen = (r.u32()? & 0x00FF_FFFF) as usize;
    let props = Props::parse(r.bytes(plen)?);
    let n = r.u32()? as usize;
    let mut outline = Vec::with_capacity(n + 1);
    if extended {
        let mut verts = Vec::with_capacity(n + 1);
        for _ in 0..=n {
            let v = r.bytes(37)?;
            verts.push(v);
        }
        for (i, v) in verts.iter().enumerate().take(n) {
            let p = (v.i32_at(1) as f64, v.i32_at(5) as f64);
            outline.push(p);
            if v.u8_at(0) != 0 {
                let c = (v.i32_at(9) as f64, v.i32_at(13) as f64);
                let rad = v.i32_at(17) as f64;
                let (sa, ea) = (v.f64_at(21), v.f64_at(29));
                let next = verts[i + 1];
                let q = (next.i32_at(1) as f64, next.i32_at(5) as f64);
                flatten_arc_between(&mut outline, p, q, c, rad, sa, ea);
            }
        }
    } else {
        for _ in 0..n {
            outline.push((r.f64()?, r.f64()?));
        }
    }
    let mut holes = Vec::with_capacity(hole_count);
    for _ in 0..hole_count {
        let m = r.u32()? as usize;
        let mut h = Vec::with_capacity(m);
        for _ in 0..m {
            h.push((r.f64()?, r.f64()?));
        }
        holes.push(h);
    }
    Ok(Region { common, props, outline, holes })
}

fn flatten_arc_between(out: &mut Vec<(f64, f64)>, p: (f64, f64), q: (f64, f64), c: (f64, f64), r: f64, sa: f64, ea: f64) {
    if r <= 0.0 {
        return;
    }
    let ang = |pt: (f64, f64)| (pt.1 - c.1).atan2(pt.0 - c.0).to_degrees();
    let a0 = ang(p);
    let a1 = ang(q);
    let mut span = ea - sa;
    if span <= 0.0 {
        span += 360.0;
    }
    let mut sweep = a1 - a0;
    let ccw = ((sweep.rem_euclid(360.0)) - span).abs() < ((-sweep).rem_euclid(360.0) - span).abs();
    sweep = if ccw { sweep.rem_euclid(360.0) } else { -((-sweep).rem_euclid(360.0)) };
    let steps = ((sweep.abs() / 10.0).ceil() as usize).max(1);
    for i in 1..steps {
        let a = (a0 + sweep * i as f64 / steps as f64).to_radians();
        out.push((c.0 + r * a.cos(), c.1 + r * a.sin()));
    }
}

fn board_outline(p: &Props) -> Vec<OutlineSeg> {
    let mut segs = Vec::new();
    let mut i = 0;
    while let (Some(x), Some(y)) = (p.coord(&format!("VX{i}")), p.coord(&format!("VY{i}"))) {
        let from = (x as f64, y as f64);
        if p.int(&format!("KIND{i}")) == Some(1) {
            let num = |k: &str| p.get(&format!("{k}{i}")).and_then(|v| v.trim().parse::<f64>().ok()).unwrap_or(0.0);
            segs.push(OutlineSeg::Arc {
                from,
                center: (p.coord(&format!("CX{i}")).unwrap_or(0) as f64, p.coord(&format!("CY{i}")).unwrap_or(0) as f64),
                radius: p.coord(&format!("R{i}")).unwrap_or(0) as f64,
                start_angle: num("SA"),
                end_angle: num("EA"),
            });
        } else {
            segs.push(OutlineSeg::Line { from });
        }
        i += 1;
    }
    segs
}

impl PcbDoc {
    pub fn open(path: impl AsRef<Path>) -> Result<Self, PcbError> {
        let mut c = Container::open(path)?;
        let mut doc = PcbDoc::default();
        let streams: Vec<String> = c.streams().into_iter().map(|s| s.path).collect();
        let mut read = |name: &str| -> Result<Vec<u8>, PcbError> {
            if streams.iter().any(|s| s == name) { Ok(c.read(name)?) } else { Ok(Vec::new()) }
        };
        macro_rules! rec {
            ($stream:literal, $res:expr) => {
                $res.map_err(|source| PcbError::Record { stream: $stream, source })?
            };
        }

        let data = read("/Board6/Data")?;
        if let Some(p) = prop_records(&data).next() {
            doc.board = rec!("Board6", p);
            doc.board_outline = board_outline(&doc.board);
        }

        if let Ok(data) = read("/Polygons6/Data") {
            doc.polygons = prop_records(&data).map_while(Result::ok).collect();
        }
        if let Ok(data) = read("/ExtendedPrimitiveInformation/Data") {
            doc.extended = prop_records(&data).map_while(Result::ok).collect();
        }
        if let Ok(data) = read("/Classes6/Data") {
            doc.classes = prop_records(&data).map_while(Result::ok).collect();
        }
        if let Ok(data) = read("/WaivedViolations/Data") {
            doc.waivers = prop_records(&data).map_while(Result::ok).collect();
        }
        if let Ok(data) = read("/Rules6/Data") {
            let mut r = Reader::new(&data);
            while r.remaining() >= 6 {
                let Ok(_tag) = r.u16() else { break };
                let Ok(len) = r.u32() else { break };
                let Ok(body) = r.bytes((len & 0x00FF_FFFF) as usize) else { break };
                doc.rules.push(Props::parse(body));
            }
        }
        for p in prop_records(&read("/Nets6/Data")?) {
            doc.nets.push(Net { name: rec!("Nets6", p).str("NAME").to_string() });
        }

        for p in prop_records(&read("/Components6/Data")?) {
            let p = rec!("Components6", p);
            doc.components.push(Component {
                pos: Point { x: p.coord("X").unwrap_or(0) as i32, y: p.coord("Y").unwrap_or(0) as i32 },
                rotation: p.get("ROTATION").and_then(|v| v.trim().parse().ok()).unwrap_or(0.0),
                bottom: p.str("LAYER").eq_ignore_ascii_case("BOTTOM"),
                designator: p.str("SOURCEDESIGNATOR").to_string(),
                pattern: p.str("PATTERN").to_string(),
                props: p,
            });
        }

        for s in binary_records(&read("/Tracks6/Data")?, 4, 1) {
            doc.tracks.push(track(rec!("Tracks6", s)[0]));
        }

        for s in binary_records(&read("/Arcs6/Data")?, 1, 1) {
            doc.arcs.push(arc(rec!("Arcs6", s)[0]));
        }

        for s in binary_records(&read("/Vias6/Data")?, 3, 1) {
            doc.vias.push(via(rec!("Vias6", s)[0]));
        }

        for s in binary_records(&read("/Pads6/Data")?, 2, 6) {
            doc.pads.push(pad(&rec!("Pads6", s)));
        }

        for s in binary_records(&read("/Fills6/Data")?, 6, 1) {
            doc.fills.push(fill(rec!("Fills6", s)[0]));
        }

        for s in binary_records(&read("/Regions6/Data")?, 11, 1) {
            let s = rec!("Regions6", s);
            doc.regions.push(rec!("Regions6", region(s[0], false)));
        }

        for s in binary_records(&read("/ShapeBasedRegions6/Data")?, 11, 1) {
            let s = rec!("ShapeBasedRegions6", s);
            doc.shape_regions.push(rec!("ShapeBasedRegions6", region(s[0], true)));
        }
        let mut wide = std::collections::HashMap::new();
        {
            let data = read("/WideStrings6/Data")?;
            let mut r = Reader::new(&data);
            while r.remaining() >= 8 {
                let (Ok(idx), Ok(len)) = (r.u32(), r.u32()) else { break };
                let Ok(bytes) = r.bytes(len as usize) else { break };
                let units: Vec<u16> = bytes.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).take_while(|&u| u != 0).collect();
                wide.insert(idx, String::from_utf16_lossy(&units));
            }
        }
        for s in binary_records(&read("/Texts6/Data")?, 5, 2) {
            doc.texts.push(text(&rec!("Texts6", s), &wide));
        }
        for t in doc.texts.iter().filter(|t| t.is_designator) {
            if let Some(c) = doc.components.get_mut(t.common.component as usize) {
                if !t.text.is_empty() && !t.text.starts_with('.') {
                    c.designator = t.text.clone();
                }
            }
        }
        Ok(doc)
    }

    pub fn net_name(&self, idx: u16) -> Option<&str> {
        if idx == NO_INDEX { None } else { self.nets.get(idx as usize).map(|n| n.name.as_str()) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn via_test_points() {
        let mut b = vec![0u8; 321];
        b[1] = 0xE8;
        let v = via(&b);
        assert_eq!(v.common.fab_testpoint(), (true, false));
        assert_eq!(v.assy_testpoint, (false, false));
        b[1] = 0x6C;
        b[208] = 1;
        let v = via(&b);
        assert_eq!(v.common.fab_testpoint(), (false, false));
        assert_eq!(v.assy_testpoint, (false, true));
        assert_eq!(via(&b[..100]).assy_testpoint, (false, false));
    }
}
