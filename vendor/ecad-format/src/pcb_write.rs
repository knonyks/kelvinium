use crate::container::Container;
use crate::pcb::{Arc, Common, Fill, Pad, PadShape, Point, Text, Track, Via, NO_INDEX};
use crate::records::{binary_records, Props, RecordError};
use std::collections::{HashMap, HashSet};
use std::io::Write;
use std::path::Path;

#[derive(Debug, thiserror::Error)]
pub enum WriteError {
    #[error("io: {0}")]
    Io(#[from] std::io::Error),
    #[error(transparent)]
    Container(#[from] crate::container::Error),
    #[error("{stream}: {source}")]
    Record { stream: &'static str, source: RecordError },
    #[error("cannot add a new {0}: the original document has no record of that kind to use as a template")]
    NoTemplate(&'static str),
}

#[derive(Debug, Clone)]
pub struct StreamEdit<T> {
    pub managed: HashSet<u32>,
    pub items: Vec<(Option<u32>, T)>,
    pub templates: HashMap<usize, Vec<Vec<u8>>>,
}

impl<T> Default for StreamEdit<T> {
    fn default() -> Self {
        StreamEdit { managed: HashSet::new(), items: vec![], templates: HashMap::new() }
    }
}

fn builtin_template(kind: u8) -> Option<Vec<Vec<u8>>> {
    let body = |len: usize| {
        let mut b = vec![0u8; len];
        b[..13].copy_from_slice(&[1, 0x0c, 0x00, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff]);
        b
    };
    Some(match kind {
        4 => vec![body(49)],
        1 => vec![body(60)],
        6 => vec![body(50)],
        3 => vec![body(321)],
        5 => {
            let mut b = body(252);
            put_u16(&mut b, 25, 1);
            for (i, u) in "Arial".encode_utf16().enumerate() {
                put_u16(&mut b, 46 + 2 * i, u);
                put_u16(&mut b, 161 + 2 * i, u);
            }
            for (off, bytes) in [
                (78usize, &[0x0d, 0x00, 0xf0, 0xf0, 0xbb, 0x2d, 0x01][..]),
                (126, &[0x02, 0x00]),
                (132, &[0x05]),
                (141, &[0x20, 0x0b, 0x20]),
                (158, &[0x01]),
                (206, &[0x1d, 0x00, 0x80, 0xee, 0xbb, 0x2d, 0x01]),
                (220, &[0x08, 0x00, 0x00, 0x00, 0x61, 0x01, 0x06, 0x00, 0x03, 0x01]),
                (235, &[0x80]),
                (239, &[0x80]),
            ] {
                b[off..off + bytes.len()].copy_from_slice(bytes);
            }
            for x in &mut b[173..200] {
                *x = 0x80;
            }
            vec![b, vec![0]]
        }
        2 => vec![vec![0], vec![0], vec![4, b'|', b'&', b'|', b'0'], vec![0], body(194), vec![]],
        _ => return None,
    })
}

#[derive(Debug, Clone)]
pub struct RegionGeom {
    pub common: Common,
    pub outline: Vec<(f64, f64)>,
    pub holes: Vec<Vec<(f64, f64)>>,
}

#[derive(Debug, Clone)]
pub struct ComponentPlacement {
    pub pos: Point,
    pub rotation: f64,
    pub bottom: bool,
    pub locked: bool,
    pub designator: String,
    pub deleted: bool,
    pub new: Option<NewComponent>,
    pub renamed_from: Option<String>,
}

#[derive(Debug, Clone, Default)]
pub struct NewComponent {
    pub pattern: String,
    pub lib_ref: String,
    pub description: String,
    pub component_library: String,
    pub footprint_library: String,
    pub unique_id: String,
    pub source_unique_id: String,
    pub hierarchical_path: String,
    pub name_on: bool,
    pub comment_on: bool,
}

pub fn component_record(c: &ComponentPlacement, n: &NewComponent) -> Vec<u8> {
    let mil = |v: i32| format!("{:.4}mil", v as f64 / 10_000.0);
    let tf = |b: bool| if b { "TRUE" } else { "FALSE" };
    let props: Vec<(&str, String)> = vec![
        ("SELECTION", "FALSE".into()),
        ("LAYER", if c.bottom { "BOTTOM".into() } else { "TOP".into() }),
        ("LOCKED", tf(c.locked).into()),
        ("POLYGONOUTLINE", "FALSE".into()),
        ("USERROUTED", "TRUE".into()),
        ("KEEPOUT", "FALSE".into()),
        ("PRIMITIVELOCK", "TRUE".into()),
        ("X", mil(c.pos.x)),
        ("Y", mil(c.pos.y)),
        ("PATTERN", n.pattern.clone()),
        ("NAMEON", tf(n.name_on).into()),
        ("COMMENTON", tf(n.comment_on).into()),
        ("GROUPNUM", "0".into()),
        ("COUNT", "0".into()),
        ("ROTATION", delphi_float(c.rotation)),
        ("COMMENTAUTOPOSITION", "3".into()),
        ("UNIONINDEX", "0".into()),
        ("SOURCEDESIGNATOR", c.designator.clone()),
        ("SOURCEUNIQUEID", n.source_unique_id.clone()),
        ("SOURCEHIERARCHICALPATH", n.hierarchical_path.clone()),
        ("SOURCEFOOTPRINTLIBRARY", n.footprint_library.clone()),
        ("SOURCECOMPONENTLIBRARY", n.component_library.clone()),
        ("SOURCELIBREFERENCE", n.lib_ref.clone()),
        ("SOURCEDESCRIPTION", n.description.clone()),
        ("UNIQUEID", n.unique_id.clone()),
        ("JUMPERSVISIBLE", "TRUE".into()),
    ];
    let mut out = vec![];
    for (k, v) in props {
        out.push(b'|');
        out.extend(format!("{k}={v}").chars().map(|ch| if (ch as u32) < 256 { ch as u8 } else { b'?' }));
    }
    out.push(0);
    out
}

pub fn net_record(name: &str, unique_id: &str) -> Vec<u8> {
    let mut out: Vec<u8> = format!(
        "|SELECTION=FALSE|LAYER=TOP|LOCKED=FALSE|POLYGONOUTLINE=FALSE|USERROUTED=TRUE|KEEPOUT=FALSE|UNIONINDEX=0|PRIMITIVELOCK=FALSE|NAME={name}|VISIBLE=TRUE|COLOR=7709086|LOOPREMOVAL=TRUE|OVERRIDECOLORFORDRAW=FALSE|UNIQUEID={unique_id}|JUMPERSVISIBLE=TRUE"
    )
    .chars()
    .map(|ch| if (ch as u32) < 256 { ch as u8 } else { b'?' })
    .collect();
    out.push(0);
    out
}

#[derive(Debug, Clone, Default)]
pub struct Edits {
    pub tracks: StreamEdit<Track>,
    pub arcs: StreamEdit<Arc>,
    pub vias: StreamEdit<Via>,
    pub pads: StreamEdit<Pad>,
    pub fills: StreamEdit<Fill>,
    pub texts: StreamEdit<Text>,
    pub regions: StreamEdit<RegionGeom>,
    pub components: Vec<ComponentPlacement>,
    pub new_nets: Vec<(String, String)>,
    pub net_names: Vec<String>,
    pub board_nums: Vec<(&'static str, f64)>,
    pub board_texts: Vec<(String, String)>,
    pub board_drop: Vec<String>,
    pub board_guide_keys: Vec<(String, String)>,
    pub class_members: Vec<(String, usize, Vec<String>, String)>,
    pub net_class_members: Vec<(String, usize, Vec<String>, String)>,
    pub class_drops: Vec<(String, usize, Vec<String>)>,
    pub net_class_drops: Vec<(String, usize, Vec<String>)>,
    pub new_rules: Vec<(u16, String)>,
}

pub fn room_rule(name: &str, layer: &str, priority: i64, lo: (f64, f64), hi: (f64, f64), unique_id: &str) -> String {
    let corners = [(lo.0, lo.1), (hi.0, lo.1), (hi.0, hi.1), (lo.0, hi.1), (lo.0, lo.1)];
    let z = " 0.00000000000000E+0000";
    let v: String = corners.iter().enumerate().map(|(i, (x, y))| format!("|KIND{i}=0|VX{i}={}mil|VY{i}={}mil|CX{i}=0mil|CY{i}=0mil|SA{i}={z}|EA{i}={z}|R{i}=0mil", fmt_mil(*x), fmt_mil(*y))).collect();
    format!(
        "|SELECTION=FALSE|LAYER={layer}|LOCKED=FALSE|POLYGONOUTLINE=FALSE|USERROUTED=TRUE|KEEPOUT=FALSE|UNIONINDEX=0|RULEKIND=RoomDefinition|NETSCOPE=AnyNet|LAYERKIND=SameLayer|SCOPE1EXPRESSION=InComponentClass('{name}')|SCOPE2EXPRESSION=All|NAME={name}|ENABLED=TRUE|PRIORITY={priority}|COMMENT=|UNIQUEID={unique_id}|DEFINEDBYLOGICALDOCUMENT=TRUE{v}|CONFINEMENTSTYLE=ConfineIn|FORMATCOPY=FALSE|LOCKCOMPONENTS=FALSE"
    )
}

fn fmt_mil(v: f64) -> String {
    let s = format!("{:.4}", v);
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s == "-0" { "0".into() } else { s.into() }
}

fn n_ref<'a>(p: &'a crate::records::Props) -> &'a str {
    p.get("NAME").unwrap_or("")
}

pub fn component_class_record(name: &str, members: &[String], unique_id: &str) -> Vec<u8> {
    class_record(name, 1, members, unique_id)
}

pub fn class_record(name: &str, kind: i64, members: &[String], unique_id: &str) -> Vec<u8> {
    let m: String = members.iter().enumerate().map(|(i, d)| format!("|M{i}={d}")).collect();
    let mut out: Vec<u8> = format!("|NAME={name}|KIND={kind}|SUPERCLASS=FALSE{m}|SELECTED=FALSE|SCHAUTOGENERATEDCLUSTER=FALSE|UNIQUEID={unique_id}")
        .chars()
        .map(|ch| if (ch as u32) < 256 { ch as u8 } else { b'?' })
        .collect();
    out.push(0);
    out
}

pub fn add_class_members(raw: &[u8], name: &str, add: &[String]) -> Option<Vec<u8>> {
    add_members(raw, 1, name, add)
}

pub fn add_members(raw: &[u8], kind: i64, name: &str, add: &[String]) -> Option<Vec<u8>> {
    let kind = kind.to_string();
    let end = raw.iter().position(|&b| b == 0).unwrap_or(raw.len());
    let text: String = raw[..end].iter().map(|&b| b as char).collect();
    let parts: Vec<&str> = text.split('|').collect();
    let val = |key: &str| parts.iter().find_map(|p| p.split_once('=').filter(|(k, _)| k.trim().eq_ignore_ascii_case(key)).map(|(_, v)| v.trim()));
    if val("KIND") != Some(kind.as_str()) || !val("NAME").is_some_and(|n| n.eq_ignore_ascii_case(name)) {
        return None;
    }
    let is_member = |p: &str| p.split_once('=').is_some_and(|(k, _)| k.len() > 1 && k.starts_with(['M', 'm']) && k[1..].bytes().all(|b| b.is_ascii_digit()));
    let n = parts.iter().filter(|p| is_member(p)).count();
    let last = parts.iter().rposition(|p| is_member(p)).or_else(|| parts.iter().position(|p| p.split_once('=').is_some_and(|(k, _)| k.eq_ignore_ascii_case("SUPERCLASS"))))?;
    let mut out: Vec<String> = parts.iter().map(|p| p.to_string()).collect();
    for (i, d) in add.iter().enumerate() {
        out.insert(last + 1 + i, format!("M{}={d}", n + i));
    }
    let mut out: Vec<u8> = out.join("|").chars().map(|c| if (c as u32) < 256 { c as u8 } else { b'?' }).collect();
    out.push(0);
    Some(out)
}

pub fn patch_board(data: &[u8], nums: &[(&'static str, f64)]) -> Option<Vec<u8>> {
    patch_board_with(data, nums, &[])
}

pub fn patch_board_with(data: &[u8], nums: &[(&'static str, f64)], texts: &[(String, String)]) -> Option<Vec<u8>> {
    let len = u32::from_le_bytes(data.get(..4)?.try_into().ok()?) as usize;
    let rec = data.get(4..4 + len)?;
    let text: String = rec.iter().take_while(|&&b| b != 0).map(|&b| b as char).collect();
    let raw = |k: &str| text.split('|').find_map(|p| p.split_once('=').filter(|(a, _)| a.trim().eq_ignore_ascii_case(k)).map(|(_, v)| v.trim().to_string()));
    let current = |k: &str| raw(k).and_then(|v| v.parse::<f64>().ok());
    let mut updates: Vec<(&str, String)> = nums.iter().filter(|(k, v)| current(k).is_none_or(|c| (c - v).abs() > 1e-6)).map(|(k, v)| (*k, format!("{v:.6}"))).collect();
    updates.extend(texts.iter().filter(|(k, v)| raw(k).is_none_or(|c| !c.eq_ignore_ascii_case(v))).map(|(k, v)| (k.as_str(), v.clone())));
    if updates.is_empty() {
        return None;
    }
    let rec = patch_props(rec, &updates);
    let mut out = (rec.len() as u32).to_le_bytes().to_vec();
    out.extend_from_slice(&rec);
    out.extend_from_slice(&data[4 + len..]);
    Some(out)
}

pub fn drop_board_keys(data: &[u8], prefixes: &[String]) -> Option<Vec<u8>> {
    if prefixes.is_empty() {
        return None;
    }
    let len = u32::from_le_bytes(data.get(..4)?.try_into().ok()?) as usize;
    let rec = data.get(4..4 + len)?;
    let end = rec.iter().position(|&b| b == 0).unwrap_or(rec.len());
    let text: String = rec[..end].iter().map(|&b| b as char).collect();
    let gone = |p: &str| p.split_once('=').is_some_and(|(k, _)| prefixes.iter().any(|x| k.trim().to_ascii_uppercase().starts_with(&x.to_ascii_uppercase())));
    if !text.split('|').any(gone) {
        return None;
    }
    let kept: Vec<&str> = text.split('|').filter(|p| !gone(p)).collect();
    let mut rec2: Vec<u8> = kept.join("|").chars().map(|c| c as u8).collect();
    rec2.extend_from_slice(&rec[end..]);
    let mut out = (rec2.len() as u32).to_le_bytes().to_vec();
    out.extend(rec2);
    out.extend_from_slice(&data[4 + len..]);
    Some(out)
}

pub fn insert_guide_keys(data: &[u8], keys: &[(String, String)]) -> Option<Vec<u8>> {
    if keys.is_empty() {
        return None;
    }
    let len = u32::from_le_bytes(data.get(..4)?.try_into().ok()?) as usize;
    let rec = data.get(4..4 + len)?;
    let end = rec.iter().position(|&b| b == 0).unwrap_or(rec.len());
    let text: String = rec[..end].iter().map(|&b| b as char).collect();
    let mut parts: Vec<String> = text.split('|').map(str::to_string).collect();
    let is = |p: &str, pre: &str| p.split_once('=').is_some_and(|(k, _)| k.trim().strip_prefix(pre).is_some_and(|r| r.starts_with(|c: char| c.is_ascii_digit())));
    let at = match parts.iter().rposition(|p| is(p, "GU")) {
        Some(i) => i + 1,
        None => parts.iter().position(|p| is(p, "GR")).unwrap_or(parts.len()),
    };
    for (i, (k, v)) in keys.iter().enumerate() {
        parts.insert(at + i, format!("{k}={v}"));
    }
    let mut rec2: Vec<u8> = parts.join("|").chars().map(|c| if (c as u32) < 256 { c as u8 } else { b'?' }).collect();
    rec2.extend_from_slice(&rec[end..]);
    let mut out = (rec2.len() as u32).to_le_bytes().to_vec();
    out.extend(rec2);
    out.extend_from_slice(&data[4 + len..]);
    Some(out)
}

pub fn mil_text(v: f64) -> String {
    format!("{}mil", fmt_mil(v))
}

fn put_u8(b: &mut [u8], off: usize, v: u8) {
    if let Some(x) = b.get_mut(off) {
        *x = v;
    }
}
fn put_u16(b: &mut [u8], off: usize, v: u16) {
    if let Some(s) = b.get_mut(off..off + 2) {
        s.copy_from_slice(&v.to_le_bytes());
    }
}
fn put_i32(b: &mut [u8], off: usize, v: i32) {
    if let Some(s) = b.get_mut(off..off + 4) {
        s.copy_from_slice(&v.to_le_bytes());
    }
}
fn put_f64(b: &mut [u8], off: usize, v: f64) {
    if let Some(s) = b.get_mut(off..off + 8) {
        s.copy_from_slice(&v.to_le_bytes());
    }
}
fn put_pt(b: &mut [u8], off: usize, p: Point) {
    put_i32(b, off, p.x);
    put_i32(b, off + 4, p.y);
}

pub fn v7_layer_id(l: u8) -> Option<u32> {
    Some(match l {
        1 => 0x0100_0001,
        2..=31 => 0x0100_0000 + l as u32,
        32 => 0x0100_FFFF,
        33..=38 => 0x0103_0006 + (l - 33) as u32,
        39..=54 => 0x0101_0000 + (l - 38) as u32,
        55 => 0x0103_000C,
        56 => 0x0103_000D,
        57..=71 => 0x0102_0000 + (l - 56) as u32,
        73 => 0x0103_000E,
        74 => 0x0103_000F,
        _ => return None,
    })
}

pub fn v7_layer_name(l: u8) -> Option<String> {
    Some(match l {
        1 => "TOP".into(),
        2..=31 => format!("MID{}", l - 1),
        32 => "BOTTOM".into(),
        33 => "TOPOVERLAY".into(),
        34 => "BOTTOMOVERLAY".into(),
        35 => "TOPPASTE".into(),
        36 => "BOTTOMPASTE".into(),
        37 => "TOPSOLDER".into(),
        38 => "BOTTOMSOLDER".into(),
        39..=54 => format!("PLANE{}", l - 38),
        55 => "DRILLGUIDE".into(),
        56 => "KEEPOUT".into(),
        57..=71 => format!("MECHANICAL{}", l - 56),
        73 => "DRILLDRAWING".into(),
        74 => "MULTILAYER".into(),
        _ => return None,
    })
}

fn put_v7(b: &mut [u8], off: usize, old: u8, new: u8) {
    if old != new && b.len() >= off + 4 {
        if let Some(id) = v7_layer_id(new) {
            put_i32(b, off, id as i32);
        }
    }
}

fn set_region_v7(body: &[u8], plen: usize, name: &str) -> Vec<u8> {
    let text: String = body[22..22 + plen].iter().take_while(|&&c| c != 0).map(|&c| c as char).collect();
    let mut parts: Vec<String> = text.split('|').map(str::to_string).collect();
    match parts.iter_mut().find(|p| p.starts_with("V7_LAYER=")) {
        Some(p) => *p = format!("V7_LAYER={name}"),
        None => parts.insert(1.min(parts.len()), format!("V7_LAYER={name}")),
    }
    let mut props: Vec<u8> = parts.join("|").chars().map(|c| c as u8).collect();
    props.push(0);
    let mut out = body[..18].to_vec();
    let flags = u32::from_le_bytes([body[18], body[19], body[20], body[21]]) & 0xFF00_0000;
    out.extend_from_slice(&(flags | props.len() as u32).to_le_bytes());
    out.extend(props);
    out
}

fn put_common(b: &mut [u8], c: &Common, new: bool) {
    put_u8(b, 0, c.layer);
    let flags = u16::from_le_bytes([b[1], b[2]]);
    let flags = if c.locked() { flags & !0x0004 } else { flags | 0x0004 };
    put_u16(b, 1, if new { flags & !0x0002 } else { flags });
    put_u16(b, 3, c.net);
    put_u16(b, 5, c.polygon);
    put_u16(b, 7, c.component);
}

fn pad_shape_byte(s: PadShape) -> u8 {
    match s {
        PadShape::Round => 1,
        PadShape::Rect => 2,
        PadShape::Octagon => 3,
        PadShape::RoundRect(_) => 1,
        PadShape::Unknown(x) => x,
    }
}

fn string_block(s: &str) -> Vec<u8> {
    let bytes: Vec<u8> = s.chars().map(|c| if (c as u32) < 256 { c as u8 } else { b'?' }).take(255).collect();
    let mut out = vec![bytes.len() as u8];
    out.extend(bytes);
    out
}

pub fn delphi_float(v: f64) -> String {
    if v == 0.0 {
        return " 0.00000000000000E+0000".into();
    }
    let s = format!("{:.14E}", v.abs());
    let (m, e) = s.split_once('E').unwrap();
    let e: i32 = e.parse().unwrap();
    format!("{}{m}E{}{:04}", if v < 0.0 { "-" } else { " " }, if e < 0 { '-' } else { '+' }, e.abs())
}

pub fn patch_props(raw: &[u8], updates: &[(&str, String)]) -> Vec<u8> {
    let end = raw.iter().position(|&b| b == 0).unwrap_or(raw.len());
    let text: String = raw[..end].iter().map(|&b| b as char).collect();
    let mut done = vec![false; updates.len()];
    let mut parts: Vec<String> = text
        .split('|')
        .map(|part| {
            if let Some((k, _)) = part.split_once('=') {
                if let Some(i) = updates.iter().position(|(u, _)| u.eq_ignore_ascii_case(k.trim())) {
                    done[i] = true;
                    return format!("{k}={}", updates[i].1);
                }
            }
            part.to_string()
        })
        .collect();
    let closing = parts.len() > 1 && parts.last().is_some_and(|p| p.is_empty());
    if closing {
        parts.pop();
    }
    for (i, (k, v)) in updates.iter().enumerate() {
        if !done[i] {
            parts.push(format!("{k}={v}"));
        }
    }
    if closing {
        parts.push(String::new());
    }
    let mut out: Vec<u8> = parts.join("|").chars().map(|c| c as u8).collect();
    out.push(0);
    out
}

pub fn drop_class_members(raw: &[u8], gone: &HashSet<String>) -> Option<Vec<u8>> {
    drop_members(raw, 1, gone)
}

pub fn drop_members(raw: &[u8], kind: i64, gone: &HashSet<String>) -> Option<Vec<u8>> {
    let kind = kind.to_string();
    let end = raw.iter().position(|&b| b == 0).unwrap_or(raw.len());
    let text: String = raw[..end].iter().map(|&b| b as char).collect();
    let member = |part: &str| -> Option<String> {
        let (k, v) = part.split_once('=')?;
        let k = k.trim();
        (k.len() > 1 && (k.starts_with('M') || k.starts_with('m')) && k[1..].bytes().all(|b| b.is_ascii_digit())).then(|| v.to_string())
    };
    let parts: Vec<&str> = text.split('|').collect();
    if !parts.iter().any(|p| p.split_once('=').is_some_and(|(k, v)| k.trim().eq_ignore_ascii_case("KIND") && v.trim() == kind)) {
        return None;
    }
    if !parts.iter().filter_map(|p| member(p)).any(|v| gone.contains(&v)) {
        return None;
    }
    let mut n = 0;
    let out: Vec<String> = parts
        .iter()
        .filter_map(|p| match member(p) {
            Some(v) if gone.contains(&v) => None,
            Some(v) => {
                n += 1;
                Some(format!("M{}={v}", n - 1))
            }
            None => Some(p.to_string()),
        })
        .collect();
    let mut out: Vec<u8> = out.join("|").chars().map(|c| c as u8).collect();
    out.push(0);
    Some(out)
}

fn frame(kind: u8, subs: &[Vec<u8>]) -> Vec<u8> {
    let mut out = vec![kind];
    for s in subs {
        out.extend_from_slice(&(s.len() as u32).to_le_bytes());
        out.extend_from_slice(s);
    }
    out
}

struct Rewritten {
    data: Vec<u8>,
    count: u32,
    remap: HashMap<u32, Option<u32>>,
}

struct CompRemap(Vec<Option<u16>>);

impl CompRemap {
    fn apply(&self, b: &mut [u8]) -> bool {
        if self.0.is_empty() || b.len() < 9 {
            return true;
        }
        let c = u16::from_le_bytes([b[7], b[8]]);
        if c == NO_INDEX {
            return true;
        }
        match self.0.get(c as usize) {
            Some(Some(n)) => {
                put_u16(b, 7, *n);
                true
            }
            Some(None) => false,
            None => true,
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn rewrite<T>(
    original: &[u8],
    kind: u8,
    subs: usize,
    common_sub: usize,
    name: &'static str,
    edit: &StreamEdit<T>,
    comps: &CompRemap,
    patch: &dyn Fn(&mut Vec<Vec<u8>>, &T, bool),
) -> Result<Rewritten, WriteError> {
    let recs: Vec<Vec<&[u8]>> = binary_records(original, kind, subs).collect::<Result<_, _>>().map_err(|source| WriteError::Record { stream: name, source })?;
    let by_origin: HashMap<u32, &T> = edit.items.iter().filter_map(|(o, v)| o.map(|o| (o, v))).collect();
    let mut out = Rewritten { data: vec![], count: 0, remap: HashMap::new() };
    for (i, r) in recs.iter().enumerate() {
        let i = i as u32;
        let mut s: Vec<Vec<u8>> = r.iter().map(|x| x.to_vec()).collect();
        if edit.managed.contains(&i) {
            match by_origin.get(&i) {
                Some(v) => patch(&mut s, v, false),
                None => {
                    out.remap.insert(i, None);
                    continue;
                }
            }
        }
        if !comps.apply(&mut s[common_sub]) {
            out.remap.insert(i, None);
            continue;
        }
        out.remap.insert(i, Some(out.count));
        out.data.extend(frame(kind, &s));
        out.count += 1;
    }
    for (idx, (_, v)) in edit.items.iter().enumerate().filter(|(_, (o, _))| o.is_none()) {
        let mut s: Vec<Vec<u8>> = match (edit.templates.get(&idx), recs.first()) {
            (Some(t), _) if t.len() == subs => t.clone(),
            (_, Some(first)) => first.iter().map(|x| x.to_vec()).collect(),
            _ => builtin_template(kind).ok_or(WriteError::NoTemplate(name))?,
        };
        patch(&mut s, v, true);
        if !comps.apply(&mut s[common_sub]) {
            continue;
        }
        out.data.extend(frame(kind, &s));
        out.count += 1;
    }
    Ok(out)
}

pub fn write_patched(original: &Path, out: &Path, edits: &Edits) -> Result<(), WriteError> {
    let mut src = Container::open(original)?;
    let streams = src.streams();
    let mut replaced: HashMap<String, Vec<u8>> = HashMap::new();
    let mut remaps: HashMap<&'static str, HashMap<u32, Option<u32>>> = HashMap::new();
    let mut read = |p: &str| -> Result<Vec<u8>, WriteError> { if streams.iter().any(|s| s.path == p) { Ok(src.read(p)?) } else { Ok(vec![]) } };

    let comps = if edits.components.iter().any(|c| c.deleted) {
        let mut next = 0u16;
        CompRemap(
            edits
                .components
                .iter()
                .map(|c| {
                    (!c.deleted).then(|| {
                        next += 1;
                        next - 1
                    })
                })
                .collect(),
        )
    } else {
        CompRemap(vec![])
    };

    macro_rules! stream {
        ($dir:literal, $obj:literal, $kind:expr, $subs:expr, $common:expr, $edit:expr, $patch:expr) => {{
            let orig = read(concat!("/", $dir, "/Data"))?;
            let rw = rewrite(&orig, $kind, $subs, $common, $dir, $edit, &comps, &$patch)?;
            replaced.insert(concat!("/", $dir, "/Data").into(), rw.data);
            replaced.insert(concat!("/", $dir, "/Header").into(), rw.count.to_le_bytes().to_vec());
            remaps.insert($obj, rw.remap);
        }};
    }

    stream!("Tracks6", "Track", 4, 1, 0, &edits.tracks, |s: &mut Vec<Vec<u8>>, t: &Track, new| {
        let b = &mut s[0];
        let old_layer = b[0];
        put_common(b, &t.common, new);
        put_v7(b, 41, old_layer, t.common.layer);
        put_pt(b, 13, t.start);
        put_pt(b, 21, t.end);
        put_i32(b, 29, t.width);
    });
    stream!("Arcs6", "Arc", 1, 1, 0, &edits.arcs, |s: &mut Vec<Vec<u8>>, a: &Arc, new| {
        let b = &mut s[0];
        let old_layer = b[0];
        put_common(b, &a.common, new);
        put_v7(b, 52, old_layer, a.common.layer);
        put_pt(b, 13, a.center);
        put_i32(b, 21, a.radius);
        put_f64(b, 25, a.start_angle);
        put_f64(b, 33, a.end_angle);
        put_i32(b, 41, a.width);
    });
    stream!("Vias6", "Via", 3, 1, 0, &edits.vias, |s: &mut Vec<Vec<u8>>, v: &Via, new| {
        let b = &mut s[0];
        put_common(b, &v.common, new);
        put_pt(b, 13, v.pos);
        put_i32(b, 21, v.diameter);
        put_i32(b, 25, v.hole);
        put_u8(b, 29, v.start_layer);
        put_u8(b, 30, v.end_layer);
        if b.len() >= 67 {
            match v.mask_expansion {
                Some(e) => {
                    put_i32(b, 54, e);
                    if b.len() >= 246 {
                        put_i32(b, 242, e);
                    }
                    put_u8(b, 66, 2);
                }
                None if b[66] == 2 => put_u8(b, 66, 1),
                None => {}
            }
        }
    });
    stream!("Pads6", "Pad", 2, 6, 4, &edits.pads, |s: &mut Vec<Vec<u8>>, p: &Pad, new| {
        s[0] = string_block(&p.name);
        let b = &mut s[4];
        let old_layer = b[0];
        put_common(b, &p.common, new);
        put_v7(b, 114, old_layer, p.common.layer);
        put_pt(b, 13, p.pos);
        put_pt(b, 21, p.size_top);
        put_pt(b, 29, p.size_mid);
        put_pt(b, 37, p.size_bottom);
        put_i32(b, 45, p.hole);
        for (off, sh) in [(49, p.shape_top), (50, p.shape_mid), (51, p.shape_bottom)] {
            if !matches!(sh, PadShape::RoundRect(_)) {
                put_u8(b, off, pad_shape_byte(sh));
            }
        }
        put_f64(b, 52, p.rotation);
        put_u8(b, 60, p.plated as u8);
        if b.len() >= 103 {
            for (off, mode, v) in [(86, 101, p.paste_expansion), (90, 102, p.mask_expansion)] {
                match v {
                    Some(v) => {
                        put_i32(b, off, v);
                        put_u8(b, mode, 2);
                    }
                    None if b[mode] == 2 => put_u8(b, mode, 1),
                    None => {}
                }
            }
        }
        if new && b.len() >= 142 {
            let mut rng = Mix::seeded();
            let salt = (p.pos.x as u64) << 32 ^ p.pos.y as u32 as u64;
            rng.0 ^= salt;
            b[126..134].copy_from_slice(&rng.next().to_le_bytes());
            b[134..142].copy_from_slice(&rng.next().to_le_bytes());
        }
        if new {
            let t = &mut s[5];
            if t.len() >= 596 {
                put_u8(t, 262, 0);
                let shapes = [p.shape_top, p.shape_mid, p.shape_bottom];
                let alt = shapes.iter().any(|sh| matches!(sh, PadShape::RoundRect(_)));
                put_u8(t, 531, alt as u8);
                for i in 0..32 {
                    let sh = match i {
                        0 => p.shape_top,
                        31 => p.shape_bottom,
                        _ => p.shape_mid,
                    };
                    let (byte, pct) = match sh {
                        PadShape::RoundRect(pct) => (9, pct),
                        o => (pad_shape_byte(o), 0),
                    };
                    put_u8(t, 532 + i, if alt { byte } else { 0 });
                    put_u8(t, 564 + i, pct);
                }
            } else {
                let b = &mut s[4];
                for (off, sh) in [(49, p.shape_top), (50, p.shape_mid), (51, p.shape_bottom)] {
                    if let PadShape::RoundRect(_) = sh {
                        put_u8(b, off, 2);
                    }
                }
            }
        }
    });
    stream!("Fills6", "Fill", 6, 1, 0, &edits.fills, |s: &mut Vec<Vec<u8>>, f: &Fill, new| {
        let b = &mut s[0];
        let old_layer = b[0];
        put_common(b, &f.common, new);
        put_v7(b, 42, old_layer, f.common.layer);
        put_pt(b, 13, f.p1);
        put_pt(b, 21, f.p2);
        put_f64(b, 29, f.rotation);
    });
    let wide_orig = read("/WideStrings6/Data")?;
    let wide_next = std::cell::Cell::new({
        let mut r = crate::records::Reader::new(&wide_orig);
        let mut next = 0u32;
        while r.remaining() >= 8 {
            let (Ok(i), Ok(len)) = (r.u32(), r.u32()) else { break };
            if r.bytes(len as usize).is_err() {
                break;
            }
            next = next.max(i + 1);
        }
        next
    });
    let wide_map: HashMap<u32, String> = {
        let mut m = HashMap::new();
        let mut r = crate::records::Reader::new(&wide_orig);
        while r.remaining() >= 8 {
            let (Ok(i), Ok(len)) = (r.u32(), r.u32()) else { break };
            let Ok(bytes) = r.bytes(len as usize) else { break };
            let units: Vec<u16> = bytes.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).take_while(|&u| u != 0).collect();
            m.insert(i, String::from_utf16_lossy(&units));
        }
        m
    };
    let wide_added = std::cell::RefCell::new(Vec::<u8>::new());
    stream!("Texts6", "Text", 5, 2, 0, &edits.texts, |s: &mut Vec<Vec<u8>>, t: &Text, new| {
        let changed = !new && s.len() > 1 && crate::pcb::text(&[&s[0], &s[1]], &wide_map).text != t.text;
        if new || changed {
            s[1] = string_block(&t.text);
            let b = &mut s[0];
            if b.len() >= 123 {
                put_u8(b, 40, t.is_comment as u8);
                put_u8(b, 41, t.is_designator as u8);
                if new {
                    put_u8(b, 43, t.font_type);
                    if b.len() > 160 {
                        put_u8(b, 160, t.font_type);
                    }
                    b[25..27].copy_from_slice(&t.stroke_font.to_le_bytes());
                    put_u8(b, 44, t.bold as u8);
                    put_u8(b, 45, t.italic as u8);
                    if b.len() > 230 {
                        put_u8(b, 230, t.frame.is_some() as u8);
                        if let Some((w, h, j)) = t.frame {
                            put_i32(b, 124, w);
                            put_i32(b, 128, h);
                            put_u8(b, 132, j);
                        }
                    }
                    let name: Vec<u16> = t.font_name.encode_utf16().take(31).collect();
                    for k in 0..32 {
                        let u = name.get(k).copied().unwrap_or(0);
                        b[46 + 2 * k..48 + 2 * k].copy_from_slice(&u.to_le_bytes());
                    }
                }
                let i = wide_next.get();
                wide_next.set(i + 1);
                put_i32(b, 115, i as i32);
                let mut w = wide_added.borrow_mut();
                let units: Vec<u16> = t.text.encode_utf16().chain(std::iter::once(0)).collect();
                w.extend_from_slice(&i.to_le_bytes());
                w.extend_from_slice(&((units.len() * 2) as u32).to_le_bytes());
                for u in units {
                    w.extend_from_slice(&u.to_le_bytes());
                }
            }
        }
        let b = &mut s[0];
        let old_layer = b[0];
        put_common(b, &t.common, new);
        put_v7(b, 226, old_layer, t.common.layer);
        let at = |b: &[u8], o: usize| i32::from_le_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]]);
        let (ox, oy) = (at(b, 13), at(b, 17));
        put_pt(b, 13, t.pos);
        if b.len() >= 252 {
            let q = if new { t.pos } else { Point { x: at(b, 244) + (t.pos.x - ox), y: at(b, 248) + (t.pos.y - oy) } };
            put_pt(b, 244, q);
        }
        put_i32(b, 21, t.height);
        put_f64(b, 27, t.rotation);
        put_u8(b, 35, t.mirrored as u8);
        put_i32(b, 36, t.stroke_width);
    });
    stream!("Regions6", "Region", 11, 1, 0, &edits.regions, |s: &mut Vec<Vec<u8>>, r: &RegionGeom, new| {
        let b = &s[0];
        let plen = (u32::from_le_bytes([b[18], b[19], b[20], b[21]]) & 0x00FF_FFFF) as usize;
        let mut body = b[..22 + plen].to_vec();
        let old_layer = body[0];
        put_common(&mut body, &r.common, new);
        if old_layer != r.common.layer {
            if let Some(name) = v7_layer_name(r.common.layer) {
                body = set_region_v7(&body, plen, &name);
            }
        }
        put_u16(&mut body, 14, r.holes.len() as u16);
        body.extend_from_slice(&(r.outline.len() as u32).to_le_bytes());
        for &(x, y) in &r.outline {
            body.extend_from_slice(&x.to_le_bytes());
            body.extend_from_slice(&y.to_le_bytes());
        }
        for h in &r.holes {
            body.extend_from_slice(&(h.len() as u32).to_le_bytes());
            for &(x, y) in h {
                body.extend_from_slice(&x.to_le_bytes());
                body.extend_from_slice(&y.to_le_bytes());
            }
        }
        s[0] = body;
    });

    let wide_added = wide_added.into_inner();
    if !wide_added.is_empty() {
        let mut d = wide_orig.clone();
        d.extend(wide_added);
        replaced.insert("/WideStrings6/Data".into(), d);
    }

    if !comps.0.is_empty() {
        let none: StreamEdit<()> = StreamEdit::default();
        stream!("ComponentBodies6", "ComponentBody", 12, 1, 0, &none, |_: &mut Vec<Vec<u8>>, _: &(), _| {});
        stream!("ShapeBasedComponentBodies6", "ShapeBasedComponentBody", 12, 1, 0, &none, |_: &mut Vec<Vec<u8>>, _: &(), _| {});
        stream!("ShapeBasedRegions6", "ShapeBasedRegion", 11, 1, 0, &none, |_: &mut Vec<Vec<u8>>, _: &(), _| {});
    }

    {
        let orig = read("/Components6/Data")?;
        let mut out = vec![];
        let mut r = crate::records::Reader::new(&orig);
        let mut i = 0;
        while !r.is_empty() {
            let len = (r.u32().map_err(|source| WriteError::Record { stream: "Components6", source })? & 0x00FF_FFFF) as usize;
            let raw = r.bytes(len).map_err(|source| WriteError::Record { stream: "Components6", source })?;
            let rec = match edits.components.get(i) {
                Some(c) if c.deleted => {
                    i += 1;
                    continue;
                }
                Some(c) => {
                    let p = Props::parse(raw);
                    let mil = |v: i32| format!("{:.4}mil", v as f64 / 10_000.0);
                    let mut updates: Vec<(&str, String)> = vec![];
                    if p.coord("X") != Some(c.pos.x as i64) {
                        updates.push(("X", mil(c.pos.x)));
                    }
                    if p.coord("Y") != Some(c.pos.y as i64) {
                        updates.push(("Y", mil(c.pos.y)));
                    }
                    let rot = p.get("ROTATION").and_then(|v| v.trim().parse::<f64>().ok()).unwrap_or(0.0);
                    if (rot - c.rotation).abs() > 1e-9 {
                        updates.push(("ROTATION", delphi_float(c.rotation)));
                    }
                    if p.str("LAYER").eq_ignore_ascii_case("BOTTOM") != c.bottom {
                        updates.push(("LAYER", if c.bottom { "BOTTOM".to_string() } else { "TOP".to_string() }));
                    }
                    if let Some(old) = &c.renamed_from {
                        if p.str("SOURCEDESIGNATOR") == old {
                            updates.push(("SOURCEDESIGNATOR", c.designator.clone()));
                        }
                    }
                    if p.bool("LOCKED") != c.locked {
                        updates.push(("LOCKED", if c.locked { "TRUE".to_string() } else { "FALSE".to_string() }));
                    }
                    if updates.is_empty() { raw.to_vec() } else { patch_props(raw, &updates) }
                }
                None => raw.to_vec(),
            };
            out.extend_from_slice(&(rec.len() as u32).to_le_bytes());
            out.extend(rec);
            i += 1;
        }
        let mut kept = i as u32 - edits.components.iter().take(i).filter(|c| c.deleted).count() as u32;
        for c in edits.components.iter().skip(i) {
            if let (Some(n), false) = (&c.new, c.deleted) {
                let rec = component_record(c, n);
                out.extend_from_slice(&(rec.len() as u32).to_le_bytes());
                out.extend(rec);
                kept += 1;
            }
        }
        replaced.insert("/Components6/Data".into(), out);
        replaced.insert("/Components6/Header".into(), kept.to_le_bytes().to_vec());
    }

    if !edits.board_nums.is_empty() || !edits.board_texts.is_empty() || !edits.board_drop.is_empty() || !edits.board_guide_keys.is_empty() {
        let data = read("/Board6/Data")?;
        let data = drop_board_keys(&data, &edits.board_drop).unwrap_or(data);
        let data = insert_guide_keys(&data, &edits.board_guide_keys).unwrap_or(data);
        let changed = !edits.board_drop.is_empty() || !edits.board_guide_keys.is_empty();
        if let Some(d) = patch_board_with(&data, &edits.board_nums, &edits.board_texts).or_else(|| changed.then(|| data.clone())) {
            replaced.insert("/Board6/Data".into(), d);
        }
    }

    if !edits.new_nets.is_empty() || !edits.net_names.is_empty() {
        let orig = read("/Nets6/Data")?;
        let mut out = vec![];
        {
            let mut r = crate::records::Reader::new(&orig);
            let mut i = 0;
            while r.remaining() >= 4 {
                let Ok(head) = r.u32() else { break };
                let Ok(raw) = r.bytes((head & 0x00FF_FFFF) as usize) else { break };
                let p = Props::parse(raw);
                let rec = match edits.net_names.get(i) {
                    Some(n) if p.str("NAME") != n.as_str() => patch_props(raw, &[("NAME", n.clone())]),
                    _ => raw.to_vec(),
                };
                out.extend_from_slice(&((head & 0xFF00_0000) | rec.len() as u32).to_le_bytes());
                out.extend(rec);
                i += 1;
            }
        }
        let mut count = {
            let mut r = crate::records::Reader::new(&out);
            let mut n = 0u32;
            while r.remaining() >= 4 {
                let Ok(len) = r.u32() else { break };
                if r.bytes((len & 0x00FF_FFFF) as usize).is_err() {
                    break;
                }
                n += 1;
            }
            n
        };
        for (name, uid) in &edits.new_nets {
            let rec = net_record(name, uid);
            out.extend_from_slice(&(rec.len() as u32).to_le_bytes());
            out.extend(rec);
            count += 1;
        }
        replaced.insert("/Nets6/Data".into(), out);
        replaced.insert("/Nets6/Header".into(), count.to_le_bytes().to_vec());
    }

    let gone: HashSet<String> = edits.components.iter().filter(|c| c.deleted && !c.designator.is_empty()).map(|c| c.designator.clone()).collect();
    if !gone.is_empty() || !edits.class_members.is_empty() || !edits.class_drops.is_empty() || !edits.net_class_members.is_empty() || !edits.net_class_drops.is_empty() {
        let mut pending: Vec<(i64, &(String, usize, Vec<String>, String))> = edits.class_members.iter().map(|c| (1, c)).chain(edits.net_class_members.iter().map(|c| (0, c))).collect();
        let drops: Vec<(i64, &(String, usize, Vec<String>))> = edits.class_drops.iter().map(|c| (1, c)).chain(edits.net_class_drops.iter().map(|c| (0, c))).collect();
        let mut seen: HashMap<(i64, String), usize> = HashMap::new();
        let orig = read("/Classes6/Data")?;
        let mut out = vec![];
        let mut changed = false;
        let mut r = crate::records::Reader::new(&orig);
        while !r.is_empty() {
            let err = |source| WriteError::Record { stream: "Classes6", source };
            let head = r.u32().map_err(err)?;
            let raw = r.bytes((head & 0x00FF_FFFF) as usize).map_err(err)?;
            let mut rec = match drop_class_members(raw, &gone) {
                Some(rec) => {
                    changed = true;
                    rec
                }
                None => raw.to_vec(),
            };
            let props = crate::records::Props::parse(&rec[..rec.iter().position(|&b| b == 0).unwrap_or(rec.len())]);
            let kind = props.get("KIND").and_then(|k| k.trim().parse::<i64>().ok()).filter(|k| *k == 0 || *k == 1);
            if let (Some(kind), Some(n)) = (kind, props.get("NAME").map(|n| n.to_lowercase())) {
                let k = seen.entry((kind, n)).or_default();
                if let Some(i) = pending.iter().position(|(kd, (name, nth, add, _))| *kd == kind && *nth == *k && add_members(&rec, kind, name, add).is_some()) {
                    let (_, (name, _, add, _)) = pending.remove(i);
                    rec = add_members(&rec, kind, name, add).unwrap();
                    changed = true;
                }
                if let Some((_, (_, _, drop))) = drops.iter().find(|(kd, (name, nth, _))| *kd == kind && *nth == *k && name.eq_ignore_ascii_case(n_ref(&props))) {
                    if let Some(r) = drop_members(&rec, kind, &drop.iter().cloned().collect()) {
                        rec = r;
                        changed = true;
                    }
                }
                *k += 1;
            }
            out.extend_from_slice(&((head & 0xFF00_0000) | rec.len() as u32).to_le_bytes());
            out.extend(rec);
        }
        let added = pending.len() as u32;
        for (kind, (name, _, members, uid)) in pending {
            let rec = class_record(name, kind, members, uid);
            out.extend_from_slice(&(rec.len() as u32).to_le_bytes());
            out.extend(rec);
            changed = true;
        }
        if changed {
            replaced.insert("/Classes6/Data".into(), out);
        }
        if added > 0 {
            let h = read("/Classes6/Header")?;
            let count = h.get(..4).map(|b| u32::from_le_bytes(b.try_into().unwrap())).unwrap_or(0);
            replaced.insert("/Classes6/Header".into(), (count + added).to_le_bytes().to_vec());
        }
    }

    if !edits.new_rules.is_empty() {
        let mut out = read("/Rules6/Data")?;
        for (tag, props) in &edits.new_rules {
            let mut body: Vec<u8> = props.chars().map(|ch| if (ch as u32) < 256 { ch as u8 } else { b'?' }).collect();
            body.push(0);
            out.extend(tag.to_le_bytes());
            out.extend((body.len() as u32).to_le_bytes());
            out.extend(body);
        }
        let h = read("/Rules6/Header")?;
        let count = h.get(..4).map(|b| u32::from_le_bytes(b.try_into().unwrap())).unwrap_or(0);
        replaced.insert("/Rules6/Data".into(), out);
        replaced.insert("/Rules6/Header".into(), (count + edits.new_rules.len() as u32).to_le_bytes().to_vec());
    }

    for name in ["UniqueIDPrimitiveInformation", "ExtendedPrimitiveInformation"] {
        let orig = read(&format!("/{name}/Data"))?;
        let mut out = vec![];
        let mut count = 0u32;
        let mut r = crate::records::Reader::new(&orig);
        while !r.is_empty() {
            let err = |source| WriteError::Record { stream: name, source };
            let len = (r.u32().map_err(err)? & 0x00FF_FFFF) as usize;
            let raw = r.bytes(len).map_err(err)?;
            let p = Props::parse(raw);
            let obj = p.str("PRIMITIVEOBJECTID").to_string();
            let idx = p.int("PRIMITIVEINDEX").unwrap_or(-1);
            let new_idx = match remaps.get(obj.as_str()) {
                Some(m) => match m.get(&(idx as u32)) {
                    Some(Some(n)) => *n as i64,
                    Some(None) => continue,
                    None => idx,
                },
                None => idx,
            };
            let raw = if new_idx == idx { raw.to_vec() } else { patch_props(raw, &[("PRIMITIVEINDEX", new_idx.to_string())]) };
            out.extend_from_slice(&(raw.len() as u32).to_le_bytes());
            out.extend(raw);
            count += 1;
        }
        if !orig.is_empty() {
            replaced.insert(format!("/{name}/Data"), out);
            replaced.insert(format!("/{name}/Header"), count.to_le_bytes().to_vec());
        }
    }

    let tmp = out.with_extension("kelvin-tmp");
    {
        let mut dst = cfb::create(&tmp)?;
        for s in &streams {
            if let Some((dir, _)) = s.path.rsplit_once('/') {
                if !dir.is_empty() {
                    dst.create_storage_all(dir)?;
                }
            }
            let data = match replaced.get(&s.path) {
                Some(d) => d.clone(),
                None => src.read(&s.path)?,
            };
            let mut w = dst.create_stream(&s.path)?;
            w.write_all(&data)?;
        }
        dst.flush()?;
    }
    std::fs::rename(&tmp, out)?;
    let _ = NO_INDEX;
    Ok(())
}

struct Mix(u64);

impl Mix {
    fn seeded() -> Self {
        let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos() as u64).unwrap_or(0);
        Mix(t ^ (std::process::id() as u64).rotate_left(32))
    }
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
    fn unique_id(&mut self) -> String {
        let mut v = self.next();
        (0..8).map(|_| {
            let c = (b'A' + (v % 26) as u8) as char;
            v /= 26;
            c
        }).collect()
    }
}

fn default_rules(rng: &mut Mix) -> Vec<(u16, Vec<u8>)> {
    let rules: [(u16, &str, &str, &str); 19] = [
        (0, "Clearance", "Clearance", "|GAP=10mil|GENERICCLEARANCE=10mil|IGNOREPADTOPADCLEARANCEINFOOTPRINT=FALSE"),
        (15, "ShortCircuit", "ShortCircuit", "|ALLOWED=FALSE"),
        (16, "UnRoutedNet", "UnRoutedNet", ""),
        (2, "Width", "Width", "|MAXLIMIT=10mil|MINLIMIT=10mil|PREFEREDWIDTH=10mil"),
        (7, "RoutingTopology", "RoutingTopology", "|TOPOLOGY=Shortest"),
        (8, "RoutingPriority", "RoutingPriority", "|ROUTINGPRIORITY=0"),
        (9, "RoutingLayers", "RoutingLayers", "|TOP LAYER_V5=TRUE|BOTTOM LAYER_V5=TRUE"),
        (10, "RoutingCorners", "RoutingCorners", "|CORNERSTYLE=45-Degree|MINSETBACK=100mil|MAXSETBACK=100mil"),
        (11, "RoutingVias", "RoutingVias", "|HOLEWIDTH=28mil|WIDTH=50mil|VIASTYLE=Through Hole|MINHOLEWIDTH=28mil|MINWIDTH=50mil|MAXHOLEWIDTH=28mil|MAXWIDTH=50mil"),
        (13, "SolderMaskExpansion", "SolderMaskExpansion", "|EXPANSION=4mil|ISTENTINGTOP=FALSE"),
        (14, "PasteMaskExpansion", "PasteMaskExpansion", "|EXPANSION=0mil"),
        (6, "PlaneConnect", "PlaneConnect", "|PLANECONNECTSTYLE=Relief|RELIEFEXPANSION=20mil|RELIEFENTRIES=4|RELIEFCONDUCTORWIDTH=10mil|RELIEFAIRGAP=10mil"),
        (12, "PlaneClearance", "PlaneClearance", "|CLEARANCE=20mil"),
        (20, "PolygonConnect", "PolygonConnect", "|CONNECTSTYLE=Relief|RELIEFCONDUCTORWIDTH=10mil|RELIEFENTRIES=4|POLYGONRELIEFANGLE=90 Angle|AIRGAPWIDTH=10mil"),
        (24, "ComponentClearance", "ComponentClearance", "|GAP=10mil|COLLISIONCHECKMODE=3|VERTICALGAP=10mil|SHOWDISTANCES=FALSE"),
        (42, "HoleSize", "HoleSize", "|ABSOLUTEVALUES=TRUE|MAXLIMIT=100mil|MINLIMIT=1mil|MAXPERCENT=80.000|MINPERCENT=20.000"),
        (52, "HoleToHoleClearance", "HoleToHoleClearance", "|GAP=10mil|ALLOWSTACKEDMICROVIAS=TRUE"),
        (53, "MinimumSolderMaskSliver", "MinimumSolderMaskSliver", "|MINSOLDERMASKWIDTH=10mil"),
        (54, "SilkToSolderMaskClearance", "SilkToSolderMaskClearance", "|MINSILKSCREENTOMASKGAP=10mil|CLEARANCETOEXPOSEDCOPPER=TRUE"),
    ];
    rules
        .iter()
        .map(|(tag, kind, name, extra)| {
            let text = format!(
                "|SELECTION=FALSE|LAYER=TOP|LOCKED=FALSE|POLYGONOUTLINE=FALSE|USERROUTED=TRUE|KEEPOUT=FALSE|UNIONINDEX=0|RULEKIND={kind}|NETSCOPE=DifferentNets|LAYERKIND=SameLayer|SCOPE1EXPRESSION=All|SCOPE2EXPRESSION=All|NAME={name}|ENABLED=TRUE|PRIORITY=1|COMMENT=|UNIQUEID={}|DEFINEDBYLOGICALDOCUMENT=FALSE{extra}",
                rng.unique_id()
            );
            let mut b = text.into_bytes();
            b.push(0);
            (*tag, b)
        })
        .collect()
}

pub fn blank_pcbdoc(out: &Path, w: i64, h: i64) -> Result<(), WriteError> {
    let mil = |v: i64| format!("{:.4}mil", v as f64 / 10_000.0);
    let mut board: Vec<(String, String)> = vec![];
    let mut put = |k: &str, v: String| board.push((k.to_string(), v));
    for (k, v) in [
        ("SELECTION", "FALSE"),
        ("LAYER", "UNKNOWN"),
        ("LOCKED", "FALSE"),
        ("POLYGONOUTLINE", "FALSE"),
        ("USERROUTED", "TRUE"),
        ("KEEPOUT", "FALSE"),
        ("UNIONINDEX", "0"),
        ("FILENAME", ""),
        ("KIND", "Protel_Advanced_PCB"),
        ("VERSION", "5.01"),
        ("ORIGINX", "0mil"),
        ("ORIGINY", "0mil"),
        ("SNAPGRIDSIZE", "50000.000000"),
        ("SNAPGRIDSIZEX", "50000.000000"),
        ("SNAPGRIDSIZEY", "50000.000000"),
        ("TRACKGRIDSIZE", "200000.000000"),
        ("VIAGRIDSIZE", "200000.000000"),
        ("COMPONENTGRIDSIZE", "50000.000000"),
        ("COMPONENTGRIDSIZEX", "50000.000000"),
        ("COMPONENTGRIDSIZEY", "50000.000000"),
        ("DOTGRID", "TRUE"),
        ("DISPLAYUNIT", "1"),
        ("PRIMITIVELOCK", "TRUE"),
    ] {
        put(k, v.to_string());
    }
    let pts = [(0, 0), (w, 0), (w, h), (0, h), (0, 0)];
    for (i, (x, y)) in pts.iter().enumerate() {
        put(&format!("KIND{i}"), "0".into());
        put(&format!("VX{i}"), mil(*x));
        put(&format!("VY{i}"), mil(*y));
        put(&format!("CX{i}"), "0mil".into());
        put(&format!("CY{i}"), "0mil".into());
        put(&format!("SA{i}"), delphi_float(0.0));
        put(&format!("EA{i}"), delphi_float(0.0));
        put(&format!("R{i}"), "0mil".into());
    }
    put("SHEETX", mil(-10_000_000));
    put("SHEETY", mil(-10_000_000));
    put("SHEETWIDTH", mil(w + 20_000_000));
    put("SHEETHEIGHT", mil(h + 20_000_000));
    put("SHOWSHEET", "FALSE".into());
    put("LOCKSHEET", "TRUE".into());
    for (k, v) in [
        ("TOPTYPE", "3"),
        ("TOPCONST", "3.500"),
        ("TOPHEIGHT", "0.4mil"),
        ("TOPMATERIAL", "Solder Resist"),
        ("BOTTOMTYPE", "3"),
        ("BOTTOMCONST", "3.500"),
        ("BOTTOMHEIGHT", "0.4mil"),
        ("BOTTOMMATERIAL", "Solder Resist"),
        ("LAYERSTACKSTYLE", "0"),
        ("SHOWTOPDIELECTRIC", "FALSE"),
        ("SHOWBOTTOMDIELECTRIC", "FALSE"),
    ] {
        put(k, v.to_string());
    }
    for i in 1..=82u32 {
        let name = match i {
            1 => "Top Layer".to_string(),
            2..=31 => format!("Mid-Layer {}", i - 1),
            32 => "Bottom Layer".to_string(),
            33 => "Top Overlay".to_string(),
            34 => "Bottom Overlay".to_string(),
            35 => "Top Paste".to_string(),
            36 => "Bottom Paste".to_string(),
            37 => "Top Solder".to_string(),
            38 => "Bottom Solder".to_string(),
            39..=54 => format!("Internal Plane {}", i - 38),
            55 => "Drill Guide".to_string(),
            56 => "Keep-Out Layer".to_string(),
            57..=72 => format!("Mechanical {}", i - 56),
            73 => "Drill Drawing".to_string(),
            74 => "Multi-Layer".to_string(),
            75 => "Connections".to_string(),
            76 => "Background".to_string(),
            77 => "DRC Error Markers".to_string(),
            78 => "Selections".to_string(),
            79 => "Visible Grid 1".to_string(),
            80 => "Visible Grid 2".to_string(),
            81 => "Pad Holes".to_string(),
            _ => "Via Holes".to_string(),
        };
        let (prev, next) = match i {
            1 => (0, 32),
            32 => (1, 0),
            33 | 35 | 37 => (0, 1),
            34 | 36 | 38 => (32, 0),
            _ => (0, 0),
        };
        put(&format!("LAYER{i}NAME"), name);
        put(&format!("LAYER{i}PREV"), prev.to_string());
        put(&format!("LAYER{i}NEXT"), next.to_string());
        put(&format!("LAYER{i}MECHENABLED"), if i == 57 { "TRUE" } else { "FALSE" }.to_string());
        put(&format!("LAYER{i}COPTHICK"), "1.4mil".into());
        put(&format!("LAYER{i}DIELTYPE"), "0".into());
        put(&format!("LAYER{i}DIELCONST"), "4.800".into());
        put(&format!("LAYER{i}DIELHEIGHT"), "12.6mil".into());
        put(&format!("LAYER{i}DIELMATERIAL"), "FR-4".into());
    }
    let mut data = vec![];
    for (k, v) in &board {
        data.push(b'|');
        data.extend(format!("{k}={v}").bytes());
    }
    data.push(0);
    let mut rec = (data.len() as u32).to_le_bytes().to_vec();
    rec.extend(data);

    let tmp = out.with_extension("kelvin-tmp");
    let mut rng = Mix::seeded();
    {
        let mut dst = cfb::create(&tmp)?;
        let header: Vec<u8> = {
            let mut h = 19u32.to_le_bytes().to_vec();
            for u in "PCB 5.0 Binary File".encode_utf16().take(10) {
                h.extend(u.to_le_bytes());
            }
            h
        };
        dst.create_stream("/FileHeader")?.write_all(&header)?;
        let six = {
            let t = "PCB 6.0 Binary File";
            let mut h = (t.len() as u32).to_le_bytes().to_vec();
            h.push(t.len() as u8);
            h.extend(t.bytes());
            h.extend(5.01f64.to_le_bytes());
            let n = ((rng.next() as u128) << 64) | rng.next() as u128;
            let g = format!("{{{:08X}-{:04X}-{:04X}-{:04X}-{:012X}}}", (n >> 96) as u32, (n >> 80) as u16, (n >> 64) as u16, (n >> 48) as u16, n as u64 & 0xFFFF_FFFF_FFFF);
            h.extend((g.len() as u32).to_le_bytes());
            h.push(g.len() as u8);
            h.extend(g.bytes());
            h
        };
        dst.create_stream("/FileHeaderSix")?.write_all(&six)?;
        dst.create_storage_all("/Board6")?;
        dst.create_stream("/Board6/Header")?.write_all(&1u32.to_le_bytes())?;
        dst.create_stream("/Board6/Data")?.write_all(&rec)?;
        dst.create_storage_all("/Rules6")?;
        let rules = default_rules(&mut rng);
        dst.create_stream("/Rules6/Header")?.write_all(&(rules.len() as u32).to_le_bytes())?;
        let mut data = vec![];
        for (tag, body) in &rules {
            data.extend(tag.to_le_bytes());
            data.extend((body.len() as u32).to_le_bytes());
            data.extend(body);
        }
        dst.create_stream("/Rules6/Data")?.write_all(&data)?;
        for name in [
            "Arcs6", "Pads6", "Vias6", "Tracks6", "Texts6", "Fills6", "Regions6", "Polygons6", "Components6", "Nets6", "Classes6", "Dimensions6", "ComponentBodies6",
            "ShapeBasedComponentBodies6", "ShapeBasedRegions6", "WideStrings6", "UniqueIDPrimitiveInformation", "DifferentialPairs6", "Connections6", "Coordinates6", "FromTos6",
            "Embeddeds6", "Models", "Textures",
        ] {
            dst.create_storage_all(&format!("/{name}"))?;
            dst.create_stream(&format!("/{name}/Header"))?.write_all(&0u32.to_le_bytes())?;
            dst.create_stream(&format!("/{name}/Data"))?;
        }
        dst.flush()?;
    }
    std::fs::rename(&tmp, out)?;
    Ok(())
}

#[cfg(test)]
mod tests {

    #[test]
    fn room_rule_record() {
        let r = room_rule("Power", "TOP", 3, (100.0, -2.5), (2100.125, 1000.0), "ABCDEFGH");
        assert!(r.starts_with("|SELECTION=FALSE|LAYER=TOP|"));
        assert!(r.contains("|RULEKIND=RoomDefinition|NETSCOPE=AnyNet|LAYERKIND=SameLayer|SCOPE1EXPRESSION=InComponentClass('Power')|SCOPE2EXPRESSION=All|NAME=Power|ENABLED=TRUE|PRIORITY=3|"));
        assert!(r.contains("|VX0=100mil|VY0=-2.5mil|") && r.contains("|VX2=2100.125mil|VY2=1000mil|") && r.contains("|VX4=100mil|VY4=-2.5mil|"));
        assert!(r.ends_with("|CONFINEMENTSTYLE=ConfineIn|FORMATCOPY=FALSE|LOCKCOMPONENTS=FALSE"));
    }

    #[test]
    fn net_class_records() {
        let rec = class_record("JTAG", 0, &["TCK".into()], "QWERTYUI");
        assert_eq!(&rec[..], &b"|NAME=JTAG|KIND=0|SUPERCLASS=FALSE|M0=TCK|SELECTED=FALSE|SCHAUTOGENERATEDCLUSTER=FALSE|UNIQUEID=QWERTYUI\0"[..]);
        let out = add_members(&rec, 0, "jtag", &["TDI".into()]).unwrap();
        assert!(String::from_utf8_lossy(&out).contains("|M0=TCK|M1=TDI|"));
        assert!(add_members(&rec, 1, "JTAG", &["TDI".into()]).is_none());
        let out = drop_members(&out, 0, &["TCK".to_string()].into_iter().collect()).unwrap();
        assert!(String::from_utf8_lossy(&out).contains("|SUPERCLASS=FALSE|M0=TDI|SELECTED"));
    }

    #[test]
    fn component_class_members_added() {
        let raw = b"|SELECTION=FALSE|NAME=Power|KIND=1|SUPERCLASS=FALSE|M0=J1|SELECTED=FALSE|UNIQUEID=ABCDEFGH\0";
        let out = add_class_members(raw, "power", &["C1".into(), "C2".into()]).unwrap();
        assert_eq!(&out[..], &b"|SELECTION=FALSE|NAME=Power|KIND=1|SUPERCLASS=FALSE|M0=J1|M1=C1|M2=C2|SELECTED=FALSE|UNIQUEID=ABCDEFGH\0"[..]);
        assert!(add_class_members(raw, "Other", &["C1".into()]).is_none());
        assert!(add_class_members(b"|NAME=Power|KIND=0|SUPERCLASS=FALSE\0", "Power", &["C1".into()]).is_none());
        let out = add_class_members(b"|NAME=E|KIND=1|SUPERCLASS=FALSE|SELECTED=FALSE\0", "E", &["R1".into()]).unwrap();
        assert_eq!(&out[..], &b"|NAME=E|KIND=1|SUPERCLASS=FALSE|M0=R1|SELECTED=FALSE\0"[..]);
        let rec = component_class_record("Q1", &["C27".into(), "X2".into()], "QWERTYUI");
        assert_eq!(&rec[..], &b"|NAME=Q1|KIND=1|SUPERCLASS=FALSE|M0=C27|M1=X2|SELECTED=FALSE|SCHAUTOGENERATEDCLUSTER=FALSE|UNIQUEID=QWERTYUI\0"[..]);
    }

    #[test]
    fn board_snap_grid_patch() {
        let rec = b"|RECORD=Board|SNAPGRIDSIZE=100000.000000|ORIGINX=0mil|\0";
        let mut data = (rec.len() as u32).to_le_bytes().to_vec();
        data.extend_from_slice(rec);
        assert!(super::patch_board(&data, &[("SNAPGRIDSIZE", 100000.0)]).is_none());
        let out = super::patch_board(&data, &[("SNAPGRIDSIZE", 196850.0), ("SNAPGRIDSIZEX", 196850.0)]).unwrap();
        let len = u32::from_le_bytes(out[..4].try_into().unwrap()) as usize;
        assert_eq!(len, out.len() - 4);
        let text = String::from_utf8_lossy(&out[4..4 + len - 1]).to_string();
        assert_eq!(text, "|RECORD=Board|SNAPGRIDSIZE=196850.000000|ORIGINX=0mil|SNAPGRIDSIZEX=196850.000000|");
    }

    use super::*;

    #[test]
    fn v7_layer_ids_follow_the_legacy_layer() {
        assert_eq!(v7_layer_id(1), Some(0x0100_0001));
        assert_eq!(v7_layer_id(3), Some(0x0100_0003));
        assert_eq!(v7_layer_id(32), Some(0x0100_FFFF));
        assert_eq!(v7_layer_id(33), Some(0x0103_0006));
        assert_eq!(v7_layer_id(36), Some(0x0103_0009));
        assert_eq!(v7_layer_id(56), Some(0x0103_000D));
        assert_eq!(v7_layer_id(57), Some(0x0102_0001));
        assert_eq!(v7_layer_id(71), Some(0x0102_000F));
        assert_eq!(v7_layer_id(74), Some(0x0103_000F));
        assert_eq!(v7_layer_id(72), None);
        let mut b = vec![0u8; 49];
        b[0] = 33;
        b[41..45].copy_from_slice(&0x0103_0006u32.to_le_bytes());
        put_v7(&mut b, 41, 33, 1);
        assert_eq!(u32::from_le_bytes(b[41..45].try_into().unwrap()), 0x0100_0001);
        let props = b"|V7_LAYER=TOPOVERLAY|NAME= \0";
        let mut body = vec![0u8; 18];
        body.extend_from_slice(&(props.len() as u32).to_le_bytes());
        body.extend_from_slice(props);
        let out = set_region_v7(&body, props.len(), "TOP");
        let text = String::from_utf8_lossy(&out[22..]);
        assert!(text.starts_with("|V7_LAYER=TOP|NAME= "), "{text}");
        assert_eq!(u32::from_le_bytes(out[18..22].try_into().unwrap()) as usize, out.len() - 22);
    }

    #[test]
    fn blank_board_reads_back() {
        let dir = std::env::temp_dir().join(format!("kelvin-blank-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("b.PcbDoc");
        blank_pcbdoc(&path, 2_000_000, 1_500_000).unwrap();
        let doc = crate::pcb::PcbDoc::open(&path).unwrap();
        assert_eq!(doc.board_outline.len(), 5);
        let kinds: Vec<&str> = doc.rules.iter().map(|r| r.str("RULEKIND")).collect();
        assert!(kinds.contains(&"RoutingTopology") && kinds.contains(&"Clearance"), "{kinds:?}");
        assert!(doc.pads.is_empty() && doc.nets.is_empty());
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn props_patch_keeps_order() {
        let raw = b"|RECORD=Component|X=100mil|Y=200mil|PATTERN=R0603\0";
        let out = patch_props(raw, &[("Y", "5mil".into()), ("LOCKED", "TRUE".into())]);
        assert_eq!(String::from_utf8_lossy(&out), "|RECORD=Component|X=100mil|Y=5mil|PATTERN=R0603|LOCKED=TRUE\0");
    }

    #[test]
    fn deleted_components_leave_their_classes() {
        let gone: HashSet<String> = ["R2".to_string()].into_iter().collect();
        let raw = b"|NAME=pwr|KIND=1|M0=R1|M1=R2|M2=C1|SELECTED=FALSE\0";
        let out = drop_class_members(raw, &gone).unwrap();
        assert_eq!(String::from_utf8_lossy(&out), "|NAME=pwr|KIND=1|M0=R1|M1=C1|SELECTED=FALSE\0");
        assert!(drop_class_members(b"|NAME=n|KIND=0|M0=R2\0", &gone).is_none());
        assert!(drop_class_members(b"|NAME=c|KIND=1|M0=R1\0", &gone).is_none());
    }

    #[test]
    fn delphi_floats() {
        assert_eq!(delphi_float(90.0), " 9.00000000000000E+0001");
        assert_eq!(delphi_float(0.0), " 0.00000000000000E+0000");
        assert_eq!(delphi_float(-0.5), "-5.00000000000000E-0001");
        assert_eq!(delphi_float(270.0).trim().parse::<f64>().unwrap(), 270.0);
    }
}
