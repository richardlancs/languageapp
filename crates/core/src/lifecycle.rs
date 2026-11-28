//! The attempt state machine: `created -> uploaded -> scoring -> scored | failed`.
//!
//! Legal steps come from [`AttemptStatus::can_transition_to`]; every status
//! change in core goes through [`Core::transition`], which checks the step here
//! and then applies it as a compare-and-set in the store, so a retried or
//! concurrent step is applied at most once.

use clearspeak_domain::AttemptStatus;
use clearspeak_store::repo;
use clearspeak_store::repo::attempts::{AttemptRow, TransitionData};
use uuid::Uuid;

use crate::Core;
use crate::error::{CoreError, CoreResult, ErrorCode};

/// Wire / database string of a status.
pub const fn status_str(s: AttemptStatus) -> &'static str {
    match s {
        AttemptStatus::Created => "created",
        AttemptStatus::Uploaded => "uploaded",
        AttemptStatus::Scoring => "scoring",
        AttemptStatus::Scored => "scored",
        AttemptStatus::Failed => "failed",
    }
}

/// Parse a stored status.
pub fn parse_status(s: &str) -> CoreResult<AttemptStatus> {
    Ok(match s {
        "created" => AttemptStatus::Created,
        "uploaded" => AttemptStatus::Uploaded,
        "scoring" => AttemptStatus::Scoring,
        "scored" => AttemptStatus::Scored,
        "failed" => AttemptStatus::Failed,
        other => {
            return Err(CoreError::internal(format!(
                "unknown attempt status {other:?}"
            )));
        }
    })
}

/// Check one step. `Err(invalid_state)` if the state machine forbids it.
pub fn check(from: AttemptStatus, to: AttemptStatus) -> CoreResult<()> {
    if from.can_transition_to(to) {
        Ok(())
    } else {
        Err(CoreError::with_detail(
            ErrorCode::InvalidState,
            format!(
                "Attempt cannot move from {} to {}.",
                status_str(from),
                status_str(to)
            ),
        ))
    }
}

/// Outcome of [`Core::transition`].
#[derive(Debug)]
pub enum Transition {
    /// This call applied the step.
    Applied(Box<AttemptRow>),
    /// The attempt was not in `from` any more (a concurrent or earlier call moved it).
    Lost,
}

impl Core {
    /// Apply `from -> to` if legal and if the attempt is still in `from`.
    pub async fn transition(
        &self,
        id: Uuid,
        from: AttemptStatus,
        to: AttemptStatus,
        data: &TransitionData<'_>,
    ) -> CoreResult<Transition> {
        check(from, to)?;
        Ok(
            match repo::attempts::transition(&self.pool, id, status_str(from), status_str(to), data)
                .await?
            {
                Some(row) => Transition::Applied(Box::new(row)),
                None => Transition::Lost,
            },
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use AttemptStatus::*;

    const ALL: [AttemptStatus; 5] = [Created, Uploaded, Scoring, Scored, Failed];

    #[test]
    fn every_transition_pair() {
        let allowed = [
            (Created, Uploaded),
            (Created, Failed),
            (Uploaded, Scoring),
            (Uploaded, Failed),
            (Scoring, Scored),
            (Scoring, Failed),
        ];
        for from in ALL {
            for to in ALL {
                let ok = check(from, to).is_ok();
                assert_eq!(ok, allowed.contains(&(from, to)), "{from:?} -> {to:?}");
                if !ok {
                    assert_eq!(check(from, to).unwrap_err().code, ErrorCode::InvalidState);
                }
            }
        }
    }

    #[test]
    fn terminal_states_have_no_exit() {
        for to in ALL {
            assert!(check(Scored, to).is_err());
            assert!(check(Failed, to).is_err());
        }
    }

    #[test]
    fn status_strings_round_trip() {
        for s in ALL {
            assert_eq!(parse_status(status_str(s)).unwrap(), s);
            assert_eq!(serde_json::to_value(s).unwrap(), status_str(s));
        }
        assert!(parse_status("bogus").is_err());
    }
}
