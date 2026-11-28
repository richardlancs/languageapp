//! Container sniffing and decoding to interleaved f32 PCM.
//!
//! Opus (WebM/Ogg) goes through the pure-Rust `opus-pure` crate, fed with packets from the
//! symphonia demuxers, and is decoded straight at 16 kHz. WAV and AAC go through symphonia.

use std::io::Cursor;

use symphonia::core::codecs::audio::{AudioDecoderOptions, well_known::CODEC_ID_OPUS};
use symphonia::core::errors::Error as SymError;
use symphonia::core::formats::probe::Hint;
use symphonia::core::formats::{FormatOptions, FormatReader, TrackType};
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;

use crate::error::AudioError;

/// Container kinds we accept, detected from magic bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Container {
    Wav,
    Ogg,
    WebM,
    Mp4,
}

/// Decoded interleaved PCM.
pub(crate) struct Decoded {
    pub samples: Vec<f32>,
    pub rate: u32,
    pub channels: usize,
}

/// Normalise a `Content-Type` value: drop parameters, lowercase.
pub(crate) fn base_type(content_type: &str) -> String {
    content_type
        .split(';')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase()
}

/// Is this (parameter-stripped) type one we accept?
pub(crate) fn accepted_type(base: &str) -> bool {
    matches!(
        base,
        "audio/webm"
            | "video/webm"
            | "audio/ogg"
            | "application/ogg"
            | "audio/opus"
            | "audio/wav"
            | "audio/wave"
            | "audio/x-wav"
            | "audio/vnd.wave"
            | "audio/mp4"
            | "audio/x-m4a"
            | "audio/m4a"
            | "video/mp4"
    )
}

pub(crate) fn sniff(b: &[u8]) -> Option<Container> {
    if b.len() >= 12 && &b[0..4] == b"RIFF" && &b[8..12] == b"WAVE" {
        Some(Container::Wav)
    } else if b.len() >= 4 && &b[0..4] == b"OggS" {
        Some(Container::Ogg)
    } else if b.len() >= 4 && b[0..4] == [0x1A, 0x45, 0xDF, 0xA3] {
        Some(Container::WebM)
    } else if b.len() >= 12 && &b[4..8] == b"ftyp" {
        Some(Container::Mp4)
    } else {
        None
    }
}

fn undecodable(msg: impl std::fmt::Display) -> AudioError {
    AudioError::Undecodable(msg.to_string())
}

/// Decode `bytes`. Stops with `TooLong` as soon as more than `max_frames_at_rate` frames
/// (`max_ms` of audio plus slack) have been produced, so hostile inputs cannot inflate memory.
pub(crate) fn decode(
    bytes: &[u8],
    container: Container,
    max_ms: u32,
) -> Result<Decoded, AudioError> {
    let mut hint = Hint::new();
    match container {
        Container::Wav => hint.with_extension("wav"),
        Container::Ogg => hint.with_extension("ogg"),
        Container::WebM => hint.with_extension("webm"),
        Container::Mp4 => hint.with_extension("m4a"),
    };
    let mss = MediaSourceStream::new(Box::new(Cursor::new(bytes.to_vec())), Default::default());
    let mut format = symphonia::default::get_probe()
        .probe(
            &hint,
            mss,
            FormatOptions::default(),
            MetadataOptions::default(),
        )
        .map_err(|e| undecodable(format!("unrecognised or corrupt container ({e})")))?;

    let track = format
        .default_track(TrackType::Audio)
        .ok_or_else(|| undecodable("no audio track"))?;
    let params = track
        .codec_params
        .as_ref()
        .and_then(|p| p.audio())
        .ok_or_else(|| undecodable("missing audio codec parameters"))?
        .clone();
    let track_id = track.id;

    if params.codec == CODEC_ID_OPUS {
        let head = params.extra_data.as_deref();
        return decode_opus(format.as_mut(), track_id, head, max_ms);
    }

    let mut decoder = symphonia::default::get_codecs()
        .make_audio_decoder(&params, &AudioDecoderOptions::default())
        .map_err(|e| undecodable(format!("unsupported codec ({e})")))?;

    let mut out = Decoded {
        samples: Vec::new(),
        rate: params.sample_rate.unwrap_or(0),
        channels: 0,
    };
    let mut scratch: Vec<f32> = Vec::new();
    loop {
        let packet = match format.next_packet() {
            Ok(Some(p)) => p,
            Ok(None) => break,
            // A truncated tail (browser stopped mid-write) is common; keep what decoded.
            Err(SymError::IoError(_)) if !out.samples.is_empty() => break,
            Err(e) => return Err(undecodable(e)),
        };
        if packet.track_id != track_id {
            continue;
        }
        match decoder.decode(&packet) {
            Ok(buf) => {
                let spec = buf.spec();
                out.rate = spec.rate();
                out.channels = spec.channels().count();
                scratch.clear();
                buf.copy_to_vec_interleaved::<f32>(&mut scratch);
                out.samples.extend_from_slice(&scratch);
            }
            Err(SymError::DecodeError(_)) => continue,
            Err(e) if out.samples.is_empty() => return Err(undecodable(e)),
            Err(_) => break,
        }
        check_length(&out, max_ms)?;
    }
    if out.samples.is_empty() || out.rate == 0 || out.channels == 0 {
        return Err(undecodable("no audio samples decoded"));
    }
    Ok(out)
}

fn check_length(out: &Decoded, max_ms: u32) -> Result<(), AudioError> {
    if out.rate == 0 || out.channels == 0 {
        return Ok(());
    }
    let ms = (out.samples.len() / out.channels) as u64 * 1000 / u64::from(out.rate);
    // Slack of 1 s so a clip at exactly the limit with codec padding is not cut off here;
    // the exact check happens in `normalise`.
    if ms > u64::from(max_ms) + 1000 {
        return Err(AudioError::TooLong {
            duration_ms: ms.min(u64::from(u32::MAX)) as u32,
            max_ms,
        });
    }
    Ok(())
}

const OPUS_OUT_RATE: u32 = 16_000;

fn decode_opus(
    format: &mut dyn FormatReader,
    track_id: u32,
    head: Option<&[u8]>,
    max_ms: u32,
) -> Result<Decoded, AudioError> {
    let (channels, pre_skip_48k) = match head {
        Some(h) if h.len() >= 19 && &h[0..8] == b"OpusHead" => {
            if h[18] != 0 {
                return Err(undecodable("multichannel Opus is not supported"));
            }
            (
                usize::from(h[9]),
                usize::from(u16::from_le_bytes([h[10], h[11]])),
            )
        }
        // WebM from MediaRecorder always has CodecPrivate; fall back to mono, 312 samples.
        _ => (1, 312),
    };
    if !(1..=2).contains(&channels) {
        return Err(undecodable("unsupported Opus channel count"));
    }
    let mut dec = opus_pure::OpusDecoder::new(OPUS_OUT_RATE as i32, channels)
        .map_err(|e| undecodable(format!("opus init: {e}")))?;
    // 120 ms is the longest Opus frame set; at 16 kHz that is 1920 samples per channel.
    const MAX_FRAME: usize = 1920;
    let mut frame = vec![0f32; MAX_FRAME * channels];
    let mut out = Decoded {
        samples: Vec::new(),
        rate: OPUS_OUT_RATE,
        channels,
    };
    let mut to_skip = pre_skip_48k / 3 * channels;

    loop {
        let packet = match format.next_packet() {
            Ok(Some(p)) => p,
            Ok(None) => break,
            Err(SymError::IoError(_)) if !out.samples.is_empty() => break,
            Err(e) => return Err(undecodable(e)),
        };
        if packet.track_id != track_id {
            continue;
        }
        let n = match dec.decode(&packet.data, MAX_FRAME, &mut frame) {
            Ok(n) => n * channels,
            Err(_) if !out.samples.is_empty() => continue, // drop one bad packet
            Err(e) => return Err(undecodable(format!("opus decode: {e}"))),
        };
        let mut chunk = &frame[..n];
        if to_skip > 0 {
            let k = to_skip.min(chunk.len());
            chunk = &chunk[k..];
            to_skip -= k;
        }
        out.samples.extend_from_slice(chunk);
        check_length(&out, max_ms)?;
    }
    if out.samples.is_empty() {
        return Err(undecodable("no audio samples decoded"));
    }
    Ok(out)
}
