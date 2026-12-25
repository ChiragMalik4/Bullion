//! `/health` and `/ready` (`API_SPECIFICATION` §5.1).

use application::{Feature, FeatureStatus, UnavailableReason};
use axum::Json;
use axum::extract::State;
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use serde::Serialize;

use crate::AppState;
use crate::problem::NotAProblem;

/// The answers describe this moment only.
const NO_STORE: [(header::HeaderName, &str); 1] = [(header::CACHE_CONTROL, "no-store")];

#[derive(Serialize)]
struct Health {
    status: &'static str,
}

#[derive(Serialize)]
struct Ready {
    status: &'static str,
    checks: [Check; 1],
    features: [FeatureState; 5],
}

#[derive(Serialize)]
struct Check {
    name: &'static str,
    status: &'static str,
}

#[derive(Serialize)]
struct FeatureState {
    name: &'static str,
    status: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    reason: Option<&'static str>,
}

/// The process responds. Looks at nothing else, so it stays `ok` while shutting down.
pub(crate) async fn health() -> impl IntoResponse {
    (NO_STORE, Json(Health { status: "ok" }))
}

pub(crate) async fn ready(State(state): State<AppState>) -> Response {
    let readiness = state.readiness.check();
    let (code, status) = if readiness.is_ready {
        (StatusCode::OK, "READY")
    } else {
        (StatusCode::SERVICE_UNAVAILABLE, "NOT_READY")
    };
    let body = Ready {
        status,
        // The server does not start with providers that were refused.
        checks: [Check {
            name: "PROVIDER_CONFIGURATION",
            status: "OK",
        }],
        features: readiness.features.entries().map(feature_state),
    };
    (code, NotAProblem, NO_STORE, Json(body)).into_response()
}

const fn feature_state((feature, status): (Feature, FeatureStatus)) -> FeatureState {
    let (status, reason) = match status {
        FeatureStatus::Available => ("AVAILABLE", None),
        FeatureStatus::Unavailable(reason) => ("UNAVAILABLE", Some(reason_name(reason))),
    };
    FeatureState {
        name: feature_name(feature),
        status,
        reason,
    }
}

/// The name of a feature in the API.
pub const fn feature_name(feature: Feature) -> &'static str {
    match feature {
        Feature::Instruments => "INSTRUMENTS",
        Feature::HistoricalData => "HISTORICAL_DATA",
        Feature::LiveQuotes => "LIVE_QUOTES",
        Feature::MarketDepth => "MARKET_DEPTH",
        Feature::Trading => "TRADING",
    }
}

/// The name in the API of the reason why a feature does not work.
pub const fn reason_name(reason: UnavailableReason) -> &'static str {
    match reason {
        UnavailableReason::NotImplemented => "NOT_IMPLEMENTED",
        UnavailableReason::Disabled => "DISABLED",
        UnavailableReason::NotSupported => "NOT_SUPPORTED",
        UnavailableReason::Starting => "STARTING",
        UnavailableReason::DependencyUnavailable => "DEPENDENCY_UNAVAILABLE",
    }
}
