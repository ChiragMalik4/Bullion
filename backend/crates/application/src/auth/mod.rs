//! Registration, login, sessions, the deletion of a user, and who sends a request (ADR-0006, ADR-0010).

mod access;
mod codes;
mod deletion;
mod fields;
mod issue;
mod login;
mod password_check;
mod profile;
mod registration;
mod reset;
mod sessions;
#[cfg(test)]
mod tests;
mod verification;

pub use access::{AuthenticationService, Caller, Unauthenticated};
pub use codes::CodePorts;
pub use deletion::{DeletionError, DeletionPorts, UserDeletionService};
pub use fields::{FieldError, FieldProblem, RequestField};
pub use issue::SessionTokens;
pub use login::{LoginError, LoginPorts, LoginRequest, LoginService, SignedIn};
pub use profile::{ProfileError, ProfileService, UserProfile};
pub use registration::{
    Registered, RegistrationError, RegistrationPorts, RegistrationRequest, RegistrationService,
};
pub use reset::{PasswordResetService, ResetError, ResetPorts, ResetRequest};
pub use sessions::{SessionError, SessionPage, SessionPorts, SessionService, SessionSummary};
pub use verification::{EmailVerificationService, VerificationError, VerificationPorts};
