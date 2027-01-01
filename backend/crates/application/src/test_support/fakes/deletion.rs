use async_trait::async_trait;
use domain::{AccountId, SessionId, UserId};

use super::InMemoryStore;
use super::store::{Committed, Shared};
use crate::ports::{Deletion, DeletionOrder, UserDeletion, UserDeletionError};
use crate::test_support::contracts::StoredEntry;

const REGISTERED: &str = "USER_REGISTERED";
const DELETED: &str = "ACCOUNT_DELETED";

impl Committed {
    /// Every audit entry, in the order of their IDs. The fakes keep an entry with what it is
    /// about, until that is deleted.
    pub fn entries(&self) -> Vec<StoredEntry> {
        let registered = self.registered.iter().flat_map(|registered| {
            registered.records.iter().map(|record| StoredEntry {
                id: record.id,
                action: REGISTERED.to_owned(),
                user_id: Some(registered.user.id),
                session_id: None,
                request_id: Some(record.request_id.clone()),
                created_at: record.created_at,
            })
        });
        let codes = self.users.iter().flat_map(|(user_id, user)| {
            user.records.iter().map(|(action, record)| StoredEntry {
                id: record.id,
                action: action.clone(),
                user_id: Some(*user_id),
                session_id: None,
                request_id: Some(record.request_id.clone()),
                created_at: record.created_at,
            })
        });
        let sessions = self.sessions.iter().flat_map(|(session_id, session)| {
            session.records.iter().map(|(action, record)| StoredEntry {
                id: record.id,
                action: action.clone(),
                user_id: Some(session.user_id),
                session_id: Some(*session_id),
                request_id: Some(record.request_id.clone()),
                created_at: record.created_at,
            })
        });
        let mut entries: Vec<_> = registered.chain(codes).chain(sessions).collect();
        entries.extend(self.outliving.iter().cloned());
        entries.sort_by_key(|entry| entry.id);
        entries
    }

    fn remove(&mut self, order: &DeletionOrder<'_>, account_id: AccountId) {
        let user_id = order.user_id;
        let own = self.entries().into_iter();
        let own = own.filter(|entry| entry.user_id == Some(user_id));
        let mut anonymous: Vec<_> = own.map(StoredEntry::without_user).collect();
        anonymous.push(StoredEntry {
            id: order.entry_id,
            action: DELETED.to_owned(),
            user_id: None,
            session_id: None,
            request_id: None,
            created_at: order.now,
        });
        // Those that had outlived a session of the user are among the new ones.
        self.outliving.retain(|e| e.user_id != Some(user_id));
        self.outliving.extend(anonymous);
        self.accounts.remove(&account_id);
        self.sessions.retain(|_, s| s.user_id != user_id);
        self.registered.retain(|r| r.user.id != user_id);
        self.users.remove(&user_id);
    }
}

impl Shared {
    fn account_of(&self, user_id: UserId) -> Option<AccountId> {
        let committed = self.committed();
        let mut accounts = committed.accounts.values();
        let own = accounts.find(|a| a.account.user_id == user_id);
        own.map(|a| a.account.id)
    }

    fn sessions_of(&self, user_id: UserId) -> Vec<SessionId> {
        let committed = self.committed();
        let own = committed.sessions.iter();
        let own = own.filter(|(_, session)| session.user_id == user_id);
        let mut ids: Vec<_> = own.map(|(id, _)| *id).collect();
        ids.sort();
        ids
    }
}

/// The locks and the checks alternate exactly as in the function of migration 0007.
#[async_trait]
impl UserDeletion for InMemoryStore {
    async fn delete(&self, order: &DeletionOrder<'_>) -> Result<Deletion, UserDeletionError> {
        const UNAVAILABLE: UserDeletionError = UserDeletionError::Unavailable;
        let shared = &self.0;
        if shared.faults.begin() || shared.faults.operation().is_err() {
            return Err(UNAVAILABLE);
        }
        let user_id = order.user_id;

        let account_id = shared.account_of(user_id);
        let _account = match account_id {
            Some(id) => Some(shared.lock_account(id).await.ok_or(UNAVAILABLE)?),
            None => None,
        };
        let _user = shared.lock_user(user_id).await.map_err(|_| UNAVAILABLE)?;
        // Read only now: what was committed while waiting must be visible.
        let account_id = {
            let committed = shared.committed();
            let Some(user) = committed.users.get(&user_id) else {
                return Ok(Deletion::UnknownUser);
            };
            let account_id = account_id.filter(|id| committed.accounts.contains_key(id));
            let account_id = account_id.ok_or(UserDeletionError::Inconsistent)?;
            if user.password_hash != order.compared.reveal() {
                return Ok(Deletion::PasswordChanged);
            }
            account_id
        };

        let mut _sessions = Vec::new();
        for id in shared.sessions_of(user_id) {
            let lock = shared.lock_session(id).await;
            _sessions.push(lock.map_err(|_| UNAVAILABLE)?);
        }
        {
            let committed = shared.committed();
            let session = committed.sessions.get(&order.session_id);
            if !session.is_some_and(|s| s.user_id == user_id && s.is_live(order.now)) {
                return Ok(Deletion::SessionNotLive);
            }
            let mut entries = committed.entries().into_iter();
            if entries.any(|entry| entry.id == order.entry_id) {
                return Err(UserDeletionError::Inconsistent);
            }
        }
        let remove = || shared.committed().remove(order, account_id);
        shared.faults.commit(remove)?;
        Ok(Deletion::Deleted)
    }
}
