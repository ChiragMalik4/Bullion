-- Whether this database was created for simulated or for real market data. They are never
-- mixed (ARCHITECTURE §7.5), so the mode is stored once and never changed.
CREATE TABLE market_data_mode (
    -- The only possible key, so there is at most one row.
    only_row boolean PRIMARY KEY DEFAULT true CHECK (only_row),
    mode text NOT NULL CHECK (mode IN ('SIMULATED', 'REAL')),
    set_at timestamptz NOT NULL
);

-- No UPDATE, DELETE or TRUNCATE.
GRANT SELECT, INSERT ON market_data_mode TO bullion_app;

-- The server compares the applied migrations with its own before it starts. SQLx creates
-- this table before it applies the first migration.
GRANT SELECT ON _sqlx_migrations TO bullion_app;
