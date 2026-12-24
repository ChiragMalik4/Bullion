//! Use cases and the port traits that adapters implement.
//!
//! Depends only on `domain`. Who may use which port, and what the compiler enforces,
//! is described in ADR-0008.

mod capabilities;
mod features;
pub mod ports;
mod settlement;
#[cfg(any(test, feature = "test-support"))]
pub mod test_support;

pub use capabilities::{
    AccountCapabilities, AccountFeatures, AccountKind, Capability, Currency, DataKind,
    DepthFeatures, ExecutionCapabilities, ExecutionFeatures, ExecutionModel,
    HistoricalCapabilities, HistoricalFeatures, InstrumentCapabilities, InstrumentFeatures,
    IntervalSupport, LiveCapabilities, LiveFeatures, QuoteFeatures, RateLimit, UnavailableReason,
    UpdateModel,
};
pub use features::{Feature, FeatureReport, FeatureStatus, ProviderCapabilities, feature_report};
pub use settlement::SettlementAccess;
