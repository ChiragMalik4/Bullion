// Runs a backend program with the settings of .env, but only those that it needs. The
// server therefore never receives the password of the migration role (ADR-0009).
//
//   node --env-file=.env backend/scripts/dev.mjs server | migrate | test | test-email | prepare [arguments]
//
// Passwords are passed on in the environment, never as arguments.
import { spawn, spawnSync } from 'node:child_process';
import { dirname, join } from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';
import { KEYS } from './auth-keys.mjs';

const BACKEND = join(dirname(fileURLToPath(import.meta.url)), '..');

const TESTS = ['--package', 'infrastructure', '--package', 'server', '--test', 'postgres'];

const EMAIL = ['--features', 'dev-email'];

/** What each command runs, and which passwords and keys it gets. */
export const COMMANDS = {
  server: {
    cargo: ['run', '--package', 'server', '--bin', 'server'],
    passwords: ['DATABASE_PASSWORD'],
    keys: ['ACCESS_TOKEN_SIGNING_KEY', 'ACCESS_TOKEN_EXTRA_PUBLIC_KEYS', 'EMAIL_CODE_HMAC_KEY'],
  },
  migrate: {
    cargo: ['run', '--package', 'server', '--bin', 'migrate'],
    passwords: ['MIGRATION_DATABASE_PASSWORD'],
  },
  test: {
    cargo: ['test', '--locked', ...TESTS, '--', '--ignored'],
    passwords: ['DATABASE_PASSWORD', 'MIGRATION_DATABASE_PASSWORD'],
    url: 'bullion_test',
  },
  // What only a program with the development email adapter can do.
  'test-email': {
    cargo: ['test', '--locked', ...TESTS.slice(2), ...EMAIL, '--', '--ignored', 'codes::'],
    passwords: ['DATABASE_PASSWORD', 'MIGRATION_DATABASE_PASSWORD'],
    url: 'bullion_test',
  },
  // The migrations go to a scratch database first: the queries of a new migration do not
  // compile before their metadata exists, and neither does the migration command.
  prepare: {
    first: ['sqlx', 'database', 'reset', '-y', '--source', 'migrations'],
    cargo: ['sqlx', 'prepare', '--workspace'],
    passwords: [],
    url: 'bullion_prepare',
  },
};

const SECRETS = [
  'DATABASE_PASSWORD',
  'MIGRATION_DATABASE_PASSWORD',
  'DATABASE_URL',
  ...COMMANDS.server.keys,
];

/** The environment for a command, without the passwords and keys that it does not need. */
export function environment(name, env) {
  const { passwords, keys = [], url } = COMMANDS[name];
  // The tools of SQLx would also follow PGHOST and its relatives. The server refuses the ones
  // that matter, so it must see them.
  const isHidden = (key) =>
    key.startsWith('POSTGRES_') || SECRETS.includes(key) || (url && key.startsWith('PG'));
  const result = Object.fromEntries(Object.entries(env).filter(([key]) => !isHidden(key)));
  const needed = url ? [...new Set([...passwords, 'MIGRATION_DATABASE_PASSWORD'])] : passwords;
  for (const key of needed) {
    if (!env[key]) throw new Error(`${key} is not set. Add it to .env; see .env.example.`);
  }
  for (const key of passwords) result[key] = env[key];
  for (const key of KEYS) {
    if (keys.includes(key) && !env[key]) {
      throw new Error(`${key} is not set. Run \`npm run auth:keys\` once.`);
    }
  }
  // The server checks them. The other one is optional, but must not be empty.
  for (const key of keys) if (env[key] !== undefined) result[key] = env[key];
  result.DATABASE_PORT = env.DATABASE_PORT ?? env.POSTGRES_PORT ?? '5432';
  result.DATABASE_NAME = env.DATABASE_NAME ?? env.POSTGRES_DB ?? 'bullion';
  if (url) {
    const password = encodeURIComponent(env.MIGRATION_DATABASE_PASSWORD);
    result.DATABASE_URL = `postgres://bullion_migrator:${password}@127.0.0.1:${result.DATABASE_PORT}/${url}`;
  }
  return result;
}

if (import.meta.url === pathToFileURL(process.argv[1] ?? '').href) {
  const [name, ...rest] = process.argv.slice(2);
  try {
    if (!Object.hasOwn(COMMANDS, name ?? '')) {
      throw new Error(`the command must be one of: ${Object.keys(COMMANDS).join(', ')}`);
    }
    const env = environment(name, process.env);
    const { first, cargo: args } = COMMANDS[name];
    const options = { cwd: BACKEND, env, stdio: 'inherit' };
    if (first && spawnSync('cargo', first, options).status !== 0) {
      throw new Error(`cargo ${first.join(' ')} failed`);
    }
    const cargo = spawn('cargo', [...args, ...rest], options);
    // The program receives Ctrl-C too and decides itself how it stops.
    process.on('SIGINT', () => {});
    process.on('SIGTERM', () => cargo.kill('SIGTERM'));
    cargo.on('error', (error) => {
      console.error(`cargo cannot be run: ${error.code}`);
      process.exitCode = 1;
    });
    cargo.on('exit', (code) => {
      process.exitCode = code ?? 1;
    });
  } catch (error) {
    console.error(error.message);
    process.exitCode = 1;
  }
}
