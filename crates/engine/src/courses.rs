//! Course catalog (API 1.4): authored courses from `content/courses/*.yaml`, plus the
//! constants of the generated "For you" course.
//!
//! A course is an ordered list of lessons; a lesson lists bank content IDs in play order
//! (easy to hard along the ladder). [`CourseCatalog::parse`] checks the shape (IDs,
//! counts, uniqueness); [`CourseCatalog::validate`] checks every skill against the skill
//! table and every item against the bank's content IDs.

use std::collections::BTreeSet;
use std::fs;
use std::path::Path;
use std::str::FromStr;

use clearspeak_domain::SkillId;
use serde::Deserialize;

use crate::EngineError;

/// ID of the generated course.
pub const FOR_YOU: &str = "for-you";
/// Lessons per For you round (the course shows one round at a time).
pub const FOR_YOU_ROUND: u32 = 5;
/// Items in a For you lesson.
pub const FOR_YOU_ITEMS: usize = 8;
/// Skills a For you lesson targets.
pub const FOR_YOU_SKILLS: usize = 2;
/// Estimated minutes of a For you lesson.
pub const FOR_YOU_MINUTES: u8 = 5;
/// Items an authored lesson lists, inclusive.
pub const LESSON_ITEMS: (usize, usize) = (6, 10);
/// Lessons in an authored course, inclusive.
pub const COURSE_LESSONS: (usize, usize) = (5, 8);

/// The catalog shipped with the code (`content/courses/courses.yaml`), used when
/// `CONTENT_DIR` has no courses and in tests.
const BUILTIN: &str = include_str!("../../../content/courses/courses.yaml");

/// One authored lesson.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LessonDef {
    /// `<course_id>-<n>`.
    pub id: String,
    /// i18n key of the title.
    pub title_key: String,
    /// Estimate shown to the learner.
    pub estimated_minutes: u8,
    /// Skills the lesson trains.
    pub skills: Vec<SkillId>,
    /// Bank content IDs, in play order.
    pub items: Vec<String>,
}

/// One authored course.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CourseDef {
    /// Course ID, for example `r-and-l`.
    pub id: String,
    /// i18n key of the title.
    pub title_key: String,
    /// i18n key of the description.
    pub description_key: String,
    /// Onboarding goal slugs (`healthcare`, `work_meetings`, ...) this course is written for. A learner with
    /// one of these goals gets the course recommended and its words offered first (`Core::all_views`).
    pub goals: Vec<String>,
    /// Skills the course trains.
    pub skills: Vec<SkillId>,
    /// Lessons in order.
    pub lessons: Vec<LessonDef>,
}

/// All authored courses, in content order.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CourseCatalog {
    courses: Vec<CourseDef>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FileRow {
    courses: Vec<CourseRow>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CourseRow {
    id: String,
    title_key: String,
    description_key: String,
    #[serde(default)]
    goals: Vec<String>,
    skills: Vec<String>,
    lessons: Vec<LessonRow>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct LessonRow {
    id: String,
    title_key: String,
    estimated_minutes: u8,
    skills: Vec<String>,
    items: Vec<String>,
}

/// `^[a-z0-9]+(-[a-z0-9]+)*$`, at most 64 bytes.
pub fn valid_id(s: &str) -> bool {
    s.len() <= 64
        && !s.is_empty()
        && s.split('-').all(|p| {
            !p.is_empty()
                && p.bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
        })
}

/// The 1-based number of a For you lesson ID (`for-you-7` -> 7).
pub fn for_you_number(lesson_id: &str) -> Option<u32> {
    let n = lesson_id.strip_prefix("for-you-")?;
    if n.starts_with('0') || n.len() > 6 {
        return None;
    }
    n.parse().ok().filter(|&n: &u32| n >= 1)
}

fn invalid(msg: String) -> EngineError {
    EngineError::Invalid(format!("courses: {msg}"))
}

fn skills_of(raw: &[String], at: &str) -> Result<Vec<SkillId>, EngineError> {
    raw.iter()
        .map(|s| SkillId::from_str(s).map_err(|_| invalid(format!("{at}: bad skill {s:?}"))))
        .collect()
}

impl CourseCatalog {
    /// Parse and shape-check one or more YAML documents (`courses: [...]` each).
    pub fn parse(docs: &[&str]) -> Result<Self, EngineError> {
        let mut courses = Vec::new();
        let mut course_ids = BTreeSet::new();
        let mut lesson_ids = BTreeSet::new();
        for doc in docs {
            let file: FileRow = serde_yaml::from_str(doc)
                .map_err(|e| EngineError::Parse(format!("courses: {e}")))?;
            for c in file.courses {
                if !valid_id(&c.id) || c.id == FOR_YOU {
                    return Err(invalid(format!("bad or reserved course id {:?}", c.id)));
                }
                if !course_ids.insert(c.id.clone()) {
                    return Err(invalid(format!("duplicate course {}", c.id)));
                }
                if let Some(g) = c.goals.iter().find(|g| {
                    g.is_empty()
                        || g.len() > 40
                        || !g
                            .bytes()
                            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
                }) {
                    return Err(invalid(format!("{} has a bad goal slug {g:?}", c.id)));
                }
                let n = c.lessons.len();
                if !(COURSE_LESSONS.0..=COURSE_LESSONS.1).contains(&n) {
                    return Err(invalid(format!("{} has {n} lessons", c.id)));
                }
                let skills = skills_of(&c.skills, &c.id)?;
                let mut lessons = Vec::with_capacity(n);
                for (i, l) in c.lessons.into_iter().enumerate() {
                    let want = format!("{}-{}", c.id, i + 1);
                    if l.id != want {
                        return Err(invalid(format!("lesson {} should be {want}", l.id)));
                    }
                    if !lesson_ids.insert(l.id.clone()) {
                        return Err(invalid(format!("duplicate lesson {}", l.id)));
                    }
                    let k = l.items.len();
                    if !(LESSON_ITEMS.0..=LESSON_ITEMS.1).contains(&k) {
                        return Err(invalid(format!("{} has {k} items", l.id)));
                    }
                    let distinct: BTreeSet<&String> = l.items.iter().collect();
                    if distinct.len() != k {
                        return Err(invalid(format!("{} repeats an item", l.id)));
                    }
                    if !(1..=30).contains(&l.estimated_minutes) {
                        return Err(invalid(format!("{} estimated_minutes", l.id)));
                    }
                    lessons.push(LessonDef {
                        skills: skills_of(&l.skills, &l.id)?,
                        id: l.id,
                        title_key: l.title_key,
                        estimated_minutes: l.estimated_minutes,
                        items: l.items,
                    });
                }
                courses.push(CourseDef {
                    id: c.id,
                    title_key: c.title_key,
                    description_key: c.description_key,
                    goals: c.goals,
                    skills,
                    lessons,
                });
            }
        }
        Ok(Self { courses })
    }

    /// The catalog compiled into the binary.
    pub fn builtin() -> Self {
        Self::parse(&[BUILTIN]).unwrap_or_default()
    }

    /// Load `courses/*.yaml` from the content directory (file-name order).
    pub fn load(content_dir: &Path) -> Result<Self, EngineError> {
        let dir = content_dir.join("courses");
        let rd = fs::read_dir(&dir).map_err(|source| EngineError::Io {
            path: dir.display().to_string(),
            source,
        })?;
        let mut paths: Vec<_> = rd
            .filter_map(Result::ok)
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|e| e == "yaml"))
            .collect();
        paths.sort();
        let mut docs = Vec::with_capacity(paths.len());
        for p in &paths {
            docs.push(fs::read_to_string(p).map_err(|source| EngineError::Io {
                path: p.display().to_string(),
                source,
            })?);
        }
        let refs: Vec<&str> = docs.iter().map(String::as_str).collect();
        Self::parse(&refs)
    }

    /// Problems with references: skills missing from `skills` and items whose content ID
    /// `has_item` does not know. Empty when the catalog is consistent.
    pub fn validate(
        &self,
        skills: &crate::skills::SkillTable,
        has_item: impl Fn(&str) -> bool,
    ) -> Vec<String> {
        let mut out = Vec::new();
        for c in &self.courses {
            for s in c
                .skills
                .iter()
                .chain(c.lessons.iter().flat_map(|l| l.skills.iter()))
            {
                if skills.get(s).is_none() {
                    out.push(format!("{}: unknown skill {s}", c.id));
                }
            }
            for l in &c.lessons {
                for it in &l.items {
                    if !has_item(it) {
                        out.push(format!("{}: unknown item {it}", l.id));
                    }
                }
            }
        }
        out.sort();
        out.dedup();
        out
    }

    /// All courses.
    pub fn courses(&self) -> &[CourseDef] {
        &self.courses
    }

    /// Authored courses written for any of `goals`, in catalog order.
    pub fn for_goals(&self, goals: &[String]) -> Vec<&CourseDef> {
        self.courses
            .iter()
            .filter(|c| c.goals.iter().any(|g| goals.contains(g)))
            .collect()
    }

    /// One course.
    pub fn get(&self, id: &str) -> Option<&CourseDef> {
        self.courses.iter().find(|c| c.id == id)
    }

    /// A lesson with its course and 0-based index.
    pub fn lesson(&self, lesson_id: &str) -> Option<(&CourseDef, usize)> {
        self.courses.iter().find_map(|c| {
            c.lessons
                .iter()
                .position(|l| l.id == lesson_id)
                .map(|i| (c, i))
        })
    }

    /// True when there are no courses.
    pub fn is_empty(&self) -> bool {
        self.courses.is_empty()
    }
}

/// Practice-word reviews interleaved into an authored lesson of `listed` items: 3 for
/// lessons of 8 or more items, else 2 (so a lesson has at most `listed + 3` items).
pub fn review_slots(listed: usize) -> usize {
    if listed >= 8 { 3 } else { 2 }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    fn content_dir() -> std::path::PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../content")
    }

    #[test]
    fn builtin_catalog_references_only_existing_items_and_skills() {
        let dir = content_dir();
        let cat = CourseCatalog::load(&dir).expect("load courses");
        assert_eq!(cat, CourseCatalog::builtin(), "builtin is the content file");
        assert_eq!(cat.courses().len(), 7);
        let skills = crate::skills::SkillTable::load(&dir).expect("skills");
        let mut ids: HashSet<String> = HashSet::new();
        for f in fs::read_dir(dir.join("bank")).unwrap() {
            let p = f.unwrap().path();
            if p.extension().is_some_and(|e| e == "jsonl") {
                for line in fs::read_to_string(&p).unwrap().lines() {
                    let v: serde_json::Value = serde_json::from_str(line).unwrap();
                    ids.insert(v["content_id"].as_str().unwrap().to_owned());
                }
            }
        }
        let problems = cat.validate(&skills, |c| ids.contains(c));
        assert!(problems.is_empty(), "{problems:#?}");
        for c in cat.courses() {
            assert!((COURSE_LESSONS.0..=COURSE_LESSONS.1).contains(&c.lessons.len()));
            // No item repeats inside a course.
            let all: Vec<&String> = c.lessons.iter().flat_map(|l| &l.items).collect();
            let set: HashSet<&&String> = all.iter().collect();
            assert_eq!(all.len(), set.len(), "{}", c.id);
        }
    }

    #[test]
    fn shape_errors_are_reported() {
        let lesson = |id: &str, n: usize| {
            let items: Vec<String> = (0..n).map(|i| format!("          - w-{i}")).collect();
            format!(
                "      - id: {id}\n        title_key: k\n        estimated_minutes: 5\n        skills: [\"phone:TH\"]\n        items:\n{}\n",
                items.join("\n")
            )
        };
        let course = |id: &str, lessons: &[String]| {
            format!(
                "courses:\n  - id: {id}\n    title_key: t\n    description_key: d\n    skills: [\"phone:TH\"]\n    lessons:\n{}",
                lessons.concat()
            )
        };
        let five: Vec<String> = (1..=5).map(|i| lesson(&format!("c-{i}"), 6)).collect();
        assert!(CourseCatalog::parse(&[&course("c", &five)]).is_ok());
        assert!(CourseCatalog::parse(&[&course("for-you", &five)]).is_err());
        assert!(CourseCatalog::parse(&[&course("c", &five[..4])]).is_err());
        let mut short = five.clone();
        short[2] = lesson("c-3", 5);
        assert!(CourseCatalog::parse(&[&course("c", &short)]).is_err());
        let mut misnumbered = five.clone();
        misnumbered[1] = lesson("c-9", 6);
        assert!(CourseCatalog::parse(&[&course("c", &misnumbered)]).is_err());
        let c = course("c", &five);
        assert!(CourseCatalog::parse(&[&c, &c]).is_err(), "duplicate course");
    }

    #[test]
    fn healthcare_courses_are_tied_to_goals() {
        let cat = CourseCatalog::builtin();
        let health = vec!["healthcare".to_owned()];
        let ids: Vec<&str> = cat
            .for_goals(&health)
            .into_iter()
            .map(|c| c.id.as_str())
            .collect();
        assert_eq!(ids, ["healthcare-english", "workplace-english"]);
        let work = vec!["work_meetings".to_owned()];
        let ids: Vec<&str> = cat
            .for_goals(&work)
            .into_iter()
            .map(|c| c.id.as_str())
            .collect();
        assert_eq!(ids, ["workplace-english"]);
        assert_eq!(cat.for_goals(&["exam".to_owned()]).len(), 0);
        assert_eq!(cat.for_goals(&[]).len(), 0);
        let bad = "courses:\n  - id: c\n    title_key: t\n    description_key: d\n    goals: [\"Bad Goal\"]\n    skills: []\n    lessons: []\n";
        let err = CourseCatalog::parse(&[bad]).unwrap_err().to_string();
        assert!(err.contains("bad goal slug"), "{err}");
    }

    #[test]
    fn ids() {
        assert!(valid_id("r-and-l"));
        assert!(!valid_id("R-and-l"));
        assert!(!valid_id("a--b"));
        assert_eq!(for_you_number("for-you-7"), Some(7));
        assert_eq!(for_you_number("for-you-0"), None);
        assert_eq!(for_you_number("for-you-07"), None);
        assert_eq!(for_you_number("r-and-l-1"), None);
        assert_eq!(review_slots(6), 2);
        assert_eq!(review_slots(8), 3);
    }
}
