use application::ports::CodeHasher;
use domain::{CodeHash, CodePurpose, CodeSubject, EmailCode};
use hmac::{Hmac, KeyInit as _, Mac as _};
use sha2::Sha256;

use super::keys::{KeyProblem, read_secret};

/// HMAC-SHA-256 over a label, the purpose, the user and the code. Without the key, a stolen
/// database does not reveal the codes, although there are only a million.
pub struct HmacCodeHasher(Hmac<Sha256>);

/// Separates these hashes from anything else that might ever use the key.
const LABEL: &[u8] = b"bullion/email-code/v1\0";

impl HmacCodeHasher {
    /// `key` is 32 random bytes in base64url without padding.
    pub fn new(key: &str) -> Result<Self, KeyProblem> {
        let key = read_secret(key)?;
        Hmac::new_from_slice(&key)
            .map(Self)
            .map_err(|_| KeyProblem::Format)
    }

    /// Every part before the code has a fixed length, so no two inputs look the same.
    fn keyed(&self, subject: CodeSubject, code: &EmailCode) -> Hmac<Sha256> {
        let purpose = match subject.purpose {
            CodePurpose::VerifyEmail => 1,
            CodePurpose::ResetPassword => 2,
        };
        let mut mac = self.0.clone();
        mac.update(LABEL);
        mac.update(&[purpose]);
        mac.update(subject.user_id.as_uuid().as_bytes());
        mac.update(code.reveal().as_bytes());
        mac
    }
}

impl CodeHasher for HmacCodeHasher {
    fn hash(&self, subject: CodeSubject, code: &EmailCode) -> CodeHash {
        CodeHash::from_bytes(self.keyed(subject, code).finalize().into_bytes().into())
    }

    fn matches(&self, subject: CodeSubject, code: &EmailCode, stored: Option<&CodeHash>) -> bool {
        let expected = stored.map_or(&[0; 32], CodeHash::as_bytes);
        // `verify_slice` compares in constant time. Never compare the bytes in another way.
        let is_equal = self.keyed(subject, code).verify_slice(expected).is_ok();
        is_equal && stored.is_some()
    }
}

#[cfg(test)]
mod tests {
    use domain::UserId;
    use uuid::Uuid;

    use super::*;

    const KEY: &str = "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8";

    /// The expected value was computed with the crypto module of Node.js.
    #[test]
    fn the_hash_is_an_hmac_over_every_part() {
        let hasher = HmacCodeHasher::new(KEY).unwrap();
        let subject = CodeSubject {
            user_id: UserId::from_uuid(Uuid::from_u128(0x0123_4567_89ab_7def_8123_4567_89ab_cdef)),
            purpose: CodePurpose::ResetPassword,
        };
        let hash = hasher.hash(subject, &EmailCode::parse("004711").unwrap());
        let hex: String = hash.as_bytes().iter().map(|b| format!("{b:02x}")).collect();
        assert_eq!(
            hex,
            "4ae1b7d1b5b49c77d2ec85a3f0c7b686e47269ea2c95401d0435543581048f9c"
        );
    }

    #[test]
    fn another_key_gives_another_hash() {
        let other = "AQECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8";
        let subject = CodeSubject {
            user_id: UserId::from_uuid(Uuid::from_u128(1)),
            purpose: CodePurpose::VerifyEmail,
        };
        let code = EmailCode::parse("123456").unwrap();
        let hash = HmacCodeHasher::new(KEY).unwrap().hash(subject, &code);
        let other = HmacCodeHasher::new(other).unwrap();
        assert!(!other.matches(subject, &code, Some(&hash)));
    }
}
