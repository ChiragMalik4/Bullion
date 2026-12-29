-- Everything that a registration creates besides the account (P3-D4). Nobody could register
-- before, so `users` is empty; if it is not, this migration fails and changes nothing.
ALTER TABLE users
    ADD COLUMN email text NOT NULL,
    ADD COLUMN email_verified_at timestamptz,
    ADD COLUMN password_hash text NOT NULL,
    ADD COLUMN display_name text,
    -- When the user declared to be 18 or older (OQ-044).
    ADD COLUMN adult_declared_at timestamptz NOT NULL,
    ADD COLUMN notice_version text NOT NULL,
    ADD COLUMN notice_accepted_at timestamptz NOT NULL,
    ADD COLUMN created_at timestamptz NOT NULL,
    ADD CONSTRAINT users_email_is_visible_ascii
        CHECK (octet_length(email) <= 254 AND email COLLATE "C" ~ '^[!-~]+$'),
    ADD CONSTRAINT users_password_is_hashed CHECK (password_hash LIKE '$argon2id$%'),
    ADD CONSTRAINT users_display_name_length CHECK (char_length(display_name) BETWEEN 1 AND 50),
    ADD CONSTRAINT users_notice_version_length CHECK (char_length(notice_version) BETWEEN 1 AND 40);
-- An address is stored as it was entered and compared without its case. "C" changes only the
-- letters A to Z, exactly as the program does.
CREATE UNIQUE INDEX users_one_per_email ON users (lower(email COLLATE "C"));

CREATE TABLE auth_sessions (
    id uuid PRIMARY KEY,
    user_id uuid NOT NULL REFERENCES users ON DELETE CASCADE,
    created_at timestamptz NOT NULL,
    expires_at timestamptz NOT NULL,
    CONSTRAINT auth_sessions_end_after_start CHECK (expires_at > created_at)
);
CREATE INDEX auth_sessions_of_user ON auth_sessions (user_id);

-- Only the SHA-256 of a token, never the token.
CREATE TABLE refresh_tokens (
    id uuid PRIMARY KEY,
    session_id uuid NOT NULL REFERENCES auth_sessions ON DELETE CASCADE,
    token_hash bytea NOT NULL UNIQUE CHECK (octet_length(token_hash) = 32),
    issued_at timestamptz NOT NULL,
    -- Until tokens are exchanged, which needs more columns.
    CONSTRAINT refresh_tokens_one_per_session UNIQUE (session_id)
);

CREATE TABLE watchlists (
    id uuid PRIMARY KEY,
    user_id uuid NOT NULL REFERENCES users ON DELETE CASCADE,
    name text NOT NULL CHECK (char_length(name) BETWEEN 1 AND 40),
    position integer NOT NULL CHECK (position >= 0),
    is_default boolean NOT NULL,
    created_at timestamptz NOT NULL,
    -- Checked at the commit, so that lists can change places.
    CONSTRAINT watchlists_one_per_position UNIQUE (user_id, position) DEFERRABLE INITIALLY DEFERRED
);
CREATE UNIQUE INDEX watchlists_one_per_name ON watchlists (user_id, lower(name));
CREATE UNIQUE INDEX watchlists_one_default ON watchlists (user_id) WHERE is_default;

-- Append-only. Contains no email address, IP address, token or code.
CREATE TABLE audit_log (
    id uuid PRIMARY KEY,
    -- An entry outlives its user, but no longer names them.
    actor_user_id uuid REFERENCES users ON DELETE SET NULL,
    action text NOT NULL CHECK (action = 'USER_REGISTERED'),
    request_id text NOT NULL CHECK (char_length(request_id) BETWEEN 1 AND 64),
    created_at timestamptz NOT NULL
);
CREATE INDEX audit_log_of_user ON audit_log (actor_user_id, created_at DESC);

-- The server can add records but neither change nor delete them, and never read a password
-- hash, a session, a token hash or the audit log. Later features add the rights they need.
GRANT INSERT ON users, auth_sessions, refresh_tokens, watchlists, audit_log TO bullion_app;
GRANT SELECT (id, email, email_verified_at, display_name, created_at) ON users TO bullion_app;
