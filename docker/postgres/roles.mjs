// Creates the database roles in the local container and checks that both can log in.
//
//   npm run db:roles
//
// How the passwords are handled:
// - They are read from the environment and never appear in an argument, message or file on
//   this computer.
// - PostgreSQL receives only SCRAM verifiers, so a password cannot reach its log.
// - The administrator connects over the socket in the container, which needs no password.
// - The login check needs the passwords. It gets them as a temporary PGPASSFILE; see
//   check-login.sh.
import { spawnSync } from 'node:child_process';
import { createHash, createHmac, pbkdf2Sync, randomBytes } from 'node:crypto';
import { readFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';

const HERE = dirname(fileURLToPath(import.meta.url));
export const ROOT = join(HERE, '..', '..');
export const COMPOSE = ['compose', '--env-file', '.env', '-f', 'docker/compose.yml'];

const ROLES = [
  { role: 'bullion_migrator', setting: 'MIGRATION_DATABASE_PASSWORD', name: 'migrator_verifier' },
  { role: 'bullion_app', setting: 'DATABASE_PASSWORD', name: 'app_verifier' },
];

/** Reads both passwords. The error names the setting, never the value. */
export function readPasswords(env) {
  const passwords = ROLES.map(({ setting }) => {
    const password = env[setting];
    if (!password) throw new Error(`${setting} is not set. Add it to .env; see .env.example.`);
    // Other characters would need the normalisation of RFC 4013 before they are hashed.
    if (!/^[\x20-\x7e]+$/.test(password)) {
      throw new Error(`${setting} may contain only printable ASCII characters.`);
    }
    return password;
  });
  if (passwords[0] === passwords[1]) {
    throw new Error(`${ROLES[0].setting} and ${ROLES[1].setting} must be different.`);
  }
  return passwords;
}

/** What PostgreSQL stores for a password (RFC 5802, RFC 7677). */
export function scramVerifier(password, salt = randomBytes(16), iterations = 4096) {
  const hmac = (key, text) => createHmac('sha256', key).update(text).digest();
  const salted = pbkdf2Sync(password, salt, iterations, 32, 'sha256');
  const stored = createHash('sha256').update(hmac(salted, 'Client Key')).digest('base64');
  const server = hmac(salted, 'Server Key').toString('base64');
  return `SCRAM-SHA-256$${iterations}:${salt.toString('base64')}$${stored}:${server}`;
}

/** The content of a PostgreSQL password file for both roles. */
export function passwordFile(passwords) {
  const escaped = passwords.map((password) => password.replace(/[\\:]/g, '\\$&'));
  return ROLES.map(({ role }, i) => `*:*:*:${role}:${escaped[i]}\n`).join('');
}

/** Runs a shell command in the container. Only `input` may contain anything secret. */
export function inContainer(command, input = '') {
  const args = [...COMPOSE, 'exec', '-T', 'postgres', 'sh', '-c', command];
  const run = spawnSync('docker', args, { cwd: ROOT, input, encoding: 'utf8' });
  if (run.error) throw new Error(`docker cannot be run: ${run.error.code}`);
  return { ok: run.status === 0, output: (run.stdout + run.stderr).trim() };
}

export function createRoles(passwords, run = inContainer) {
  const variables = ROLES.map(({ name }, i) => `\\set ${name} '${scramVerifier(passwords[i])}'\n`);
  const sql = variables.join('') + readFileSync(join(HERE, 'roles.sql'), 'utf8');
  const psql = 'exec psql -X -q -v ON_ERROR_STOP=1 -U "$POSTGRES_USER" -d "$POSTGRES_DB" -f -';
  const result = run(psql, sql);
  if (!result.ok) throw new Error(`the roles could not be created.\n${result.output}`);
}

export function checkLogins(passwords, run = inContainer) {
  const result = run(readFileSync(join(HERE, 'check-login.sh'), 'utf8'), passwordFile(passwords));
  if (!result.ok) throw new Error(`a role cannot log in.\n${result.output}`);
}

if (import.meta.url === pathToFileURL(process.argv[1] ?? '').href) {
  try {
    const passwords = readPasswords(process.env);
    createRoles(passwords);
    checkLogins(passwords);
    console.log('The roles bullion_migrator and bullion_app exist and can log in.');
  } catch (error) {
    console.error(`db:roles failed: ${error.message}`);
    process.exitCode = 1;
  }
}
