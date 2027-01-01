# ADR-0006: Authentication and multi-device sessions

| | |
|---|---|
| **Status** | Accepted (requirements confirmed by the project owner, OQ-010, OQ-011, OQ-012, OQ-044, OQ-086, P3-D9 to P3-D11). The numbers and exact rules were settled on 2026-12-28 and are in [ADR-0010](0010-security-policy.md) (OQ-100, OQ-101). Registration exists since M4 of Phase 3, login, refresh, logout and the session list since M5, email codes and password reset since M6, deletion and clean-up since M7. |
| **Date** | 2026-12-23; security baseline, declaration, notice and development email confirmed 2026-12-27; name of the algorithm, claims and numbers 2026-12-28; rules for refreshing 2026-12-30 (M5-1 to M5-5, [OPEN_QUESTIONS, section G](../OPEN_QUESTIONS.md#details-settled-with-the-plan-of-m5)); codes and reset 2026-12-30 (M6-2, M6-5, M6-9 to M6-11, [section G](../OPEN_QUESTIONS.md#details-settled-with-the-plan-of-m6)); deletion and clean-up 2026-12-31 (M7-2 to M7-4, M7-8, [section G](../OPEN_QUESTIONS.md#details-settled-with-the-plan-of-m7)) |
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
- **As built in M4:** registration also signs the user in. It creates the first session and returns its two tokens once. `/me` checks the token without looking up the session.
- All account data lives on the backend; devices hold only a copy for display.

### Sessions, as built in M5
**Confirmed 2026-12-30 (M5-1 to M5-5, M5-8).**
- **A refresh locks its session first,** then reads the session and the token again, and only then decides. Of any number of simultaneous requests with one token, at most one succeeds.
- **Reuse is strict.** A used token that arrives again ends its session, but no other, and writes one audit entry. This is stored although the request fails. The answer is the same `401` as for every other worthless token, so a thief does not learn that they were noticed.
- **A session never moves backwards,** also if the clock of the server is set back.
- **Logout** ends the session of the access token and can be repeated.
- **The session list and ending a session** also check that the caller's own session is still live. Otherwise a stolen access token could sign out other devices for up to 15 minutes. The session of another user looks absent.
- **A device label** is optional at registration and login. It is only a description: it proves nothing about the device and changes no decision.
- An app that signs in again gets another session; the earlier one stays until it is ended or expires.

### Codes and password reset, as built in M6
**Confirmed 2026-12-30.** The rules for codes are in [ADR-0010](0010-security-policy.md#email-codes).
- **A registration stores the first verification code** in its one transaction and sends it after the commit (M6-5). If this server cannot send emails, no code is made.
- **A reset is one transaction:** use up the code, store the new hash, end **every** session that has not ended with the reason `PASSWORD_RESET`, and write one audit entry. Everything is stored or nothing. The new password is hashed before, so no user is locked meanwhile and a busy server uses up no code (M6-9).
- **A reset signs nobody in.** Access tokens of the ended sessions work for up to 15 more minutes, as after every other end of a session.
- **No session of the old password survives (M6-2).** A login stores its session only if the hash is still the one that it compared. If the reset was first, the login gets the usual `401`. If the login was first, the reset waits for it and ends its session.
- The user is not told by email that the password was changed (OQ-110).

### Deletion and clean-up, as built in M7
**Confirmed 2026-12-31 (M7-2 to M7-4, M7-8).**
- **A user deletes themselves** with a valid access token, a live session and the current password. A verified address is not needed. A stolen access token alone is not enough, and the request cannot name another user.
- **The session and the hash are checked again** in the transaction that deletes. If the password was replaced or the session ended meanwhile, nothing is deleted.
- **A wrong password** gives `PASSWORD_INCORRECT` and does not end the session. It counts together with failed logins ([ADR-0010](0010-security-policy.md#rate-limits-and-failed-logins)).
- **Everything goes at once,** every session included. Access tokens that still exist find no user.
- **Old records are removed** ([ADR-0010](0010-security-policy.md#removing-old-records)). A session that has ended, or expired unused, is kept until 7 days after its 30 days are over. A used token is recognised for 30 days; an older one is unknown and refused, but no longer ends its session.
- **Who cannot sign in cannot delete their account** (OQ-111).

### Rules for clients
They bind the app of Phase 8 and every other client.

1. **One refresh at a time.** All parts of an app, also in the background, share one running refresh of a session and wait for its result. Two simultaneous requests with the same token can end the session, although nobody stole anything.
2. **After a refresh with an unknown outcome, never send the old token again.** Unknown means `COMMIT_OUTCOME_UNKNOWN`, any other `5xx` except `SERVICE_UNAVAILABLE`, or no answer after the request was sent. The client deletes both tokens and lets the user sign in again.

3. **After a reset with an unknown outcome, sign in with the new password first.** Unknown means the same as above, a `500` included. Only if the login fails, the user asks for another code. Sending the same code again is safe, but `CODE_INVALID_OR_EXPIRED` can then mean that the first attempt worked.
4. **An email can be missing after any answer.** The client always offers to request another code. A verification may be repeated at any time.
5. **Never repeat a deletion automatically.** After an unknown outcome, ask `GET /me`: `401 UNAUTHENTICATED` means that the user is gone, `200` that they still existed at that moment. After a deletion, the client deletes both tokens and all data of the user ([API_SPECIFICATION §5.2](../API_SPECIFICATION.md#52-authentication)).

**Why not simply try a refresh once more?** Nobody knows which of two states the database has:
- The transaction was **rolled back:** the old token still works, and the session was not extended.
- The transaction was **committed:** the old token is used up, and the new one never reached the client. Sending the old one again is reuse, ends the session and records a theft that never happened.

The server does not know either. It never repeats the refresh, and writes nothing else to find out. In both cases the session can stay active although no client has a token for it. The user can end it in the session list; otherwise it expires 30 days after its last successful refresh.

**Not settled by this record:** whether self-declaration is legally enough, and the text of the privacy notice. Both need legal review before a public release (OQ-042). ⚖ Review.

## Consequences
**Positive**
- Devices can be signed out one at a time, and theft of a refresh token is detected.
- Requests are verified without a database lookup.
- With an asymmetric key, another service could later verify tokens without being able to issue them.

**Negative**
- An access token keeps working for up to 15 minutes after its session is revoked.
- If the reply to a refresh is lost, the user has to sign in again. A server that forgave the second use would forgive a thief as well.
- After such a loss, a session without a device can stay in the list for up to 30 days.
- An app that sends two refreshes at once signs its user out. The server cannot tell it from a thief.
- Trading depends on email delivery, so a working email service is needed before anyone else uses the app.
- A session in regular use has no fixed end. A stolen one could therefore last until it is noticed; reuse detection, the session list, per-device revocation and password reset are the safeguards.
- A six-digit code is easy to guess without limits, so the attempt and sending limits must be correct under parallel requests.
- Whoever can read the emails of a user can take over the account. The user notices it only because their devices are signed out (OQ-110).

## Alternatives considered
- **HS256:** simpler, but any verifier could also issue tokens. Not chosen.
- **A fixed 30 days from login:** an earlier reading of the requirement. It limits a stolen session, but signs out active users every month. Not chosen by the owner.
- **A link instead of a code in the email:** needs a web page or deep link. Not chosen.
- **Server-side sessions only, no JWT:** immediate revocation at the cost of a lookup per request. Not chosen.
- **A third-party identity service:** less code, but a new dependency that would process personal data. Not proposed.
