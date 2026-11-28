//! ARPAbet phones to the espeak tokens of the `*-espeak-cv-ft` model vocabulary.
//!
//! The mapping is identical to `ml/bakeoff/gop_eval.py::token`: AH and ER pick
//! their token by stress digit (`AH0` -> `ə`, any other AH -> `ʌ`; `ER0` -> `ɚ`,
//! any other ER -> `ɜː`), so an AH or ER with no stress digit maps like a
//! stressed one, exactly as the Python regex does.

use std::collections::HashMap;

use clearspeak_domain::{PhoneToken, Phoneme, Stress};

use crate::SpeechError;

/// The espeak token used as the expected (forced-alignment) target for a phone.
pub fn espeak_token(p: PhoneToken) -> &'static str {
    use Phoneme::*;
    match p.phoneme {
        Ah => {
            if p.stress == Some(Stress::Unstressed) {
                "ə"
            } else {
                "ʌ"
            }
        }
        Er => {
            if p.stress == Some(Stress::Unstressed) {
                "ɚ"
            } else {
                "ɜː"
            }
        }
        Aa => "ɑː",
        Ae => "æ",
        Ao => "ɔː",
        Aw => "aʊ",
        Ay => "aɪ",
        Eh => "ɛ",
        Ey => "eɪ",
        Ih => "ɪ",
        Iy => "iː",
        Ow => "oʊ",
        Oy => "ɔɪ",
        Uh => "ʊ",
        Uw => "uː",
        B => "b",
        Ch => "tʃ",
        D => "d",
        Dh => "ð",
        F => "f",
        G => "ɡ",
        Hh => "h",
        Jh => "dʒ",
        K => "k",
        L => "l",
        M => "m",
        N => "n",
        Ng => "ŋ",
        P => "p",
        R => "ɹ",
        S => "s",
        Sh => "ʃ",
        T => "t",
        Th => "θ",
        V => "v",
        W => "w",
        Y => "j",
        Z => "z",
        Zh => "ʒ",
    }
}

/// Tokens whose posteriors are summed (logsumexp) for a phone's entry in
/// `PhoneFeatures::mean_log_posteriors`. AH and ER have two; every other phone one.
pub fn posterior_tokens(p: Phoneme) -> Vec<&'static str> {
    match p {
        Phoneme::Ah => vec!["ə", "ʌ"],
        Phoneme::Er => vec!["ɚ", "ɜː"],
        other => vec![espeak_token(PhoneToken {
            phoneme: other,
            stress: None,
        })],
    }
}

/// Model vocabulary ids for every token the phone mapping uses.
#[derive(Debug, Clone)]
pub struct PhoneVocab {
    /// CTC blank (the tokenizer's pad token).
    pub blank: usize,
    /// Vocabulary size.
    pub size: usize,
    ids: HashMap<&'static str, usize>,
    /// For each phone in `Phoneme::ALL` order, the ids summed for its posterior.
    posterior_ids: Vec<Vec<usize>>,
}

impl PhoneVocab {
    /// Build from the model vocabulary (`labels[id]` is the token string).
    /// Fails if any token the mapping needs is missing.
    pub fn new(blank: usize, labels: &[String]) -> Result<Self, SpeechError> {
        let by_label: HashMap<&str, usize> = labels
            .iter()
            .enumerate()
            .map(|(i, l)| (l.as_str(), i))
            .collect();
        let mut ids = HashMap::new();
        let mut posterior_ids = Vec::with_capacity(39);
        for p in Phoneme::ALL {
            let mut v = Vec::new();
            for t in posterior_tokens(p) {
                let id = *by_label
                    .get(t)
                    .ok_or_else(|| SpeechError::MissingToken(t.to_owned()))?;
                ids.insert(t, id);
                v.push(id);
            }
            posterior_ids.push(v);
        }
        Ok(Self {
            blank,
            size: labels.len(),
            ids,
            posterior_ids,
        })
    }

    /// Vocabulary id of the expected token for `p`.
    pub fn target_id(&self, p: PhoneToken) -> usize {
        self.ids[espeak_token(p)]
    }

    /// Ids summed for the posterior of phone index `i` (into `Phoneme::ALL`).
    pub fn posterior_ids(&self, i: usize) -> &[usize] {
        &self.posterior_ids[i]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tok(s: &str) -> PhoneToken {
        s.parse().unwrap()
    }

    #[test]
    fn matches_gop_eval_token() {
        assert_eq!(espeak_token(tok("AH0")), "ə");
        assert_eq!(espeak_token(tok("AH1")), "ʌ");
        assert_eq!(espeak_token(tok("AH")), "ʌ");
        assert_eq!(espeak_token(tok("ER0")), "ɚ");
        assert_eq!(espeak_token(tok("ER2")), "ɜː");
        assert_eq!(espeak_token(tok("IY1")), "iː");
        assert_eq!(espeak_token(tok("R")), "ɹ");
        assert_eq!(espeak_token(tok("G")), "ɡ");
    }

    #[test]
    fn every_phone_has_posterior_tokens() {
        for p in Phoneme::ALL {
            assert!(!posterior_tokens(p).is_empty(), "{p}");
        }
        assert_eq!(posterior_tokens(Phoneme::T), vec!["t"]);
    }
}
