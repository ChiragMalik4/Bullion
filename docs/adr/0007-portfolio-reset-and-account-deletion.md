# ADR-0007: Portfolios, reset and account deletion

| | |
|---|---|
| **Status** | Accepted (reset, deletion and readiness for several portfolios confirmed by the project owner, OQ-016, OQ-018, OQ-041, OQ-087; the table design is Proposed). The deletion was built in M7 of Phase 3 (M7-1 to M7-7); the reset follows in Phase 7. |
| **Date** | 2026-12-23; deletion confirmed as a dedicated operation 2026-12-27 (P3-D5), its function and rules 2026-12-31 (M7-1 to M7-7, [OPEN_QUESTIONS, section G](../OPEN_QUESTIONS.md#details-settled-with-the-plan-of-m7)) |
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
- **Deletion** removes the user and all their data in one transaction, through a dedicated, narrowly scoped operation (Confirmed, P3-D5). It uses a single privileged database function; its interface in `application` is the port `UserDeletion` (OQ-102, [ADR-0008](0008-unit-of-work-and-account-lock.md#deleting-an-account)). Only entries of the audit log without identity remain. Nothing else is retained unless a legal or security obligation is found to require it, which is not settled (OQ-042).
- Watchlists and app preferences belong to the user, so a reset does not touch them and a deletion removes them.

### The deletion, as built in M7
**Confirmed 2026-12-31 (M7-1, M7-2, M7-6, M7-7, M7-D3).**

> **A deletion cannot be undone, and no backups exist.** Backups must be decided before hosting (OQ-083).

- **The function `delete_user`** of migration 0007 deletes one whole user or changes nothing. It takes the user, the session of the caller and the hash that the password was compared with. All three must belong together, and every statement names this user or their account.
- **Exactly one account and one user must be gone** at the end, otherwise everything is rolled back. A user without an account is a defect and is not deleted.
- **The audit log keeps its entries without identity:** the IDs of user, session and request are cleared, and one entry `ACCOUNT_DELETED` is added with only its ID, action and time. Nothing in the database links them to the user any more. The times can still match lines of the request log ([COMPLIANCE_AND_DATA §8.4](../COMPLIANCE_AND_DATA.md#84-account-deletion)).
- **Every migration that adds a table with data of users must replace the function.** A test searches every table for the values of a deleted user and fails for a table or column that it does not know.
- **What it does not protect against:** PostgreSQL does not know who is signed in. The checks stop a mistake of the server, not somebody who controls it.

## Consequences
**Positive**
- Reset needs no exception to the append-only rules, and the invariants hold for each portfolio separately.
- Several portfolios later means relaxing one constraint and adding a selector, not moving data.

**Negative**
- Normal queries must be limited to the active portfolio, and writes to an active one. A missing filter would show old records in the normal views, so both are tested.
- A reset does not erase data. The app must say so before the user confirms.
- One code path can delete ledger rows. It must be narrow, audited and tested.
- A mistaken deletion cannot be repaired, and little is left to investigate one later.
- A user with very many records could exceed the limit of 10 seconds for a statement; nothing would be deleted. A test with 10,000 sessions and 100,000 tokens stays below it. Phase 7 must measure it again with trading data.

## Alternatives considered
- **Deleting trades and ledger rows on reset:** gives ordinary code permission to delete financial history. Rejected.
- **An adjustment entry that returns the balance to ₹10,00,000:** history and P&L statistics would still include the old trades. Rejected.
- **Keeping trading records without identity after account deletion:** considered earlier; the owner chose deletion.
