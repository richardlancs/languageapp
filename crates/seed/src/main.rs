//! `clearspeak-seed`: loads the seed exercise bank and reference audio.
//!
//! ```text
//! cargo run -p clearspeak-seed -- --database-url postgres://... --bank content/bank \
//!     --audio-manifest ml/tts/out/manifest.json [--s3] [--migrate] [--retire-missing] [--prune-audio]
//! ```
//!
//! `--s3` reads `S3_ENDPOINT`, `S3_REGION` (default us-east-1), `S3_ACCESS_KEY_ID`, `S3_SECRET_ACCESS_KEY` and
//! `S3_BUCKET_REFERENCE` from the environment. `--database-url` falls back to `DATABASE_URL`.

#![forbid(unsafe_code)]

use std::path::PathBuf;

use anyhow::{Context, Result, bail};
use clearspeak_seed::{bank, db, s3::S3Config};
use sqlx::postgres::PgPoolOptions;

#[derive(Default)]
struct Args {
    database_url: Option<String>,
    bank: Option<PathBuf>,
    prompts: Option<PathBuf>,
    manifest: Option<PathBuf>,
    s3: bool,
    migrate: bool,
    retire_missing: bool,
    prune_audio: bool,
}

const USAGE: &str = "usage: clearspeak-seed --database-url <url> --bank <dir> [--prompts <dir>] [--audio-manifest <file>] [--s3] [--migrate] [--retire-missing] [--prune-audio]";

fn parse_args() -> Result<Args> {
    let mut a = Args::default();
    let mut it = std::env::args().skip(1);
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--database-url" => a.database_url = it.next(),
            "--bank" | "--content" => a.bank = it.next().map(PathBuf::from),
            "--prompts" => a.prompts = it.next().map(PathBuf::from),
            "--audio-manifest" => a.manifest = it.next().map(PathBuf::from),
            "--s3" => a.s3 = true,
            "--migrate" => a.migrate = true,
            "--retire-missing" => a.retire_missing = true,
            "--prune-audio" => a.prune_audio = true,
            "-h" | "--help" => {
                println!("{USAGE}");
                std::process::exit(0);
            }
            other => bail!("unknown argument {other}\n{USAGE}"),
        }
    }
    Ok(a)
}

fn env(name: &str) -> Result<String> {
    std::env::var(name).with_context(|| format!("{name} is not set"))
}

#[tokio::main]
async fn main() -> Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()),
        )
        .init();
    let args = parse_args()?;
    let url = args
        .database_url
        .clone()
        .or_else(|| std::env::var("DATABASE_URL").ok())
        .context("--database-url (or DATABASE_URL) is required")?;
    let bank_dir = args.bank.clone().context("--bank is required")?;

    let mut items = bank::load_bank(&bank_dir)?;
    tracing::info!(items = items.len(), "bank loaded and validated");
    // Free-speech prompts: `--prompts <dir>`, default `<bank>/../prompts` when it exists.
    let prompts_dir = args
        .prompts
        .clone()
        .unwrap_or_else(|| bank_dir.join("../prompts"));
    let prompts = bank::load_prompts(&prompts_dir)?;
    tracing::info!(prompts = prompts.len(), "free-speech prompts loaded");
    let audio = match &args.manifest {
        Some(p) => Some((p.clone(), bank::load_manifest(p, &items)?)),
        None => {
            if args.s3 {
                bail!("--s3 needs --audio-manifest");
            }
            None
        }
    };

    // Prompts have no reference audio, so they join the list after the manifest check.
    items.extend(prompts);
    let pool = PgPoolOptions::new()
        .max_connections(4)
        .connect(&url)
        .await
        .context("connecting to Postgres")?;
    if args.migrate {
        sqlx::migrate!("../store/migrations")
            .run(&pool)
            .await
            .context("running migrations")?;
    }
    let r = db::upsert_items(&pool, &items).await?;
    println!(
        "items: {} inserted, {} updated, {} unchanged",
        r.inserted, r.updated, r.unchanged
    );
    if args.retire_missing {
        println!(
            "items retired: {}",
            db::retire_missing(&pool, &items).await?
        );
    }
    if let Some((manifest_path, entries)) = &audio {
        let r = db::upsert_audio(&pool, entries).await?;
        println!(
            "item_audio: {} inserted, {} updated, {} unchanged",
            r.inserted, r.updated, r.unchanged
        );
        if args.prune_audio {
            println!(
                "item_audio rows pruned: {}",
                db::prune_audio(&pool, entries).await?
            );
        }
        if args.s3 {
            let cfg = S3Config {
                endpoint: env("S3_ENDPOINT")?,
                region: std::env::var("S3_REGION").unwrap_or_else(|_| "us-east-1".into()),
                access_key: env("S3_ACCESS_KEY_ID")?,
                secret_key: env("S3_SECRET_ACCESS_KEY")?,
            };
            let bucket = env("S3_BUCKET_REFERENCE")?;
            cfg.ensure_bucket(&bucket).await?;
            let dir = manifest_path
                .parent()
                .unwrap_or_else(|| std::path::Path::new("."));
            let (mut up, mut same) = (0u64, 0u64);
            for e in entries {
                let bytes = std::fs::read(dir.join(&e.file))
                    .with_context(|| format!("reading audio {}", e.file))?;
                if cfg
                    .put_if_changed(&bucket, &e.storage_key, &bytes, &e.mime_type)
                    .await?
                {
                    up += 1;
                } else {
                    same += 1;
                }
            }
            println!("s3 {bucket}: {up} uploaded, {same} already present");
        }
    }
    Ok(())
}
