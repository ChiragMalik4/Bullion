-- The people who can sign in. Registration adds the email, the password and everything else;
-- until then this is only what an account refers to.
CREATE TABLE users (
    id uuid PRIMARY KEY
);

-- No right for bullion_app. PostgreSQL checks foreign keys with the rights of the owner.
