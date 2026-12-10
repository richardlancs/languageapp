//! Scoring service for Clearspeak (gRPC server, `proto/scoring.proto`).
//!
//! Takes normalised 16 kHz mono audio plus target text and returns a
//! `clearspeak_domain::ScoringResult`. Pipeline ([`scorer`]): text normaliser
//! and CMUdict lookup with US and UK variants (`clearspeak-speech`), the ONNX
//! phoneme model (`clearspeak-inference`), CTC forced alignment against every
//! variant, GOP features, the `clearspeak-mdd` classifier, and the prosody
//! scorer ([`prosody`]: lexical and sentence stress, rhythm, intonation).
//!
//! The binary (`src/main.rs`) has three subcommands: `serve` (the gRPC
//! server), `score` (one WAV to `ScoringResult` JSON) and `bench` (latency on
//! speechocean762). Configuration is in [`config`].

#![forbid(unsafe_code)]

pub mod accuracy_eval;
pub mod audio_source;
pub mod config;
pub mod freespeech;
pub mod mdd_eval;
pub mod prosody;
pub mod prosody_eval;
pub mod quality;
pub mod scorer;
pub mod service;
pub mod so762;
pub mod strict;

pub use freespeech::ReadSpeech;
pub use scorer::{ExpectedPhones, ScoreError, ScoreInput, Scorer};
pub use service::ScoringService;
