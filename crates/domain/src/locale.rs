//! UI locales (P3-FE-2). `en` is the source; the others are machine-drafted
//! and flagged for native-speaker review.

use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};

/// A supported UI locale (BCP 47). Matches OpenAPI `UiLocale`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum UiLocale {
    /// English (source strings).
    #[default]
    #[serde(rename = "en")]
    En,
    /// Simplified Chinese.
    #[serde(rename = "zh-Hans")]
    ZhHans,
    /// Traditional Chinese.
    #[serde(rename = "zh-Hant")]
    ZhHant,
    /// Japanese.
    #[serde(rename = "ja")]
    Ja,
    /// Korean.
    #[serde(rename = "ko")]
    Ko,
    /// Vietnamese.
    #[serde(rename = "vi")]
    Vi,
    /// Hindi.
    #[serde(rename = "hi")]
    Hi,
}

impl UiLocale {
    /// Every locale.
    pub const ALL: [UiLocale; 7] = [
        UiLocale::En,
        UiLocale::ZhHans,
        UiLocale::ZhHant,
        UiLocale::Ja,
        UiLocale::Ko,
        UiLocale::Vi,
        UiLocale::Hi,
    ];

    /// The BCP 47 tag.
    pub const fn as_str(self) -> &'static str {
        match self {
            UiLocale::En => "en",
            UiLocale::ZhHans => "zh-Hans",
            UiLocale::ZhHant => "zh-Hant",
            UiLocale::Ja => "ja",
            UiLocale::Ko => "ko",
            UiLocale::Vi => "vi",
            UiLocale::Hi => "hi",
        }
    }

    /// Default UI locale for a learner's L1 code (`yue` reads Traditional Chinese).
    pub fn for_l1(l1: &str) -> UiLocale {
        match l1 {
            "zh" => UiLocale::ZhHans,
            "yue" => UiLocale::ZhHant,
            "ja" => UiLocale::Ja,
            "ko" => UiLocale::Ko,
            "vi" => UiLocale::Vi,
            "hi" => UiLocale::Hi,
            _ => UiLocale::En,
        }
    }
}

impl fmt::Display for UiLocale {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for UiLocale {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        UiLocale::ALL
            .into_iter()
            .find(|l| l.as_str().eq_ignore_ascii_case(s))
            .ok_or_else(|| format!("unsupported UI locale {s:?}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_and_maps_l1() {
        for l in UiLocale::ALL {
            assert_eq!(l.as_str().parse::<UiLocale>().unwrap(), l);
            let json = serde_json::to_string(&l).unwrap();
            assert_eq!(json, format!("\"{}\"", l.as_str()));
        }
        assert_eq!(UiLocale::for_l1("yue"), UiLocale::ZhHant);
        assert_eq!(UiLocale::for_l1("fr"), UiLocale::En);
    }
}
