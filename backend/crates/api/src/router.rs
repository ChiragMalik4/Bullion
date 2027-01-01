use axum::Router;
use axum::middleware::{from_fn, from_fn_with_state};
use tower_http::catch_panic::CatchPanicLayer;
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use crate::problem::{self, ProblemCode};
use crate::{AppState, auth, client, codes, health, request_id, request_log, sessions};

/// The complete HTTP interface.
pub fn router(state: AppState) -> Router {
    assemble(documented_routes().into(), state)
}

/// Every route together with its documentation. `routes!` takes path and method from the
/// documentation of the handler, so the two cannot differ.
pub(crate) fn documented_routes() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(health::health))
        .routes(routes!(health::ready))
        .routes(routes!(auth::register))
        .routes(routes!(auth::me, auth::delete_me))
        .routes(routes!(sessions::login))
        .routes(routes!(sessions::refresh))
        .routes(routes!(sessions::logout))
        .routes(routes!(sessions::list))
        .routes(routes!(sessions::end))
        .routes(routes!(codes::verify_email))
        .routes(routes!(codes::resend))
        .routes(routes!(codes::forgot))
        .routes(routes!(codes::reset))
}

/// Adds the fallbacks and the middleware that every route gets.
pub(crate) fn assemble(routes: Router<AppState>, state: AppState) -> Router {
    routes
        .fallback(async || ProblemCode::NotFound)
        // Axum adds the `Allow` header, after the layers below.
        .method_not_allowed_fallback(async || ProblemCode::MethodNotAllowed)
        // The last layer runs first: ID, log, problem details, panics, proxies.
        .layer(from_fn_with_state(state.clone(), client::ignore_proxies))
        .layer(CatchPanicLayer::custom(problem::from_panic))
        .layer(from_fn(problem::render))
        .layer(from_fn(request_log::log))
        .layer(from_fn_with_state(state.clone(), request_id::assign))
        .with_state(state)
}
