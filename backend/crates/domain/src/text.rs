use crate::DomainError;

/// Defines a separate type for each kind of required text. Surrounding spaces are
/// refused rather than removed, so that two spellings of one key cannot exist.
macro_rules! required_text {
    ($($(#[$doc:meta])* $name:ident),+ $(,)?) => {$(
        $(#[$doc])*
        #[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
        pub struct $name(String);

        impl $name {
            pub fn new(text: impl Into<String>) -> Result<Self, DomainError> {
                let text = text.into();
                if text.is_empty() || text.trim() != text {
                    return Err(DomainError::InvalidText { kind: stringify!($name) });
                }
                Ok(Self(text))
            }

            pub fn as_str(&self) -> &str {
                &self.0
            }
        }
    )+};
}

required_text! {
    /// A name shown to users.
    DisplayName,
    /// A trading symbol, as the exchange writes it.
    Symbol,
    /// Identifies a company within one catalogue. Not a Bullion ID: the instrument
    /// sync assigns that.
    CompanyKey,
    /// A provider's own identifier for an instrument. Used only to resolve mappings,
    /// never as an instrument's identity.
    ProviderKey,
    /// Names one immutable set of charge rates.
    ChargeScheduleVersion,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn must_have_content_and_no_outer_spaces() {
        for text in ["", " ", " NSE", "NSE\n"] {
            assert_eq!(
                Symbol::new(text),
                Err(DomainError::InvalidText { kind: "Symbol" })
            );
        }
        assert_eq!(Symbol::new("M&M").unwrap().as_str(), "M&M");
        assert!(DisplayName::new("Example Industries Ltd").is_ok());
    }
}
