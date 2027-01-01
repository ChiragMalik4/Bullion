//! The document follows its rules, and the server does what the document says.

use std::collections::BTreeSet;

use axum::Router;
use axum::http::StatusCode;
use axum::routing::get;
use serde_json::{Value, json};

use super::client::{Reply, Server};
use super::{Fixture, with_routes};
use crate::health::CheckName;
use crate::problem::ProblemCode;

const OPEN: [&str; 5] = [
    "CheckName",
    "FeatureName",
    "InvalidFieldCode",
    "ProblemCode",
    "UnavailableReason",
];
const BARE: [(&str, &str); 2] = [("414", "BareUriTooLong"), ("431", "BareHeadersTooLarge")];
/// The largest whole number that JavaScript represents exactly.
const MAX_SAFE: u64 = (1 << 53) - 1;

pub(super) fn document() -> Value {
    serde_json::from_str(&crate::openapi_json().unwrap()).unwrap()
}

fn keys(value: &Value) -> Vec<&str> {
    value
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect()
}

fn operations(document: &Value) -> Vec<(String, &Value)> {
    let mut found = Vec::new();
    for (path, methods) in document["paths"].as_object().unwrap() {
        for (method, operation) in methods.as_object().unwrap() {
            found.push((format!("{method} {path}"), operation));
        }
    }
    found
}

fn sorted(mut names: Vec<&str>) -> Vec<&str> {
    names.sort_unstable();
    names
}

/// Follows a reference into the components.
fn resolve<'a>(document: &'a Value, value: &'a Value) -> &'a Value {
    let Some(target) = value.get("$ref") else {
        return value;
    };
    let pointer = target.as_str().unwrap().strip_prefix('#').unwrap();
    document
        .pointer(pointer)
        .unwrap_or_else(|| panic!("{pointer} is missing"))
}

/// Calls `check` with every object in the document and the place where it is.
fn visit(value: &Value, place: &str, check: &mut impl FnMut(&str, &Value)) {
    match value {
        Value::Object(members) => {
            check(place, value);
            for (name, member) in members {
                visit(member, &format!("{place}/{name}"), check);
            }
        }
        Value::Array(items) => {
            for item in items {
                visit(item, place, check);
            }
        }
        _ => {}
    }
}

/// Anything new must be added here on purpose.
#[test]
fn nothing_becomes_public_by_accident() {
    let document = document();
    let found = operations(&document);
    let names: Vec<_> = found.iter().map(|(name, _)| name.as_str()).collect();
    let expected = [
        "get /api/v1/me",
        "delete /api/v1/me",
        "post /api/v1/auth/register",
        "post /api/v1/auth/login",
        "post /api/v1/auth/refresh",
        "post /api/v1/auth/logout",
        "get /api/v1/auth/sessions",
        "delete /api/v1/auth/sessions/{id}",
        "post /api/v1/auth/verify-email",
        "post /api/v1/auth/verify-email/resend",
        "post /api/v1/auth/password/forgot",
        "post /api/v1/auth/password/reset",
        "get /health",
        "get /ready",
    ];
    assert_eq!(sorted(names), sorted(expected.to_vec()));
    let schemas = [
        "CheckName",
        "CheckStatus",
        "CodeRequested",
        "DeleteUserRequest",
        "FeatureName",
        "FeatureState",
        "FeatureStatus",
        "ForgotPasswordRequest",
        "Health",
        "HealthStatus",
        "InvalidField",
        "InvalidFieldCode",
        "LoginRequest",
        "Page",
        "Problem",
        "ProblemCode",
        "Readiness",
        "ReadinessCheck",
        "RefreshRequest",
        "Refreshed",
        "RegisterRequest",
        "Registration",
        "RequestId",
        "ResetPasswordRequest",
        "ServerStatus",
        "Session",
        "SessionList",
        "SignedIn",
        "TokenType",
        "Tokens",
        "UnavailableReason",
        "User",
        "VerifiedEmail",
        "VerifyEmailRequest",
    ];
    assert_eq!(keys(&document["components"]["schemas"]), schemas);
    assert_eq!(keys(&document["info"]), ["description", "title", "version"]);
    assert_eq!(document["info"]["version"], "1.0.0");
}

#[test]
fn values_are_safe_for_javascript_and_never_optional_and_nullable() {
    let document = document();
    let is_nullable = |schema: &Value| {
        let text = schema.to_string();
        text.contains(r#""null""#)
    };
    visit(&document, "", &mut |place, value| {
        let kind = &value["type"];
        assert_ne!(kind, "number", "{place} is a floating-point number");
        if kind == "integer" {
            let max = value["maximum"].as_u64();
            assert!(
                max.is_some_and(|max| max <= MAX_SAFE),
                "{place} has no safe maximum"
            );
            assert!(value["minimum"].is_i64(), "{place} has no minimum");
        }
        if kind == "object" {
            let required = value["required"].as_array().cloned().unwrap_or_default();
            for (name, property) in value["properties"].as_object().unwrap() {
                let is_optional = !required.contains(&json!(name));
                let is_both = is_optional && is_nullable(property);
                assert!(!is_both, "{place}/{name} is optional and nullable");
            }
        }
    });
}

#[test]
fn enums_that_can_grow_are_open_and_no_others() {
    let document = document();
    let schemas = document["components"]["schemas"].as_object().unwrap();
    let mut open = Vec::new();
    for (name, schema) in schemas {
        if schema.get("x-extensible-enum").is_some() {
            assert!(schema.get("enum").is_none(), "{name} is open and closed");
            assert_eq!(schema["type"], "string");
            open.push(name.as_str());
        }
    }
    assert_eq!(open, OPEN);
}

/// The server prints these names, too.
#[test]
fn features_and_reasons_have_one_name_everywhere() {
    use application::{Feature, UnavailableReason as Reason};
    let document = document();
    let values = |name: &str| document["components"]["schemas"][name]["x-extensible-enum"].clone();
    let features = [
        Feature::Instruments,
        Feature::HistoricalData,
        Feature::LiveQuotes,
        Feature::MarketDepth,
        Feature::Trading,
    ];
    let reasons = [
        Reason::NotImplemented,
        Reason::Disabled,
        Reason::NotSupported,
        Reason::Starting,
        Reason::DependencyUnavailable,
    ];
    assert_eq!(
        json!(features.map(crate::feature_name)),
        values("FeatureName")
    );
    assert_eq!(
        json!(reasons.map(crate::reason_name)),
        values("UnavailableReason")
    );
}

/// The document lists exactly the values of the server. [`assert_matches`] cannot check this,
/// because it must accept values that are not documented yet.
fn assert_lists_exactly(document: &Value, name: &str, server: &[Value]) {
    let documented = document["components"]["schemas"][name]["x-extensible-enum"]
        .as_array()
        .unwrap();
    for value in server {
        assert!(documented.contains(value), "{name}: {value} is missing");
    }
    for value in documented {
        assert!(server.contains(value), "{name}: {value} does not exist");
    }
    assert_eq!(documented.len(), server.len(), "{name} has a value twice");
}

/// Goes through every code. A new one does not compile until it is added here, and one that
/// no other leads to is reported as documented without existing.
fn code_after(last: Option<&ProblemCode>) -> Option<ProblemCode> {
    use ProblemCode as Code;
    match last {
        None => Some(Code::MalformedRequest),
        Some(Code::MalformedRequest) => Some(Code::Unauthenticated),
        Some(Code::Unauthenticated) => Some(Code::TokenExpired),
        Some(Code::TokenExpired) => Some(Code::InvalidCredentials),
        Some(Code::InvalidCredentials) => Some(Code::NotFound),
        Some(Code::NotFound) => Some(Code::MethodNotAllowed),
        Some(Code::MethodNotAllowed) => Some(Code::RequestTimeout),
        Some(Code::RequestTimeout) => Some(Code::EmailAlreadyRegistered),
        Some(Code::EmailAlreadyRegistered) => Some(Code::EmailAlreadyVerified),
        Some(Code::EmailAlreadyVerified) => Some(Code::PayloadTooLarge),
        Some(Code::PayloadTooLarge) => Some(Code::UnsupportedMediaType),
        Some(Code::UnsupportedMediaType) => Some(Code::ValidationFailed),
        Some(Code::ValidationFailed) => Some(Code::CodeInvalidOrExpired),
        Some(Code::CodeInvalidOrExpired) => Some(Code::PasswordIncorrect),
        Some(Code::PasswordIncorrect) => Some(Code::RateLimited),
        Some(Code::RateLimited) => Some(Code::CodeResendTooSoon),
        Some(Code::CodeResendTooSoon) => Some(Code::ServiceUnavailable),
        Some(Code::ServiceUnavailable) => Some(Code::EmailUnavailable),
        Some(Code::EmailUnavailable) => Some(Code::CommitOutcomeUnknown),
        Some(Code::CommitOutcomeUnknown) => Some(Code::Internal),
        Some(Code::Internal) => None,
    }
}

/// As [`code_after`], for the checks of `/ready`.
fn check_after(last: Option<&CheckName>) -> Option<CheckName> {
    match last {
        None => Some(CheckName::ProviderConfiguration),
        Some(CheckName::ProviderConfiguration) => Some(CheckName::Database),
        Some(CheckName::Database) => None,
    }
}

/// The codes are read from real responses. The log uses the same names.
#[tokio::test]
async fn the_document_lists_exactly_the_problem_codes_of_the_server() {
    let codes: Vec<_> =
        std::iter::successors(code_after(None), |last| code_after(Some(last))).collect();
    let mut routes = Router::new();
    for &code in &codes {
        routes = routes.route(&format!("/{}", code.code()), get(async move || code));
    }
    let server = Server::start(with_routes(routes)).await;
    let mut sent = Vec::new();
    for code in codes {
        let reply = server.get(&format!("/{}", code.code())).await;
        let name = reply.json()["code"].clone();
        assert_eq!(name, code.code());
        sent.push(name);
    }
    assert_lists_exactly(&document(), "ProblemCode", &sent);
}

#[tokio::test]
async fn the_document_lists_exactly_the_check_names_of_the_server() {
    let names: Vec<_> = std::iter::successors(check_after(None), |last| check_after(Some(last)))
        .map(|name| json!(name))
        .collect();
    assert_lists_exactly(&document(), "CheckName", &names);

    let fixture = Fixture::new();
    let server = fixture.serve().await;
    for status in [200, 503] {
        let reply = server.get("/ready").await;
        assert_eq!(reply.status, status);
        let checks = reply.json()["checks"].as_array().unwrap().clone();
        assert!(!checks.is_empty());
        for check in checks {
            assert!(names.contains(&check["name"]), "{check} is not described");
        }
        fixture.readiness.begin_shutdown();
    }
}

#[test]
fn every_operation_describes_the_shared_parts() {
    let document = document();
    let parameter = json!({ "$ref": "#/components/parameters/RequestId" });
    let header = json!({ "X-Request-Id": { "$ref": "#/components/headers/RequestId" } });
    let mut ids = BTreeSet::new();
    for (name, operation) in operations(&document) {
        assert!(
            ids.insert(operation["operationId"].as_str().unwrap()),
            "{name}"
        );
        let parameters = operation["parameters"].as_array().unwrap();
        assert_eq!(parameters[0], parameter, "{name}");
        let own = parameters[1..]
            .iter()
            .map(|own| own["name"].as_str().unwrap());
        let own: Vec<_> = own.collect();
        let expected: &[&str] = match name.as_str() {
            "get /api/v1/auth/sessions" => &["limit", "cursor"],
            "delete /api/v1/auth/sessions/{id}" => &["id"],
            _ => &[],
        };
        assert_eq!(own, expected, "{name}");
        let responses = &operation["responses"];
        assert!(responses.get("default").is_none(), "{name}");
        for (status, component) in BARE {
            let expected = json!({ "$ref": format!("#/components/responses/{component}") });
            assert_eq!(responses[status], expected, "{name}");
            let bare = resolve(&document, &responses[status]);
            assert_eq!(keys(bare), ["description"], "{name} {status}");
        }
        // With a body, `400` has two forms, and only one of them has a request ID.
        let bad_request = match operation.get("requestBody") {
            None => "BareBadRequest",
            Some(_) => "BadRequest",
        };
        let expected = json!({ "$ref": format!("#/components/responses/{bad_request}") });
        assert_eq!(responses["400"], expected, "{name}");
        let bad_request = resolve(&document, &expected);
        assert!(bad_request.get("headers").is_none(), "{name}");
        let description = bad_request["description"].as_str().unwrap();
        assert!(
            description
                .to_lowercase()
                .contains("no body and no `x-request-id`")
        );
        for status in ["408", "413", "415"] {
            let has_body = operation.get("requestBody").is_some();
            assert_eq!(responses.get(status).is_some(), has_body, "{name} {status}");
        }
        for (status, response) in responses.as_object().unwrap() {
            if status == "400" || BARE.iter().any(|(bare, _)| bare == status) {
                continue;
            }
            let response = resolve(&document, response);
            let id = &response["headers"]["X-Request-Id"];
            assert_eq!(id, &header["X-Request-Id"], "{name} {status}");
            let is_problem = response["content"]
                .get("application/problem+json")
                .is_some();
            let has = |header: &str| response["headers"].get(header).is_some();
            assert_eq!(has("WWW-Authenticate"), status == "401", "{name} {status}");
            let can_wait = is_problem && (status == "429" || status == "503");
            assert_eq!(has("Retry-After"), can_wait, "{name} {status}");
            let problem = json!({ "$ref": "#/components/schemas/Problem" });
            // Only an answer without a body has no content.
            let is_empty = status == "204" || (status == "202" && name.ends_with("/forgot"));
            assert_eq!(response.get("content").is_none(), is_empty, "{name}");
            for (content_type, content) in response["content"].as_object().into_iter().flatten() {
                let is_problem = content["schema"] == problem;
                let is_declared = content_type == "application/problem+json";
                assert_eq!(is_problem, is_declared, "{name} {status}");
            }
        }
        let internal = json!({ "$ref": "#/components/responses/InternalError" });
        assert_eq!(responses["500"], internal, "{name}");
    }
    let components = &document["components"];
    assert_eq!(components["headers"]["RequestId"]["required"], true);
    let parameter = &components["parameters"]["RequestId"];
    assert_eq!(
        (&parameter["required"], &parameter["in"]),
        (&json!(false), &json!("header"))
    );
}

#[test]
fn both_answers_of_ready_are_described() {
    let document = document();
    let responses = &document["paths"]["/ready"]["get"]["responses"];
    assert_eq!(keys(responses), ["200", "400", "414", "431", "500", "503"]);
    let body = json!({ "application/json": {
        "schema": { "$ref": "#/components/schemas/Readiness" }
    }});
    for status in ["200", "503"] {
        assert_eq!(responses[status]["content"], body, "{status}");
    }
}

#[test]
fn only_operations_with_an_owner_need_a_token() {
    let document = document();
    let scheme = &document["components"]["securitySchemes"]["AccessToken"];
    assert_eq!(
        (&scheme["type"], &scheme["scheme"]),
        (&json!("http"), &json!("bearer"))
    );
    assert!(document.get("security").is_none());
    for (name, operation) in operations(&document) {
        let needs_token = operation.get("security").is_some();
        let with_token = [
            "get /api/v1/me",
            "delete /api/v1/me",
            "post /api/v1/auth/logout",
            "get /api/v1/auth/sessions",
            "delete /api/v1/auth/sessions/{id}",
            "post /api/v1/auth/verify-email",
            "post /api/v1/auth/verify-email/resend",
        ];
        assert_eq!(needs_token, with_token.contains(&name.as_str()), "{name}");
        // These check something else than an access token.
        let checks_secret = ["post /api/v1/auth/login", "post /api/v1/auth/refresh"];
        let can_refuse = needs_token || checks_secret.contains(&name.as_str());
        assert_eq!(
            operation["responses"].get("401").is_some(),
            can_refuse,
            "{name}"
        );
        if needs_token {
            assert_eq!(operation["security"], json!([{ "AccessToken": [] }]));
        }
    }
}

#[test]
fn a_registration_describes_its_fields() {
    let document = document();
    let body = &document["paths"]["/api/v1/auth/register"]["post"]["requestBody"];
    assert_eq!(body["required"], true);
    let schema = resolve(&document, &body["content"]["application/json"]["schema"]);
    let required = ["adult_declaration", "email", "notice_version", "password"];
    let found: Vec<_> = schema["required"].as_array().unwrap().iter().collect();
    let found = found.iter().map(|name| name.as_str().unwrap()).collect();
    assert_eq!(sorted(found), required);
    let limits = |field: &str| {
        let field = &schema["properties"][field];
        (field["minLength"].as_u64(), field["maxLength"].as_u64())
    };
    // The numbers of the policy (ADR-0010).
    assert_eq!(limits("password"), (Some(15), Some(128)));
    assert_eq!(limits("email"), (None, Some(254)));
    assert_eq!(limits("display_name"), (Some(1), Some(50)));
    assert_eq!(limits("device_label"), (Some(1), Some(50)));
}

/// A client can only follow the rules that it can read.
#[test]
fn the_rules_for_refreshing_and_paging_are_published() {
    let document = document();
    let refresh = &document["paths"]["/api/v1/auth/refresh"]["post"];
    let text = refresh["description"].as_str().unwrap();
    for rule in [
        "**One refresh at a time.**",
        "**After an unknown outcome, never send the same token again.**",
        "no answer after the request was sent",
        "Delete both tokens and let the user sign in again.",
    ] {
        assert!(text.contains(rule), "{rule}: {text}");
    }
    let unknown = &refresh["responses"]["503"]["description"];
    assert!(unknown.as_str().unwrap().contains("Never send it again"));

    let list = &document["paths"]["/api/v1/auth/sessions"]["get"];
    let limit = &list["parameters"][1];
    let schema = &limit["schema"];
    let range = (&schema["minimum"], &schema["maximum"]);
    assert_eq!(range, (&json!(1), &json!(200)));
    assert_eq!(schema["type"], "integer");
    assert!(limit["description"].as_str().unwrap().contains("50"));
    for parameter in &list["parameters"].as_array().unwrap()[1..] {
        assert_eq!(parameter["required"], false);
    }
    // Always there, and `null` on the last page.
    let page = &document["components"]["schemas"]["Page"];
    assert_eq!(page["required"], json!(["next_cursor", "limit"]));
    let cursor = &page["properties"]["next_cursor"]["type"];
    assert_eq!(cursor, &json!(["string", "null"]));
}

#[test]
fn the_rules_for_codes_are_published() {
    let document = document();
    let text = |path: &str| {
        let operation = &document["paths"][format!("/api/v1/auth/{path}")]["post"];
        operation["description"].as_str().unwrap().to_owned()
    };
    for (path, rule) in [
        (
            "verify-email",
            "Can be repeated, also after `COMMIT_OUTCOME_UNKNOWN`",
        ),
        (
            "verify-email/resend",
            "always let the user request another code",
        ),
        ("verify-email/resend", "an email may have been sent"),
        (
            "password/forgot",
            "never says whether a user has this address",
        ),
        (
            "password/forgot",
            "a `500` does not prove that no email was sent",
        ),
        ("password/reset", "Never repeat the request automatically."),
        ("password/reset", "sign in with the new password first"),
        ("password/reset", "can mean that the first attempt worked"),
    ] {
        let text = text(path);
        assert!(text.contains(rule), "{path}: {rule}: {text}");
    }
    let reset = &document["components"]["schemas"]["ResetPasswordRequest"];
    let password = &reset["properties"]["new_password"];
    let limits = (&password["minLength"], &password["maxLength"]);
    assert_eq!(limits, (&json!(15), &json!(128)));
    assert_eq!(reset["properties"]["code"]["pattern"], "^[0-9]{6}$");
}

#[test]
fn a_deletion_describes_its_body_and_all_its_answers() {
    let document = document();
    let operation = &document["paths"]["/api/v1/me"]["delete"];
    assert_eq!(operation["operationId"], "delete_me");
    assert_eq!(operation["security"], json!([{ "AccessToken": [] }]));
    let statuses = [
        "204", "400", "401", "408", "413", "414", "415", "422", "429", "431", "500", "503",
    ];
    assert_eq!(keys(&operation["responses"]), statuses);
    let body = &operation["requestBody"];
    assert_eq!(body["required"], true);
    let schema = resolve(&document, &body["content"]["application/json"]["schema"]);
    assert_eq!(schema["required"], json!(["password"]));
    assert_eq!(keys(&schema["properties"]), ["password"]);
    let password = &schema["properties"]["password"];
    assert_eq!(password["type"], "string");
    assert_eq!(password["maxLength"], 128);
    // The rules for new passwords do not apply.
    assert!(password.get("minLength").is_none());
}

#[test]
fn the_rules_for_a_deletion_are_published() {
    let document = document();
    let operation = &document["paths"]["/api/v1/me"]["delete"];
    let text = operation["description"].as_str().unwrap();
    for rule in [
        "Cannot be undone.",
        "After `204`, delete both tokens and all data of this user on the device.",
        "**Never repeat this request automatically.**",
        "After `COMMIT_OUTCOME_UNKNOWN`, a `500` or no answer, the user may or may not exist.",
        "`UNAUTHENTICATED` means that they are gone.",
        "`200` means that they existed at that moment",
    ] {
        assert!(text.contains(rule), "{rule}: {text}");
    }
    let unknown = &operation["responses"]["503"]["description"];
    let unknown = unknown.as_str().unwrap();
    assert!(unknown.contains("`COMMIT_OUTCOME_UNKNOWN`: everything or nothing was deleted."));
}

/// Compares a value with a schema. Stricter than JSON Schema in one way: a field that is not
/// described is refused. `x-extensible-enum` is open, so it only needs to be a string.
fn assert_matches(document: &Value, schema: &Value, value: &Value, place: &str) {
    if schema.get("$ref").is_some() {
        return assert_matches(document, resolve(document, schema), value, place);
    }
    if let Some(values) = schema["enum"].as_array() {
        assert!(values.contains(value), "{place}: {value} is not described");
    }
    if schema.get("x-extensible-enum").is_some() {
        assert!(value.is_string(), "{place}: {value} is not a string");
    }
    // A type that can also be `null` is a list of two.
    let kind = match schema["type"].as_array() {
        Some(kinds) => {
            assert_eq!(kinds.get(1), Some(&json!("null")), "{place}");
            if value.is_null() {
                return;
            }
            kinds[0].as_str().unwrap()
        }
        None => schema["type"].as_str().unwrap(),
    };
    match kind {
        "object" => {
            let properties = schema["properties"].as_object().unwrap();
            for name in schema["required"].as_array().unwrap_or(&vec![]) {
                let name = name.as_str().unwrap();
                assert!(value.get(name).is_some(), "{place}/{name} is missing");
            }
            for (name, member) in value.as_object().unwrap() {
                let place = format!("{place}/{name}");
                let property = properties.get(name);
                let property = property.unwrap_or_else(|| panic!("{place} is not described"));
                assert_matches(document, property, member, &place);
            }
        }
        "array" => {
            for item in value.as_array().unwrap() {
                assert_matches(document, &schema["items"], item, place);
            }
        }
        "string" => {
            let text = value.as_str().unwrap_or_else(|| panic!("{place}: {value}"));
            if let Some(pattern) = schema["pattern"].as_str() {
                assert_eq!(
                    pattern, "^[A-Za-z0-9_-]{1,64}$",
                    "teach this test the pattern"
                );
                let is_allowed = |c: char| c.is_ascii_alphanumeric() || "_-".contains(c);
                assert!((1..=64).contains(&text.len()) && text.chars().all(is_allowed));
            }
        }
        "integer" => {
            let number = value.as_u64().unwrap_or_else(|| panic!("{place}: {value}"));
            let limits = [&schema["minimum"], &schema["maximum"]].map(|l| l.as_u64().unwrap());
            assert!(
                (limits[0]..=limits[1]).contains(&number),
                "{place}: {number}"
            );
        }
        "boolean" => assert!(value.is_boolean(), "{place}: {value}"),
        other => panic!("{place}: teach this test the type {other}"),
    }
}

#[test]
fn an_open_enum_accepts_any_string_and_a_closed_one_only_its_values() {
    let document = document();
    let is_accepted = |name: &str, value: Value| {
        let schema = &document["components"]["schemas"][name];
        std::panic::catch_unwind(|| assert_matches(&document, schema, &value, name)).is_ok()
    };
    for (name, known) in [
        ("CheckName", "PROVIDER_CONFIGURATION"),
        ("FeatureName", "TRADING"),
        ("InvalidFieldCode", "TOO_SHORT"),
        ("ProblemCode", "NOT_FOUND"),
        ("UnavailableReason", "STARTING"),
    ] {
        assert!(is_accepted(name, json!(known)), "{name}");
        assert!(is_accepted(name, json!("ADDED_LATER")), "{name}");
        for wrong in [
            json!(7),
            json!(true),
            json!(null),
            json!([known]),
            json!({}),
        ] {
            assert!(!is_accepted(name, wrong.clone()), "{name}: {wrong}");
        }
    }
    assert!(is_accepted("ServerStatus", json!("READY")));
    assert!(!is_accepted("ServerStatus", json!("ADDED_LATER")));
    assert!(!is_accepted("ServerStatus", json!(7)));
}

/// Status, content type, header and body are those of the described response.
pub(super) fn assert_described(document: &Value, response: &Value, reply: &Reply) {
    let response = resolve(document, response);
    if let Some(content) = response["content"].as_object() {
        let content_type = reply.header("content-type").unwrap();
        let schema = content.get(content_type);
        let schema = &schema.unwrap_or_else(|| panic!("{content_type} is not described"))["schema"];
        assert_matches(document, schema, &reply.json(), "");
    } else {
        assert!([202, 204].contains(&reply.status) && reply.body.is_empty());
        assert_eq!(reply.header("content-type"), None);
    }
    let header = resolve(document, &response["headers"]["X-Request-Id"]);
    assert_matches(
        document,
        &header["schema"],
        &json!(reply.request_id()),
        "X-Request-Id",
    );
}

#[tokio::test]
async fn the_server_answers_as_described() {
    let document = document();
    let fixture = Fixture::new();
    let server = fixture.serve().await;
    let get = async |path: &str, status: u16| {
        let reply = server.get(path).await;
        assert_eq!(reply.status, status);
        let responses = &document["paths"][path]["get"]["responses"];
        assert_described(&document, &responses[status.to_string()], &reply);
    };
    get("/health", 200).await;
    get("/ready", 200).await;
    // An optional field appears.
    let mode = application::test_support::fakes::Mode::Unavailable(
        application::UnavailableReason::Starting,
    );
    fixture.execution.set_mode(mode);
    get("/ready", 200).await;
    fixture.readiness.begin_shutdown();
    get("/ready", 503).await;
    get("/health", 200).await;
}

/// The errors have the described body, also where no operation can mention them.
#[tokio::test]
async fn problems_are_as_described() {
    let document = document();
    let internal = json!({ "$ref": "#/components/responses/InternalError" });
    let fails = async || StatusCode::INTERNAL_SERVER_ERROR;
    let app = with_routes(Router::new().route("/fails", get(fails)));
    let server = Server::start(app).await;
    let reply = server.get("/fails").await;
    assert_eq!(reply.status, 500);
    assert_described(&document, &internal, &reply);

    let server = Fixture::new().serve().await;
    for (request, status, code) in [
        ("GET /unknown", 404, "NOT_FOUND"),
        ("POST /ready", 405, "METHOD_NOT_ALLOWED"),
    ] {
        let reply = server.send(request, &[], "").await;
        assert_eq!(
            (reply.status, &reply.json()["code"]),
            (status, &json!(code))
        );
        assert_described(&document, &internal, &reply);
        let text = document["info"]["description"].as_str().unwrap();
        assert!(text.contains(&status.to_string()) && text.contains(code));
        assert_eq!(reply.header("allow").is_some(), status == 405);
    }
}
