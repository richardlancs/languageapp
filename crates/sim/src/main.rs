//! CLI: `clearspeak-sim run|ab ...` (see `qa/sim/README.md`).

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use clearspeak_engine::EngineConfig;
use clearspeak_sim::content::World;
use clearspeak_sim::{
    EnginePolicy, FixedCurriculumPolicy, Policy, RandomPolicy, SimConfig, ab, default_curriculum,
    report, run,
};

const USAGE: &str = "\
usage:
  clearspeak-sim run --config <sim.yaml> [--policies random,fixed,engine,engine:<engine.yaml>] [--out <report.json>] [--md <report.md>] [--content <dir>]
  clearspeak-sim ab  --config <sim.yaml> --a <policy> --b <policy> [--name <name>] [--out-dir qa/sim/reports] [--content <dir>]
  clearspeak-sim --config <sim.yaml> --out <report.json>        (same as run with all baselines + default engine)

A policy is `random`, `fixed`, `engine` (default EngineConfig) or `engine:<engine.yaml>`.
Overrides: --seed N --learners N --days N --minutes N";

type Res<T> = Result<T, String>;

struct Args(Vec<String>);

impl Args {
    fn get(&self, flag: &str) -> Option<&str> {
        self.0
            .iter()
            .position(|a| a == flag)
            .and_then(|i| self.0.get(i + 1))
            .map(String::as_str)
    }
}

fn load_config(args: &Args) -> Res<SimConfig> {
    let mut cfg = match args.get("--config") {
        Some(p) => {
            let text = std::fs::read_to_string(p).map_err(|e| format!("{p}: {e}"))?;
            serde_yaml::from_str(&text).map_err(|e| format!("{p}: {e}"))?
        }
        None => SimConfig::default(),
    };
    let num = |flag: &str| -> Res<Option<u64>> {
        args.get(flag)
            .map(|v| v.parse::<u64>().map_err(|e| format!("{flag}: {e}")))
            .transpose()
    };
    if let Some(v) = num("--seed")? {
        cfg.seed = v;
    }
    if let Some(v) = num("--learners")? {
        cfg.learners = u32::try_from(v).map_err(|e| e.to_string())?;
    }
    if let Some(v) = num("--days")? {
        cfg.days = u32::try_from(v).map_err(|e| e.to_string())?;
    }
    if let Some(v) = num("--minutes")? {
        cfg.minutes_per_day = u32::try_from(v).map_err(|e| e.to_string())?;
    }
    Ok(cfg)
}

fn content_dir(args: &Args) -> PathBuf {
    if let Some(d) = args.get("--content") {
        return PathBuf::from(d);
    }
    let local = PathBuf::from("content");
    if local.join("skills.yaml").exists() {
        return local;
    }
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../content")
}

fn build_policy(spec: &str, cfg: &SimConfig, world: &World) -> Res<Box<dyn Policy>> {
    match spec {
        "random" => Ok(Box::new(RandomPolicy { seed: cfg.seed })),
        "fixed" => Ok(Box::new(FixedCurriculumPolicy {
            order: default_curriculum(&world.skills),
        })),
        "engine" => Ok(Box::new(EnginePolicy {
            label: "engine".into(),
            config: EngineConfig::default(),
        })),
        s => {
            let path = s
                .strip_prefix("engine:")
                .ok_or_else(|| format!("unknown policy `{s}`\n{USAGE}"))?;
            let text = std::fs::read_to_string(path).map_err(|e| format!("{path}: {e}"))?;
            let config: EngineConfig =
                serde_yaml::from_str(&text).map_err(|e| format!("{path}: {e}"))?;
            let stem = Path::new(path)
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("engine");
            Ok(Box::new(EnginePolicy {
                label: format!("engine:{stem}"),
                config,
            }))
        }
    }
}

fn write(path: &Path, text: &str) -> Res<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    std::fs::write(path, text).map_err(|e| format!("{}: {e}", path.display()))?;
    eprintln!("wrote {}", path.display());
    Ok(())
}

fn execute(raw: Vec<String>) -> Res<()> {
    let (cmd, rest) = match raw.first().map(String::as_str) {
        Some("run") | Some("ab") => (raw[0].clone(), raw[1..].to_vec()),
        Some(s) if s.starts_with("--") && s != "--help" => ("run".to_owned(), raw.clone()),
        _ => return Err(USAGE.to_owned()),
    };
    let args = Args(rest);
    let cfg = load_config(&args)?;
    let world = World::load(&content_dir(&args)).map_err(|e| e.to_string())?;
    let resolve = |specs: &[&str]| -> Res<Vec<Box<dyn Policy>>> {
        specs
            .iter()
            .map(|s| build_policy(s, &cfg, &world))
            .collect()
    };
    if cmd == "run" {
        let specs = args.get("--policies").unwrap_or("random,fixed,engine");
        let specs: Vec<&str> = specs.split(',').filter(|s| !s.is_empty()).collect();
        let boxed = resolve(&specs)?;
        let refs: Vec<&dyn Policy> = boxed.iter().map(|p| p.as_ref()).collect();
        let result = run(&cfg, &refs, &world.bank, &world.skills);
        let title = args
            .get("--config")
            .and_then(|p| Path::new(p).file_stem())
            .and_then(|s| s.to_str())
            .unwrap_or("run")
            .to_owned();
        let md = report::run_markdown(&title, &result);
        println!("{md}");
        if let Some(p) = args.get("--out") {
            let json = serde_json::to_string_pretty(&result).map_err(|e| e.to_string())?;
            write(Path::new(p), &json)?;
        }
        if let Some(p) = args.get("--md") {
            write(Path::new(p), &md)?;
        }
        Ok(())
    } else {
        let a = args.get("--a").ok_or("--a is required")?;
        let b = args.get("--b").ok_or("--b is required")?;
        let boxed = resolve(&[a, b])?;
        let refs: Vec<&dyn Policy> = boxed.iter().map(|p| p.as_ref()).collect();
        let result = run(&cfg, &refs, &world.bank, &world.skills);
        let name = args.get("--name").map(str::to_owned).unwrap_or_else(|| {
            format!("{}-vs-{}", refs[0].name(), refs[1].name()).replace(':', "_")
        });
        let cmp = ab::compare_run(&name, &result).ok_or("need two arms")?;
        let md = report::ab_markdown(&cmp, &result);
        println!("{md}");
        let dir = PathBuf::from(args.get("--out-dir").unwrap_or("qa/sim/reports"));
        write(&dir.join(format!("{name}.md")), &md)?;
        let json = serde_json::json!({ "ab": cmp, "run": result });
        write(
            &dir.join(format!("{name}.json")),
            &serde_json::to_string_pretty(&json).map_err(|e| e.to_string())?,
        )
    }
}

fn main() -> ExitCode {
    match execute(std::env::args().skip(1).collect()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{e}");
            ExitCode::from(2)
        }
    }
}
