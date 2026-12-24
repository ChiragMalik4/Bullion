//! Checked by the compiler: every port works as the trait object that services and
//! adapters exchange, and can be used from any thread.

use std::sync::Arc;

use application::SettlementAccess;
use application::ports::*;

fn shared<T: ?Sized + Send + Sync>() {}
fn owned<T: ?Sized + Send>() {}

#[test]
fn providers_and_supporting_ports_can_be_shared() {
    shared::<Arc<dyn InstrumentProvider>>();
    shared::<Arc<dyn HistoricalDataProvider>>();
    shared::<Arc<dyn LiveMarketDataProvider>>();
    shared::<Arc<dyn ExecutionProvider>>();
    shared::<Arc<dyn AccountProvider>>();
    shared::<Arc<dyn OrderAccountAccess>>();
    shared::<Arc<dyn AccountManagement>>();
    shared::<Arc<dyn AccountQueries>>();
    shared::<Arc<dyn AccountPersistence>>();
    shared::<Arc<dyn RegistrationUnitOfWorkFactory>>();
    shared::<Arc<dyn QuoteSource>>();
    shared::<Arc<dyn Clock>>();
    shared::<Arc<dyn IdGenerator>>();
}

#[test]
fn transactions_and_repositories_can_move_between_threads() {
    owned::<Box<dyn OrderUnitOfWork>>();
    owned::<Box<dyn AccountUnitOfWork>>();
    owned::<Box<dyn RegistrationUnitOfWork>>();
    owned::<SettlementAccess<'_>>();
    owned::<&mut dyn SettlementStore>();
    owned::<&mut dyn AccountStore>();
    owned::<&mut dyn NewAccountStore>();
    owned::<&mut dyn AccountReader>();
    owned::<&mut dyn OrderRepository>();
    owned::<&mut dyn TradeReader>();
    owned::<&mut dyn TradeRepository>();
    owned::<&mut dyn LedgerRepository>();
    owned::<&mut dyn HoldingRepository>();
    owned::<&mut dyn PortfolioRepository>();
}

/// The composition root holds the whole provider and gives each service one part.
#[test]
fn the_account_provider_converts_into_each_part() {
    type Convert<T> = fn(Arc<dyn AccountProvider>) -> Arc<T>;
    let _: Convert<dyn OrderAccountAccess> = |provider| provider;
    let _: Convert<dyn AccountManagement> = |provider| provider;
    let _: Convert<dyn AccountQueries> = |provider| provider;
}
