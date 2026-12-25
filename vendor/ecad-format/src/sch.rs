use crate::container::{Container, Error as CfbError};
use crate::records::{Props, Reader, RecordError};
use std::path::Path;

#[derive(Debug, thiserror::Error)]
pub enum SchError {
    #[error(transparent)]
    Container(#[from] CfbError),
    #[error("FileHeader: {0}")]
    Record(#[from] RecordError),
}

pub mod rec {
    pub const COMPONENT: i64 = 1;
    pub const PIN: i64 = 2;
    pub const IEEE_SYMBOL: i64 = 3;
    pub const LABEL: i64 = 4;
    pub const BEZIER: i64 = 5;
    pub const POLYLINE: i64 = 6;
    pub const POLYGON: i64 = 7;
    pub const ELLIPSE: i64 = 8;
    pub const PIECHART: i64 = 9;
    pub const ROUND_RECT: i64 = 10;
    pub const ELLIPTICAL_ARC: i64 = 11;
    pub const ARC: i64 = 12;
    pub const LINE: i64 = 13;
    pub const RECTANGLE: i64 = 14;
    pub const SHEET_SYMBOL: i64 = 15;
    pub const SHEET_ENTRY: i64 = 16;
    pub const POWER_PORT: i64 = 17;
    pub const PORT: i64 = 18;
    pub const NO_ERC: i64 = 22;
    pub const NET_LABEL: i64 = 25;
    pub const BUS: i64 = 26;
    pub const WIRE: i64 = 27;
    pub const TEXT_FRAME: i64 = 28;
    pub const JUNCTION: i64 = 29;
    pub const IMAGE: i64 = 30;
    pub const SHEET: i64 = 31;
    pub const SHEET_NAME: i64 = 32;
    pub const FILE_NAME: i64 = 33;
    pub const DESIGNATOR: i64 = 34;
    pub const BUS_ENTRY: i64 = 37;
    pub const TEMPLATE: i64 = 39;
    pub const PARAMETER: i64 = 41;
    pub const IMPLEMENTATION_LIST: i64 = 44;
    pub const IMPLEMENTATION: i64 = 45;
    pub const HARNESS_CONNECTOR: i64 = 215;
    pub const HARNESS_ENTRY: i64 = 216;
    pub const HARNESS_TYPE: i64 = 217;
    pub const SIGNAL_HARNESS: i64 = 218;
}

#[derive(Debug, Clone)]
pub struct Record {
    pub index: usize,
    pub kind: i64,
    pub props: Props,
    pub owner_abs: Option<usize>,
}

impl Record {
    pub fn owner(&self) -> Option<usize> {
        self.owner_abs
    }
    pub fn coord(&self, key: &str) -> Option<f64> {
        let whole = self.props.int(key);
        let frac = self.props.int(&format!("{key}_FRAC"));
        match (whole, frac) {
            (None, None) => None,
            (w, f) => Some(w.unwrap_or(0) as f64 + f.unwrap_or(0) as f64 / 100_000.0),
        }
    }
    pub fn location(&self) -> (f64, f64) {
        (self.coord("LOCATION.X").unwrap_or(0.0), self.coord("LOCATION.Y").unwrap_or(0.0))
    }
    pub fn name(&self) -> &str {
        self.props.get("%UTF8%NAME").or_else(|| self.props.get("NAME")).unwrap_or("")
    }
    pub fn text(&self) -> &str {
        self.props.get("%UTF8%TEXT").or_else(|| self.props.get("TEXT")).unwrap_or("")
    }
}

#[derive(Debug, Default)]
pub struct SchDoc {
    pub header: Props,
    pub records: Vec<Record>,
}

impl SchDoc {
    pub fn open(path: impl AsRef<Path>) -> Result<Self, SchError> {
        let mut c = Container::open(path)?;
        let data = c.read("/FileHeader")?;
        let mut doc = Self::parse(&data)?;
        if let Ok(extra) = c.read("/Additional") {
            let add = Self::parse(&extra)?;
            let base = doc.records.len();
            for mut r in add.records {
                r.index += base;
                r.owner_abs = if r.props.bool("OWNERINDEXADDITIONALLIST") {
                    Some(base + r.props.int("OWNERINDEX").unwrap_or(0).max(0) as usize)
                } else {
                    r.props.int("OWNERINDEX").filter(|&o| o >= 0).map(|o| o as usize)
                };
                doc.records.push(r);
            }
        }
        Ok(doc)
    }

    pub fn parse(data: &[u8]) -> Result<Self, SchError> {
        let mut r = Reader::new(data);
        let mut doc = SchDoc::default();
        let mut first = true;
        while r.remaining() >= 4 {
            let raw = r.u32()?;
            let len = (raw & 0x00FF_FFFF) as usize;
            let binary = raw >> 24 != 0;
            let body = r.bytes(len)?;
            if binary {
                doc.records.push(Record { index: doc.records.len(), kind: -1, props: Props::default(), owner_abs: None });
                continue;
            }
            let props = Props::parse(body);
            if first && props.get("HEADER").is_some() {
                doc.header = props;
                first = false;
                continue;
            }
            first = false;
            let kind = props.int("RECORD").unwrap_or(-1);
            let owner_abs = props.int("OWNERINDEX").filter(|&o| o >= 0).map(|o| o as usize);
            doc.records.push(Record { index: doc.records.len(), kind, props, owner_abs });
        }
        Ok(doc)
    }

    pub fn of_kind(&self, kind: i64) -> impl Iterator<Item = &Record> {
        self.records.iter().filter(move |r| r.kind == kind)
    }

    pub fn children(&self, owner: usize) -> impl Iterator<Item = &Record> {
        self.records.iter().filter(move |r| r.owner() == Some(owner))
    }
}
