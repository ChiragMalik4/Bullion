# ADR-0010: Security policy — passwords, tokens, codes, limits and keys

| | |
|---|---|
| **Status** | Accepted by the project owner on 2026-12-28 with the plan of M3 of Phase 3 (M3-1 to M3-11, OQ-100, OQ-101; [OPEN_QUESTIONS, section G](../OPEN_QUESTIONS.md#details-settled-with-the-plan-of-m3)). The building blocks exist since M3. M4 connects password hashing, tokens and the limits of registration and `/me`, M5 the login limits and refresh tokens. The email codes follow in M6. |
| **Date** | 2026-12-28; session lifetime and the address of the client added on 2026-12-29 with the plan of M4 (M4-3, M4-8); waiting logins on 2026-12-30 with the plan of M5 (M5-6, M5-11) |
| **Before a public release** | A review of [two known gaps](#two-gaps-to-review-before-a-public-release) is mandatory (OQ-105). |
| **Related** | [ADR-0006](0006-authentication-and-sessions.md) · [ARCHITECTURE §9, §14](../ARCHITECTURE.md#9-authentication-boundaries) · [API_SPECIFICATION §3.7, §5.2](../API_SPECIFICATION.md#37-rate-limits) · [DATABASE_DESIGN §4.1](../DATABASE_DESIGN.md#41-identity-module) |

## Context
ADR-0006 decides how users sign in: Argon2id, signed access tokens, rotating refresh tokens and six-digit codes. It leaves the numbers and the exact rules open. They have to be settled before any endpoint uses them, because a wrong detail, such as a counter that a new code resets, can undo the protection without being noticed.

## Decision
Every number is in one file, `backend/crates/domain/src/security/policy.rs`. A test repeats them, so a change is always a deliberate one in two places. A change needs the approval of the owner.

## Passwords

**Choosing one, in this order:**
1. Refuse more than 2,048 bytes.
2. Convert to Unicode normalisation form C (NFC), so that the same text is the same password on every keyboard.
3. Count Unicode code points, not bytes: **15 to 128**.
4. Refuse it if the whole password, ignoring case, is in the blocklist or is the user's own email address.
5. Hash the NFC text.

A password is never trimmed, cut or changed to lower case, and there are no rules about which characters it must contain. A login converts to NFC in the same way, but applies only the upper limits.

**Blocklist.** `blocklist.txt` holds 10,925 entries made by `npm run blocklist:generate` from Bullion's own words, phrases and patterns in `backend/scripts/blocklist-words.json`. The same words always give the same file; CI makes it again and compares it, and its checksum, with the committed one.

> **It is not protection against leaked passwords.** It catches what many people would think of. A private comparison of its draft with a public collection of leaked passwords found 12 of the 100 most common ones with at least 15 characters, and 46 of about 10,900. See [the gaps](#two-gaps-to-review-before-a-public-release).

No data from another collection is in the repository, because no right to redistribute it could be confirmed (SecLists, the list of Mark Burnett that it credits, zxcvbn, the UK NCSC list, Have I Been Pwned downloads). Such data may be added only with a clear right.

**Hashing.** Argon2id with 19 MiB, 2 passes, 1 lane, a random salt of 16 bytes and a result of 32 bytes.
- At most **4** hashes run at once, away from the threads that serve requests. At most **16** wait, first come, first served, for up to **2 seconds**. Otherwise the answer is `Busy`: nothing was compared, so it never counts as a failed login. The API answers `503 SERVICE_UNAVAILABLE`.
- A request cancelled while waiting frees its place. One cancelled while hashing keeps its slot until the hash is finished, so cancelling cannot raise the limit.
- For an unknown email address, a dummy hash is checked with the same settings and the same queue. It is made at startup.
- If the settings are raised later, older hashes stay valid, but their timing differs. **Nothing renews them yet:** the server has no right to change a hash. That can come with M6 at the earliest (M5-11).

## Access tokens
A JWT in the compact form of RFC 7515, signed with Ed25519 (RFC 8037). **Signed, not encrypted:** anyone who holds a token can read it, so it contains only IDs and times.

- **Header, exactly:** `alg` = `Ed25519`, `kid`, `typ` = `bullion-access+jwt`.
- **Claims, exactly:** `iss` = `bullion`, `aud` = `bullion-api`, `sub` (user), `sid` (session), `jti` (token), `iat` and `exp` in whole seconds, 900 apart.
- `alg` is `Ed25519` and not `EdDSA`, because RFC 9864 deprecates the older name, which does not say which curve is meant. A token with `EdDSA` is refused.

**Checks, in this order.** The app learns only "expired" or "not valid":
1. At most 1,024 bytes.
2. Exactly three parts in strict base64url.
3. A header without unknown or repeated fields, so `crit`, `jwk` and `jku` are refused.
4. `alg` and `typ` equal the fixed values. They never select anything.
5. `kid` is one of the keys in the settings. Nothing is downloaded.
6. The signature, strictly. No claim is read before.
7. All claims, without unknown or repeated ones.
8. Refused from the exact second of `exp`. An `iat` more than 60 seconds ahead is refused.

## Sessions and refresh tokens
- A session lasts **30 days** from the login or the last refresh ([ADR-0006](0006-authentication-and-sessions.md), P3-D11). The number is in `policy.rs` since M4.
- A refresh token is 32 random bytes from the operating system, written as 43 characters of base64url. Only the SHA-256 of these 43 characters is stored. It needs no salt, because 256 random bits cannot be guessed.
- A used token is kept, so that it is recognised when it arrives again. Nothing deletes sessions or tokens before M7.

## Email codes
- Six digits, all 1,000,000 equally likely, from the random generator of the operating system.
- One active code for each user and purpose. A new one cancels the one before. Valid for **10 minutes**, once.
- **Wrong attempts belong to the user and the purpose, not to the code:** at most **5 in any 15 minutes and 20 in any 24 hours**. A new code resets neither. Attempts while no code can be right are not counted.
- Only an HMAC-SHA-256 over a version label, the purpose, the user ID and the code is stored. **The comparison must take constant time:** the library's own check does it, and the type of a hash has no `==`.
- A wrong, expired, used or replaced code, another user or purpose, no code and too many attempts all give `CODE_INVALID_OR_EXPIRED`. Without a code, the same work is done for nothing.
- Emails to one address: 1 in 60 seconds, 3 in an hour, 10 in 24 hours.
- A password reset uses the same kind of code with its own purpose.

**How likely is a lucky guess?** 20 guesses among 1,000,000 values: at most 1 in 50,000 for each user and purpose in 24 hours. This assumes uniform and independent codes, no access to the emails or the database, and atomic counting. One account attacked every day for a year reaches about 0.7 %. For 1,000 accounts attacked on one day, the chance that at least one is guessed is about 2 %.

> **For the plan of M6.** Anyone who knows an email address could use up these attempts and so **block the password reset** of that user, though not the login. The plan must deal with this. It must also store attempts and emails in PostgreSQL and change them atomically, because the rules of `domain` only decide.

## Rate limits and failed logins

| Limit | Value |
|---|---|
| Requests to authentication endpoints, for each IP | 10 in a minute |
| Other requests, for each user | 300 in a minute |
| Failed logins with the same email **and** IP | 5 in 15 minutes, then only this pair is refused |
| Failed logins from one IP | 30 in 15 minutes, then this IP is refused |
| Failed logins with one email from anywhere | 10, 20 or 40 in 15 minutes **delay** the answer by 1, 2 or 4 seconds. Never refused. |

- **Sliding windows:** at most N in *any* period of that length. A refused request uses nothing up.
- IPv6 addresses count as /64 networks, in tables separate from IPv4.
- An attempt counts as failed from its start, and is taken back after a success or `Busy`. A burst of parallel guesses therefore cannot slip through.
- Known and unknown email addresses are treated the same.
- **The delay comes before the password is checked,** and is the same for an unknown address. No database connection is held meanwhile.
- **At most 100 logins wait at once (Confirmed 2026-12-30, M5-6).** Beyond that, a login skips only the delay. The limit of requests, both limits on failed logins and the limits of Argon2 still apply to it.
- **Failed logins are not stored in the audit log (M5-10).** The request log shows that one failed, without email, password, device label or address.
- The limit for placing orders stays Proposed and is decided in Phase 7.

**When the memory is full, nothing that still counts is removed.** A table holds 50,000 IPs or emails, or 10,000 users. All further keys together share 10 times the limit of one, and an email address that does not fit gets the longest delay. The whole limiter may use at most **256 MiB**. The compiler checks this for all tables full; a separate measurement showed 114 MiB.

> **Accepted trade-off: security over availability.** An attacker with very many addresses can fill a table. Existing restrictions then still hold, but a genuine new visitor may be refused for up to one period.

**One server only.** The counts are in the memory of the process: a restart forgets them, and several servers would each count for themselves. Bullion must run as one instance until the counts are shared ([ARCHITECTURE §15](../ARCHITECTURE.md#15-optional-infrastructure-when-it-is-justified)).

**Remaining risks.** Someone who shares the victim's IP address, which is common on mobile networks, can trigger the first two login limits. An attacker with many IPs is slowed only by the limit of each IP, the length of the password and Argon2id.

### The address of the client
**Bullion trusts no proxy (Confirmed 2026-12-29, M4-3).** It uses the address of the TCP connection. `X-Forwarded-For`, `Forwarded`, `X-Real-IP` and similar headers have no effect on any decision, because every client can send them.
- **Behind a proxy, all users would share one limit.** That is too strict, but cannot be bypassed.
- The server then warns, at most once a minute and without an address.
- Which proxy is trusted, and how, must be decided **before the server is hosted** (OQ-106).

## Registration reveals known addresses
A new address gets `201`, a known one `409` (M4-1). This is a deliberate choice for clarity, and **must be reviewed before any public release (OQ-107)**. These only limit it:
- `400`, `422` and `429` are decided before the database is asked, so they are the same for every address.
- Both `201` and `409` cost one password hash first. Equal timing is not claimed.
- One IP can test 10 addresses a minute, and testing an unknown one creates a user.
- No log line contains the address.

## Two gaps to review before a public release
Bullion claims no conformance with NIST SP 800-63B-4 for these two subjects. **The review of both is mandatory before any public release (OQ-105).**

1. **Failed logins never disable an account: a deliberate exception.** Section 3.2.2 of the standard limits consecutive failed attempts on one account to at most 100 and then requires the authenticator to be disabled. Bullion does not do this, because anyone who knows an email address could then lock out its owner. Remaining risk: guessing from many addresses continues, slowly.
2. **Known leaked passwords are not blocked.** The standard expects it, and the blocklist catches only a small part of them. Until then, the minimum of 15 characters, Argon2id and the login limits are the main protection. The best option is probably an online check with Have I Been Pwned. It would be a new external service and needs its own approval.

## Keys

| Setting | Content |
|---|---|
| `ACCESS_TOKEN_SIGNING_KEY` | 32 random bytes in base64url without padding: the private Ed25519 key |
| `ACCESS_TOKEN_EXTRA_PUBLIC_KEYS` | Only during a rotation: `<public key>@<end>`, separated by commas. The end is an RFC 3339 time, at most 24 hours ahead. |
| `EMAIL_CODE_HMAC_KEY` | 32 random bytes in base64url without padding, different from the signing key |

- **Missing:** the server requires the signing key since M4. The code key may be missing until M6 uses it.
- **Empty, malformed, published in a standard, or both the same:** the server refuses to start. No message contains the value.
- `kid` is the fingerprint of the public key (RFC 7638), so nobody has to choose one.

**In production,** keys come from the secret store of the platform. They are never committed, built in or made by `auth:keys`.

- **Rotation:** set the new signing key and list the old **public** key, with an end 15 minutes to 24 hours ahead. After that time the server refuses it by itself, without a restart. No command prints the public key of a signing key yet; the production set-up needs one.
- **A leaked signing key:** replace it and do **not** list the old one. Its tokens stop working at the restart, and the apps get new ones with their refresh tokens.
- **The code key:** replacing it cancels the codes that are still valid.

### `npm run auth:keys`, for local development only
Adds the missing keys to `.env`. It first warns: *Close every editor that has .env open. Unsaved or simultaneous edits can be lost.* Then it:
1. refuses unless Git ignores `.env` and both extra files, and tracks none of them;
2. cleans up after an interrupted run, but only if `.env` still begins with everything in the backup; otherwise it stops and changes nothing;
3. reads `.env` and leaves every existing name alone, also an empty one;
4. copies `.env` to `.env.auth-keys.backup`, flushes it to disk and compares it;
5. writes the complete new content to `.env.auth-keys.tmp`, flushes it and compares it;
6. checks that `.env` has not changed since step 3;
7. replaces `.env` by renaming; if that is refused, `.env` stays as it was;
8. reads `.env` again and compares every byte;
9. only then deletes the backup. If the comparison fails, the backup stays, and the message says how to restore it.

It never opens `.env` for writing and prints names, never values. All three files can be read by the current user and administrators only: mode `0600` on Linux and macOS, and on Windows an access list with the user, `SYSTEM` and the administrators. This is set on an empty file, before the first secret is in it. If it cannot be set, the command stops.

**Limits:** a power cut is not tested, and an edit saved in the instant between steps 6 and 7 can be lost. The warning is there for that reason.

## Development email (OQ-101)
The adapter `dev-file` writes each code to a new file in `dev-mail/`, which Git ignores. On Linux and macOS, only the current user can read it; on Windows, it has the permissions of the repository folder. Codes are never logged. Six safeguards keep it out of production:
1. It exists only with the Cargo feature `dev-email`, which is off by default.
2. The build script refuses the feature in every build that is not a debug build, also with debug assertions forced on.
3. A compile error in the module refuses it separately.
4. `check:crates` refuses it as a default feature or as part of a dependency.
5. The server accepts it only if it listens on this computer alone.
6. A server without it refuses `EMAIL_SENDER=dev-file`.

CI tests the real release programs with `npm run check:release`: the forbidden builds must fail, a marker text of the adapter must be absent (and present in a debug build with the feature), and the setting must be refused without creating the folder.

> **Deployment rule: deploy only release builds made by CI.** A debug build behind a proxy on the same machine could still pass safeguard 5.

## Email addresses
Checked in this order. The first failure ends it, and nothing is corrected:
1. Not empty, at most 254 bytes.
2. Visible ASCII only.
3. Exactly one `@`.
4. Before it: 1 to 64 letters, digits, dots and ``!#$%&'*+-/=?^_`{|}~``. No dot at an end, no two in a row, no quoted form.
5. Make a copy of the domain in lower case.
6. The copy has at least two labels of 1 to 63 letters, digits or hyphens, without a hyphen at an end. The last label is not a number. No IP address, no dot at the end.
7. The `idna` library decodes and checks every `xn--` label (UTS #46), and the domain must come back unchanged.
8. The **comparison value** is the part before `@` in lower case, `@`, and the copy.
9. The original is kept unchanged, for display and sending.

`Asha@Example.com` and `asha@example.com` are the same account. Dots and `+tags` stay significant. Domains in another script are accepted in their `xn--` form only, emoji domains included.

## Consequences
**Positive**
- The rules can be tested exactly, without HTTP, a database or waiting: clocks and random values are ports.
- A new code, a parallel burst or a full table does not weaken a limit.
- The release program contains no way to write codes to a file.

**Negative**
- Passwords of 15 characters are inconvenient on a phone; password managers help.
- 4 hashes at once limit how many logins one server can serve.
- The debug build optimises `argon2` and `blake2`, because the tests would otherwise be very slow.
- The two gaps above, one instance only, no hosting behind a proxy yet, and the risk marked for M6.
- One IP can create 10 accounts a minute, and nothing removes unverified ones. This needs a decision before a public release.

## Alternatives considered
- **The SecLists data as blocklist:** stronger, but without a confirmed right to redistribute it. Not chosen by the owner.
- **Locking an account after failed logins:** see the exception above.
- **Removing the oldest entries of a full limiter:** an attacker could make it forget the restrictions. Not chosen.
- **Counting wrong attempts for each code:** a new code would give five new guesses. Not chosen.
- **A setting that marks production, to refuse the development adapter:** a wrong value would defeat it. Not chosen (OQ-101).
