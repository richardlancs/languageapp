//! Courses, lessons and practice words (API 1.4): `GET /v1/courses`,
//! `GET /v1/courses/{course_id}`, `POST /v1/lessons/{lesson_id}/start`,
//! `GET /v1/me/practice-words`, and the lesson part of `POST /v1/sessions/{id}/end`.
//!
//! Authored courses come from [`CoreConfig::courses`](crate::CoreConfig) (content
//! loader); "For you" is generated per learner. A lesson runs as an ordinary session
//! whose `SessionPlan.lesson` holds the planned queue (see `sessions.rs`).
//!
//! **Lesson rules.** The first lesson of a course is available; lesson `n + 1` unlocks
//! when lesson `n` is completed. A lesson is **completed** when its session ends with
//! every planned item served and answered (scored or skipped) and at least one item
//! scored. Completed lessons can be replayed (the best score is kept). For you runs in
//! rounds of [`FOR_YOU_ROUND`]: the next lesson (`completed + 1`) is always available.

use std::collections::{BTreeMap, HashMap};
use std::str::FromStr;

use clearspeak_domain::{
    CourseKind, Item, LearnerState, LessonOutcome, LessonPlan, LessonStatus, Phoneme,
    PracticeReason, SessionKind, SessionLesson, SessionPlan, SessionStatus, SkillId, StreakChange,
};
use clearspeak_engine::bank::ItemBank;
use clearspeak_engine::courses::{
    CourseDef, FOR_YOU, FOR_YOU_ITEMS, FOR_YOU_MINUTES, FOR_YOU_ROUND, FOR_YOU_SKILLS,
    for_you_number, review_slots, valid_id,
};
use clearspeak_engine::weakness::{self, AttemptObs, WordWeakness};
use clearspeak_store::repo;
use clearspeak_store::repo::lessons::LessonProgressRow;
use clearspeak_store::repo::sessions::NewSession;
use serde::Serialize;
use time::OffsetDateTime;
use uuid::Uuid;

use crate::Core;
use crate::error::{CoreError, CoreResult, ErrorCode};
use crate::progress::{practice_days, streak};
use crate::security::sha256;
use crate::sessions::SessionView;

/// Most attempts read for practice words (newest first, last 180 days).
const HISTORY_LIMIT: i64 = 2000;
/// i18n key of every For you lesson title (takes `{n}`).
const FOR_YOU_LESSON_KEY: &str = "course.for_you.lesson.title";

/// `CourseSummary`.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct CourseSummaryView {
    /// ID.
    pub id: String,
    /// i18n key.
    pub title_key: String,
    /// i18n key.
    pub description_key: String,
    /// Kind.
    pub kind: CourseKind,
    /// Skills.
    pub skills: Vec<SkillId>,
    /// Lessons shown.
    pub lesson_count: u16,
    /// Completed among them.
    pub lessons_completed: u16,
    /// Lesson to start next.
    pub next_lesson_id: Option<String>,
    /// `lessons_completed / lesson_count`.
    pub progress_0_1: f32,
    /// Reserved; false.
    pub locked: bool,
    /// Exactly one course is recommended.
    pub recommended: bool,
    /// Sum of the lessons' estimates.
    pub estimated_minutes: u32,
    /// Not started, in progress or completed.
    pub status: CourseStatus,
    /// Latest lesson start or finish in this course.
    #[serde(with = "time::serde::rfc3339::option")]
    pub last_activity_at: Option<OffsetDateTime>,
}

/// `CourseStatus`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CourseStatus {
    /// No lesson started.
    NotStarted,
    /// Some lesson started, not all completed.
    InProgress,
    /// Every lesson completed (never For you).
    Completed,
}

/// `Lesson`.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct LessonView {
    /// ID.
    pub id: String,
    /// Course.
    pub course_id: String,
    /// i18n key.
    pub title_key: String,
    /// 1-based.
    pub order: u16,
    /// Planned items.
    pub item_count: u16,
    /// Estimate.
    pub estimated_minutes: u8,
    /// Skills.
    pub skills: Vec<SkillId>,
    /// State.
    pub status: LessonStatus,
    /// Best score.
    pub best_score_0_100: Option<u8>,
    /// First completion.
    #[serde(with = "time::serde::rfc3339::option")]
    pub completed_at: Option<OffsetDateTime>,
}

/// `CourseDetail`.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct CourseDetailView {
    /// The summary fields.
    #[serde(flatten)]
    pub summary: CourseSummaryView,
    /// Lessons in order.
    pub lessons: Vec<LessonView>,
}

/// `CourseList`.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct CourseListView {
    /// Authored courses in content order, For you last.
    pub courses: Vec<CourseSummaryView>,
}

/// `PracticeWord`.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PracticeWordView {
    /// Item text.
    pub word: String,
    /// Item.
    pub item_id: Uuid,
    /// Content ID.
    pub content_id: String,
    /// Kind.
    pub kind: clearspeak_domain::ItemKind,
    /// Weakness.
    pub weakness_0_1: f32,
    /// Main reason.
    pub reason: PracticeReason,
    /// All reasons.
    pub reasons: Vec<PracticeReason>,
    /// Latest attempt.
    #[serde(with = "time::serde::rfc3339::option")]
    pub last_practiced_at: Option<OffsetDateTime>,
    /// Weakest phones first.
    pub weak_phones: Vec<Phoneme>,
    /// Scored attempts.
    pub attempts: u32,
}

/// `PracticeWordList`.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PracticeWordList {
    /// Words, weakest first.
    pub words: Vec<PracticeWordView>,
}

impl From<&WordWeakness> for PracticeWordView {
    fn from(w: &WordWeakness) -> Self {
        PracticeWordView {
            word: w.text.clone(),
            item_id: w.item_id,
            content_id: w.content_id.clone(),
            kind: w.kind,
            weakness_0_1: round3(w.weakness),
            reason: w
                .reasons
                .first()
                .copied()
                .unwrap_or(PracticeReason::WeakPhones),
            reasons: w.reasons.clone(),
            last_practiced_at: w.last_practiced_at,
            weak_phones: w.weak_phones.clone(),
            attempts: w.attempts,
        }
    }
}

fn round3(x: f32) -> f32 {
    if x.is_finite() {
        ((x * 1000.0).round() / 1000.0).clamp(0.0, 1.0)
    } else {
        0.0
    }
}

fn u16_of(n: usize) -> u16 {
    u16::try_from(n).unwrap_or(u16::MAX)
}

fn not_found(what: &str) -> CoreError {
    CoreError::with_detail(ErrorCode::NotFound, format!("No such {what}."))
}

/// One lesson's derived state.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct LessonState {
    pub id: String,
    pub order: u16,
    pub status: LessonStatus,
    pub best: Option<u8>,
    pub completed_at: Option<OffsetDateTime>,
}

fn best_of(r: Option<&&LessonProgressRow>) -> Option<u8> {
    r.and_then(|r| r.best_score)
        .and_then(|b| u8::try_from(b.clamp(0, 100)).ok())
}

/// Status of each authored lesson from the learner's rows.
pub(crate) fn authored_states(
    course: &CourseDef,
    rows: &HashMap<&str, &LessonProgressRow>,
) -> Vec<LessonState> {
    let mut out: Vec<LessonState> = Vec::with_capacity(course.lessons.len());
    for (i, l) in course.lessons.iter().enumerate() {
        let r = rows.get(l.id.as_str());
        let prev_done = i == 0 || out[i - 1].status == LessonStatus::Completed;
        let status = match r.map(|r| r.status.as_str()) {
            Some("completed") => LessonStatus::Completed,
            Some(_) => LessonStatus::InProgress,
            None if prev_done => LessonStatus::Available,
            None => LessonStatus::Locked,
        };
        out.push(LessonState {
            id: l.id.clone(),
            order: u16_of(i + 1),
            status,
            best: best_of(r),
            completed_at: r.and_then(|r| r.completed_at),
        });
    }
    out
}

/// Completed For you lessons.
pub(crate) fn for_you_done(rows: &[LessonProgressRow]) -> u32 {
    let n = rows
        .iter()
        .filter(|r| r.course_id == FOR_YOU && r.status == "completed")
        .count();
    u32::try_from(n).unwrap_or(u32::MAX)
}

/// The current For you round: completed lessons, the next one (available or in
/// progress), the rest locked.
pub(crate) fn for_you_states(
    rows: &HashMap<&str, &LessonProgressRow>,
    done: u32,
) -> Vec<LessonState> {
    let start = done / FOR_YOU_ROUND * FOR_YOU_ROUND;
    (1..=FOR_YOU_ROUND)
        .map(|k| {
            let n = start + k;
            let id = format!("{FOR_YOU}-{n}");
            let r = rows.get(id.as_str());
            let status = if r.is_some_and(|r| r.status == "completed") {
                LessonStatus::Completed
            } else if n == done + 1 {
                if r.is_some() {
                    LessonStatus::InProgress
                } else {
                    LessonStatus::Available
                }
            } else {
                LessonStatus::Locked
            };
            LessonState {
                best: best_of(r),
                completed_at: r.and_then(|r| r.completed_at),
                id,
                order: u16_of(usize::try_from(k).unwrap_or(0)),
                status,
            }
        })
        .collect()
}

/// `(completed, next lesson, progress)` of a list of lesson states.
pub(crate) fn tally(states: &[LessonState]) -> (u16, Option<String>, f32) {
    let done = states
        .iter()
        .filter(|s| s.status == LessonStatus::Completed)
        .count();
    let next = states
        .iter()
        .find(|s| s.status == LessonStatus::InProgress)
        .or_else(|| states.iter().find(|s| s.status == LessonStatus::Available))
        .map(|s| s.id.clone());
    let progress = if states.is_empty() {
        0.0
    } else {
        round3(done as f32 / states.len() as f32)
    };
    (u16_of(done), next, progress)
}

/// The first authored course after `course_id` in catalog order (wrapping around)
/// that the learner has not completed.
pub(crate) fn next_course(
    catalog: &clearspeak_engine::courses::CourseCatalog,
    course_id: &str,
    rows: &[LessonProgressRow],
) -> Option<String> {
    let map: HashMap<&str, &LessonProgressRow> =
        rows.iter().map(|r| (r.lesson_id.as_str(), r)).collect();
    let all = catalog.courses();
    let i = all.iter().position(|c| c.id == course_id)?;
    all[i + 1..]
        .iter()
        .chain(&all[..i])
        .find(|c| {
            let (done, _, _) = tally(&authored_states(c, &map));
            usize::from(done) < c.lessons.len()
        })
        .map(|c| c.id.clone())
}

/// Everything the course endpoints need, loaded once.
struct Ctx {
    rows: Vec<LessonProgressRow>,
    /// Onboarding goal slugs from the profile (`healthcare`, `work_meetings`, ...).
    goals: Vec<String>,
    state: LearnerState,
    bank: std::sync::Arc<ItemBank>,
    audio: std::sync::Arc<std::collections::HashSet<Uuid>>,
}

impl Ctx {
    /// Lessons only serve items with reference audio. A database with no reference
    /// audio at all (seeded without the TTS manifest) serves every item instead.
    fn playable(&self, item: &Item) -> bool {
        self.audio.is_empty() || self.audio.contains(&item.id)
    }

    /// `(status, latest activity)` of a course from the learner's rows.
    fn activity(&self, course_id: &str, all_done: bool) -> (CourseStatus, Option<OffsetDateTime>) {
        let mine: Vec<&LessonProgressRow> = self
            .rows
            .iter()
            .filter(|r| r.course_id == course_id)
            .collect();
        let last = mine.iter().map(|r| r.updated_at).max();
        let status = if mine.is_empty() {
            CourseStatus::NotStarted
        } else if all_done && course_id != FOR_YOU {
            CourseStatus::Completed
        } else {
            CourseStatus::InProgress
        };
        (status, last)
    }

    fn by_lesson(&self) -> HashMap<&str, &LessonProgressRow> {
        self.rows
            .iter()
            .map(|r| (r.lesson_id.as_str(), r))
            .collect()
    }
}

fn has_history(state: &LearnerState) -> bool {
    state.skills.values().any(|m| m.attempts > 0)
}

/// The authored course to recommend for a learner's goals: the first course written for one of
/// the goals that is not finished, as long as the learner either has no practice history yet or has
/// already started that course. `None` when no course matches (or all matching ones are done).
pub(crate) fn goal_course<'a>(
    catalog: &'a clearspeak_engine::courses::CourseCatalog,
    goals: &[String],
    rows: &[LessonProgressRow],
    has_history: bool,
) -> Option<&'a CourseDef> {
    let map: HashMap<&str, &LessonProgressRow> =
        rows.iter().map(|r| (r.lesson_id.as_str(), r)).collect();
    catalog.for_goals(goals).into_iter().find(|c| {
        let (done, _, _) = tally(&authored_states(c, &map));
        let started = rows.iter().any(|r| r.course_id == c.id);
        usize::from(done) < c.lessons.len() && (!has_history || started)
    })
}

/// Position of each word or word-pair item of the courses written for `goals` (course order, then lesson
/// order, then play order). Day-1 practice words come from here.
pub(crate) fn goal_word_order(
    catalog: &clearspeak_engine::courses::CourseCatalog,
    goals: &[String],
    bank: &ItemBank,
) -> HashMap<String, usize> {
    let mut out = HashMap::new();
    for c in catalog.for_goals(goals) {
        for l in &c.lessons {
            for id in &l.items {
                if bank
                    .by_content_id(id)
                    .is_some_and(|it| weakness::is_word_kind(it.kind))
                {
                    let n = out.len();
                    out.entry(id.clone()).or_insert(n);
                }
            }
        }
    }
    out
}

impl Core {
    /// The goal slugs saved on the learner's profile (empty when none).
    async fn profile_goals(&self, user_id: Uuid) -> CoreResult<Vec<String>> {
        Ok(repo::users::get_profile(&self.pool, user_id)
            .await?
            .map(|p| p.goals)
            .unwrap_or_default())
    }

    async fn course_ctx(&self, user_id: Uuid) -> CoreResult<Ctx> {
        let (rows, goals, state, bank, audio) = tokio::try_join!(
            async { Ok::<_, CoreError>(repo::lessons::list(&self.pool, user_id).await?) },
            self.profile_goals(user_id),
            self.learner_state(user_id),
            self.item_bank(),
            self.items_with_audio(),
        )?;
        Ok(Ctx {
            rows,
            goals,
            state,
            bank,
            audio,
        })
    }

    /// Items of an authored lesson that the bank has, in order.
    fn listed<'b>(bank: &'b ItemBank, course: &CourseDef, index: usize) -> Vec<&'b Item> {
        course.lessons[index]
            .items
            .iter()
            .filter_map(|c| bank.by_content_id(c))
            .collect()
    }

    fn authored_view(&self, cx: &Ctx, course: &CourseDef) -> CourseDetailView {
        let rows = cx.by_lesson();
        let states = authored_states(course, &rows);
        let (done, next, progress) = tally(&states);
        let lessons: Vec<LessonView> = course
            .lessons
            .iter()
            .zip(&states)
            .enumerate()
            .map(|(i, (l, s))| {
                let listed: Vec<&Item> = Self::listed(&cx.bank, course, i)
                    .into_iter()
                    .filter(|it| cx.playable(it))
                    .collect();
                // Practice-word candidates: playable word items on the course's skills.
                let candidates = cx
                    .bank
                    .items()
                    .iter()
                    .filter(|it| {
                        weakness::is_word_kind(it.kind)
                            && cx.playable(it)
                            && it.skills.iter().any(|sk| course.skills.contains(sk))
                            && listed.iter().all(|x| x.id != it.id)
                    })
                    .take(3)
                    .count();
                let listed = listed.len() + review_slots(listed.len()).min(candidates);
                LessonView {
                    id: l.id.clone(),
                    course_id: course.id.clone(),
                    title_key: l.title_key.clone(),
                    order: s.order,
                    item_count: u16_of(listed),
                    estimated_minutes: l.estimated_minutes,
                    skills: l.skills.clone(),
                    status: s.status,
                    best_score_0_100: s.best,
                    completed_at: s.completed_at,
                }
            })
            .collect();
        let (status, last_activity_at) = cx.activity(&course.id, usize::from(done) == states.len());
        CourseDetailView {
            summary: CourseSummaryView {
                status,
                last_activity_at,
                id: course.id.clone(),
                title_key: course.title_key.clone(),
                description_key: course.description_key.clone(),
                kind: CourseKind::Authored,
                skills: course.skills.clone(),
                lesson_count: u16_of(lessons.len()),
                lessons_completed: done,
                next_lesson_id: next,
                progress_0_1: progress,
                locked: false,
                recommended: false,
                estimated_minutes: lessons.iter().map(|l| u32::from(l.estimated_minutes)).sum(),
            },
            lessons,
        }
    }

    fn for_you_view(&self, cx: &Ctx) -> CourseDetailView {
        let rows = cx.by_lesson();
        let done = for_you_done(&cx.rows);
        let states = for_you_states(&rows, done);
        let (completed, next, progress) = tally(&states);
        let skills =
            weakness::weakest_skills(&cx.state, &cx.bank, self.engine.skills(), FOR_YOU_SKILLS);
        let items = u16_of(FOR_YOU_ITEMS.min(cx.bank.len()));
        let lessons: Vec<LessonView> = states
            .iter()
            .map(|s| LessonView {
                id: s.id.clone(),
                course_id: FOR_YOU.to_owned(),
                title_key: FOR_YOU_LESSON_KEY.to_owned(),
                order: s.order,
                item_count: items,
                estimated_minutes: FOR_YOU_MINUTES,
                skills: skills.clone(),
                status: s.status,
                best_score_0_100: s.best,
                completed_at: s.completed_at,
            })
            .collect();
        let (status, last_activity_at) = cx.activity(FOR_YOU, false);
        CourseDetailView {
            summary: CourseSummaryView {
                status,
                last_activity_at,
                id: FOR_YOU.to_owned(),
                title_key: "course.for_you.title".to_owned(),
                description_key: "course.for_you.description".to_owned(),
                kind: CourseKind::Generated,
                skills,
                lesson_count: u16_of(lessons.len()),
                lessons_completed: completed,
                next_lesson_id: next,
                progress_0_1: progress,
                locked: false,
                recommended: false,
                estimated_minutes: lessons.iter().map(|l| u32::from(l.estimated_minutes)).sum(),
            },
            lessons,
        }
    }

    fn all_views(&self, cx: &Ctx) -> Vec<CourseDetailView> {
        let catalog = &self.cfg.courses;
        let mut out: Vec<CourseDetailView> = catalog
            .courses()
            .iter()
            .map(|c| self.authored_view(cx, c))
            .collect();
        out.push(self.for_you_view(cx));
        // Recommended: For you once there is history; else the authored course with the
        // weakest high-priority skill (content order breaks ties).
        // A learner's goal comes first (healthcare, work): the course written for it.
        let goal = goal_course(catalog, &cx.goals, &cx.rows, has_history(&cx.state));
        let rec = if let Some(c) = goal {
            c.id.clone()
        } else if has_history(&cx.state) || catalog.is_empty() {
            FOR_YOU.to_owned()
        } else {
            let skills = self.engine.skills();
            let l1 = cx.state.l1.as_deref();
            let score = |c: &CourseDef| {
                c.skills
                    .iter()
                    .map(|s| {
                        let p = cx
                            .state
                            .skills
                            .get(s)
                            .map_or_else(|| skills.prior(s, l1), |m| m.p_mastery);
                        skills.priority(s, l1).max(0.05) * (1.0 - p)
                    })
                    .fold(0.0f32, f32::max)
            };
            let mut best: Option<(&CourseDef, f32)> = None;
            for c in catalog.courses() {
                let s = score(c);
                if best.is_none_or(|(_, b)| s > b) {
                    best = Some((c, s));
                }
            }
            best.map_or_else(|| FOR_YOU.to_owned(), |(c, _)| c.id.clone())
        };
        for v in &mut out {
            v.summary.recommended = v.summary.id == rec;
        }
        out
    }

    /// `GET /v1/courses`.
    pub async fn list_courses(&self, user_id: Uuid) -> CoreResult<CourseListView> {
        let cx = self.course_ctx(user_id).await?;
        Ok(CourseListView {
            courses: self.all_views(&cx).into_iter().map(|v| v.summary).collect(),
        })
    }

    /// `GET /v1/courses/{course_id}`.
    pub async fn get_course(&self, user_id: Uuid, course_id: &str) -> CoreResult<CourseDetailView> {
        if !valid_id(course_id) {
            return Err(CoreError::with_detail(
                ErrorCode::BadRequest,
                "Path parameter must be a course ID.",
            ));
        }
        if course_id != FOR_YOU && self.cfg.courses.get(course_id).is_none() {
            return Err(not_found("course"));
        }
        let cx = self.course_ctx(user_id).await?;
        self.all_views(&cx)
            .into_iter()
            .find(|v| v.summary.id == course_id)
            .ok_or_else(|| not_found("course"))
    }

    async fn ranked_words(
        &self,
        user_id: Uuid,
        state: &LearnerState,
        bank: &ItemBank,
    ) -> CoreResult<Vec<WordWeakness>> {
        let rows = repo::lessons::word_history(
            &self.pool,
            user_id,
            clearspeak_engine::MIN_CONFIDENCE,
            HISTORY_LIMIT,
        )
        .await?;
        let mut histories: BTreeMap<Uuid, Vec<AttemptObs>> = BTreeMap::new();
        for r in rows {
            histories.entry(r.item_id).or_default().push(AttemptObs {
                at: r.scored_at,
                overall_0_100: u8::try_from(r.overall.clamp(0, 100)).unwrap_or(0),
                judged_phones: u16::try_from(r.judged.max(0)).unwrap_or(u16::MAX),
                error_phones: r
                    .errors
                    .iter()
                    .filter_map(|p| Phoneme::from_str(p).ok())
                    .collect(),
                accented_phones: r
                    .accented
                    .iter()
                    .filter_map(|p| Phoneme::from_str(p).ok())
                    .collect(),
            });
        }
        Ok(weakness::rank_words(
            bank,
            &histories,
            state,
            self.engine.skills(),
            self.engine.config(),
            OffsetDateTime::now_utc(),
        ))
    }

    /// `GET /v1/me/practice-words?limit=`.
    pub async fn practice_words(
        &self,
        user_id: Uuid,
        limit: Option<&str>,
    ) -> CoreResult<PracticeWordList> {
        let limit = match limit {
            None => 10,
            Some(s) => match s.parse::<usize>() {
                Ok(n) if (1..=50).contains(&n) => n,
                _ => {
                    return Err(CoreError::with_detail(
                        ErrorCode::BadRequest,
                        "Invalid query parameter `limit`.",
                    ));
                }
            },
        };
        let (state, bank, goals) = tokio::try_join!(
            self.learner_state(user_id),
            self.item_bank(),
            self.profile_goals(user_id)
        )?;
        let mut ranked = self.ranked_words(user_id, &state, &bank).await?;
        // Day 1 (no practice yet): the words of the learner's goal courses come first, in lesson order.
        if !has_history(&state) && !goals.is_empty() {
            let order = goal_word_order(&self.cfg.courses, &goals, &bank);
            if !order.is_empty() {
                ranked.sort_by_key(|w| order.get(&w.content_id).copied().unwrap_or(usize::MAX));
            }
        }
        Ok(PracticeWordList {
            words: ranked
                .iter()
                .take(limit)
                .map(PracticeWordView::from)
                .collect(),
        })
    }

    /// `POST /v1/lessons/{lesson_id}/start`. Abandons the learner's other active session.
    pub async fn start_lesson(
        &self,
        user_id: Uuid,
        lesson_id: &str,
        idempotency_key: Option<&str>,
    ) -> CoreResult<(u16, SessionView)> {
        if !valid_id(lesson_id) || lesson_id.len() > 80 {
            return Err(CoreError::with_detail(
                ErrorCode::BadRequest,
                "Path parameter must be a lesson ID.",
            ));
        }
        let authored = self.cfg.courses.lesson(lesson_id);
        let generated = for_you_number(lesson_id);
        if authored.is_none() && generated.is_none() {
            return Err(not_found("lesson"));
        }
        let fp = sha256(format!("lesson|{lesson_id}").as_bytes());
        self.idempotent_json(user_id, idempotency_key, fp, |session_id| async move {
            let now = OffsetDateTime::now_utc();
            let cx = self.course_ctx(user_id).await?;
            let rows = cx.by_lesson();
            let locked = || {
                CoreError::with_detail(
                    ErrorCode::InvalidState,
                    "This lesson is locked: finish the previous lesson first.",
                )
            };
            if cx.audio.is_empty() {
                tracing::warn!(
                    "no item has reference audio (seeded without the TTS manifest?): lessons serve every item"
                );
            }
            let ranked = self.ranked_words(user_id, &cx.state, &cx.bank).await?;
            let skills = self.engine.skills();
            let (course_id, index, lesson_count, focus, queue) = match (authored, generated) {
                (Some((course, i)), _) => {
                    let states = authored_states(course, &rows);
                    if states[i].status == LessonStatus::Locked {
                        return Err(locked());
                    }
                    let listed = Self::listed(&cx.bank, course, i);
                    let playable = |it: &Item| cx.playable(it);
                    let queue = weakness::plan_authored_lesson(
                        &listed,
                        &ranked,
                        &weakness::LessonScope {
                            lesson_skills: &course.lessons[i].skills,
                            course_skills: &course.skills,
                            playable: &playable,
                        },
                        &cx.bank,
                        &cx.state,
                        skills,
                    );
                    (
                        course.id.clone(),
                        u16_of(i + 1),
                        u16_of(course.lessons.len()),
                        course.lessons[i].skills.clone(),
                        queue,
                    )
                }
                (None, Some(n)) => {
                    let done = for_you_done(&cx.rows);
                    let replay = rows.get(lesson_id).is_some_and(|r| r.status == "completed");
                    if n != done + 1 && !replay {
                        return Err(locked());
                    }
                    let playable = |it: &Item| cx.playable(it);
                    let (focus, queue) = weakness::plan_generated_lesson(
                        &cx.state,
                        &cx.bank,
                        &ranked,
                        skills,
                        FOR_YOU_ITEMS,
                        &playable,
                    );
                    let k = (n - 1) % FOR_YOU_ROUND + 1;
                    (
                        FOR_YOU.to_owned(),
                        u16::try_from(k).unwrap_or(1),
                        u16::try_from(FOR_YOU_ROUND).unwrap_or(5),
                        focus.into_iter().take(FOR_YOU_SKILLS).collect(),
                        queue,
                    )
                }
                (None, None) => return Err(not_found("lesson")),
            };
            if queue.is_empty() {
                return Err(CoreError::with_detail(
                    ErrorCode::InvalidState,
                    "This lesson has no items available yet.",
                ));
            }
            let lesson = SessionLesson {
                lesson_id: lesson_id.to_owned(),
                course_id: course_id.clone(),
                index,
                lesson_count,
                item_count: u16_of(queue.len()),
            };
            let plan = SessionPlan {
                session_id,
                user_id,
                kind: SessionKind::Practice,
                status: SessionStatus::Active,
                time_budget_s: 3600,
                target_items: u16_of(queue.len()),
                focus_skills: focus,
                review_skills: Vec::new(),
                steps: Vec::new(),
                started_at: now,
                ended_at: None,
                lesson: Some(LessonPlan { lesson, queue }),
            };
            let plan_json = serde_json::to_value(&plan).map_err(CoreError::internal)?;
            let before = serde_json::to_value(&cx.state).map_err(CoreError::internal)?;
            let mut tx = self.pool.begin().await?;
            repo::sessions::abandon_active(&mut *tx, user_id, false, now).await?;
            match repo::sessions::insert(
                &mut *tx,
                &NewSession {
                    id: session_id,
                    user_id,
                    kind: SessionKind::Practice.as_str(),
                    plan: &plan_json,
                    current_choice: None,
                    learner_before: Some(&before),
                    started_at: now,
                },
            )
            .await
            {
                Ok(_) => {}
                Err(clearspeak_store::StoreError::UniqueViolation(_)) => {
                    return Err(CoreError::with_detail(
                        ErrorCode::InvalidState,
                        "Another session was started at the same time; retry.",
                    ));
                }
                Err(e) => return Err(e.into()),
            }
            repo::lessons::start(&mut *tx, user_id, &course_id, lesson_id).await?;
            tx.commit().await?;
            Ok((201, SessionView::from(&plan)))
        })
        .await
    }

    /// In the end-session transaction: record how a lesson session ended.
    pub(crate) async fn finish_lesson(
        &self,
        conn: &mut sqlx::PgConnection,
        user_id: Uuid,
        plan: &SessionPlan,
        lp: &LessonPlan,
        was_active: bool,
        now: OffsetDateTime,
    ) -> CoreResult<LessonOutcome> {
        let course_id = lp.lesson.course_id.as_str();
        let progress = |rows: &[LessonProgressRow]| -> (f32, Option<String>, u32) {
            let map: HashMap<&str, &LessonProgressRow> =
                rows.iter().map(|r| (r.lesson_id.as_str(), r)).collect();
            if course_id == FOR_YOU {
                let done = for_you_done(rows);
                let (_, next, p) = tally(&for_you_states(&map, done));
                (p, next, done)
            } else if let Some(c) = self.cfg.courses.get(course_id) {
                let (_, next, p) = tally(&authored_states(c, &map));
                (p, next, 0)
            } else {
                (0.0, None, 0)
            }
        };
        let before_rows = repo::lessons::list(&mut *conn, user_id).await?;
        let (before, _, done_before) = progress(&before_rows);
        let scores: Vec<u32> = plan
            .steps
            .iter()
            .filter(|s| s.attempt_id.is_some())
            .filter_map(|s| s.overall_0_100.map(u32::from))
            .collect();
        let score = (!scores.is_empty()).then(|| {
            let n = u32::try_from(scores.len()).unwrap_or(1);
            u8::try_from((scores.iter().sum::<u32>() + n / 2) / n).unwrap_or(100)
        });
        let answered = |id: Uuid| {
            plan.steps
                .iter()
                .any(|s| s.item_id == id && (s.attempt_id.is_some() || s.skipped))
        };
        // A take that scored 0 means nothing of the phrase was recognised: it is a failed
        // take, not progress. At least one spoken item must have scored above 0.
        let any_spoken_progress = scores.iter().any(|s| *s > 0);
        let completed = was_active
            && any_spoken_progress
            && !lp.queue.is_empty()
            && lp.queue.iter().all(|c| answered(c.item_id));
        if was_active {
            repo::lessons::finish(
                &mut *conn,
                user_id,
                course_id,
                &lp.lesson.lesson_id,
                completed,
                score.map(i16::from),
                now,
            )
            .await?;
        }
        let after_rows = if was_active {
            repo::lessons::list(&mut *conn, user_id).await?
        } else {
            before_rows
        };
        let (mut after, next, done_after) = progress(&after_rows);
        // For you: finishing a round shows as 1.0 before the next round starts at 0.
        if course_id == FOR_YOU
            && done_after > done_before
            && done_after.is_multiple_of(FOR_YOU_ROUND)
        {
            after = 1.0;
        }
        // The lesson just completed its (authored) course: suggest the next course.
        let next_course_id = if course_id != FOR_YOU && before < 1.0 && after >= 1.0 {
            next_course(&self.cfg.courses, course_id, &after_rows)
        } else {
            None
        };
        Ok(LessonOutcome {
            next_course_id,
            lesson_id: lp.lesson.lesson_id.clone(),
            course_id: course_id.to_owned(),
            completed,
            score_0_100: score,
            course_progress_before_0_1: before,
            course_progress_after_0_1: after,
            next_lesson_id: next,
        })
    }

    /// Streak without and with a session's attempts (profile time zone, else UTC).
    /// `None` (logged) if it cannot be computed, so ending a session never fails on it.
    pub(crate) async fn streak_change(
        &self,
        user_id: Uuid,
        session_id: Uuid,
    ) -> Option<StreakChange> {
        match repo::lessons::streak_inputs_around_session(&self.pool, user_id, session_id).await {
            Ok((tz, today, days, items, days_wo, items_wo)) => {
                let after = streak(&practice_days(days, items), today, &tz).current_days;
                let before = streak(&practice_days(days_wo, items_wo), today, &tz).current_days;
                Some(StreakChange {
                    before_days: before,
                    after_days: after,
                    increased: after > before,
                })
            }
            Err(e) => {
                tracing::warn!(error = %e, "streak change unavailable");
                None
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(course: &str, lesson: &str, status: &str) -> LessonProgressRow {
        LessonProgressRow {
            course_id: course.into(),
            lesson_id: lesson.into(),
            status: status.into(),
            best_score: Some(70),
            attempts: 1,
            completed_at: (status == "completed").then(OffsetDateTime::now_utc),
            updated_at: OffsetDateTime::now_utc(),
        }
    }

    #[test]
    fn authored_lessons_unlock_in_order() {
        let cat = clearspeak_engine::courses::CourseCatalog::builtin();
        let c = cat.get("r-and-l").unwrap();
        let none: Vec<LessonProgressRow> = Vec::new();
        let m: HashMap<&str, &LessonProgressRow> =
            none.iter().map(|r| (r.lesson_id.as_str(), r)).collect();
        let s = authored_states(c, &m);
        assert_eq!(s[0].status, LessonStatus::Available);
        assert!(s[1..].iter().all(|x| x.status == LessonStatus::Locked));
        assert_eq!(tally(&s), (0, Some("r-and-l-1".into()), 0.0));
        let rows = [
            row("r-and-l", "r-and-l-1", "completed"),
            row("r-and-l", "r-and-l-2", "in_progress"),
        ];
        let m: HashMap<&str, &LessonProgressRow> =
            rows.iter().map(|r| (r.lesson_id.as_str(), r)).collect();
        let s = authored_states(c, &m);
        assert_eq!(s[1].status, LessonStatus::InProgress);
        assert_eq!(s[2].status, LessonStatus::Locked);
        let (done, next, p) = tally(&s);
        assert_eq!((done, next.as_deref()), (1, Some("r-and-l-2")));
        assert!((p - 1.0 / 6.0).abs() < 1e-3);
    }

    #[test]
    fn goal_course_is_recommended_on_day_one_and_while_in_progress() {
        let cat = clearspeak_engine::courses::CourseCatalog::builtin();
        let health = vec!["healthcare".to_owned()];
        let work = vec!["work_meetings".to_owned()];
        let id = |g: &[String], rows: &[LessonProgressRow], hist: bool| {
            goal_course(&cat, g, rows, hist).map(|c| c.id.clone())
        };
        assert_eq!(
            id(&health, &[], false).as_deref(),
            Some("healthcare-english")
        );
        assert_eq!(id(&work, &[], false).as_deref(), Some("workplace-english"));
        assert_eq!(id(&["exam".to_owned()], &[], false), None);
        assert_eq!(id(&[], &[], false), None);
        // Has practiced elsewhere but never started the course: For you wins.
        assert_eq!(id(&health, &[], true), None);
        // Started it: it stays recommended.
        let started = [row(
            "healthcare-english",
            "healthcare-english-1",
            "in_progress",
        )];
        assert_eq!(
            id(&health, &started, true).as_deref(),
            Some("healthcare-english")
        );
        // Finished every lesson: the learner has history and has not started workplace, so For you takes over
        // (the course page still offers workplace as the next course).
        let done: Vec<LessonProgressRow> = (1..=8)
            .map(|n| {
                row(
                    "healthcare-english",
                    &format!("healthcare-english-{n}"),
                    "completed",
                )
            })
            .collect();
        assert_eq!(id(&health, &done, true), None);
    }

    #[test]
    fn for_you_always_has_a_next_lesson() {
        for done in 0..12u32 {
            let rows: Vec<LessonProgressRow> = (1..=done)
                .map(|n| row(FOR_YOU, &format!("for-you-{n}"), "completed"))
                .collect();
            let m: HashMap<&str, &LessonProgressRow> =
                rows.iter().map(|r| (r.lesson_id.as_str(), r)).collect();
            assert_eq!(for_you_done(&rows), done);
            let s = for_you_states(&m, done);
            assert_eq!(s.len(), 5);
            let (_, next, _) = tally(&s);
            assert_eq!(next, Some(format!("for-you-{}", done + 1)), "done {done}");
        }
    }
}
