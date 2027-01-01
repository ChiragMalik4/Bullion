# Bullion

**An Android-first Indian stock-market tracking and paper-trading app, built as an engineering portfolio project.**

The goal is an app that covers 50 companies listed on NSE and BSE, with streaming quotes, five-level market depth, historical charts, watchlists, and paper trading with ₹10,00,000 of virtual capital, plus holdings and realised/unrealised P&L. **None of these features exists yet**; see [Status](#status).

Company and exchange listing reference information will come from verified real-world reference data, subject to applicable access and usage terms. All stock prices, historical price series, charts, market depth and trading activity will be simulated in the initial release, and simulated data will always be clearly labelled.

Market-data sources sit behind provider ports, so licensed providers can later replace the simulated ones without rewriting the app, the domain logic or the API contracts.

> Bullion is not a stock exchange, broker or investment adviser. It handles no real money, and its simulated prices do not reflect actual trading in any company.

## What "replaceable" means here

- **Market data (instruments, history, live prices):** each source can be replaced independently with a new adapter, configuration, identifier mappings and tests. A central policy refuses to run real and simulated prices side by side. Using real data also needs the right licence and a regulatory review; the architecture does not provide either.
- **Paper execution and virtual accounts:** Bullion's own components. They work the same whichever market-data source is used.
- **Real brokerage:** not supported and not a configuration switch. It would be a separate system with its own sources of truth, security and legal requirements.

Details: [Architecture §7.4](docs/ARCHITECTURE.md#74-what-can-be-replaced-and-what-cannot).

## Status

**Phase 2: backend foundations, complete.** The owner approved it on 2026-12-26. **Phase 3: database and authentication, in progress.** Its first six milestones, the database foundation, accounts on PostgreSQL, the security building blocks, registration, login and sessions, and email codes and password reset, are merged. The seventh, account deletion and clean-up, is implemented; its final verification and the owner's approval are outstanding. The repository contains the project skeleton, tooling, CI, the backend foundations and the connection to PostgreSQL. The app still shows one placeholder screen. The backend can register a user, who then exists with a virtual account of ₹10,00,000, sign them in on several devices, and show and end their sessions. It can verify an email address and replace a forgotten password with a code, but no email service is connected yet: only a development build can write the codes to a local file. A user can delete their account with everything in it, and the server removes old sessions, tokens and codes by itself. See the [roadmap](docs/DEVELOPMENT_ROADMAP.md).

## Technology

The planned stack. WebSockets are not used yet.

| Area | Stack |
|---|---|
| Mobile | React Native · Expo · TypeScript · Expo Router |
| Backend | Rust · Axum · Tokio · SQLx · Serde |
| Data | PostgreSQL |
| Streaming | WebSockets |
| Tooling | npm Workspaces · Cargo · Docker · GitHub Actions |
| Architecture | Hexagonal (ports and adapters) · modular monolith · monorepo |

## Architecture at a glance

The planned system. The ports exist; the adapters are placeholders until their phase.

```mermaid
flowchart LR
    app[Mobile app] -- REST + WebSocket --> api[Bullion backend]
    api --> svc[Application services]
    svc --> ports{{Provider ports}}
    ports --> a1[local instruments]
    ports --> a2[synthetic history]
    ports --> a3[simulated live feed]
    ports --> a4[paper execution]
    ports --> a5[virtual account]
    svc --> repos{{Repository ports}}
    repos --> db[(PostgreSQL)]
```

## Repository layout

```text
backend/            Rust workspace: domain, application, simulator, infrastructure, api, server
mobile/             React Native + Expo app
contracts/          OpenAPI document and TypeScript types, generated from the Rust code
docker/             local infrastructure
.github/workflows/  CI
docs/               documentation
```

Details: [Architecture §16](docs/ARCHITECTURE.md#16-repository-layout-confirmed-oq-060).

## Documentation

| Document | Contents |
|---|---|
| [Project brief](docs/PROJECT_BRIEF.md) | Vision, scope, MVP boundaries |
| [Requirements](docs/REQUIREMENTS.md) | Functional and non-functional requirements |
| [Architecture](docs/ARCHITECTURE.md) | Layers, ports and adapters, WebSockets, concurrency, security, testing |
| [Database design](docs/DATABASE_DESIGN.md) | PostgreSQL schema, integer-paise amounts, constraints |
| [API specification](docs/API_SPECIFICATION.md) | REST and WebSocket contracts |
| [Market simulation](docs/MARKET_SIMULATION.md) | Simulator design and reproducibility |
| [Compliance and data](docs/COMPLIANCE_AND_DATA.md) | Disclosures, licensing, privacy (DPDP), secrets |
| [Privacy notice](docs/PRIVACY_NOTICE_DRAFT.md) | **Draft**, not legally reviewed and not for a public release |
| [Roadmap](docs/DEVELOPMENT_ROADMAP.md) | Phases and completion criteria |
| [Open questions](docs/OPEN_QUESTIONS.md) | Decision register |
| [ADRs](docs/adr/) | Architecture decision records |
| [CONTRIBUTING.md](CONTRIBUTING.md) | Branch and commit conventions |
| [CLAUDE.md](CLAUDE.md) | Instructions for AI-assisted development sessions |

## Development

### What you need

| Tool | Version | Used for |
|---|---|---|
| [Node.js](https://nodejs.org/) | 26 (see `.nvmrc`), with npm | Mobile app and repository scripts |
| [Rust](https://rustup.rs/) through `rustup` | Installed automatically from `backend/rust-toolchain.toml` | Backend. On Windows, also the Visual Studio C++ Build Tools. |
| [Docker](https://docs.docker.com/get-started/get-docker/) with Compose | A current version | Local PostgreSQL |
| An Android phone with [Expo Go](https://expo.dev/go), or an Android emulator | Expo SDK 58 | Running the app |

### Set up

```sh
npm ci
cp .env.example .env      # PowerShell: Copy-Item .env.example .env
```

Change the three passwords in `.env` before starting the database for the first time. `.env` is ignored by Git. If yours is older than Phase 3, add `DATABASE_PASSWORD` and `MIGRATION_DATABASE_PASSWORD` from `.env.example`; an existing database can stay.

Add the keys for access tokens and email codes. The backend does not start without both. Close every editor that has `.env` open first. The command changes nothing that is already there and lets only you and the administrators read `.env`:

```sh
npm run auth:keys
```

Then create the database roles and the tables. Run the last command again whenever a migration was added. After updating an older set-up, run `npm run auth:keys` and `npm run db:migrate` once. Stop the server before you migrate:

```sh
npm run db:up
npm run db:roles          # also after changing one of their passwords
npm run db:migrate
```

### Run

```sh
# PostgreSQL, available on 127.0.0.1:5432
npm run db:up
npm run db:down           # stops it and keeps the data

# Backend, on http://127.0.0.1:8080. Try /health and /ready; Ctrl-C stops it.
npm run backend

# Mobile app: scan the QR code with Expo Go, or press "a" for an emulator
npm run mobile
```

The backend starts only with a running database that has exactly its own migrations, and with both keys.

> **A running backend removes old records for good,** one minute after it starts and then about every hour: used tokens after 30 days; sessions, codes and wrong attempts 7 days after they expired or were made. There are no backups.

Register a user (Bash). Use an invented address and password:

```sh
curl http://127.0.0.1:8080/api/v1/auth/register -H 'Content-Type: application/json' -d '{
  "email": "asha@example.com", "password": "an invented long password",
  "adult_declaration": true, "notice_version": "draft-4" }'
curl http://127.0.0.1:8080/api/v1/me -H 'Authorization: Bearer <access_token from above>'

# Sign in on another device, then list both sessions
curl http://127.0.0.1:8080/api/v1/auth/login -H 'Content-Type: application/json' -d '{
  "email": "asha@example.com", "password": "an invented long password",
  "device_label": "Tablet" }'
curl http://127.0.0.1:8080/api/v1/auth/sessions -H 'Authorization: Bearer <access_token from above>'
```

Delete a user. **This cannot be undone.** It removes the user and everything that belongs to them, after checking the current password:

```sh
curl -X DELETE http://127.0.0.1:8080/api/v1/me -H 'Authorization: Bearer <access_token from above>' \
  -H 'Content-Type: application/json' -d '{ "password": "an invented long password" }'
```

**Codes by email.** Without an email service, a request for a code gets `503 EMAIL_UNAVAILABLE`. For development, a special build writes the emails to files in `dev-mail/`, which Git ignores. Set `EMAIL_SENDER=dev-file` in `.env`, then:

```sh
npm run backend -- --features dev-email

# Forgotten password: ask for a code, read it in dev-mail/, then replace the password
curl http://127.0.0.1:8080/api/v1/auth/password/forgot -H 'Content-Type: application/json' -d '{
  "email": "asha@example.com" }'
curl http://127.0.0.1:8080/api/v1/auth/password/reset -H 'Content-Type: application/json' -d '{
  "email": "asha@example.com", "code": "<code>", "new_password": "another long password" }'
```

Set it back to `none` for a normal build, which refuses `dev-file`.

**Keep the backend on `127.0.0.1`.** There is no TLS yet, so on any other address passwords and tokens would cross the network unencrypted. A phone connected by USB reaches the backend with `adb reverse tcp:8080 tcp:8080`. Do not put the backend behind a proxy yet: all users would share one rate limit ([ADR-0010](docs/adr/0010-security-policy.md#the-address-of-the-client)).

### Backend settings

The server reads environment variables only. `npm run backend` passes on those it needs from `.env`; with `cargo run -p server`, set `DATABASE_PASSWORD`, `ACCESS_TOKEN_SIGNING_KEY` and `EMAIL_CODE_HMAC_KEY` yourself. Everything else has a default. If you change `POSTGRES_PORT` or `POSTGRES_DB`, the npm scripts follow.

| Variable | Accepted | Default |
|---|---|---|
| `MARKET_DATA_MODE` | `simulated`; `real` is refused, because no real provider exists | `simulated` |
| `INSTRUMENT_PROVIDER` | `local` | `local` |
| `HISTORICAL_DATA_PROVIDER` | `synthetic`; `none` only in real mode | `synthetic` |
| `LIVE_MARKET_DATA_PROVIDER` | `simulated`; `none` only in real mode | `simulated` |
| `EXECUTION_PROVIDER` | `paper` | `paper` |
| `ACCOUNT_PROVIDER` | `virtual` | `virtual` |
| `DATABASE_PORT` | Port of PostgreSQL on 127.0.0.1; no other address is supported | `5432` |
| `DATABASE_NAME` | Letters, digits, `_` and `-` | `bullion` |
| `DATABASE_PASSWORD` | Password of the role `bullion_app` | None, required |
| `ACCESS_TOKEN_SIGNING_KEY` | A key made by `npm run auth:keys` for local development | None, required |
| `EMAIL_CODE_HMAC_KEY` | Another key, made by the same command | None, required |
| `ACCESS_TOKEN_EXTRA_PUBLIC_KEYS` | Only while a key is replaced ([ADR-0010](docs/adr/0010-security-policy.md#keys)) | None |
| `EMAIL_SENDER` | `none`; `dev-file` only in a debug build with the feature `dev-email` | `none` |
| `HTTP_BIND_ADDR` | IP address and port | `127.0.0.1:8080` |
| `LOG_LEVEL` | `error`, `warn`, `info`, `debug`, `trace` | `info` |
| `LOG_FORMAT` | `text`, `json` | `text` |

An empty or unknown value, or an address that is in use, stops the start with exit code 1. Details are in [Architecture §7](docs/ARCHITECTURE.md#7-provider-selection-and-dependency-injection).

### Checks

CI runs these on every pull request. From the repository root:

```sh
npm run format:check
npm run lint
npm run typecheck
npm run test
npm run check:crates                       # crate dependency rules
npm run check:ownership                    # transaction ownership; no ports in the api crate
npm run check:scripts                      # scripts for the database, the keys and the blocklist
npm run check:contracts                    # openapi.json and its types match the Rust code
npm run build:check --workspace mobile     # Android JavaScript bundle
npm audit --audit-level=high
cd mobile && npx expo install --check && npx --yes expo-doctor@1.21.9
```

With PostgreSQL running and the roles created. The tests use databases of their own, never `bullion`:

```sh
npm run db:test
npm run db:test:email                      # the way of a code, with the development email adapter
npm run db:roles:test                      # how passwords are handled
npm run db:prepare -- --check              # query metadata; needs sqlx-cli, see below
```

From `backend/`, without a database:

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo clippy --workspace --locked -- -D warnings  # normal build, without test-support
cargo test --workspace --locked
cargo build --workspace --locked
```

The development email adapter is in no normal build, so it has checks of its own. The second builds the release programs, which takes several minutes the first time:

```sh
cd backend && cargo test --package infrastructure --package server --features dev-email --locked
npm run check:release                      # from the repository root
```

After changing an endpoint or a response type, run `npm run contracts:generate` and commit the result.

After changing the words of the password blocklist, run `npm run blocklist:generate` and commit both files that it writes.

After changing a query or a migration, run `npm run db:prepare` and commit `backend/.sqlx/`. It needs a tool once: `cargo install sqlx-cli --version =0.9.1 --locked --no-default-features --features postgres`.

CI also runs `cargo deny check` and a secret scan with gitleaks.

## Installing the app

There is no release yet. The app will be distributed as an APK, for example through GitHub Releases, with installation and update instructions ([Architecture §18](docs/ARCHITECTURE.md#18-environments-and-distribution)).

## Licence

[MIT](LICENSE). The licence covers Bullion's own code and documentation, not third-party market or reference data.
