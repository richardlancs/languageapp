//! Integration tests for the simulation harness. They use the built-in baseline
//! policies, so they pass whether the engine is a stub or real.

use std::path::{Path, PathBuf};
use std::process::Command;

use clearspeak_domain::{ItemChoice, LearnerState, SessionPlan};
use clearspeak_engine::EngineConfig;
use clearspeak_engine::bank::ItemBank;
use clearspeak_engine::skills::SkillTable;
use clearspeak_sim::content::{World, tiny_world};
use clearspeak_sim::{
    EnginePolicy, FixedCurriculumPolicy, Policy, RandomPolicy, SimConfig, ab, default_curriculum,
    generate_learners, report, run,
};

/// A learner who never practices: only forgetting happens.
struct NullPolicy;

impl Policy for NullPolicy {
    fn name(&self) -> &str {
        "null"
    }
    fn next_item(
        &self,
        _: &LearnerState,
        _: &SessionPlan,
        _: &ItemBank,
        _: &SkillTable,
    ) -> Option<ItemChoice> {
        None
    }
}

fn small(seed: u64) -> SimConfig {
    SimConfig {
        seed,
        learners: 30,
        days: 10,
        bootstrap_resamples: 300,
        ..SimConfig::default()
    }
}

fn real_world() -> World {
    World::load(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../content"))
        .expect("content loads")
}

fn baselines(w: &World, seed: u64) -> (RandomPolicy, FixedCurriculumPolicy) {
    (
        RandomPolicy { seed },
        FixedCurriculumPolicy {
            order: default_curriculum(&w.skills),
        },
    )
}

#[test]
fn loads_real_content() {
    let w = real_world();
    assert!(w.skills.len() >= 80, "{}", w.skills.len());
    assert!(w.bank.len() >= 3000, "bank has {} items", w.bank.len());
    assert_eq!(w.l1_codes(), ["hi", "ja", "ko", "vi", "yue", "zh"]);
    let lr = "contrast:L-R".parse().unwrap();
    assert!(
        w.skills.prior(&lr, Some("ja")) < 0.5,
        "ja L/R should be a weak prior"
    );
}

#[test]
fn same_seed_gives_identical_reports_and_other_seed_differs() {
    let w = real_world();
    let (r, f) = baselines(&w, 7);
    let a = run(&small(7), &[&r, &f], &w.bank, &w.skills);
    let b = run(&small(7), &[&r, &f], &w.bank, &w.skills);
    assert_eq!(
        serde_json::to_string(&a).unwrap(),
        serde_json::to_string(&b).unwrap()
    );
    let (r2, f2) = baselines(&w, 8);
    let c = run(&small(8), &[&r2, &f2], &w.bank, &w.skills);
    assert_ne!(
        a.arms[0].mean_true_ability_gain,
        c.arms[0].mean_true_ability_gain
    );
}

#[test]
fn learners_follow_the_l1_mix_and_are_paired_across_arms() {
    let w = real_world();
    let mut cfg = small(3);
    cfg.l1_mix = [("ja".to_owned(), 1.0)].into_iter().collect();
    let ls = generate_learners(&cfg, &w.skills);
    assert_eq!(ls.len(), 30);
    assert!(ls.iter().all(|l| l.l1 == "ja"));
    assert!(
        ls.iter()
            .all(|l| l.true_ability.values().all(|a| (0.0..=1.0).contains(a)))
    );
    assert!(
        ls.iter()
            .all(|l| l.learning_rate > 0.0 && l.forgetting_rate > 0.0)
    );

    let (r, f) = baselines(&w, 3);
    let rep = run(&cfg, &[&r, &f], &w.bank, &w.skills);
    let l1s = |i: usize| -> Vec<&str> {
        rep.arms[i]
            .per_learner
            .iter()
            .map(|o| o.l1.as_str())
            .collect()
    };
    assert_eq!(l1s(0), l1s(1));
    // Mixed profile: a weak ja skill (L/R) starts lower than for vi on average.
    let mut mixed = small(3);
    mixed.learners = 300;
    let all = generate_learners(&mixed, &w.skills);
    let lr = "contrast:L-R".parse().unwrap();
    let avg = |l1: &str| {
        let v: Vec<f32> = all
            .iter()
            .filter(|l| l.l1 == l1)
            .map(|l| l.true_ability[&lr])
            .collect();
        v.iter().sum::<f32>() / v.len() as f32
    };
    assert!(
        avg("ja") < avg("vi") - 0.05,
        "ja {} vi {}",
        avg("ja"),
        avg("vi")
    );
}

#[test]
fn metrics_are_sane_and_attempts_respect_the_time_budget() {
    let w = real_world();
    let (r, f) = baselines(&w, 5);
    let cfg = small(5);
    let rep = run(&cfg, &[&r, &f], &w.bank, &w.skills);
    let per_day = cfg.minutes_per_day * 60 / cfg.seconds_per_attempt;
    for arm in &rep.arms {
        assert_eq!(arm.learners, 30);
        for o in &arm.per_learner {
            assert!(o.attempts <= per_day * cfg.days, "{}", o.attempts);
            assert!(o.attempts >= per_day * (cfg.days / 3), "{}", o.attempts);
            assert!((0.0..=1.0).contains(&o.success_rate));
            assert!((0.0..=1.0).contains(&o.band_adherence));
            assert!(o.max_daily_reviews <= per_day);
            assert!(o.over_budget_days <= cfg.days);
            assert!(o.decay_loss >= 0.0);
        }
        assert!((0.0..=1.0).contains(&arm.success_rate));
        let [lo, hi] = arm.true_gain_ci95;
        assert!(lo <= arm.mean_true_ability_gain && arm.mean_true_ability_gain <= hi);
        assert!(arm.placement_items_to_converge.is_none());
    }
    // Practice helps: both baselines gain; a learner who never practices does not.
    assert!(rep.arms[0].mean_true_ability_gain > 0.02);
    assert!(rep.arms[1].mean_true_ability_gain > 0.0);
    let idle = run(&cfg, &[&NullPolicy], &w.bank, &w.skills);
    assert_eq!(idle.arms[0].per_learner[0].attempts, 0);
    assert!(idle.arms[0].mean_true_ability_gain.abs() < 1e-6);
}

#[test]
fn fixed_curriculum_does_not_review_but_random_does() {
    let w = real_world();
    let (r, f) = baselines(&w, 11);
    let rep = run(&small(11), &[&r, &f], &w.bank, &w.skills);
    assert!(rep.arms[0].mean_daily_reviews > rep.arms[1].mean_daily_reviews);
    // The curriculum never returns to a finished skill, so it leaves more skills overdue.
    assert!(rep.arms[1].mean_overdue_skills > 0.0);
}

#[test]
fn engine_arm_runs_through_the_frozen_api_with_placement() {
    let w = tiny_world();
    let engine = EnginePolicy {
        label: "engine".into(),
        config: EngineConfig::default(),
    };
    let r = RandomPolicy { seed: 1 };
    let mut cfg = small(1);
    cfg.learners = 8;
    cfg.days = 4;
    let rep = run(&cfg, &[&engine, &r], &w.bank, &w.skills);
    assert_eq!(rep.arms[0].policy, "engine");
    let items = rep.arms[0]
        .placement_items_to_converge
        .expect("placement ran");
    assert!((1.0..=200.0).contains(&items), "{items}");
    assert!(
        rep.arms[0]
            .per_learner
            .iter()
            .all(|o| o.placement_items.is_some())
    );
    assert!(rep.arms[1].placement_items_to_converge.is_none());
    let mut no_placement = cfg.clone();
    no_placement.placement = false;
    let rep = run(&no_placement, &[&engine], &w.bank, &w.skills);
    assert!(rep.arms[0].placement_items_to_converge.is_none());
}

#[test]
fn ab_detects_a_real_difference_and_no_difference_for_identical_arms() {
    let w = real_world();
    let r = RandomPolicy { seed: 2 };
    let cfg = small(2);
    let rep = run(&cfg, &[&NullPolicy, &r, &r], &w.bank, &w.skills);

    // null (A) vs random (B): B gains more.
    let ab1 = ab::compare("null-vs-random", &rep.arms[0], &rep.arms[1], 500, 1);
    let primary = &ab1.metrics[0];
    assert_eq!(primary.metric, "true_ability_gain");
    assert!(primary.significant && primary.diff > 0.0, "{primary:?}");
    assert_eq!(primary.verdict, "B better");
    assert!(primary.ci_lo > 0.0);

    // Same policy twice: zero difference, nothing significant.
    let ab2 = ab::compare("same", &rep.arms[1], &rep.arms[2], 500, 1);
    for m in &ab2.metrics {
        assert_eq!(m.diff, 0.0, "{m:?}");
        assert!(!m.significant);
        assert_eq!(m.verdict, "no clear difference");
    }

    // Lower-is-better metrics flip the verdict direction (null leaves fewer reviews).
    let reviews = ab1
        .metrics
        .iter()
        .find(|m| m.metric == "reviews_per_day")
        .unwrap();
    assert!(
        reviews.diff > 0.0 && reviews.verdict == "A better",
        "{reviews:?}"
    );

    let md = report::ab_markdown(&ab1, &rep);
    assert!(md.contains("# A/B report: null-vs-random") && md.contains("B better"));
    let md = report::run_markdown("t", &rep);
    assert!(md.contains("| random |"));
}

#[test]
fn compare_run_needs_two_arms() {
    let w = tiny_world();
    let r = RandomPolicy { seed: 1 };
    let mut cfg = small(1);
    cfg.learners = 3;
    cfg.days = 2;
    let rep = run(&cfg, &[&r], &w.bank, &w.skills);
    assert!(ab::compare_run("x", &rep).is_none());
}

fn bin() -> Command {
    Command::new(env!("CARGO_BIN_EXE_clearspeak-sim"))
}

fn scratch(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("cs-sim-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

#[test]
fn cli_run_and_ab_write_reports() {
    let dir = scratch("cli");
    let cfg = dir.join("cfg.yaml");
    std::fs::write(
        &cfg,
        "seed: 9\nlearners: 6\ndays: 3\nbootstrap_resamples: 100\n",
    )
    .unwrap();

    let out = dir.join("run.json");
    let o = bin()
        .args([
            "run",
            "--config",
            cfg.to_str().unwrap(),
            "--policies",
            "random,fixed",
            "--out",
            out.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    let rep: clearspeak_sim::SimReport =
        serde_json::from_str(&std::fs::read_to_string(&out).unwrap()).unwrap();
    assert_eq!(rep.arms.len(), 2);
    assert_eq!(rep.config.seed, 9);

    let reports = dir.join("reports");
    let o = bin()
        .args([
            "ab",
            "--config",
            cfg.to_str().unwrap(),
            "--a",
            "random",
            "--b",
            "fixed",
            "--name",
            "t1",
            "--out-dir",
            reports.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    let md = std::fs::read_to_string(reports.join("t1.md")).unwrap();
    assert!(md.contains("A/B report: t1"));
    assert!(reports.join("t1.json").exists());

    // Engine config from YAML (partial file, rest defaults).
    let eng = dir.join("eng.yaml");
    std::fs::write(&eng, "selector:\n  success_low: 0.6\n").unwrap();
    let spec = format!("engine:{}", eng.display());
    let o = bin()
        .args([
            "run",
            "--config",
            cfg.to_str().unwrap(),
            "--policies",
            &spec,
        ])
        .output()
        .unwrap();
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    assert!(String::from_utf8_lossy(&o.stdout).contains("engine:eng"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn cli_rejects_bad_input() {
    let o = bin().args(["run", "--policies", "bogus"]).output().unwrap();
    assert_eq!(o.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&o.stderr).contains("unknown policy"));
    let o = bin().output().unwrap();
    assert_eq!(o.status.code(), Some(2));
    let o = bin().args(["ab", "--a", "random"]).output().unwrap();
    assert_eq!(o.status.code(), Some(2));
}

#[test]
fn fixed_curriculum_repeats_instead_of_running_out() {
    let w = real_world();
    let (_, f) = baselines(&w, 1);
    let mut cfg = small(1);
    cfg.learners = 6;
    cfg.days = 40;
    cfg.skip_day_prob = 0.0;
    let rep = run(&cfg, &[&f], &w.bank, &w.skills);
    let per_day = cfg.minutes_per_day * 60 / cfg.seconds_per_attempt;
    assert!(
        rep.arms[0]
            .per_learner
            .iter()
            .all(|o| o.attempts == per_day * 40),
        "{:?}",
        rep.arms[0]
            .per_learner
            .iter()
            .map(|o| o.attempts)
            .collect::<Vec<_>>()
    );
}

/// Phase 5A: with a strong-accent learner, the strict scorer (phone levels) keeps
/// weak sounds from graduating; the pre-5A scorer calls the accent correct.
#[test]
fn strong_accent_learners_keep_weak_sounds_in_rotation() {
    let w = real_world();
    let engine = EnginePolicy {
        label: "engine".into(),
        config: EngineConfig::default(),
    };
    let arm = |phone_levels: bool| {
        let cfg = SimConfig {
            seed: 7,
            learners: 40,
            days: 20,
            bootstrap_resamples: 50,
            accent_share: 0.7,
            phone_levels,
            ..SimConfig::default()
        };
        run(&cfg, &[&engine], &w.bank, &w.skills).arms.remove(0)
    };
    let (before, after) = (arm(false), arm(true));
    println!(
        "5A sim: p {:.3} -> {:.3}; graduated {:.3} (old rule, pre-5A scorer) -> {:.3} (native rule, strict scorer)",
        before.mean_focus_p,
        after.mean_focus_p,
        before.mean_focus_graduated_old_rule,
        after.mean_focus_graduated_native_rule
    );
    assert!(after.mean_focus_p < before.mean_focus_p);
    assert!(after.mean_focus_graduated_native_rule <= before.mean_focus_graduated_old_rule);
    // Without an accent the levels do not collapse mastery.
    assert!(before.mean_focus_p > 0.2 && after.mean_focus_p > 0.2);
}
