//! The OpenAPI document, which becomes `contracts/openapi.json`.
//!
//! Operations and schemas come from the handlers and response types. This module adds what
//! all operations share, and what `utoipa` cannot express.

use std::error::Error;

use serde_json::{Map, Value, json};
use utoipa::openapi::{ComponentsBuilder, InfoBuilder, OpenApi, OpenApiBuilder};
use utoipa::{PartialSchema, ToSchema};

use crate::health::{CheckName, FeatureName, UnavailableReason};
use crate::problem::{InvalidField, InvalidFieldCode, Problem, ProblemCode};
use crate::request_id::RequestIdText;
use crate::router::documented_routes;

const DESCRIPTION: &str = "\
Paper trading with simulated Indian market data. No real money or orders.

**Errors.** An unknown path is answered with `404` and an existing path with a wrong method \
with `405`, which has an `Allow` header. Both have a `Problem` body, the codes `NOT_FOUND` and \
`METHOD_NOT_ALLOWED`, and an `X-Request-Id`. They belong to no operation, so they are described \
only here.

**Answers without a body.** `400`, `414` and `431` can also come from the HTTP layer, before \
the request reaches the application. They have no body and no `X-Request-Id`. Check the content \
type before reading an error.

**Growing lists.** A string with `x-extensible-enum` can get new values at any time.";

type Failure = Box<dyn Error>;

/// The document as text, always the same for the same code.
pub fn openapi_json() -> Result<String, Failure> {
    let mut document = serde_json::to_value(described())?;
    share_request_id(&mut document)?;
    share_responses(&mut document)?;
    describe_access_tokens(&mut document);
    open::<CheckName>(&mut document)?;
    open::<FeatureName>(&mut document)?;
    open::<InvalidFieldCode>(&mut document)?;
    open::<ProblemCode>(&mut document)?;
    open::<UnavailableReason>(&mut document)?;
    Ok(serde_json::to_string_pretty(&document)? + "\n")
}

/// What the handlers and types say about themselves.
fn described() -> OpenApi {
    let info = InfoBuilder::new()
        .title("Bullion API")
        // The version of the contract, not of a crate.
        .version("1.0.0")
        .description(Some(DESCRIPTION));
    // Used only by the shared parts, so no operation brings them along.
    let shared = ComponentsBuilder::new()
        .schema(Problem::name(), Problem::schema())
        .schema(InvalidField::name(), InvalidField::schema())
        .schema(InvalidFieldCode::name(), InvalidFieldCode::schema())
        .schema(ProblemCode::name(), ProblemCode::schema())
        .schema(RequestIdText::name(), RequestIdText::schema());
    let mut document = OpenApiBuilder::new()
        .info(info)
        .components(Some(shared.build()))
        .build();
    document.merge(documented_routes().into_openapi());
    document
}

/// The header in both directions. `utoipa` cannot mark a response header as required.
fn share_request_id(document: &mut Value) -> Result<(), Failure> {
    let schema = json!({ "$ref": "#/components/schemas/RequestId" });
    document["components"]["parameters"] = json!({ "RequestId": {
        "name": "X-Request-Id",
        "in": "header",
        "description": "An ID chosen by the client. If it is missing, sent more than once or \
                        does not match the pattern, the server uses its own instead. The \
                        request is never rejected for it. Must not contain personal data.",
        "required": false,
        "schema": schema,
    }});
    document["components"]["headers"] = json!({ "RequestId": {
        "description": "The ID of the client if it was usable, otherwise `req_` and a UUIDv7.",
        "required": true,
        "schema": schema,
    }, "RetryAfter": {
        "description": "How many seconds to wait before the next attempt. Missing with \
                        `COMMIT_OUTCOME_UNKNOWN`, which must not be repeated automatically, and \
                        with `EMAIL_UNAVAILABLE`, which waiting does not change.",
        "required": false,
        "schema": { "type": "integer", "minimum": 1, "maximum": 86400 },
    }, "WwwAuthenticate": {
        "description": "Always `Bearer`.",
        "required": true,
        "schema": { "type": "string" },
    }});
    for operation in operations(document)? {
        let mut parameters = vec![json!({ "$ref": "#/components/parameters/RequestId" })];
        // Those that the operation has itself.
        if let Some(own) = operation["parameters"].as_array() {
            parameters.extend_from_slice(own);
        }
        operation["parameters"] = parameters.into();
        for (status, response) in object(&mut operation["responses"])? {
            let mut headers = request_id_header();
            let is_problem = response["content"]
                .get("application/problem+json")
                .is_some();
            match status.as_str() {
                "401" => {
                    let header = json!({ "$ref": "#/components/headers/WwwAuthenticate" });
                    headers["WWW-Authenticate"] = header;
                }
                "429" | "503" if is_problem => {
                    headers["Retry-After"] = json!({ "$ref": "#/components/headers/RetryAfter" });
                }
                _ => {}
            }
            response["headers"] = headers;
        }
    }
    Ok(())
}

fn request_id_header() -> Value {
    json!({ "X-Request-Id": { "$ref": "#/components/headers/RequestId" } })
}

/// The answers that every operation can give. There is no `default` response: it would claim
/// that answers without a body are problem details.
fn share_responses(document: &mut Value) -> Result<(), Failure> {
    let problem = |description: &str| {
        json!({
            "description": description,
            "headers": request_id_header(),
            "content": problem_content(),
        })
    };
    document["components"]["responses"] = json!({
        "BareBadRequest": {
            "description": "The request is not valid HTTP. No body and no `X-Request-Id`.",
        },
        "BareUriTooLong": {
            "description": "The address is too long. No body and no `X-Request-Id`.",
        },
        "BareHeadersTooLarge": {
            "description": "The headers are too many or too large. No body and no \
                            `X-Request-Id`.",
        },
        // Without the header, because one of its two forms has none.
        "BadRequest": {
            "description": "Either the body is not the expected JSON, with the code \
                            `MALFORMED_REQUEST` and an `X-Request-Id`, or the request is not \
                            valid HTTP. Then there is no body and no `X-Request-Id`.",
            "content": problem_content(),
        },
        "BodyTimeout": problem("The body did not arrive in time. The code is `REQUEST_TIMEOUT`."),
        "BodyTooLarge": problem("The body is too large. The code is `PAYLOAD_TOO_LARGE`."),
        "BodyNotJson": problem(
            "The body is not `application/json`. The code is `UNSUPPORTED_MEDIA_TYPE`.",
        ),
        "InternalError": problem("The server failed. The code is `INTERNAL_ERROR`."),
    });
    for operation in operations(document)? {
        let mut shared = vec![
            ("414", "BareUriTooLong"),
            ("431", "BareHeadersTooLarge"),
            ("500", "InternalError"),
        ];
        if operation.get("requestBody").is_some() {
            shared.extend([
                ("400", "BadRequest"),
                ("408", "BodyTimeout"),
                ("413", "BodyTooLarge"),
                ("415", "BodyNotJson"),
            ]);
        } else {
            shared.push(("400", "BareBadRequest"));
        }
        let responses = object(&mut operation["responses"])?;
        for (status, name) in shared {
            let shared = json!({ "$ref": format!("#/components/responses/{name}") });
            if responses.insert(status.to_owned(), shared).is_some() {
                return Err(format!("an operation describes {status} itself").into());
            }
        }
    }
    Ok(())
}

fn problem_content() -> Value {
    json!({ "application/problem+json": {
        "schema": { "$ref": "#/components/schemas/Problem" },
    }})
}

/// Operations that need a token name this scheme.
fn describe_access_tokens(document: &mut Value) {
    document["components"]["securitySchemes"] = json!({ "AccessToken": {
        "type": "http",
        "scheme": "bearer",
        "description": "The `access_token` of a registration, login or refresh, valid until \
                        `access_expires_at`.",
    }});
}

/// Declares that an enum can grow. With `enum`, a future value would break the contract.
fn open<T: ToSchema>(document: &mut Value) -> Result<(), Failure> {
    let name = T::name();
    let schema = object(&mut document["components"]["schemas"][name.as_ref()])?;
    let values = schema.remove("enum").ok_or("not an enum")?;
    schema.insert("x-extensible-enum".to_owned(), values);
    Ok(())
}

fn operations(document: &mut Value) -> Result<Vec<&mut Value>, Failure> {
    let mut operations = Vec::new();
    for path in object(&mut document["paths"])?.values_mut() {
        operations.extend(object(path)?.values_mut());
    }
    Ok(operations)
}

fn object(value: &mut Value) -> Result<&mut Map<String, Value>, Failure> {
    value.as_object_mut().ok_or_else(|| "not an object".into())
}
