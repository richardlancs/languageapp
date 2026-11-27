//! Skill identifiers: the unit the learning engine tracks.
//!
//! Grammar (see `docs/02-system-architecture.md`, "Skill IDs"):
//!
//! ```text
//! phone:<PHONE>              phone:TH
//! phone:<PHONE>@<context>    phone:L@onset, phone:T@coda
//! contrast:<A>-<B>           contrast:L-R
//! stress:<name>              stress:lexical
//! rhythm:<name>              rhythm:sentence
//! ```
//!
//! `<context>` and `<name>` are lowercase `[a-z0-9_]+`. The list of valid
//! skills lives in `content/skills.yaml` (content lead); this type only checks
//! the syntax and that phones belong to the inventory.

use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};

use crate::{DomainError, Phoneme};

/// A parsed skill ID. Serialised as its canonical string form.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub enum SkillId {
    /// A single phone, optionally in a positional context.
    Phone {
        /// The phone.
        phone: Phoneme,
        /// Optional context such as `onset` or `coda`.
        context: Option<String>,
    },
    /// A contrast between two phones, for example `L-R`.
    Contrast {
        /// First phone of the pair.
        a: Phoneme,
        /// Second phone of the pair.
        b: Phoneme,
    },
    /// A stress skill, for example `stress:lexical`.
    Stress(String),
    /// A rhythm skill, for example `rhythm:sentence`.
    Rhythm(String),
}

fn is_name(s: &str) -> bool {
    !s.is_empty()
        && s
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
}

impl FromStr for SkillId {
    type Err = DomainError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let invalid = || DomainError::InvalidSkillId(s.to_owned());
        let (kind, rest) = s.split_once(':').ok_or_else(invalid)?;
        match kind {
            "phone" => {
                let (phone, context) = match rest.split_once('@') {
                    Some((p, c)) if is_name(c) => (p, Some(c.to_owned())),
                    Some(_) => return Err(invalid()),
                    None => (rest, None),
                };
                let phone = phone.parse().map_err(|_| invalid())?;
                Ok(SkillId::Phone { phone, context })
            }
            "contrast" => {
                let (a, b) = rest.split_once('-').ok_or_else(invalid)?;
                let a: Phoneme = a.parse().map_err(|_| invalid())?;
                let b: Phoneme = b.parse().map_err(|_| invalid())?;
                if a == b {
                    return Err(invalid());
                }
                Ok(SkillId::Contrast { a, b })
            }
            "stress" if is_name(rest) => Ok(SkillId::Stress(rest.to_owned())),
            "rhythm" if is_name(rest) => Ok(SkillId::Rhythm(rest.to_owned())),
            _ => Err(invalid()),
        }
    }
}

impl fmt::Display for SkillId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SkillId::Phone {
                phone,
                context: Some(c),
            } => write!(f, "phone:{phone}@{c}"),
            SkillId::Phone {
                phone,
                context: None,
            } => write!(f, "phone:{phone}"),
            SkillId::Contrast { a, b } => write!(f, "contrast:{a}-{b}"),
            SkillId::Stress(n) => write!(f, "stress:{n}"),
            SkillId::Rhythm(n) => write!(f, "rhythm:{n}"),
        }
    }
}

impl TryFrom<String> for SkillId {
    type Error = DomainError;

    fn try_from(s: String) -> Result<Self, Self::Error> {
        s.parse()
    }
}

impl From<SkillId> for String {
    fn from(id: SkillId) -> String {
        id.to_string()
    }
}
