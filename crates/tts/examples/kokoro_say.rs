//! Synthesise lines with Kokoro and write 24 kHz and 16 kHz WAVs.
//!
//! ```text
//! LEXICON_PATH=cmudict.dict cargo run --release -p clearspeak-tts --features kokoro \
//!   --example kokoro_say -- --out DIR [--accent us|uk] [--voice af_heart] "Line one." "Line two."
//! ```
//! Prints one JSON line per input: `{file, text, phonemes, ms, audio_ms, rtf}`.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;

use clearspeak_domain::Accent;
use clearspeak_speech::lexicon::Lexicon;
use clearspeak_tts::{KokoroTts, TtsRequest, kokoro};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut out = PathBuf::from("kokoro-out");
    let mut accent = Accent::Us;
    let mut voice = None;
    let mut lines = Vec::new();
    let mut it = args.into_iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--out" => out = it.next().ok_or("--out DIR")?.into(),
            "--accent" => {
                accent = match it.next().as_deref() {
                    Some("uk") => Accent::Uk,
                    _ => Accent::Us,
                }
            }
            "--voice" => voice = it.next(),
            _ => lines.push(a),
        }
    }
    std::fs::create_dir_all(&out)?;
    let lex = std::env::var("LEXICON_PATH").map_err(|_| "LEXICON_PATH is not set")?;
    let lexicon = Arc::new(Lexicon::load_cmudict(std::path::Path::new(&lex))?);
    let tts = KokoroTts::load(&kokoro::config_from_env(), lexicon)?;
    eprintln!("warm-up {:?}", tts.warm_up()?);
    for (i, text) in lines.iter().enumerate() {
        let req = TtsRequest {
            text: text.clone(),
            voice: voice.clone(),
            accent,
            speed: 1.0,
            timeout_ms: 60_000,
        };
        let t = Instant::now();
        let audio = tts.synthesize_blocking(&req)?;
        let ms = t.elapsed().as_secs_f64() * 1000.0;
        let file = out.join(format!("{i:03}.wav"));
        std::fs::write(&file, audio.resample(16_000).to_wav_bytes())?;
        std::fs::write(out.join(format!("{i:03}.24k.wav")), audio.to_wav_bytes())?;
        let phonemes = tts.g2p().phonemize(text, accent);
        println!(
            "{{\"file\":{:?},\"text\":{:?},\"phonemes\":{:?},\"ms\":{:.0},\"audio_ms\":{},\"rtf\":{:.3}}}",
            file.display().to_string(),
            text,
            phonemes,
            ms,
            audio.duration_ms(),
            ms / f64::from(audio.duration_ms().max(1))
        );
    }
    Ok(())
}
