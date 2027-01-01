//! Who sends a request: the address at the other end of the connection.

use std::net::IpAddr;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use application::ClientNetwork;
use axum::extract::{FromRequestParts, Request, State};
use axum::http::request::Parts;
use axum::middleware::Next;
use axum::response::Response;
use tracing::warn;

use crate::AppState;
use crate::problem::{ProblemCode, Refusal};

/// The address at the other end of the connection. Whoever serves the router must add it to
/// the extensions of every request; without it, requests that need it fail.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PeerAddress(IpAddr);

impl PeerAddress {
    pub const fn new(address: IpAddr) -> Self {
        Self(address)
    }
}

/// The network at the other end of the connection.
fn network(parts: &Parts) -> Result<ClientNetwork, ProblemCode> {
    let peer = parts.extensions.get::<PeerAddress>();
    let PeerAddress(address) = peer.ok_or(ProblemCode::Internal)?;
    Ok(ClientNetwork::of(*address))
}

/// A request to an endpoint that needs no token. Counted before its body is read.
pub(crate) struct Admitted(pub(crate) ClientNetwork);

impl FromRequestParts<AppState> for Admitted {
    type Rejection = Refusal;

    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> Result<Self, Refusal> {
        let client = network(parts)?;
        state.services.authentication.admit(client)?;
        Ok(Self(client))
    }
}

/// Where a request comes from that is already counted by its token. Counts nothing.
pub(crate) struct Network(pub(crate) ClientNetwork);

impl FromRequestParts<AppState> for Network {
    type Rejection = ProblemCode;

    async fn from_request_parts(parts: &mut Parts, _: &AppState) -> Result<Self, ProblemCode> {
        network(parts).map(Self)
    }
}

/// Written by proxies, and just as easily by anybody else.
const FORWARDING: [&str; 6] = [
    "forwarded",
    "x-forwarded-for",
    "x-real-ip",
    "x-client-ip",
    "true-client-ip",
    "cf-connecting-ip",
];
const PAUSE: Duration = Duration::from_secs(60);

/// When the last warning about a proxy was logged.
#[derive(Clone, Default)]
pub(crate) struct ProxyNotice(Arc<Mutex<Option<Instant>>>);

impl ProxyNotice {
    fn is_due(&self, now: Instant) -> bool {
        let mut last = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if last.is_some_and(|last| now.duration_since(last) < PAUSE) {
            return false;
        }
        *last = Some(now);
        true
    }
}

/// The server trusts no proxy (OQ-106): such a header changes nothing. Behind a real proxy,
/// all users would share the limits of one address, so the operator is told.
pub(crate) async fn ignore_proxies(
    State(state): State<AppState>,
    request: Request,
    next: Next,
) -> Response {
    let headers = request.headers();
    if FORWARDING.iter().any(|name| headers.contains_key(*name))
        && state.proxy_notice.is_due(Instant::now())
    {
        warn!(
            "a request names another client address, which is ignored: proxies are not supported"
        );
    }
    next.run(request).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_operator_is_told_once_a_minute() {
        let notice = ProxyNotice::default();
        let start = Instant::now();
        let due =
            [0, 1, 59, 60, 61, 119, 120].map(|s| notice.is_due(start + Duration::from_secs(s)));
        assert_eq!(due, [true, false, false, true, false, false, true]);
    }
}
