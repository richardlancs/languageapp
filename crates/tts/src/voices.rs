//! Kokoro voices file (`voices-v1.0.bin`): an uncompressed numpy `.npz`
//! (zip of `<voice>.npy`, each `float32[510, 1, 256]`, one style vector per
//! token count). Read with a small zip + npy parser; no extra crates.

use std::collections::BTreeMap;

use crate::TtsError;

/// Style vector width.
pub const STYLE_DIM: usize = 256;
/// Style rows per voice (one per token count, 1..=510).
pub const STYLE_ROWS: usize = 510;

/// Every voice in the file: name -> `STYLE_ROWS * STYLE_DIM` floats.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Voices {
    voices: BTreeMap<String, Vec<f32>>,
}

impl Voices {
    /// Parse the bytes of an `.npz` with stored (uncompressed) members.
    pub fn parse(bytes: &[u8]) -> Result<Self, TtsError> {
        let bad = |m: &str| TtsError::Failed(format!("voices file: {m}"));
        let mut voices = BTreeMap::new();
        let mut off = 0usize;
        while off + 30 <= bytes.len() && u32_at(bytes, off) == 0x0403_4b50 {
            let flags = u16_at(bytes, off + 6);
            let method = u16_at(bytes, off + 8);
            let mut csize = u64::from(u32_at(bytes, off + 18));
            let name_len = usize::from(u16_at(bytes, off + 26));
            let extra_len = usize::from(u16_at(bytes, off + 28));
            let name_start = off + 30;
            let extra_start = name_start + name_len;
            let data_start = extra_start + extra_len;
            if data_start > bytes.len() {
                return Err(bad("truncated header"));
            }
            if method != 0 {
                return Err(bad("compressed members are not supported"));
            }
            if flags & 0x8 != 0 {
                return Err(bad("data descriptors are not supported"));
            }
            if csize == u64::from(u32::MAX) {
                // Zip64 extra field (id 1): uncompressed size, then compressed size.
                let mut e = extra_start;
                let mut found = false;
                while e + 4 <= data_start {
                    let id = u16_at(bytes, e);
                    let len = usize::from(u16_at(bytes, e + 2));
                    if id == 1 && len >= 16 && e + 4 + 16 <= data_start {
                        csize = u64_at(bytes, e + 12);
                        found = true;
                        break;
                    }
                    e += 4 + len;
                }
                if !found {
                    return Err(bad("zip64 size missing"));
                }
            }
            let csize = usize::try_from(csize).map_err(|_| bad("member too large"))?;
            let end = data_start
                .checked_add(csize)
                .filter(|&e| e <= bytes.len())
                .ok_or_else(|| bad("truncated member"))?;
            let name = String::from_utf8_lossy(&bytes[name_start..extra_start]).into_owned();
            let voice = name.trim_end_matches(".npy").to_owned();
            voices.insert(
                voice,
                parse_npy_f32(&bytes[data_start..end]).map_err(|m| bad(&m))?,
            );
            off = end;
        }
        if voices.is_empty() {
            return Err(bad("no voices found"));
        }
        Ok(Self { voices })
    }

    /// Voice names.
    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.voices.keys().map(String::as_str)
    }

    /// Whether `name` exists.
    pub fn contains(&self, name: &str) -> bool {
        self.voices.contains_key(name)
    }

    /// The style vector for `n_tokens` tokens (row `n_tokens - 1`, clamped).
    pub fn style(&self, name: &str, n_tokens: usize) -> Option<&[f32]> {
        let v = self.voices.get(name)?;
        let rows = v.len() / STYLE_DIM;
        if rows == 0 {
            return None;
        }
        let row = n_tokens.clamp(1, rows) - 1;
        v.get(row * STYLE_DIM..(row + 1) * STYLE_DIM)
    }
}

fn u16_at(b: &[u8], i: usize) -> u16 {
    u16::from_le_bytes([b[i], b[i + 1]])
}
fn u32_at(b: &[u8], i: usize) -> u32 {
    u32::from_le_bytes([b[i], b[i + 1], b[i + 2], b[i + 3]])
}
fn u64_at(b: &[u8], i: usize) -> u64 {
    let mut a = [0u8; 8];
    a.copy_from_slice(&b[i..i + 8]);
    u64::from_le_bytes(a)
}

/// Parse a little-endian float32, C-order `.npy` (format version 1 or 2).
pub fn parse_npy_f32(b: &[u8]) -> Result<Vec<f32>, String> {
    if b.len() < 10 || &b[..6] != b"\x93NUMPY" {
        return Err("not an npy member".into());
    }
    let (hlen, hstart) = match b[6] {
        1 => (usize::from(u16_at(b, 8)), 10),
        2 | 3 if b.len() >= 12 => (u32_at(b, 8) as usize, 12),
        v => return Err(format!("npy version {v}")),
    };
    let data = hstart + hlen;
    if data > b.len() {
        return Err("npy header truncated".into());
    }
    let header = String::from_utf8_lossy(&b[hstart..data]);
    if !header.contains("'<f4'") {
        return Err(format!("expected <f4, header {header}"));
    }
    if header.contains("'fortran_order': True") {
        return Err("fortran order not supported".into());
    }
    let body = &b[data..];
    if !body.len().is_multiple_of(4) {
        return Err("npy body not a multiple of 4".into());
    }
    let out: Vec<f32> = body
        .as_chunks::<4>()
        .0
        .iter()
        .map(|c| f32::from_le_bytes(*c))
        .collect();
    if !out.len().is_multiple_of(STYLE_DIM) {
        return Err(format!(
            "{} floats is not a multiple of {STYLE_DIM}",
            out.len()
        ));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A one-member stored zip with a zip64 extra field, like numpy writes.
    fn npz(name: &str, rows: usize) -> Vec<u8> {
        let header = format!(
            "{{'descr': '<f4', 'fortran_order': False, 'shape': ({rows}, 1, {STYLE_DIM}), }}"
        );
        let mut npy = b"\x93NUMPY\x01\x00".to_vec();
        npy.extend_from_slice(&(header.len() as u16).to_le_bytes());
        npy.extend_from_slice(header.as_bytes());
        for i in 0..rows * STYLE_DIM {
            npy.extend_from_slice(&(i as f32).to_le_bytes());
        }
        let mut z = Vec::new();
        z.extend_from_slice(&0x0403_4b50u32.to_le_bytes());
        z.extend_from_slice(&[0; 4]); // version, flags
        z.extend_from_slice(&0u16.to_le_bytes()); // stored
        z.extend_from_slice(&[0; 8]); // time, date, crc
        z.extend_from_slice(&u32::MAX.to_le_bytes());
        z.extend_from_slice(&u32::MAX.to_le_bytes());
        z.extend_from_slice(&(name.len() as u16).to_le_bytes());
        z.extend_from_slice(&20u16.to_le_bytes());
        z.extend_from_slice(name.as_bytes());
        z.extend_from_slice(&1u16.to_le_bytes());
        z.extend_from_slice(&16u16.to_le_bytes());
        z.extend_from_slice(&(npy.len() as u64).to_le_bytes());
        z.extend_from_slice(&(npy.len() as u64).to_le_bytes());
        z.extend_from_slice(&npy);
        z.extend_from_slice(&0x0201_4b50u32.to_le_bytes()); // central directory starts
        z
    }

    #[test]
    fn parses_zip64_npz_and_picks_rows() {
        let v = Voices::parse(&npz("af_test.npy", 3)).unwrap();
        assert!(v.contains("af_test"));
        assert_eq!(v.style("af_test", 1).unwrap()[0], 0.0);
        assert_eq!(v.style("af_test", 2).unwrap()[0], STYLE_DIM as f32);
        assert_eq!(v.style("af_test", 99).unwrap()[0], (2 * STYLE_DIM) as f32);
        assert!(v.style("nope", 1).is_none());
        assert!(Voices::parse(b"junk").is_err());
    }
}
