-- Deleting an account and removing old records (M7 of Phase 3, ADR-0007, ADR-0006). Changes and
-- deletes no record: the functions are only created here. If an entry of the audit log names a
-- session that is not one of its user, this migration fails and changes nothing.

-- The pair must exist as a pair, so that a foreign key can refer to it.
ALTER TABLE auth_sessions
    ADD CONSTRAINT auth_sessions_id_and_user UNIQUE (id, user_id);

ALTER TABLE audit_log
    -- The named session belongs to the named user. The entry still outlives the session: if that
    -- is removed, only its ID goes, and the entry can still be found by its user.
    ADD CONSTRAINT audit_log_session_of_actor
        FOREIGN KEY (session_id, actor_user_id) REFERENCES auth_sessions (id, user_id)
        ON DELETE SET NULL (session_id),
    -- The foreign key ignores a pair in which one value is empty.
    ADD CONSTRAINT audit_log_session_with_actor
        CHECK (session_id IS NULL OR actor_user_id IS NOT NULL),
    ALTER COLUMN request_id DROP NOT NULL,
    -- Only an entry without a user has no request.
    ADD CONSTRAINT audit_log_request_with_actor
        CHECK (request_id IS NOT NULL OR actor_user_id IS NULL),
    DROP CONSTRAINT audit_log_known_action,
    ADD CONSTRAINT audit_log_known_action CHECK (action IN
        ('USER_REGISTERED', 'SESSION_REVOKED', 'REFRESH_TOKEN_REUSE_DETECTED',
         'EMAIL_VERIFIED', 'PASSWORD_RESET', 'ACCOUNT_DELETED'));

-- For every removed session, PostgreSQL looks for the entries that name it.
CREATE INDEX audit_log_of_session ON audit_log (session_id) WHERE session_id IS NOT NULL;
CREATE INDEX refresh_tokens_used ON refresh_tokens (used_at) WHERE used_at IS NOT NULL;
-- Without it, every batch reads and sorts all sessions.
CREATE INDEX auth_sessions_by_expiry ON auth_sessions (expires_at);

-- The five functions run with the rights of the owner of the tables. The server may call them,
-- but still cannot delete a single row itself.

-- Deletes one user with everything that belongs to them, or nothing. The server has compared the
-- password; the session and the hash are checked here once more, now that nobody can change them.
-- A migration that adds a table with data of users must replace this function.
CREATE FUNCTION delete_user(
    p_user uuid, p_session uuid, p_compared text, p_entry uuid, p_now timestamptz
) RETURNS text
LANGUAGE plpgsql VOLATILE STRICT SECURITY DEFINER
SET search_path = pg_catalog, pg_temp
AS $$
DECLARE
    v_account uuid;
    v_hash text;
    v_rows bigint;
BEGIN
    -- 1. The account, like every order and reset of a portfolio.
    SELECT id INTO v_account FROM public.accounts WHERE user_id = p_user FOR UPDATE;
    -- 2. The user. Not FOR UPDATE: whoever ends a session holds it and still writes an entry
    --    that refers to the user.
    SELECT password_hash INTO v_hash FROM public.users
        WHERE id = p_user FOR NO KEY UPDATE;
    IF NOT FOUND THEN
        RETURN 'UNKNOWN_USER';
    END IF;
    IF v_account IS NULL THEN
        RAISE EXCEPTION 'a user without an account';
    END IF;
    IF v_hash <> p_compared THEN
        RETURN 'PASSWORD_CHANGED';
    END IF;
    -- 3. Every session, also those that have ended, in the usual order.
    PERFORM 1 FROM public.auth_sessions WHERE user_id = p_user ORDER BY id FOR UPDATE;
    PERFORM 1 FROM public.auth_sessions
        WHERE id = p_session AND user_id = p_user
          AND revoked_at IS NULL AND expires_at > p_now;
    IF NOT FOUND THEN
        RETURN 'SESSION_NOT_LIVE';
    END IF;
    -- 4. The audit log. An entry that names one of their sessions also names them.
    UPDATE public.audit_log
        SET actor_user_id = NULL, session_id = NULL, request_id = NULL
        WHERE actor_user_id = p_user;
    -- 5. The records, in the order of their foreign keys. The user takes along the sessions with
    --    their tokens, the codes, the wrong attempts and the watchlists.
    DELETE FROM public.cash_ledger_entries e USING public.portfolios p
        WHERE e.portfolio_id = p.id AND p.account_id = v_account;
    DELETE FROM public.portfolios WHERE account_id = v_account;
    DELETE FROM public.accounts WHERE id = v_account AND user_id = p_user;
    GET DIAGNOSTICS v_rows = ROW_COUNT;
    IF v_rows <> 1 THEN
        RAISE EXCEPTION 'not exactly one account';
    END IF;
    DELETE FROM public.users WHERE id = p_user;
    GET DIAGNOSTICS v_rows = ROW_COUNT;
    IF v_rows <> 1 THEN
        RAISE EXCEPTION 'not exactly one user';
    END IF;
    INSERT INTO public.audit_log (id, action, created_at)
        VALUES (p_entry, 'ACCOUNT_DELETED', p_now);
    RETURN 'DELETED';
END
$$;

-- One batch of old records each. Without parameters: only the clock of PostgreSQL decides what
-- is old, and the server can choose neither a time nor an age nor a number. The periods are also
-- in `domain`, and a test compares them. Whatever somebody else has locked is left for later.

-- Used longer ago than a session can last without being used.
CREATE FUNCTION clean_up_refresh_tokens() RETURNS bigint
LANGUAGE sql VOLATILE SECURITY DEFINER
SET search_path = pg_catalog, pg_temp
AS $$
    WITH old AS MATERIALIZED (
        SELECT t.id FROM public.refresh_tokens t
        WHERE t.used_at < now() - interval '30 days'
        ORDER BY t.used_at LIMIT 500
        FOR UPDATE OF t SKIP LOCKED
    ), gone AS (
        DELETE FROM public.refresh_tokens t USING old WHERE t.id = old.id RETURNING 1
    )
    SELECT count(*) FROM gone
$$;

-- With at most one token each, so that a batch stays small. Used tokens go first, on their own.
CREATE FUNCTION clean_up_sessions() RETURNS bigint
LANGUAGE sql VOLATILE SECURITY DEFINER
SET search_path = pg_catalog, pg_temp
AS $$
    WITH old AS MATERIALIZED (
        SELECT s.id FROM public.auth_sessions s
        WHERE s.expires_at < now() - interval '7 days'
          AND NOT EXISTS (SELECT FROM public.refresh_tokens t
                          WHERE t.session_id = s.id AND t.used_at IS NOT NULL)
        ORDER BY s.expires_at LIMIT 500
        FOR UPDATE OF s SKIP LOCKED
    ), gone AS (
        DELETE FROM public.auth_sessions s USING old WHERE s.id = old.id RETURNING 1
    )
    SELECT count(*) FROM gone
$$;

-- Seven days after they expired, which is ten minutes after they were created.
CREATE FUNCTION clean_up_email_codes() RETURNS bigint
LANGUAGE sql VOLATILE SECURITY DEFINER
SET search_path = pg_catalog, pg_temp
AS $$
    WITH old AS MATERIALIZED (
        SELECT c.id FROM public.email_codes c
        WHERE c.created_at < now() - interval '7 days 10 minutes'
        ORDER BY c.created_at LIMIT 500
        FOR UPDATE OF c SKIP LOCKED
    ), gone AS (
        DELETE FROM public.email_codes c USING old WHERE c.id = old.id RETURNING 1
    )
    SELECT count(*) FROM gone
$$;

CREATE FUNCTION clean_up_wrong_email_codes() RETURNS bigint
LANGUAGE sql VOLATILE SECURITY DEFINER
SET search_path = pg_catalog, pg_temp
AS $$
    WITH old AS MATERIALIZED (
        SELECT w.id FROM public.wrong_email_codes w
        WHERE w.attempted_at < now() - interval '7 days'
        ORDER BY w.attempted_at LIMIT 500
        FOR UPDATE OF w SKIP LOCKED
    ), gone AS (
        DELETE FROM public.wrong_email_codes w USING old WHERE w.id = old.id RETURNING 1
    )
    SELECT count(*) FROM gone
$$;

-- PostgreSQL lets everyone call a new function.
REVOKE ALL ON FUNCTION
    delete_user(uuid, uuid, text, uuid, timestamptz),
    clean_up_refresh_tokens(), clean_up_sessions(), clean_up_email_codes(),
    clean_up_wrong_email_codes()
    FROM PUBLIC;
GRANT EXECUTE ON FUNCTION
    delete_user(uuid, uuid, text, uuid, timestamptz),
    clean_up_refresh_tokens(), clean_up_sessions(), clean_up_email_codes(),
    clean_up_wrong_email_codes()
    TO bullion_app;
