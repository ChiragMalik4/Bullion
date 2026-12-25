//! The only way for a handler to receive a request body.

use std::future::poll_fn;
use std::pin::Pin;
use std::time::Duration;

use axum::body::HttpBody as _;
use axum::extract::{FromRequest, Request};
use axum::http::{HeaderMap, header};
use serde::de::DeserializeOwned;
use tokio::time::timeout;

use crate::problem::ProblemCode;

/// The limits of `API_SPECIFICATION` §3.5.
pub(crate) const MAX_BYTES: usize = 64 * 1024;
pub(crate) const MAX_PAUSE: Duration = Duration::from_secs(10);

/// A JSON body, checked in this order: content type, size, arrival, syntax. What the values
/// mean is checked later; that is not a transport error.
pub(crate) struct JsonBody<T>(pub(crate) T);

impl<T: DeserializeOwned, S: Sync> FromRequest<S> for JsonBody<T> {
    type Rejection = ProblemCode;

    async fn from_request(request: Request, _: &S) -> Result<Self, ProblemCode> {
        if !is_json(request.headers()) {
            return Err(ProblemCode::UnsupportedMediaType);
        }
        let bytes = read(request).await?;
        serde_json::from_slice(&bytes)
            .map(Self)
            .map_err(|_| ProblemCode::MalformedRequest)
    }
}

fn is_json(headers: &HeaderMap) -> bool {
    let value = headers.get(header::CONTENT_TYPE);
    let value = value.and_then(|value| value.to_str().ok()).unwrap_or("");
    let (media_type, _parameters) = value.split_once(';').unwrap_or((value, ""));
    media_type.trim().eq_ignore_ascii_case("application/json")
}

async fn read(request: Request) -> Result<Vec<u8>, ProblemCode> {
    let mut body = request.into_body();
    // From Content-Length: refuse before reading anything.
    if body.size_hint().lower() > MAX_BYTES as u64 {
        return Err(ProblemCode::PayloadTooLarge);
    }
    let mut bytes = Vec::new();
    loop {
        let frame = poll_fn(|cx| Pin::new(&mut body).poll_frame(cx));
        let frame = timeout(MAX_PAUSE, frame)
            .await
            .map_err(|_| ProblemCode::RequestTimeout)?;
        let Some(frame) = frame else {
            return Ok(bytes);
        };
        // The connection broke, or the body does not follow HTTP.
        let frame = frame.map_err(|_| ProblemCode::MalformedRequest)?;
        if let Ok(data) = frame.into_data() {
            if data.len() > MAX_BYTES - bytes.len() {
                return Err(ProblemCode::PayloadTooLarge);
            }
            bytes.extend_from_slice(&data);
        }
    }
}
