//! Errors as RFC 9457 problem details (`API_SPECIFICATION` §3.5).
//!
//! A handler returns a [`ProblemCode`]; [`render`] writes the body. Every text is fixed, so
//! nothing about the cause can reach the client.

use std::any::Any;

use axum::Json;
use axum::extract::{Extension, Request};
use axum::http::{HeaderValue, StatusCode, header};
use axum::middleware::Next;
use axum::response::{IntoResponse, IntoResponseParts, Response, ResponseParts};
use serde::Serialize;
use utoipa::ToSchema;

use crate::request_id::{RequestId, RequestIdText};

// The comments on the types below with `ToSchema` are published in the contract.

/// What went wrong. More codes will be added; treat an unknown one by its HTTP status.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub(crate) enum ProblemCode {
    MalformedRequest,
    NotFound,
    MethodNotAllowed,
    RequestTimeout,
    PayloadTooLarge,
    UnsupportedMediaType,
    #[serde(rename = "INTERNAL_ERROR")]
    Internal,
}

/// Marks an error status whose body is documented and not problem details, such as the
/// `503` of `/ready`.
#[derive(Clone, Copy)]
pub(crate) struct NotAProblem;

/// An error as RFC 9457 problem details.
#[derive(Serialize, ToSchema)]
pub(crate) struct Problem<'a> {
    /// Identifies the kind of problem. Not an address to open.
    #[schema(format = "uri")]
    r#type: String,
    title: &'static str,
    /// The HTTP status, repeated.
    #[schema(minimum = 400, maximum = 599)]
    status: u16,
    code: ProblemCode,
    /// Missing for errors of the server.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    detail: Option<&'static str>,
    request_id: RequestIdText<'a>,
}

impl ProblemCode {
    const fn status(self) -> StatusCode {
        match self {
            Self::MalformedRequest => StatusCode::BAD_REQUEST,
            Self::NotFound => StatusCode::NOT_FOUND,
            Self::MethodNotAllowed => StatusCode::METHOD_NOT_ALLOWED,
            Self::RequestTimeout => StatusCode::REQUEST_TIMEOUT,
            Self::PayloadTooLarge => StatusCode::PAYLOAD_TOO_LARGE,
            Self::UnsupportedMediaType => StatusCode::UNSUPPORTED_MEDIA_TYPE,
            Self::Internal => StatusCode::INTERNAL_SERVER_ERROR,
        }
    }

    pub(crate) const fn code(self) -> &'static str {
        match self {
            Self::MalformedRequest => "MALFORMED_REQUEST",
            Self::NotFound => "NOT_FOUND",
            Self::MethodNotAllowed => "METHOD_NOT_ALLOWED",
            Self::RequestTimeout => "REQUEST_TIMEOUT",
            Self::PayloadTooLarge => "PAYLOAD_TOO_LARGE",
            Self::UnsupportedMediaType => "UNSUPPORTED_MEDIA_TYPE",
            Self::Internal => "INTERNAL_ERROR",
        }
    }

    const fn title(self) -> &'static str {
        match self {
            Self::MalformedRequest => "Malformed request",
            Self::NotFound => "Not found",
            Self::MethodNotAllowed => "Method not allowed",
            Self::RequestTimeout => "Request timeout",
            Self::PayloadTooLarge => "Payload too large",
            Self::UnsupportedMediaType => "Unsupported media type",
            Self::Internal => "Internal error",
        }
    }

    const fn detail(self) -> Option<&'static str> {
        match self {
            Self::MalformedRequest => Some("The request could not be read."),
            Self::NotFound => Some("There is nothing at this address."),
            Self::MethodNotAllowed => Some("This address does not support the method."),
            Self::RequestTimeout => Some("The request body did not arrive in time."),
            Self::PayloadTooLarge => Some("The request body is too large."),
            Self::UnsupportedMediaType => Some("The request body must be application/json."),
            Self::Internal => None,
        }
    }

    /// For an error that Axum answered itself. An unknown one becomes the general code of
    /// its class, because a code and its status always belong together.
    fn from_status(status: StatusCode) -> Option<Self> {
        match status {
            StatusCode::NOT_FOUND => Some(Self::NotFound),
            StatusCode::METHOD_NOT_ALLOWED => Some(Self::MethodNotAllowed),
            StatusCode::REQUEST_TIMEOUT => Some(Self::RequestTimeout),
            StatusCode::PAYLOAD_TOO_LARGE => Some(Self::PayloadTooLarge),
            StatusCode::UNSUPPORTED_MEDIA_TYPE => Some(Self::UnsupportedMediaType),
            status if status.is_client_error() => Some(Self::MalformedRequest),
            status if status.is_server_error() => Some(Self::Internal),
            _ => None,
        }
    }
}

/// Only names the problem; [`render`] turns it into the final response.
impl IntoResponse for ProblemCode {
    fn into_response(self) -> Response {
        (self.status(), Extension(self)).into_response()
    }
}

impl IntoResponseParts for NotAProblem {
    type Error = std::convert::Infallible;

    fn into_response_parts(self, mut parts: ResponseParts) -> Result<ResponseParts, Self::Error> {
        parts.extensions_mut().insert(self);
        Ok(parts)
    }
}

/// Gives every error response its body, whoever produced it.
pub(crate) async fn render(
    Extension(id): Extension<RequestId>,
    request: Request,
    next: Next,
) -> Response {
    let response = next.run(request).await;
    let extensions = response.extensions();
    if extensions.get::<NotAProblem>().is_some() {
        return response;
    }
    let named = extensions.get::<ProblemCode>().copied();
    let Some(code) = named.or_else(|| ProblemCode::from_status(response.status())) else {
        return response;
    };
    let problem = Problem {
        r#type: format!(
            "https://bullion.invalid/problems/{}",
            code.code().to_ascii_lowercase().replace('_', "-")
        ),
        title: code.title(),
        status: code.status().as_u16(),
        code,
        detail: code.detail(),
        request_id: id.as_text(),
    };
    let mut rendered = (code.status(), Extension(code), Json(problem)).into_response();
    let headers = rendered.headers_mut();
    headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/problem+json"),
    );
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    rendered
}

/// The panic message may contain anything, so it is dropped. The panic hook of the server
/// logs where it happened.
pub(crate) fn from_panic(_: Box<dyn Any + Send + 'static>) -> Response {
    ProblemCode::Internal.into_response()
}
