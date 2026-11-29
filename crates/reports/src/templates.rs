//! Per-locale text from `content/reports/locales/*.json`. `en` is complete;
//! other locales carry the same keys and an empty value falls back to `en`.

use std::collections::HashMap;
use std::sync::OnceLock;

use clearspeak_domain::{GoalKind, SkillId, UiLocale, WeeklyGoal, WeeklyReport};

use crate::pct;

const FILES: [(UiLocale, &str); 7] = [
    (
        UiLocale::En,
        include_str!("../../../content/reports/locales/en.json"),
    ),
    (
        UiLocale::ZhHans,
        include_str!("../../../content/reports/locales/zh-Hans.json"),
    ),
    (
        UiLocale::ZhHant,
        include_str!("../../../content/reports/locales/zh-Hant.json"),
    ),
    (
        UiLocale::Ja,
        include_str!("../../../content/reports/locales/ja.json"),
    ),
    (
        UiLocale::Ko,
        include_str!("../../../content/reports/locales/ko.json"),
    ),
    (
        UiLocale::Vi,
        include_str!("../../../content/reports/locales/vi.json"),
    ),
    (
        UiLocale::Hi,
        include_str!("../../../content/reports/locales/hi.json"),
    ),
];

type Table = HashMap<String, String>;

fn tables() -> &'static Vec<(UiLocale, Table)> {
    static T: OnceLock<Vec<(UiLocale, Table)>> = OnceLock::new();
    T.get_or_init(|| {
        FILES
            .iter()
            .map(|(l, s)| {
                (
                    *l,
                    serde_json::from_str(s).expect("locale file is valid JSON"),
                )
            })
            .collect()
    })
}

/// Keys of a locale file (all locales must have the same set).
pub fn keys(locale: UiLocale) -> Vec<String> {
    let mut k: Vec<String> = tables()
        .iter()
        .find(|(l, _)| *l == locale)
        .map(|(_, t)| t.keys().cloned().collect())
        .unwrap_or_default();
    k.sort();
    k
}

/// Text for `key` in `locale`, falling back to English when empty or missing.
pub fn text(locale: UiLocale, key: &str) -> String {
    let find = |l: UiLocale| {
        tables()
            .iter()
            .find(|(x, _)| *x == l)
            .and_then(|(_, t)| t.get(key))
            .filter(|v| !v.is_empty())
            .cloned()
    };
    find(locale)
        .or_else(|| find(UiLocale::En))
        .unwrap_or_default()
}

/// Replace `{name}` placeholders.
pub fn fill(template: &str, vars: &[(&str, &str)]) -> String {
    let mut out = template.to_owned();
    for (k, v) in vars {
        out = out.replace(&format!("{{{k}}}"), v);
    }
    out
}

/// Readable skill name (digits removed so labels never add a number).
pub fn skill_label(id: &SkillId) -> String {
    let raw = match id {
        SkillId::Phone { phone, context } => {
            let base = format!("/{}/", clearspeak_llm::ipa(*phone));
            match context {
                Some(c) => format!("{base} ({})", c.replace('_', " ")),
                None => base,
            }
        }
        SkillId::Contrast { a, b } => {
            format!(
                "/{}/ vs /{}/",
                clearspeak_llm::ipa(*a),
                clearspeak_llm::ipa(*b)
            )
        }
        SkillId::Stress(n) => format!("stress ({})", n.replace('_', " ")),
        SkillId::Rhythm(n) => format!("rhythm ({})", n.replace('_', " ")),
    };
    raw.chars().filter(|c| !c.is_ascii_digit()).collect()
}

fn int(x: f32) -> String {
    format!("{}", f64::from(x).round() as i64)
}

/// `progress` or `target` of a goal as shown to the learner.
pub fn goal_value(g: &WeeklyGoal, v: f32) -> String {
    match g.kind {
        GoalKind::SkillMastery => format!("{}%", pct(v)),
        _ => int(v),
    }
}

/// A goal as a phrase ("practice 60 minutes").
pub fn goal_text(g: &WeeklyGoal, locale: UiLocale) -> String {
    let (key, n) = match g.kind {
        GoalKind::PracticeMinutes => ("g_practice_minutes", int(g.target)),
        GoalKind::ActiveDays => ("g_active_days", int(g.target)),
        GoalKind::SkillMastery => ("g_skill_mastery", pct(g.target).to_string()),
        GoalKind::Intelligibility => ("g_intelligibility", int(g.target)),
    };
    let skill = g.skill_id.as_ref().map(skill_label).unwrap_or_default();
    fill(&text(locale, key), &[("n", &n), ("skill", &skill)])
}

/// Rule-based narrative; every number in it comes from the report.
pub fn template_narrative(r: &WeeklyReport, locale: UiLocale) -> String {
    let mut parts: Vec<String> = Vec::new();
    if r.practice_minutes == 0 && r.attempts == 0 {
        parts.push(text(locale, "n_intro_none"));
    } else {
        parts.push(fill(
            &text(locale, "n_intro"),
            &[
                ("minutes", &r.practice_minutes.to_string()),
                ("days", &r.active_days.to_string()),
            ],
        ));
    }
    for d in r.improved.iter().take(2) {
        let skill = skill_label(&d.skill_id);
        let to = pct(d.p_end).to_string();
        parts.push(match d.p_start {
            Some(s) => fill(
                &text(locale, "n_improved"),
                &[
                    ("skill", &skill),
                    ("from", &pct(s).to_string()),
                    ("to", &to),
                ],
            ),
            None => fill(
                &text(locale, "n_improved_new"),
                &[("skill", &skill), ("to", &to)],
            ),
        });
    }
    if let Some(c) = r.intelligibility_change {
        let key = match c {
            1.. => "n_trend_up",
            0 => "n_trend_flat",
            _ => "n_trend_down",
        };
        parts.push(fill(
            &text(locale, key),
            &[("n", &c.unsigned_abs().to_string())],
        ));
    }
    if let Some(g) = &r.goal {
        let goal = goal_text(g, locale);
        parts.push(if g.met {
            fill(&text(locale, "n_goal_met"), &[("goal", &goal)])
        } else {
            fill(
                &text(locale, "n_goal_open"),
                &[("goal", &goal), ("progress", &goal_value(g, g.progress))],
            )
        });
    }
    if !r.focus_next.is_empty() {
        let skills: Vec<String> = r.focus_next.iter().map(skill_label).collect();
        parts.push(fill(
            &text(locale, "n_focus"),
            &[("skills", &skills.join(", "))],
        ));
    }
    if let Some(g) = &r.next_goal {
        parts.push(fill(
            &text(locale, "n_next_goal"),
            &[("goal", &goal_text(g, locale))],
        ));
    }
    parts.join(" ")
}
