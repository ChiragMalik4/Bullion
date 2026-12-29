// Generated from openapi.json by `npm run contracts:generate`. Do not edit.

export interface paths {
    "/api/v1/auth/register": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        /**
         * Creates a user with a virtual account of ₹10,00,000, and signs them in
         * @description Never repeat this request automatically. After `COMMIT_OUTCOME_UNKNOWN`, or if no answer arrives, the user may or may not exist. Let the user try again: `EMAIL_ALREADY_REGISTERED` then usually means that the first attempt worked, but somebody else may have registered the address.
         */
        post: operations["register"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/v1/me": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /** The signed-in user */
        get: operations["me"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/health": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /**
         * Whether the process responds
         * @description Says nothing about features. Stays `ok` while the server stops.
         */
        get: operations["health"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/ready": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /**
         * Whether the server can answer requests, and which features work
         * @description Both answers have the same body. `READY` never means that market data or trading works; that is in `features`.
         */
        get: operations["ready"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
}
export type webhooks = Record<string, never>;
export interface components {
    schemas: {
        /** @description More checks will be added. */
        CheckName: "PROVIDER_CONFIGURATION" | "DATABASE" | (string & {});
        /** @enum {string} */
        CheckStatus: "OK" | "FAILED";
        /** @description More features will be added. */
        FeatureName: "INSTRUMENTS" | "HISTORICAL_DATA" | "LIVE_QUOTES" | "MARKET_DEPTH" | "TRADING" | (string & {});
        /** @description Whether one feature works at this moment. */
        FeatureState: {
            name: components["schemas"]["FeatureName"];
            /** @description Present only if the feature is unavailable. */
            reason?: components["schemas"]["UnavailableReason"];
            status: components["schemas"]["FeatureStatus"];
        };
        /** @enum {string} */
        FeatureStatus: "AVAILABLE" | "UNAVAILABLE";
        /** @description The process responds. */
        Health: {
            status: components["schemas"]["HealthStatus"];
        };
        /** @enum {string} */
        HealthStatus: "ok";
        /** @description A field that has to be corrected. */
        InvalidField: {
            code: components["schemas"]["InvalidFieldCode"];
            /** @description Its name in the request. */
            field: string;
        };
        /** @description What is wrong with a field. More codes will be added. */
        InvalidFieldCode: "REQUIRED" | "INVALID" | "TOO_SHORT" | "TOO_LONG" | "TOO_COMMON" | "MUST_BE_TRUE" | "NOT_CURRENT" | (string & {});
        /** @description An error as RFC 9457 problem details. */
        Problem: {
            code: components["schemas"]["ProblemCode"];
            /** @description Missing for errors of the server. */
            detail?: string;
            /** @description Every invalid field. Only with `VALIDATION_FAILED`. */
            errors?: components["schemas"]["InvalidField"][];
            request_id: components["schemas"]["RequestId"];
            /**
             * Format: int32
             * @description The HTTP status, repeated.
             */
            status: number;
            title: string;
            /**
             * Format: uri
             * @description Identifies the kind of problem. Not an address to open.
             */
            type: string;
        };
        /** @description What went wrong. More codes will be added; treat an unknown one by its HTTP status. */
        ProblemCode: "MALFORMED_REQUEST" | "UNAUTHENTICATED" | "TOKEN_EXPIRED" | "NOT_FOUND" | "METHOD_NOT_ALLOWED" | "REQUEST_TIMEOUT" | "EMAIL_ALREADY_REGISTERED" | "PAYLOAD_TOO_LARGE" | "UNSUPPORTED_MEDIA_TYPE" | "VALIDATION_FAILED" | "RATE_LIMITED" | "SERVICE_UNAVAILABLE" | "COMMIT_OUTCOME_UNKNOWN" | "INTERNAL_ERROR" | (string & {});
        /** @description Whether the server can answer requests, and separately which features work. */
        Readiness: {
            checks: components["schemas"]["ReadinessCheck"][];
            /** @description Always lists every feature. */
            features: components["schemas"]["FeatureState"][];
            /** @description About the server only. A feature that does not work never changes it. */
            status: components["schemas"]["ServerStatus"];
        };
        /** @description Something the server needs to be ready. */
        ReadinessCheck: {
            name: components["schemas"]["CheckName"];
            status: components["schemas"]["CheckStatus"];
        };
        /** @description A new user. */
        RegisterRequest: {
            /** @description The user declares to be 18 or older. Must be `true`. */
            adult_declaration: boolean;
            /** @description How the user wants to be called. No spaces at the ends and no control characters. */
            display_name?: string;
            /**
             * Format: email
             * @description Compared without its case, and shown as entered here.
             */
            email: string;
            /** @description The version of the notice that the user has read and accepted. Must be the current one. */
            notice_version: string;
            /**
             * Format: password
             * @description Any characters. Must be neither a common password nor the email address.
             */
            password: string;
        };
        /** @description A new user who is signed in on this device. */
        Registration: {
            tokens: components["schemas"]["Tokens"];
            user: components["schemas"]["User"];
        };
        /** @description Identifies one request in responses and logs. */
        RequestId: string;
        /** @enum {string} */
        ServerStatus: "READY" | "NOT_READY";
        /** @enum {string} */
        TokenType: "Bearer";
        /** @description The secrets of one session. Keep them only in the secure storage of the device. */
        Tokens: {
            /** Format: date-time */
            access_expires_at: string;
            /** @description Sent with every request as `Authorization: Bearer …`. */
            access_token: string;
            /** Format: date-time */
            refresh_expires_at: string;
            /** @description Shown only once. */
            refresh_token: string;
            token_type: components["schemas"]["TokenType"];
        };
        /** @description Why a feature does not work. More reasons will be added. */
        UnavailableReason: "NOT_IMPLEMENTED" | "DISABLED" | "NOT_SUPPORTED" | "STARTING" | "DEPENDENCY_UNAVAILABLE" | (string & {});
        /** @description The signed-in user. */
        User: {
            /** Format: date-time */
            created_at: string;
            /** @description Missing if the user has not chosen one. */
            display_name?: string;
            email: string;
            /** @description Placing an order needs a verified email address. */
            email_verified: boolean;
            /** Format: uuid */
            id: string;
        };
    };
    responses: {
        /** @description Either the body is not the expected JSON, with the code `MALFORMED_REQUEST` and an `X-Request-Id`, or the request is not valid HTTP. Then there is no body and no `X-Request-Id`. */
        BadRequest: {
            headers: {
                [name: string]: unknown;
            };
            content: {
                "application/problem+json": components["schemas"]["Problem"];
            };
        };
        /** @description The request is not valid HTTP. No body and no `X-Request-Id`. */
        BareBadRequest: {
            headers: {
                [name: string]: unknown;
            };
            content?: never;
        };
        /** @description The headers are too many or too large. No body and no `X-Request-Id`. */
        BareHeadersTooLarge: {
            headers: {
                [name: string]: unknown;
            };
            content?: never;
        };
        /** @description The address is too long. No body and no `X-Request-Id`. */
        BareUriTooLong: {
            headers: {
                [name: string]: unknown;
            };
            content?: never;
        };
        /** @description The body is not `application/json`. The code is `UNSUPPORTED_MEDIA_TYPE`. */
        BodyNotJson: {
            headers: {
                "X-Request-Id": components["headers"]["RequestId"];
                [name: string]: unknown;
            };
            content: {
                "application/problem+json": components["schemas"]["Problem"];
            };
        };
        /** @description The body did not arrive in time. The code is `REQUEST_TIMEOUT`. */
        BodyTimeout: {
            headers: {
                "X-Request-Id": components["headers"]["RequestId"];
                [name: string]: unknown;
            };
            content: {
                "application/problem+json": components["schemas"]["Problem"];
            };
        };
        /** @description The body is too large. The code is `PAYLOAD_TOO_LARGE`. */
        BodyTooLarge: {
            headers: {
                "X-Request-Id": components["headers"]["RequestId"];
                [name: string]: unknown;
            };
            content: {
                "application/problem+json": components["schemas"]["Problem"];
            };
        };
        /** @description The server failed. The code is `INTERNAL_ERROR`. */
        InternalError: {
            headers: {
                "X-Request-Id": components["headers"]["RequestId"];
                [name: string]: unknown;
            };
            content: {
                "application/problem+json": components["schemas"]["Problem"];
            };
        };
    };
    parameters: {
        /** @description An ID chosen by the client. If it is missing, sent more than once or does not match the pattern, the server uses its own instead. The request is never rejected for it. Must not contain personal data. */
        RequestId: components["schemas"]["RequestId"];
    };
    requestBodies: never;
    headers: {
        /** @description The ID of the client if it was usable, otherwise `req_` and a UUIDv7. */
        RequestId: components["schemas"]["RequestId"];
        /** @description How many seconds to wait before the next attempt. Missing with `COMMIT_OUTCOME_UNKNOWN`, which must not be repeated automatically. */
        RetryAfter: number;
        /** @description Always `Bearer`. */
        WwwAuthenticate: string;
    };
    pathItems: never;
}
export type CheckName = components['schemas']['CheckName'];
export type CheckStatus = components['schemas']['CheckStatus'];
export type FeatureName = components['schemas']['FeatureName'];
export type FeatureState = components['schemas']['FeatureState'];
export type FeatureStatus = components['schemas']['FeatureStatus'];
export type Health = components['schemas']['Health'];
export type HealthStatus = components['schemas']['HealthStatus'];
export type InvalidField = components['schemas']['InvalidField'];
export type InvalidFieldCode = components['schemas']['InvalidFieldCode'];
export type Problem = components['schemas']['Problem'];
export type ProblemCode = components['schemas']['ProblemCode'];
export type Readiness = components['schemas']['Readiness'];
export type ReadinessCheck = components['schemas']['ReadinessCheck'];
export type RegisterRequest = components['schemas']['RegisterRequest'];
export type Registration = components['schemas']['Registration'];
export type RequestId = components['schemas']['RequestId'];
export type ServerStatus = components['schemas']['ServerStatus'];
export type TokenType = components['schemas']['TokenType'];
export type Tokens = components['schemas']['Tokens'];
export type UnavailableReason = components['schemas']['UnavailableReason'];
export type User = components['schemas']['User'];
export type ResponseBadRequest = components['responses']['BadRequest'];
export type ResponseBareBadRequest = components['responses']['BareBadRequest'];
export type ResponseBareHeadersTooLarge = components['responses']['BareHeadersTooLarge'];
export type ResponseBareUriTooLong = components['responses']['BareUriTooLong'];
export type ResponseBodyNotJson = components['responses']['BodyNotJson'];
export type ResponseBodyTimeout = components['responses']['BodyTimeout'];
export type ResponseBodyTooLarge = components['responses']['BodyTooLarge'];
export type ResponseInternalError = components['responses']['InternalError'];
export type ParameterRequestId = components['parameters']['RequestId'];
export type HeaderRequestId = components['headers']['RequestId'];
export type HeaderRetryAfter = components['headers']['RetryAfter'];
export type HeaderWwwAuthenticate = components['headers']['WwwAuthenticate'];
export type $defs = Record<string, never>;
export interface operations {
    register: {
        parameters: {
            query?: never;
            header?: {
                /** @description An ID chosen by the client. If it is missing, sent more than once or does not match the pattern, the server uses its own instead. The request is never rejected for it. Must not contain personal data. */
                "X-Request-Id"?: components["parameters"]["RequestId"];
            };
            path?: never;
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["RegisterRequest"];
            };
        };
        responses: {
            /** @description The user exists and is signed in. */
            201: {
                headers: {
                    "X-Request-Id": components["headers"]["RequestId"];
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["Registration"];
                };
            };
            400: components["responses"]["BadRequest"];
            408: components["responses"]["BodyTimeout"];
            /** @description `EMAIL_ALREADY_REGISTERED`: a user has this email address. */
            409: {
                headers: {
                    "X-Request-Id": components["headers"]["RequestId"];
                    [name: string]: unknown;
                };
                content: {
                    "application/problem+json": components["schemas"]["Problem"];
                };
            };
            413: components["responses"]["BodyTooLarge"];
            414: components["responses"]["BareUriTooLong"];
            415: components["responses"]["BodyNotJson"];
            /** @description `VALIDATION_FAILED`: `errors` names every invalid field. */
            422: {
                headers: {
                    "X-Request-Id": components["headers"]["RequestId"];
                    [name: string]: unknown;
                };
                content: {
                    "application/problem+json": components["schemas"]["Problem"];
                };
            };
            /** @description `RATE_LIMITED`: too many requests from this network. */
            429: {
                headers: {
                    "Retry-After": components["headers"]["RetryAfter"];
                    "X-Request-Id": components["headers"]["RequestId"];
                    [name: string]: unknown;
                };
                content: {
                    "application/problem+json": components["schemas"]["Problem"];
                };
            };
            431: components["responses"]["BareHeadersTooLarge"];
            500: components["responses"]["InternalError"];
            /** @description `SERVICE_UNAVAILABLE`: nothing was stored, try again later. `COMMIT_OUTCOME_UNKNOWN`: the user may or may not exist. */
            503: {
                headers: {
                    "Retry-After": components["headers"]["RetryAfter"];
                    "X-Request-Id": components["headers"]["RequestId"];
                    [name: string]: unknown;
                };
                content: {
                    "application/problem+json": components["schemas"]["Problem"];
                };
            };
        };
    };
    me: {
        parameters: {
            query?: never;
            header?: {
                /** @description An ID chosen by the client. If it is missing, sent more than once or does not match the pattern, the server uses its own instead. The request is never rejected for it. Must not contain personal data. */
                "X-Request-Id"?: components["parameters"]["RequestId"];
            };
            path?: never;
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description The user of the access token. */
            200: {
                headers: {
                    "X-Request-Id": components["headers"]["RequestId"];
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["User"];
                };
            };
            400: components["responses"]["BareBadRequest"];
            /** @description `TOKEN_EXPIRED`: get a new access token. `UNAUTHENTICATED`: sign in again. */
            401: {
                headers: {
                    "WWW-Authenticate": components["headers"]["WwwAuthenticate"];
                    "X-Request-Id": components["headers"]["RequestId"];
                    [name: string]: unknown;
                };
                content: {
                    "application/problem+json": components["schemas"]["Problem"];
                };
            };
            414: components["responses"]["BareUriTooLong"];
            /** @description `RATE_LIMITED`: too many requests of this user. */
            429: {
                headers: {
                    "Retry-After": components["headers"]["RetryAfter"];
                    "X-Request-Id": components["headers"]["RequestId"];
                    [name: string]: unknown;
                };
                content: {
                    "application/problem+json": components["schemas"]["Problem"];
                };
            };
            431: components["responses"]["BareHeadersTooLarge"];
            500: components["responses"]["InternalError"];
            /** @description `SERVICE_UNAVAILABLE`: try again later. */
            503: {
                headers: {
                    "Retry-After": components["headers"]["RetryAfter"];
                    "X-Request-Id": components["headers"]["RequestId"];
                    [name: string]: unknown;
                };
                content: {
                    "application/problem+json": components["schemas"]["Problem"];
                };
            };
        };
    };
    health: {
        parameters: {
            query?: never;
            header?: {
                /** @description An ID chosen by the client. If it is missing, sent more than once or does not match the pattern, the server uses its own instead. The request is never rejected for it. Must not contain personal data. */
                "X-Request-Id"?: components["parameters"]["RequestId"];
            };
            path?: never;
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description The process responds. */
            200: {
                headers: {
                    "X-Request-Id": components["headers"]["RequestId"];
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["Health"];
                };
            };
            400: components["responses"]["BareBadRequest"];
            414: components["responses"]["BareUriTooLong"];
            431: components["responses"]["BareHeadersTooLarge"];
            500: components["responses"]["InternalError"];
        };
    };
    ready: {
        parameters: {
            query?: never;
            header?: {
                /** @description An ID chosen by the client. If it is missing, sent more than once or does not match the pattern, the server uses its own instead. The request is never rejected for it. Must not contain personal data. */
                "X-Request-Id"?: components["parameters"]["RequestId"];
            };
            path?: never;
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description The server can answer requests. */
            200: {
                headers: {
                    "X-Request-Id": components["headers"]["RequestId"];
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["Readiness"];
                };
            };
            400: components["responses"]["BareBadRequest"];
            414: components["responses"]["BareUriTooLong"];
            431: components["responses"]["BareHeadersTooLarge"];
            500: components["responses"]["InternalError"];
            /** @description The server cannot answer requests, for example while it stops or its database is away. Not problem details. */
            503: {
                headers: {
                    "X-Request-Id": components["headers"]["RequestId"];
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["Readiness"];
                };
            };
        };
    };
}
