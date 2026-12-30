//! The `X-Request-Id` header (`API_SPECIFICATION` §3.2).

use std::sync::Arc;

use axum::extract::{Request, State};
use axum::http::{HeaderMap, HeaderName, HeaderValue};
use axum::middleware::Next;
use axum::response::Response;
use serde::Serialize;
use utoipa::ToSchema;

use crate::AppState;

pub(crate) const X_REQUEST_ID: HeaderName = HeaderName::from_static("x-request-id");
const MAX_LENGTH: usize = 64;

/// Identifies one request in responses and logs.
#[derive(Serialize, ToSchema)]
#[schema(as = RequestId, min_length = 1, max_length = 64, pattern = "^[A-Za-z0-9_-]{1,64}$")]
pub(crate) struct RequestIdText<'a>(&'a str);

#[derive(Clone)]
pub(crate) struct RequestId {
    value: Arc<str>,
    pub(crate) is_from_client: bool,
}

impl RequestId {
    pub(crate) fn as_str(&self) -> &str {
        &self.value
    }

    pub(crate) fn as_text(&self) -> RequestIdText<'_> {
        RequestIdText(&self.value)
    }

    /// The ID sent by the client, if it sent exactly one and it is acceptable.
    fn from_client(headers: &HeaderMap) -> Option<Self> {
        let mut values = headers.get_all(X_REQUEST_ID).iter();
        let (Some(value), None) = (values.next(), values.next()) else {
            return None;
        };
        let value = value.to_str().ok()?;
        let is_allowed = |c: u8| c.is_ascii_alphanumeric() || c == b'_' || c == b'-';
        let is_valid = (1..=MAX_LENGTH).contains(&value.len()) && value.bytes().all(is_allowed);
        is_valid.then(|| Self {
            value: value.into(),
            is_from_client: true,
        })
    }
}

/// Decides the ID of the request and returns it to the client with every response. A
/// rejected ID is replaced and mentioned nowhere.
pub(crate) async fn assign(
    State(state): State<AppState>,
    mut request: Request,
    next: Next,
) -> Response {
    let id = RequestId::from_client(request.headers()).unwrap_or_else(|| RequestId {
        value: format!("req_{}", state.services.request_ids.new_id()).into(),
        is_from_client: false,
    });
    request.extensions_mut().insert(id.clone());
    let mut response = next.run(request).await;
    // Cannot fail: both kinds of ID consist of letters, digits, `_` and `-`.
    if let Ok(value) = HeaderValue::from_str(id.as_str()) {
        response.headers_mut().insert(X_REQUEST_ID, value);
    }
    response
}
