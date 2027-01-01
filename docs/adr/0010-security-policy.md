# ADR-0010: Security policy — passwords, tokens, codes, limits and keys

| | |
|---|---|
| **Status** | Accepted by the project owner on 2026-12-28 with the plan of M3 of Phase 3 (M3-1 to M3-11, OQ-100, OQ-101; [OPEN_QUESTIONS, section G](../OPEN_QUESTIONS.md#details-settled-with-the-plan-of-m3)). The building blocks exist since M3. M4 connects password hashing, tokens and the limits of registration and `/me`, M5 the login limits and refresh tokens, M6 the email codes, M7 the deletion of a user and the [removal of old records](#removing-old-records). |
| **Date** | 2026-12-28; session lifetime and the address of the client added on 2026-12-29 with the plan of M4 (M4-3, M4-8); waiting logins on 2026-12-30 with the plan of M5 (M5-6, M5-11); [storage of codes](#storing-codes-and-attempts), the [limit of one network](#blocking-the-reset-of-another-user), [emails in the background](#emails-in-the-background) and the required code key on 2026-12-30 with the plan of M6 (M6-1 to M6-15); shared counters of login and deletion, the [removal of old records](#removing-old-records), and what the limits of emails do not cover on 2026-12-31 with the plan of M7 (M7-3, M7-8 to M7-11) |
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
- If the settings are raised later, older hashes stay valid, but their timing differs. **A login does not renew them (Confirmed 2026-12-30, M6-3, settles M5-11).** The settings never changed, so there is nothing to renew. Since M6 the server may change a hash, but only a password reset does. A renewal belongs to the first change of the settings.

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
- A used token is kept, so that it is recognised when it arrives again. After 30 days it is [removed](#removing-old-records); if it arrives later, it is unknown and refused.

### Removing old records
**Confirmed 2026-12-31 (M7-8, M7-10, M7-11, M7-D4, M7-D6).** The running server removes, in this order:

| | Records | Removed |
|---|---|---|
| 1 | Used refresh tokens | 30 days after their use |
| 2 | Sessions | 7 days after they expired, once no used token is left. Ending a session early does not change this, so it stays at most 37 days after its last use. |
| 3 | Email codes | 7 days after they expired, used or not |
| 4 | Wrong attempts | 7 days after they were made |

- **Schedule:** the first run one minute after the start, each later one an hour after the end of the one before. A run removes at most 100 batches of 500 records of each kind, each batch in its own short transaction. No setting changes this.
- **PostgreSQL's clock alone decides what is old** ([ADR-0009](0009-postgresql-startup-migrations-and-roles.md#functions)). Everything that still counts for a limit is much younger.
- **A failed batch ends only its kind** and is never repeated in the same run, also if its outcome is unknown. The next run asks again what is old.
- **It disturbs nobody:** it skips locked rows, never changes `/ready`, and ends at the first request to stop.
- **Log:** one line for each run with numbers and the names of kinds, without any ID. No audit entry.
- **Not removed:** accounts that were never verified (OQ-108), and entries of the audit log (OQ-042).

## Email codes
- Six digits, all 1,000,000 equally likely, from the random generator of the operating system.
- One active code for each user and purpose. A new one cancels the one before. Valid for **10 minutes**, once.
- **Wrong attempts belong to the user and the purpose, not to the code:** at most **5 in any 15 minutes and 20 in any 24 hours**. A new code resets neither. Attempts while no code can be right are not counted.
- Only an HMAC-SHA-256 over a version label, the purpose, the user ID and the code is stored. **The comparison must take constant time:** the library's own check does it, and the type of a hash has no `==`.
- A wrong, expired, used or replaced code, another user or purpose, no code and too many attempts all give `CODE_INVALID_OR_EXPIRED`. Without a code, the same work is done for nothing.
- Emails to one **user**: 1 in 60 seconds, 3 in an hour, 10 in 24 hours.
- A password reset uses the same kind of code with its own purpose.

**Since M7, no limit holds for an address (OQ-112).** PostgreSQL counts by user. Somebody can register an address, delete the account and register the address again. Each round sends one email and starts all counters again, those of wrong codes included. Only the 10 requests a minute from one network slow this down. Nobody is harmed today, because only a development build can send codes, and only into a local file. **This must be solved before a real email service is enabled, and before any public release.**

**How likely is a lucky guess?** 20 guesses among 1,000,000 values: at most 1 in 50,000 for each user and purpose in 24 hours, not for each address (OQ-112). This assumes uniform and independent codes, no access to the emails or the database, and atomic counting. One account attacked every day for a year reaches about 0.7 %. For 1,000 accounts attacked on one day, the chance that at least one is guessed is about 2 %.

### Storing codes and attempts
**As built in M6.** Codes, the times of emails and wrong attempts are in PostgreSQL, so a restart forgets none of them ([DATABASE_DESIGN §4.1](../DATABASE_DESIGN.md#41-identity-module)).
- **One lock for all codes of a user.** Every check and every new code first locks the row of the user, then reads the codes in a statement of its own, and only then reads the clock. Of any number of parallel guesses, at most 5 are compared.
- **A code is called wrong only after the attempt is stored.** If the commit fails, the answer is `503` for a right code and a wrong one alike. Otherwise somebody who can disturb the database would get guesses that never count.
- An attempt that is refused without a comparison stores nothing.
- Ending the old code and storing the new one is one transaction. If it is rolled back, the old code still works.
- The server may neither change nor delete an attempt, nor delete a code. It can only start the removal of old ones, whose conditions it cannot change, so it cannot lift a limit.
- **Verifying again gives the same success, whatever the code is (M6-10).** It does not ask whether the session is still live. For up to 15 minutes, the access token of an ended session can therefore use up attempts for verification, and emails.
- **A reset does not verify the address (M6-11).** The purposes stay separate.

### Blocking the reset of another user
**Confirmed 2026-12-30 (M6-1).** Whoever knows an address can ask for codes and enter wrong ones, and so use up what the user has. Nothing solves this completely within the rules above. One network therefore gets at most half of a day's allowance:

| | For the user | For one network and one user |
|---|---|---|
| Emails | The limits above, both purposes together | **5 reset emails in 24 hours** |
| Wrong codes | The limits above, for each purpose | **10 wrong reset codes in 24 hours** |
| Stored in | PostgreSQL | Memory of the server |
| Checked | Always | Always, unless its table is full |

- **Silent.** Beyond the limit of the network, no email is sent and no code is compared, not even the right one. The answers stay the same, so nobody learns that the user exists. What this limit refuses is not counted for the user.
- An event counts before the commit. It is taken back only if it is certain that nothing was stored.
- Each of four tables holds **20,000 pairs** of user and network: emails and wrong codes, for IPv4 and IPv6. Only existing users are recorded.
- **When a table is full, a new pair is neither recorded nor refused by this limit; the limits of the user still apply in full.** This is an exception to the shared allowance of the other tables: an attacker could otherwise stop the resets of everybody else.
- One network alone cannot fill a table, because it has at most 14,400 requests in 24 hours. For emails it takes at least 2 networks, for wrong codes at least 3, with thousands of accounts. It gains nothing: two networks can use up the allowance of one user directly.

> **What remains, to be reviewed before a public release (OQ-109).** One network can still block a reset for about 15 minutes twice a day with wrong codes, and for about an hour once a day with emails. Somebody with two networks, which is easy with IPv6, or with the user's own IP address can do more. The user can always sign in with the password if they know it.

### Emails in the background
**Confirmed 2026-12-30 (M6-6).** A slow email service must neither delay an answer nor reveal anything, and a client that leaves must not lose an email. The server therefore sends emails in tasks that do not end with their request.
- **At most 100 places,** for reservations, waiting tasks and running ones together. A place is reserved **before** the transaction. Without one, "send another code" and `forgot` answer `503`, and a registration succeeds without a code.
- **4 tasks at once** send an email or do the work of `forgot`. A commit never waits for one of them. Sending has **10 seconds**.
- **An email is started only after a confirmed commit,** and never repeated. There is no queue in the database, because it would have to store readable codes.
- **`forgot` answers before it looks the address up (M6-7).** What happens afterwards is only in the log.
- **Without an adapter, `forgot` and "send another code" answer `EMAIL_UNAVAILABLE` (M6-8),** before anybody is looked up, so it is the same for everyone. A registration stores no code.
- When the server stops, the tasks share the 8 seconds of the running requests. The rest is dropped.

**Who owns what.** The request owns the place, the open transaction and the prepared email. When all statements have succeeded, it hands all three to one task in one step and only waits for the result. The task commits, reports the result, and starts the email only if the commit was confirmed. The place is free again when its owner drops it, exactly once, also after a panic. `forgot` hands over before its answer, and its task does everything from the lookup on.

| Case | Stored | Email | Answer: another code, registration | Answer: `forgot` |
|---|---|---|---|---|
| 1. The client leaves before the handover | Nothing | Never | – | – |
| 2. A statement fails, or PostgreSQL refuses the commit | Nothing | Never | `503 SERVICE_UNAVAILABLE` | `202` |
| 3. Unknown outcome | The old code, or a new one that nobody knows | Never | `503 COMMIT_OUTCOME_UNKNOWN` | `202` |
| 4. Confirmed, and the client has left | The new code | Once | – | – |
| 5. Confirmed, the normal case | The new code | Once | `202`, or `201` | `202` |
| 6a. The request panics before the handover | Nothing | Never | `500` | `500` |
| 6b. The task panics before the commit | Nothing | Never | `503 COMMIT_OUTCOME_UNKNOWN` | `202` |
| 6c. The task panics during the commit | As in case 3 | Never | `503 COMMIT_OUTCOME_UNKNOWN` | `202` |
| 6d. The task panics after the commit, before its report | The new code | Never, it is lost | `503 COMMIT_OUTCOME_UNKNOWN` | `202` |
| 6e. The task panics after its report, before sending | The new code | Never, it is lost | `202`, or `201` | `202` |
| 6f. The task panics during sending | The new code | Perhaps, not repeated | `202`, or `201` | `202` |
| 7. The request panics after the handover | Whatever the task achieves | As the task achieves | `500` | `500` |

- For a registration, "nothing" means that no user exists.
- **A client cannot tell 6a from 7,** so a `500` does not prove that nothing was stored or sent.
- **A stored code can stay without its email:** if the delivery fails, the task panics or the server stops after the commit. Delivery is not guaranteed. The code before is void, the email counts, and the user can ask for another code within the limits.
- Nothing catches a panic to try again. The log shows where it happened, without its message.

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
- **Wrong passwords at the deletion of a user count as failed logins (Confirmed 2026-12-31, M7-3),** for the stored address of the signed-in user: the same counters, delay, waiting places and hasher. Failed logins from the user's own network can therefore postpone a deletion by up to 15 minutes.
- **The delay comes before the password is checked,** and is the same for an unknown address. No database connection is held meanwhile.
- **At most 100 logins wait at once (Confirmed 2026-12-30, M5-6).** Beyond that, a login skips only the delay. The limit of requests, both limits on failed logins and the limits of Argon2 still apply to it.
- **Failed logins are not stored in the audit log (M5-10).** The request log shows that one failed, without email, password, device label or address.
- The limit for placing orders stays Proposed and is decided in Phase 7.

**When the memory is full, nothing that still counts is removed.** A table holds 50,000 IPs or emails, or 10,000 users. All further keys together share 10 times the limit of one, and an email address that does not fit gets the longest delay. The tables for [resets](#blocking-the-reset-of-another-user) are an exception. The whole limiter may use at most **256 MiB**. The compiler checks this for all 12 tables full, with an upper bound of 208.1 MiB. Measured with all 12 full, they used 124 MiB.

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

- **Missing:** the server requires the signing key since M4 and the code key since M6, also with `EMAIL_SENDER=none` (Confirmed 2026-12-30, M6-13).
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

To use it: set `EMAIL_SENDER=dev-file` in `.env` and run `npm run backend -- --features dev-email`.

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
- The two gaps above, one instance only, no hosting behind a proxy yet, and what remains of [blocking a reset](#blocking-the-reset-of-another-user).
- One IP can create 10 accounts a minute, and nothing removes unverified ones (OQ-108). Each of them can send one email to the address of a stranger, which matters once a real email service is chosen (OQ-085). By deleting the account and registering again, more emails can go to the same address (OQ-112).
- A clock that is set back lets a code live longer by the same time.
- An email can be lost without anybody telling the user.

## Alternatives considered
- **The SecLists data as blocklist:** stronger, but without a confirmed right to redistribute it. Not chosen by the owner.
- **Locking an account after failed logins:** see the exception above.
- **Removing the oldest entries of a full limiter:** an attacker could make it forget the restrictions. Not chosen.
- **Counting wrong attempts for each code:** a new code would give five new guesses. Not chosen.
- **A long reset code without a limit on attempts, or a separate code for each request:** nobody could use up the attempts of another user, but codes would be hard to type, or allow more guesses. Not chosen (M6-1).
- **A queue of emails in the database:** no email would be lost, but readable codes would be stored. Not chosen.
- **A setting that marks production, to refuse the development adapter:** a wrong value would defeat it. Not chosen (OQ-101).
