# Bullion — Market Simulation

| | |
|---|---|
| **Status** | Phase 0 — approved by the owner on 2026-12-23. **Confirmed:** simulated data as the default, following official NSE/BSE holiday calendars (OQ-072), the Bullion 50 and Bullion 30 indices (OQ-005) the NSE-first primary listing (OQ-081), and floating point for internal state only (OQ-088). The simulator design and all parameters are **Proposed** (OQ-069 to OQ-071, OQ-073). |
| **Last updated** | 2026-12-23 |
| **Related** | [ARCHITECTURE §5.6](ARCHITECTURE.md#56-shared-simulation-state) · [DATABASE_DESIGN §4.6](DATABASE_DESIGN.md#46-market-data-module) · [COMPLIANCE_AND_DATA §2](COMPLIANCE_AND_DATA.md#2-data-categories) |

> **Every value produced by the simulator is synthetic.** It is not, and must never be presented as, real NSE or BSE market data. Simulated prices for real company names are not forecasts, estimates or reflections of those companies' actual trading.

---

## 1. Purpose and non-goals

**Purpose:** produce coherent, plausible and reproducible market activity for the 50-company universe on NSE and BSE: historical candles, live quotes, bid/ask, five-level depth, volume, index values and market sessions. It exercises the same pipeline a licensed feed would.

**Non-goals:** realistic price discovery, matching-engine fidelity, statistical calibration to real stocks, arbitrage modelling, auction mechanics, or any claim of resembling actual price behaviour of named companies.

## 2. Components

```mermaid
flowchart TB
    cfg[Simulation config<br/>seed · per-security params · sessions] --> core
    clock[MarketClock<br/>exchange hours · holidays · demo mode] --> core
    subgraph core[Simulator core — deterministic, no I/O]
        fv[Security fair-value process]
        lst[Listing processes<br/>NSE / BSE offsets + spread]
        book[Depth generator]
        vol[Volume model]
        idx[Index calculator]
        fv --> lst --> book
        lst --> vol
        lst --> idx
    end
    core -->|backfill| hist[History generator → candles table]
    core -->|step dt| live[Live engine → MarketEvent stream]
    live --> hub[MarketDataHub]
    hub --> agg[Live candle aggregator → candles table]
    live <-->|save and restore state| ckpt[(simulation_checkpoints)]
```

- The **simulator core** is a pure library: given a state, parameters, a random stream and a time step, it returns the next state and the events produced. It performs no I/O, never reads the wall clock and never sleeps. This is what makes it deterministic and testable.
- The **history generator** and the **live engine** are thin drivers over the same core. The `synthetic` HistoricalDataProvider adapter serves the generated candles; the `simulated` LiveMarketDataProvider adapter exposes the live engine's events ([ARCHITECTURE.md §5](ARCHITECTURE.md#5-provider-ports)).

## 3. Price generation

### 3.1 Two-level model
1. **Security fair value** `F(t)`: one latent process per security (ISIN), shared by its NSE and BSE listings. Two share classes of one company have separate processes, because they are separate securities.
2. **Listing price** `P_ex(t) = round_to_tick(F(t) × (1 + ε_ex(t)))`, where `ε_ex` is a small, mean-reverting listing-specific deviation (Proposed: an Ornstein–Uhlenbeck process with σ ≈ 0.02% and a half-life of a few seconds, clamped to ±0.1%).

Because both listings derive from one `F`, NSE and BSE prices stay within a few ticks of each other, as real dual-listed shares broadly do, without any arbitrage modelling.

### 3.2 Fair-value dynamics
A geometric random walk with varying volatility:

`F(t+Δt) = F(t) × exp((μ − σ_t²/2)·Δt + σ_t·√Δt·Z)`

`Z` is a standard normal shock (mean 0, variance 1), `σ_t` is the volatility in force for the step, and **`μ`, `σ_t` and `Δt` all use years** (§3.2.1).

| Parameter | Meaning | Proposed default |
|---|---|---|
| `initial_price` | Fair value at the start of generated history | Configured per security (arbitrary plausible values, not copied from real prices) |
| `μ` (drift) | Drift per year | 0–12% per security |
| `σ` (base volatility) | Volatility per √year | 15–45% by configured volatility tier |
| Volatility regime | σ multiplier switching between calm/normal/turbulent with low transition probabilities | ×0.7 / ×1.0 / ×1.8 |
| Intraday volatility profile | Higher near open and close (U-shape) | ×1.6 at open, ×1.0 midday, ×1.3 at close, then scaled so the mean of the squared multipliers over a session is 1. This keeps a session's total volatility at `σ`. |
| `ρ` (market correlation) | How closely the security follows a shared market shock (§3.2.2) | 0.3–0.8 per security; must satisfy 0 ≤ ρ ≤ 1 |
| Overnight gap | Close-to-open jump | N(0, σ_overnight), clamped to ±3%. None in demo mode, which has no overnight closure. |

#### 3.2.1 Time units

Drift and volatility are annual, so elapsed time must be converted to years before use. The conversion depends on the session mode, and only seconds in which the market is open count:

| Mode | One year is defined as | One 1-second step |
|---|---|---|
| `EXCHANGE` | 252 sessions × 22,500 s (09:15–15:30) = 5,670,000 s | Δt = 1 / 5,670,000 ≈ 1.764 × 10⁻⁷ |
| `DEMO_24H` | 365 days × 86,400 s = 31,536,000 s | Δt = 1 / 31,536,000 ≈ 3.171 × 10⁻⁸ |

252 sessions is a modelling convention, not a count of any actual year's trading days. A whole session generated at daily resolution uses Δt = 1/252 (or 1/365 in demo mode).

*Example:* with σ = 30% a year in exchange mode, one second has a standard deviation of 0.30 × √(1.764 × 10⁻⁷) ≈ 0.0126%, and one session 0.30 × √(1/252) ≈ 1.89%. Using seconds directly, without converting, would overstate a one-second move by a factor of about 2,400.

#### 3.2.2 Market factor

Each step draws one market shock `Z_m` shared by all securities and one independent shock `Z_i` per security, both standard normal:

`Z = ρ·Z_m + √(1 − ρ²)·Z_i`, with `0 ≤ ρ ≤ 1`

`Z` then has variance ρ² + (1 − ρ²) = 1, so `σ` alone controls how much a security moves and `ρ` alone controls how closely it follows the market. Two securities have correlation ρ₁ × ρ₂.

`ρ` is a **correlation, not a beta**. A beta can exceed 1, which would make √(1 − ρ²) undefined; an earlier draft made that mistake. A security that swings more than the market is modelled with a higher `σ`. The alternative, a full beta model with separate market and residual volatilities, was not chosen because it needs an extra parameter and gives this simulator nothing it needs.

### 3.3 Movement constraints
- **Tick size:** listing prices are rounded to the instrument's `tick_size` (typically ₹0.05) with half-even rounding.
- **Price bands:** each listing has a configured daily band (Proposed: 20% of previous close; configurable per instrument, OQ-070). Prices are clamped to the band. When a price is pinned at a band, depth on the blocked side thins out to model a one-sided book. This is a simplification of real circuit-limit behaviour and is labelled as such.
- **Per-tick limit:** a single tick may move at most a configured number of ticks (Proposed: max(5 ticks, 0.25%)) to avoid implausible jumps.
- **Positivity:** prices never fall below `tick_size`.

## 4. Volume and last-trade quantity
- Per-minute volume = `base_volume(liquidity_tier) × intraday_profile(minute) × lognormal noise × (1 + k·|return|)`. Volume rises on larger moves.
- Liquidity tiers (Proposed: high/medium/low) set base volume and spread.
- Each live tick carries a `last_trade_qty` drawn from a discrete distribution scaled by tier; session volume is the cumulative sum.
- Volume is split between NSE and BSE listings in a configured ratio (Proposed: about 90:10 NSE:BSE). This is illustrative, not real market share.

## 5. Historical candle generation

1. **Backfill window (Proposed, OQ-024):** 2 years of trading days for `1d`; the most recent 30 trading days also at `1m`. These match the API's history limits ([API_SPECIFICATION.md §5.5](API_SPECIFICATION.md#55-historical-candles)).
2. The generator walks forward from `initial_price` on the first day to the most recent completed session, following the calendar of the configured session mode (exchange mode skips weekends and holidays; demo mode skips nothing).
3. **Days with `1m` history:** simulated at a sub-step (Proposed: 6 steps per minute) to obtain each minute's OHLC; the day's `1d` candle is the exact aggregate of its `1m` candles (open = first open, close = last close, high/low = extremes, volume = sum).
4. **Days without `1m` history:** generated directly at daily resolution with a Brownian-bridge-style high/low estimate, chained so each day's open = previous close × (1 + overnight gap).
5. **Output:** rows in `candles` with `source_type = SYNTHETIC_HISTORICAL`, `provider_code = bullion-simulator`.
6. **Idempotency:** re-running the generator with the same seed, parameters, start date and engine version reproduces identical candles (§11). Generation is skipped if the active `simulation_runs` row already matches.

## 6. Live quote generation

- The live engine advances the core every `SIMULATOR_TICK_INTERVAL_MS` (Proposed 1000 ms) during an open session (or always, in demo mode).
- **For each listing that trades in a step it produces:** a new LTP, updated session OHLC and volume, best bid/ask and their quantities, five depth levels, and `last_trade_qty`.
- Not every listing ticks every interval: each listing ticks with a probability set by its liquidity tier (Proposed: high 0.9, medium 0.6, low 0.3). This creates realistic variation in update rates.
- Every step also **re-confirms** the quotes of listings that did not trade: their `as_of` advances and their prices do not change. Otherwise a healthy low-liquidity listing would often look stale, and its orders would be rejected. A stale simulated quote therefore means the engine has stalled.
- Steps are numbered from the start of the trading day. If a timer fires late, the engine runs the missed steps in order rather than one longer step.
- **Events:** `QuoteUpdate` and `DepthUpdate` canonical events go to the MarketDataHub, which assigns `seq` and provenance (`source_type = SIMULATED_LIVE`).
- **Indices** are recomputed after each tick (§7.3).

## 7. Spread, depth and indices

### 7.1 Bid/ask spread

`spread_bps` is in basis points, and 1 bp = 1/10,000 of the price:

1. `spread_rupees = price × spread_bps / 10,000`
2. `spread_ticks = max(1, round_half_up(spread_rupees / tick_size))`

*Example:* price ₹2,450.00, 2 bps, tick ₹0.05 → ₹0.49 → 9.8 ticks → 10 ticks → a spread of ₹0.50.

Proposed `spread_bps` by liquidity tier: high 2, medium 5, low 12, widened by a small random factor when volatility is high. A price too low for the percentage to matter still has a one-tick spread.

With `n = spread_ticks` and the LTP already on a tick: `best_bid = LTP − ⌈n/2⌉ ticks` and `best_ask = LTP + ⌊n/2⌋ ticks`. Both are on valid ticks, are exactly `n` ticks apart, and contain the LTP. Neither may cross the price band or fall below one tick; at a band the side that has no valid price is empty (`null`), and an order needing it is rejected with `QUOTE_UNAVAILABLE`.

### 7.2 Market depth (five levels, OQ-023)
- Level `k` (1–5) on each side is priced `k−1` to `k−1+j` ticks away from the best price (small random gaps).
- Quantity per level ~ lognormal, scaled by tier, increasing gently with distance from the touch; `orders` per level ~ 1 + Poisson(quantity / typical order size).
- Depth is **indicative**: in the MVP, paper orders neither consume nor alter it (Proposed, OQ-026). Depth totals (`total_bid_qty`, `total_ask_qty`) may be shown and are also simulated.

### 7.3 Indices

Bullion has two original simulated indices (Confirmed, OQ-005):

| Index | Constituents |
|---|---|
| **Bullion 50** | 50 selected Indian companies |
| **Bullion 30** | 30 selected Indian companies |

The exact constituents, weights, base level and base date are deferred to Phase 5 (OQ-090). The method below is the proposed starting point. **These indices are not NSE, BSE or index-provider indices, are not endorsed by or affiliated with them, do not track any other index, and must not be presented as if they did.** The app always shows them as simulated.

`Index(t) = base_level × Σ wᵢ × Pᵢ(t) / Bᵢ`

`wᵢ` is the constituent security's weight (weights sum to 1), `Pᵢ(t)` is the LTP of its **primary listing**, and `Bᵢ` is that listing's base price.

**Which listing.** The primary listing is NSE, or BSE if the security is not listed on NSE ([DATABASE_DESIGN.md §4.2.1](DATABASE_DESIGN.md#421-primary-listing-policy-confirmed-oq-081)). A company contributes through one security. A BSE-only security contributes through its BSE price, exactly as others do through NSE. Each security contributes once, however many listings it has.

**If the primary listing changes** (for example the NSE listing becomes inactive), the change takes effect at the next session. The base price is rescaled, `B_new = B_old × P_new / P_old`, using both listings' last closes, so the index does not jump.

**Missing or stale prices**

| Situation | Price used | Index status |
|---|---|---|
| Primary quote is fresh | Its LTP | `FRESH` |
| Primary quote is stale during a session | Its last known LTP | `STALE` |
| The primary listing's exchange is closed for a holiday | Its last close | `FRESH`; nothing is late |
| No quote yet this session | The primary listing's previous close | `STALE` during a session |
| No price has ever existed for a constituent | None | Index not published (`MARKET_DATA_UNAVAILABLE`) |

The other exchange's price is never substituted, a constituent is never dropped, and weights are never redistributed during a session. Each would move the index without any market movement. When both exchanges are closed, index values do not change.

**Naming:** names of real indices such as NIFTY 50 or SENSEX are not used. Any future use of an official index name or its data needs permission and a licence check first ([COMPLIANCE_AND_DATA.md §6](COMPLIANCE_AND_DATA.md#6-trademarks-and-branding)).

## 8. Consistency between history and live prices

### 8.1 Single source of state
History and live are produced by the same core from the same per-security state. The live engine is initialised from the **final state of the history generator** (or from a checkpoint, §8.3), not from an independent starting price. As a result:
- The first live LTP of a session = the previous session's `1d` close × (1 + overnight gap), rounded to a tick, and that gap is also what the chart shows. In demo mode there is no gap: each day continues from the last price before midnight IST.
- The live aggregator writes completed `1m` candles into the same `candles` table, so later history requests include them without a seam. Once complete, a simulator candle is history: it is stored with `source_type = SYNTHETIC_HISTORICAL` whether it was backfilled or aggregated live. Only the in-progress candle (`complete: false`) is `SIMULATED_LIVE`. A candle series therefore has one source type for all completed candles.
- At the close, the aggregator writes the session's `1d` candle as the aggregate of that day's `1m` candles.

### 8.2 Day boundaries
After the close, the next session's simulated state is derived deterministically at the next open: overnight gap, regime transition and new intraday profile.

### 8.3 Restart continuity and deterministic recovery

1. The engine saves its state to `simulation_checkpoints` every N seconds (Proposed 15 s) and on graceful shutdown. The state includes the step number and the in-progress `1m` bucket. All entities are saved in one transaction, so a checkpoint is never half old and half new.
2. On startup it loads the checkpoint and runs every missed step in order up to the present, without waiting between steps. It crosses missed session boundaries the same way, writes the missing candles, then returns to real-time pacing.
3. With no checkpoint (first run), the generator backfills to the last completed trading day, and the engine runs the current day's steps from its start.
4. Until it has caught up, `/ready` reports live quotes, depth and trading as `UNAVAILABLE` with reason `STARTING`, while the server itself stays `READY` (Confirmed, OQ-092), no live quotes are published, and orders are rejected with `QUOTE_UNAVAILABLE`. No order can fill at a catch-up price.
5. Connected clients do not receive the missed updates one by one. They get a fresh snapshot after reconnecting, and charts reload candles over REST.

**Why recovery gives the same result.** Random numbers are not taken from one running stream. Each is derived from the seed, the entity, the purpose, the trading date and the step number (§11), so a step's result depends only on the previous state and its own number, not on when it ran. A recovered run therefore produces the same prices and candles as one that never stopped. Rewriting a candle that was already saved gives the same values, so candle writes are idempotent.

**When this does not hold.** If the seed, parameters or engine version changed, or the checkpoint's `state_version` is unsupported, the engine refuses to resume and the operator must either restore the old configuration or regenerate the simulated data. It does not silently continue with different prices. Paper trades already executed are never recalculated.

### 8.4 Invariants (tested)
- For every stored day with `1m` data, the `1d` candle equals the aggregate of the `1m` candles.
- The first live candle's open equals the last stored close × (1 + recorded overnight gap), rounded to a tick, for every listing (gap = 0 in demo mode).
- While both exchanges are open, NSE and BSE prices for one security never diverge beyond the configured clamp plus one tick of rounding on each side.
- On a holiday, no price, candle, depth level or index value changes for the closed exchange.
- No candle has `low > min(open, close)` or `high < max(open, close)`; all prices are multiples of the tick size.

## 9. Market hours and demo mode

### 9.1 Market clock

**Confirmed (OQ-072):** the simulator follows the official NSE and BSE trading holiday calendars, trading respects market closures, and prices do not change on holidays. Session times and pre-open handling are Proposed (OQ-020, OQ-071).

This table describes exchange mode, which is the **default**. Demo mode is a separate testing option (§9.2).

| Session | IST time (normal equity trading days) | Simulator behaviour | Orders |
|---|---|---|---|
| `CLOSED` | Before 09:00, after 15:30, weekends, holidays | No ticks; prices, depth, indices and P&L stay exactly as they were at the last close | Rejected (`MARKET_CLOSED`) |
| `PRE_OPEN` | 09:00–09:15 | No ticks; the opening price is determined at 09:15 by the overnight gap. The real pre-open call auction is not simulated. | Rejected |
| `OPEN` | 09:15–15:30 | Live ticks | Accepted |

- These times reflect the commonly published NSE/BSE normal equity session and must be re-verified against current exchange circulars at implementation time. Special sessions (such as Muhurat trading) are not modelled.
- **Each exchange has its own calendar** and is opened and closed separately. The two usually match, but the design does not assume it.
- **If only one exchange is open,** only its listings trade and move. The other exchange's listings stay frozen and reject orders. At its next open, the closed listing moves to the security's current fair value, which appears as an ordinary opening gap.
- A holding is valued on its primary listing, so its value stays unchanged while that listing's exchange is closed, even if the other is open.
- **Source:** holiday lists are entered in `market_holidays` from the official NSE and BSE notices and checked during Phase 5, including the past years needed for generated history. The notices' terms of use are checked at the same time.
- **A missing calendar is never read as "no holidays".** If the year is not recorded as verified in `calendar_years`, the exchange does not open and an operator alert is logged. The next year's list must therefore be added before 1 January.
- The `MarketClock` port is driven by the `Clock` port, so tests and fast-forward use a virtual clock.

### 9.2 Demo mode (Proposed, OQ-073)

Demo mode exists for development and testing outside market hours. It deliberately does **not** follow the holiday calendar, so it is off by default, must be switched on explicitly, and is not used for the released app's normal service.

`MARKET_CLOCK_MODE=exchange | demo` selects the session mode, reported as `EXCHANGE` or `DEMO_24H`. In demo mode:

- The market is `OPEN` at all times and orders are always accepted, subject to the other checks.
- A trading day is one **IST calendar day**, 00:00–24:00, every day of the year. The day rolls over at midnight without a break: session OHLC and volume reset, the previous close becomes the last price before midnight, and there is no overnight gap.
- Candles exist for all 24 hours and have real UTC timestamps. The API returns all of them; it does not hide those outside 09:15–15:30.
- Generated history follows the same 24-hour calendar, so a chart never changes style where history meets live data.
- The intraday volume and volatility profiles stretch over the 24 hours, and time converts to years as in §3.2.1.

**The two modes never share a database.** `simulation_runs` records the mode the data was generated in, and startup fails if the configuration differs. Switching mode means regenerating the simulated market data. Orders and holdings priced in the other mode would no longer match it, so a separate database is the recommended way to run both.

Demo mode is visible in `MarketStatus.demo_mode`, in `meta/capabilities`, and as `session_mode` on every candle response. The app shows a persistent "Demo mode — market always open — simulated data" banner.

## 10. Execution price selection (paper execution)

The `paper` ExecutionProvider prices an order from the quote it is given. `OrderService` reads that quote from the hub's cache through `QuoteSource` and passes it with the order ([ARCHITECTURE.md §5.4](ARCHITECTURE.md#54-executionprovider)):

| Side | Fill price (MVP, OQ-022) | Quantity |
|---|---|---|
| BUY | Current `best_ask` of the listing being traded | Full order quantity |
| SELL | Current `best_bid` of the listing being traded | Full order quantity |

- The quote is that of the chosen listing, not the security's primary listing, so an order on BSE fills at the BSE price.
- The fill occurs inside the order transaction, using the cache value read at that moment; that quote's `seq`, `as_of` and provenance are stored in `trades.reference_quote`.
- Preconditions: session `OPEN` (or demo), quote `FRESH`, listing tradable, and a price present on the side the order needs.
- **Documented simplification:** a full fill at the touch, regardless of displayed depth quantity, and no market impact. Book walking (consuming levels and producing a volume-weighted average price) and partial fills are deferred (FR-ORD-12).

## 11. Deterministic testing and reproducibility

- **Seeding:** a global `SIMULATOR_SEED` (u64). Each random draw is addressed by `(seed, entity key, purpose, trading date, step number)`, so adding a security does not change the others and any step can be reproduced on its own. The entity key is the ISIN, plus the exchange for listings, rather than the database UUID, because UUIDs differ between databases. The generator is counter-based or ChaCha-family (specific crate chosen in Phase 5).
- **Numeric types:** the fair-value process needs `exp`, `√` and normal draws. Confirmed (OQ-088): the internal state, such as `F(t)` and `ε(t)`, may use `f64` inside the simulator crate only. It is not a price anyone can see or trade at. Every price is rounded to a tick and converted to whole paise before it leaves the core, so no floating-point value reaches a quote, candle, order or account. `f64` functions such as `exp` can differ in the last digit between platforms, so golden tests run on one reference platform (Proposed).
- **Scope of the guarantee:** identical output is promised for the same seed, parameters, start date, engine version **and build target**. Floating-point library functions can differ between platforms; identical output across platforms needs portable maths functions and is to be confirmed in Phase 5.
- **No wall clock inside the core;** time comes in as an argument.
- **Golden tests:** fixed seed + fixed parameters → snapshot of the first N candles/ticks; any change in output must be deliberate (and the golden file updated in the same PR).
- **Property tests:** tick-size alignment, band compliance, OHLC validity, NSE/BSE divergence clamp, spread and tick rules, `1d` = aggregate of `1m`. Statistical tests with a fixed seed check that `Z` has variance ≈ 1 and that session volatility matches `σ` in both session modes.
- **Index tests:** a BSE-only constituent contributes correctly; a stale constituent does not move the index; a primary-listing change causes no jump.
- **Calendar tests:** a holiday on one exchange, on both, and an unverified year; prices and P&L do not move while closed.
- **Continuity tests:** run history → live for K minutes; kill and restart from a checkpoint; assert the produced candles equal an uninterrupted run.
- **Parameter hash** recorded with generated data so stale data is detected after parameter changes.

## 12. Labelling

- Every simulator output carries provenance with `is_simulated = true` and `source_type` ∈ {`SYNTHETIC_HISTORICAL`, `SIMULATED_LIVE`} and `provider = bullion-simulator`.
- The simulator's seed and parameters may be inspected by developers, but simulated values are never exported, documented or shared as if they were real market data.
