use std::hash::{Hash, Hasher};

use idna::uts46::{AsciiDenyList, DnsLength, Hyphens, Uts46};

use super::policy::{EMAIL_LOCAL_MAX_BYTES, EMAIL_MAX_BYTES};
use crate::DomainError;

/// An email address, as entered and in the form used for comparison.
///
/// Two addresses are equal if they differ only in upper and lower case. The mail standard
/// would allow a server to tell `Asha` from `asha`; Bullion deliberately does not. Dots and
/// tags stay significant: `a.b@` and `ab@` are two people, and so are `a@` and `a+news@`.
#[derive(Clone)]
pub struct EmailAddress {
    original: String,
    canonical: String,
}

impl EmailAddress {
    /// Refuses what is not an address, and corrects nothing. The order of the checks is part
    /// of ADR-0010.
    pub fn parse(text: &str) -> Result<Self, DomainError> {
        canonical(text)
            .map(|canonical| Self {
                original: text.to_owned(),
                canonical,
            })
            .ok_or(DomainError::InvalidText {
                kind: "EmailAddress",
            })
    }

    /// Exactly as entered: for display and for sending.
    pub fn original(&self) -> &str {
        &self.original
    }

    /// For uniqueness, login and limits. Equals `lower(email)` in PostgreSQL.
    pub fn canonical(&self) -> &str {
        &self.canonical
    }
}

/// Personal data, so not in logs either.
impl std::fmt::Debug for EmailAddress {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "EmailAddress(hidden)")
    }
}

impl PartialEq for EmailAddress {
    fn eq(&self, other: &Self) -> bool {
        self.canonical == other.canonical
    }
}

impl Eq for EmailAddress {}

impl Hash for EmailAddress {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.canonical.hash(state);
    }
}

fn canonical(text: &str) -> Option<String> {
    if text.is_empty() || text.len() > EMAIL_MAX_BYTES {
        return None;
    }
    if !text.bytes().all(|byte| byte.is_ascii_graphic()) {
        return None;
    }
    let (local, domain) = text.split_once('@')?;
    if domain.contains('@') || !is_local_part(local) {
        return None;
    }
    let domain = domain.to_ascii_lowercase();
    if !is_domain(&domain) {
        return None;
    }
    Some(format!("{}@{domain}", local.to_ascii_lowercase()))
}

fn is_local_part(local: &str) -> bool {
    let allowed = |byte: u8| byte.is_ascii_alphanumeric() || b"!#$%&'*+-/=?^_`{|}~".contains(&byte);
    let is_atom = |atom: &str| !atom.is_empty() && atom.bytes().all(allowed);
    local.len() <= EMAIL_LOCAL_MAX_BYTES && local.split('.').all(is_atom)
}

fn is_domain(domain: &str) -> bool {
    let is_label = |label: &str| {
        let allowed = |byte: u8| byte.is_ascii_alphanumeric() || byte == b'-';
        (1..=63).contains(&label.len())
            && label.bytes().all(allowed)
            && !label.starts_with('-')
            && !label.ends_with('-')
    };
    if !domain.split('.').all(is_label) {
        return false;
    }
    let Some((_, last)) = domain.rsplit_once('.') else {
        return false;
    };
    if last.bytes().all(|byte| byte.is_ascii_digit()) {
        return false;
    }
    // Decodes every `xn--` label. A valid domain in its standard form comes back unchanged.
    let checked = Uts46::new().to_ascii(
        domain.as_bytes(),
        AsciiDenyList::STD3,
        Hyphens::Check,
        DnsLength::Verify,
    );
    checked.is_ok_and(|checked| checked == domain)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn is_valid(text: &str) -> bool {
        EmailAddress::parse(text).is_ok()
    }

    #[test]
    fn the_original_is_kept_and_only_case_is_ignored() {
        let parse = |text| EmailAddress::parse(text).unwrap();
        let address = parse("Asha.Rao+News@Example.COM");
        assert_eq!(address.original(), "Asha.Rao+News@Example.COM");
        assert_eq!(address.canonical(), "asha.rao+news@example.com");
        assert_eq!(address, parse("asha.rao+news@example.com"));
        for other in [
            "asharao+news@example.com",
            "asha.rao@example.com",
            "asha.rao+news@mail.example.com",
        ] {
            assert_ne!(address, parse(other), "{other}");
        }
        assert_eq!(format!("{address:?}"), "EmailAddress(hidden)");
    }

    #[test]
    fn nothing_is_corrected() {
        for wrong in [
            "",
            " a@example.com",
            "a@example.com ",
            "a@example.com\n",
            "a b@example.com",
            "a\u{0}@example.com",
            "é@example.com",
            "a@exämple.com",
            "a@münchen.de",
            "example.com",
            "@example.com",
            "a@",
            "a@b@example.com",
            "\"a b\"@example.com",
            "\"a\"@example.com",
            "a@[127.0.0.1]",
            "a@127.0.0.1",
            "a(comment)@example.com",
            "Asha <a@example.com>",
        ] {
            assert!(!is_valid(wrong), "{wrong:?}");
        }
    }

    #[test]
    fn the_local_part() {
        let longest = "a".repeat(64);
        for local in ["a", "a.b.c", "0", "!#$%&'*+-/=?^_`{|}~", &longest] {
            assert!(is_valid(&format!("{local}@example.com")), "{local}");
        }
        for local in [
            ".a",
            "a.",
            "a..b",
            ".",
            "a,b",
            "a:b",
            &(longest.clone() + "a"),
        ] {
            assert!(!is_valid(&format!("{local}@example.com")), "{local}");
        }
    }

    #[test]
    fn the_domain() {
        let label = "b".repeat(63);
        let long = format!("{label}.com");
        for domain in [
            "example.com",
            "a.b.c.example.in",
            "1.example.com",
            "a-b.co",
            &long,
        ] {
            assert!(is_valid(&format!("a@{domain}")), "{domain}");
        }
        for domain in [
            "localhost",
            "example.com.",
            ".example.com",
            "example..com",
            "-a.com",
            "a-.com",
            "a_b.com",
            "example.123",
            &format!("b{long}"),
        ] {
            assert!(!is_valid(&format!("a@{domain}")), "{domain}");
        }
    }

    #[test]
    fn the_whole_address_has_at_most_254_bytes() {
        let label = "b".repeat(62);
        let domain = format!("{label}.{label}.{label}.");
        let address = |tail: usize| format!("aaa@{domain}{}", "c".repeat(tail));
        let tail = 254 - address(0).len();
        assert_eq!(address(tail).len(), 254);
        assert!(tail <= 63 && is_valid(&address(tail)));
        // One more byte in the local part, so that only the total is too long.
        assert!(!is_valid(&format!("a{}", address(tail))));
    }

    /// Also checked by hand against the Unicode tables: ü, ü, рф, कॉम and ß.
    #[test]
    fn encoded_domains_are_decoded_and_checked() {
        for domain in [
            "xn--mnchen-3ya.de",
            "XN--MNCHEN-3YA.DE",
            "xn--bcher-kva.example",
            "example.xn--p1ai",
            "example.xn--11b4c3d",
            "xn--zca.de",
            "xn--ls8h.la",
        ] {
            assert!(is_valid(&format!("a@{domain}")), "{domain}");
        }
        for (domain, why) in [
            ("xn--.com", "empty"),
            ("xn--a.com", "cannot be decoded"),
            ("xn--99999999.com", "cannot be decoded"),
            ("xn--abc-.com", "only plain ASCII inside"),
            ("xn--mnchen-3ya-.de", "ends with a hyphen"),
            ("xn--a-ecp.ru", "not the standard form"),
            ("xn--0ca24w.com", "not the standard form"),
            ("ab--cd.com", "reserved for other encodings"),
        ] {
            assert!(!is_valid(&format!("a@{domain}")), "{domain}: {why}");
        }
    }
}
