# ADR-0007: Portfolios, reset and account deletion

| | |
|---|---|
| **Status** | Accepted (reset, deletion and readiness for several portfolios confirmed by the project owner, OQ-016, OQ-018, OQ-041, OQ-087; the table design is Proposed) |
| **Date** | 2026-12-23; deletion confirmed as a dedicated operation 2026-12-27 (P3-D5) |
| **Related** | [DATABASE_DESIGN §4.4, §4.8](../DATABASE_DESIGN.md#48-portfolio-reset-and-account-deletion) · [API_SPECIFICATION §5.7](../API_SPECIFICATION.md#57-account-portfolio-reset-and-portfolio-history) · [COMPLIANCE_AND_DATA §8.4](../COMPLIANCE_AND_DATA.md#84-account-deletion) |

## Context
These requirements pull against each other:
- The ledger and trade history are append-only.
- A reset must give a fresh start: ₹10,00,000, no holdings, no past orders or trades in the normal views, zero P&L.
- Users should still be able to look back at earlier portfolios.
- Deleting an account must actually delete trading data.

Several portfolios per user should also be possible later, but are not needed now.

## Decision
- Introduce a **portfolio** between the account and its trading data. The ledger, orders, trades and holdings belong to a portfolio. An account has exactly one active portfolio.
- **Reset** cancels open orders, archives the active portfolio and creates a new one with a ₹10,00,000 credit, in one transaction. Completed orders, trades and ledger entries are not changed.
- Archived portfolios are accessible in a read-only **Portfolio History** section (OQ-087) and kept until the account is deleted. Nothing can modify them. Holdings still open at the reset keep the price recorded at that moment, so the archived result is fixed.
- Orders and resets name the portfolio they apply to, so a late or repeated request cannot affect a newer one.
- **Deletion** removes the user and all their data in one transaction, through a dedicated, narrowly scoped operation (Confirmed, P3-D5). It uses a single privileged database function (Proposed); its interface in `application` is OQ-102. Nothing is retained unless a legal or security obligation is found to require it.
- Watchlists and app preferences belong to the user, so a reset does not touch them and a deletion removes them.

## Consequences
**Positive**
- Reset needs no exception to the append-only rules, and the invariants hold for each portfolio separately.
- Several portfolios later means relaxing one constraint and adding a selector, not moving data.

**Negative**
- Normal queries must be limited to the active portfolio, and writes to an active one. A missing filter would show old records in the normal views, so both are tested.
- A reset does not erase data. The app must say so before the user confirms.
- One code path can delete ledger rows. It must be narrow, audited and tested.

## Alternatives considered
- **Deleting trades and ledger rows on reset:** gives ordinary code permission to delete financial history. Rejected.
- **An adjustment entry that returns the balance to ₹10,00,000:** history and P&L statistics would still include the old trades. Rejected.
- **Keeping trading records without identity after account deletion:** considered earlier; the owner chose deletion.
