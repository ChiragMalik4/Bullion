use std::sync::Arc;

use application::ports::{AccessTokenError, AccessTokens, Clock};
use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use domain::policy::{ACCESS_TOKEN_MAX_BYTES, EXTRA_KEY_MAX_LIFETIME};
use domain::{AccessClaims, AccessToken, SessionId, TokenId, UserId};
use ed25519_dalek::{Signature, Signer as _, SigningKey, VerifyingKey};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};
use thiserror::Error;
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;
use tracing::warn;
use uuid::Uuid;

use super::keys::{KeyProblem, read_bytes, read_secret};

/// The name of RFC 9864. The older name `EdDSA` is deprecated and not accepted.
const ALGORITHM: &str = "Ed25519";
const TYPE: &str = "bullion-access+jwt";
const ISSUER: &str = "bullion";
const AUDIENCE: &str = "bullion-api";

/// Access tokens as JWTs in the compact form of RFC 7515, signed with Ed25519 (RFC 8037).
///
/// There is one key format, one algorithm and one form of token. Nothing in a token can choose
/// anything else: a header may only name one of the keys below.
pub struct Ed25519AccessTokens {
    signing: SigningKey,
    /// The encoded header of every token that this server issues.
    header: String,
    accepted: Vec<AcceptedKey>,
    clock: Arc<dyn Clock>,
}

struct AcceptedKey {
    id: String,
    key: VerifyingKey,
    /// For the key of an earlier or a coming server. Refused from this time on.
    until: Option<OffsetDateTime>,
}

/// Which of the two settings cannot be used.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum AccessTokenKeyError {
    #[error("the signing key is {0}")]
    Signing(KeyProblem),
    #[error("an extra public key is {0}")]
    Extra(KeyProblem),
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Header {
    alg: String,
    kid: String,
    typ: String,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Claims {
    iss: String,
    aud: String,
    sub: String,
    sid: String,
    jti: String,
    iat: i64,
    exp: i64,
}

impl Ed25519AccessTokens {
    /// `signing_key` is 32 random bytes in base64url without padding.
    ///
    /// `extra_public_keys` are the public keys of other servers whose tokens are still, or
    /// already, accepted: `<key>@<time>`, separated by commas. The time says when it ends, at
    /// most a day from now. One that has already ended is ignored.
    pub fn new(
        signing_key: &str,
        extra_public_keys: Option<&str>,
        clock: Arc<dyn Clock>,
    ) -> Result<Self, AccessTokenKeyError> {
        let secret = read_secret(signing_key).map_err(AccessTokenKeyError::Signing)?;
        let signing = SigningKey::from_bytes(&secret);
        let own = signing.verifying_key();
        let id = key_id(&own);
        let header = Header {
            alg: ALGORITHM.to_owned(),
            kid: id.clone(),
            typ: TYPE.to_owned(),
        };
        let mut accepted = vec![AcceptedKey {
            id,
            key: own,
            until: None,
        }];
        let now = clock.now();
        for entry in extra_public_keys.into_iter().flat_map(|all| all.split(',')) {
            let key = read_extra(entry, now).map_err(AccessTokenKeyError::Extra)?;
            if accepted.iter().any(|known| known.id == key.id) {
                return Err(AccessTokenKeyError::Extra(KeyProblem::Repeated));
            }
            accepted.push(key);
        }
        accepted.retain(|key| {
            let has_ended = key.until.is_some_and(|until| now >= until);
            if has_ended {
                warn!(
                    key_id = key.id,
                    "an extra public key has ended and can be removed"
                );
            }
            !has_ended
        });
        Ok(Self {
            signing,
            header: encode(&header),
            accepted,
            clock,
        })
    }
}

/// The parts of the extra keys that are in the settings.
fn read_extra(entry: &str, now: OffsetDateTime) -> Result<AcceptedKey, KeyProblem> {
    let (key, until) = entry.split_once('@').ok_or(KeyProblem::Format)?;
    let key = VerifyingKey::from_bytes(&read_bytes(key)?).map_err(|_| KeyProblem::Format)?;
    if key.is_weak() {
        return Err(KeyProblem::NotSecret);
    }
    let until = OffsetDateTime::parse(until, &Rfc3339).map_err(|_| KeyProblem::Format)?;
    if until > now + EXTRA_KEY_MAX_LIFETIME {
        return Err(KeyProblem::ValidTooLong);
    }
    Ok(AcceptedKey {
        id: key_id(&key),
        key,
        until: Some(until),
    })
}

/// The JWK thumbprint of RFC 7638, for a key of RFC 8037.
fn key_id(key: &VerifyingKey) -> String {
    let x = URL_SAFE_NO_PAD.encode(key.as_bytes());
    let jwk = format!(r#"{{"crv":"Ed25519","kty":"OKP","x":"{x}"}}"#);
    URL_SAFE_NO_PAD.encode(Sha256::digest(jwk))
}

/// Text and numbers always have a JSON form, so the alternative never happens; an empty part
/// would be refused by every check.
fn encode(part: &impl Serialize) -> String {
    URL_SAFE_NO_PAD.encode(serde_json::to_vec(part).unwrap_or_default())
}

/// Reads one part of a token: strict base64url, then one JSON object without unknown, missing
/// or repeated members.
fn decode<T: DeserializeOwned>(part: &str) -> Option<T> {
    let json = URL_SAFE_NO_PAD.decode(part).ok()?;
    // Serde would also accept an array with the values in the right order.
    if json.first() != Some(&b'{') {
        return None;
    }
    serde_json::from_slice(&json).ok()
}

/// Only the usual form, with hyphens and in lower case.
fn read_uuid(text: &str) -> Option<Uuid> {
    let id = Uuid::try_parse(text).ok()?;
    (id.to_string() == text).then_some(id)
}

impl Claims {
    fn read(self) -> Option<AccessClaims> {
        if self.iss != ISSUER || self.aud != AUDIENCE {
            return None;
        }
        let claims = AccessClaims::from_timestamp(
            UserId::from_uuid(read_uuid(&self.sub)?),
            SessionId::from_uuid(read_uuid(&self.sid)?),
            TokenId::from_uuid(read_uuid(&self.jti)?),
            self.iat,
        );
        (claims.expires_at() == self.exp).then_some(claims)
    }
}

impl Ed25519AccessTokens {
    /// The claims of a token that one of the accepted keys has signed. The order of the checks
    /// is part of ADR-0010: nothing in the claims is read before the signature is right.
    fn read(&self, token: &str, now: OffsetDateTime) -> Option<AccessClaims> {
        if token.len() > ACCESS_TOKEN_MAX_BYTES {
            return None;
        }
        let (signed, signature) = token.rsplit_once('.')?;
        let (header, claims) = signed.split_once('.')?;
        let signature = URL_SAFE_NO_PAD.decode(signature).ok()?;
        let signature = Signature::from_slice(&signature).ok()?;
        let header: Header = decode(header)?;
        if header.alg != ALGORITHM || header.typ != TYPE {
            return None;
        }
        let accepted = self.accepted.iter().find(|key| key.id == header.kid)?;
        if accepted.until.is_some_and(|until| now >= until) {
            return None;
        }
        accepted
            .key
            .verify_strict(signed.as_bytes(), &signature)
            .ok()?;
        decode::<Claims>(claims)?.read()
    }
}

impl AccessTokens for Ed25519AccessTokens {
    fn issue(&self, claims: &AccessClaims) -> AccessToken {
        let claims = encode(&Claims {
            iss: ISSUER.to_owned(),
            aud: AUDIENCE.to_owned(),
            sub: claims.user_id.to_string(),
            sid: claims.session_id.to_string(),
            jti: claims.token_id.to_string(),
            iat: claims.issued_at(),
            exp: claims.expires_at(),
        });
        let signed = format!("{}.{claims}", self.header);
        let signature = self.signing.sign(signed.as_bytes()).to_bytes();
        let signature = URL_SAFE_NO_PAD.encode(signature);
        AccessToken::from_signed(format!("{signed}.{signature}"))
    }

    fn verify(&self, token: &str) -> Result<AccessClaims, AccessTokenError> {
        let now = self.clock.now();
        let claims = self.read(token, now).ok_or(AccessTokenError::Invalid)?;
        if claims.is_premature(now) {
            return Err(AccessTokenError::Invalid);
        }
        if claims.is_expired(now) {
            return Err(AccessTokenError::Expired);
        }
        Ok(claims)
    }
}

#[cfg(test)]
mod tests {
    use application::test_support::fakes::FixedClock;
    use time::Duration;

    use super::*;

    /// Keys for tests only.
    const KEY: &str = "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8";
    const OTHER: &str = "AQECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8";

    fn now() -> OffsetDateTime {
        OffsetDateTime::from_unix_timestamp(1_798_425_600).unwrap()
    }

    fn clock() -> Arc<FixedClock> {
        Arc::new(FixedClock::new(now()))
    }

    fn tokens(key: &str, extra: Option<&str>) -> Ed25519AccessTokens {
        Ed25519AccessTokens::new(key, extra, clock()).unwrap()
    }

    fn public(key: &str) -> String {
        let key = SigningKey::from_bytes(&read_secret(key).unwrap());
        URL_SAFE_NO_PAD.encode(key.verifying_key().as_bytes())
    }

    fn claims() -> AccessClaims {
        let id = Uuid::from_u128(0x0123_4567_89ab_7def_8123_4567_89ab_cdef);
        AccessClaims::new(
            UserId::from_uuid(id),
            SessionId::from_uuid(Uuid::from_u128(2)),
            TokenId::from_uuid(Uuid::from_u128(3)),
            now(),
        )
    }

    fn json(part: &str) -> String {
        String::from_utf8(URL_SAFE_NO_PAD.decode(part).unwrap()).unwrap()
    }

    /// Any header and claims, properly signed with the key.
    fn sign(header: &str, claims: &str) -> String {
        let key = SigningKey::from_bytes(&read_secret(KEY).unwrap());
        let signed = [header, claims]
            .map(|part| URL_SAFE_NO_PAD.encode(part))
            .join(".");
        let signature = URL_SAFE_NO_PAD.encode(key.sign(signed.as_bytes()).to_bytes());
        format!("{signed}.{signature}")
    }

    /// The key, thumbprint and signature of RFC 8037, appendix A.
    #[test]
    fn matches_the_published_example() {
        let secret = read_bytes("nWGxne_9WmC6hEr0kuwsxERJxWl7MmkZcDusAxyuf2A").unwrap();
        let key = SigningKey::from_bytes(&secret);
        let id = key_id(&key.verifying_key());
        assert_eq!(id, "kPrK_qmxVWaYVA9wwBF6Iuo3vVzz7TxHCTwXBygrS4k");
        let signature = key.sign(b"eyJhbGciOiJFZERTQSJ9.RXhhbXBsZSBvZiBFZDI1NTE5IHNpZ25pbmc");
        assert_eq!(
            URL_SAFE_NO_PAD.encode(signature.to_bytes()),
            "hgyY0il_MGCjP0JzlnLWG1PPOt7-09PGcvMg3AIbQR6dWbhijcNR4ki4iylGjg5BhVsPt9g7sVvpAr_MuM0KAg"
        );
    }

    /// The signature was made with the crypto module of Node.js. Ed25519 is deterministic, so
    /// an independent implementation gives exactly the same token.
    #[test]
    fn a_token_has_exactly_this_form() {
        let token = tokens(KEY, None).issue(&claims());
        let token = token.reveal();
        let parts: Vec<_> = token.split('.').collect();
        assert_eq!(parts.len(), 3);
        assert_eq!(
            json(parts[0]),
            r#"{"alg":"Ed25519","kid":"1IG2tMH7J2wbJZnOf8LJzQitKf7LMvoAElsuDMVM54Y","typ":"bullion-access+jwt"}"#
        );
        assert_eq!(
            json(parts[1]),
            r#"{"iss":"bullion","aud":"bullion-api","sub":"01234567-89ab-7def-8123-456789abcdef","sid":"00000000-0000-0000-0000-000000000002","jti":"00000000-0000-0000-0000-000000000003","iat":1798425600,"exp":1798426500}"#
        );
        assert_eq!(
            parts[2],
            "WaYD0Y6r94pAgSndGtwc_CC9WjapVehzVMsu4X_dNC6ivrLhJW6VaTcwdfjgbIzgZEyCXuw1hiA1bAkRVJ6FAQ"
        );
        assert!(token.len() < 500);
    }

    #[test]
    fn another_header_is_refused_although_it_is_signed() {
        let tokens = tokens(KEY, None);
        let good = tokens.issue(&claims());
        let parts: Vec<_> = good.reveal().split('.').map(str::to_owned).collect();
        let (header, body) = (json(&parts[0]), json(&parts[1]));
        assert_eq!(sign(&header, &body), good.reveal());
        let id = key_id(&tokens.signing.verifying_key());
        let changed = |from: &str, to: &str| {
            let changed = header.replace(from, to);
            assert_ne!(changed, header, "{from}");
            changed
        };
        for wrong in [
            changed("Ed25519", "none"),
            changed("Ed25519", "EdDSA"),
            changed("Ed25519", "ed25519"),
            changed("Ed25519", "HS256"),
            changed("Ed25519", "RS256"),
            changed("bullion-access+jwt", "JWT"),
            changed(&id, "another"),
            changed(&id, ""),
            changed("{", r#"{"crit":["exp"],"#),
            changed("{", r#"{"jwk":{},"#),
            changed("{", r#"{"jku":"https://example.com","#),
            changed("{", r#"{"alg":"none","#),
            changed(r#","typ":"bullion-access+jwt""#, ""),
            changed(r#""alg":"Ed25519","#, ""),
            format!(r#"["Ed25519","{id}","bullion-access+jwt"]"#),
            format!("{header}{header}"),
            format!(" {header}"),
            String::new(),
            "null".to_owned(),
        ] {
            let found = tokens.verify(&sign(&wrong, &body));
            assert_eq!(found, Err(AccessTokenError::Invalid), "{wrong}");
        }
    }

    #[test]
    fn other_claims_are_refused_although_they_are_signed() {
        let tokens = tokens(KEY, None);
        let good = tokens.issue(&claims());
        let parts: Vec<_> = good.reveal().split('.').map(str::to_owned).collect();
        let (header, body) = (json(&parts[0]), json(&parts[1]));
        let changed = |from: &str, to: &str| {
            let changed = body.replace(from, to);
            assert_ne!(changed, body, "{from}");
            changed
        };
        for wrong in [
            changed(r#""iss":"bullion""#, r#""iss":"other""#),
            changed("bullion-api", "other-api"),
            changed(r#""bullion-api""#, r#"["bullion-api"]"#),
            changed("1798426500", "1798426501"),
            changed("1798426500", "9999999999"),
            changed("1798425600", "1798425600.0"),
            changed("1798425600", r#""1798425600""#),
            changed("89abcdef", "89ABCDEF"),
            changed(
                "01234567-89ab-7def-8123-456789abcdef",
                "0123456789ab7def8123456789abcdef",
            ),
            changed("01234567-89ab-7def-8123-456789abcdef", "asha"),
            changed("{", r#"{"admin":true,"#),
            changed("{", r#"{"iss":"bullion","#),
            changed(r#""iss":"bullion","#, ""),
            changed(r#""aud":"bullion-api","#, ""),
            changed(r#""jti":"00000000-0000-0000-0000-000000000003","#, ""),
            changed(r#","exp":1798426500"#, ""),
            changed("}", "} "),
            String::new(),
        ] {
            // Spaces after an object are valid JSON, and the token is signed as it is.
            let expected = wrong.ends_with("} ").then(claims);
            let found = tokens.verify(&sign(&header, &wrong)).ok();
            assert_eq!(found, expected, "{wrong}");
        }
        // Would overflow if it were added carelessly.
        let huge = changed("1798425600", &i64::MAX.to_string());
        let huge = huge.replace("1798426500", &i64::MAX.to_string());
        assert_eq!(
            tokens.verify(&sign(&header, &huge)),
            Err(AccessTokenError::Invalid)
        );
    }

    #[test]
    fn a_long_or_malformed_token_is_refused() {
        let tokens = tokens(KEY, None);
        let good = tokens.issue(&claims()).reveal().to_owned();
        let parts: Vec<_> = good.split('.').collect();
        let (header, body) = (json(parts[0]), json(parts[1]));
        // Valid, only filled up with spaces to exactly 1,024 bytes or a little more.
        let filled = |spaces: usize| sign(&header, &(body.clone() + &" ".repeat(spaces)));
        let base64 = |bytes: usize| (bytes * 4).div_ceil(3);
        let fixed = parts[0].len() + parts[2].len() + 2;
        let fits = |spaces: &usize| fixed + base64(body.len() + spaces) <= 1_024;
        let most = (0..900).take_while(fits).count() - 1;
        let longest = filled(most);
        assert!(longest.len() >= 1_023 && tokens.verify(&longest).is_ok());
        let too_long = filled(most + 1);
        assert!(too_long.len() <= 1_026 && tokens.verify(&too_long).is_err());
        for wrong in [
            format!("{}.{}", parts[0], parts[1]),
            format!("{good}.{}", parts[2]),
            format!("{}..{}", parts[0], parts[2]),
            format!("{}.{}.", parts[0], parts[1]),
            format!("{good}="),
            good.replace('.', ".."),
            format!("Bearer {good}"),
            "é".repeat(100),
        ] {
            assert_eq!(
                tokens.verify(&wrong),
                Err(AccessTokenError::Invalid),
                "{wrong}"
            );
        }
    }

    #[test]
    fn a_key_can_be_replaced_without_refusing_its_tokens() {
        let old = tokens(OTHER, None).issue(&claims());
        assert!(tokens(KEY, None).verify(old.reveal()).is_err());

        let extra = format!("{}@2026-12-28T02:52:00Z", public(OTHER));
        let clock = clock();
        let end = OffsetDateTime::parse("2026-12-28T02:52:00Z", &Rfc3339).unwrap();
        assert_eq!(
            end - now(),
            Duration::minutes(12),
            "inside the life of the token"
        );
        let new = Ed25519AccessTokens::new(KEY, Some(&extra), clock.clone()).unwrap();
        let own = new.issue(&claims());
        assert_eq!(new.verify(old.reveal()), Ok(claims()));
        clock.set(end - Duration::microseconds(1));
        assert_eq!(new.verify(old.reveal()), Ok(claims()));
        // Exactly then, without a restart, and only for that key.
        clock.set(end);
        assert_eq!(new.verify(old.reveal()), Err(AccessTokenError::Invalid));
        assert_eq!(new.verify(own.reveal()), Ok(claims()));
    }

    #[test]
    fn unusable_keys_are_refused() {
        let new =
            |key: &str, extra: Option<&str>| Ed25519AccessTokens::new(key, extra, clock()).err();
        let signing = |problem| Some(AccessTokenKeyError::Signing(problem));
        assert_eq!(new("", None), signing(KeyProblem::Format));
        assert_eq!(
            new("nWGxne_9WmC6hEr0kuwsxERJxWl7MmkZcDusAxyuf2A", None),
            signing(KeyProblem::NotSecret)
        );
        let extra = |text: &str| match new(KEY, Some(text)) {
            Some(AccessTokenKeyError::Extra(problem)) => Some(problem),
            other => {
                assert_eq!(other, None);
                None
            }
        };
        let (own, other) = (public(KEY), public(OTHER));
        let day_later = "2026-12-29T02:40:00Z";
        assert_eq!(extra(&format!("{other}@{day_later}")), None);
        // Long over, so only ignored.
        assert_eq!(extra(&format!("{other}@2026-12-01T00:00:00Z")), None);
        assert_eq!(
            extra(&format!("{other}@2026-12-29T02:40:01Z")),
            Some(KeyProblem::ValidTooLong)
        );
        assert_eq!(
            extra(&format!("{own}@{day_later}")),
            Some(KeyProblem::Repeated)
        );
        assert_eq!(
            extra(&format!("{other}@{day_later},{other}@{day_later}")),
            Some(KeyProblem::Repeated)
        );
        // The point with the order 1, for which signatures can be forged.
        let weak = URL_SAFE_NO_PAD.encode([&[1][..], &[0; 31]].concat());
        assert_eq!(
            extra(&format!("{weak}@{day_later}")),
            Some(KeyProblem::NotSecret)
        );
        // Not a point of the curve.
        let none = URL_SAFE_NO_PAD.encode([&[2][..], &[0; 31]].concat());
        for wrong in [
            String::new(),
            other.clone(),
            format!("{other}@"),
            format!("{other}@tomorrow"),
            format!("{other}@2026-12-29"),
            format!("{other}@{day_later},"),
            format!("{other}@{day_later}, {other}@{day_later}"),
            format!("{none}@{day_later}"),
            format!("@{day_later}"),
        ] {
            assert_eq!(extra(&wrong), Some(KeyProblem::Format), "{wrong}");
        }
    }
}
