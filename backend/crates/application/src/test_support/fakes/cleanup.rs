use async_trait::async_trait;
use domain::policy::{
    CLEAN_UP_BATCH, CODE_LIFETIME, EXPIRED_CODES_KEPT, EXPIRED_SESSIONS_KEPT, USED_TOKENS_KEPT,
    WRONG_CODES_KEPT,
};
use time::OffsetDateTime;

use super::InMemoryStore;
use super::store::{Committed, Shared};
use crate::ports::{CleanUp, CleanUpError, OldRecords};
use crate::test_support::contracts::StoredEntry;

/// The oldest first, and no more than one batch.
fn batch<T>(mut old: Vec<(OffsetDateTime, T)>) -> Vec<T> {
    old.sort_by_key(|(time, _)| *time);
    old.truncate(CLEAN_UP_BATCH);
    old.into_iter().map(|(_, record)| record).collect()
}

impl Committed {
    fn remove_tokens(&mut self, before: OffsetDateTime) -> usize {
        let sessions = self.sessions.values();
        let tokens = sessions.flat_map(|session| &session.tokens);
        let used = tokens.filter_map(|token| Some((token.used_at?, token.id)));
        let ids = batch(used.filter(|(used_at, _)| *used_at < before).collect());
        for session in self.sessions.values_mut() {
            session.tokens.retain(|token| !ids.contains(&token.id));
        }
        ids.len()
    }

    /// Their entries stay, without the session.
    fn remove_sessions(&mut self, shared: &Shared, before: OffsetDateTime) -> usize {
        let old = self.sessions.iter().filter(|(_, session)| {
            let has_used = session.tokens.iter().any(|token| token.used_at.is_some());
            session.expires_at < before && !has_used
        });
        // Nobody can lock one of them meanwhile.
        let old = old.filter_map(|(id, session)| {
            let lock = shared.try_lock_session(*id)?;
            Some((session.expires_at, (*id, lock)))
        });
        let old = batch(old.collect());
        let entries = self.entries().into_iter();
        let entries =
            entries.filter(|entry| old.iter().any(|(id, _)| entry.session_id == Some(*id)));
        let entries: Vec<_> = entries
            .map(|entry| StoredEntry {
                session_id: None,
                ..entry
            })
            .collect();
        self.outliving.extend(entries);
        for (id, _) in &old {
            self.sessions.remove(id);
        }
        old.len()
    }

    fn remove_codes(&mut self, before: OffsetDateTime) -> usize {
        let codes = self.users.values().flat_map(|user| &user.codes);
        let old = codes.filter(|code| code.created_at < before);
        let ids = batch(old.map(|code| (code.created_at, code.id)).collect());
        for user in self.users.values_mut() {
            user.codes.retain(|code| !ids.contains(&code.id));
        }
        ids.len()
    }

    fn remove_wrong(&mut self, before: OffsetDateTime) -> usize {
        let wrong = self.users.values().flat_map(|user| &user.wrong);
        let old = wrong.filter(|(_, wrong)| wrong.attempted_at < before);
        let ids = batch(old.map(|(_, w)| (w.attempted_at, w.id)).collect());
        for user in self.users.values_mut() {
            user.wrong.retain(|(_, wrong)| !ids.contains(&wrong.id));
        }
        ids.len()
    }

    fn clean_up(&mut self, shared: &Shared, records: OldRecords) -> usize {
        let Some(now) = self.now else {
            return 0;
        };
        match records {
            OldRecords::UsedRefreshTokens => self.remove_tokens(now - USED_TOKENS_KEPT),
            OldRecords::ExpiredSessions => {
                self.remove_sessions(shared, now - EXPIRED_SESSIONS_KEPT)
            }
            OldRecords::EmailCodes => self.remove_codes(now - CODE_LIFETIME - EXPIRED_CODES_KEPT),
            OldRecords::WrongEmailCodes => self.remove_wrong(now - WRONG_CODES_KEPT),
        }
    }
}

/// Only sessions can be locked here: a token or a code has no lock of its own.
#[async_trait]
impl CleanUp for InMemoryStore {
    async fn remove_batch(&self, records: OldRecords) -> Result<usize, CleanUpError> {
        let shared = &self.0;
        if shared.faults.begin() || shared.faults.operation().is_err() {
            return Err(CleanUpError::Unavailable);
        }
        let mut removed = 0;
        let remove = || removed = shared.committed().clean_up(shared, records);
        shared.faults.commit(remove)?;
        Ok(removed)
    }
}
