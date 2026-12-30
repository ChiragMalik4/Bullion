//! The fields of a request, checked together so that every wrong one is reported at once.

use domain::{DeviceLabel, DomainError, EmailAddress};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RequestField {
    Email,
    Password,
    DisplayName,
    AdultDeclaration,
    NoticeVersion,
    DeviceLabel,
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
