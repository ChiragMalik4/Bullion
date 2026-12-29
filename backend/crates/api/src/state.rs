use std::sync::Arc;

use application::{
    AuthenticationService, LoginService, ProfileService, ReadinessService, RegistrationService,
    RequestIdService, SessionService,
};

use crate::client::ProxyNotice;

/// What the handlers and the middleware may use: services only.
#[derive(Clone)]
pub struct AppState {
    pub(crate) readiness: Arc<ReadinessService>,
    pub(crate) request_ids: RequestIdService,
    pub(crate) authentication: AuthenticationService,
    pub(crate) registration: RegistrationService,
    pub(crate) profiles: ProfileService,
    pub(crate) logins: LoginService,
    pub(crate) sessions: SessionService,
    pub(crate) proxy_notice: ProxyNotice,
}

impl AppState {
    pub fn new(
        readiness: Arc<ReadinessService>,
        request_ids: RequestIdService,
        authentication: AuthenticationService,
        registration: RegistrationService,
        profiles: ProfileService,
        logins: LoginService,
        sessions: SessionService,
    ) -> Self {
        Self {
            readiness,
            request_ids,
            authentication,
            registration,
            profiles,
            logins,
            sessions,
            proxy_notice: ProxyNotice::default(),
        }
    }
}
