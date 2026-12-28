//! Registration, and who sends a request (ADR-0006, ADR-0010).

mod access;
mod profile;
mod registration;
#[cfg(test)]
mod tests;

pub use access::{AuthenticationService, Caller, Unauthenticated};
pub use profile::{ProfileError, ProfileService, UserProfile};
pub use registration::{
    FieldError, FieldProblem, Registered, RegistrationError, RegistrationField, RegistrationPorts,
    RegistrationRequest, RegistrationService, SessionTokens,
};
