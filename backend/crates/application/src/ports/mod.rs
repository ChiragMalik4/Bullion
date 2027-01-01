//! The contracts between Bullion's use cases and the outside world.
//!
//! The five **provider ports** are [`InstrumentProvider`], [`HistoricalDataProvider`],
//! [`LiveMarketDataProvider`], [`ExecutionProvider`] and [`AccountProvider`]. The rest
//! are supporting ports. Only canonical domain types cross them: no vendor payload, no
//! SQL type.
//!
//! A trait cannot force an adapter to keep every promise in its documentation. The
//! contract tests check the ones the compiler does not.

mod account;
mod account_persistence;
mod background;
mod cleanup;
mod clock;
mod codes;
mod deletion;
mod email;
mod error;
mod execution;
mod historical;
mod ids;
mod instrument;
mod live;
mod quote_source;
mod repositories;
mod security;
mod sessions;
mod unit_of_work;
mod users;

pub use account::{
    AccountManagement, AccountProvider, AccountQueries, FundsCheck, OrderAccountAccess, OrderCheck,
    ResetRequest,
};
pub use account_persistence::AccountPersistence;
pub use background::{Background, BackgroundPlace, Delivery, Work};
pub use cleanup::{CleanUp, CleanUpError, OldRecords};
pub use clock::{Clock, MonotonicClock, Pause};
pub use codes::{
    CodeRecord, CodeState, NewCode, ResetStore, ResetUnitOfWork, VerificationStore,
    VerificationUnitOfWork, WrongCode,
};
pub use deletion::{Deletion, DeletionOrder, UserDeletion, UserDeletionError};
pub use email::{CodeEmail, EmailSender, EmailSenderError};
pub use error::{
    AccountError, CommitError, ExecutionError, ProviderError, ProviderErrorKind, RepositoryError,
    SessionStoreError, UnitOfWorkError,
};
pub use execution::{ExecutionContext, ExecutionOutcome, ExecutionProvider, OrderIntent};
pub use historical::{CandleRequest, HistoricalDataProvider};
pub use ids::IdGenerator;
pub use instrument::InstrumentProvider;
pub use live::{
    Channel, LiveMarketDataProvider, MarketEvent, MarketSnapshot, ProviderStatus,
    SubscriptionRequest,
};
pub use quote_source::QuoteSource;
pub use repositories::{
    AccountReader, HoldingRepository, LedgerRepository, OrderDetails, OrderRepository,
    PortfolioRepository, RequestHash, SecurityClosingQuote, StoredOrder, TradeReader,
    TradeRepository,
};
pub use security::{
    AccessTokenError, AccessTokens, CodeHasher, PasswordCheck, PasswordHasher, PasswordHasherError,
    SecretError, SecretGenerator,
};
pub use sessions::{
    CredentialReader, Credentials, LiveSession, OwnCredentialReader, RefreshUnitOfWork, Rotation,
    SessionEnding, SessionQuery, SessionReader, SessionRecord, SessionStart, SessionStore,
    SessionToEnd,
};
pub use unit_of_work::{
    AccountStore, AccountUnitOfWork, NewAccount, NewAccountStore, OrderUnitOfWork,
    RegistrationUnitOfWork, RegistrationUnitOfWorkFactory, SettlementStore,
};
pub use users::{
    NewSession, NewUser, NewUserRecords, NewUserStore, NewWatchlist, RegistrationRecord, UserReader,
};
