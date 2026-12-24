use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::Path;
use std::sync::Arc;

use altium_format::sch_write::{PropList, RawRecord, RawSchDoc};

use crate::geom::V2;
use crate::kiid::Kiid;
use crate::sch::items::LineLayer;
use crate::sch::screen::{SchItem, Screen};

#[derive(Debug, Clone, PartialEq)]
pub struct Origin {
    pub path: std::path::PathBuf,
    pub bytes: Arc<Vec<u8>>,
    pub records: HashMap<Kiid, i32>,
    pub base: HashMap<Kiid, SchItem>,
    pub order: HashMap<Kiid, usize>,
    pub offset: V2,
}

impl Origin {
    pub fn new(path: std::path::PathBuf, bytes: Vec<u8>, screen: &Screen, records: HashMap<Kiid, i32>, offset: V2) -> Origin {
        let base = screen.items.iter().map(|item| (item.uuid(), item.clone())).collect();
        let order = screen.items.iter().enumerate().map(|(at, item)| (item.uuid(), at)).collect();
        Origin { path, bytes: Arc::new(bytes), records, base, order, offset }
    }

    pub fn unchanged(&self, screen: &Screen) -> bool {
        screen.items.len() == self.base.len() && screen.items.iter().all(|item| self.base.get(&item.uuid()) == Some(item))
    }
}

struct Writer<'a> {
    origin: &'a Origin,
    props: BTreeMap<usize, PropList>,
    gone: BTreeSet<usize>,
    added: Vec<PropList>,
    errors: Vec<String>,
    records: &'a [RawRecord],
}

impl Writer<'_> {
    fn coord(&self, p: V2) -> (f64, f64) {
        ((p.x - self.origin.offset.x) as f64 / 2540.0, -(p.y - self.origin.offset.y) as f64 / 2540.0)
    }

    fn props(&mut self, index: usize) -> &mut PropList {
        let records = self.records;
        match index.checked_sub(records.len()) {
            Some(i) => &mut self.added[i],
            None => self.props.entry(index).or_insert_with(|| PropList::parse(&records[index].bytes)),
        }
    }

    fn set_point(&mut self, index: usize, x: &str, y: &str, p: V2) {
        let (ax, ay) = self.coord(p);
        let props = self.props(index);
        props.set_coord(x, ax);
        props.set_coord(y, ay);
    }

    fn set_points(&mut self, index: usize, points: &[V2]) {
        let coords: Vec<(f64, f64)> = points.iter().map(|&p| self.coord(p)).collect();
        let props = self.props(index);
        let old = props.int("LOCATIONCOUNT").unwrap_or(0);
        for n in 1..=old.max(coords.len() as i64) {
            props.remove(&format!("X{n}"));
            props.remove(&format!("X{n}_FRAC"));
            props.remove(&format!("Y{n}"));
            props.remove(&format!("Y{n}_FRAC"));
        }
        props.set("LOCATIONCOUNT", coords.len().to_string());
        for (n, (x, y)) in coords.iter().enumerate() {
            props.set(&format!("X{}", n + 1), "0");
            props.set(&format!("Y{}", n + 1), "0");
            props.set_coord(&format!("X{}", n + 1), *x);
            props.set_coord(&format!("Y{}", n + 1), *y);
        }
    }

    fn owned(&self, owner: usize) -> Vec<usize> {
        let mut out = Vec::new();
        let mut stack = vec![owner];
        while let Some(at) = stack.pop() {
            for (i, r) in self.records.iter().enumerate() {
                if !r.binary && PropList::parse(&r.bytes).int("OWNERINDEX") == Some(at as i64) && !out.contains(&i) {
                    out.push(i);
                    stack.push(i);
                }
            }
        }
        out
    }

    fn shift(&mut self, index: usize, delta: V2) {
        let (dx, dy) = (delta.x as f64 / 2540.0, -(delta.y as f64) / 2540.0);
        let props = self.props(index);
        let count = props.int("LOCATIONCOUNT").unwrap_or(0);
        let mut keys: Vec<(String, f64)> = Vec::new();
        for (x, y) in [("LOCATION.X", "LOCATION.Y"), ("CORNER.X", "CORNER.Y")] {
            if props.get(x).is_some() || props.get(y).is_some() {
                keys.push((x.to_string(), dx));
                keys.push((y.to_string(), dy));
            }
        }
        for n in 1..=count {
            keys.push((format!("X{n}"), dx));
            keys.push((format!("Y{n}"), dy));
        }
        for (key, d) in keys {
            let v = props.coord(&key).unwrap_or(0.0);
            if props.get(&key).is_none() {
                props.set(&key, "0");
            }
            props.set_coord(&key, v + d);
        }
    }

    fn template(&self, record: i64) -> Option<PropList> {
        self.records.iter().map(|r| PropList::parse(&r.bytes)).find(|p| p.int("RECORD") == Some(record) && p.int("OWNERINDEX").is_none_or(|o| o < 0))
    }

    fn add(&mut self, item: &SchItem) {
        let (record, what) = match item {
            SchItem::Line(line) if line.layer == LineLayer::Wire => (27, "wire"),
            SchItem::Junction(_) => (29, "junction"),
            SchItem::Label(_) => (25, "net label"),
            _ => {
                self.errors.push("this new item cannot be written to Altium yet".to_string());
                return;
            }
        };
        let Some(mut props) = self.template(record) else {
            self.errors.push(format!("the document has no {what} to copy for a new one"));
            return;
        };
        props.remove("UNIQUEID");
        let index = self.records.len() + self.added.len();
        self.added.push(props);
        match item {
            SchItem::Line(line) => self.set_points(index, &[line.start, line.end]),
            SchItem::Junction(j) => self.set_point(index, "LOCATION.X", "LOCATION.Y", j.position),
            SchItem::Label(label) => {
                self.set_point(index, "LOCATION.X", "LOCATION.Y", label.text.pos);
                self.props(index).set("TEXT", label.text.text.clone());
            }
            _ => {}
        }
    }
}

fn moved(item: &SchItem, delta: V2) -> SchItem {
    let mut copy = item.clone();
    crate::core::sch_item::move_item(&mut copy, delta);
    copy
}

pub fn edits(screen: &Screen, origin: &Origin, doc: &mut RawSchDoc) -> Result<(), String> {
    let records = doc.main.records.clone();
    let mut w = Writer { origin, props: BTreeMap::new(), gone: BTreeSet::new(), added: Vec::new(), errors: Vec::new(), records: &records };
    let now: HashMap<Kiid, &SchItem> = screen.items.iter().map(|item| (item.uuid(), item)).collect();
    let mut wires: BTreeMap<i32, Vec<Kiid>> = BTreeMap::new();
    for (id, &index) in &origin.records {
        if matches!(origin.base.get(id), Some(SchItem::Line(_))) {
            wires.entry(index).or_default().push(*id);
        }
    }
    for segments in wires.values_mut() {
        segments.sort_by_key(|id| origin.order[id]);
    }
    for (id, base) in &origin.base {
        let current = now.get(id).copied();
        if current == Some(base) {
            continue;
        }
        let Some(&index) = origin.records.get(id) else {
            w.errors.push(format!("item {id} has no Altium record, so its change cannot be written"));
            continue;
        };
        let index = index as usize;
        match (base, current) {
            (SchItem::Line(_), _) => {}
            (_, None) => {
                w.gone.insert(index);
                for child in w.owned(index) {
                    w.gone.insert(child);
                }
            }
            (SchItem::Junction(_), Some(SchItem::Junction(j))) => w.set_point(index, "LOCATION.X", "LOCATION.Y", j.position),
            (SchItem::NoConnect(_), Some(SchItem::NoConnect(n))) => w.set_point(index, "LOCATION.X", "LOCATION.Y", n.position),
            (SchItem::Label(b), Some(item @ SchItem::Label(l))) => {
                let mut same = b.clone();
                same.text.pos = l.text.pos;
                same.text.text = l.text.text.clone();
                if SchItem::Label(same) != *item {
                    w.errors.push(format!("label {}: only its position and text are written to Altium", l.text.text));
                    continue;
                }
                w.set_point(index, "LOCATION.X", "LOCATION.Y", l.text.pos);
                w.props(index).set("TEXT", l.text.text.clone());
            }
            (SchItem::Symbol(b), Some(item @ SchItem::Symbol(s))) => {
                let delta = s.position - b.position;
                if moved(base, delta) != *item {
                    w.errors.push(format!("symbol {}: only moving it is written to Altium", s.lib_name));
                    continue;
                }
                w.shift(index, delta);
                for child in w.owned(index) {
                    w.shift(child, delta);
                }
            }
            _ => w.errors.push(format!("item {id}: this change cannot be written to Altium yet")),
        }
    }
    for (index, segments) in &wires {
        let lines: Vec<Option<(V2, V2)>> = segments.iter().map(|id| match now.get(id) {
            Some(SchItem::Line(l)) => Some((l.start, l.end)),
            _ => None,
        }).collect();
        let base: Vec<(V2, V2)> = segments.iter().filter_map(|id| match origin.base.get(id) {
            Some(SchItem::Line(l)) => Some((l.start, l.end)),
            _ => None,
        }).collect();
        if lines.iter().zip(&base).all(|(a, b)| a.as_ref() == Some(b)) {
            continue;
        }
        let kept: Vec<(V2, V2)> = lines.into_iter().flatten().collect();
        if kept.is_empty() {
            w.gone.insert(*index as usize);
            continue;
        }
        let mut chain = vec![kept[0].0, kept[0].1];
        let ordered = kept.windows(2).all(|p| p[0].1 == p[1].0);
        if !ordered {
            w.errors.push(format!("wire record {index}: its edited segments no longer form one line"));
            continue;
        }
        chain.extend(kept.iter().skip(1).map(|s| s.1));
        w.set_points(*index as usize, &chain);
    }
    let added: Vec<&SchItem> = screen.items.iter().filter(|item| !origin.base.contains_key(&item.uuid())).collect();
    for item in added {
        w.add(item);
    }
    if !w.errors.is_empty() {
        return Err(w.errors.join("\n"));
    }
    let total = records.len();
    let renumber = |props: &mut PropList| {
        let owner = props.int("OWNERINDEX").filter(|&o| o >= 0)?;
        let shifted = owner - w.gone.range(..owner as usize).count() as i64;
        (shifted != owner).then(|| props.set("OWNERINDEX", shifted.to_string()))
    };
    let mut out: Vec<RawRecord> = Vec::new();
    for i in (0..total + w.added.len()).filter(|i| !w.gone.contains(i)) {
        let mut props = match (i.checked_sub(total), w.props.get(&i)) {
            (Some(new), _) => w.added[new].clone(),
            (None, Some(edited)) => edited.clone(),
            (None, None) if records[i].binary => {
                out.push(records[i].clone());
                continue;
            }
            (None, None) => {
                let mut props = PropList::parse(&records[i].bytes);
                match renumber(&mut props) {
                    Some(()) => out.push(RawRecord { binary: false, bytes: props.to_bytes() }),
                    None => out.push(records[i].clone()),
                }
                continue;
            }
        };
        renumber(&mut props);
        out.push(RawRecord { binary: false, bytes: props.to_bytes() });
    }
    doc.main.records = out;
    Ok(())
}

pub fn save(screen: &Screen, origin: &Origin, out: &Path) -> Result<(), String> {
    if origin.unchanged(screen) {
        return crate::atomic_file::write(out, &origin.bytes).map_err(|e| e.to_string());
    }
    let src = out.with_extension("kelvin-altium-source");
    let tmp = out.with_extension("kelvin-altium");
    let result = std::fs::write(&src, &*origin.bytes)
        .map_err(|e| e.to_string())
        .and_then(|_| RawSchDoc::open(&src).map_err(|e| e.to_string()))
        .and_then(|mut doc| edits(screen, origin, &mut doc).map(|_| doc))
        .and_then(|doc| doc.write(&src, &tmp).map_err(|e| e.to_string()))
        .and_then(|_| std::fs::read(&tmp).map_err(|e| e.to_string()));
    let _ = std::fs::remove_file(&src);
    let _ = std::fs::remove_file(&tmp);
    crate::atomic_file::write(out, &result?).map_err(|e| e.to_string())
}
