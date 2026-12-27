// Needs no container. The real mechanism is tested by roles.container.mjs.
import assert from 'node:assert/strict';
import { test } from 'node:test';

import { checkLogins, createRoles, passwordFile, readPasswords, scramVerifier } from './roles.mjs';

const PASSWORDS = ['migrator: secret\\1', "app'secret 2"];

test('the verifier has the form that PostgreSQL stores, with a new salt each time', () => {
  const salt = Buffer.from('W22ZaJ0SNY7soEsUEjb6gQ==', 'base64');
  assert.match(
    scramVerifier('pencil', salt),
    /^SCRAM-SHA-256\$4096:W22ZaJ0SNY7soEsUEjb6gQ==\$[\w+/]{43}=:[\w+/]{43}=$/,
  );
  assert.equal(scramVerifier('pencil', salt), scramVerifier('pencil', salt));
  assert.notEqual(scramVerifier('pencil'), scramVerifier('pencil'));
});

test('separators in a password are escaped in the password file', () => {
  assert.equal(
    passwordFile(PASSWORDS),
    "*:*:*:bullion_migrator:migrator\\: secret\\\\1\n*:*:*:bullion_app:app'secret 2\n",
  );
});

test('a problem with a password is reported without the password', () => {
  const env = (migrator, app) => ({
    MIGRATION_DATABASE_PASSWORD: migrator,
    DATABASE_PASSWORD: app,
  });
  assert.deepEqual(readPasswords(env(...PASSWORDS)), PASSWORDS);
  for (const [wrong, message] of [
    [env(undefined, 'hidden'), /^MIGRATION_DATABASE_PASSWORD is not set/],
    [env('hidden', ''), /^DATABASE_PASSWORD is not set/],
    [env('hidden', 'hidden\n'), /^DATABASE_PASSWORD may contain only/],
    [env('hiddén', 'x'), /^MIGRATION_DATABASE_PASSWORD may contain only/],
    [env('hidden', 'hidden'), /must be different/],
  ]) {
    assert.throws(
      () => readPasswords(wrong),
      (error) => message.test(error.message) && !error.message.includes('hidd'),
    );
  }
});

test('a password is never an argument, and PostgreSQL never receives one', () => {
  const calls = [];
  const run = (command, input) => {
    calls.push({ command, input });
    return { ok: true, output: '' };
  };
  createRoles(PASSWORDS, run);
  checkLogins(PASSWORDS, run);
  const [create, check] = calls;
  for (const password of PASSWORDS) {
    assert.ok(!create.command.includes(password));
    assert.ok(!check.command.includes(password));
    assert.ok(!create.input.includes(password));
  }
  assert.match(create.input, /^\\set migrator_verifier 'SCRAM-SHA-256\$/);
  assert.equal(check.input, passwordFile(PASSWORDS));
});

test('a failure in the container is an error', () => {
  const run = () => ({ ok: false, output: 'reason' });
  assert.throws(() => createRoles(PASSWORDS, run), /reason/);
  assert.throws(() => checkLogins(PASSWORDS, run), /reason/);
});
