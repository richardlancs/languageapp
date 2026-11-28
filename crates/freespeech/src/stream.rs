//! Streaming sessions: audio arrives in pieces, chunks close at pauses, and
//! each closed chunk is transcribed and scored at once, so the final result
//! only has to process the audio after the last pause.

use std::sync::Arc;

use clearspeak_domain::{FreeSpeechResult, MAX_FREE_SPEECH_MS};

use crate::FreeSpeechError;
use crate::pipeline::{ChunkOut, FRAME_SAMPLES, Meta, Pipeline};
use crate::vad::Vad;

/// One streaming answer.
#[derive(Debug)]
pub struct StreamSession {
    pipeline: Arc<Pipeline>,
    meta: Meta,
    samples: Vec<f32>,
    vad: Vad,
    /// Frame where the next chunk starts.
    next_frame: usize,
    outs: Vec<ChunkOut>,
    prompt: Option<String>,
    max_samples: usize,
    truncated: bool,
}

impl StreamSession {
    /// Start a session; audio past `max_duration_ms` (capped at
    /// `MAX_FREE_SPEECH_MS`, default when 0) is dropped.
    pub fn new(pipeline: Arc<Pipeline>, meta: Meta, max_duration_ms: u32) -> Self {
        let max_ms = if max_duration_ms == 0 {
            MAX_FREE_SPEECH_MS
        } else {
            max_duration_ms.min(MAX_FREE_SPEECH_MS)
        };
        let vad = Vad::new(pipeline.vad_config());
        let prompt = meta.hint.clone();
        Self {
            pipeline,
            meta,
            samples: Vec::new(),
            vad,
            next_frame: 0,
            outs: Vec::new(),
            prompt,
            max_samples: max_ms as usize * 16,
            truncated: false,
        }
    }

    /// Append audio. Returns `false` once the duration limit is reached (the
    /// excess is dropped and the caller should finish).
    pub fn push(&mut self, samples: &[f32]) -> bool {
        let room = self.max_samples.saturating_sub(self.samples.len());
        let take = samples.len().min(room);
        self.samples.extend_from_slice(&samples[..take]);
        self.vad.push(&samples[..take]);
        if take < samples.len() || self.samples.len() >= self.max_samples {
            self.truncated = true;
        }
        !self.truncated
    }

    /// True after audio was dropped at the duration limit.
    pub fn truncated(&self) -> bool {
        self.truncated
    }

    /// Audio received so far, milliseconds.
    pub fn received_ms(&self) -> u32 {
        (self.samples.len() as u64 * 1000 / 16_000) as u32
    }

    /// Audio already transcribed and scored, milliseconds.
    pub fn processed_ms(&self) -> u32 {
        (self.next_frame as u64 * 20) as u32
    }

    async fn process(&mut self, a: usize, b: usize) -> Result<(), FreeSpeechError> {
        let chunk = self
            .pipeline
            .asr_chunk(
                &self.vad,
                a,
                self.samples[a..b].to_vec(),
                self.prompt.clone(),
            )
            .await?;
        self.prompt = self
            .pipeline
            .next_prompt(self.meta.hint.as_deref(), &chunk.text);
        let (p, vad, l1) = (
            self.pipeline.clone(),
            self.vad.clone(),
            self.meta.l1.clone(),
        );
        let attempt = self.meta.attempt_id;
        let out =
            tokio::task::spawn_blocking(move || p.score_chunk(&vad, chunk, attempt, l1.as_deref()))
                .await
                .map_err(|e| FreeSpeechError::Scoring(format!("scoring task failed: {e}")))??;
        self.outs.push(out);
        Ok(())
    }

    /// Process every chunk that has closed; returns a partial result when at
    /// least one did.
    pub async fn process_ready(&mut self) -> Result<Option<FreeSpeechResult>, FreeSpeechError> {
        let mut any = false;
        while let Some(cut) = self.vad.next_cut(self.next_frame) {
            let (a, b) = (self.next_frame * FRAME_SAMPLES, cut * FRAME_SAMPLES);
            self.process(a, b.min(self.samples.len())).await?;
            self.next_frame = cut;
            any = true;
        }
        Ok(any.then(|| self.partial()))
    }

    /// The result so far (`is_partial = true`).
    pub fn partial(&self) -> FreeSpeechResult {
        self.pipeline
            .assemble(&self.meta, &self.outs, self.processed_ms(), true)
    }

    /// End of speech: process the rest and return the final result.
    pub async fn finish(mut self) -> Result<FreeSpeechResult, FreeSpeechError> {
        let a = self.next_frame * FRAME_SAMPLES;
        if a < self.samples.len() {
            self.process(a, self.samples.len()).await?;
        }
        let duration = self.received_ms();
        Ok(self
            .pipeline
            .assemble(&self.meta, &self.outs, duration, false))
    }
}
