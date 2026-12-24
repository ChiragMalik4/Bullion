use crate::ports::SettlementStore;

/// Permission to settle an order within a transaction (ADR-0008).
///
/// `OrderService` receives it from its transaction and can only pass it on. The way
/// to open it is visible in the `settlement` module alone, so no other code, in this
/// crate or outside, can write a trade through it:
///
/// ```compile_fail,E0624
/// # use application::SettlementAccess;
/// fn open(access: SettlementAccess<'_>) {
///     access.into_store();
/// }
/// ```
///
/// It borrows the transaction, which cannot be committed or used for anything else
/// until the handle is gone.
pub struct SettlementAccess<'a> {
    store: &'a mut dyn SettlementStore,
}

impl<'a> SettlementAccess<'a> {
    /// Called by the persistence adapter that owns the transaction.
    pub fn new(store: &'a mut dyn SettlementStore) -> Self {
        Self { store }
    }

    /// Never widen this visibility: it is what makes settlement the only trade writer.
    #[cfg_attr(
        not(any(test, feature = "test-support")),
        expect(
            dead_code,
            reason = "SettlementService, its only user, is not written yet"
        )
    )]
    pub(in crate::settlement) fn into_store(self) -> &'a mut dyn SettlementStore {
        self.store
    }
}
