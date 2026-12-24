use crate::DomainError;

/// The international identifier of a security issued in India: `IN`, nine letters or
/// digits, and a digit. The check digit itself is not verified.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Isin(String);

impl Isin {
    pub fn new(isin: impl Into<String>) -> Result<Self, DomainError> {
        let isin = isin.into();
        let valid = isin.len() == 12
            && isin.starts_with("IN")
            && isin
                .bytes()
                .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
            && isin.ends_with(|c: char| c.is_ascii_digit());
        if !valid {
            return Err(DomainError::InvalidIsin);
        }
        Ok(Self(isin))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn follows_the_indian_format() {
        assert_eq!(Isin::new("INE000A01010").unwrap().as_str(), "INE000A01010");
        for wrong in [
            "",
            "INE000A0101",
            "INE000A010100",
            "USE000A01010",
            "INE000a01010",
            "INE000A0101X",
            "INE000A-1010",
            "INE000Aé010",
        ] {
            assert_eq!(Isin::new(wrong), Err(DomainError::InvalidIsin), "{wrong}");
        }
    }
}
