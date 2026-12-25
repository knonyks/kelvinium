use std::collections::BTreeMap;

#[derive(Debug, thiserror::Error)]
pub enum RecordError {
    #[error("unexpected end of data at offset {0}")]
    Eof(usize),
    #[error("unexpected record type {found} at offset {at} (expected {expected})")]
    Type { at: usize, found: u8, expected: u8 },
}

#[derive(Clone)]
pub struct Reader<'a> {
    pub data: &'a [u8],
    pub pos: usize,
}

impl<'a> Reader<'a> {
    pub fn new(data: &'a [u8]) -> Self {
        Self { data, pos: 0 }
    }
    pub fn remaining(&self) -> usize {
        self.data.len() - self.pos
    }
    pub fn is_empty(&self) -> bool {
        self.remaining() == 0
    }
    pub fn bytes(&mut self, n: usize) -> Result<&'a [u8], RecordError> {
        if self.remaining() < n {
            return Err(RecordError::Eof(self.pos));
        }
        let s = &self.data[self.pos..self.pos + n];
        self.pos += n;
        Ok(s)
    }
    pub fn u8(&mut self) -> Result<u8, RecordError> {
        Ok(self.bytes(1)?[0])
    }
    pub fn u16(&mut self) -> Result<u16, RecordError> {
        Ok(u16::from_le_bytes(self.bytes(2)?.try_into().unwrap()))
    }
    pub fn u32(&mut self) -> Result<u32, RecordError> {
        Ok(u32::from_le_bytes(self.bytes(4)?.try_into().unwrap()))
    }
    pub fn i32(&mut self) -> Result<i32, RecordError> {
        Ok(i32::from_le_bytes(self.bytes(4)?.try_into().unwrap()))
    }
    pub fn f64(&mut self) -> Result<f64, RecordError> {
        Ok(f64::from_le_bytes(self.bytes(8)?.try_into().unwrap()))
    }
}

pub trait Body {
    fn u8_at(&self, off: usize) -> u8;
    fn u16_at(&self, off: usize) -> u16;
    fn i32_at(&self, off: usize) -> i32;
    fn u32_at(&self, off: usize) -> u32;
    fn f64_at(&self, off: usize) -> f64;
}

impl Body for [u8] {
    fn u8_at(&self, off: usize) -> u8 {
        self.get(off).copied().unwrap_or(0)
    }
    fn u16_at(&self, off: usize) -> u16 {
        self.get(off..off + 2).map_or(0, |b| u16::from_le_bytes(b.try_into().unwrap()))
    }
    fn i32_at(&self, off: usize) -> i32 {
        self.get(off..off + 4).map_or(0, |b| i32::from_le_bytes(b.try_into().unwrap()))
    }
    fn u32_at(&self, off: usize) -> u32 {
        self.get(off..off + 4).map_or(0, |b| u32::from_le_bytes(b.try_into().unwrap()))
    }
    fn f64_at(&self, off: usize) -> f64 {
        self.get(off..off + 8).map_or(0.0, |b| f64::from_le_bytes(b.try_into().unwrap()))
    }
}

pub fn binary_records(
    data: &[u8],
    expected: u8,
    subrecords: usize,
) -> impl Iterator<Item = Result<Vec<&[u8]>, RecordError>> {
    let mut r = Reader::new(data);
    std::iter::from_fn(move || {
        if r.is_empty() {
            return None;
        }
        let at = r.pos;
        Some((|| {
            let t = r.u8()?;
            if t != expected {
                return Err(RecordError::Type { at, found: t, expected });
            }
            let mut subs = Vec::with_capacity(subrecords);
            for _ in 0..subrecords {
                let len = (r.u32()? & 0x00FF_FFFF) as usize;
                subs.push(r.bytes(len)?);
            }
            Ok(subs)
        })())
    })
}

#[derive(Debug, Clone, Default)]
pub struct Props(pub BTreeMap<String, String>);

impl Props {
    pub fn parse(raw: &[u8]) -> Self {
        let end = raw.iter().position(|&b| b == 0).unwrap_or(raw.len());
        let text: String = raw[..end].iter().map(|&b| cp1252(b)).collect();
        let mut map = BTreeMap::new();
        for part in text.split('|') {
            if let Some((k, v)) = part.split_once('=') {
                map.insert(k.trim().to_ascii_uppercase(), crate::sch_write::utf8_value(k, v));
            }
        }
        Props(map)
    }
    pub fn get(&self, k: &str) -> Option<&str> {
        self.0.get(k).map(String::as_str)
    }
    pub fn str(&self, k: &str) -> &str {
        self.get(k).unwrap_or("")
    }
    pub fn int(&self, k: &str) -> Option<i64> {
        self.get(k)?.trim().parse().ok()
    }
    pub fn bool(&self, k: &str) -> bool {
        self.get(k).is_some_and(|v| v.eq_ignore_ascii_case("TRUE") || v == "T")
    }
    pub fn coord(&self, k: &str) -> Option<i64> {
        parse_coord(self.get(k)?)
    }
}

pub fn parse_coord(v: &str) -> Option<i64> {
    let v = v.trim();
    let (num, scale) = if let Some(n) = v.strip_suffix("mil") {
        (n, 10_000.0)
    } else if let Some(n) = v.strip_suffix("mm") {
        (n, 10_000.0 / 0.0254)
    } else {
        (v, 1.0)
    };
    num.trim().parse::<f64>().ok().map(|x| (x * scale).round() as i64)
}

fn cp1252(b: u8) -> char {
    b as char
}

pub fn prop_records(data: &[u8]) -> impl Iterator<Item = Result<Props, RecordError>> + '_ {
    let mut r = Reader::new(data);
    std::iter::from_fn(move || {
        if r.is_empty() {
            return None;
        }
        Some((|| {
            let len = (r.u32()? & 0x00FF_FFFF) as usize;
            Ok(Props::parse(r.bytes(len)?))
        })())
    })
}
