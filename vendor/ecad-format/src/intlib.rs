use crate::container::Container;
use crate::pcblib::PcbLib;
use crate::schlib::SchLib;
use std::io::Read;
use std::path::Path;

#[derive(Debug, thiserror::Error)]
pub enum IntLibError {
    #[error(transparent)]
    Container(#[from] crate::container::Error),
    #[error("{0}: {1}")]
    Library(String, String),
}

#[derive(Debug, Default)]
pub struct IntLib {
    pub schlibs: Vec<SchLib>,
    pub pcblibs: Vec<PcbLib>,
}

pub fn unpack(data: &[u8]) -> std::io::Result<Vec<u8>> {
    match data.split_first() {
        Some((2, z)) => {
            let mut out = vec![];
            flate2::read::ZlibDecoder::new(z).read_to_end(&mut out)?;
            Ok(out)
        }
        _ => Ok(data.to_vec()),
    }
}

impl IntLib {
    pub fn open(path: impl AsRef<Path>) -> Result<Self, IntLibError> {
        let mut c = Container::open(path)?;
        let mut lib = IntLib::default();
        for s in c.streams() {
            let lower = s.path.to_ascii_lowercase();
            let (sch, pcb) = (lower.starts_with("/schlib/"), lower.starts_with("/pcblib/"));
            if !sch && !pcb {
                continue;
            }
            let raw = c.read(&s.path)?;
            let file = unpack(&raw).map_err(|e| IntLibError::Library(s.path.clone(), e.to_string()))?;
            if sch {
                lib.schlibs.push(SchLib::from_bytes(file).map_err(|e| IntLibError::Library(s.path.clone(), e.to_string()))?);
            } else {
                lib.pcblibs.push(PcbLib::from_bytes(file).map_err(|e| IntLibError::Library(s.path.clone(), e.to_string()))?);
            }
        }
        Ok(lib)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn unpacks_marked_zlib_streams() {
        let mut z = flate2::write::ZlibEncoder::new(vec![2u8], flate2::Compression::default());
        z.write_all(b"compound file bytes").unwrap();
        assert_eq!(unpack(&z.finish().unwrap()).unwrap(), b"compound file bytes");
        assert_eq!(unpack(b"\xd0\xcf").unwrap(), b"\xd0\xcf");
    }
}
