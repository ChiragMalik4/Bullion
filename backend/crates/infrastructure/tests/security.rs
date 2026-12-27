//! Runs the contract suite of the security ports against the real adapters.

#![allow(clippy::unwrap_used, reason = "test code")]

use std::sync::Arc;

use application::test_support::contracts::{self, SecurityPorts};
use application::test_support::fakes::FixedClock;
use infrastructure::{Argon2PasswordHasher, Ed25519AccessTokens, HmacCodeHasher, SystemSecrets};
use time::{Duration, OffsetDateTime};

/// For tests only.
const KEY: &str = "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8";

async fn ports() -> SecurityPorts {
    let now = OffsetDateTime::UNIX_EPOCH + Duration::days(20_000);
    let clock = Arc::new(FixedClock::new(now));
    SecurityPorts {
        passwords: Arc::new(Argon2PasswordHasher::start().await.unwrap()),
        tokens: Arc::new(Ed25519AccessTokens::new(KEY, None, clock.clone()).unwrap()),
        secrets: Arc::new(SystemSecrets),
        codes: Arc::new(HmacCodeHasher::new(KEY).unwrap()),
        clock,
    }
}

macro_rules! run {
    ($suite:ident :: $case:ident) => {
        #[tokio::test]
        async fn $case() {
            contracts::in_time(contracts::$suite::$case(&ports().await)).await;
        }
    };
}
application::security_contract!(run);
