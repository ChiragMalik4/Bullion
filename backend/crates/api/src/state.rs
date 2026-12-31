use std::sync::Arc;

use application::{
    AuthenticationService, EmailVerificationService, LoginService, PasswordResetService,
    ProfileService, ReadinessService, RegistrationService, RequestIdService, SessionService,
    UserDeletionService,
};

use crate::client::ProxyNotice;

/// Everything that the handlers and the middleware may use: services only.
#[derive(Clone)]
pub struct AppServices {
    pub readiness: Arc<ReadinessService>,
    pub request_ids: RequestIdService,
    pub authentication: AuthenticationService,
    pub registration: RegistrationService,
    pub profiles: ProfileService,
    pub logins: LoginService,
    pub sessions: SessionService,
    pub verification: EmailVerificationService,
    pub resets: PasswordResetService,
    pub deletions: UserDeletionService,
}

#[derive(Clone)]
pub struct AppState {
    pub(crate) services: AppServices,
    pub(crate) proxy_notice: ProxyNotice,
}

impl AppState {
    pub fn new(services: AppServices) -> Self {
        Self {
            services,
            proxy_notice: ProxyNotice::default(),
        }
    }
}
