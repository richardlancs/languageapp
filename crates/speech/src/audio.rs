//! Audio decoding for the scoring service and a cheap quality estimate.
//!
//! The api-gateway normalises uploads with `clearspeak-audio` before calling
//! scoring, so here we only accept 16 kHz mono: raw little-endian PCM16 or a
//! WAV file (PCM16 or float32). Samples come out as `f32` in -1..1, which is what
//! `soundfile.read(..., dtype="float32")` gives the Python reference.

use clearspeak_domain::AudioQuality;

use crate::SpeechError;

/// Sample rate the acoustic model expects.
pub const SAMPLE_RATE: u32 = 16_000;

/// Decode raw little-endian 16-bit mono PCM.
pub fn decode_pcm16_le(bytes: &[u8]) -> Result<Vec<f32>, SpeechError> {
    if !bytes.len().is_multiple_of(2) {
        return Err(SpeechError::Audio(
            "pcm16 payload has an odd number of bytes".into(),
        ));
    }
    Ok(bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|b| i16::from_le_bytes([b[0], b[1]]) as f32 / 32768.0)
        .collect())
}

/// Decode a 16 kHz mono WAV (PCM16 or float32).
pub fn decode_wav(bytes: &[u8]) -> Result<Vec<f32>, SpeechError> {
    let mut r = hound::WavReader::new(std::io::Cursor::new(bytes))
        .map_err(|e| SpeechError::Audio(e.to_string()))?;
    let spec = r.spec();
    if spec.sample_rate != SAMPLE_RATE || spec.channels != 1 {
        return Err(SpeechError::Audio(format!(
            "need 16 kHz mono, got {} Hz x {} channels",
            spec.sample_rate, spec.channels
        )));
    }
    let out: Result<Vec<f32>, _> = match (spec.sample_format, spec.bits_per_sample) {
        (hound::SampleFormat::Int, 16) => r
            .samples::<i16>()
            .map(|s| s.map(|v| v as f32 / 32768.0))
            .collect(),
        (hound::SampleFormat::Float, 32) => r.samples::<f32>().collect(),
        (f, b) => {
            return Err(SpeechError::Audio(format!(
                "unsupported WAV sample format {f:?} {b}-bit"
            )));
        }
    };
    out.map_err(|e| SpeechError::Audio(e.to_string()))
}

/// Encode samples as a 16 kHz mono PCM16 WAV (tests and tools).
pub fn encode_wav(samples: &[f32]) -> Vec<u8> {
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: SAMPLE_RATE,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    let mut buf = std::io::Cursor::new(Vec::new());
    {
        let mut w = hound::WavWriter::new(&mut buf, spec).expect("in-memory WAV writer");
        for &s in samples {
            let v = (s.clamp(-1.0, 1.0) * 32767.0).round() as i16;
            w.write_sample(v).expect("in-memory write");
        }
        w.finalize().expect("in-memory finalize");
    }
    buf.into_inner()
}

/// Minimum speech duration scored, in milliseconds.
pub const MIN_DURATION_MS: u32 = 200;

/// Estimate audio quality: SNR from the spread of 20 ms frame energies
/// (90th over 10th percentile), clipping when more than 0.1% of samples are at
/// full scale, and "too short" under [`MIN_DURATION_MS`].
pub fn quality(samples: &[f32]) -> AudioQuality {
    let frame = (SAMPLE_RATE / 50) as usize;
    let mut energies: Vec<f32> = samples
        .chunks(frame)
        .filter(|c| c.len() == frame)
        .map(|c| c.iter().map(|v| v * v).sum::<f32>() / frame as f32)
        .collect();
    energies.sort_by(f32::total_cmp);
    let snr_db = if energies.len() < 2 {
        0.0
    } else {
        let lo = energies[energies.len() / 10].max(1e-10);
        let hi = energies[energies.len() * 9 / 10].max(1e-10);
        (10.0 * (hi / lo).log10()).clamp(0.0, 100.0)
    };
    let full = samples.iter().filter(|v| v.abs() >= 0.999).count();
    let duration_ms = (samples.len() as u64 * 1000 / SAMPLE_RATE as u64) as u32;
    AudioQuality {
        snr_db,
        clipped: !samples.is_empty() && full * 1000 > samples.len(),
        too_short: duration_ms < MIN_DURATION_MS,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pcm16_roundtrip_through_wav() {
        let x: Vec<f32> = (0..1600).map(|i| (i as f32 * 0.01).sin() * 0.5).collect();
        let wav = encode_wav(&x);
        let y = decode_wav(&wav).unwrap();
        assert_eq!(y.len(), x.len());
        assert!(x.iter().zip(&y).all(|(a, b)| (a - b).abs() < 1e-3));
        let pcm: Vec<u8> = y
            .iter()
            .flat_map(|v| ((v * 32768.0) as i16).to_le_bytes())
            .collect();
        assert_eq!(decode_pcm16_le(&pcm).unwrap(), y);
        assert!(decode_pcm16_le(&[0, 1, 2]).is_err());
    }

    #[test]
    fn quality_flags() {
        assert!(quality(&[0.0; 1600]).too_short);
        let mut x = vec![0.001f32; 16000];
        for v in x.iter_mut().skip(8000) {
            *v = 0.3;
        }
        let q = quality(&x);
        assert!(!q.too_short && !q.clipped);
        assert!(q.snr_db > 40.0, "{}", q.snr_db);
        assert!(quality(&[1.0; 16000]).clipped);
    }
}
