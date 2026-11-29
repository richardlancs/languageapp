//! Speech processing library used by the scoring service.
//!
//! Owns: PCM/WAV decoding and audio quality estimates ([`audio`]), the
//! pronunciation lexicon ([`lexicon`]), the item-text normaliser and tokenizer
//! ([`text`]), the ARPAbet to model-token mapping ([`tokens`]), CTC forced
//! alignment ([`align`]), the per-phone GOP features ([`gop`]), and for prosody
//! the F0/energy tracker ([`pitch`]) and syllables with their acoustic
//! measurements, nPVI and reference-contour warping ([`syllable`]).
//!
//! Everything here is pure Rust with no model dependency: the acoustic model
//! lives in `clearspeak-inference`, and this crate only sees its frame-level
//! `log_softmax` output as an [`align::Emission`]. Emits only phonemes from the
//! canonical inventory (`clearspeak_domain::Phoneme`).
//!
//! The reference for alignment and GOP is `ml/bakeoff/gop_eval.py` (Phase 0).
//! `crates/scoring/scripts/gop_parity.py` checks that this crate reproduces it.

#![forbid(unsafe_code)]

pub mod align;
pub mod audio;
pub mod gop;
pub mod lexicon;
pub mod pitch;
pub mod recognise;
pub mod syllable;
pub mod text;
pub mod tokens;
pub mod variants;

/// Duration of one wav2vec2 acoustic frame in milliseconds (320 samples at 16 kHz).
pub const FRAME_MS: u32 = 20;

/// Errors from the speech pipeline.
#[derive(Debug, thiserror::Error)]
pub enum SpeechError {
    /// A word is not in the lexicon and the caller gave no expected phones for it.
    #[error(
        "word {0:?} is not in the lexicon; pass its phones in ScoreRequest.expected to score it"
    )]
    UnknownWord(String),
    /// The item text has no scorable words.
    #[error("target text has no words to score")]
    EmptyText,
    /// A phone transcription is invalid.
    #[error("invalid phones for {word:?}: {reason}")]
    InvalidPhones {
        /// Word the phones belong to.
        word: String,
        /// What was wrong.
        reason: String,
    },
    /// A lexicon file could not be read or parsed.
    #[error("lexicon {path}: {reason}")]
    Lexicon {
        /// File that failed.
        path: String,
        /// Line number (1-based) and message.
        reason: String,
    },
    /// The model vocabulary lacks a token the phone mapping needs.
    #[error("model vocabulary has no token {0:?}")]
    MissingToken(String),
    /// The audio has fewer frames than the expected phone sequence needs.
    #[error("audio too short: {frames} frames for {needed} expected phones")]
    TooShort {
        /// Frames in the emission.
        frames: usize,
        /// Minimum frames the target sequence needs.
        needed: usize,
    },
    /// Audio bytes could not be decoded.
    #[error("cannot decode audio: {0}")]
    Audio(String),
}
