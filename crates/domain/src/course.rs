//! Courses and lessons (API 1.4): the lesson a session plays, how it ended, and the
//! streak change reported in `SessionSummary`.

use serde::{Deserialize, Serialize};

use crate::ItemChoice;

/// Kind of course. Matches `CourseKind` in OpenAPI.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CourseKind {
    /// Written in `content/courses/`.
    Authored,
    /// Built per learner on the fly ("For you").
    Generated,
}

/// A lesson's state for one learner. Matches `LessonStatus` in OpenAPI.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LessonStatus {
    /// The previous lesson is not completed yet.
    Locked,
    /// Can be started.
    Available,
    /// Started, not completed.
    InProgress,
    /// Completed at least once.
    Completed,
}

impl LessonStatus {
    /// Value stored in `lesson_progress.status` (only `in_progress` and `completed` are stored).
    pub const fn as_str(self) -> &'static str {
        match self {
            LessonStatus::Locked => "locked",
            LessonStatus::Available => "available",
            LessonStatus::InProgress => "in_progress",
            LessonStatus::Completed => "completed",
        }
    }
}

/// Why a word needs practice. Matches `PracticeReason` in OpenAPI.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PracticeReason {
    /// The word's sounds have low mastery.
    WeakPhones,
    /// Recent attempts on the word went badly.
    RecentMisses,
    /// Not practiced for a while (fading).
    NotPracticedLately,
    /// The learner's first language makes its sounds hard.
    L1Pattern,
    /// Never attempted; suggested from its sounds.
    NewWord,
}

/// The lesson a session plays (API `SessionLesson`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionLesson {
    /// Lesson ID, for example `r-and-l-2` or `for-you-7`.
    pub lesson_id: String,
    /// Course ID.
    pub course_id: String,
    /// Position of the lesson in its course (1-based).
    pub index: u16,
    /// Lessons in the course (For you: in the current round).
    pub lesson_count: u16,
    /// Planned items.
    pub item_count: u16,
}

/// A lesson session's plan: the lesson and its queue, served in order by `next`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LessonPlan {
    /// The lesson.
    pub lesson: SessionLesson,
    /// Planned picks, in play order.
    pub queue: Vec<ItemChoice>,
}

/// How a lesson session ended (API `LessonOutcome`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LessonOutcome {
    /// Lesson.
    pub lesson_id: String,
    /// Course.
    pub course_id: String,
    /// Every planned item answered (scored or skipped) and at least one scored.
    pub completed: bool,
    /// Mean overall score of this run's scored items.
    pub score_0_100: Option<u8>,
    /// Course progress before the session.
    pub course_progress_before_0_1: f32,
    /// Course progress after the session.
    pub course_progress_after_0_1: f32,
    /// The lesson to offer next.
    pub next_lesson_id: Option<String>,
    /// When this lesson completed its course: the next authored course to suggest.
    #[serde(default)]
    pub next_course_id: Option<String>,
}

/// The streak without and with a session's attempts (API `StreakChange`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct StreakChange {
    /// Current streak without the session's attempts.
    pub before_days: u32,
    /// Current streak with them.
    pub after_days: u32,
    /// `after_days > before_days`.
    pub increased: bool,
}
