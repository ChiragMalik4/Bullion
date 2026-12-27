//! Passwords, access tokens, secrets and codes.

use std::collections::HashSet;
use std::sync::Arc;

use domain::{
    AccessClaims, CodePurpose, CodeSubject, EmailCode, Password, PasswordHash, SessionId, TokenId,
    UserId,
};
use time::Duration;
use uuid::Uuid;

use crate::ports::{
    AccessTokenError, AccessTokens, Clock as _, CodeHasher, PasswordCheck, PasswordHasher,
    PasswordHasherError, SecretGenerator,
};
use crate::test_support::fakes::FixedClock;

/// The adapters to test. The tokens must use this clock.
pub struct SecurityPorts {
    pub clock: Arc<FixedClock>,
    pub passwords: Arc<dyn PasswordHasher>,
    pub tokens: Arc<dyn AccessTokens>,
    pub secrets: Arc<dyn SecretGenerator>,
    pub codes: Arc<dyn CodeHasher>,
}

fn password(text: &str) -> Password {
    Password::enter(text).unwrap()
}

fn subject(user: u128, purpose: CodePurpose) -> CodeSubject {
    CodeSubject {
        user_id: UserId::from_uuid(Uuid::from_u128(user)),
        purpose,
    }
}

fn claims(ports: &SecurityPorts) -> AccessClaims {
    AccessClaims::new(
        UserId::from_uuid(Uuid::from_u128(1)),
        SessionId::from_uuid(Uuid::from_u128(2)),
        TokenId::from_uuid(Uuid::from_u128(3)),
        ports.clock.now(),
    )
}

const CORRECT: PasswordCheck = PasswordCheck::Correct { is_outdated: false };

pub async fn a_password_matches_only_its_own_hash(ports: &SecurityPorts) {
    let hasher = &ports.passwords;
    let text = "correct café staple";
    let stored = hasher.hash(password(text)).await.unwrap();
    assert!(!stored.reveal().contains(text));
    let verify = |text| hasher.verify(password(text), Some(stored.clone()));
    assert_eq!(verify(text).await, Ok(CORRECT));
    // The same text, typed with a separate accent.
    assert_eq!(verify("correct cafe\u{301} staple").await, Ok(CORRECT));
    for wrong in [
        "",
        "correct cafe staple",
        "Correct café staple",
        " correct café staple",
        "correct café staple ",
        "correct café stapl",
    ] {
        assert_eq!(verify(wrong).await, Ok(PasswordCheck::Wrong), "{wrong}");
    }
}

pub async fn equal_passwords_have_different_hashes(ports: &SecurityPorts) {
    let hash = || ports.passwords.hash(password("the same password"));
    let (first, second) = (hash().await.unwrap(), hash().await.unwrap());
    assert!(first.reveal() != second.reveal());
}

pub async fn an_unknown_user_never_matches(ports: &SecurityPorts) {
    for text in ["", "any password at all"] {
        let check = ports.passwords.verify(password(text), None).await;
        assert_eq!(check, Ok(PasswordCheck::Wrong));
    }
}

pub async fn an_unreadable_hash_is_an_error(ports: &SecurityPorts) {
    for unreadable in ["", "text", "$argon2id$v=19$m=1,t=1,p=1$"] {
        let stored = PasswordHash::from_stored(unreadable.to_owned());
        let check = ports.passwords.verify(password("any"), Some(stored)).await;
        assert_eq!(check, Err(PasswordHasherError::Failed), "{unreadable}");
    }
}

pub async fn a_token_returns_its_claims(ports: &SecurityPorts) {
    let claims = claims(ports);
    let token = ports.tokens.issue(&claims);
    assert_eq!(ports.tokens.verify(token.reveal()), Ok(claims));
}

pub async fn a_token_expires_on_the_second(ports: &SecurityPorts) {
    let start = ports.clock.now();
    let token = ports.tokens.issue(&claims(ports));
    let verify_after = |seconds| {
        ports.clock.set(start + Duration::seconds(seconds));
        ports.tokens.verify(token.reveal()).err()
    };
    assert_eq!(verify_after(899), None);
    assert_eq!(verify_after(900), Some(AccessTokenError::Expired));
    // The clock was corrected: at most a minute is accepted.
    assert_eq!(verify_after(-60), None);
    assert_eq!(verify_after(-61), Some(AccessTokenError::Invalid));
}

pub async fn an_altered_token_is_not_valid(ports: &SecurityPorts) {
    let token = ports.tokens.issue(&claims(ports)).reveal().to_owned();
    for (at, old) in token.char_indices() {
        let new = if old == 'A' { 'B' } else { 'A' };
        let mut altered = token.clone();
        altered.replace_range(at..=at, &new.to_string());
        let found = ports.tokens.verify(&altered);
        assert_eq!(found, Err(AccessTokenError::Invalid), "character {at}");
    }
    for altered in [
        String::new(),
        ".".to_owned(),
        token[1..].to_owned(),
        token[..token.len() - 1].to_owned(),
        format!("{token} "),
        format!(" {token}"),
        format!("{token}."),
    ] {
        let found = ports.tokens.verify(&altered);
        assert_eq!(found, Err(AccessTokenError::Invalid), "{altered}");
    }
}

pub async fn a_code_works_only_for_its_user_and_purpose(ports: &SecurityPorts) {
    let owner = subject(1, CodePurpose::VerifyEmail);
    let code = EmailCode::parse("012345").unwrap();
    let stored = ports.codes.hash(owner, &code);
    let matches = |subject, code: &str| {
        let code = EmailCode::parse(code).unwrap();
        ports.codes.matches(subject, &code, Some(&stored))
    };
    assert!(matches(owner, "012345"));
    for wrong in ["012346", "112345", "123450", "000000"] {
        assert!(!matches(owner, wrong), "{wrong}");
    }
    assert!(!matches(subject(2, CodePurpose::VerifyEmail), "012345"));
    assert!(!matches(subject(1, CodePurpose::ResetPassword), "012345"));
}

pub async fn a_missing_code_never_matches(ports: &SecurityPorts) {
    let owner = subject(1, CodePurpose::ResetPassword);
    for code in ["000000", "123456"] {
        let code = EmailCode::parse(code).unwrap();
        assert!(!ports.codes.matches(owner, &code, None));
    }
}

pub async fn secrets_do_not_repeat(ports: &SecurityPorts) {
    let secrets = &ports.secrets;
    let token = |_| secrets.refresh_token().unwrap().reveal().to_owned();
    assert_eq!((0..100).map(token).collect::<HashSet<_>>().len(), 100);
    let code = |_| secrets.email_code().unwrap().reveal().to_owned();
    // Of 100 random codes among a million, at most a few are equal by chance.
    assert!((0..100).map(code).collect::<HashSet<_>>().len() > 90);
}

pub async fn a_refresh_token_is_found_by_its_hash(ports: &SecurityPorts) {
    let secrets = &ports.secrets;
    let token = secrets.refresh_token().unwrap();
    let sent = domain::RefreshToken::parse(token.reveal()).unwrap();
    let hash = secrets.refresh_token_hash(&token);
    assert_eq!(hash, secrets.refresh_token_hash(&sent));
    let other = secrets.refresh_token().unwrap();
    assert_ne!(hash, secrets.refresh_token_hash(&other));
}
