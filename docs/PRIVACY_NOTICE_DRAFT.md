# Privacy notice — DRAFT, not approved

> **This is a draft for development. It has not been legally reviewed or approved, and it is not suitable for a public release.** The legal review (OQ-042) is outstanding. Until it is done and the owner has approved a final text, nobody outside the development of Bullion may be asked to accept this notice.

| | |
|---|---|
| **Version** | `draft-4` |
| **Status** | Draft. Not legally reviewed, not approved, not for public release. |
| **Date** | 2027-01-02 |

The text below is what a new user accepts by sending `notice_version: "draft-4"` with the registration. Any change to it needs a new version, here and in `backend/crates/domain/src/identity.rs`.

## Text of the notice

**What Bullion is.** Bullion is an educational project for paper trading. It uses virtual money and simulated prices. It is not a stock exchange, a broker or an adviser, and no real money is involved.

**Who may use it.** You must be 18 or older. We ask you to declare this. We do not ask for your date of birth.

**What we store when you register**
- Your email address, to identify your account.
- A securely generated hash of your password, not the password in plain text. We use the hash to verify your password.
- The name you want to be shown, if you give one.
- That you declared to be 18 or older, which version of this notice you accepted, and when.
- When you registered, and the technical number of that request.
- Your virtual account: the portfolio, its virtual cash and your watchlists.

**What we store about codes sent by email.** You need a code to verify your email address, or to choose a new password if you forgot yours:
- A keyed hash of each code, not the code itself, with its purpose, when it was made for sending, and when it was used or replaced.
- When a wrong code was entered for your account, and for which purpose. We use these times to limit guessing and the number of emails.
- When you verified your address.
- A security record that you verified your address or replaced your password, with the technical number of the request.

**What we store about your devices.** For each time you sign in, on registration as well:
- When you signed in, and when the app last renewed its access.
- Hashes of the secret tokens of this session, including those already used, so that we can recognise a copied one.
- The name of the device, if the app or you give one. It is only shown to you in the list of your sessions.
- When and why the session ended: because you signed out, because you ended it from another device, because a copied token was used, or because your password was replaced with a code. We also keep a security record of this, with the technical number of the request.

**What we use for a short time.** To prevent abuse, the server counts the requests from an IP address and the wrong passwords entered for an email address, when signing in or deleting an account. It also counts, for up to 24 hours, how many emails and wrong codes for replacing a password one network caused for one user. For all of this it keeps fingerprints instead of the addresses, in memory only, and does not write them to the database or the logs.

**What we do not collect.** Phone number, PAN, Aadhaar, postal address, bank details, location, contacts and advertising identifiers.

**Who receives your data.** No third-party service currently receives it. This development version of Bullion runs on its developer's computer, where the developer's local server and database process and store the information described above.

**How long we keep it**
- Your account and everything that belongs to it: until you delete your account.
- Hashes of used tokens: for 30 days after they were used.
- Sessions: for 7 days after they expired. A session expires 30 days after the app last renewed its access. One that you ended earlier is kept just as long, so at most 37 days after its last use.
- Codes: for 7 days after they expired. Times of wrong codes: for 7 days.
- Security records: until you delete your account. They then stay without your identity, as described below. Once a session is removed, its records no longer say which session it was.

The server removes old records about once an hour while it is running. If it was switched off, they stay longer.

**How you can delete your account.** You must be signed in and enter your current password. The app has no screen for this yet, so for now it is a request to the server. If you cannot sign in, there is no way to do it yet.

The deletion happens at once and **cannot be undone**. It removes your email address, password hash, name, declaration and accepted notice, your virtual account with its portfolios, your watchlists, and all sessions, tokens, codes and times of wrong codes.

**What stays after a deletion**
- Your security records, but without your user number, the session and the number of the request. They only say what happened and when, for example that a user registered.
- One new record that an account was deleted, and when.
- The server's own log, if the developer keeps it. It has the technical number, kind and time of each request, but not who sent it. Its times can match those of a security record.
- Remains in the files of the database, until their space is used again. There are no backups.
- If the developer had codes written to files during development, those files with your email address, until somebody deletes them.

## Missing before this can become a final notice
- The legal review of the whole text, the declaration of age, the consent and the retention periods (OQ-042). ⚖ Review.
- Who is responsible, how to contact them, and how to complain.
- How to withdraw consent, and how to see, correct and export the data.
- A way to delete an account without being able to sign in (OQ-111).
- The hosting provider (OQ-083) and the email service (OQ-085), which will process this data.
- The periods for logs and backups, and how long security records without identity are kept.

What a final notice has to contain is collected in [COMPLIANCE_AND_DATA §8](COMPLIANCE_AND_DATA.md#8-personal-data-and-privacy).
