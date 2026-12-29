use std::sync::Arc;

use domain::{EmailAddress, UserId, UserName};
use time::OffsetDateTime;
use tracing::error;

use crate::ports::{RepositoryError, UserReader};

/// What users may see about themselves.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UserProfile {
    pub id: UserId,
    pub email: EmailAddress,
    pub is_email_verified: bool,
    pub name: Option<UserName>,
    pub created_at: OffsetDateTime,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProfileError {
    /// The token is genuine, but its user no longer exists.
    UnknownUser,
    /// Trying again may help.
    Unavailable,
    Failed,
}

#[derive(Clone)]
pub struct ProfileService {
    users: Arc<dyn UserReader>,
}

impl ProfileService {
    pub fn new(users: Arc<dyn UserReader>) -> Self {
        Self { users }
    }

    pub async fn profile(&self, id: UserId) -> Result<UserProfile, ProfileError> {
        match self.users.find_profile(id).await {
            Ok(Some(profile)) => Ok(profile),
            Ok(None) => Err(ProfileError::UnknownUser),
            Err(RepositoryError::Unavailable) => Err(ProfileError::Unavailable),
            Err(reason) => {
                error!(%reason, "a profile cannot be read");
                Err(ProfileError::Failed)
            }
        }
    }
}
