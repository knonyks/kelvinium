use std::collections::BTreeMap;
use std::path::Path;

use ecad_format::sch_write::{PropList, RawRecord, RawSchDoc};

use super::native_new::SaveNewError;
use crate::geom::V2;
use crate::sch::common::FillType;
use crate::sch::field::FieldId;
use crate::sch::items::LineLayer;
use crate::sch::label::LabelKind;
use crate::sch::lib_symbol::{LibItem, LibSymbol, PinOrientation, PinType, PowerKind};
use crate::sch::plot::transform_coordinate;
use crate::sch::screen::{SchItem, Screen};
use crate::sch::shape::{Shape, ShapeKind};
use crate::sch::symbol::{Symbol, SYM_MIRROR_Y, SYM_ORIENT_0};

struct Sheet {
    offset: V2,
    records: Vec<PropList>,
    lost: BTreeMap<&'static str, usize>,
}

fn record(kind: i64, owner: Option<(usize, i32)>) -> PropList {
    let mut props = PropList(vec![("RECORD".into(), kind.to_string())]);
    match owner {
        Some((index, part)) => {
            props.set("OWNERINDEX", index.to_string());
            props.set("OWNERPARTID", part.to_string());
        }
        None => props.set("OWNERPARTID", "-1"),
    }
    props
}

fn field(symbol: &Symbol, id: FieldId) -> String {
    symbol.fields.iter().find(|f| f.id == id).map(|f| f.text.text.clone()).unwrap_or_default()
}

fn altium_angle(p: (f64, f64), c: (f64, f64)) -> f64 {
    (p.1 - c.1).atan2(p.0 - c.0).to_degrees().rem_euclid(360.0)
}

impl Sheet {
    fn lose(&mut self, what: &'static str) {
        *self.lost.entry(what).or_default() += 1;
    }

    fn coord(&self, p: V2) -> (f64, f64) {
        ((p.x - self.offset.x) as f64 / 2540.0, -(p.y - self.offset.y) as f64 / 2540.0)
    }

    fn point(&self, props: &mut PropList, x: &str, y: &str, p: V2) {
        let (ax, ay) = self.coord(p);
        props.set_coord(x, ax);
        props.set_coord(y, ay);
    }

    fn points(&self, props: &mut PropList, points: &[V2]) {
        props.set("LOCATIONCOUNT", points.len().to_string());
        for (i, &p) in points.iter().enumerate() {
            self.point(props, &format!("X{}", i + 1), &format!("Y{}", i + 1), p);
        }
    }

    fn push(&mut self, props: PropList) -> usize {
        self.records.push(props);
        self.records.len() - 1
    }

    fn located(&mut self, kind: i64, owner: Option<(usize, i32)>, at: V2) -> PropList {
        let mut props = record(kind, owner);
        self.point(&mut props, "LOCATION.X", "LOCATION.Y", at);
        props
    }

    fn shape(&mut self, shape: &Shape, owner: Option<(usize, i32)>, map: &dyn Fn(V2) -> V2) {
        let solid = shape.fill.kind != FillType::None;
        let width = if shape.stroke.width > 254 * 8 { "1" } else { "0" };
        let mut props = match shape.kind {
            ShapeKind::Rectangle => {
                let mut props = self.located(14, owner, map(shape.start));
                self.point(&mut props, "CORNER.X", "CORNER.Y", map(shape.end));
                props
            }
            ShapeKind::Poly => {
                let mut props = record(if solid { 7 } else { 6 }, owner);
                self.points(&mut props, &shape.points.iter().map(|&p| map(p)).collect::<Vec<_>>());
                props
            }
            ShapeKind::Ellipse | ShapeKind::EllipseArc => {
                let is_arc = shape.kind == ShapeKind::EllipseArc;
                let mut points = shape.ellipse.polyline(is_arc, 200);
                points.extend(points.first().copied().filter(|_| !is_arc));
                let mut props = record(if solid { 7 } else { 6 }, owner);
                self.points(&mut props, &points.into_iter().map(map).collect::<Vec<_>>());
                props
            }
            ShapeKind::Circle => {
                let mut props = self.located(8, owner, map(shape.start));
                let radius = (shape.end - shape.start).euclidean_norm() as f64 / 2540.0;
                props.set_coord("RADIUS", radius);
                props.set_coord("SECONDARYRADIUS", radius);
                props
            }
            ShapeKind::Arc => {
                let [s, m, e, c] = [shape.start, shape.arc_mid(), shape.end, shape.arc_center].map(|p| self.coord(map(p)));
                let (a0, am, a1) = (altium_angle(s, c), altium_angle(m, c), altium_angle(e, c));
                let ccw = (am - a0).rem_euclid(360.0) < (a1 - a0).rem_euclid(360.0);
                let (start, end) = if ccw { (a0, a1) } else { (a1, a0) };
                let mut props = self.located(12, owner, map(shape.arc_center));
                props.set_coord("RADIUS", (s.0 - c.0).hypot(s.1 - c.1));
                props.set("STARTANGLE", format!("{start:.3}"));
                props.set("ENDANGLE", format!("{end:.3}"));
                props
            }
            ShapeKind::Bezier => return self.lose("curves"),
        };
        props.set("LINEWIDTH", width);
        props.set("COLOR", "128");
        if solid {
            props.set("ISSOLID", "T");
            props.set("AREACOLOR", "11599871");
        }
        self.push(props);
    }

    fn power(&mut self, symbol: &Symbol) {
        let mut props = self.located(17, None, symbol.position);
        props.set("TEXT", field(symbol, FieldId::Value));
        props.set("SHOWNETNAME", "T");
        props.set("STYLE", "2");
        props.set("COLOR", "128");
        self.push(props);
    }

    fn symbol(&mut self, symbol: &Symbol, lib: &LibSymbol, parts: std::ops::RangeInclusive<i32>) {
        if lib.power != PowerKind::Normal {
            return self.power(symbol);
        }
        let (rotation, mirrored) = orientation(symbol);
        let reference = field(symbol, FieldId::Reference);
        let mut props = self.located(1, None, symbol.position);
        props.set("LIBREFERENCE", lib.lib_id.item_name.clone());
        props.set("DESIGNITEMID", lib.lib_id.item_name.clone());
        props.set("COMPONENTDESCRIPTION", field(symbol, FieldId::Description));
        props.set("PARTCOUNT", (lib.unit_count.max(1) + 1).to_string());
        props.set("DISPLAYMODECOUNT", "1");
        props.set("CURRENTPARTID", symbol.unit.max(1).to_string());
        props.set("ORIENTATION", rotation.to_string());
        if mirrored {
            props.set("ISMIRRORED", "T");
        }
        props.set("UNIQUEID", super::native::unique_id());
        let owner = self.push(props);
        let map = |p: V2| symbol.position + transform_coordinate(&symbol.transform, p);
        for part in parts {
            let mine = |unit: i32, style: i32| (unit == 0 || unit == part) && (style == 0 || style == symbol.body_style);
            for item in &lib.items {
                match item {
                    LibItem::Pin(pin) if mine(pin.unit, pin.body_style) => {
                        let towards_body = match pin.orientation {
                            PinOrientation::Right => V2::new(pin.length, 0),
                            PinOrientation::Left => V2::new(-pin.length, 0),
                            PinOrientation::Up => V2::new(0, -pin.length),
                            PinOrientation::Down => V2::new(0, pin.length),
                        };
                        let (hot, body) = (map(pin.position), map(pin.position + towards_body));
                        let out = hot - body;
                        let direction = match (out.x.signum(), out.y.signum()) {
                            (1, _) => 0,
                            (_, -1) => 1,
                            (-1, _) => 2,
                            _ => 3,
                        };
                        let mut props = self.located(2, Some((owner, part)), body);
                        props.set_coord("PINLENGTH", pin.length as f64 / 2540.0);
                        props.set("PINCONGLOMERATE", (direction | if pin.visible { 0x18 } else { 0x04 }).to_string());
                        props.set("ELECTRICAL", electrical(pin.kind).to_string());
                        props.set("NAME", pin.name.clone());
                        props.set("DESIGNATOR", pin.number.clone());
                        self.push(props);
                    }
                    LibItem::Shape(shape) if mine(shape.unit, shape.body_style) => self.shape(shape, Some((owner, part)), &map),
                    LibItem::Text(_) | LibItem::TextBox(_) if mine(item.unit(), 0) => self.lose("texts inside symbols"),
                    _ => {}
                }
            }
        }
        for field in &symbol.fields {
            let (kind, name) = match field.id {
                FieldId::Reference => (34, "Designator".to_string()),
                FieldId::Value => (41, "Comment".to_string()),
                FieldId::Footprint | FieldId::Description => continue,
                _ => (41, field.name.clone()),
            };
            if field.text.text.is_empty() {
                continue;
            }
            let mut props = self.located(kind, Some((owner, -1)), field.text.pos);
            props.set("NAME", name);
            props.set("TEXT", if field.id == FieldId::Reference { reference.clone() } else { field.text.text.clone() });
            props.set("FONTID", "1");
            props.set("COLOR", "8388608");
            if !field.text.visible {
                props.set("ISHIDDEN", "T");
            }
            self.push(props);
        }
        let footprint = field(symbol, FieldId::Footprint);
        if !footprint.is_empty() {
            let list = self.push(record(44, Some((owner, -1))));
            let mut props = record(45, Some((list, -1)));
            props.set("MODELNAME", footprint.rsplit(':').next().unwrap_or_default().to_string());
            props.set("MODELTYPE", "PCBLIB");
            props.set("ISCURRENT", "T");
            self.push(props);
        }
    }

    fn item(&mut self, screen: &Screen, item: &SchItem) {
        match item {
            SchItem::Line(line) => {
                let kind = match line.layer {
                    LineLayer::Wire => 27,
                    LineLayer::Bus => 26,
                    LineLayer::Notes => 6,
                };
                let mut props = record(kind, None);
                self.points(&mut props, &[line.start, line.end]);
                props.set("LINEWIDTH", if kind == 26 { "2" } else { "1" });
                props.set("COLOR", "8388608");
                self.push(props);
            }
            SchItem::Junction(j) => {
                let mut props = self.located(29, None, j.position);
                props.set("COLOR", "128");
                self.push(props);
            }
            SchItem::NoConnect(n) => {
                let mut props = self.located(22, None, n.position);
                props.set("ISACTIVE", "T");
                props.set("SUPPRESSALL", "T");
                self.push(props);
            }
            SchItem::Label(label) => {
                let kind = match label.kind {
                    LabelKind::Local => 25,
                    LabelKind::Global | LabelKind::Hierarchical => 18,
                    LabelKind::Directive => return self.lose("directive labels"),
                };
                if kind == 18 {
                    let width = 10 * (label.text.text.chars().count() as i32 + 2);
                    let (at, style) = match label.text.angle.rem_euclid(360.0).round() as i32 {
                        90 => (label.text.pos, 4),
                        180 => (label.text.pos - V2::new(width * 2540, 0), 0),
                        270 => (label.text.pos + V2::new(0, width * 2540), 4),
                        _ => (label.text.pos, 0),
                    };
                    let mut props = self.located(18, None, at);
                    props.set("NAME", label.text.text.clone());
                    props.set("WIDTH", width.to_string());
                    props.set("HEIGHT", "10");
                    props.set("STYLE", style.to_string());
                    props.set("FONTID", "1");
                    props.set("COLOR", "128");
                    self.push(props);
                    return;
                }
                let mut props = self.located(kind, None, label.text.pos);
                props.set("TEXT", label.text.text.clone());
                props.set("FONTID", "1");
                props.set("COLOR", "128");
                self.push(props);
            }
            SchItem::Text(text) => {
                let mut props = self.located(4, None, text.text.pos);
                props.set("TEXT", text.text.text.clone());
                props.set("FONTID", "1");
                props.set("COLOR", "8388608");
                self.push(props);
            }
            SchItem::Shape(shape) => self.shape(shape, None, &|p| p),
            SchItem::Symbol(symbol) => match screen.lib_symbols.get(&symbol.sch_symbol_library_name()) {
                Some(lib) => self.symbol(symbol, lib, symbol.unit.max(1)..=symbol.unit.max(1)),
                None => self.lose("symbols without a library symbol"),
            },
            SchItem::Sheet(_) => self.lose("hierarchical sheets"),
            SchItem::Group(_) => {}
            _ => self.lose("other items (bus entries, images, text boxes, tables, rule areas)"),
        }
    }
}

fn orientation(symbol: &Symbol) -> (i32, bool) {
    for mirrored in [false, true] {
        for rotation in 0..4 {
            let mut probe = Symbol::new();
            crate::sch::transform::symbol_set_orientation(&mut probe, SYM_ORIENT_0 + rotation + if mirrored { SYM_MIRROR_Y } else { 0 });
            if probe.transform == symbol.transform {
                return (rotation, mirrored);
            }
        }
    }
    (0, false)
}

fn electrical(kind: PinType) -> i32 {
    match kind {
        PinType::Input => 0,
        PinType::Bidi => 1,
        PinType::Output => 2,
        PinType::OpenCollector => 3,
        PinType::TriState => 5,
        PinType::OpenEmitter => 6,
        PinType::PowerIn | PinType::PowerOut => 7,
        _ => 4,
    }
}

pub fn save_new_sheet(screen: &Screen, out: &Path, accept_losses: bool) -> Result<(), SaveNewError> {
    let (width, height) = ((screen.page.width_mils / 10.0).round() as i32, (screen.page.height_mils / 10.0).round() as i32);
    let mut doc = RawSchDoc::blank();
    let mut header = PropList::parse(&doc.main.records[0].bytes);
    header.set("USECUSTOMSHEET", "T");
    header.set("CUSTOMX", width.to_string());
    header.set("CUSTOMY", height.to_string());
    let mut sheet = Sheet { offset: V2::new(0, height * 2540 / 12700 * 12700), records: vec![header], lost: BTreeMap::new() };
    for item in &screen.items {
        sheet.item(screen, item);
    }
    if !sheet.lost.is_empty() && !accept_losses {
        return Err(SaveNewError::Losses(sheet.lost.iter().map(|(what, count)| format!("{count} {what}")).collect()));
    }
    doc.main.records = sheet.records.iter().map(|props| RawRecord { binary: false, bytes: props.to_bytes() }).collect();
    let tmp = out.with_extension("kelvin-altium");
    let result = doc.create(&tmp).map_err(|e| e.to_string()).and_then(|_| std::fs::read(&tmp).map_err(|e| e.to_string()));
    let _ = std::fs::remove_file(&tmp);
    crate::atomic_file::write(out, &result.map_err(SaveNewError::Failed)?).map_err(|e| SaveNewError::Failed(e.to_string()))
}

fn pascal(out: &mut Vec<u8>, text: &str) {
    let bytes: Vec<u8> = text.chars().map(|c| if (c as u32) < 256 { c as u8 } else { b'?' }).take(255).collect();
    out.push(bytes.len() as u8);
    out.extend(bytes);
}

fn binary_pin(props: &PropList) -> Vec<u8> {
    let int = |key: &str| props.int(key).unwrap_or(0);
    let mut out = 2i32.to_le_bytes().to_vec();
    out.push(0);
    out.extend((int("OWNERPARTID") as i16).to_le_bytes());
    out.extend([0, 0, 0, 0, 0]);
    pascal(&mut out, "");
    out.push(0);
    out.push(int("ELECTRICAL") as u8);
    out.push(int("PINCONGLOMERATE") as u8);
    for key in ["PINLENGTH", "LOCATION.X", "LOCATION.Y"] {
        out.extend((int(key) as i16).to_le_bytes());
    }
    out.extend(0i32.to_le_bytes());
    for key in ["NAME", "DESIGNATOR"] {
        pascal(&mut out, props.get(key).unwrap_or(""));
    }
    pascal(&mut out, "");
    pascal(&mut out, "|&|");
    out
}

fn stream(records: &[PropList], binary_pins: bool) -> Vec<u8> {
    let mut out = Vec::new();
    for props in records {
        let (flag, bytes) = match binary_pins && props.int("RECORD") == Some(2) {
            true => (0x0100_0000u32, binary_pin(props)),
            false => (0, props.to_bytes()),
        };
        out.extend((bytes.len() as u32 | flag).to_le_bytes());
        out.extend(bytes);
    }
    out
}

pub fn save_schlib(symbols: &[&LibSymbol], out: &Path, accept_losses: bool) -> Result<(), SaveNewError> {
    let failed = |e: &dyn std::fmt::Display| SaveNewError::Failed(e.to_string());
    let mut header = PropList(vec![("HEADER".into(), "Protel for Windows - Schematic Library Editor Binary File Version 5.0".into()), ("WEIGHT".into(), "0".into())]);
    header.set("FONTIDCOUNT", "1");
    header.set("SIZE1", "10");
    header.set("FONTNAME1", "Times New Roman");
    header.set("USEMBCS", "T");
    header.set("ISBOC", "T");
    header.set("COMPCOUNT", symbols.len().to_string());
    let mut lost = BTreeMap::new();
    let mut storages: Vec<(String, Vec<u8>)> = Vec::new();
    for (i, lib) in symbols.iter().enumerate() {
        let mut symbol = Symbol::new();
        symbol.fields = lib.fields.clone();
        let mut sheet = Sheet { offset: V2::default(), records: Vec::new(), lost: std::mem::take(&mut lost) };
        sheet.symbol(&symbol, lib, 1..=lib.unit_count.max(1));
        lost = sheet.lost;
        for props in &mut sheet.records[1..] {
            if props.int("OWNERINDEX") == Some(0) {
                props.remove("OWNERINDEX");
            }
        }
        let name = &lib.lib_id.item_name;
        header.set(&format!("LIBREF{i}"), name.clone());
        header.set(&format!("COMPDESCR{i}"), field(&symbol, FieldId::Description));
        header.set(&format!("PARTCOUNT{i}"), (lib.unit_count.max(1) + 1).to_string());
        let storage: String = name.chars().map(|c| if c == '/' { '_' } else { c }).take(31).collect();
        let storage = if storages.iter().any(|(s, _)| *s == storage) { format!("{}{i}", &storage[..storage.len().min(26)]) } else { storage };
        storages.push((storage, stream(&sheet.records, true)));
    }
    if !lost.is_empty() && !accept_losses {
        return Err(SaveNewError::Losses(lost.iter().map(|(what, count)| format!("{count} {what}")).collect()));
    }
    let tmp = out.with_extension("kelvin-schlib");
    let result = (|| -> std::io::Result<()> {
        use std::io::Write;
        let mut file = cfb::create(&tmp)?;
        file.create_stream("/FileHeader")?.write_all(&stream(&[header], false))?;
        for (storage, data) in &storages {
            file.create_storage(format!("/{storage}"))?;
            file.create_stream(format!("/{storage}/Data"))?.write_all(data)?;
        }
        file.flush()
    })();
    let bytes = result.and_then(|_| std::fs::read(&tmp)).map_err(|e| failed(&e));
    let _ = std::fs::remove_file(&tmp);
    crate::atomic_file::write(out, &bytes?).map_err(|e| failed(&e))
}
