//! The canonical phoneme inventory: the 39 CMU ARPAbet phones.
//!
//! This must stay identical to `content/phonemes.json` (owned by the content
//! lead). Lexical stress markers (`0`, `1`, `2`) are not part of the phoneme;
//! they are carried separately by [`Stress`] / [`PhoneToken`].

use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};

use crate::DomainError;

/// Broad class of a phoneme. Only vowels may carry a stress marker.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PhonemeKind {
    /// Monophthongs, diphthongs and rhotic `ER`.
    Vowel,
    /// Everything else.
    Consonant,
}

macro_rules! phonemes {
    ($( $variant:ident => $sym:literal, $kind:ident, $example:literal; )*) => {
        /// One of the 39 CMU ARPAbet phones. Serialised as the bare ARPAbet
        /// symbol (`"AA"`, `"TH"`, ...), without a stress digit.
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
        pub enum Phoneme {
            $(
                #[doc = concat!("ARPAbet `", $sym, "`, as in \"", $example, "\".")]
                #[serde(rename = $sym)]
                $variant,
            )*
        }

        impl Phoneme {
            /// Every phoneme in inventory order (alphabetical by symbol).
            pub const ALL: [Phoneme; 39] = [$(Phoneme::$variant,)*];

            /// The ARPAbet symbol, for example `"TH"`.
            pub const fn as_str(self) -> &'static str {
                match self {
                    $(Phoneme::$variant => $sym,)*
                }
            }

            /// Vowel or consonant.
            pub const fn kind(self) -> PhonemeKind {
                match self {
                    $(Phoneme::$variant => PhonemeKind::$kind,)*
                }
            }
        }

        impl FromStr for Phoneme {
            type Err = DomainError;

            fn from_str(s: &str) -> Result<Self, Self::Err> {
                match s {
                    $($sym => Ok(Phoneme::$variant),)*
                    _ => Err(DomainError::UnknownPhoneme(s.to_owned())),
                }
            }
        }
    };
}

phonemes! {
    Aa => "AA", Vowel, "odd";
    Ae => "AE", Vowel, "at";
    Ah => "AH", Vowel, "hut";
    Ao => "AO", Vowel, "ought";
    Aw => "AW", Vowel, "cow";
    Ay => "AY", Vowel, "hide";
    B => "B", Consonant, "be";
    Ch => "CH", Consonant, "cheese";
    D => "D", Consonant, "dee";
    Dh => "DH", Consonant, "thee";
    Eh => "EH", Vowel, "Ed";
    Er => "ER", Vowel, "hurt";
    Ey => "EY", Vowel, "ate";
    F => "F", Consonant, "fee";
    G => "G", Consonant, "green";
    Hh => "HH", Consonant, "he";
    Ih => "IH", Vowel, "it";
    Iy => "IY", Vowel, "eat";
    Jh => "JH", Consonant, "gee";
    K => "K", Consonant, "key";
    L => "L", Consonant, "lee";
    M => "M", Consonant, "me";
    N => "N", Consonant, "knee";
    Ng => "NG", Consonant, "ping";
    Ow => "OW", Vowel, "oat";
    Oy => "OY", Vowel, "toy";
    P => "P", Consonant, "pee";
    R => "R", Consonant, "read";
    S => "S", Consonant, "sea";
    Sh => "SH", Consonant, "she";
    T => "T", Consonant, "tea";
    Th => "TH", Consonant, "theta";
    Uh => "UH", Vowel, "hood";
    Uw => "UW", Vowel, "two";
    V => "V", Consonant, "vee";
    W => "W", Consonant, "we";
    Y => "Y", Consonant, "yield";
    Z => "Z", Consonant, "zee";
    Zh => "ZH", Consonant, "seizure";
}

impl Phoneme {
    /// True for vowels (the only phones that take a stress marker).
    pub const fn is_vowel(self) -> bool {
        matches!(self.kind(), PhonemeKind::Vowel)
    }
}

impl fmt::Display for Phoneme {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Lexical stress marker on a vowel, as in CMUdict (`IH1`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "u8", into = "u8")]
pub enum Stress {
    /// `0`: no stress.
    Unstressed,
    /// `1`: primary stress.
    Primary,
    /// `2`: secondary stress.
    Secondary,
}

impl Stress {
    /// The CMUdict digit (`0`, `1` or `2`).
    pub const fn digit(self) -> u8 {
        match self {
            Stress::Unstressed => 0,
            Stress::Primary => 1,
            Stress::Secondary => 2,
        }
    }
}

impl From<Stress> for u8 {
    fn from(s: Stress) -> u8 {
        s.digit()
    }
}

impl TryFrom<u8> for Stress {
    type Error = DomainError;

    fn try_from(d: u8) -> Result<Self, Self::Error> {
        match d {
            0 => Ok(Stress::Unstressed),
            1 => Ok(Stress::Primary),
            2 => Ok(Stress::Secondary),
            other => Err(DomainError::InvalidStress(other.to_string())),
        }
    }
}

/// A phone as written in a lexicon or item transcription: a phoneme plus an
/// optional stress digit (`"IH1"`, `"TH"`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct PhoneToken {
    /// The phoneme.
    pub phoneme: Phoneme,
    /// Stress marker; only ever `Some` on vowels.
    pub stress: Option<Stress>,
}

impl FromStr for PhoneToken {
    type Err = DomainError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let (sym, stress) = match s.as_bytes().last() {
            Some(&b) if b.is_ascii_digit() => {
                let stress = Stress::try_from(b - b'0')?;
                (&s[..s.len() - 1], Some(stress))
            }
            _ => (s, None),
        };
        let phoneme: Phoneme = sym.parse()?;
        if stress.is_some() && !phoneme.is_vowel() {
            return Err(DomainError::StressOnConsonant(s.to_owned()));
        }
        Ok(PhoneToken { phoneme, stress })
    }
}

impl fmt::Display for PhoneToken {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.stress {
            Some(s) => write!(f, "{}{}", self.phoneme, s.digit()),
            None => write!(f, "{}", self.phoneme),
        }
    }
}

/// Parse a space-separated transcription such as `"TH IH1 NG K"`.
pub fn parse_transcription(s: &str) -> Result<Vec<PhoneToken>, DomainError> {
    s.split_whitespace().map(str::parse).collect()
}
