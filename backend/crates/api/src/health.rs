//! `/health` and `/ready` (`API_SPECIFICATION` §5.1).

use application::Feature;
use axum::Json;
use axum::extract::State;
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use serde::Serialize;
use utoipa::ToSchema;

use crate::AppState;
use crate::problem::NotAProblem;

/// The answers describe this moment only.
const NO_STORE: [(header::HeaderName, &str); 1] = [(header::CACHE_CONTROL, "no-store")];

// The comments on the types below are published in the contract.

/// The process responds.
#[derive(Serialize, ToSchema)]
pub(crate) struct Health {
    status: HealthStatus,
}

#[derive(Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
enum HealthStatus {
    Ok,
}

/// Whether the server can answer requests, and separately which features work.
#[derive(Serialize, ToSchema)]
pub(crate) struct Readiness {
    /// About the server only. A feature that does not work never changes it.
    status: ServerStatus,
    #[schema(value_type = Vec<ReadinessCheck>)]
    checks: [ReadinessCheck; 2],
    /// Always lists every feature.
    #[schema(value_type = Vec<FeatureState>)]
    features: [FeatureState; 5],
}

#[derive(Serialize, ToSchema)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
enum ServerStatus {
    Ready,
    NotReady,
}

/// Something the server needs to be ready.
#[derive(Serialize, ToSchema)]
struct ReadinessCheck {
    name: CheckName,
    status: CheckStatus,
}

/// More checks will be added.
#[derive(Serialize, ToSchema)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub(crate) enum CheckName {
    ProviderConfiguration,
    Database,
}

#[derive(Serialize, ToSchema)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
enum CheckStatus {
    Ok,
    Failed,
}

/// Whether one feature works at this moment.
#[derive(Serialize, ToSchema)]
struct FeatureState {
    name: FeatureName,
    status: FeatureStatus,
    /// Present only if the feature is unavailable.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    reason: Option<UnavailableReason>,
}

/// More features will be added.
#[derive(Serialize, ToSchema)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub(crate) enum FeatureName {
    Instruments,
    HistoricalData,
    LiveQuotes,
    MarketDepth,
    Trading,
}

#[derive(Serialize, ToSchema)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
enum FeatureStatus {
    Available,
    Unavailable,
}

/// Why a feature does not work. More reasons will be added.
#[derive(Serialize, ToSchema)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub(crate) enum UnavailableReason {
    NotImplemented,
    Disabled,
    NotSupported,
    Starting,
    DependencyUnavailable,
}

// Looks at nothing else, so it stays `ok` while shutting down.
#[utoipa::path(
    get,
    path = "/health",
    tag = "System",
    summary = "Whether the process responds",
    description = "Says nothing about features. Stays `ok` while the server stops.",
    responses((status = 200, body = Health, description = "The process responds."))
)]
pub(crate) async fn health() -> impl IntoResponse {
    let status = HealthStatus::Ok;
    (NO_STORE, Json(Health { status }))
}

#[utoipa::path(
    get,
    path = "/ready",
    tag = "System",
    summary = "Whether the server can answer requests, and which features work",
    description = "Both answers have the same body. `READY` never means that market data or \
                   trading works; that is in `features`.",
    responses(
        (status = 200, body = Readiness, description = "The server can answer requests."),
        (
            status = 503,
            body = Readiness,
            description = "The server cannot answer requests, for example while it stops \
                           or its database is away. Not problem details."
        ),
    )
)]
pub(crate) async fn ready(State(state): State<AppState>) -> Response {
    let readiness = state.services.readiness.check();
    let (code, status) = if readiness.is_ready {
        (StatusCode::OK, ServerStatus::Ready)
    } else {
        (StatusCode::SERVICE_UNAVAILABLE, ServerStatus::NotReady)
    };
    let check = |name, works| ReadinessCheck {
        name,
        status: if works {
            CheckStatus::Ok
        } else {
            CheckStatus::Failed
        },
    };
    let body = Readiness {
        status,
        checks: [
            // The server does not start with providers that were refused.
            check(CheckName::ProviderConfiguration, true),
            check(CheckName::Database, readiness.database_works),
        ],
        features: readiness.features.entries().map(feature_state),
    };
    (code, NotAProblem, NO_STORE, Json(body)).into_response()
}

fn feature_state((feature, status): (Feature, application::FeatureStatus)) -> FeatureState {
    let (status, reason) = match status {
        application::FeatureStatus::Available => (FeatureStatus::Available, None),
        application::FeatureStatus::Unavailable(reason) => {
            (FeatureStatus::Unavailable, Some(reason.into()))
        }
    };
    FeatureState {
        name: feature.into(),
        status,
        reason,
    }
}

impl From<Feature> for FeatureName {
    fn from(feature: Feature) -> Self {
        match feature {
            Feature::Instruments => Self::Instruments,
            Feature::HistoricalData => Self::HistoricalData,
            Feature::LiveQuotes => Self::LiveQuotes,
            Feature::MarketDepth => Self::MarketDepth,
            Feature::Trading => Self::Trading,
        }
    }
}

impl From<application::UnavailableReason> for UnavailableReason {
    fn from(reason: application::UnavailableReason) -> Self {
        use application::UnavailableReason as Reason;
        match reason {
            Reason::NotImplemented => Self::NotImplemented,
            Reason::Disabled => Self::Disabled,
            Reason::NotSupported => Self::NotSupported,
            Reason::Starting => Self::Starting,
            Reason::DependencyUnavailable => Self::DependencyUnavailable,
        }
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
pub const fn reason_name(reason: application::UnavailableReason) -> &'static str {
    use application::UnavailableReason;
    match reason {
        UnavailableReason::NotImplemented => "NOT_IMPLEMENTED",
        UnavailableReason::Disabled => "DISABLED",
        UnavailableReason::NotSupported => "NOT_SUPPORTED",
        UnavailableReason::Starting => "STARTING",
        UnavailableReason::DependencyUnavailable => "DEPENDENCY_UNAVAILABLE",
    }
}
