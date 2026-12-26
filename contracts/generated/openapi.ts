// Generated from openapi.json by `npm run contracts:generate`. Do not edit.

export interface paths {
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
        /** @description An error as RFC 9457 problem details. */
        Problem: {
            code: components["schemas"]["ProblemCode"];
            /** @description Missing for errors of the server. */
            detail?: string;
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
        ProblemCode: "MALFORMED_REQUEST" | "NOT_FOUND" | "METHOD_NOT_ALLOWED" | "REQUEST_TIMEOUT" | "PAYLOAD_TOO_LARGE" | "UNSUPPORTED_MEDIA_TYPE" | "INTERNAL_ERROR" | (string & {});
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
        /** @description Identifies one request in responses and logs. */
        RequestId: string;
        /** @enum {string} */
        ServerStatus: "READY" | "NOT_READY";
        /** @description Why a feature does not work. More reasons will be added. */
        UnavailableReason: "NOT_IMPLEMENTED" | "DISABLED" | "NOT_SUPPORTED" | "STARTING" | "DEPENDENCY_UNAVAILABLE" | (string & {});
    };
    responses: {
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
export type Problem = components['schemas']['Problem'];
export type ProblemCode = components['schemas']['ProblemCode'];
export type Readiness = components['schemas']['Readiness'];
export type ReadinessCheck = components['schemas']['ReadinessCheck'];
export type RequestId = components['schemas']['RequestId'];
export type ServerStatus = components['schemas']['ServerStatus'];
export type UnavailableReason = components['schemas']['UnavailableReason'];
export type ResponseBareBadRequest = components['responses']['BareBadRequest'];
export type ResponseBareHeadersTooLarge = components['responses']['BareHeadersTooLarge'];
export type ResponseBareUriTooLong = components['responses']['BareUriTooLong'];
export type ResponseInternalError = components['responses']['InternalError'];
export type ParameterRequestId = components['parameters']['RequestId'];
export type HeaderRequestId = components['headers']['RequestId'];
export type $defs = Record<string, never>;
export interface operations {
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
