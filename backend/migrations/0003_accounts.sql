-- Virtual accounts, their portfolios and the cash ledger (ADR-0008). Nothing cascades: a user
-- or an account that is deleted by mistake must fail, not take its history along.

-- The row that every transaction on an account locks first.
CREATE TABLE accounts (
    id uuid PRIMARY KEY,
    user_id uuid NOT NULL UNIQUE REFERENCES users,
    -- There is no real money in Bullion.
    account_kind text NOT NULL CHECK (account_kind = 'PAPER'),
    created_at timestamptz NOT NULL
);

CREATE TABLE portfolios (
    id uuid PRIMARY KEY,
    account_id uuid NOT NULL REFERENCES accounts,
    status text NOT NULL CHECK (status IN ('ACTIVE', 'ARCHIVED')),
    initial_capital_paise bigint NOT NULL CHECK (initial_capital_paise > 0),
    -- The sum of the ledger entries, kept here to be read and checked quickly.
    cash_balance_paise bigint NOT NULL CHECK (cash_balance_paise >= 0),
    realized_pnl_gross_paise bigint NOT NULL,
    realized_pnl_net_paise bigint NOT NULL,
    charges_total_paise bigint NOT NULL CHECK (charges_total_paise >= 0),
    version bigint NOT NULL CHECK (version >= 1),
    created_at timestamptz NOT NULL,
    archived_at timestamptz,
    CONSTRAINT portfolios_archived_at_fits_status
        CHECK ((status = 'ARCHIVED') = (archived_at IS NOT NULL))
);

CREATE UNIQUE INDEX portfolios_one_active ON portfolios (account_id) WHERE status = 'ACTIVE';

-- Append-only. The other types come with the trades that they refer to.
CREATE TABLE cash_ledger_entries (
    id uuid PRIMARY KEY,
    portfolio_id uuid NOT NULL REFERENCES portfolios,
    entry_type text NOT NULL CHECK (entry_type = 'INITIAL_CREDIT'),
    amount_paise bigint NOT NULL CHECK (amount_paise > 0),
    balance_after_paise bigint NOT NULL,
    created_at timestamptz NOT NULL,
    -- The initial credit is always the first entry.
    CONSTRAINT cash_ledger_entries_starts_at_zero CHECK (balance_after_paise = amount_paise)
);

CREATE UNIQUE INDEX cash_ledger_entries_one_initial_credit
    ON cash_ledger_entries (portfolio_id) WHERE entry_type = 'INITIAL_CREDIT';
CREATE INDEX cash_ledger_entries_history ON cash_ledger_entries (portfolio_id, created_at, id);

-- No DELETE or TRUNCATE anywhere, and no UPDATE of the ledger.
GRANT SELECT, INSERT ON accounts, portfolios, cash_ledger_entries TO bullion_app;
-- SELECT ... FOR UPDATE needs a right to update. This column has only one possible value, so
-- the server can lock an account but change nothing.
GRANT UPDATE (account_kind) ON accounts TO bullion_app;
GRANT UPDATE (
    status, cash_balance_paise, realized_pnl_gross_paise, realized_pnl_net_paise,
    charges_total_paise, version, archived_at
) ON portfolios TO bullion_app;
