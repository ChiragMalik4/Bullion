//! Lists that are read page by page (`API_SPECIFICATION` §3.4).

use axum::extract::FromRequestParts;
use axum::http::request::Parts;
use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use domain::SessionPosition;
use serde::Serialize;
use utoipa::ToSchema;

use crate::AppState;
use crate::problem::{InvalidField, InvalidFieldCode, Refusal};

const DEFAULT_LIMIT: u16 = 50;
const MAX_LIMIT: u16 = 200;

// The comments on the type below are published in the contract.

/// Where the next page is.
#[derive(Serialize, ToSchema)]
pub(crate) struct Page {
    /// Send it as `cursor` to get the next page. `null` on the last page. Its content has no
    /// meaning for clients and can change.
    #[schema(required = true)]
    pub(crate) next_cursor: Option<String>,
    /// The most entries that this page could have.
    #[schema(minimum = 1, maximum = 200)]
    pub(crate) limit: u16,
}

impl Page {
    pub(crate) fn new(next: Option<SessionPosition>, limit: u16) -> Self {
        let cursor = |next: SessionPosition| URL_SAFE_NO_PAD.encode(next.to_bytes());
        Self {
            next_cursor: next.map(cursor),
            limit,
        }
    }
}

/// Which page a request asks for. The values are as the client sent them, so the cursor may
/// only select, never permit.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct PageQuery {
    pub(crate) limit: u16,
    pub(crate) after: Option<SessionPosition>,
}

impl PageQuery {
    /// Reads `limit` and `cursor`, and ignores every other parameter. Neither needs an
    /// escaped character, so none is accepted. A wrong value is never corrected silently.
    fn parse(query: &str) -> Result<Self, Vec<InvalidField>> {
        let limit = read(query, "limit", limit);
        let after = read(query, "cursor", position);
        match (limit, after) {
            (Ok(limit), Ok(after)) => Ok(Self {
                limit: limit.unwrap_or(DEFAULT_LIMIT),
                after,
            }),
            (limit, after) => Err([limit.err(), after.err()].into_iter().flatten().collect()),
        }
    }
}

/// The value of a parameter that may be missing, but not wrong or there twice.
fn read<T>(
    query: &str,
    field: &'static str,
    parse: impl FnOnce(&str) -> Option<T>,
) -> Result<Option<T>, InvalidField> {
    let mut values = query.split('&').filter_map(|part| {
        let (name, value) = part.split_once('=').unwrap_or((part, ""));
        (name == field).then_some(value)
    });
    let code = InvalidFieldCode::Invalid;
    match (values.next(), values.next()) {
        (None, _) => Ok(None),
        (Some(value), None) => parse(value).map(Some).ok_or(InvalidField { field, code }),
        (Some(_), Some(_)) => Err(InvalidField { field, code }),
    }
}

fn limit(value: &str) -> Option<u16> {
    // `parse` alone would also accept a sign.
    let is_number = value.bytes().all(|byte| byte.is_ascii_digit());
    let limit = value.parse().ok().filter(|_| is_number)?;
    (1..=MAX_LIMIT).contains(&limit).then_some(limit)
}

fn position(cursor: &str) -> Option<SessionPosition> {
    SessionPosition::from_bytes(&URL_SAFE_NO_PAD.decode(cursor).ok()?)
}

impl FromRequestParts<AppState> for PageQuery {
    type Rejection = Refusal;

    async fn from_request_parts(parts: &mut Parts, _: &AppState) -> Result<Self, Refusal> {
        Self::parse(parts.uri.query().unwrap_or("")).map_err(Refusal::invalid)
    }
}

#[cfg(test)]
mod tests {
    use application::test_support::samples::{Samples, at};
    use domain::SessionId;

    use super::*;

    fn cursor() -> (SessionPosition, String) {
        let position = SessionPosition {
            created_at: at(7),
            id: Samples::default().id(SessionId::from_uuid),
        };
        let cursor = Page::new(Some(position), 1).next_cursor.unwrap();
        (position, cursor)
    }

    #[test]
    fn a_cursor_leads_back_to_its_position() {
        let (position, cursor) = cursor();
        assert_eq!(cursor.len(), 32);
        for query in [
            format!("cursor={cursor}"),
            format!("x=1&cursor={cursor}&&other"),
            format!("cursor={cursor}&limit=50"),
        ] {
            let expected = PageQuery {
                limit: 50,
                after: Some(position),
            };
            assert_eq!(PageQuery::parse(&query), Ok(expected), "{query}");
        }
        assert_eq!(Page::new(None, 1).next_cursor, None);
    }

    #[test]
    fn a_limit_is_a_number_from_1_to_200() {
        let limit = |query: &str| PageQuery::parse(query).map(|page| page.limit);
        for (query, expected) in [
            ("", 50),
            ("limit=1", 1),
            ("limit=200", 200),
            ("Limit=7", 50),
        ] {
            assert_eq!(limit(query), Ok(expected), "{query}");
        }
        for value in [
            "0", "201", "65537", "-1", "+5", "5.0", "", "x", "%35", " 5", "५",
        ] {
            assert!(limit(&format!("limit={value}")).is_err(), "{value}");
        }
    }

    #[test]
    fn every_wrong_parameter_is_named() {
        let (_, cursor) = cursor();
        let fields = |query: &str| {
            let errors = PageQuery::parse(query).unwrap_err();
            errors.iter().map(|error| error.field).collect::<Vec<_>>()
        };
        assert_eq!(fields("limit=5&limit=5"), ["limit"]);
        assert_eq!(fields("limit"), ["limit"]);
        assert_eq!(
            fields(&format!("cursor={cursor}&cursor={cursor}")),
            ["cursor"]
        );
        for wrong in [
            "",
            "x",
            &cursor[1..],
            &format!("{cursor}="),
            &format!("{cursor}AAAA"),
        ] {
            assert_eq!(fields(&format!("cursor={wrong}")), ["cursor"], "{wrong}");
        }
        // The other alphabet of base64, and a time that no clock shows.
        assert_eq!(fields(&format!("cursor={}", "/".repeat(32))), ["cursor"]);
        assert_eq!(fields(&format!("cursor={}", "_".repeat(32))), ["cursor"]);
        assert_eq!(fields("cursor=x&limit=0"), ["limit", "cursor"]);
    }
}
