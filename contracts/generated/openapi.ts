// Generated from openapi.json by `npm run contracts:generate`. Do not edit.

export interface paths {
    "/api/v1/auth/login": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        /**
         * Signs a user in on this device
         * @description Starts another session and ends none. After several failed logins with an email address, the answer takes up to 4 seconds longer. After `COMMIT_OUTCOME_UNKNOWN`, or if no answer arrives, the user may sign in again; a session that nobody has tokens for can then be in the list until it is ended or expires.
         */
        post: operations["login"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/v1/auth/logout": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        /**
         * Ends the session of the access token
         * @description Can be repeated: a session that has ended already is just as good. With an expired access token, refresh first. Delete both tokens in any case, also without an answer.
         */
        post: operations["logout"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/v1/auth/password/forgot": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        /**
         * Asks for a code to replace a forgotten password
         * @description The answer never says whether a user has this address, nor whether an email is sent. Show: "If this address is registered, we have sent a code." An email can be missing, so let the user ask again. A new code replaces the one before, and a `500` does not prove that no email was sent.
         */
        post: operations["forgot"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/v1/auth/password/reset": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        /**
         * Replaces a forgotten password with a code
         * @description Ends every session of the user and signs nobody in: let the user sign in with the new password. Access tokens of the ended sessions work for other requests until they expire, at most 15 minutes. Wrong codes are counted. After too many of them, no code works for a while, and requesting another one does not change that.
         *
         *     **After `COMMIT_OUTCOME_UNKNOWN`, a `500` or no answer,** the password may have been replaced. Never repeat the request automatically. Let the user sign in with the new password first. If the same code is sent again, `CODE_INVALID_OR_EXPIRED` can mean that the first attempt worked.
         */
        post: operations["reset"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/v1/auth/refresh": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        /**
         * Exchanges a refresh token for new tokens
         * @description The session then lasts 30 days from now. Two rules for clients:
         *
         *     **One refresh at a time.** Every part of an app, also in the background, must share one running refresh of a session and wait for its result. A refresh token works once. One that arrives again means that somebody has a copy, so it ends the session. Two requests at the same time with the same token do that, too.
         *
         *     **After an unknown outcome, never send the same token again.** This is `COMMIT_OUTCOME_UNKNOWN`, any other `5xx` except `SERVICE_UNAVAILABLE`, or no answer after the request was sent. The token may be used up. Delete both tokens and let the user sign in again. The old session can stay in the list until the user ends it or it expires.
         */
        post: operations["refresh"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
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
    "/api/v1/auth/sessions": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /**
         * The live sessions of the user, newest login first
         * @description Read page after page until `next_cursor` is `null`. A refresh moves no session, so every session that existed at the start and stays live appears once. Every page shows only what is live at that moment. A session that starts meanwhile may be missing, also if the clock of the server was set back: start again from the first page whenever the user opens or refreshes the list. The current session keeps its place and can be on any page.
         */
        get: operations["list"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/v1/auth/sessions/{id}": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post?: never;
        /**
         * Ends one of the user's sessions
         * @description It can be the current one. Can be repeated: a session that has ended already is just as good. The access token of an ended session still works for other requests until it expires, at most 15 minutes.
         */
        delete: operations["end"];
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/v1/auth/verify-email": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        /**
         * Verifies the email address of the user with a code
         * @description Can be repeated, also after `COMMIT_OUTCOME_UNKNOWN` or without an answer: once the address is verified, every code of six digits is answered with `200`. Wrong codes are counted. After too many of them, no code works for a while, and requesting another one does not change that.
         */
        post: operations["verify_email"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/v1/auth/verify-email/resend": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        /**
         * Sends the user another code for their email address
         * @description The code before no longer works, also if the new email gets lost. An email can be missing after any answer, so always let the user request another code. Never repeat this request automatically: after `COMMIT_OUTCOME_UNKNOWN`, a `500` or no answer, the old code may or may not work, and an email may have been sent. Codes for a new password count against the same limits.
         */
        post: operations["resend"];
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
        /**
         * Deletes the signed-in user and everything that belongs to them
         * @description Cannot be undone. Ask the user for their current password and for a clear confirmation. After several wrong passwords, here or at the login, the answer takes up to 4 seconds longer.
         *
         *     After `204`, delete both tokens and all data of this user on the device. Other devices notice it at their next request or refresh.
         *
         *     **Never repeat this request automatically.** After `COMMIT_OUTCOME_UNKNOWN`, a `500` or no answer, the user may or may not exist. Ask `GET /api/v1/me`: `UNAUTHENTICATED` means that they are gone. `200` means that they existed at that moment; let the user decide whether to try again, which is safe.
         */
        delete: operations["delete_me"];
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
        /** @description Another code was made. */
        CodeRequested: {
            /**
             * Format: date-time
             * @description Before this time, another request is refused.
             */
            resend_available_at: string;
        };
        /** @description The user confirms with their password that they want to be deleted. */
        DeleteUserRequest: {
            /**
             * Format: password
             * @description The current one.
             */
            password: string;
        };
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
        /** @description Somebody who forgot their password. */
        ForgotPasswordRequest: {
            /** Format: email */
            email: string;
        };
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
        /** @description A user who signs in. */
        LoginRequest: {
            /**
             * @description What to call this device in the user's list of sessions. No spaces at the ends and no
             *     control characters. Only a description: it proves nothing about the device, and a known
             *     label neither replaces a session nor skips a check.
             */
            device_label?: string;
            /** Format: email */
            email: string;
            /** Format: password */
            password: string;
        };
        /** @description Where the next page is. */
        Page: {
            /**
             * Format: int32
             * @description The most entries that this page could have.
             */
            limit: number;
            /**
             * @description Send it as `cursor` to get the next page. `null` on the last page. Its content has no
             *     meaning for clients and can change.
             */
            next_cursor: string | null;
        };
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
        ProblemCode: "MALFORMED_REQUEST" | "UNAUTHENTICATED" | "TOKEN_EXPIRED" | "INVALID_CREDENTIALS" | "NOT_FOUND" | "METHOD_NOT_ALLOWED" | "REQUEST_TIMEOUT" | "EMAIL_ALREADY_REGISTERED" | "EMAIL_ALREADY_VERIFIED" | "PAYLOAD_TOO_LARGE" | "UNSUPPORTED_MEDIA_TYPE" | "VALIDATION_FAILED" | "CODE_INVALID_OR_EXPIRED" | "PASSWORD_INCORRECT" | "RATE_LIMITED" | "CODE_RESEND_TOO_SOON" | "SERVICE_UNAVAILABLE" | "EMAIL_UNAVAILABLE" | "COMMIT_OUTCOME_UNKNOWN" | "INTERNAL_ERROR" | (string & {});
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
        /** @description A refresh token to be exchanged. */
        RefreshRequest: {
            /**
             * Format: password
             * @description The newest one of this session. Each works once.
             */
            refresh_token: string;
        };
        /** @description The next secrets of a session. Store both before using them. */
        Refreshed: {
            tokens: components["schemas"]["Tokens"];
        };
        /** @description A new user. */
        RegisterRequest: {
            /** @description The user declares to be 18 or older. Must be `true`. */
            adult_declaration: boolean;
            /**
             * @description What to call this device in the user's list of sessions. Same rules as `display_name`.
             *     Only a description: it proves nothing and changes nothing else.
             */
            device_label?: string;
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
        /** @description A new password for a user who can read the emails to this address. */
        ResetPasswordRequest: {
            /** @description Six digits. Only the newest one works, once and for 10 minutes. */
            code: string;
            /** Format: email */
            email: string;
            /**
             * Format: password
             * @description Any characters. Must be neither a common password nor the email address.
             */
            new_password: string;
        };
        /** @enum {string} */
        ServerStatus: "READY" | "NOT_READY";
        /** @description One login of the user on one device. */
        Session: {
            /**
             * Format: date-time
             * @description When the user signed in.
             */
            created_at: string;
            /**
             * @description What the user or the app called the device. Proves nothing about it. Missing if
             *     nothing was given.
             */
            device_label?: string;
            /**
             * Format: date-time
             * @description When the session ends unless it is refreshed before.
             */
            expires_at: string;
            /** Format: uuid */
            id: string;
            /** @description Whether it is the session of the access token. */
            is_current: boolean;
            /**
             * Format: date-time
             * @description The login or the last refresh, not the last request.
             */
            last_used_at: string;
        };
        /** @description A part of the user's live sessions, newest login first. */
        SessionList: {
            data: components["schemas"]["Session"][];
            page: components["schemas"]["Page"];
        };
        /** @description A user who is signed in on this device. */
        SignedIn: {
            tokens: components["schemas"]["Tokens"];
            user: components["schemas"]["User"];
        };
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
        /** @description The user, whose address is verified. */
        VerifiedEmail: {
            user: components["schemas"]["User"];
        };
        /** @description The code of a verification email. */
        VerifyEmailRequest: {
            /** @description Six digits. Only the newest one works, once and for 10 minutes. */
            code: string;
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
        /** @description How many seconds to wait before the next attempt. Missing with `COMMIT_OUTCOME_UNKNOWN`, which must not be repeated automatically, and with `EMAIL_UNAVAILABLE`, which waiting does not change. */
        RetryAfter: number;
        /** @description Always `Bearer`. */
        WwwAuthenticate: string;
    };
    pathItems: never;
}
export type CheckName = components['schemas']['CheckName'];
export type CheckStatus = components['schemas']['CheckStatus'];
export type CodeRequested = components['schemas']['CodeRequested'];
export type DeleteUserRequest = components['schemas']['DeleteUserRequest'];
export type FeatureName = components['schemas']['FeatureName'];
export type FeatureState = components['schemas']['FeatureState'];
export type FeatureStatus = components['schemas']['FeatureStatus'];
export type ForgotPasswordRequest = components['schemas']['ForgotPasswordRequest'];
export type Health = components['schemas']['Health'];
export type HealthStatus = components['schemas']['HealthStatus'];
export type InvalidField = components['schemas']['InvalidField'];
export type InvalidFieldCode = components['schemas']['InvalidFieldCode'];
export type LoginRequest = components['schemas']['LoginRequest'];
export type Page = components['schemas']['Page'];
export type Problem = components['schemas']['Problem'];
export type ProblemCode = components['schemas']['ProblemCode'];
export type Readiness = components['schemas']['Readiness'];
export type ReadinessCheck = components['schemas']['ReadinessCheck'];
export type RefreshRequest = components['schemas']['RefreshRequest'];
export type Refreshed = components['schemas']['Refreshed'];
export type RegisterRequest = components['schemas']['RegisterRequest'];
export type Registration = components['schemas']['Registration'];
export type RequestId = components['schemas']['RequestId'];
export type ResetPasswordRequest = components['schemas']['ResetPasswordRequest'];
export type ServerStatus = components['schemas']['ServerStatus'];
export type Session = components['schemas']['Session'];
export type SessionList = components['schemas']['SessionList'];
export type SignedIn = components['schemas']['SignedIn'];
export type TokenType = components['schemas']['TokenType'];
export type Tokens = components['schemas']['Tokens'];
export type UnavailableReason = components['schemas']['UnavailableReason'];
export type User = components['schemas']['User'];
export type VerifiedEmail = components['schemas']['VerifiedEmail'];
export type VerifyEmailRequest = components['schemas']['VerifyEmailRequest'];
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
    login: {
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
                "application/json": components["schemas"]["LoginRequest"];
            };
        };
        responses: {
            /** @description The user is signed in. */
            200: {
                headers: {
                    "X-Request-Id": components["headers"]["RequestId"];
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["SignedIn"];
                };
            };
            400: components["responses"]["BadRequest"];
            /** @description `INVALID_CREDENTIALS`: the email address or the password is wrong. The answer never says which. */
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
            408: components["responses"]["BodyTimeout"];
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
            /** @description `RATE_LIMITED`: too many requests or failed logins from this network. */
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
            /** @description `SERVICE_UNAVAILABLE`: nothing was stored, try again later. `COMMIT_OUTCOME_UNKNOWN`: there may be a new session. */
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
    logout: {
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
            /** @description The session has ended. */
            204: {
                headers: {
                    "X-Request-Id": components["headers"]["RequestId"];
                    [name: string]: unknown;
                };
                content?: never;
            };
            400: components["responses"]["BareBadRequest"];
            /** @description `TOKEN_EXPIRED`: get a new access token. `UNAUTHENTICATED`: the token cannot be used. */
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
            /** @description `SERVICE_UNAVAILABLE`: nothing was changed. `COMMIT_OUTCOME_UNKNOWN`: the session may have ended. Either way the request may be sent again. */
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
    forgot: {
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
                "application/json": components["schemas"]["ForgotPasswordRequest"];
            };
        };
        responses: {
            /** @description The request was accepted. Nothing else is known. */
            202: {
                headers: {
                    "X-Request-Id": components["headers"]["RequestId"];
                    [name: string]: unknown;
                };
                content?: never;
            };
            400: components["responses"]["BadRequest"];
            408: components["responses"]["BodyTimeout"];
            413: components["responses"]["BodyTooLarge"];
            414: components["responses"]["BareUriTooLong"];
            415: components["responses"]["BodyNotJson"];
            /** @description `VALIDATION_FAILED`: the address is missing or not valid. */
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
            /** @description `EMAIL_UNAVAILABLE`: this server cannot send emails, whoever asks. `SERVICE_UNAVAILABLE`: the request was not accepted, try again later. */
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
    reset: {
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
                "application/json": components["schemas"]["ResetPasswordRequest"];
            };
        };
        responses: {
            /** @description The new password is valid, and every session has ended. */
            204: {
                headers: {
                    "X-Request-Id": components["headers"]["RequestId"];
                    [name: string]: unknown;
                };
                content?: never;
            };
            400: components["responses"]["BadRequest"];
            408: components["responses"]["BodyTimeout"];
            413: components["responses"]["BodyTooLarge"];
            414: components["responses"]["BareUriTooLong"];
            415: components["responses"]["BodyNotJson"];
            /** @description `VALIDATION_FAILED`: `errors` names every invalid field. No attempt was counted. `CODE_INVALID_OR_EXPIRED`: the code cannot be used. The answer never says why, nor whether a user has this address. */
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
            /** @description `SERVICE_UNAVAILABLE`: nothing was changed, try again later. `COMMIT_OUTCOME_UNKNOWN`: the password may have been replaced. */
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
    refresh: {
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
                "application/json": components["schemas"]["RefreshRequest"];
            };
        };
        responses: {
            /** @description The old refresh token no longer works. Store both new tokens. */
            200: {
                headers: {
                    "X-Request-Id": components["headers"]["RequestId"];
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["Refreshed"];
                };
            };
            400: components["responses"]["BadRequest"];
            /** @description `UNAUTHENTICATED`: the token cannot be used, for whatever reason. Delete both tokens and let the user sign in again. */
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
            408: components["responses"]["BodyTimeout"];
            413: components["responses"]["BodyTooLarge"];
            414: components["responses"]["BareUriTooLong"];
            415: components["responses"]["BodyNotJson"];
            /** @description `VALIDATION_FAILED`: the token is missing. */
            422: {
                headers: {
                    "X-Request-Id": components["headers"]["RequestId"];
                    [name: string]: unknown;
                };
                content: {
                    "application/problem+json": components["schemas"]["Problem"];
                };
            };
            /** @description `RATE_LIMITED`: too many requests from this network. The token was not used and may be sent again after `Retry-After`. */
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
            /** @description `SERVICE_UNAVAILABLE`: the token was not used and may be sent again after `Retry-After`. `COMMIT_OUTCOME_UNKNOWN`: the token may be used up. Never send it again; delete both tokens and let the user sign in again. */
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
    list: {
        parameters: {
            query?: {
                /** @description The most sessions on one page. 50 if it is missing. */
                limit?: number;
                /** @description The `next_cursor` of the page before. Missing for the first page. */
                cursor?: string;
            };
            header?: {
                /** @description An ID chosen by the client. If it is missing, sent more than once or does not match the pattern, the server uses its own instead. The request is never rejected for it. Must not contain personal data. */
                "X-Request-Id"?: components["parameters"]["RequestId"];
            };
            path?: never;
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description One page of the list. */
            200: {
                headers: {
                    "X-Request-Id": components["headers"]["RequestId"];
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["SessionList"];
                };
            };
            400: components["responses"]["BareBadRequest"];
            /** @description `TOKEN_EXPIRED`: get a new access token. `UNAUTHENTICATED`: sign in again; the session of the token may have ended. */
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
            /** @description `VALIDATION_FAILED`: `limit` or `cursor` is not valid or appears twice. Neither is ever corrected silently. */
            422: {
                headers: {
                    "X-Request-Id": components["headers"]["RequestId"];
                    [name: string]: unknown;
                };
                content: {
                    "application/problem+json": components["schemas"]["Problem"];
                };
            };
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
    end: {
        parameters: {
            query?: never;
            header?: {
                /** @description An ID chosen by the client. If it is missing, sent more than once or does not match the pattern, the server uses its own instead. The request is never rejected for it. Must not contain personal data. */
                "X-Request-Id"?: components["parameters"]["RequestId"];
            };
            path: {
                /** @description The `id` from the list. */
                id: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description The session has ended. */
            204: {
                headers: {
                    "X-Request-Id": components["headers"]["RequestId"];
                    [name: string]: unknown;
                };
                content?: never;
            };
            400: components["responses"]["BareBadRequest"];
            /** @description `TOKEN_EXPIRED`: get a new access token. `UNAUTHENTICATED`: sign in again; the session of the token may have ended. */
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
            /** @description `NOT_FOUND`: the user has no such session. */
            404: {
                headers: {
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
            /** @description `SERVICE_UNAVAILABLE`: nothing was changed. `COMMIT_OUTCOME_UNKNOWN`: the session may have ended. Either way the request may be sent again. */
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
    verify_email: {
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
                "application/json": components["schemas"]["VerifyEmailRequest"];
            };
        };
        responses: {
            /** @description The address is verified. */
            200: {
                headers: {
                    "X-Request-Id": components["headers"]["RequestId"];
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["VerifiedEmail"];
                };
            };
            400: components["responses"]["BadRequest"];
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
            408: components["responses"]["BodyTimeout"];
            413: components["responses"]["BodyTooLarge"];
            414: components["responses"]["BareUriTooLong"];
            415: components["responses"]["BodyNotJson"];
            /** @description `VALIDATION_FAILED`: the code is missing or not six digits. `CODE_INVALID_OR_EXPIRED`: the code cannot be used. The answer never says why. */
            422: {
                headers: {
                    "X-Request-Id": components["headers"]["RequestId"];
                    [name: string]: unknown;
                };
                content: {
                    "application/problem+json": components["schemas"]["Problem"];
                };
            };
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
            /** @description `SERVICE_UNAVAILABLE`: nothing was changed, try again later. `COMMIT_OUTCOME_UNKNOWN`: the address may be verified. Send the request again if the user wants it. */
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
    resend: {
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
            /** @description A new code is valid, and its email is being sent. */
            202: {
                headers: {
                    "X-Request-Id": components["headers"]["RequestId"];
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["CodeRequested"];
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
            /** @description `EMAIL_ALREADY_VERIFIED`: no code is needed. */
            409: {
                headers: {
                    "X-Request-Id": components["headers"]["RequestId"];
                    [name: string]: unknown;
                };
                content: {
                    "application/problem+json": components["schemas"]["Problem"];
                };
            };
            414: components["responses"]["BareUriTooLong"];
            /** @description `CODE_RESEND_TOO_SOON`: another code can be requested after `Retry-After`. `RATE_LIMITED`: too many requests of this user. */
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
            /** @description `EMAIL_UNAVAILABLE`: this server cannot send emails, whoever asks. `SERVICE_UNAVAILABLE`: nothing was changed, try again later. `COMMIT_OUTCOME_UNKNOWN`: no email was sent, and the code before may no longer work. */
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
    delete_me: {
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
                "application/json": components["schemas"]["DeleteUserRequest"];
            };
        };
        responses: {
            /** @description The user is deleted. */
            204: {
                headers: {
                    "X-Request-Id": components["headers"]["RequestId"];
                    [name: string]: unknown;
                };
                content?: never;
            };
            400: components["responses"]["BadRequest"];
            /** @description `TOKEN_EXPIRED`: nothing was deleted, get a new access token. `UNAUTHENTICATED`: sign in again; the session may have ended, or the user may not exist any more. */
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
            408: components["responses"]["BodyTimeout"];
            413: components["responses"]["BodyTooLarge"];
            414: components["responses"]["BareUriTooLong"];
            415: components["responses"]["BodyNotJson"];
            /** @description `VALIDATION_FAILED`: the password is missing or too long. `PASSWORD_INCORRECT`: it is not the current one. Nothing was deleted. */
            422: {
                headers: {
                    "X-Request-Id": components["headers"]["RequestId"];
                    [name: string]: unknown;
                };
                content: {
                    "application/problem+json": components["schemas"]["Problem"];
                };
            };
            /** @description `RATE_LIMITED`: too many requests of this user, or too many wrong passwords from this network, those of logins included. */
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
            /** @description `SERVICE_UNAVAILABLE`: nothing was deleted, try again later. `COMMIT_OUTCOME_UNKNOWN`: everything or nothing was deleted. */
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
