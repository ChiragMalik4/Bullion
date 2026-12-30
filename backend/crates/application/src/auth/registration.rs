use std::sync::Arc;

use domain::{
    AccountId, AuditEntryId, CodePurpose, DeviceLabel, EmailAddress, FIRST_WATCHLIST_NAME,
    INITIAL_CAPITAL, NOTICE_VERSION, Password, PasswordError, UserId, UserName, WatchlistId,
};
use tracing::error;

use super::codes::CodePorts;
use super::fields::Wrong;
use super::issue::Issuer;
use super::{FieldError, FieldProblem, RequestField, SessionTokens, UserProfile};
use crate::ApprovedProviders;
use crate::ports::{
    AccessTokens, AccountError, AccountManagement, Clock, CommitError, IdGenerator, NewAccount,
    NewCode, NewSession, NewUser, NewWatchlist, PasswordHasher, PasswordHasherError,
    RegistrationRecord, RegistrationUnitOfWork, RegistrationUnitOfWorkFactory, RepositoryError,
    SecretGenerator,
};

/// What a new user sent. Nothing of it has been checked, and a missing field is `None`.
/// Contains a password, so it has no `Debug`.
#[derive(Clone, Default)]
pub struct RegistrationRequest {
    pub email: Option<String>,
    pub password: Option<String>,
    pub display_name: Option<String>,
    pub adult_declaration: Option<bool>,
    pub notice_version: Option<String>,
    pub device_label: Option<String>,
}

/// Why nobody was registered. Only after `OutcomeUnknown` something may have been stored.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RegistrationError {
    /// Every wrong field, in the order of the request.
    Invalid(Vec<FieldError>),
    EmailTaken,
    /// The server is busy, or its database is away. Trying again may help.
    Unavailable,
    /// The user, with everything that belongs to them, was stored completely or not at all.
    /// Must never be repeated automatically: only the user can decide to try again.
    OutcomeUnknown,
    /// A defect. Trying again does not help.
    Failed,
}

#[derive(Debug, Clone)]
pub struct Registered {
    pub user: UserProfile,
    pub tokens: SessionTokens,
}

/// What the registration needs besides the account provider.
pub struct RegistrationPorts {
    pub transactions: Arc<dyn RegistrationUnitOfWorkFactory>,
    pub passwords: Arc<dyn PasswordHasher>,
    pub tokens: Arc<dyn AccessTokens>,
    pub secrets: Arc<dyn SecretGenerator>,
    pub ids: Arc<dyn IdGenerator>,
    pub clock: Arc<dyn Clock>,
    pub codes: CodePorts,
}

/// Creates a user with a virtual account, a watchlist and a first session, in one
/// transaction (P3-D4). If this server can send emails, it also stores a code for the
/// verification of the address and sends it afterwards (M6-5).
#[derive(Clone)]
pub struct RegistrationService(Arc<Inner>);

struct Inner {
    accounts: Arc<dyn AccountManagement>,
    ports: RegistrationPorts,
}

/// A request whose fields are all right.
struct Valid {
    email: EmailAddress,
    password: Password,
    name: Option<UserName>,
    device_label: Option<DeviceLabel>,
}

/// Everything to be stored for one new user, made before the transaction.
struct Records {
    user: NewUser,
    account: NewAccount,
    watchlist: NewWatchlist,
    session: NewSession,
    record: RegistrationRecord,
    code: Option<NewCode>,
}

impl RegistrationService {
    /// Takes the account provider only from approved providers.
    pub fn new(providers: &ApprovedProviders, ports: RegistrationPorts) -> Self {
        Self(Arc::new(Inner {
            accounts: providers.account_management(),
            ports,
        }))
    }

    /// `request_id` goes to the audit log.
    ///
    /// All slow or fallible work is done before the transaction, which therefore holds its
    /// connection only for a few statements, and after which nothing can fail any more. It
    /// is never repeated here, whatever happens.
    pub async fn register(
        &self,
        request: RegistrationRequest,
        request_id: &str,
    ) -> Result<Registered, RegistrationError> {
        let Valid {
            email,
            password,
            name,
            device_label,
        } = check(request).map_err(RegistrationError::Invalid)?;
        let ports = &self.0.ports;
        // Before the database is asked, so that a known address is not answered sooner.
        let password_hash = ports.passwords.hash(password).await.map_err(|e| match e {
            PasswordHasherError::Busy => RegistrationError::Unavailable,
            PasswordHasherError::Failed => failed("hash the password", e),
        })?;
        let secret = |e| failed("make a refresh token", e);
        let refresh_token = ports.secrets.refresh_token().map_err(secret)?;

        let now = ports.clock.now();
        let id = || ports.ids.new_id();
        let user_id = UserId::from_uuid(id());
        let issuer = Issuer {
            tokens: &*ports.tokens,
            secrets: &*ports.secrets,
            ids: &*ports.ids,
        };
        let started = issuer.start(user_id, device_label, refresh_token, now);
        let (session, tokens) = started.map_err(|e| failed("calculate a time", e))?;
        let registered = Registered {
            user: UserProfile {
                id: user_id,
                email: email.clone(),
                is_email_verified: false,
                name: name.clone(),
                created_at: now,
            },
            tokens,
        };
        // Kept from here on, so that whoever stores a code can also send it. Without a sender or
        // a free place, there is no code, and the user asks for one later.
        let reserved = ports.codes.reserve(request_id).ok();
        let purpose = CodePurpose::VerifyEmail;
        let prepared = reserved.map(|reserved| {
            let prepared = ports.codes.prepare(user_id, email.clone(), purpose, now);
            prepared.map(|prepared| (reserved, prepared))
        });
        let prepared = prepared.transpose();
        let prepared = prepared.map_err(|e| failed("make a code", e))?;
        let records = Records {
            code: prepared.as_ref().map(|(_, prepared)| prepared.code),
            user: NewUser {
                id: user_id,
                email,
                password_hash,
                name,
                adult_declared_at: now,
                notice_version: NOTICE_VERSION,
                notice_accepted_at: now,
                created_at: now,
            },
            account: NewAccount {
                id: AccountId::from_uuid(id()),
                user_id,
                created_at: now,
            },
            watchlist: NewWatchlist {
                id: WatchlistId::from_uuid(id()),
                name: FIRST_WATCHLIST_NAME,
                created_at: now,
            },
            session,
            record: RegistrationRecord {
                id: AuditEntryId::from_uuid(id()),
                request_id: request_id.to_owned(),
                created_at: now,
            },
        };

        let begun = ports.transactions.begin().await;
        let mut tx = begun.map_err(|_| RegistrationError::Unavailable)?;
        if let Err(error) = self.store(&mut *tx, &records).await {
            // If this fails, the adapter ends the transaction in another way.
            let _ = tx.rollback().await;
            return Err(error);
        }
        let committed = match prepared {
            // Even if this request ends now, everything is stored and sent, or nothing.
            Some((reserved, prepared)) => reserved.deliver(tx.commit(), prepared).await,
            None => tx.commit().await,
        };
        match committed {
            Ok(()) => Ok(registered),
            Err(CommitError::RolledBack) => Err(RegistrationError::Unavailable),
            Err(CommitError::OutcomeUnknown) => Err(RegistrationError::OutcomeUnknown),
        }
    }

    async fn store(
        &self,
        tx: &mut dyn RegistrationUnitOfWork,
        records: &Records,
    ) -> Result<(), RegistrationError> {
        // All IDs are new, so only the address can be in use.
        let inserted = tx.new_user().insert_user(&records.user).await;
        let own = inserted.map_err(|error| match error {
            RepositoryError::Duplicate => RegistrationError::EmailTaken,
            other => not_stored("store the user", other),
        })?;
        let stored = async {
            own.insert_watchlist(&records.watchlist).await?;
            own.insert_session(&records.session).await?;
            if let Some(code) = &records.code {
                own.insert_code(code).await?;
            }
            own.record_registration(&records.record).await
        };
        stored
            .await
            .map_err(|e| not_stored("store the records of the user", e))?;
        let accounts = &self.0.accounts;
        let opened = accounts.open_account(tx.new_account(), records.account, INITIAL_CAPITAL);
        opened.await.map_err(|error| match error {
            AccountError::Repository(error) => not_stored("open the account", error),
            other => failed("open the account", other),
        })?;
        Ok(())
    }
}

fn not_stored(step: &'static str, error: RepositoryError) -> RegistrationError {
    match error {
        RepositoryError::Unavailable => RegistrationError::Unavailable,
        other => failed(step, other),
    }
}

/// The errors contain nothing of the request.
fn failed(step: &'static str, reason: impl std::error::Error) -> RegistrationError {
    error!(step, %reason, "a registration failed");
    RegistrationError::Failed
}

/// Checks every field, also after the first wrong one.
fn check(request: RegistrationRequest) -> Result<Valid, Vec<FieldError>> {
    use FieldProblem::{MustBeTrue, NotCurrent, Required, TooCommon, TooLong, TooShort};
    use RequestField::{AdultDeclaration, DisplayName, NoticeVersion};

    let mut wrong = Wrong::default();
    let email = wrong.email(request.email.as_deref());
    let password = match request.password {
        None => Err(Required),
        Some(text) => Password::choose(&text, email.as_ref()).map_err(|error| match error {
            PasswordError::TooShort => TooShort,
            PasswordError::TooLong => TooLong,
            PasswordError::TooCommon => TooCommon,
        }),
    };
    let password = password.map_err(|problem| wrong.add(RequestField::Password, problem));
    let name = request.display_name.as_deref();
    let name = wrong.optional(DisplayName, name, UserName::parse);
    match request.adult_declaration {
        Some(true) => {}
        Some(false) => wrong.add(AdultDeclaration, MustBeTrue),
        None => wrong.add(AdultDeclaration, Required),
    }
    match request.notice_version.as_deref() {
        Some(NOTICE_VERSION) => {}
        Some(_) => wrong.add(NoticeVersion, NotCurrent),
        None => wrong.add(NoticeVersion, Required),
    }
    let device_label = wrong.device_label(request.device_label.as_deref());
    match (email, password) {
        (Some(email), Ok(password)) if wrong.0.is_empty() => Ok(Valid {
            email,
            password,
            name,
            device_label,
        }),
        _ => Err(wrong.0),
    }
}
