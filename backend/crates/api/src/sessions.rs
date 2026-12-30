//! Signing in, staying signed in, and the user's own sessions (`API_SPECIFICATION` §5.2).

use application::{LoginRequest as Login, SessionSummary, SignedIn as SignedInUser};
use axum::Json;
use axum::extract::rejection::PathRejection;
use axum::extract::{Extension, Path, State};
use axum::http::StatusCode;
use axum::response::IntoResponse;
use domain::{DeviceLabel, SessionId};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use crate::AppState;
use crate::access::Authenticated;
use crate::auth::{NO_STORE, Tokens, User, timestamp, tokens_of, user_of};
use crate::body::JsonBody;
use crate::client::Admitted;
use crate::page::{Page, PageQuery};
use crate::problem::{InvalidField, InvalidFieldCode, Problem, ProblemCode, Refusal};
use crate::request_id::RequestId;

// The comments on the types and operations below are published in the contract.

// Every field is optional in the requests, so that all missing ones can be reported
// together. No `Debug`: they contain a password or a token.
/// A user who signs in.
#[derive(Deserialize, ToSchema)]
pub(crate) struct LoginRequest {
    #[schema(required = true, nullable = false, format = Email, max_length = 254)]
    email: Option<String>,
    #[schema(required = true, nullable = false, format = Password, max_length = 128)]
    password: Option<String>,
    /// What to call this device in the user's list of sessions. No spaces at the ends and no
    /// control characters. Only a description: it proves nothing about the device, and a known
    /// label neither replaces a session nor skips a check.
    #[schema(nullable = false, min_length = 1, max_length = 50)]
    device_label: Option<String>,
}

/// A user who is signed in on this device.
#[derive(Serialize, ToSchema)]
pub(crate) struct SignedIn {
    user: User,
    tokens: Tokens,
}

/// A refresh token to be exchanged.
#[derive(Deserialize, ToSchema)]
pub(crate) struct RefreshRequest {
    /// The newest one of this session. Each works once.
    #[schema(required = true, nullable = false, format = Password)]
    refresh_token: Option<String>,
}

/// The next secrets of a session. Store both before using them.
#[derive(Serialize, ToSchema)]
pub(crate) struct Refreshed {
    tokens: Tokens,
}

/// One login of the user on one device.
#[derive(Serialize, ToSchema)]
pub(crate) struct Session {
    #[schema(format = Uuid)]
    id: String,
    /// What the user or the app called the device. Proves nothing about it. Missing if
    /// nothing was given.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    device_label: Option<String>,
    /// When the user signed in.
    #[schema(format = DateTime)]
    created_at: String,
    /// The login or the last refresh, not the last request.
    #[schema(format = DateTime)]
    last_used_at: String,
    /// When the session ends unless it is refreshed before.
    #[schema(format = DateTime)]
    expires_at: String,
    /// Whether it is the session of the access token.
    is_current: bool,
}

/// A part of the user's live sessions, newest login first.
#[derive(Serialize, ToSchema)]
pub(crate) struct SessionList {
    data: Vec<Session>,
    page: Page,
}

#[utoipa::path(
    post,
    path = "/api/v1/auth/login",
    tag = "Authentication",
    summary = "Signs a user in on this device",
    description = "Starts another session and ends none. After several failed logins with an \
                   email address, the answer takes up to 4 seconds longer. After \
                   `COMMIT_OUTCOME_UNKNOWN`, or if no answer arrives, the user may sign in \
                   again; a session that nobody has tokens for can then be in the list until \
                   it is ended or expires.",
    request_body = LoginRequest,
    responses(
        (status = 200, body = SignedIn, description = "The user is signed in."),
        (
            status = 401,
            body = Problem,
            content_type = "application/problem+json",
            description = "`INVALID_CREDENTIALS`: the email address or the password is wrong. \
                           The answer never says which."
        ),
        (
            status = 422,
            body = Problem,
            content_type = "application/problem+json",
            description = "`VALIDATION_FAILED`: `errors` names every invalid field."
        ),
        (
            status = 429,
            body = Problem,
            content_type = "application/problem+json",
            description = "`RATE_LIMITED`: too many requests or failed logins from this network."
        ),
        (
            status = 503,
            body = Problem,
            content_type = "application/problem+json",
            description = "`SERVICE_UNAVAILABLE`: nothing was stored, try again later. \
                           `COMMIT_OUTCOME_UNKNOWN`: there may be a new session."
        ),
    )
)]
pub(crate) async fn login(
    Admitted(client): Admitted,
    State(state): State<AppState>,
    JsonBody(body): JsonBody<LoginRequest>,
) -> Result<impl IntoResponse, Refusal> {
    let request = Login {
        email: body.email,
        password: body.password,
        device_label: body.device_label,
    };
    let SignedInUser { user, tokens } = state.services.logins.login(request, client).await?;
    let signed_in = SignedIn {
        user: user_of(&user)?,
        tokens: tokens_of(&tokens)?,
    };
    Ok((NO_STORE, Json(signed_in)))
}

#[utoipa::path(
    post,
    path = "/api/v1/auth/refresh",
    tag = "Authentication",
    summary = "Exchanges a refresh token for new tokens",
    description = "The session then lasts 30 days from now. Two rules for clients:\n\n\
                   **One refresh at a time.** Every part of an app, also in the background, \
                   must share one running refresh of a session and wait for its result. A \
                   refresh token works once. One that arrives again means that somebody has a \
                   copy, so it ends the session. Two requests at the same time with the same \
                   token do that, too.\n\n\
                   **After an unknown outcome, never send the same token again.** This is \
                   `COMMIT_OUTCOME_UNKNOWN`, any other `5xx` except `SERVICE_UNAVAILABLE`, or \
                   no answer after the request was sent. The token may be used up. Delete both \
                   tokens and let the user sign in again. The old session can stay in the list \
                   until the user ends it or it expires.",
    request_body = RefreshRequest,
    responses(
        (
            status = 200,
            body = Refreshed,
            description = "The old refresh token no longer works. Store both new tokens."
        ),
        (
            status = 401,
            body = Problem,
            content_type = "application/problem+json",
            description = "`UNAUTHENTICATED`: the token cannot be used, for whatever reason. \
                           Delete both tokens and let the user sign in again."
        ),
        (
            status = 422,
            body = Problem,
            content_type = "application/problem+json",
            description = "`VALIDATION_FAILED`: the token is missing."
        ),
        (
            status = 429,
            body = Problem,
            content_type = "application/problem+json",
            description = "`RATE_LIMITED`: too many requests from this network. The token was \
                           not used and may be sent again after `Retry-After`."
        ),
        (
            status = 503,
            body = Problem,
            content_type = "application/problem+json",
            description = "`SERVICE_UNAVAILABLE`: the token was not used and may be sent again \
                           after `Retry-After`. `COMMIT_OUTCOME_UNKNOWN`: the token may be used \
                           up. Never send it again; delete both tokens and let the user sign in \
                           again."
        ),
    )
)]
pub(crate) async fn refresh(
    _: Admitted,
    State(state): State<AppState>,
    Extension(id): Extension<RequestId>,
    JsonBody(body): JsonBody<RefreshRequest>,
) -> Result<impl IntoResponse, Refusal> {
    let token = body.refresh_token.ok_or_else(|| {
        let (field, code) = ("refresh_token", InvalidFieldCode::Required);
        Refusal::invalid(vec![InvalidField { field, code }])
    })?;
    let tokens = state.services.sessions.refresh(&token, id.as_str()).await?;
    let tokens = tokens_of(&tokens)?;
    Ok((NO_STORE, Json(Refreshed { tokens })))
}

#[utoipa::path(
    post,
    path = "/api/v1/auth/logout",
    tag = "Authentication",
    summary = "Ends the session of the access token",
    description = "Can be repeated: a session that has ended already is just as good. With an \
                   expired access token, refresh first. Delete both tokens in any case, also \
                   without an answer.",
    security(("AccessToken" = [])),
    responses(
        (status = 204, description = "The session has ended."),
        (
            status = 401,
            body = Problem,
            content_type = "application/problem+json",
            description = "`TOKEN_EXPIRED`: get a new access token. `UNAUTHENTICATED`: the token \
                           cannot be used."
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
            description = "`SERVICE_UNAVAILABLE`: nothing was changed. \
                           `COMMIT_OUTCOME_UNKNOWN`: the session may have ended. Either way the \
                           request may be sent again."
        ),
    )
)]
pub(crate) async fn logout(
    Authenticated(caller): Authenticated,
    State(state): State<AppState>,
    Extension(id): Extension<RequestId>,
) -> Result<impl IntoResponse, Refusal> {
    state.services.sessions.logout(caller, id.as_str()).await?;
    Ok((StatusCode::NO_CONTENT, NO_STORE))
}

#[utoipa::path(
    get,
    path = "/api/v1/auth/sessions",
    tag = "Authentication",
    summary = "The live sessions of the user, newest login first",
    description = "Read page after page until `next_cursor` is `null`. A refresh moves no \
                   session, so every session that existed at the start and stays live appears \
                   once. Every page shows only what is live at that moment. A session that \
                   starts meanwhile may be missing, also if the clock of the server was set \
                   back: start again from the first page whenever the user opens or refreshes \
                   the list. The current session keeps its place and can be on any page.",
    security(("AccessToken" = [])),
    params(
        (
            "limit" = Option<u16>,
            Query,
            nullable = false,
            minimum = 1,
            maximum = 200,
            description = "The most sessions on one page. 50 if it is missing."
        ),
        (
            "cursor" = Option<String>,
            Query,
            nullable = false,
            description = "The `next_cursor` of the page before. Missing for the first page."
        ),
    ),
    responses(
        (status = 200, body = SessionList, description = "One page of the list."),
        (
            status = 401,
            body = Problem,
            content_type = "application/problem+json",
            description = "`TOKEN_EXPIRED`: get a new access token. `UNAUTHENTICATED`: sign in \
                           again; the session of the token may have ended."
        ),
        (
            status = 422,
            body = Problem,
            content_type = "application/problem+json",
            description = "`VALIDATION_FAILED`: `limit` or `cursor` is not valid or appears \
                           twice. Neither is ever corrected silently."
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
            description = "`SERVICE_UNAVAILABLE`: try again later."
        ),
    )
)]
pub(crate) async fn list(
    Authenticated(caller): Authenticated,
    PageQuery { limit, after }: PageQuery,
    State(state): State<AppState>,
) -> Result<impl IntoResponse, Refusal> {
    let page = state.services.sessions.list(caller, after, limit).await?;
    let data = page.sessions.into_iter().map(session_of);
    let list = SessionList {
        data: data.collect::<Result<_, _>>()?,
        page: Page::new(page.next, limit),
    };
    Ok((NO_STORE, Json(list)))
}

#[utoipa::path(
    delete,
    path = "/api/v1/auth/sessions/{id}",
    tag = "Authentication",
    summary = "Ends one of the user's sessions",
    description = "It can be the current one. Can be repeated: a session that has ended already \
                   is just as good. The access token of an ended session still works for other \
                   requests until it expires, at most 15 minutes.",
    security(("AccessToken" = [])),
    params(("id" = String, Path, format = Uuid, description = "The `id` from the list.")),
    responses(
        (status = 204, description = "The session has ended."),
        (
            status = 401,
            body = Problem,
            content_type = "application/problem+json",
            description = "`TOKEN_EXPIRED`: get a new access token. `UNAUTHENTICATED`: sign in \
                           again; the session of the token may have ended."
        ),
        (
            status = 404,
            body = Problem,
            content_type = "application/problem+json",
            description = "`NOT_FOUND`: the user has no such session."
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
            description = "`SERVICE_UNAVAILABLE`: nothing was changed. \
                           `COMMIT_OUTCOME_UNKNOWN`: the session may have ended. Either way the \
                           request may be sent again."
        ),
    )
)]
pub(crate) async fn end(
    Authenticated(caller): Authenticated,
    target: Result<Path<String>, PathRejection>,
    State(state): State<AppState>,
    Extension(id): Extension<RequestId>,
) -> Result<impl IntoResponse, Refusal> {
    // What is no ID at all is as unknown as the ID of somebody else.
    let target = target.ok().and_then(|Path(text)| SessionId::parse(&text));
    let target = target.ok_or(ProblemCode::NotFound)?;
    state
        .services
        .sessions
        .end(caller, target, id.as_str())
        .await?;
    Ok((StatusCode::NO_CONTENT, NO_STORE))
}

fn session_of(session: SessionSummary) -> Result<Session, ProblemCode> {
    let label = session.device_label.as_ref().map(DeviceLabel::as_str);
    Ok(Session {
        id: session.id.to_string(),
        device_label: label.map(str::to_owned),
        created_at: timestamp(session.created_at)?,
        last_used_at: timestamp(session.last_used_at)?,
        expires_at: timestamp(session.expires_at)?,
        is_current: session.is_current,
    })
}
