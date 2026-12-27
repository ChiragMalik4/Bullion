//! One adapter for each provider port.
//!
//! Four are stubs so far; only `virtual` accounts work. A stub reports `NotImplemented`,
//! lists no features and refuses every operation, so nobody can mistake it for a working
//! provider. Making an adapter performs no I/O, because the data-mode policy has not run yet
//! at that point.

mod local;
mod paper;
mod simulated;
mod synthetic;
mod virtual_account;

use application::ports::{ProviderError, ProviderErrorKind};
use domain::ProviderCode;

pub use local::LocalInstrumentAdapter;
pub use paper::PaperExecutionAdapter;
pub use simulated::SimulatedLiveAdapter;
pub use synthetic::SyntheticHistoryAdapter;
pub use virtual_account::VirtualAccountAdapter;

/// The synthetic history and the simulated live feed come from one simulator, so their
/// data names the same provider.
const SIMULATOR: &str = "bullion-simulator";

/// The answer of a stub to every operation.
fn not_implemented(provider: &ProviderCode) -> ProviderError {
    ProviderError {
        kind: ProviderErrorKind::Unsupported,
        provider: provider.clone(),
        retryable: false,
    }
}
