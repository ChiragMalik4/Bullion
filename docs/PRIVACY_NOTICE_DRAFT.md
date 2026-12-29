# Privacy notice — DRAFT, not approved

> **This is a draft for development. It has not been legally reviewed or approved, and it is not suitable for a public release.** The legal review (OQ-042) is outstanding. Until it is done and the owner has approved a final text, nobody outside the development of Bullion may be asked to accept this notice.

| | |
|---|---|
| **Version** | `draft-1` |
| **Status** | Draft. Not legally reviewed, not approved, not for public release. |
| **Date** | 2026-12-29 |

The text below is what a new user accepts by sending `notice_version: "draft-1"` with the registration. Any change to it needs a new version, here and in `backend/crates/domain/src/identity.rs`.

## Text of the notice

**What Bullion is.** Bullion is an educational project for paper trading. It uses virtual money and simulated prices. It is not a stock exchange, a broker or an adviser, and no real money is involved.

**Who may use it.** You must be 18 or older. We ask you to declare this. We do not ask for your date of birth.

**What we store when you register**
- Your email address, to identify your account.
- A securely generated hash of your password, not the password in plain text. We use the hash to verify your password.
- The name you want to be shown, if you give one.
- That you declared to be 18 or older, which version of this notice you accepted, and when.
- When you registered, and the technical number of that request.
- The session on your device, with a hash of its secret token.
- Your virtual account: the portfolio, its virtual cash and your watchlists.

**What we use for a short time.** To prevent abuse, the server counts the requests from an IP address. It keeps this in memory only and does not write the address to the database or the logs.

**What we do not collect.** Phone number, PAN, Aadhaar, postal address, bank details, location, contacts and advertising identifiers.

**Who receives your data.** No third-party service currently receives it. This development version of Bullion runs on its developer's computer, where the developer's local server and database process and store the information described above.

**How long we keep it.** As long as your account exists. Deleting an account from the app is not possible yet.

## Missing before this can become a final notice
- The legal review of the whole text, the declaration of age, the consent and the retention periods (OQ-042). ⚖ Review.
- Who is responsible, how to contact them, and how to complain.
- How to withdraw consent, and how to see, correct, export and delete the data.
- The hosting provider (OQ-083) and the email service (OQ-085), which will process this data.
- The periods for logs and backups.

What a final notice has to contain is collected in [COMPLIANCE_AND_DATA §8](COMPLIANCE_AND_DATA.md#8-personal-data-and-privacy).
