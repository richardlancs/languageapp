//! Device-path latency on the host (for `ml/mobile/report.md`): load the ONNX
//! model through `MobileCore::new` alone (no server scorer in the process, so
//! `/usr/bin/time -l` gives the device-only peak RSS) and time
//! `score_offline` on speechocean762 test clips.
//!
//! ```text
//! set -a; . ./.env; set +a
//! cargo run -p clearspeak-mobile-core --release --example host_latency -- [clips] [threads]
//! ```

use std::path::PathBuf;
use std::time::Instant;

use clearspeak_mobile_core::{MobileCore, MobileCoreConfig};

/// The `data` chunk of a 16-bit PCM WAV file.
fn wav_pcm(bytes: &[u8]) -> Vec<u8> {
    let mut i = 12;
    while i + 8 <= bytes.len() {
        let len = u32::from_le_bytes(bytes[i + 4..i + 8].try_into().unwrap()) as usize;
        if &bytes[i..i + 4] == b"data" {
            return bytes[i + 8..(i + 8 + len).min(bytes.len())].to_vec();
        }
        i += 8 + len + (len & 1);
    }
    panic!("no data chunk");
}

fn main() {
    let ml = PathBuf::from(std::env::var("CLEARSPEAK_ML_DIR").expect("CLEARSPEAK_ML_DIR"));
    let model = std::env::var("MODEL_PATH")
        .ok()
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| ml.join("models/A.int8.onnx"));
    let mut args = std::env::args().skip(1);
    let n: usize = args.next().and_then(|v| v.parse().ok()).unwrap_or(40);
    let threads: u32 = args.next().and_then(|v| v.parse().ok()).unwrap_or(1);
    let repo = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");

    let t = Instant::now();
    let core = MobileCore::new(MobileCoreConfig {
        content_dir: repo.join("content").display().to_string(),
        model_path: Some(model.display().to_string()),
        model_vocab_path: None,
        model_version: None,
        mdd_model_path: Some(
            repo.join("ml/mdd/model/mdd-gbdt-v2.json")
                .display()
                .to_string(),
        ),
        lexicon_path: None,
        l1: Some("zh".into()),
        accent: "us".into(),
        threads,
    })
    .expect("core");
    let load_ms = t.elapsed().as_secs_f64() * 1000.0;

    let utts =
        clearspeak_scoring::so762::load(&ml.join("data/speechocean762"), "test", n).expect("so762");
    let items: Vec<serde_json::Value> = utts
        .iter()
        .enumerate()
        .map(|(i, u)| {
            let text: Vec<&str> = u.words.iter().map(|w| w.text.as_str()).collect();
            serde_json::json!({
                "id": format!("00000000-0000-4000-8000-{i:012}"),
                "content_id": u.id, "type": "sentence", "text": text.join(" "),
                "phones": "", "skills": [], "primary_skill": null, "level": "B1", "l1_tags": [],
                "words": u.words.iter().map(|w| serde_json::json!({
                    "word": w.text, "us": w.phones.join(" "),
                })).collect::<Vec<_>>(),
            })
        })
        .collect();
    core.load_pack(
        serde_json::json!({"pack_id": "lat", "version": 1, "items": items}).to_string(),
        ".".into(),
    )
    .expect("pack");

    let mut ms = Vec::new();
    let mut per_s = Vec::new();
    let mut audio = 0.0;
    for (i, u) in utts.iter().enumerate() {
        let wav = std::fs::read(&u.wav).unwrap();
        let pcm = wav_pcm(&wav);
        let secs = pcm.len() as f64 / 32_000.0;
        let t = Instant::now();
        core.score_offline(items[i]["id"].as_str().unwrap().into(), pcm)
            .expect("score");
        let e = t.elapsed().as_secs_f64() * 1000.0;
        audio += secs;
        ms.push(e);
        per_s.push(e / secs);
    }
    ms.sort_by(f64::total_cmp);
    per_s.sort_by(f64::total_cmp);
    let p = |v: &[f64], q: f64| v[((v.len() - 1) as f64 * q).round() as usize];
    println!(
        "{} threads, {} clips ({audio:.1} s raw audio): load {load_ms:.0} ms; score p50 {:.0} ms, \
         p90 {:.0} ms, max {:.0} ms; ms per audio second p50 {:.1}, max {:.1}",
        threads,
        utts.len(),
        p(&ms, 0.5),
        p(&ms, 0.9),
        p(&ms, 1.0),
        p(&per_s, 0.5),
        p(&per_s, 1.0),
    );
}
