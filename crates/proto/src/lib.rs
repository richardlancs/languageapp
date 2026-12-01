//! Generated gRPC code for `proto/scoring.proto` and `proto/freespeech.proto`.
//!
//! Both the scoring service (server) and the api-gateway (client) depend on this
//! crate, so the wire types are compiled exactly once.

#![forbid(unsafe_code)]
#![allow(missing_docs, clippy::all)]

/// `clearspeak.scoring.v1`.
pub mod scoring {
    /// Version 1 of the scoring contract.
    pub mod v1 {
        tonic::include_proto!("clearspeak.scoring.v1");
    }
}

/// `clearspeak.freespeech.v1` (Phase 3).
pub mod freespeech {
    /// Version 1 of the free-speech contract.
    pub mod v1 {
        tonic::include_proto!("clearspeak.freespeech.v1");
    }
}

/// Phase 5A: conversions for the three-level verdict, strictness and the
/// utterance check, shared by every crate that crosses the wire so the new
/// fields are never dropped in transit.
pub mod phase5a {
    use crate::scoring::v1 as pb;
    use clearspeak_domain as d;

    /// Domain level to wire (`None` stays unset).
    pub fn level_to_proto(l: Option<d::PhoneLevel>) -> Option<i32> {
        l.map(|l| {
            (match l {
                d::PhoneLevel::Native => pb::PhoneLevel::Native,
                d::PhoneLevel::Accented => pb::PhoneLevel::Accented,
                d::PhoneLevel::Wrong => pb::PhoneLevel::Wrong,
                d::PhoneLevel::Unjudged => pb::PhoneLevel::Unjudged,
            }) as i32
        })
    }

    /// Wire level to domain (unset or unknown is `None`).
    pub fn level_from_proto(l: Option<i32>) -> Option<d::PhoneLevel> {
        match pb::PhoneLevel::try_from(l?).ok()? {
            pb::PhoneLevel::Unspecified => None,
            pb::PhoneLevel::Native => Some(d::PhoneLevel::Native),
            pb::PhoneLevel::Accented => Some(d::PhoneLevel::Accented),
            pb::PhoneLevel::Wrong => Some(d::PhoneLevel::Wrong),
            pb::PhoneLevel::Unjudged => Some(d::PhoneLevel::Unjudged),
        }
    }

    /// Domain strictness to wire.
    pub fn strictness_to_proto(s: Option<d::Strictness>) -> Option<i32> {
        s.map(|s| {
            (match s {
                d::Strictness::Intelligible => pb::Strictness::Intelligible,
                d::Strictness::Clear => pb::Strictness::Clear,
                d::Strictness::NearNative => pb::Strictness::NearNative,
            }) as i32
        })
    }

    /// Wire strictness to domain (unset or unknown is `None`).
    pub fn strictness_from_proto(s: Option<i32>) -> Option<d::Strictness> {
        match pb::Strictness::try_from(s?).ok()? {
            pb::Strictness::Unspecified => None,
            pb::Strictness::Intelligible => Some(d::Strictness::Intelligible),
            pb::Strictness::Clear => Some(d::Strictness::Clear),
            pb::Strictness::NearNative => Some(d::Strictness::NearNative),
        }
    }

    /// Domain utterance check to wire.
    pub fn check_to_proto(c: &Option<d::UtteranceCheck>) -> Option<pb::UtteranceCheck> {
        c.as_ref().map(|c| pb::UtteranceCheck {
            status: (match c.status {
                d::UtteranceStatus::Matched => pb::UtteranceStatus::Matched,
                d::UtteranceStatus::Partial => pb::UtteranceStatus::Partial,
                d::UtteranceStatus::OffTarget => pb::UtteranceStatus::OffTarget,
                d::UtteranceStatus::NoSpeech => pb::UtteranceStatus::NoSpeech,
            }) as i32,
            target_coverage_0_1: c.target_coverage_0_1,
            recognised_phones: c.recognised_phones.clone().unwrap_or_default(),
            recognised_text: c.recognised_text.clone(),
        })
    }

    /// Wire utterance check to domain (unspecified status is `None`).
    pub fn check_from_proto(c: Option<pb::UtteranceCheck>) -> Option<d::UtteranceCheck> {
        let c = c?;
        let status = match pb::UtteranceStatus::try_from(c.status).ok()? {
            pb::UtteranceStatus::Unspecified => return None,
            pb::UtteranceStatus::Matched => d::UtteranceStatus::Matched,
            pb::UtteranceStatus::Partial => d::UtteranceStatus::Partial,
            pb::UtteranceStatus::OffTarget => d::UtteranceStatus::OffTarget,
            pb::UtteranceStatus::NoSpeech => d::UtteranceStatus::NoSpeech,
        };
        Some(d::UtteranceCheck {
            status,
            target_coverage_0_1: c.target_coverage_0_1.clamp(0.0, 1.0),
            recognised_phones: (!c.recognised_phones.is_empty()).then_some(c.recognised_phones),
            recognised_text: c.recognised_text,
        })
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn round_trips() {
            for l in [
                d::PhoneLevel::Native,
                d::PhoneLevel::Accented,
                d::PhoneLevel::Wrong,
                d::PhoneLevel::Unjudged,
            ] {
                assert_eq!(level_from_proto(level_to_proto(Some(l))), Some(l));
            }
            assert_eq!(level_from_proto(None), None);
            for s in [
                d::Strictness::Intelligible,
                d::Strictness::Clear,
                d::Strictness::NearNative,
            ] {
                assert_eq!(strictness_from_proto(strictness_to_proto(Some(s))), Some(s));
            }
            let c = Some(d::UtteranceCheck {
                status: d::UtteranceStatus::OffTarget,
                target_coverage_0_1: 0.25,
                recognised_phones: Some(vec!["K".into(), "AE".into()]),
                recognised_text: Some("cap".into()),
            });
            assert_eq!(check_from_proto(check_to_proto(&c)), c);
            assert_eq!(check_from_proto(None), None);
        }
    }
}
