use application::ports::{SecretError, SecretGenerator};
use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use domain::{EmailCode, RefreshToken, RefreshTokenHash};
use sha2::{Digest as _, Sha256};

/// Random bytes from the operating system. The only place in Bullion that asks for them.
#[expect(
    clippy::disallowed_methods,
    reason = "this adapter is the only source of secrets"
)]
pub fn random<const N: usize>() -> Result<[u8; N], SecretError> {
    let mut bytes = [0; N];
    getrandom::fill(&mut bytes).map_err(|_| SecretError)?;
    Ok(bytes)
}

/// Makes refresh tokens and email codes from the random values of the operating system.
#[derive(Debug, Clone, Copy, Default)]
pub struct SystemSecrets;

impl SecretGenerator for SystemSecrets {
    fn refresh_token(&self) -> Result<RefreshToken, SecretError> {
        let text = URL_SAFE_NO_PAD.encode(random::<32>()?);
        RefreshToken::parse(&text).map_err(|_| SecretError)
    }

    fn refresh_token_hash(&self, token: &RefreshToken) -> RefreshTokenHash {
        RefreshTokenHash::from_bytes(Sha256::digest(token.reveal()).into())
    }

    fn email_code(&self) -> Result<EmailCode, SecretError> {
        code_from(|| random().map(u32::from_le_bytes))
    }
}

fn code_from(mut draw: impl FnMut() -> Result<u32, SecretError>) -> Result<EmailCode, SecretError> {
    // One draw in 4,400 is not usable. A hundred in a row means a broken source.
    for _ in 0..100 {
        if let Some(code) = EmailCode::from_random(draw()?) {
            return Ok(code);
        }
    }
    Err(SecretError)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_refresh_token_is_hashed_with_sha256() {
        // The SHA-256 of 43 times the letter a, computed with sha256sum.
        let token = RefreshToken::parse(&"a".repeat(43)).unwrap();
        let hash = SystemSecrets.refresh_token_hash(&token);
        let hex: String = hash.as_bytes().iter().map(|b| format!("{b:02x}")).collect();
        assert_eq!(
            hex,
            "66d34fba71f8f450f7e45598853e53bfc23bbd129027cbb131a2f4ffd7878cd0"
        );
    }

    #[test]
    fn an_unusable_draw_is_repeated_but_not_forever() {
        let mut draws = [u32::MAX, 4_294_000_000, 1_000_007].into_iter();
        let code = code_from(|| draws.next().ok_or(SecretError)).unwrap();
        assert_eq!(code.reveal(), "000007");
        assert!(code_from(|| Ok(u32::MAX)).is_err());
        assert!(code_from(|| Err(SecretError)).is_err());
    }

    /// Notices a generator with a bias of a few percent. The rule itself is tested in `domain`.
    #[test]
    fn codes_are_spread_evenly() {
        let mut first_digits = [0_u32; 10];
        for _ in 0..100_000 {
            let code = SystemSecrets.email_code().unwrap();
            first_digits[usize::from(code.reveal().as_bytes()[0] - b'0')] += 1;
        }
        // Ten standard deviations around 10,000: fails by chance less than once in 10^20 runs.
        assert!(
            first_digits.iter().all(|n| (9_050..=10_950).contains(n)),
            "{first_digits:?}"
        );
    }
}
