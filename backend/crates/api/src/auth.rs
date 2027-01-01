//! Registration, the own profile and its deletion (`API_SPECIFICATION` §5.2).

use application::{
    FieldError, FieldProblem, Registered, RegistrationRequest, RequestField, SessionTokens,
    UserProfile,
};
use axum::Json;
use axum::extract::{Extension, State};
use axum::http::{StatusCode, header};
use axum::response::IntoResponse;
use serde::{Deserialize, Serialize};
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;
use utoipa::ToSchema;

use crate::AppState;
use crate::access::Authenticated;
use crate::body::JsonBody;
use crate::client::{Admitted, Network};
use crate::problem::{InvalidField, InvalidFieldCode, Problem, ProblemCode, Refusal};
use crate::request_id::RequestId;

// The comments on the types and operations below are published in the contract.

pub(crate) const NO_STORE: [(header::HeaderName, &str); 1] = [(header::CACHE_CONTROL, "no-store")];

// Every field is optional here, so that all missing ones can be reported together. No `Debug`:
// it contains a password.
/// A new user.
#[derive(Deserialize, ToSchema)]
pub(crate) struct RegisterRequest {
    /// Compared without its case, and shown as entered here.
    #[schema(required = true, nullable = false, format = Email, max_length = 254)]
    email: Option<String>,
    /// Any characters. Must be neither a common password nor the email address.
    #[schema(
        required = true, nullable = false, format = Password, min_length = 15, max_length = 128
    )]
    password: Option<String>,
    /// How the user wants to be called. No spaces at the ends and no control characters.
    #[schema(nullable = false, min_length = 1, max_length = 50)]
    display_name: Option<String>,
    /// The user declares to be 18 or older. Must be `true`.
    #[schema(required = true, nullable = false)]
    adult_declaration: Option<bool>,
    /// The version of the notice that the user has read and accepted. Must be the current one.
    #[schema(required = true, nullable = false, min_length = 1, max_length = 40)]
    notice_version: Option<String>,
    /// What to call this device in the user's list of sessions. Same rules as `display_name`.
    /// Only a description: it proves nothing and changes nothing else.
    #[schema(nullable = false, min_length = 1, max_length = 50)]
    device_label: Option<String>,
}

/// A new user who is signed in on this device.
#[derive(Serialize, ToSchema)]
pub(crate) struct Registration {
    user: User,
    tokens: Tokens,
}

/// The signed-in user.
#[derive(Serialize, ToSchema)]
pub(crate) struct User {
    #[schema(format = Uuid)]
    id: String,
    email: String,
    /// Placing an order needs a verified email address.
    email_verified: bool,
    /// Missing if the user has not chosen one.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    display_name: Option<String>,
    #[schema(format = DateTime)]
    created_at: String,
}

/// The secrets of one session. Keep them only in the secure storage of the device.
#[derive(Serialize, ToSchema)]
pub(crate) struct Tokens {
    /// Sent with every request as `Authorization: Bearer …`.
    access_token: String,
    #[schema(format = DateTime)]
    access_expires_at: String,
    /// Shown only once.
    refresh_token: String,
    #[schema(format = DateTime)]
    refresh_expires_at: String,
    token_type: TokenType,
}

#[derive(Serialize, ToSchema)]
pub(crate) enum TokenType {
    Bearer,
}

// No `Debug`: it contains a password.
/// The user confirms with their password that they want to be deleted.
#[derive(Deserialize, ToSchema)]
pub(crate) struct DeleteUserRequest {
    /// The current one.
    #[schema(required = true, nullable = false, format = Password, max_length = 128)]
    password: Option<String>,
}

#[utoipa::path(
    post,
    path = "/api/v1/auth/register",
    tag = "Authentication",
    summary = "Creates a user with a virtual account of ₹10,00,000, and signs them in",
    description = "Never repeat this request automatically. After `COMMIT_OUTCOME_UNKNOWN`, or \
                   if no answer arrives, the user may or may not exist. Let the user try again: \
                   `EMAIL_ALREADY_REGISTERED` then usually means that the first attempt worked, \
                   but somebody else may have registered the address.",
    request_body = RegisterRequest,
    responses(
        (status = 201, body = Registration, description = "The user exists and is signed in."),
        (
            status = 409,
            body = Problem,
            content_type = "application/problem+json",
            description = "`EMAIL_ALREADY_REGISTERED`: a user has this email address."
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
            description = "`RATE_LIMITED`: too many requests from this network."
        ),
        (
            status = 503,
            body = Problem,
            content_type = "application/problem+json",
            description = "`SERVICE_UNAVAILABLE`: nothing was stored, try again later. \
                           `COMMIT_OUTCOME_UNKNOWN`: the user may or may not exist."
        ),
    )
)]
pub(crate) async fn register(
    _: Admitted,
    State(state): State<AppState>,
    Extension(id): Extension<RequestId>,
    JsonBody(body): JsonBody<RegisterRequest>,
) -> Result<impl IntoResponse, Refusal> {
    let request = RegistrationRequest {
        email: body.email,
        password: body.password,
        display_name: body.display_name,
        adult_declaration: body.adult_declaration,
        notice_version: body.notice_version,
        device_label: body.device_label,
    };
    let Registered { user, tokens } = state
        .services
        .registration
        .register(request, id.as_str())
        .await?;
    let registration = Registration {
        user: user_of(&user)?,
        tokens: tokens_of(&tokens)?,
    };
    Ok((StatusCode::CREATED, NO_STORE, Json(registration)))
}

#[utoipa::path(
    get,
    path = "/api/v1/me",
    tag = "Authentication",
    summary = "The signed-in user",
    security(("AccessToken" = [])),
    responses(
        (status = 200, body = User, description = "The user of the access token."),
        (
            status = 401,
            body = Problem,
            content_type = "application/problem+json",
            description = "`TOKEN_EXPIRED`: get a new access token. `UNAUTHENTICATED`: sign in \
                           again."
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
pub(crate) async fn me(
    Authenticated(caller): Authenticated,
    State(state): State<AppState>,
) -> Result<impl IntoResponse, Refusal> {
    let user = state.services.profiles.profile(caller.user_id).await?;
    Ok((NO_STORE, Json(user_of(&user)?)))
}

#[utoipa::path(
    delete,
    path = "/api/v1/me",
    tag = "Authentication",
    summary = "Deletes the signed-in user and everything that belongs to them",
    description = "Cannot be undone. Ask the user for their current password and for a clear \
                   confirmation. After several wrong passwords, here or at the login, the \
                   answer takes up to 4 seconds longer.\n\n\
                   After `204`, delete both tokens and all data of this user on the device. \
                   Other devices notice it at their next request or refresh.\n\n\
                   **Never repeat this request automatically.** After \
                   `COMMIT_OUTCOME_UNKNOWN`, a `500` or no answer, the user may or may not \
                   exist. Ask `GET /api/v1/me`: `UNAUTHENTICATED` means that they are gone. \
                   `200` means that they existed at that moment; let the user decide whether to \
                   try again, which is safe.",
    security(("AccessToken" = [])),
    request_body = DeleteUserRequest,
    responses(
        (status = 204, description = "The user is deleted."),
        (
            status = 401,
            body = Problem,
            content_type = "application/problem+json",
            description = "`TOKEN_EXPIRED`: nothing was deleted, get a new access token. \
                           `UNAUTHENTICATED`: sign in again; the session may have ended, or the \
                           user may not exist any more."
        ),
        (
            status = 422,
            body = Problem,
            content_type = "application/problem+json",
            description = "`VALIDATION_FAILED`: the password is missing or too long. \
                           `PASSWORD_INCORRECT`: it is not the current one. Nothing was deleted."
        ),
        (
            status = 429,
            body = Problem,
            content_type = "application/problem+json",
            description = "`RATE_LIMITED`: too many requests of this user, or too many wrong \
                           passwords from this network, those of logins included."
        ),
        (
            status = 503,
            body = Problem,
            content_type = "application/problem+json",
            description = "`SERVICE_UNAVAILABLE`: nothing was deleted, try again later. \
                           `COMMIT_OUTCOME_UNKNOWN`: everything or nothing was deleted."
        ),
    )
)]
pub(crate) async fn delete_me(
    Authenticated(caller): Authenticated,
    Network(client): Network,
    State(state): State<AppState>,
    JsonBody(body): JsonBody<DeleteUserRequest>,
) -> Result<impl IntoResponse, Refusal> {
    let password = body.password.as_deref();
    let deletions = &state.services.deletions;
    deletions.delete(caller, password, client).await?;
    Ok((StatusCode::NO_CONTENT, NO_STORE))
}

pub(crate) fn user_of(user: &UserProfile) -> Result<User, ProblemCode> {
    Ok(User {
        id: user.id.to_string(),
        email: user.email.original().to_owned(),
        email_verified: user.is_email_verified,
        display_name: user.name.as_ref().map(|name| name.as_str().to_owned()),
        created_at: timestamp(user.created_at)?,
    })
}

pub(crate) fn tokens_of(tokens: &SessionTokens) -> Result<Tokens, ProblemCode> {
    Ok(Tokens {
        access_token: tokens.access_token.reveal().to_owned(),
        access_expires_at: timestamp(tokens.access_expires_at)?,
        refresh_token: tokens.refresh_token.reveal().to_owned(),
        refresh_expires_at: timestamp(tokens.refresh_expires_at)?,
        token_type: TokenType::Bearer,
    })
}

/// Fails only for years that no clock shows.
pub(crate) fn timestamp(time: OffsetDateTime) -> Result<String, ProblemCode> {
    time.format(&Rfc3339).map_err(|_| ProblemCode::Internal)
}

impl From<FieldError> for InvalidField {
    fn from(error: FieldError) -> Self {
        let field = match error.field {
            RequestField::Email => "email",
            RequestField::Password => "password",
            RequestField::DisplayName => "display_name",
            RequestField::AdultDeclaration => "adult_declaration",
            RequestField::NoticeVersion => "notice_version",
            RequestField::DeviceLabel => "device_label",
            RequestField::Code => "code",
            RequestField::NewPassword => "new_password",
        };
        let code = match error.problem {
            FieldProblem::Required => InvalidFieldCode::Required,
            FieldProblem::Invalid => InvalidFieldCode::Invalid,
            FieldProblem::TooShort => InvalidFieldCode::TooShort,
            FieldProblem::TooLong => InvalidFieldCode::TooLong,
            FieldProblem::TooCommon => InvalidFieldCode::TooCommon,
            FieldProblem::MustBeTrue => InvalidFieldCode::MustBeTrue,
            FieldProblem::NotCurrent => InvalidFieldCode::NotCurrent,
        };
        Self { field, code }
    }
}
