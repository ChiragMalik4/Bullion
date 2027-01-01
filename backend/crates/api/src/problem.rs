//! Errors as RFC 9457 problem details (`API_SPECIFICATION` §3.5).
//!
//! A handler returns a [`ProblemCode`], or a [`Refusal`] if there is more to say; [`render`]
//! writes the body. Every text is fixed, so nothing about the cause can reach the client.

use std::any::Any;
use std::time::Duration;

use application::{
    DeletionError, FieldError, LoginError, ProfileError, RegistrationError, ResetError,
    SessionError, TooMany, Unauthenticated, VerificationError,
};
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
    Unauthenticated,
    TokenExpired,
    InvalidCredentials,
    NotFound,
    MethodNotAllowed,
    RequestTimeout,
    EmailAlreadyRegistered,
    EmailAlreadyVerified,
    PayloadTooLarge,
    UnsupportedMediaType,
    ValidationFailed,
    CodeInvalidOrExpired,
    PasswordIncorrect,
    RateLimited,
    CodeResendTooSoon,
    ServiceUnavailable,
    EmailUnavailable,
    CommitOutcomeUnknown,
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
    /// Every invalid field. Only with `VALIDATION_FAILED`.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    #[schema(required = false, nullable = false)]
    errors: Vec<InvalidField>,
}

/// A field that has to be corrected.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
pub(crate) struct InvalidField {
    /// Its name in the request.
    pub(crate) field: &'static str,
    pub(crate) code: InvalidFieldCode,
}

/// What is wrong with a field. More codes will be added.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub(crate) enum InvalidFieldCode {
    Required,
    Invalid,
    TooShort,
    TooLong,
    TooCommon,
    MustBeTrue,
    NotCurrent,
}

/// A problem with what the client needs to correct it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Refusal {
    code: ProblemCode,
    errors: Vec<InvalidField>,
    retry_after: Option<Duration>,
}

/// How long to wait if the server is busy or its database is away. The server looks for its
/// database again after the same time.
const BUSY: Duration = Duration::from_secs(5);

impl Refusal {
    pub(crate) const fn invalid(errors: Vec<InvalidField>) -> Self {
        Self {
            code: ProblemCode::ValidationFailed,
            errors,
            retry_after: None,
        }
    }
}

impl From<Vec<FieldError>> for Refusal {
    fn from(errors: Vec<FieldError>) -> Self {
        Self::invalid(errors.into_iter().map(InvalidField::from).collect())
    }
}

impl From<ProblemCode> for Refusal {
    fn from(code: ProblemCode) -> Self {
        Self {
            code,
            errors: Vec::new(),
            retry_after: (code == ProblemCode::ServiceUnavailable).then_some(BUSY),
        }
    }
}

impl From<TooMany> for Refusal {
    fn from(too_many: TooMany) -> Self {
        Self {
            code: ProblemCode::RateLimited,
            errors: Vec::new(),
            retry_after: Some(too_many.retry_after),
        }
    }
}

impl From<Unauthenticated> for Refusal {
    fn from(reason: Unauthenticated) -> Self {
        match reason {
            Unauthenticated::Expired => ProblemCode::TokenExpired.into(),
            Unauthenticated::Invalid => ProblemCode::Unauthenticated.into(),
            Unauthenticated::TooMany(too_many) => too_many.into(),
        }
    }
}

impl From<RegistrationError> for Refusal {
    fn from(error: RegistrationError) -> Self {
        let code = match error {
            RegistrationError::Invalid(errors) => return errors.into(),
            RegistrationError::EmailTaken => ProblemCode::EmailAlreadyRegistered,
            RegistrationError::Unavailable => ProblemCode::ServiceUnavailable,
            RegistrationError::OutcomeUnknown => ProblemCode::CommitOutcomeUnknown,
            RegistrationError::Failed => ProblemCode::Internal,
        };
        code.into()
    }
}

impl From<LoginError> for Refusal {
    fn from(error: LoginError) -> Self {
        let code = match error {
            LoginError::Invalid(errors) => return errors.into(),
            LoginError::TooMany(too_many) => return too_many.into(),
            LoginError::WrongCredentials => ProblemCode::InvalidCredentials,
            LoginError::Unavailable => ProblemCode::ServiceUnavailable,
            LoginError::OutcomeUnknown => ProblemCode::CommitOutcomeUnknown,
            LoginError::Failed => ProblemCode::Internal,
        };
        code.into()
    }
}

impl From<VerificationError> for Refusal {
    fn from(error: VerificationError) -> Self {
        let code = match error {
            VerificationError::Invalid(errors) => return errors.into(),
            VerificationError::TooSoon(TooMany { retry_after }) => {
                return Self {
                    code: ProblemCode::CodeResendTooSoon,
                    errors: Vec::new(),
                    retry_after: Some(retry_after),
                };
            }
            VerificationError::WrongCode => ProblemCode::CodeInvalidOrExpired,
            // Says no more than any other token that cannot be used.
            VerificationError::UnknownUser => ProblemCode::Unauthenticated,
            VerificationError::AlreadyVerified => ProblemCode::EmailAlreadyVerified,
            VerificationError::NoSender => ProblemCode::EmailUnavailable,
            VerificationError::Unavailable => ProblemCode::ServiceUnavailable,
            VerificationError::OutcomeUnknown => ProblemCode::CommitOutcomeUnknown,
            VerificationError::Failed => ProblemCode::Internal,
        };
        code.into()
    }
}

impl From<ResetError> for Refusal {
    fn from(error: ResetError) -> Self {
        let code = match error {
            ResetError::Invalid(errors) => return errors.into(),
            ResetError::WrongCode => ProblemCode::CodeInvalidOrExpired,
            ResetError::NoSender => ProblemCode::EmailUnavailable,
            ResetError::Unavailable => ProblemCode::ServiceUnavailable,
            ResetError::OutcomeUnknown => ProblemCode::CommitOutcomeUnknown,
            ResetError::Failed => ProblemCode::Internal,
        };
        code.into()
    }
}

impl From<DeletionError> for Refusal {
    fn from(error: DeletionError) -> Self {
        let code = match error {
            DeletionError::Invalid(errors) => return errors.into(),
            DeletionError::TooMany(too_many) => return too_many.into(),
            DeletionError::WrongPassword => ProblemCode::PasswordIncorrect,
            DeletionError::Unauthenticated => ProblemCode::Unauthenticated,
            DeletionError::Unavailable => ProblemCode::ServiceUnavailable,
            DeletionError::OutcomeUnknown => ProblemCode::CommitOutcomeUnknown,
            DeletionError::Failed => ProblemCode::Internal,
        };
        code.into()
    }
}

impl From<SessionError> for Refusal {
    fn from(error: SessionError) -> Self {
        let code = match error {
            SessionError::Unauthenticated => ProblemCode::Unauthenticated,
            SessionError::UnknownSession => ProblemCode::NotFound,
            SessionError::Unavailable => ProblemCode::ServiceUnavailable,
            SessionError::OutcomeUnknown => ProblemCode::CommitOutcomeUnknown,
            SessionError::Failed => ProblemCode::Internal,
        };
        code.into()
    }
}

impl From<ProfileError> for Refusal {
    fn from(error: ProfileError) -> Self {
        let code = match error {
            // Says no more than any other token that cannot be used.
            ProfileError::UnknownUser => ProblemCode::Unauthenticated,
            ProfileError::Unavailable => ProblemCode::ServiceUnavailable,
            ProfileError::Failed => ProblemCode::Internal,
        };
        code.into()
    }
}

impl ProblemCode {
    const fn status(self) -> StatusCode {
        match self {
            Self::MalformedRequest => StatusCode::BAD_REQUEST,
            Self::Unauthenticated | Self::TokenExpired | Self::InvalidCredentials => {
                StatusCode::UNAUTHORIZED
            }
            Self::NotFound => StatusCode::NOT_FOUND,
            Self::MethodNotAllowed => StatusCode::METHOD_NOT_ALLOWED,
            Self::RequestTimeout => StatusCode::REQUEST_TIMEOUT,
            Self::EmailAlreadyRegistered | Self::EmailAlreadyVerified => StatusCode::CONFLICT,
            Self::PayloadTooLarge => StatusCode::PAYLOAD_TOO_LARGE,
            Self::UnsupportedMediaType => StatusCode::UNSUPPORTED_MEDIA_TYPE,
            Self::ValidationFailed | Self::CodeInvalidOrExpired | Self::PasswordIncorrect => {
                StatusCode::UNPROCESSABLE_ENTITY
            }
            Self::RateLimited | Self::CodeResendTooSoon => StatusCode::TOO_MANY_REQUESTS,
            Self::ServiceUnavailable | Self::EmailUnavailable | Self::CommitOutcomeUnknown => {
                StatusCode::SERVICE_UNAVAILABLE
            }
            Self::Internal => StatusCode::INTERNAL_SERVER_ERROR,
        }
    }

    pub(crate) const fn code(self) -> &'static str {
        match self {
            Self::MalformedRequest => "MALFORMED_REQUEST",
            Self::Unauthenticated => "UNAUTHENTICATED",
            Self::TokenExpired => "TOKEN_EXPIRED",
            Self::InvalidCredentials => "INVALID_CREDENTIALS",
            Self::NotFound => "NOT_FOUND",
            Self::MethodNotAllowed => "METHOD_NOT_ALLOWED",
            Self::RequestTimeout => "REQUEST_TIMEOUT",
            Self::EmailAlreadyRegistered => "EMAIL_ALREADY_REGISTERED",
            Self::EmailAlreadyVerified => "EMAIL_ALREADY_VERIFIED",
            Self::PayloadTooLarge => "PAYLOAD_TOO_LARGE",
            Self::UnsupportedMediaType => "UNSUPPORTED_MEDIA_TYPE",
            Self::ValidationFailed => "VALIDATION_FAILED",
            Self::CodeInvalidOrExpired => "CODE_INVALID_OR_EXPIRED",
            Self::PasswordIncorrect => "PASSWORD_INCORRECT",
            Self::RateLimited => "RATE_LIMITED",
            Self::CodeResendTooSoon => "CODE_RESEND_TOO_SOON",
            Self::ServiceUnavailable => "SERVICE_UNAVAILABLE",
            Self::EmailUnavailable => "EMAIL_UNAVAILABLE",
            Self::CommitOutcomeUnknown => "COMMIT_OUTCOME_UNKNOWN",
            Self::Internal => "INTERNAL_ERROR",
        }
    }

    const fn title(self) -> &'static str {
        match self {
            Self::MalformedRequest => "Malformed request",
            Self::Unauthenticated => "Not signed in",
            Self::TokenExpired => "Access token expired",
            Self::InvalidCredentials => "Wrong credentials",
            Self::NotFound => "Not found",
            Self::MethodNotAllowed => "Method not allowed",
            Self::RequestTimeout => "Request timeout",
            Self::EmailAlreadyRegistered => "Email address already registered",
            Self::EmailAlreadyVerified => "Email address already verified",
            Self::PayloadTooLarge => "Payload too large",
            Self::UnsupportedMediaType => "Unsupported media type",
            Self::ValidationFailed => "Validation failed",
            Self::CodeInvalidOrExpired => "Code not accepted",
            Self::PasswordIncorrect => "Wrong password",
            Self::RateLimited => "Too many requests",
            Self::CodeResendTooSoon => "Too soon for another code",
            Self::ServiceUnavailable => "Service unavailable",
            Self::EmailUnavailable => "Emails unavailable",
            Self::CommitOutcomeUnknown => "Outcome unknown",
            Self::Internal => "Internal error",
        }
    }

    const fn detail(self) -> Option<&'static str> {
        match self {
            Self::MalformedRequest => Some("The request could not be read."),
            Self::Unauthenticated => Some("A valid token is needed."),
            Self::TokenExpired => Some("The access token has expired."),
            Self::InvalidCredentials => Some("The email address or the password is wrong."),
            Self::NotFound => Some("There is nothing at this address."),
            Self::MethodNotAllowed => Some("This address does not support the method."),
            Self::RequestTimeout => Some("The request body did not arrive in time."),
            Self::PayloadTooLarge => Some("The request body is too large."),
            Self::EmailAlreadyRegistered => Some("There is already a user with this address."),
            Self::EmailAlreadyVerified => Some("No code is needed for this address."),
            Self::UnsupportedMediaType => Some("The request body must be application/json."),
            Self::ValidationFailed => Some("At least one field is not valid."),
            Self::CodeInvalidOrExpired => Some("The code is wrong or can no longer be used."),
            // Also if it was replaced a moment ago.
            Self::PasswordIncorrect => Some("The password is not the current one."),
            Self::RateLimited => Some("Wait before you try again."),
            Self::CodeResendTooSoon => Some("Wait before you request another code."),
            Self::ServiceUnavailable => Some("Nothing was changed. Try again later."),
            Self::EmailUnavailable => Some("This server cannot send emails."),
            Self::CommitOutcomeUnknown => {
                Some("It is not known whether the change was stored. Do not repeat it blindly.")
            }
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

impl IntoResponse for Refusal {
    fn into_response(self) -> Response {
        (self.code.status(), Extension(self.code), Extension(self)).into_response()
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
    let refusal = extensions.get::<Refusal>().cloned();
    let refusal = refusal.unwrap_or_else(|| code.into());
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
        errors: refusal.errors,
    };
    let mut rendered = (code.status(), Extension(code), Json(problem)).into_response();
    let headers = rendered.headers_mut();
    headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/problem+json"),
    );
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    if let Some(wait) = refusal.retry_after {
        // Rounded up: after this time, the next request is really possible.
        let seconds = wait.as_secs() + u64::from(wait.subsec_nanos() > 0);
        // Longer only after the clock was set back. The contract promises no more than a day.
        headers.insert(header::RETRY_AFTER, seconds.clamp(1, 86_400).into());
    }
    if code.status() == StatusCode::UNAUTHORIZED {
        let scheme = HeaderValue::from_static("Bearer");
        headers.insert(header::WWW_AUTHENTICATE, scheme);
    }
    rendered
}

/// The panic message may contain anything, so it is dropped. The panic hook of the server
/// logs where it happened.
pub(crate) fn from_panic(_: Box<dyn Any + Send + 'static>) -> Response {
    ProblemCode::Internal.into_response()
}
