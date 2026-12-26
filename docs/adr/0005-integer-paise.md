# ADR-0005: Store monetary amounts as integer paise

| | |
|---|---|
| **Status** | Accepted (integer paise, no floating point for amounts and no silent rounding confirmed by the project owner, OQ-079, OQ-088; detailed precision and rounding rules Proposed) |
| **Date** | 2026-12-23 |
| **Related** | [DATABASE_DESIGN §2](../DATABASE_DESIGN.md#2-financial-value-representation) · [API_SPECIFICATION §5.8](../API_SPECIFICATION.md#58-holdings-and-portfolio) · [ADR-0003](0003-postgresql-database.md) |

## Context
Balances, charges and P&L must add up to the paisa. Floating point cannot represent most decimal amounts exactly. `NUMERIC(18,2)`, proposed earlier, is exact, but it rounds silently when a value with more decimals is written to it. Some calculations do produce fractions of a paisa: percentage charges, and splitting a cost over part of a holding.

## Decision
- Monetary amounts and share prices are stored as whole paise in `BIGINT` columns ending in `_paise`, and held in Rust as checked integer types (`Money`, `Price`).
- Rates and weights are `NUMERIC` and `Decimal`. A fractional result becomes an amount only through an explicit rounding step with a named mode. The full list of those steps is in DATABASE_DESIGN §2.3.
- The total cost of a holding is stored. The average is derived for display, so its rounding never enters a balance or P&L.
- When part of a pool is released, the remainder is found by subtraction, so the parts always add up to the original.
- Index values are points, not money. They have their own type.
- Users always see rupees. JSON carries decimal rupee strings; the conversion is exact (JSON format Confirmed, OQ-065).
- The simulator's internal state may use floating point (OQ-088). It is not an amount. Every price is rounded to a tick and converted to paise before it leaves the simulator.

## Consequences
**Positive**
- A fraction of a paisa cannot be stored, and every rounding is visible in the code.
- Integer comparison, summation and constraints are simple and fast.

**Negative**
- Raw database values are 100 times the rupee amount. The column suffix exists to prevent misreading them.
- Instruments with ticks smaller than one paisa cannot be represented. None are in scope for NSE and BSE cash equities; the instrument sync rejects them.
- Multiplications can overflow in principle, so arithmetic must be checked and pool allocation uses 128-bit intermediates.

## Alternatives considered
- **`NUMERIC` with `rust_decimal` everywhere:** exact, but allows unnoticed rounding on insert. Replaced by this decision.
- **Floating point for amounts:** forbidden.
- **Smaller units (for example 1/10,000 of a rupee):** would allow finer prices, but cash and charges settle in paise, so rounding would still be needed. Not adopted.
