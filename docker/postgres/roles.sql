-- The two roles of ADR-0009 and the database of the tests. For the local container and CI.
-- Run by roles.mjs, which sets the variables app_verifier and migrator_verifier. They are
-- SCRAM verifiers, so this script never contains a password. Can be repeated.

SELECT 'CREATE ROLE bullion_migrator'
WHERE NOT EXISTS (SELECT FROM pg_roles WHERE rolname = 'bullion_migrator') \gexec

SELECT 'CREATE ROLE bullion_app'
WHERE NOT EXISTS (SELECT FROM pg_roles WHERE rolname = 'bullion_app') \gexec

-- Owns the schema. CREATEDB is for the tests, which make a database each; a hosted
-- migration role does not need it.
ALTER ROLE bullion_migrator WITH LOGIN CREATEDB
    NOSUPERUSER NOCREATEROLE NOREPLICATION NOBYPASSRLS
    PASSWORD :'migrator_verifier';

-- The server. What it may do in a table is granted by the migration that creates the table.
ALTER ROLE bullion_app WITH LOGIN
    NOSUPERUSER NOCREATEDB NOCREATEROLE NOREPLICATION NOBYPASSRLS
    PASSWORD :'app_verifier';

-- The owner of the database may also create tables in its schema "public".
SELECT format('ALTER DATABASE %I OWNER TO bullion_migrator', current_database()) \gexec
SELECT format('REVOKE ALL ON DATABASE %I FROM PUBLIC', current_database()) \gexec
SELECT format('GRANT CONNECT ON DATABASE %I TO bullion_app', current_database()) \gexec

SELECT 'CREATE DATABASE bullion_test OWNER bullion_migrator'
WHERE NOT EXISTS (SELECT FROM pg_database WHERE datname = 'bullion_test') \gexec
