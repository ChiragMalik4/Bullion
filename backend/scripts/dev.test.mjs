import assert from 'node:assert/strict';
import { test } from 'node:test';

import { COMMANDS, environment } from './dev.mjs';

const ENV = {
  PATH: '/bin',
  LOG_LEVEL: 'debug',
  PGOPTIONS: '-c x=y',
  POSTGRES_USER: 'bullion',
  POSTGRES_PASSWORD: 'super',
  POSTGRES_DB: 'mine',
  POSTGRES_PORT: '5555',
  DATABASE_PASSWORD: 'application',
  MIGRATION_DATABASE_PASSWORD: 'migra:tion@',
  DATABASE_URL: 'postgres://elsewhere',
  ACCESS_TOKEN_SIGNING_KEY: 'signing',
  ACCESS_TOKEN_EXTRA_PUBLIC_KEYS: '',
  EMAIL_CODE_HMAC_KEY: 'codes',
};
const COMMON = {
  PATH: '/bin',
  LOG_LEVEL: 'debug',
  DATABASE_PORT: '5555',
  DATABASE_NAME: 'mine',
};
const url = (database) => `postgres://bullion_migrator:migra%3Ation%40@127.0.0.1:5555/${database}`;

test('each command gets exactly what it needs', () => {
  assert.deepEqual(environment('server', ENV), {
    ...COMMON,
    PGOPTIONS: '-c x=y',
    DATABASE_PASSWORD: 'application',
    ACCESS_TOKEN_SIGNING_KEY: 'signing',
    ACCESS_TOKEN_EXTRA_PUBLIC_KEYS: '',
    EMAIL_CODE_HMAC_KEY: 'codes',
  });
  assert.deepEqual(environment('migrate', ENV), {
    ...COMMON,
    PGOPTIONS: '-c x=y',
    MIGRATION_DATABASE_PASSWORD: 'migra:tion@',
  });
  for (const name of ['test', 'test-email']) {
    assert.deepEqual(environment(name, ENV), {
      ...COMMON,
      DATABASE_PASSWORD: 'application',
      MIGRATION_DATABASE_PASSWORD: 'migra:tion@',
      DATABASE_URL: url('bullion_test'),
    });
  }
  assert.deepEqual(environment('prepare', ENV), {
    ...COMMON,
    DATABASE_URL: url('bullion_prepare'),
  });
});

test('a missing password is reported by name', () => {
  for (const [name, setting] of [
    ['server', 'DATABASE_PASSWORD'],
    ['migrate', 'MIGRATION_DATABASE_PASSWORD'],
    ['prepare', 'MIGRATION_DATABASE_PASSWORD'],
  ]) {
    assert.throws(() => environment(name, { ...ENV, [setting]: '' }), {
      message: `${setting} is not set. Add it to .env; see .env.example.`,
    });
  }
});

test('only the server needs the two keys, and the message says how to make them', () => {
  for (const key of ['ACCESS_TOKEN_SIGNING_KEY', 'EMAIL_CODE_HMAC_KEY']) {
    for (const env of [
      { ...ENV, [key]: undefined },
      { ...ENV, [key]: '' },
    ]) {
      assert.throws(() => environment('server', env), {
        message: `${key} is not set. Run \`npm run auth:keys\` once.`,
      });
      for (const name of ['migrate', 'test', 'test-email', 'prepare']) environment(name, env);
    }
  }
});

test('only one command builds the development email adapter', () => {
  const withEmail = Object.keys(COMMANDS).filter((name) =>
    COMMANDS[name].cargo.includes('dev-email'),
  );
  assert.deepEqual(withEmail, ['test-email']);
});

test('no password is an argument', () => {
  const args = Object.values(COMMANDS).flatMap(({ first = [], cargo }) => [...first, ...cargo]);
  assert.ok(args.every((arg) => !/password|key|postgres:\/\//i.test(arg)));
});
