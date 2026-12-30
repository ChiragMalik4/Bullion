-- Sessions that are used, extended and ended (M5 of Phase 3, ADR-0006). Every record of the
-- migrations before stays as it is and stays valid.
ALTER TABLE auth_sessions
    -- What the user or the app calls the device. Proves nothing about it.
    ADD COLUMN device_label text,
    -- The login or the last refresh, not the last request.
    ADD COLUMN last_used_at timestamptz,
    ADD COLUMN revoked_at timestamptz,
    ADD COLUMN revoke_reason text;
UPDATE auth_sessions SET last_used_at = created_at;
ALTER TABLE auth_sessions
    ALTER COLUMN last_used_at SET NOT NULL,
    ADD CONSTRAINT auth_sessions_device_label_length
        CHECK (char_length(device_label) BETWEEN 1 AND 50),
    ADD CONSTRAINT auth_sessions_used_in_time
        CHECK (last_used_at >= created_at AND expires_at > last_used_at),
    ADD CONSTRAINT auth_sessions_revoked_with_reason
        CHECK ((revoked_at IS NULL) = (revoke_reason IS NULL)),
    ADD CONSTRAINT auth_sessions_revoke_reason
        CHECK (revoke_reason IN ('LOGOUT', 'USER_REVOKED', 'TOKEN_REUSE'));

-- Used tokens stay, so that one that arrives again is recognised. Only one is live.
ALTER TABLE refresh_tokens
    ADD COLUMN used_at timestamptz,
    DROP CONSTRAINT refresh_tokens_one_per_session;
CREATE UNIQUE INDEX refresh_tokens_one_live ON refresh_tokens (session_id) WHERE used_at IS NULL;
CREATE INDEX refresh_tokens_of_session ON refresh_tokens (session_id);

ALTER TABLE audit_log
    DROP CONSTRAINT audit_log_action_check,
    -- No foreign key: the entry outlives the session.
    ADD COLUMN session_id uuid,
    ADD CONSTRAINT audit_log_known_action CHECK (action IN
        ('USER_REGISTERED', 'SESSION_REVOKED', 'REFRESH_TOKEN_REUSE_DETECTED'));

-- Column by column: the server can compare a password hash but never change it, and can end a
-- session but neither delete it nor give it to another user.
GRANT SELECT (password_hash) ON users TO bullion_app;
GRANT SELECT (id, user_id, device_label, created_at, last_used_at, expires_at, revoked_at),
      UPDATE (last_used_at, expires_at, revoked_at, revoke_reason)
    ON auth_sessions TO bullion_app;
GRANT SELECT (session_id, token_hash, used_at), UPDATE (used_at) ON refresh_tokens TO bullion_app;
