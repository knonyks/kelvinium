use crate::container::{Container, Error as CfbError};
use crate::records::{Reader, RecordError};
use crate::sch_write::PropList;
use std::path::Path;

#[derive(Debug, thiserror::Error)]
pub enum SchLibError {
    #[error(transparent)]
    Container(#[from] CfbError),
    #[error("record: {0}")]
    Record(#[from] RecordError),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Model {
    pub kind: String,
    pub name: String,
    pub description: String,
    pub library: String,
    pub current: bool,
}

#[derive(Debug, Clone)]
pub struct LibComponent {
    pub lib_ref: String,
    pub description: String,
    pub part_count: i64,
    pub records: Vec<PropList>,
}

impl LibComponent {
    pub fn models(&self) -> Vec<Model> {
        self.records
            .iter()
            .filter(|r| r.int("RECORD") == Some(45))
            .map(|r| Model {
                kind: r.get("MODELTYPE").unwrap_or("").to_string(),
                name: r.get("MODELNAME").unwrap_or("").to_string(),
                description: r.get("DESCRIPTION").unwrap_or("").to_string(),
                library: r.get("MODELDATAFILE0").unwrap_or("").to_string(),
                current: r.get("ISCURRENT").is_some_and(|v| v.eq_ignore_ascii_case("T")),
            })
            .collect()
    }

    pub fn footprint(&self) -> Option<Model> {
        let ms: Vec<Model> = self.models().into_iter().filter(|m| m.kind.eq_ignore_ascii_case("PCBLIB")).collect();
        ms.iter().find(|m| m.current).or(ms.first()).cloned()
    }

    pub fn pin_count(&self) -> usize {
        self.records.iter().filter(|r| r.int("RECORD") == Some(2)).count()
    }

    pub fn designator(&self) -> String {
        self.records.iter().find(|r| r.int("RECORD") == Some(34)).and_then(|r| r.get("TEXT")).unwrap_or("U?").to_string()
    }
}

#[derive(Debug, Clone, Default)]
pub struct SchLib {
    pub components: Vec<LibComponent>,
}

fn pascal(r: &mut Reader) -> Result<String, RecordError> {
    let n = r.u8()? as usize;
    Ok(r.bytes(n)?.iter().map(|&b| b as char).collect())
}

fn pin_record(body: &[u8]) -> Result<PropList, RecordError> {
    let mut r = Reader::new(body);
    let _record = r.i32()?;
    let _ = r.u8()?;
    let owner_part = r.u16()? as i16;
    let display_mode = r.u8()?;
    let (inner_edge, outer_edge, inside, outside) = (r.u8()?, r.u8()?, r.u8()?, r.u8()?);
    let description = pascal(&mut r)?;
    let formal = r.u8()?;
    let electrical = r.u8()?;
    let conglomerate = r.u8()?;
    let length = r.u16()? as i16;
    let x = r.u16()? as i16;
    let y = r.u16()? as i16;
    let color = r.u32()?;
    let name = pascal(&mut r)?;
    let designator = pascal(&mut r)?;
    let swap = pascal(&mut r).unwrap_or_default();
    let mut p = PropList(vec![("RECORD".into(), "2".into())]);
    p.set("OWNERPARTID", owner_part.to_string());
    if display_mode != 0 {
        p.set("OWNERPARTDISPLAYMODE", display_mode.to_string());
    }
    for (k, v) in [("SYMBOL_INNEREDGE", inner_edge), ("SYMBOL_OUTEREDGE", outer_edge), ("SYMBOL_INNER", inside), ("SYMBOL_OUTER", outside)] {
        if v != 0 {
            p.set(k, v.to_string());
        }
    }
    if !description.is_empty() {
        p.set("DESCRIPTION", description);
    }
    p.set("FORMALTYPE", formal.to_string());
    p.set("ELECTRICAL", electrical.to_string());
    p.set("PINCONGLOMERATE", conglomerate.to_string());
    p.set("PINLENGTH", length.to_string());
    p.set_coord("LOCATION.X", x as f64);
    p.set_coord("LOCATION.Y", y as f64);
    p.set("COLOR", color.to_string());
    p.set("NAME", name);
    p.set("DESIGNATOR", designator);
    if !swap.is_empty() {
        p.set("SWAPIDPIN", swap);
    }
    Ok(p)
}

impl SchLib {
    pub fn open(path: impl AsRef<Path>) -> Result<Self, SchLibError> {
        Self::from_container(Container::open(path)?)
    }

    pub fn from_bytes(data: Vec<u8>) -> Result<Self, SchLibError> {
        Self::from_container(Container::from_bytes(data)?)
    }

    fn from_container(mut c: Container) -> Result<Self, SchLibError> {
        let mut lib = SchLib::default();
        let datas: Vec<String> = c.streams().into_iter().map(|s| s.path).filter(|p| p.ends_with("/Data") && p.matches('/').count() == 2).collect();
        for path in datas {
            let data = c.read(&path)?;
            if let Some(comp) = Self::parse_component(&data)? {
                lib.components.push(comp);
            }
        }
        lib.components.sort_by(|a, b| a.lib_ref.to_lowercase().cmp(&b.lib_ref.to_lowercase()));
        Ok(lib)
    }

    pub fn parse_component(data: &[u8]) -> Result<Option<LibComponent>, SchLibError> {
        let mut r = Reader::new(data);
        let mut records = vec![];
        while r.remaining() >= 4 {
            let head = r.u32()?;
            let body = r.bytes((head & 0x00FF_FFFF) as usize)?;
            if head >> 24 != 0 {
                records.push(pin_record(body)?);
            } else {
                records.push(PropList::parse(body));
            }
        }
        let Some(first) = records.first().filter(|p| p.int("RECORD") == Some(1)) else { return Ok(None) };
        Ok(Some(LibComponent {
            lib_ref: first.get("LIBREFERENCE").unwrap_or("").to_string(),
            description: first.get("COMPONENTDESCRIPTION").unwrap_or("").to_string(),
            part_count: first.int("PARTCOUNT").unwrap_or(2) - 1,
            records,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn binary_pin_decodes() {
        let hex = "02000000000100000000000006536f7572636501043314000000d8ff0000000000013201340000";
        let body: Vec<u8> = (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect();
        let p = pin_record(&body).unwrap();
        assert_eq!(p.get("DESCRIPTION"), Some("Source"));
        assert_eq!(p.get("DESIGNATOR"), Some("2"));
        assert_eq!(p.int("ELECTRICAL"), Some(4));
        assert_eq!(p.int("PINCONGLOMERATE"), Some(0x33));
        assert_eq!(p.int("PINLENGTH"), Some(20));
        assert_eq!(p.coord("LOCATION.Y"), Some(-40.0));
        assert_eq!(p.int("OWNERPARTID"), Some(1));
    }
}
