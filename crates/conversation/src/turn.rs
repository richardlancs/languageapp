//! One partner turn, spoken: the reply streams sentence by sentence into the
//! TTS, so the first audio is ready once the first sentence is written and
//! synthesised (the turn latency the plan budgets: LLM first sentence + TTS
//! first sentence).

use std::time::Instant;

use clearspeak_domain::Accent;
use clearspeak_tts::{Tts, TtsAudio, TtsError, TtsRequest};

use crate::{ConversationProvider, LlmError, PartnerOutcome, PartnerRequest, elapsed_ms};

/// Voice settings for the partner.
#[derive(Debug, Clone, PartialEq)]
pub struct TurnVoice {
    /// Voice ID; `None` = accent default (`af_heart` / `bf_emma`).
    pub voice: Option<String>,
    /// Accent.
    pub accent: Accent,
    /// Speed factor (lower for beginners).
    pub speed: f32,
    /// TTS deadline per sentence, milliseconds.
    pub timeout_ms: u64,
}

impl Default for TurnVoice {
    fn default() -> Self {
        Self {
            voice: None,
            accent: Accent::Us,
            speed: 1.0,
            timeout_ms: 10_000,
        }
    }
}

/// A spoken partner turn.
#[derive(Debug, Clone)]
pub struct SpokenTurn {
    /// The reply and its provenance.
    pub outcome: PartnerOutcome,
    /// Audio per sentence, in order.
    pub audio: Vec<TtsAudio>,
    /// Start to the first sentence's text, milliseconds.
    pub first_sentence_ms: Option<u64>,
    /// Start to the first sentence's audio, milliseconds (the turn latency
    /// after ASR and transport).
    pub first_audio_ms: Option<u64>,
    /// Start to the last audio, milliseconds.
    pub total_ms: u64,
    /// Sentences the TTS failed on (spoken text stays in the transcript).
    pub tts_errors: Vec<TtsError>,
}

impl SpokenTurn {
    /// All sentences joined with 150 ms of silence (what is stored as the turn's WAV).
    pub fn joined_audio(&self) -> Option<TtsAudio> {
        let first = self.audio.first()?;
        let gap = vec![0.0f32; (first.sample_rate as usize) * 150 / 1000];
        let mut out = first.clone();
        for a in &self.audio[1..] {
            out.samples.extend_from_slice(&gap);
            out.samples.extend_from_slice(&a.samples);
        }
        Some(out)
    }
}

/// Run one partner turn: the provider streams sentences and the TTS speaks
/// each as it arrives. `on_audio` gets each sentence's audio as soon as it is
/// ready (the gateway sends it to the client).
pub async fn speak_reply(
    partner: &dyn ConversationProvider,
    tts: &dyn Tts,
    request: &PartnerRequest,
    voice: &TurnVoice,
    on_audio: &mut (dyn FnMut(usize, &TtsAudio) + Send),
) -> Result<SpokenTurn, LlmError> {
    let started = Instant::now();
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<String>();
    let llm = async move {
        let r = partner.reply_streaming(request, &tx).await;
        drop(tx);
        r
    };
    let speak = async {
        let mut audio = Vec::new();
        let mut errors = Vec::new();
        let mut first_audio_ms = None;
        let mut first_sentence_ms = None;
        while let Some(sentence) = rx.recv().await {
            if first_sentence_ms.is_none() {
                first_sentence_ms = Some(elapsed_ms(started));
            }
            let req = TtsRequest {
                text: sentence,
                voice: voice.voice.clone(),
                accent: voice.accent,
                speed: voice.speed,
                timeout_ms: voice.timeout_ms,
            };
            match tts.synthesize(&req).await {
                Ok(a) => {
                    if first_audio_ms.is_none() {
                        first_audio_ms = Some(elapsed_ms(started));
                    }
                    on_audio(audio.len(), &a);
                    audio.push(a);
                }
                Err(e) => errors.push(e),
            }
        }
        (audio, errors, first_sentence_ms, first_audio_ms)
    };
    let (outcome, (audio, tts_errors, first_sentence_ms, first_audio_ms)) =
        tokio::join!(llm, speak);
    Ok(SpokenTurn {
        outcome: outcome?,
        audio,
        first_sentence_ms,
        first_audio_ms,
        total_ms: elapsed_ms(started),
        tts_errors,
    })
}
