use axum::Router;
use axum::middleware::{from_fn, from_fn_with_state};
use axum::routing::get;
use tower_http::catch_panic::CatchPanicLayer;

use crate::problem::{self, ProblemCode};
use crate::{AppState, health, request_id, request_log};

/// The complete HTTP interface.
pub fn router(state: AppState) -> Router {
    let routes = Router::new()
        .route("/health", get(health::health))
        .route("/ready", get(health::ready));
    assemble(routes, state)
}

/// Adds the fallbacks and the middleware that every route gets.
pub(crate) fn assemble(routes: Router<AppState>, state: AppState) -> Router {
    routes
        .fallback(async || ProblemCode::NotFound)
        // Axum adds the `Allow` header, after the layers below.
        .method_not_allowed_fallback(async || ProblemCode::MethodNotAllowed)
        // The last layer runs first: ID, log, problem details, panics.
        .layer(CatchPanicLayer::custom(problem::from_panic))
        .layer(from_fn(problem::render))
        .layer(from_fn(request_log::log))
        .layer(from_fn_with_state(state.clone(), request_id::assign))
        .with_state(state)
}
