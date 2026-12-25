//! One log line for each request, inside a span that also marks every line logged while
//! the request is handled.
//!
//! Never logs what the client wrote, except an accepted request ID: no path, query, header,
//! body or address (NFR-OBS-01).

use std::time::Instant;

use axum::extract::{Extension, MatchedPath, Request};
use axum::http::Method;
use axum::middleware::Next;
use axum::response::Response;
use tracing::{Instrument as _, Span, debug, error, error_span, info};

use crate::problem::ProblemCode;
use crate::request_id::RequestId;

pub(crate) async fn log(
    Extension(id): Extension<RequestId>,
    request: Request,
    next: Next,
) -> Response {
    let route = request.extensions().get::<MatchedPath>().cloned();
    let route = route.as_ref().map_or("unmatched", MatchedPath::as_str);
    // An error span, so that LOG_LEVEL never removes the request ID from a line.
    let span = error_span!(
        "request",
        request_id = id.as_str(),
        request_id_source = if id.is_from_client {
            "client"
        } else {
            "server"
        },
        method = method_name(request.method()),
        route,
    );
    let mut unfinished = Unfinished {
        span: span.clone(),
        started: Instant::now(),
        is_finished: false,
    };
    let response = next.run(request).instrument(span).await;
    unfinished.finish(&response, matches!(route, "/health" | "/ready"));
    response
}

/// A request without a response so far. If it is dropped in this state, the client went
/// away or the server stopped waiting.
struct Unfinished {
    span: Span,
    started: Instant,
    is_finished: bool,
}

impl Unfinished {
    fn finish(&mut self, response: &Response, is_probe: bool) {
        self.is_finished = true;
        let _entered = self.span.enter();
        let duration_ms = self.duration_ms();
        let status = response.status().as_u16();
        let code = response.extensions().get().map(|p: &ProblemCode| p.code());
        match code {
            Some(code) if status >= 500 => {
                error!(status, code, duration_ms, "request finished");
            }
            Some(code) => info!(status, code, duration_ms, "request finished"),
            // Asked every few seconds by whatever watches the server.
            None if is_probe => debug!(status, duration_ms, "request finished"),
            None => info!(status, duration_ms, "request finished"),
        }
    }

    fn duration_ms(&self) -> u64 {
        u64::try_from(self.started.elapsed().as_millis()).unwrap_or(u64::MAX)
    }
}

impl Drop for Unfinished {
    fn drop(&mut self) {
        if !self.is_finished {
            let _entered = self.span.enter();
            info!(duration_ms = self.duration_ms(), "request aborted");
        }
    }
}

/// A client can invent a method, so only the known ones are named.
fn method_name(method: &Method) -> &'static str {
    match *method {
        Method::GET => "GET",
        Method::HEAD => "HEAD",
        Method::POST => "POST",
        Method::PUT => "PUT",
        Method::PATCH => "PATCH",
        Method::DELETE => "DELETE",
        Method::OPTIONS => "OPTIONS",
        _ => "OTHER",
    }
}
