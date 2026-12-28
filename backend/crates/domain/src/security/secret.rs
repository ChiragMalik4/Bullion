use crate::DomainError;

/// Defines a type for text that no output may contain. It has no `Display`, its `Debug`
/// hides the content, and there is no `==`.
macro_rules! secret_text {
    ($($(#[$doc:meta])* $name:ident),+ $(,)?) => {$(
        $(#[$doc])*
        #[derive(Clone)]
        pub struct $name(String);

        impl $name {
            /// Only for the place that needs it.
            pub fn reveal(&self) -> &str {
                &self.0
            }
        }

        crate::security::secret::hidden!($name);
    )+};
}

/// Implements a `Debug` without the content.
macro_rules! hidden {
    ($name:ident) => {
        impl std::fmt::Debug for $name {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                write!(f, concat!(stringify!($name), "(hidden)"))
            }
        }
    };
}
pub(crate) use hidden;

secret_text! {
    /// A signed access token. Its content can be read by anyone who has it.
    AccessToken,
    /// The stored form of a password, with its salt and cost.
    PasswordHash,
    /// Keeps a session alive. Random, and stored only as a [`RefreshTokenHash`].
    RefreshToken,
}

impl AccessToken {
    /// Only the adapter that signs tokens makes one.
    pub const fn from_signed(token: String) -> Self {
        Self(token)
    }
}

impl PasswordHash {
    /// The hashing adapter checks the format when it uses the hash.
    pub const fn from_stored(hash: String) -> Self {
        Self(hash)
    }
}

/// The characters of 256 random bits in base64url, without padding.
const REFRESH_TOKEN_CHARS: usize = 43;

impl RefreshToken {
    pub fn parse(text: &str) -> Result<Self, DomainError> {
        let allowed = |byte: u8| byte.is_ascii_alphanumeric() || b"-_".contains(&byte);
        if text.len() != REFRESH_TOKEN_CHARS || !text.bytes().all(allowed) {
            let kind = "RefreshToken";
            return Err(DomainError::InvalidText { kind });
        }
        Ok(Self(text.to_owned()))
    }
}

/// The SHA-256 of a refresh token. The token has 256 random bits, so a plain hash cannot be
/// guessed back.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct RefreshTokenHash([u8; 32]);

impl RefreshTokenHash {
    pub const fn from_bytes(hash: [u8; 32]) -> Self {
        Self(hash)
    }

    pub const fn as_bytes(&self) -> &[u8; 32] {
        &self.0
    }
}

hidden!(RefreshTokenHash);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_secret_is_in_the_debug_output() {
        let token = "q".repeat(43);
        let shown = [
            format!("{:?}", AccessToken::from_signed("qqqq".into())),
            format!("{:#?}", PasswordHash::from_stored("qqqq".into())),
            format!("{:?}", RefreshToken::parse(&token).unwrap()),
            format!("{:?}", RefreshTokenHash::from_bytes([113; 32])),
        ];
        for text in shown {
            assert!(text.ends_with("(hidden)"), "{text}");
            assert!(!text.contains("qq") && !text.contains("113"), "{text}");
        }
    }

    #[test]
    fn a_refresh_token_has_one_form() {
        let valid = format!("{}-_", "aZ9".repeat(14).split_at(41).0);
        assert_eq!(RefreshToken::parse(&valid).unwrap().reveal(), valid);
        for wrong in [
            String::new(),
            "a".repeat(42),
            "a".repeat(44),
            "a".repeat(42) + "=",
            "a".repeat(42) + "+",
            "a".repeat(42) + " ",
            "a".repeat(41) + "é",
        ] {
            assert!(RefreshToken::parse(&wrong).is_err(), "{wrong}");
        }
    }
}
