use crate::container::{Container, Error as CfbError};
use crate::pcb::{self, Arc, Fill, Pad, PcbDoc, Region, Text, Track, Via};
use crate::records::{prop_records, Props, Reader, RecordError};
use std::collections::HashMap;
use std::path::Path;

#[derive(Debug, thiserror::Error)]
pub enum PcbLibError {
    #[error(transparent)]
    Container(#[from] CfbError),
    #[error("{footprint}: {source}")]
    Record { footprint: String, source: RecordError },
    #[error("{footprint}: unknown primitive type {kind} at offset {at}")]
    UnknownPrimitive { footprint: String, kind: u8, at: usize },
}

#[derive(Debug, Clone, Default)]
pub struct Footprint {
    pub name: String,
    pub params: Props,
    pub tracks: Vec<Track>,
    pub arcs: Vec<Arc>,
    pub vias: Vec<Via>,
    pub pads: Vec<Pad>,
    pub fills: Vec<Fill>,
    pub regions: Vec<Region>,
    pub texts: Vec<Text>,
    pub bodies: usize,
    pub raw: pcb::RawPrims,
}

impl Footprint {
    pub fn description(&self) -> &str {
        self.params.str("DESCRIPTION")
    }
    pub fn height(&self) -> &str {
        self.params.str("HEIGHT")
    }
    pub fn primitive_count(&self) -> usize {
        self.tracks.len() + self.arcs.len() + self.vias.len() + self.pads.len() + self.fills.len() + self.regions.len() + self.texts.len()
    }

    pub fn to_pcbdoc(&self) -> PcbDoc {
        PcbDoc {
            tracks: self.tracks.clone(),
            arcs: self.arcs.clone(),
            vias: self.vias.clone(),
            pads: self.pads.clone(),
            fills: self.fills.clone(),
            regions: self.regions.clone(),
            texts: self.texts.clone(),
            raw: self.raw.clone(),
            ..Default::default()
        }
    }
}

#[derive(Debug, Default)]
pub struct PcbLib {
    pub header: Props,
    pub footprints: Vec<Footprint>,
}

fn wide_strings(data: &[u8]) -> HashMap<u32, String> {
    let mut out = HashMap::new();
    for p in prop_records(data).map_while(Result::ok) {
        for (k, v) in &p.0 {
            if let Some(i) = k.strip_prefix("ENCODEDTEXT").and_then(|i| i.parse().ok()) {
                let units: Vec<u16> = v.split(',').filter_map(|c| c.trim().parse().ok()).collect();
                out.insert(i, String::from_utf16_lossy(&units));
            }
        }
    }
    out
}

fn string_block(b: &[u8]) -> String {
    match b.split_first() {
        Some((&n, rest)) => rest.iter().take(n as usize).map(|&c| c as char).collect(),
        None => String::new(),
    }
}

pub fn parse_footprint(data: &[u8], wide: &HashMap<u32, String>) -> Result<Footprint, PcbLibError> {
    let mut fp = Footprint::default();
    let mut r = Reader::new(data);
    let err = |fp: &Footprint, source| PcbLibError::Record { footprint: fp.name.clone(), source };
    let len = r.u32().map_err(|e| err(&fp, e))? as usize;
    fp.name = string_block(r.bytes(len).map_err(|e| err(&fp, e))?);
    while !r.is_empty() {
        let at = r.pos;
        let kind = r.u8().map_err(|e| err(&fp, e))?;
        let subs = match kind {
            2 => 6,
            5 => 2,
            1 | 3 | 4 | 6 | 11 | 12 => 1,
            _ => return Err(PcbLibError::UnknownPrimitive { footprint: fp.name.clone(), kind, at }),
        };
        let mut s: Vec<&[u8]> = Vec::with_capacity(subs);
        for _ in 0..subs {
            let n = (r.u32().map_err(|e| err(&fp, e))? & 0x00FF_FFFF) as usize;
            s.push(r.bytes(n).map_err(|e| err(&fp, e))?);
        }
        let keep = s.iter().map(|x| x.to_vec()).collect::<Vec<_>>();
        match kind {
            1 => fp.raw.arcs.push(keep),
            2 => fp.raw.pads.push(keep),
            3 => fp.raw.vias.push(keep),
            4 => fp.raw.tracks.push(keep),
            5 => fp.raw.texts.push(keep),
            6 => fp.raw.fills.push(keep),
            _ => {}
        }
        match kind {
            1 => fp.arcs.push(pcb::arc(s[0])),
            2 => fp.pads.push(pcb::pad(&s)),
            3 => fp.vias.push(pcb::via(s[0])),
            4 => fp.tracks.push(pcb::track(s[0])),
            5 => fp.texts.push(pcb::text(&s, wide)),
            6 => fp.fills.push(pcb::fill(s[0])),
            11 => fp.regions.push(pcb::region(s[0], false).map_err(|e| err(&fp, e))?),
            _ => fp.bodies += 1,
        }
    }
    Ok(fp)
}

impl PcbLib {
    pub fn open(path: impl AsRef<Path>) -> Result<Self, PcbLibError> {
        Self::from_container(Container::open(path)?)
    }

    pub fn from_bytes(data: Vec<u8>) -> Result<Self, PcbLibError> {
        Self::from_container(Container::from_bytes(data)?)
    }

    fn from_container(mut c: Container) -> Result<Self, PcbLibError> {
        let streams: Vec<String> = c.streams().into_iter().map(|s| s.path).collect();
        let mut lib = PcbLib::default();
        if let Ok(data) = c.read("/Library/Data") {
            if let Some(Ok(p)) = prop_records(&data).next() {
                lib.header = p;
            }
        }
        let mut storages: Vec<&str> = streams
            .iter()
            .filter_map(|s| s.strip_prefix('/')?.strip_suffix("/Data"))
            .filter(|s| !s.contains('/') && *s != "Library" && *s != "FileVersionInfo")
            .collect();
        storages.sort_unstable();
        storages.dedup();
        for st in storages {
            let data = c.read(&format!("/{st}/Data"))?;
            let wide = if streams.iter().any(|s| s == &format!("/{st}/WideStrings")) { wide_strings(&c.read(&format!("/{st}/WideStrings"))?) } else { HashMap::new() };
            let mut fp = parse_footprint(&data, &wide)?;
            if streams.iter().any(|s| s == &format!("/{st}/Parameters")) {
                if let Some(Ok(p)) = prop_records(&c.read(&format!("/{st}/Parameters"))?).next() {
                    fp.params = p;
                }
            }
            if fp.name.is_empty() {
                fp.name = fp.params.str("PATTERN").to_string();
            }
            lib.footprints.push(fp);
        }
        lib.footprints.sort_by(|a, b| a.name.to_ascii_lowercase().cmp(&b.name.to_ascii_lowercase()));
        Ok(lib)
    }

    pub fn get(&self, name: &str) -> Option<&Footprint> {
        self.footprints.iter().find(|f| f.name.eq_ignore_ascii_case(name))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mixed_primitive_stream() {
        let mut d = vec![];
        let name = b"R0603";
        d.extend_from_slice(&(name.len() as u32 + 1).to_le_bytes());
        d.push(name.len() as u8);
        d.extend_from_slice(name);
        let mut body = vec![0u8; 45];
        body[0] = 21;
        body[13..17].copy_from_slice(&100i32.to_le_bytes());
        body[21..25].copy_from_slice(&500i32.to_le_bytes());
        body[29..33].copy_from_slice(&10i32.to_le_bytes());
        d.push(4);
        d.extend_from_slice(&(body.len() as u32).to_le_bytes());
        d.extend_from_slice(&body);
        d.push(12);
        d.extend_from_slice(&3u32.to_le_bytes());
        d.extend_from_slice(&[0, 0, 0]);
        let fp = parse_footprint(&d, &HashMap::new()).unwrap();
        assert_eq!(fp.name, "R0603");
        assert_eq!(fp.tracks.len(), 1);
        assert_eq!(fp.tracks[0].end.x, 500);
        assert_eq!(fp.bodies, 1);
        d.push(99);
        assert!(matches!(parse_footprint(&d, &HashMap::new()), Err(PcbLibError::UnknownPrimitive { kind: 99, .. })));
    }

    #[test]
    fn encoded_wide_strings() {
        let txt = b"|ENCODEDTEXT3=82,49,8486\0";
        let mut d = (txt.len() as u32).to_le_bytes().to_vec();
        d.extend_from_slice(txt);
        assert_eq!(wide_strings(&d).get(&3).map(String::as_str), Some("R1\u{2126}"));
    }
}
