use super::SettlementAccess;
use crate::ports::SettlementStore;

/// Lets the contract tests write what `SettlementService` will write. Compiled for tests
/// only and private to this crate, so it opens no way around settlement.
pub(crate) fn open(access: SettlementAccess<'_>) -> &mut dyn SettlementStore {
    access.into_store()
}
