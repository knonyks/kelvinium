use std::io::Read;
use std::path::Path;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("io: {0}")]
    Io(#[from] std::io::Error),
}

#[derive(Debug, Clone)]
pub struct StreamInfo {
    pub path: String,
    pub len: u64,
}

pub struct Container {
    inner: cfb::CompoundFile<std::io::Cursor<Vec<u8>>>,
}

impl Container {
    pub fn open(path: impl AsRef<Path>) -> Result<Self, Error> {
        Self::from_bytes(std::fs::read(path)?)
    }

    pub fn from_bytes(data: Vec<u8>) -> Result<Self, Error> {
        match cfb::CompoundFile::open(std::io::Cursor::new(data.clone())) {
            Ok(inner) => Ok(Self { inner }),
            Err(e) if e.to_string().contains("Malformed FAT") && data.len() >= 512 => {
                let sector = 1usize << u16::from_le_bytes([data[30], data[31]]).clamp(9, 16);
                let msg = e.to_string();
                let fat_entries = msg.split("FAT has ").nth(1).and_then(|s| s.split(' ').next()).and_then(|n| n.parse::<usize>().ok()).unwrap_or(0);
                let mut padded = data;
                let want = (fat_entries + 1) * sector;
                if padded.len() < want {
                    padded.resize(want, 0);
                }
                Ok(Self { inner: cfb::CompoundFile::open(std::io::Cursor::new(padded))? })
            }
            Err(e) => Err(e.into()),
        }
    }

    pub fn streams(&self) -> Vec<StreamInfo> {
        self.inner
            .walk()
            .filter(|e| e.is_stream())
            .map(|e| StreamInfo { path: e.path().to_string_lossy().replace(std::path::MAIN_SEPARATOR, "/"), len: e.len() })
            .collect()
    }

    pub fn read(&mut self, path: &str) -> Result<Vec<u8>, Error> {
        let mut s = self.inner.open_stream(path)?;
        let mut buf = Vec::with_capacity(s.len() as usize);
        s.read_to_end(&mut buf)?;
        Ok(buf)
    }
}
