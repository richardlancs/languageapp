//! Property tests: reports computed from synthetic attempt histories are
//! checked number by number against an independent recomputation that works
//! day by day over raw rows (no shared helper code with the implementation).

use std::collections::BTreeSet;
use std::sync::Arc;

use clearspeak_domain::{
    CoachSource, GoalKind, IntelligibilityPoint, SkillId, UiLocale, WeeklyReport,
};
use clearspeak_llm::FakeProvider;
use clearspeak_reports::*;
use proptest::prelude::*;
use time::{Date, Duration, Month, OffsetDateTime, Time, UtcOffset};
use uuid::Uuid;

const POOL: [&str; 6] = [
    "phone:TH",
    "phone:R",
    "contrast:L-R",
    "phone:V",
    "stress:lexical",
    "rhythm:sentence",
];
const WEEK: i64 = 7 * 86_400;

fn skill(i: usize) -> SkillId {
    POOL[i].parse().unwrap()
}

fn secs() -> impl Strategy<Value = i64> {
    prop_oneof![
        8 => -WEEK..2 * WEEK,
        1 => prop_oneof![Just(0), Just(-1), Just(WEEK - 1), Just(WEEK), Just(-WEEK), Just(2 * WEEK - 1), Just(86_399), Just(86_400)],
    ]
}

#[derive(Debug, Clone)]
struct Case {
    off_h: i8,
    weeks: i64,
    attempts: Vec<(i64, u32, Vec<usize>)>,
    sessions: Vec<(u8, i64)>,
    convs: Vec<(i64, u32)>,
    mastery: Vec<(usize, i64, u8)>,
    intel: Vec<(i64, u8, u32)>,
    goal: Option<(u8, u32, usize)>,
}

fn case() -> impl Strategy<Value = Case> {
    (
        -12i8..=14,
        0i64..60,
        prop::collection::vec(
            (
                secs(),
                0u32..900_000,
                prop::collection::vec(0usize..6, 0..4),
            ),
            0..50,
        ),
        prop::collection::vec((0u8..6, secs()), 0..12),
        prop::collection::vec((secs(), 0u32..1_800_000), 0..5),
        prop::collection::vec((0usize..6, -2 * WEEK..2 * WEEK, 0u8..=100), 0..40),
        prop::collection::vec((-WEEK..2 * WEEK, 0u8..=100, 0u32..8), 0..30),
        prop::option::of((0u8..4, 1u32..200, 0usize..6)),
    )
        .prop_map(
            |(off_h, weeks, attempts, sessions, convs, mastery, intel, goal)| Case {
                off_h,
                weeks,
                attempts,
                sessions,
                convs,
                mastery,
                intel,
                goal,
            },
        )
}

fn week_start(c: &Case) -> OffsetDateTime {
    // 2026-11-23 is a Monday.
    let d = Date::from_calendar_date(2026, Month::November, 23).unwrap() + Duration::weeks(c.weeks);
    d.with_time(Time::MIDNIGHT)
        .assume_offset(UtcOffset::from_hms(c.off_h, 0, 0).unwrap())
}

fn spec(g: (u8, u32, usize)) -> GoalSpec {
    match g.0 {
        0 => GoalSpec {
            kind: GoalKind::PracticeMinutes,
            skill_id: None,
            target: g.1 as f32,
        },
        1 => GoalSpec {
            kind: GoalKind::ActiveDays,
            skill_id: None,
            target: (g.1 % 7 + 1) as f32,
        },
        2 => GoalSpec {
            kind: GoalKind::SkillMastery,
            skill_id: Some(skill(g.2)),
            target: (g.1 % 100 + 1) as f32 / 100.0,
        },
        _ => GoalSpec {
            kind: GoalKind::Intelligibility,
            skill_id: None,
            target: (g.1 % 100 + 1) as f32,
        },
    }
}

fn history(c: &Case, ws: OffsetDateTime) -> MemoryHistory {
    let at = |s: i64| ws + Duration::seconds(s);
    let day_of = |s: i64| {
        let d = (ws + Duration::seconds(s)).date();
        format!("{:04}-{:02}-{:02}", d.year(), d.month() as u8, d.day())
    };
    MemoryHistory {
        user_id: Uuid::nil(),
        attempts: c
            .attempts
            .iter()
            .map(|(s, d, k)| AttemptRow {
                at: at(*s),
                duration_ms: *d,
                skill_ids: k.iter().map(|i| skill(*i)).collect(),
            })
            .collect(),
        sessions: c
            .sessions
            .iter()
            .map(|(i, s)| (Uuid::from_u128(u128::from(*i)), at(*s)))
            .collect(),
        conversations: c
            .convs
            .iter()
            .map(|(s, d)| ConversationRow {
                ended_at: at(*s),
                duration_ms: *d,
            })
            .collect(),
        mastery: c
            .mastery
            .iter()
            .map(|(i, s, p)| MasteryPoint {
                skill_id: skill(*i),
                at: at(*s),
                p: f32::from(*p) / 100.0,
            })
            .collect(),
        intelligibility: c
            .intel
            .iter()
            .map(|(s, score, n)| IntelligibilityPoint {
                day: day_of(*s),
                score_0_100: *score,
                answers: *n,
                last_at: at(*s),
            })
            .collect(),
        goal: c.goal.map(spec),
    }
}

fn run(c: &Case) -> (WeeklyReport, MemoryHistory, OffsetDateTime) {
    let ws = week_start(c);
    let h = history(c, ws);
    let inputs = futures_lite(MemorySource(h.clone()).weekly_inputs(
        Uuid::nil(),
        ws,
        ws + Duration::days(8),
    ));
    (compute_weekly_report(&inputs.unwrap()), h, ws)
}

fn futures_lite<F: std::future::Future>(f: F) -> F::Output {
    tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap()
        .block_on(f)
}

/// Independent oracle. Works with day windows `[ws+i d, ws+(i+1) d)` and integer maths.
fn oracle_check(
    r: &WeeklyReport,
    h: &MemoryHistory,
    ws: OffsetDateTime,
) -> Result<(), TestCaseError> {
    let day = |n: i64| Duration::days(n);
    let win = |t: OffsetDateTime, i: i64| t >= ws + day(i) && t < ws + day(i + 1);

    let mut ms = 0u64;
    let mut n_attempts = 0u32;
    let mut active = [false; 7];
    for a in &h.attempts {
        for i in 0..7 {
            if win(a.at, i) {
                ms += u64::from(a.duration_ms);
                n_attempts += 1;
                active[i as usize] = true;
            }
        }
    }
    let mut n_conv = 0;
    for c in &h.conversations {
        for i in 0..7 {
            if win(c.ended_at, i) {
                ms += u64::from(c.duration_ms);
                n_conv += 1;
            }
        }
    }
    let mut ids = BTreeSet::new();
    for (id, t) in &h.sessions {
        if (0..7).any(|i| win(*t, i)) {
            ids.insert(*id);
        }
    }
    prop_assert_eq!(u64::from(r.practice_minutes), ms / 60_000);
    prop_assert_eq!(r.attempts, n_attempts);
    prop_assert_eq!(r.conversations, n_conv);
    prop_assert_eq!(r.sessions as usize, ids.len());
    prop_assert_eq!(
        usize::from(r.active_days),
        active.iter().filter(|a| **a).count()
    );
    prop_assert_eq!(r.week_start, ws);
    prop_assert_eq!(ws.weekday(), time::Weekday::Monday);

    // Streak with one day of grace, counted from raw rows before the week end.
    let act_before = |back: i64| -> bool {
        // back = 1 is the last day of the week.
        let lo = ws + Duration::days(7) - day(back);
        h.attempts.iter().any(|a| a.at >= lo && a.at < lo + day(1))
    };
    let start = if act_before(1) {
        1
    } else if act_before(2) {
        2
    } else {
        0
    };
    let mut streak = 0u32;
    if start > 0 {
        let mut b = start;
        while act_before(b) {
            streak += 1;
            b += 1;
        }
    }
    prop_assert_eq!(r.streak_days, streak);

    // Mastery snapshots.
    let latest = |id: &SkillId, before: OffsetDateTime| -> Option<u8> {
        let mut best: Option<(OffsetDateTime, u8)> = None;
        for m in h
            .mastery
            .iter()
            .filter(|m| &m.skill_id == id && m.at < before)
        {
            let p = (m.p * 100.0).round() as u8;
            if best.is_none_or(|(t, _)| m.at >= t) {
                best = Some((m.at, p));
            }
        }
        best.map(|b| b.1)
    };
    let end = ws + Duration::days(7);
    let mut cands: Vec<(i32, SkillId, Option<u8>, u8, u32)> = Vec::new();
    for i in 0..POOL.len() {
        let id = skill(i);
        let Some(p_end) = latest(&id, end) else {
            continue;
        };
        let p_start = latest(&id, ws);
        let attempts = h
            .attempts
            .iter()
            .filter(|a| (0..7).any(|d| win(a.at, d)) && a.skill_ids.contains(&id))
            .count() as u32;
        let gain = i32::from(p_end) - i32::from(p_start.unwrap_or(50));
        if attempts > 0 && gain >= 1 {
            cands.push((gain, id, p_start, p_end, attempts));
        }
    }
    cands.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
    cands.truncate(3);
    prop_assert_eq!(r.improved.len(), cands.len());
    for (d, c) in r.improved.iter().zip(&cands) {
        prop_assert_eq!(&d.skill_id, &c.1);
        prop_assert_eq!(d.p_start.map(pct), c.2.map(i32::from));
        prop_assert_eq!(pct(d.p_end), i32::from(c.3));
        prop_assert_eq!(d.attempts, c.4);
    }

    // Focus: not mastered (< 0.85), lowest first.
    let mut focus: Vec<(u8, SkillId)> = (0..POOL.len())
        .filter_map(|i| {
            latest(&skill(i), end)
                .filter(|p| *p < 85)
                .map(|p| (p, skill(i)))
        })
        .collect();
    focus.sort();
    let want: Vec<SkillId> = focus.into_iter().take(3).map(|f| f.1).collect();
    prop_assert_eq!(&r.focus_next, &want);

    // Intelligibility: points of this week by day string, answer-weighted mean.
    let days_of = |first: i64| -> Vec<String> {
        (0..7)
            .map(|i| {
                let d = (ws + day(first + i)).date();
                format!("{}-{:02}-{:02}", d.year(), d.month() as u8, d.day())
            })
            .collect()
    };
    let mean = |first: i64| -> Option<i64> {
        let ds = days_of(first);
        let (mut s, mut n) = (0i64, 0i64);
        for p in h.intelligibility.iter().filter(|p| ds.contains(&p.day)) {
            s += i64::from(p.score_0_100) * i64::from(p.answers);
            n += i64::from(p.answers);
        }
        (n > 0).then(|| (2 * s + n) / (2 * n))
    };
    let this_days = days_of(0);
    let want_pts = h
        .intelligibility
        .iter()
        .filter(|p| this_days.contains(&p.day))
        .count();
    prop_assert_eq!(r.intelligibility.len(), want_pts);
    prop_assert!(r.intelligibility.windows(2).all(|w| w[0].day <= w[1].day));
    let want_change = match (mean(0), mean(-7)) {
        (Some(a), Some(b)) => Some((a - b) as i16),
        _ => None,
    };
    prop_assert_eq!(r.intelligibility_change, want_change);

    // Goal progress.
    match (&h.goal, &r.goal) {
        (None, None) => {}
        (Some(g), Some(w)) => {
            let progress = match g.kind {
                GoalKind::PracticeMinutes => (ms / 60_000) as f32,
                GoalKind::ActiveDays => active.iter().filter(|a| **a).count() as f32,
                GoalKind::SkillMastery => {
                    latest(g.skill_id.as_ref().unwrap(), end).map_or(0.0, |p| f32::from(p) / 100.0)
                }
                GoalKind::Intelligibility => mean(0).map_or(0.0, |m| m as f32),
            };
            prop_assert_eq!(w.progress, progress);
            prop_assert_eq!(w.target, g.target);
            prop_assert_eq!(w.met, progress >= g.target);
        }
        _ => prop_assert!(false, "goal presence differs"),
    }

    // Next goal rule.
    let next = r.next_goal.as_ref().expect("always one");
    prop_assert_eq!(next.progress, 0.0);
    prop_assert!(!next.met);
    let act = active.iter().filter(|a| **a).count() as u32;
    if act < 3 {
        prop_assert_eq!(next.kind, GoalKind::ActiveDays);
        prop_assert_eq!(next.target, (act + 2).clamp(3, 7) as f32);
    } else if let Some(first) = r.focus_next.first() {
        prop_assert_eq!(next.kind, GoalKind::SkillMastery);
        prop_assert_eq!(next.skill_id.as_ref(), Some(first));
        let p = i32::from(latest(first, end).unwrap());
        let t = (p + 10 + 4) / 5 * 5;
        prop_assert_eq!(pct(next.target), t);
    } else {
        prop_assert_eq!(next.kind, GoalKind::PracticeMinutes);
        let m = (ms / 60_000) as u32;
        prop_assert_eq!(next.target, ((m * 11 / 10).max(10).div_ceil(5) * 5) as f32);
    }
    Ok(())
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 600, ..ProptestConfig::default() })]

    #[test]
    fn report_numbers_match_independent_recomputation(c in case()) {
        let (r, h, ws) = run(&c);
        oracle_check(&r, &h, ws)?;
    }

    #[test]
    fn template_narrative_only_uses_report_numbers(c in case()) {
        let (r, _, _) = run(&c);
        for l in UiLocale::ALL {
            let t = template_narrative(&r, l);
            prop_assert!(check_numbers(&r, &t).is_ok(), "ungrounded in {l}: {t}");
        }
    }

    #[test]
    fn email_renders_and_escapes(c in case()) {
        let (mut r, _, _) = run(&c);
        r.narrative = "<script>alert(1)</script> & \"q\"".into();
        let m = render_email(&r, UiLocale::En);
        prop_assert!(!m.html.contains("<script>"));
        prop_assert!(m.html.contains("&lt;script&gt;"));
        prop_assert!(m.text.contains(&r.practice_minutes.to_string()));
        prop_assert!(!m.subject.contains('\n'));
    }

    #[test]
    fn json_roundtrips(c in case()) {
        let (r, _, _) = run(&c);
        let back: WeeklyReport = serde_json::from_value(in_app_json(&r)).unwrap();
        prop_assert_eq!(back, r);
    }
}

fn some_report() -> WeeklyReport {
    let c = Case {
        off_h: 0,
        weeks: 0,
        attempts: vec![(3_600, 600_000, vec![0]), (90_000, 600_000, vec![0, 1])],
        sessions: vec![(1, 3_600)],
        convs: vec![],
        mastery: vec![(0, -100, 40), (0, 100_000, 55), (1, 100_000, 30)],
        intel: vec![(100, 60, 3), (-WEEK + 100, 50, 2)],
        goal: Some((0, 60, 0)),
    };
    run(&c).0
}

#[test]
fn llm_narrative_is_used_only_when_grounded() {
    let r = some_report();
    futures_lite(async {
        assert_eq!(r.practice_minutes, 20);
        let ok = LlmReportWriter::new(Arc::new(FakeProvider::with_reply(
            r#"{"message":"You practised 20 minutes. Keep going."}"#,
        )));
        let (t, s) = ok.write(&r, UiLocale::En).await;
        assert_eq!(s, CoachSource::Llm);
        assert!(t.contains("20 minutes"));

        for bad in [
            r#"{"message":"You practised 25 minutes."}"#,
            r#"{"message":"You practised ２０ minutes."}"#,
            r#"{"message":"See http://x.example"}"#,
            r#"{"message":""}"#,
            "not json",
        ] {
            let w = LlmReportWriter::new(Arc::new(FakeProvider::with_reply(bad)));
            let (t, s) = w.write(&r, UiLocale::En).await;
            assert_eq!(s, CoachSource::Template, "{bad}");
            assert!(check_numbers(&r, &t).is_ok());
        }
    });
}

#[tokio::test]
async fn generate_uses_fallback_and_stamps_week() {
    let c = Case {
        off_h: 8,
        weeks: 0,
        attempts: vec![(3_600, 120_000, vec![0])],
        sessions: vec![],
        convs: vec![],
        mastery: vec![],
        intel: vec![],
        goal: None,
    };
    let ws = week_start(&c);
    let src = MemorySource(history(&c, ws));
    let w = LlmReportWriter::new(Arc::new(FakeProvider::with_reply(
        r#"{"message":"99 minutes!"}"#,
    )));
    let r = generate_weekly_report(
        &src,
        &w,
        Uuid::nil(),
        ws,
        UiLocale::Ja,
        ws + Duration::days(7),
    )
    .await
    .unwrap();
    assert_eq!(r.week, "2026-W48");
    assert_eq!(r.narrative_source, CoachSource::Template);
    assert!(!r.narrative.is_empty());
    assert_eq!(in_app_json(&r)["week"], "2026-W48");
}

#[test]
fn email_only_with_consent() {
    let r = some_report();
    futures_lite(async {
        let s = RecordingSender::default();
        assert_eq!(
            deliver_weekly_email(&s, false, "a@example.com", &r, UiLocale::En)
                .await
                .unwrap(),
            Delivery::SkippedNoConsent
        );
        assert!(s.sent.lock().unwrap().is_empty());
        assert_eq!(
            deliver_weekly_email(&s, true, "a@example.com\nBcc: x@y", &r, UiLocale::En).await,
            Err(EmailError::InvalidRecipient)
        );
        assert_eq!(
            deliver_weekly_email(&s, true, "a@example.com", &r, UiLocale::Ko)
                .await
                .unwrap(),
            Delivery::Sent
        );
        let sent = s.sent.lock().unwrap();
        assert_eq!(sent.len(), 1);
        assert!(sent[0].1.html.contains("lang=\"ko\""));
        assert!(sent[0].1.subject.contains("2026-W48"));
    });
}

#[test]
fn locales_have_identical_keys_and_en_is_complete() {
    let en = locale_keys(UiLocale::En);
    assert!(!en.is_empty());
    for l in UiLocale::ALL {
        assert_eq!(locale_keys(l), en, "{l}");
    }
    for k in &en {
        assert!(!locale_text(UiLocale::En, k).is_empty(), "en {k}");
        // Untranslated locales fall back to English.
        assert_eq!(locale_text(UiLocale::Vi, k).is_empty(), false);
    }
}

#[tokio::test]
async fn goal_set_progress_achieved() {
    let svc = GoalService::new(MemoryGoalStore::default());
    let u = Uuid::nil();
    let bad = GoalSpec {
        kind: GoalKind::ActiveDays,
        skill_id: None,
        target: 9.0,
    };
    assert_eq!(
        svc.set(u, "2026-W48", bad).await.unwrap_err(),
        GoalError::TargetOutOfRange
    );
    let mismatch = GoalSpec {
        kind: GoalKind::SkillMastery,
        skill_id: None,
        target: 0.7,
    };
    assert_eq!(
        svc.set(u, "2026-W48", mismatch).await.unwrap_err(),
        GoalError::SkillMismatch
    );
    svc.set(
        u,
        "2026-W48",
        GoalSpec {
            kind: GoalKind::PracticeMinutes,
            skill_id: None,
            target: 30.0,
        },
    )
    .await
    .unwrap();
    let now = OffsetDateTime::UNIX_EPOCH;
    let m = WeekMetrics {
        practice_minutes: 12,
        ..WeekMetrics::default()
    };
    let g = svc
        .progress(u, "2026-W48", &m, &[], now)
        .await
        .unwrap()
        .unwrap();
    assert!(!g.met);
    assert!(!svc.achieved(u, "2026-W48").await.unwrap());
    let m = WeekMetrics {
        practice_minutes: 30,
        ..m
    };
    assert!(
        svc.progress(u, "2026-W48", &m, &[], now)
            .await
            .unwrap()
            .unwrap()
            .met
    );
    assert!(svc.achieved(u, "2026-W48").await.unwrap());
    assert!(
        svc.progress(u, "2026-W49", &m, &[], now)
            .await
            .unwrap()
            .is_none()
    );
}
