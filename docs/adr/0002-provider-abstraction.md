# ADR-0002: Provider abstraction through five ports

| | |
|---|---|
| **Status** | Accepted (ports, rules and the port details in items 13 and 14 confirmed by the project owner). Details that belong to an open question keep the status given in [OPEN_QUESTIONS](../OPEN_QUESTIONS.md). |
| **Date** | 2026-12-18; replacement guarantees and source separation clarified 2026-12-23; quote source, `none` pairs and account capabilities amended 2026-12-24; port details amended, and approval of providers added, 2026-12-25 |
| **Related** | [ARCHITECTURE §5–§7](../ARCHITECTURE.md#5-provider-ports) · [COMPLIANCE_AND_DATA §4](../COMPLIANCE_AND_DATA.md#4-market-data-licensing-and-redistribution) · [ADR-0001](0001-hexagonal-architecture.md) |

## Context
Bullion starts with simulated data and paper execution, because real NSE/BSE data is restricted, licensed and subject to SEBI rules on sharing price data. Licensed providers may be introduced later, each with its own symbols, identifiers, payloads, error semantics, capabilities and rate limits. The frontend, domain logic, portfolio calculations and public API/WebSocket contracts must not change when that happens.

## Decision
1. Define five provider ports in the application layer:
   `InstrumentProvider`, `HistoricalDataProvider`, `LiveMarketDataProvider`, `ExecutionProvider`, `AccountProvider`.
2. Initial adapters: `local`, `synthetic`, `simulated`, `paper`, `virtual`. They are selected by `*_PROVIDER` environment variables at startup and injected as trait objects.
3. Ports speak only canonical domain models (Quote, Depth, Candle, Fill, Holding, …) keyed by internal UUIDs. Adapters normalise vendor symbols, IDs, timestamps, errors and payloads. The canonical models live in the `domain` crate, so that `simulator`, which may depend only on `domain`, can produce them.
4. Vendor identifiers live in `provider_instrument_mappings`, never as primary identity.
5. Each of the five ports, `AccountProvider` included, exposes `capabilities()`; startup validates combinations, and runtime degrades explicitly. Capabilities describe what works now: a stub reports itself unavailable and returns `Unsupported` (OQ-092).
6. All market data carries provenance (`source_type`, `is_simulated`, `provider`, `as_of`, `freshness`, `delay_seconds`).
7. `paper` execution depends explicitly on a canonical quote. `OrderService` obtains it from `QuoteSource` (the hub's latest-quote cache) and passes that exact quote in `ExecutionContext`. The execution adapter has no quote source of its own, so an order can never be checked against one quote and priced from another. (Amended 2026-12-24: the adapter was previously constructed with a `QuoteSource`.)
8. `synthetic` and `simulated` share one simulator core and state, for continuity.
9. All five interfaces are **independently replaceable** in code: no adapter depends on which others are configured. The guarantee for swapping in *external vendors* covers the three **market-data ports** only. `paper` execution and the `virtual` account are **Bullion-owned**, do not depend on which market-data provider is configured, and use Bullion as the source of truth for the paper ledger.
10. A future real-brokerage integration is a **separate bounded context** with its own sources of truth. It is not a drop-in `ExecutionProvider` or `AccountProvider` adapter and cannot be enabled by configuration.
11. Real and simulated market data are **never mixed** (OQ-075). One central data-mode policy, not the adapters, checks each configured market-data adapter against the deployment's mode and refuses incompatible combinations at startup. There is no override. Simulated is the default. A provider may be set to `none` in `REAL` mode, which switches its feature off visibly, so real sources can be introduced one at a time; setting both to `none` is refused ([ARCHITECTURE §7.5](../ARCHITECTURE.md#75-data-mode-policy)).
12. Each port has a shared contract-test suite that every adapter must pass.
13. Port details approved by the owner on 2026-12-25:
    - `ExecutionProvider` returns exactly one `Fill`. Its errors distinguish `NotExecuted` from `OutcomeUnknown`.
    - `LiveMarketDataProvider` has no `unsubscribe`; dropping the stream ends the subscription.
    - `AccountProvider.check_order` replaces `check_and_reserve`, because nothing is reserved. `get_balances` and `get_holdings` take the account ID as well as the portfolio ID.
    - `AccountProvider` is one port made of three narrower traits, so that a service receives only the part it needs (OQ-095, [ADR-0008](0008-unit-of-work-and-account-lock.md)).
    - A candle series holds either prices in paise or index points, as two separate variants.
14. Approval of providers, approved by the owner on 2026-12-25 with the M5 plan:
    - The composition root makes the configured adapters and hands them to `ApprovedProviders::approve`, which applies the data-mode policy. No other constructor exists, and the contents are private. Services are built from approved providers only.
    - Making an adapter performs no I/O, so nothing connects before the policy has run.
    - Each provider setting accepts a fixed list of values in code. There is no registry of names, and the fakes of the tests are not in the list.
    - The interface layer receives services, never ports.

## Consequences
**Positive**
- Replacing a market-data provider is a new adapter + configuration + mappings + contract tests.
- The compatibility rule lives in one place and is tested once, so adapters stay simple and independent.
- Provenance makes disclosure enforceable and testable.
- One external provider can implement several ports while sharing a client and credentials.

**Negative**
- The canonical model must be designed carefully up front; a vendor feature the canonical model cannot express needs a model extension (a reviewed change).
- Mapping maintenance per provider.
- Real history cannot run beside simulated live prices. Introducing one real source first means running without the other until it is available. Changing the mode needs a separate database.
- The guarantee covers code, not data rights: licensing and regulatory review are still needed for any real provider.
- The capability negotiation adds code paths that must be tested.

## Alternatives considered
- **A single `MarketDataProvider` port:** simpler, but forces every vendor to supply everything, and prevents using one licensed vendor for history and another for live data. Rejected.
- **Allowing real history with simulated live prices behind a flag:** proposed earlier and dropped. A chart that turns from real to simulated part-way is easy to misread. Rejected by the owner (OQ-075).
- **Requiring historical and live adapters to be replaced together:** an earlier wording. It prevents mixing, but couples providers that should be independent. Replaced by the central policy.
- **Exposing vendor payloads to the app ("pass-through"):** couples the app to vendors, leaks credentials or terms, and breaks the contract when changing vendor. Rejected.
- **Selecting providers at compile time (Cargo features or generics):** zero-cost dispatch, but prevents configuration-time swapping and complicates testing. Rejected; dynamic dispatch cost is negligible next to I/O.
