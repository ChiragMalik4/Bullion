-- Codes that are sent by email, wrong attempts to enter them, and what they allow: verifying an
-- address and replacing a forgotten password (M6 of Phase 3, ADR-0010). Every record of the
-- migrations before stays as it is and stays valid.

-- Also the record of sent emails: one row is one email. The limits of `domain` count these rows,
-- whatever became of the code.
CREATE TABLE email_codes (
    id uuid PRIMARY KEY,
    user_id uuid NOT NULL REFERENCES users ON DELETE CASCADE,
    purpose text NOT NULL CHECK (purpose IN ('VERIFY_EMAIL', 'RESET_PASSWORD')),
    code_hash bytea NOT NULL CHECK (octet_length(code_hash) = 32),
    created_at timestamptz NOT NULL,
    -- Used, or replaced by a newer one.
    ended_at timestamptz
);
-- Not decided by comparing times: a clock that is set back cannot revive an old code.
CREATE UNIQUE INDEX email_codes_one_active
    ON email_codes (user_id, purpose) WHERE ended_at IS NULL;
CREATE INDEX email_codes_of_user ON email_codes (user_id, created_at);

-- They belong to the user and the purpose, not to a code, so another code does not reset them.
CREATE TABLE wrong_email_codes (
    id uuid PRIMARY KEY,
    user_id uuid NOT NULL REFERENCES users ON DELETE CASCADE,
    purpose text NOT NULL CHECK (purpose IN ('VERIFY_EMAIL', 'RESET_PASSWORD')),
    attempted_at timestamptz NOT NULL
);
CREATE INDEX wrong_email_codes_of_user
    ON wrong_email_codes (user_id, purpose, attempted_at);

ALTER TABLE auth_sessions
    DROP CONSTRAINT auth_sessions_revoke_reason,
    ADD CONSTRAINT auth_sessions_revoke_reason
        CHECK (revoke_reason IN ('LOGOUT', 'USER_REVOKED', 'TOKEN_REUSE', 'PASSWORD_RESET'));
ALTER TABLE audit_log
    DROP CONSTRAINT audit_log_known_action,
    ADD CONSTRAINT audit_log_known_action CHECK (action IN
        ('USER_REGISTERED', 'SESSION_REVOKED', 'REFRESH_TOKEN_REUSE_DETECTED',
         'EMAIL_VERIFIED', 'PASSWORD_RESET'));

-- The server can neither change nor delete an attempt, nor delete a code, so it cannot lift a
-- limit. It needs the right to change a user also to lock one.
GRANT UPDATE (email_verified_at, password_hash) ON users TO bullion_app;
GRANT INSERT,
      SELECT (id, user_id, purpose, code_hash, created_at, ended_at),
      UPDATE (ended_at)
    ON email_codes TO bullion_app;
GRANT INSERT, SELECT (user_id, purpose, attempted_at) ON wrong_email_codes TO bullion_app;
