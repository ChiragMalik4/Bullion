//! Codes sent by email: verifying an address and resetting a password (`API_SPECIFICATION`
//! §5.2).

use application::ResetRequest;
use axum::Json;
use axum::extract::{Extension, State};
use axum::http::StatusCode;
use axum::response::IntoResponse;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use crate::AppState;
use crate::access::Authenticated;
use crate::auth::{NO_STORE, User, timestamp, user_of};
use crate::body::JsonBody;
use crate::client::Admitted;
use crate::problem::{Problem, Refusal};
use crate::request_id::RequestId;

// The comments on the types and operations below are published in the contract.

// Every field is optional in the requests, so that all missing ones can be reported
// together. No `Debug`: they contain a code, a password or an address.
/// The code of a verification email.
#[derive(Deserialize, ToSchema)]
pub(crate) struct VerifyEmailRequest {
    /// Six digits. Only the newest one works, once and for 10 minutes.
    #[schema(required = true, nullable = false, pattern = "^[0-9]{6}$")]
    code: Option<String>,
}

/// The user, whose address is verified.
#[derive(Serialize, ToSchema)]
pub(crate) struct VerifiedEmail {
    user: User,
}

/// Another code was made.
#[derive(Serialize, ToSchema)]
pub(crate) struct CodeRequested {
    /// Before this time, another request is refused.
    #[schema(format = DateTime)]
    resend_available_at: String,
}

/// Somebody who forgot their password.
#[derive(Deserialize, ToSchema)]
pub(crate) struct ForgotPasswordRequest {
    #[schema(required = true, nullable = false, format = Email, max_length = 254)]
    email: Option<String>,
}

/// A new password for a user who can read the emails to this address.
#[derive(Deserialize, ToSchema)]
pub(crate) struct ResetPasswordRequest {
    #[schema(required = true, nullable = false, format = Email, max_length = 254)]
    email: Option<String>,
    /// Six digits. Only the newest one works, once and for 10 minutes.
    #[schema(required = true, nullable = false, pattern = "^[0-9]{6}$")]
    code: Option<String>,
    /// Any characters. Must be neither a common password nor the email address.
    #[schema(
        required = true, nullable = false, format = Password, min_length = 15, max_length = 128
    )]
    new_password: Option<String>,
}

#[utoipa::path(
    post,
    path = "/api/v1/auth/verify-email",
    tag = "Authentication",
    summary = "Verifies the email address of the user with a code",
    description = "Can be repeated, also after `COMMIT_OUTCOME_UNKNOWN` or without an answer: \
                   once the address is verified, every code of six digits is answered with \
                   `200`. Wrong codes are counted. After too many of them, no code works for a \
                   while, and requesting another one does not change that.",
    security(("AccessToken" = [])),
    request_body = VerifyEmailRequest,
    responses(
        (status = 200, body = VerifiedEmail, description = "The address is verified."),
        (
            status = 401,
            body = Problem,
            content_type = "application/problem+json",
            description = "`TOKEN_EXPIRED`: get a new access token. `UNAUTHENTICATED`: sign in \
                           again."
        ),
        (
            status = 422,
            body = Problem,
            content_type = "application/problem+json",
            description = "`VALIDATION_FAILED`: the code is missing or not six digits. \
                           `CODE_INVALID_OR_EXPIRED`: the code cannot be used. The answer never \
                           says why."
        ),
        (
            status = 429,
            body = Problem,
            content_type = "application/problem+json",
            description = "`RATE_LIMITED`: too many requests of this user."
        ),
        (
            status = 503,
            body = Problem,
            content_type = "application/problem+json",
            description = "`SERVICE_UNAVAILABLE`: nothing was changed, try again later. \
                           `COMMIT_OUTCOME_UNKNOWN`: the address may be verified. Send the \
                           request again if the user wants it."
        ),
    )
)]
pub(crate) async fn verify_email(
    Authenticated(caller): Authenticated,
    State(state): State<AppState>,
    Extension(id): Extension<RequestId>,
    JsonBody(body): JsonBody<VerifyEmailRequest>,
) -> Result<impl IntoResponse, Refusal> {
    let code = body.code.as_deref();
    let user = state
        .services
        .verification
        .verify(caller, code, id.as_str())
        .await?;
    let user = user_of(&user)?;
    Ok((NO_STORE, Json(VerifiedEmail { user })))
}

#[utoipa::path(
    post,
    path = "/api/v1/auth/verify-email/resend",
    tag = "Authentication",
    summary = "Sends the user another code for their email address",
    description = "The code before no longer works, also if the new email gets lost. An email \
                   can be missing after any answer, so always let the user request another code. \
                   Never repeat this request automatically: after `COMMIT_OUTCOME_UNKNOWN`, a \
                   `500` or no answer, the old code may or may not work, and an email may have \
                   been sent. Codes for a new password count against the same limits.",
    security(("AccessToken" = [])),
    responses(
        (
            status = 202,
            body = CodeRequested,
            description = "A new code is valid, and its email is being sent."
        ),
        (
            status = 401,
            body = Problem,
            content_type = "application/problem+json",
            description = "`TOKEN_EXPIRED`: get a new access token. `UNAUTHENTICATED`: sign in \
                           again."
        ),
        (
            status = 409,
            body = Problem,
            content_type = "application/problem+json",
            description = "`EMAIL_ALREADY_VERIFIED`: no code is needed."
        ),
        (
            status = 429,
            body = Problem,
            content_type = "application/problem+json",
            description = "`CODE_RESEND_TOO_SOON`: another code can be requested after \
                           `Retry-After`. `RATE_LIMITED`: too many requests of this user."
        ),
        (
            status = 503,
            body = Problem,
            content_type = "application/problem+json",
            description = "`EMAIL_UNAVAILABLE`: this server cannot send emails, whoever asks. \
                           `SERVICE_UNAVAILABLE`: nothing was changed, try again later. \
                           `COMMIT_OUTCOME_UNKNOWN`: no email was sent, and the code before may \
                           no longer work."
        ),
    )
)]
pub(crate) async fn resend(
    Authenticated(caller): Authenticated,
    State(state): State<AppState>,
    Extension(id): Extension<RequestId>,
) -> Result<impl IntoResponse, Refusal> {
    let next = state
        .services
        .verification
        .resend(caller, id.as_str())
        .await?;
    let resend_available_at = timestamp(next)?;
    let requested = CodeRequested {
        resend_available_at,
    };
    Ok((StatusCode::ACCEPTED, NO_STORE, Json(requested)))
}

#[utoipa::path(
    post,
    path = "/api/v1/auth/password/forgot",
    tag = "Authentication",
    summary = "Asks for a code to replace a forgotten password",
    description = "The answer never says whether a user has this address, nor whether an email \
                   is sent. Show: \"If this address is registered, we have sent a code.\" An \
                   email can be missing, so let the user ask again. A new code replaces the one \
                   before, and a `500` does not prove that no email was sent.",
    request_body = ForgotPasswordRequest,
    responses(
        (status = 202, description = "The request was accepted. Nothing else is known."),
        (
            status = 422,
            body = Problem,
            content_type = "application/problem+json",
            description = "`VALIDATION_FAILED`: the address is missing or not valid."
        ),
        (
            status = 429,
            body = Problem,
            content_type = "application/problem+json",
            description = "`RATE_LIMITED`: too many requests from this network."
        ),
        (
            status = 503,
            body = Problem,
            content_type = "application/problem+json",
            description = "`EMAIL_UNAVAILABLE`: this server cannot send emails, whoever asks. \
                           `SERVICE_UNAVAILABLE`: the request was not accepted, try again later."
        ),
    )
)]
pub(crate) async fn forgot(
    Admitted(client): Admitted,
    State(state): State<AppState>,
    Extension(id): Extension<RequestId>,
    JsonBody(body): JsonBody<ForgotPasswordRequest>,
) -> Result<impl IntoResponse, Refusal> {
    let email = body.email.as_deref();
    state.services.resets.forgot(email, client, id.as_str())?;
    Ok((StatusCode::ACCEPTED, NO_STORE))
}

#[utoipa::path(
    post,
    path = "/api/v1/auth/password/reset",
    tag = "Authentication",
    summary = "Replaces a forgotten password with a code",
    description = "Ends every session of the user and signs nobody in: let the user sign in with \
                   the new password. Access tokens of the ended sessions work for other requests \
                   until they expire, at most 15 minutes. Wrong codes are counted. After too \
                   many of them, no code works for a while, and requesting another one does not \
                   change that.\n\n\
                   **After `COMMIT_OUTCOME_UNKNOWN`, a `500` or no answer,** the password may \
                   have been replaced. Never repeat the request automatically. Let the user sign \
                   in with the new password first. If the same code is sent again, \
                   `CODE_INVALID_OR_EXPIRED` can mean that the first attempt worked.",
    request_body = ResetPasswordRequest,
    responses(
        (status = 204, description = "The new password is valid, and every session has ended."),
        (
            status = 422,
            body = Problem,
            content_type = "application/problem+json",
            description = "`VALIDATION_FAILED`: `errors` names every invalid field. No attempt \
                           was counted. `CODE_INVALID_OR_EXPIRED`: the code cannot be used. The \
                           answer never says why, nor whether a user has this address."
        ),
        (
            status = 429,
            body = Problem,
            content_type = "application/problem+json",
            description = "`RATE_LIMITED`: too many requests from this network."
        ),
        (
            status = 503,
            body = Problem,
            content_type = "application/problem+json",
            description = "`SERVICE_UNAVAILABLE`: nothing was changed, try again later. \
                           `COMMIT_OUTCOME_UNKNOWN`: the password may have been replaced."
        ),
    )
)]
pub(crate) async fn reset(
    Admitted(client): Admitted,
    State(state): State<AppState>,
    Extension(id): Extension<RequestId>,
    JsonBody(body): JsonBody<ResetPasswordRequest>,
) -> Result<impl IntoResponse, Refusal> {
    let request = ResetRequest {
        email: body.email,
        code: body.code,
        new_password: body.new_password,
    };
    state
        .services
        .resets
        .reset(request, client, id.as_str())
        .await?;
    Ok((StatusCode::NO_CONTENT, NO_STORE))
}
