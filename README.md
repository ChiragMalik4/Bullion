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

**Phase 2: backend foundations, complete.** The owner approved it on 2026-12-26; Phase 3 has not started. The repository contains the project skeleton, tooling, CI and the backend foundations. There are no product features yet: the app shows one placeholder screen, and the backend answers `/health` and `/ready`, which reports that no provider works yet. See the [roadmap](docs/DEVELOPMENT_ROADMAP.md).

## Technology

The planned stack. SQLx and WebSockets are not used yet, and nothing connects to PostgreSQL.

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

Change the password in `.env` before starting the database for the first time. `.env` is ignored by Git.

### Run

```sh
# PostgreSQL, available on 127.0.0.1:5432
npm run db:up
npm run db:down           # stops it and keeps the data

# Backend, on http://127.0.0.1:8080. Try /health and /ready; Ctrl-C stops it.
cd backend
cargo run -p server

# Mobile app, from the repository root: scan the QR code with Expo Go, or press "a" for an emulator
npm run mobile
```

Nothing connects to the database yet; that starts in Phase 3.

### Backend settings

The server reads environment variables only; `.env` is for Docker Compose. None is needed for local development.

| Variable | Accepted | Default |
|---|---|---|
| `MARKET_DATA_MODE` | `simulated`; `real` is refused, because no real provider exists | `simulated` |
| `INSTRUMENT_PROVIDER` | `local` | `local` |
| `HISTORICAL_DATA_PROVIDER` | `synthetic`; `none` only in real mode | `synthetic` |
| `LIVE_MARKET_DATA_PROVIDER` | `simulated`; `none` only in real mode | `simulated` |
| `EXECUTION_PROVIDER` | `paper` | `paper` |
| `ACCOUNT_PROVIDER` | `virtual` | `virtual` |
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
npm run check:contracts                    # openapi.json and its types match the Rust code
npm run build:check --workspace mobile     # Android JavaScript bundle
npm audit --audit-level=high
cd mobile && npx expo install --check && npx --yes expo-doctor@1.21.9
```

From `backend/`:

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo clippy --workspace --locked -- -D warnings  # normal build, without test-support
cargo test --workspace --locked
cargo build --workspace --locked
```

After changing an endpoint or a response type, run `npm run contracts:generate` and commit the result.

CI also runs `cargo deny check` and a secret scan with gitleaks.

## Installing the app

There is no release yet. The app will be distributed as an APK, for example through GitHub Releases, with installation and update instructions ([Architecture §18](docs/ARCHITECTURE.md#18-environments-and-distribution)).

## Licence

[MIT](LICENSE). The licence covers Bullion's own code and documentation, not third-party market or reference data.
