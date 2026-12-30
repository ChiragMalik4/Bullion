//! What a user says about themselves at registration, and what they accept.

use unicode_normalization::UnicodeNormalization as _;

use crate::DomainError;

/// The notice that a new user has to accept: `docs/PRIVACY_NOTICE_DRAFT.md`.
///
/// It is a draft without a legal review and must not be used for a public release (OQ-042).
/// A change of its text needs a new version here.
pub const NOTICE_VERSION: &str = "draft-3";

/// The watchlist that every user starts with (OQ-019).
pub const FIRST_WATCHLIST_NAME: &str = "Watchlist";

const MAX_CHARS: usize = 50;

/// The name a user chose to be shown. Optional, not unique, and personal data.
#[derive(Clone, PartialEq, Eq)]
pub struct UserName(String);

impl UserName {
    /// In Unicode normalisation form C, and otherwise exactly as entered. Refuses spaces at
    /// the ends, control characters, and characters that turn the direction of the text
    /// around, which could make a name look like another one or disturb what is next to it.
    /// Joiners are allowed: several Indian scripts need them.
    pub fn parse(text: &str) -> Result<Self, DomainError> {
        short_text("UserName", text).map(Self)
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// The text of a [`UserName`], or of something else that users write and read.
pub(crate) fn short_text(kind: &'static str, text: &str) -> Result<String, DomainError> {
    let text: String = text.nfc().collect();
    let turns = |c| matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}');
    let is_valid = (1..=MAX_CHARS).contains(&text.chars().count())
        && text.trim() == text
        && !text.chars().any(|c| c.is_control() || turns(c));
    if is_valid {
        Ok(text)
    } else {
        Err(DomainError::InvalidText { kind })
    }
}

/// Personal data, so not in logs.
impl std::fmt::Debug for UserName {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "UserName(hidden)")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_has_one_to_fifty_characters() {
        assert!(UserName::parse("").is_err());
        assert!(UserName::parse("A").is_ok());
        assert!(UserName::parse(&"अ".repeat(50)).is_ok());
        assert!(UserName::parse(&"a".repeat(51)).is_err());
        // Two code points as typed, one after normalisation.
        let name = UserName::parse(&"e\u{301}".repeat(50)).unwrap();
        assert_eq!(name.as_str(), "é".repeat(50));
    }

    #[test]
    fn indian_scripts_and_their_joiners_are_accepted() {
        for name in ["आशा राव", "ശ്രീ\u{200d}", "क्\u{200d}ष", "O'Neil-Rao Jr."]
        {
            assert_eq!(UserName::parse(name).unwrap().as_str(), name);
        }
    }

    #[test]
    fn what_could_disturb_other_text_is_refused() {
        for name in [
            " Asha",
            "Asha ",
            "\u{a0}Asha",
            "As\nha",
            "As\0ha",
            "As\u{7f}ha",
            "\u{202e}ahsA",
            "As\u{2066}ha",
        ] {
            assert!(UserName::parse(name).is_err(), "{name:?}");
        }
    }

    #[test]
    fn it_is_never_shown_in_debug_output() {
        let name = UserName::parse("Asha").unwrap();
        assert_eq!(format!("{name:?}"), "UserName(hidden)");
    }
}
