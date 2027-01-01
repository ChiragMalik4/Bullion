//! Use cases and the port traits that adapters implement.
//!
//! Depends only on `domain`. Who may use which port, and what the compiler enforces,
//! is described in ADR-0008.

mod auth;
mod capabilities;
mod cleanup;
mod data_mode;
mod features;
pub mod ports;
mod providers;
mod rate_limit;
mod readiness;
mod request_ids;
mod settlement;
#[cfg(any(test, feature = "test-support"))]
pub mod test_support;

pub use auth::{
    AuthenticationService, Caller, CodePorts, DeletionError, DeletionPorts,
    EmailVerificationService, FieldError, FieldProblem, LoginError, LoginPorts, LoginRequest,
    LoginService, PasswordResetService, ProfileError, ProfileService, Registered,
    RegistrationError, RegistrationPorts, RegistrationRequest, RegistrationService, RequestField,
    ResetError, ResetPorts, ResetRequest, SessionError, SessionPage, SessionPorts, SessionService,
    SessionSummary, SessionTokens, SignedIn, Unauthenticated, UserDeletionService, UserProfile,
    VerificationError, VerificationPorts,
};
pub use capabilities::{
    AccountCapabilities, AccountFeatures, AccountKind, Capability, Currency, DataKind,
    DepthFeatures, ExecutionCapabilities, ExecutionFeatures, ExecutionModel,
    HistoricalCapabilities, HistoricalFeatures, InstrumentCapabilities, InstrumentFeatures,
    IntervalSupport, LiveCapabilities, LiveFeatures, QuoteFeatures, RateLimit, UnavailableReason,
    UpdateModel,
};
pub use cleanup::{CleanUpReport, CleanUpService, CleanedUp};
pub use data_mode::{DataModeViolation, DataSources, Feed, MarketDataMode, check_data_mode};
pub use features::{Feature, FeatureReport, FeatureStatus, ProviderCapabilities, feature_report};
pub use providers::{ApprovalError, ApprovedProviders, Providers};
pub use rate_limit::{ClientNetwork, CountedReset, LoginAttempt, RateLimiter, ResetEvent, TooMany};
pub use readiness::{Readiness, ReadinessService};
pub use request_ids::RequestIdService;
pub use settlement::SettlementAccess;
