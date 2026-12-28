use std::sync::LazyLock;

use thiserror::Error;
use unicode_normalization::UnicodeNormalization as _;

use super::policy::{PASSWORD_MAX_CHARS, PASSWORD_MAX_RAW_BYTES, PASSWORD_MIN_CHARS};
use super::secret::hidden;
use crate::EmailAddress;

/// Sorted by bytes. Made by `npm run blocklist:generate` from Bullion's own words. These are
/// NOT leaked passwords, of which it catches only a small part (ADR-0010).
static BLOCKLIST: LazyLock<Vec<&str>> =
    LazyLock::new(|| include_str!("blocklist.txt").lines().collect());

/// Why a password cannot be chosen.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum PasswordError {
    #[error("the password is too short")]
    TooShort,
    #[error("the password is too long")]
    TooLong,
    #[error("the password is too easy to guess")]
    TooCommon,
}

/// A password in Unicode normalisation form C, so that the same text is the same password on
/// every keyboard. Never trimmed, never cut, and upper and lower case stay as they are.
///
/// It is not removed from memory in any special way: whoever can read the memory of the
/// server can read passwords while they are used.
#[derive(Clone)]
pub struct Password(String);

hidden!(Password);

impl Password {
    /// A new password, which must follow the policy. Without `email`, because the address
    /// itself is not valid, everything else is checked; such a password must not be used.
    pub fn choose(text: &str, email: Option<&EmailAddress>) -> Result<Self, PasswordError> {
        let password = Self::enter(text)?;
        if password.0.chars().count() < PASSWORD_MIN_CHARS {
            return Err(PasswordError::TooShort);
        }
        // The whole password, not words within it.
        let compared: String = password.0.to_lowercase().nfc().collect();
        let is_listed = BLOCKLIST.binary_search(&compared.as_str()).is_ok();
        if is_listed || email.is_some_and(|email| compared == email.canonical()) {
            return Err(PasswordError::TooCommon);
        }
        Ok(password)
    }

    /// The password of a login. It may be one that could not be chosen today, so only the
    /// upper limit applies.
    pub fn enter(text: &str) -> Result<Self, PasswordError> {
        if text.len() > PASSWORD_MAX_RAW_BYTES {
            return Err(PasswordError::TooLong);
        }
        let password: String = text.nfc().collect();
        if password.chars().count() > PASSWORD_MAX_CHARS {
            return Err(PasswordError::TooLong);
        }
        Ok(Self(password))
    }

    /// Only for the hashing adapter.
    pub fn reveal(&self) -> &str {
        &self.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn choose(text: &str) -> Result<Password, PasswordError> {
        let email = EmailAddress::parse("Asha.Rao@Example.com").unwrap();
        Password::choose(text, Some(&email))
    }

    /// Not a repeated character, which can be on the list.
    fn of_length(chars: usize) -> String {
        "purple kettle ".chars().cycle().take(chars).collect()
    }

    #[test]
    fn length_is_counted_in_characters_after_normalisation() {
        assert_eq!(choose(&of_length(14)).unwrap_err(), PasswordError::TooShort);
        assert!(choose(&of_length(15)).is_ok());
        assert!(choose(&of_length(128)).is_ok());
        assert_eq!(choose(&of_length(129)).unwrap_err(), PasswordError::TooLong);
        // Four bytes each, so 60 and 512 bytes.
        assert_eq!(
            choose(&"🦀".repeat(14)).unwrap_err(),
            PasswordError::TooShort
        );
        assert!(choose(&"🦀".repeat(15)).is_ok());
        assert!(choose(&"🦀".repeat(128)).is_ok());
        // 28 characters as typed, 14 after normalisation.
        let decomposed = "e\u{301}".repeat(14);
        assert_eq!(choose(&decomposed).unwrap_err(), PasswordError::TooShort);
        assert!(choose(&"e\u{301}".repeat(128)).is_ok());
        assert_eq!(choose("").unwrap_err(), PasswordError::TooShort);
    }

    #[test]
    fn huge_input_is_refused_before_it_is_normalised() {
        // Would have only 128 characters after normalisation.
        let marks = "\u{1b06}".chars().cycle().take(128).collect::<String>();
        assert!(Password::enter(&marks).is_ok());
        assert!(Password::enter(&"a".repeat(2_049)).is_err());
        let within = "a\u{308}\u{304}".repeat(128);
        assert!(within.len() <= 2_048 && Password::enter(&within).is_ok());
        let beyond = "a\u{308}\u{304}".repeat(410);
        assert!(beyond.len() > 2_048 && Password::enter(&beyond).is_err());
    }

    #[test]
    fn one_text_is_one_password_and_nothing_else_changes() {
        let typed = "  Cafe\u{301} Crème BRÛLÉE  ";
        let password = choose(typed).unwrap();
        assert_eq!(password.reveal(), "  Café Crème BRÛLÉE  ");
        assert_eq!(Password::enter(typed).unwrap().reveal(), password.reveal());
        // Compatibility characters are not replaced: that would be another form.
        let ligature = "ﬁfteen letters here";
        assert_eq!(choose(ligature).unwrap().reveal(), ligature);
    }

    #[test]
    fn common_and_expected_passwords_are_refused() {
        for common in [
            "passwordpassword",
            "PasswordPassword",
            "1111111111111111",
            "bullionpassword",
            "This is my password",
            "asha.rao@example.com",
            "ASHA.RAO@EXAMPLE.COM",
        ] {
            assert_eq!(choose(common).unwrap_err(), PasswordError::TooCommon);
        }
        // Only the whole password counts, and there is no rule about its characters.
        for fine in [
            "passwordpassword on a hill",
            "my cat eats blue shoes",
            "zzzzzzzzzzzzzzzzzzzz",
            "asha.rao@example.com!",
        ] {
            assert!(choose(fine).is_ok(), "{fine}");
        }
    }

    #[test]
    fn everything_else_is_checked_without_an_address() {
        let choose = |text| Password::choose(text, None);
        assert_eq!(choose("short").unwrap_err(), PasswordError::TooShort);
        let common = choose("passwordpassword").unwrap_err();
        assert_eq!(common, PasswordError::TooCommon);
        assert!(choose("asha.rao@example.com").is_ok());
    }

    #[test]
    fn a_login_accepts_what_could_not_be_chosen_today() {
        assert!(Password::enter("short").is_ok());
        assert!(Password::enter("passwordpassword").is_ok());
        assert!(Password::enter(&of_length(129)).is_err());
    }

    /// Otherwise an entry could never be found.
    #[test]
    fn the_blocklist_has_the_compared_form() {
        assert!(BLOCKLIST.len() > 10_000);
        assert!(BLOCKLIST.is_sorted_by(|a, b| a < b));
        for entry in BLOCKLIST.iter() {
            let compared: String = entry.nfc().collect::<String>().to_lowercase();
            assert_eq!(*entry, compared);
            let chars = entry.chars().count();
            assert!((PASSWORD_MIN_CHARS..=PASSWORD_MAX_CHARS).contains(&chars));
        }
    }

    #[test]
    fn it_is_never_shown() {
        let shown = format!("{:?}", choose("my cat eats blue shoes").unwrap());
        assert_eq!(shown, "Password(hidden)");
    }
}
