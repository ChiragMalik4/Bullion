# ADR-0006: Authentication and multi-device sessions

| | |
|---|---|
| **Status** | Accepted (requirements confirmed by the project owner, OQ-010, OQ-011, OQ-012, OQ-044, OQ-086, P3-D9 to P3-D11). The numbers and exact rules were settled on 2026-12-28 and are in [ADR-0010](0010-security-policy.md) (OQ-100, OQ-101). Registration exists since M4 of Phase 3; login, refresh, logout, codes and password reset do not yet. |
| **Date** | 2026-12-23; security baseline, declaration, notice and development email confirmed 2026-12-27; name of the algorithm, claims and numbers 2026-12-28 |
| **Related** | [ADR-0010](0010-security-policy.md) · [ARCHITECTURE §9](../ARCHITECTURE.md#9-authentication-boundaries) · [DATABASE_DESIGN §4.1](../DATABASE_DESIGN.md#41-identity-module) · [API_SPECIFICATION §5.2](../API_SPECIFICATION.md#52-authentication) |

## Context
Users sign in with one set of credentials on several Android devices and must see the same account on each. A stolen token should be useful for as short a time as possible, and losing one phone should not disturb the others. There is one backend, which both issues and verifies tokens.

## Decision
- Registration with email and password; Argon2id hashing. The user declares that they are 18 or older, without giving a date of birth (OQ-044). The version of the accepted notice and the time are recorded (P3-D10). The email must be verified, with a six-digit code, before placing paper trades. Codes expire, work once, and have a resend cooldown and attempt limits; only a keyed hash is stored. Password reset goes through the registered email, using the same kind of code with its own purpose (M3-5).
- Access token: a JWT signed with Ed25519, valid for 15 minutes. Its header names the algorithm as `Ed25519`, a key ID (`kid`) and a type of its own; it contains only IDs and times. **Amended on 2026-12-28:** the header no longer uses the name `EdDSA`, which RFC 9864 deprecates because it does not say which curve is meant. The signature itself is the same. The private key exists only on the backend, never in the app.
- Each login creates a server-side **sliding session**: it expires after 30 days, and every successful refresh restarts the 30 days. Refresh tokens are opaque, stored hashed, and replaced on every use. Reuse of an old one revokes the session.
- Sessions are independent, one per device, and can be revoked one at a time. Logout revokes the current one; a password reset revokes all.
- Tokens are kept in Android's secure storage.
- Email goes through an `EmailSender` port. The service is deferred (OQ-085). In development only, an adapter may write codes to a local file that Git ignores. Codes are never logged, and production must not be able to activate that adapter (P3-D9). Six safeguards ensure it (OQ-101, [ADR-0010](0010-security-policy.md#development-email-oq-101)).
- The numbers and exact rules for passwords, Argon2id, tokens, codes, limits and keys are in [ADR-0010](0010-security-policy.md).
- **As built in M4:** registration also signs the user in. It creates the first session and returns its two tokens once. Until M5, the refresh token cannot be used, so access ends with the access token after 15 minutes. `/me` checks the token without looking up the session.
- All account data lives on the backend; devices hold only a copy for display.

**Not settled by this record:** whether self-declaration is legally enough, and the text of the privacy notice. Both need legal review before a public release (OQ-042). ⚖ Review.

## Consequences
**Positive**
- Devices can be signed out one at a time, and theft of a refresh token is detected.
- Requests are verified without a database lookup.
- With an asymmetric key, another service could later verify tokens without being able to issue them.

**Negative**
- An access token keeps working for up to 15 minutes after its session is revoked.
- If the reply to a refresh is lost, the user has to sign in again.
- Trading depends on email delivery, so a working email service is needed before anyone else uses the app.
- A session in regular use has no fixed end. A stolen one could therefore last until it is noticed; reuse detection, the session list, per-device revocation and password reset are the safeguards.
- A six-digit code is easy to guess without limits, so the attempt and sending limits must be correct under parallel requests.

## Alternatives considered
- **HS256:** simpler, but any verifier could also issue tokens. Not chosen.
- **A fixed 30 days from login:** an earlier reading of the requirement. It limits a stolen session, but signs out active users every month. Not chosen by the owner.
- **A link instead of a code in the email:** needs a web page or deep link. Not chosen.
- **Server-side sessions only, no JWT:** immediate revocation at the cost of a lookup per request. Not chosen.
- **A third-party identity service:** less code, but a new dependency that would process personal data. Not proposed.
