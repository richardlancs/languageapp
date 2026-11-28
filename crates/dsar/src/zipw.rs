//! A tiny "stored" (uncompressed) zip writer.
//!
//! Export archives hold JSON and WAV files; WAV barely compresses and we avoid a
//! new dependency tree for it. The writer emits standard PKZIP local headers, a
//! central directory and an end record, with CRC-32 per entry. ZIP64 is not
//! supported: [`ZipWriter::add`] and [`ZipWriter::finish`] refuse archives that
//! would need it (more than 65 535 entries or more than 4 GiB).

use crate::DsarError;

const MAX_ARCHIVE: u64 = 0xFFFF_FFFF - 1024 * 1024;
const MAX_ENTRIES: usize = 0xFFFE;

fn crc_table() -> [u32; 256] {
    let mut table = [0u32; 256];
    for (i, slot) in table.iter_mut().enumerate() {
        let mut c = i as u32;
        for _ in 0..8 {
            c = if c & 1 != 0 {
                0xEDB8_8320 ^ (c >> 1)
            } else {
                c >> 1
            };
        }
        *slot = c;
    }
    table
}

/// CRC-32 (IEEE) of `data`.
pub fn crc32(data: &[u8]) -> u32 {
    let table = crc_table();
    let mut c = 0xFFFF_FFFFu32;
    for &b in data {
        c = table[((c ^ u32::from(b)) & 0xFF) as usize] ^ (c >> 8);
    }
    !c
}

struct Entry {
    name: String,
    crc: u32,
    size: u32,
    offset: u32,
}

/// Builds a zip archive in memory.
#[derive(Default)]
pub struct ZipWriter {
    buf: Vec<u8>,
    entries: Vec<Entry>,
}

impl ZipWriter {
    /// New empty archive.
    pub fn new() -> Self {
        Self::default()
    }

    /// Bytes written so far.
    pub fn len(&self) -> usize {
        self.buf.len()
    }

    /// True when nothing was added.
    pub fn is_empty(&self) -> bool {
        self.buf.is_empty()
    }

    /// Add a file. `name` must be a relative path without `..` or a leading `/`.
    pub fn add(&mut self, name: &str, data: &[u8]) -> Result<(), DsarError> {
        if name.is_empty()
            || name.starts_with('/')
            || name.contains('\\')
            || name.split('/').any(|p| p == ".." || p.is_empty())
            || name.len() > 512
        {
            return Err(DsarError::Storage(format!(
                "bad archive entry name {name:?}"
            )));
        }
        if self.entries.len() >= MAX_ENTRIES
            || (self.buf.len() as u64 + data.len() as u64 + name.len() as u64 + 128) > MAX_ARCHIVE
        {
            return Err(DsarError::Storage("export archive too large".into()));
        }
        let offset = self.buf.len() as u32;
        let crc = crc32(data);
        let size = data.len() as u32;
        // Local file header. Flag bit 11: UTF-8 names. DOS time/date 1980-01-01.
        self.buf.extend_from_slice(&0x0403_4b50u32.to_le_bytes());
        self.buf.extend_from_slice(&20u16.to_le_bytes()); // version needed
        self.buf.extend_from_slice(&0x0800u16.to_le_bytes()); // flags
        self.buf.extend_from_slice(&0u16.to_le_bytes()); // method: stored
        self.buf.extend_from_slice(&0u16.to_le_bytes()); // time
        self.buf.extend_from_slice(&0x0021u16.to_le_bytes()); // date
        self.buf.extend_from_slice(&crc.to_le_bytes());
        self.buf.extend_from_slice(&size.to_le_bytes());
        self.buf.extend_from_slice(&size.to_le_bytes());
        self.buf
            .extend_from_slice(&(name.len() as u16).to_le_bytes());
        self.buf.extend_from_slice(&0u16.to_le_bytes()); // extra len
        self.buf.extend_from_slice(name.as_bytes());
        self.buf.extend_from_slice(data);
        self.entries.push(Entry {
            name: name.to_string(),
            crc,
            size,
            offset,
        });
        Ok(())
    }

    /// Write the central directory and return the archive.
    pub fn finish(mut self) -> Result<Vec<u8>, DsarError> {
        let cd_start = self.buf.len();
        for e in &self.entries {
            self.buf.extend_from_slice(&0x0201_4b50u32.to_le_bytes());
            self.buf.extend_from_slice(&0x031Eu16.to_le_bytes()); // made by: unix, 3.0
            self.buf.extend_from_slice(&20u16.to_le_bytes());
            self.buf.extend_from_slice(&0x0800u16.to_le_bytes());
            self.buf.extend_from_slice(&0u16.to_le_bytes());
            self.buf.extend_from_slice(&0u16.to_le_bytes());
            self.buf.extend_from_slice(&0x0021u16.to_le_bytes());
            self.buf.extend_from_slice(&e.crc.to_le_bytes());
            self.buf.extend_from_slice(&e.size.to_le_bytes());
            self.buf.extend_from_slice(&e.size.to_le_bytes());
            self.buf
                .extend_from_slice(&(e.name.len() as u16).to_le_bytes());
            self.buf.extend_from_slice(&0u16.to_le_bytes()); // extra
            self.buf.extend_from_slice(&0u16.to_le_bytes()); // comment
            self.buf.extend_from_slice(&0u16.to_le_bytes()); // disk
            self.buf.extend_from_slice(&0u16.to_le_bytes()); // internal attrs
            self.buf
                .extend_from_slice(&(0o100_600u32 << 16).to_le_bytes()); // -rw-------
            self.buf.extend_from_slice(&e.offset.to_le_bytes());
            self.buf.extend_from_slice(e.name.as_bytes());
        }
        let cd_len = self.buf.len() - cd_start;
        if self.buf.len() as u64 > MAX_ARCHIVE + 1024 * 1024 {
            return Err(DsarError::Storage("export archive too large".into()));
        }
        self.buf.extend_from_slice(&0x0605_4b50u32.to_le_bytes());
        self.buf.extend_from_slice(&0u16.to_le_bytes());
        self.buf.extend_from_slice(&0u16.to_le_bytes());
        self.buf
            .extend_from_slice(&(self.entries.len() as u16).to_le_bytes());
        self.buf
            .extend_from_slice(&(self.entries.len() as u16).to_le_bytes());
        self.buf.extend_from_slice(&(cd_len as u32).to_le_bytes());
        self.buf.extend_from_slice(&(cd_start as u32).to_le_bytes());
        self.buf.extend_from_slice(&0u16.to_le_bytes());
        Ok(self.buf)
    }
}

/// Read the entries of a stored zip written by [`ZipWriter`] (used by tests and by
/// the manifest self-check). Verifies CRCs.
pub fn read_stored(archive: &[u8]) -> Result<Vec<(String, Vec<u8>)>, DsarError> {
    let bad = |m: &str| DsarError::Storage(format!("bad zip: {m}"));
    if archive.len() < 22 {
        return Err(bad("too short"));
    }
    let eocd = archive.len() - 22;
    if archive[eocd..eocd + 4] != 0x0605_4b50u32.to_le_bytes() {
        return Err(bad("no end record"));
    }
    let u16_at = |o: usize| u16::from_le_bytes([archive[o], archive[o + 1]]) as usize;
    let u32_at = |o: usize| {
        u32::from_le_bytes([archive[o], archive[o + 1], archive[o + 2], archive[o + 3]]) as usize
    };
    let count = u16_at(eocd + 10);
    let mut p = u32_at(eocd + 16);
    let mut out = Vec::new();
    for _ in 0..count {
        if archive.get(p..p + 46).is_none() || u32_at(p) != 0x0201_4b50 {
            return Err(bad("central header"));
        }
        let crc = u32_at(p + 16) as u32;
        let size = u32_at(p + 24);
        let nlen = u16_at(p + 28);
        let extra = u16_at(p + 30) + u16_at(p + 32);
        let lho = u32_at(p + 42);
        let name =
            String::from_utf8(archive[p + 46..p + 46 + nlen].to_vec()).map_err(|_| bad("name"))?;
        let lnlen = u16_at(lho + 26);
        let lextra = u16_at(lho + 28);
        let start = lho + 30 + lnlen + lextra;
        let data = archive
            .get(start..start + size)
            .ok_or_else(|| bad("data"))?;
        if crc32(data) != crc {
            return Err(bad("crc mismatch"));
        }
        out.push((name, data.to_vec()));
        p += 46 + nlen + extra;
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crc32_known_vector() {
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
    }

    #[test]
    fn round_trip_and_name_checks() {
        let mut z = ZipWriter::new();
        z.add("manifest.json", b"{}").unwrap();
        z.add("audio/a.wav", &[1, 2, 3]).unwrap();
        assert!(z.add("../evil", b"x").is_err());
        assert!(z.add("/abs", b"x").is_err());
        assert!(z.add("a//b", b"x").is_err());
        let bytes = z.finish().unwrap();
        let got = read_stored(&bytes).unwrap();
        assert_eq!(got.len(), 2);
        assert_eq!(got[1], ("audio/a.wav".to_string(), vec![1, 2, 3]));
    }
}
