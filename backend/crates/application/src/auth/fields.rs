//! The fields of a request, checked together so that every wrong one is reported at once.

use domain::{DeviceLabel, DomainError, EmailAddress, EmailCode, Password, PasswordError};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RequestField {
    Email,
    Password,
    DisplayName,
    AdultDeclaration,
    NoticeVersion,
    DeviceLabel,
    Code,
    NewPassword,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FieldProblem {
    Required,
    Invalid,
    TooShort,
    TooLong,
    /// Too easy to guess.
    TooCommon,
    MustBeTrue,
    /// Another version is the current one.
    NotCurrent,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FieldError {
    pub field: RequestField,
    pub problem: FieldProblem,
}

/// The wrong fields so far, in the order of the request.
#[derive(Default)]
pub(super) struct Wrong(pub Vec<FieldError>);

impl Wrong {
    pub fn add(&mut self, field: RequestField, problem: FieldProblem) {
        self.0.push(FieldError { field, problem });
    }

    pub fn email(&mut self, text: Option<&str>) -> Option<EmailAddress> {
        let email = text
            .ok_or(FieldProblem::Required)
            .and_then(|text| EmailAddress::parse(text).map_err(|_| FieldProblem::Invalid));
        email
            .map_err(|problem| self.add(RequestField::Email, problem))
            .ok()
    }

    /// A password that somebody chooses, with the whole policy. `email` must not be part of it.
    pub fn new_password(
        &mut self,
        field: RequestField,
        text: Option<&str>,
        email: Option<&EmailAddress>,
    ) -> Option<Password> {
        let password = match text {
            None => Err(FieldProblem::Required),
            Some(text) => Password::choose(text, email).map_err(|error| match error {
                PasswordError::TooShort => FieldProblem::TooShort,
                PasswordError::TooLong => FieldProblem::TooLong,
                PasswordError::TooCommon => FieldProblem::TooCommon,
            }),
        };
        password.map_err(|problem| self.add(field, problem)).ok()
    }

    pub fn code(&mut self, text: Option<&str>) -> Option<EmailCode> {
        let code = text
            .ok_or(FieldProblem::Required)
            .and_then(|text| EmailCode::parse(text).map_err(|_| FieldProblem::Invalid));
        code.map_err(|problem| self.add(RequestField::Code, problem))
            .ok()
    }

    pub fn device_label(&mut self, text: Option<&str>) -> Option<DeviceLabel> {
        self.optional(RequestField::DeviceLabel, text, DeviceLabel::parse)
    }

    /// `None` if the field is missing, or after its problem was added.
    pub fn optional<T>(
        &mut self,
        field: RequestField,
        text: Option<&str>,
        parse: impl FnOnce(&str) -> Result<T, DomainError>,
    ) -> Option<T> {
        parse(text?)
            .map_err(|_| self.add(field, FieldProblem::Invalid))
            .ok()
    }
}
