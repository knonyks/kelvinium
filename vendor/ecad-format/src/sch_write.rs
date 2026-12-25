use crate::container::{Container, Error as CfbError};
use crate::records::{Reader, RecordError};
use std::collections::HashMap;
use std::io::Write;
use std::path::Path;

#[derive(Debug, thiserror::Error)]
pub enum SchWriteError {
    #[error(transparent)]
    Container(#[from] CfbError),
    #[error(transparent)]
    Io(#[from] std::io::Error),
    #[error("record: {0}")]
    Record(#[from] RecordError),
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct PropList(pub Vec<(String, String)>);

pub(crate) fn is_utf8_key(k: &str) -> bool {
    k.trim().len() > 6 && k.trim()[..6].eq_ignore_ascii_case("%UTF8%")
}

pub(crate) fn utf8_value(k: &str, v: &str) -> String {
    if is_utf8_key(k) && v.chars().all(|c| (c as u32) < 256) {
        let bytes: Vec<u8> = v.chars().map(|c| c as u8).collect();
        if let Ok(s) = String::from_utf8(bytes) {
            return s;
        }
    }
    v.to_string()
}

impl PropList {
    pub fn parse(raw: &[u8]) -> Self {
        let end = raw.iter().position(|&b| b == 0).unwrap_or(raw.len());
        let text: String = raw[..end].iter().map(|&b| b as char).collect();
        PropList(text.split('|').filter_map(|part| part.split_once('=').map(|(k, v)| (k.to_string(), utf8_value(k, v)))).collect())
    }

    pub fn to_bytes(&self) -> Vec<u8> {
        let mut out = vec![];
        for (k, v) in &self.0 {
            out.push(b'|');
            out.extend(k.chars().chain(std::iter::once('=')).map(|c| if (c as u32) < 256 { c as u8 } else { b'?' }));
            if is_utf8_key(k) {
                out.extend(v.bytes());
            } else {
                out.extend(v.chars().map(|c| if (c as u32) < 256 { c as u8 } else { b'?' }));
            }
        }
        out.push(0);
        out
    }

    fn pos(&self, key: &str) -> Option<usize> {
        self.0.iter().position(|(k, _)| k.trim().eq_ignore_ascii_case(key))
    }

    pub fn get(&self, key: &str) -> Option<&str> {
        self.pos(key).map(|i| self.0[i].1.as_str())
    }

    pub fn int(&self, key: &str) -> Option<i64> {
        self.get(key).and_then(|v| v.trim().parse().ok())
    }

    pub fn set(&mut self, key: &str, value: impl Into<String>) {
        let value = value.into();
        match self.pos(key) {
            Some(i) => self.0[i].1 = value,
            None => self.0.push((key.to_string(), value)),
        }
    }

    pub fn remove(&mut self, key: &str) {
        if let Some(i) = self.pos(key) {
            self.0.remove(i);
        }
    }

    pub fn coord(&self, key: &str) -> Option<f64> {
        let (w, f) = (self.int(key), self.int(&format!("{key}_FRAC")));
        (w.is_some() || f.is_some()).then(|| w.unwrap_or(0) as f64 + f.unwrap_or(0) as f64 / 100_000.0)
    }

    pub fn set_coord(&mut self, key: &str, v: f64) {
        let total = (v * 100_000.0).round() as i64;
        let (w, f) = (total / 100_000, total % 100_000);
        let fk = format!("{key}_FRAC");
        if w != 0 || self.pos(key).is_some() {
            self.set(key, w.to_string());
        }
        if f != 0 {
            self.set(&fk, f.to_string());
        } else {
            self.remove(&fk);
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct RawRecord {
    pub binary: bool,
    pub bytes: Vec<u8>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct RawStream {
    pub header: Vec<u8>,
    pub records: Vec<RawRecord>,
}

impl RawStream {
    pub fn parse(data: &[u8]) -> Result<Self, RecordError> {
        let mut r = Reader::new(data);
        let mut s = RawStream::default();
        let mut first = true;
        while r.remaining() >= 4 {
            let head = r.u32()?;
            let bytes = r.bytes((head & 0x00FF_FFFF) as usize)?.to_vec();
            let binary = head >> 24 != 0;
            if first && !binary && PropList::parse(&bytes).get("HEADER").is_some() {
                s.header = bytes;
            } else {
                s.records.push(RawRecord { binary, bytes });
            }
            first = false;
        }
        Ok(s)
    }

    pub fn to_bytes(&self) -> Vec<u8> {
        let mut out = vec![];
        let mut put = |binary: bool, b: &[u8]| {
            out.extend_from_slice(&((b.len() as u32) | if binary { 0x0100_0000 } else { 0 }).to_le_bytes());
            out.extend_from_slice(b);
        };
        if !self.header.is_empty() {
            let mut h = PropList::parse(&self.header);
            let n = self.records.len().to_string();
            if h.get("WEIGHT").is_some_and(|w| w.trim() != n) {
                h.set("WEIGHT", n);
                put(false, &h.to_bytes());
            } else {
                put(false, &self.header);
            }
        }
        for r in &self.records {
            put(r.binary, &r.bytes);
        }
        out
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct RawSchDoc {
    pub main: RawStream,
    pub additional: Option<RawStream>,
}

impl RawSchDoc {
    pub fn open(path: impl AsRef<Path>) -> Result<Self, SchWriteError> {
        let mut c = Container::open(path)?;
        let main = RawStream::parse(&c.read("/FileHeader")?)?;
        let additional = match c.read("/Additional") {
            Ok(d) => Some(RawStream::parse(&d)?),
            Err(_) => None,
        };
        Ok(RawSchDoc { main, additional })
    }

    pub fn write(&self, original: &Path, out: &Path) -> Result<(), SchWriteError> {
        let mut replaced = HashMap::new();
        replaced.insert("/FileHeader".to_string(), self.main.to_bytes());
        if let Some(a) = &self.additional {
            replaced.insert("/Additional".to_string(), a.to_bytes());
        }
        copy_container(original, out, &replaced)
    }
}

impl RawSchDoc {
    pub fn blank() -> RawSchDoc {
        let mut sheet = PropList(vec![("RECORD".into(), "31".into())]);
        for (k, v) in [
            ("FONTIDCOUNT", "1"),
            ("SIZE1", "10"),
            ("FONTNAME1", "Times New Roman"),
            ("USEMBCS", "T"),
            ("ISBOC", "T"),
            ("HOTSPOTGRIDON", "T"),
            ("HOTSPOTGRIDSIZE", "4"),
            ("SHEETSTYLE", "0"),
            ("SYSTEMFONT", "1"),
            ("BORDERON", "T"),
            ("SHEETNUMBERSPACESIZE", "4"),
            ("AREACOLOR", "16317695"),
            ("SNAPGRIDON", "T"),
            ("SNAPGRIDSIZE", "10"),
            ("VISIBLEGRIDON", "T"),
            ("VISIBLEGRIDSIZE", "10"),
            ("CUSTOMX", "1500"),
            ("CUSTOMY", "950"),
            ("TITLEBLOCKON", "T"),
            ("DISPLAY_UNIT", "4"),
        ] {
            sheet.set(k, v);
        }
        RawSchDoc {
            main: RawStream {
                header: PropList(vec![("HEADER".into(), "Protel for Windows - Schematic Capture Binary File Version 5.0".into()), ("WEIGHT".into(), "1".into())]).to_bytes(),
                records: vec![RawRecord { binary: false, bytes: sheet.to_bytes() }],
            },
            additional: None,
        }
    }

    pub fn create(&self, out: &Path) -> Result<(), SchWriteError> {
        let tmp = out.with_extension("kelvin-tmp");
        {
            let mut dst = cfb::create(&tmp)?;
            dst.create_stream("/FileHeader")?.write_all(&self.main.to_bytes())?;
            let storage = RawStream { header: PropList(vec![("HEADER".into(), "Icon storage".into()), ("WEIGHT".into(), "0".into())]).to_bytes(), records: vec![] };
            dst.create_stream("/Storage")?.write_all(&storage.to_bytes())?;
            if let Some(a) = &self.additional {
                dst.create_stream("/Additional")?.write_all(&a.to_bytes())?;
            }
            dst.flush()?;
        }
        std::fs::rename(&tmp, out)?;
        Ok(())
    }
}

pub fn copy_container(original: &Path, out: &Path, replaced: &HashMap<String, Vec<u8>>) -> Result<(), SchWriteError> {
    let mut src = Container::open(original)?;
    let tmp = out.with_extension("kelvin-tmp");
    {
        let mut dst = cfb::create(&tmp)?;
        for s in src.streams() {
            if let Some((dir, _)) = s.path.rsplit_once('/') {
                if !dir.is_empty() {
                    dst.create_storage_all(dir)?;
                }
            }
            let data = match replaced.get(&s.path) {
                Some(d) => d.clone(),
                None => src.read(&s.path)?,
            };
            dst.create_stream(&s.path)?.write_all(&data)?;
        }
        dst.flush()?;
    }
    drop(src);
    std::fs::rename(&tmp, out)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn props_round_trip_and_coords() {
        let raw = b"|RECORD=27|OwnerPartId=-1|Location.X=120|LOCATION.X_FRAC=50000|Text=\xe9\0";
        let mut p = PropList::parse(raw);
        assert_eq!(p.to_bytes(), raw.to_vec());
        assert_eq!(p.coord("LOCATION.X"), Some(120.5));
        p.set_coord("LOCATION.X", 130.0);
        p.set_coord("LOCATION.Y", 0.0);
        p.set_coord("CORNER.Y", -7.25);
        assert_eq!(String::from_utf8_lossy(&p.to_bytes()), "|RECORD=27|OwnerPartId=-1|Location.X=130|Text=\u{fffd}|CORNER.Y=-7|CORNER.Y_FRAC=-25000\0");
        assert_eq!(p.coord("CORNER.Y"), Some(-7.25));
    }

    #[test]
    fn stream_round_trip_and_weight() {
        let mut data = vec![];
        for (bin, body) in [(false, &b"|HEADER=x|Weight=2\0"[..]), (false, b"|RECORD=31\0"), (true, b"\x01\x02"), (false, b"|RECORD=27\0")] {
            data.extend_from_slice(&((body.len() as u32) | if bin { 0x0100_0000 } else { 0 }).to_le_bytes());
            data.extend_from_slice(body);
        }
        let mut s = RawStream::parse(&data).unwrap();
        assert_eq!(s.records.len(), 3);
        let out = s.to_bytes();
        assert_eq!(RawStream::parse(&out).unwrap().records, s.records);
        assert_eq!(PropList::parse(&RawStream::parse(&out).unwrap().header).get("Weight"), Some("3"));
        s.records.pop();
        let again = RawStream::parse(&s.to_bytes()).unwrap();
        assert_eq!(again.header, b"|HEADER=x|Weight=2\0".to_vec());
    }
}
