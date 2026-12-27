// Tests the real password mechanism against the running container.
//
//   npm run db:roles:test
//
// Changes the passwords of the two roles, and always sets them back to those in .env.
import assert from 'node:assert/strict';
import { spawn, spawnSync } from 'node:child_process';
import { once } from 'node:events';
import { readFileSync } from 'node:fs';
import { after, test } from 'node:test';
import { setTimeout as sleep } from 'node:timers/promises';

import {
  COMPOSE,
  ROOT,
  checkLogins,
  createRoles,
  inContainer,
  passwordFile,
  readPasswords,
} from './roles.mjs';

const REAL = readPasswords(process.env);
// Every character that means something to a shell, to SQL or in a password file.
const AWKWARD = [`m:\\ '"$HOME\`id\` %;1`, `a:\\ '"$(id) \\: #&|2`];

const leftovers = () => inContainer('ls -A /dev/shm | grep bullion-pgpass || true').output;

async function until(condition) {
  for (let tries = 0; !condition(); tries += 1) {
    assert.ok(tries < 40, 'waited too long');
    await sleep(100);
  }
}

after(() => {
  createRoles(REAL);
  checkLogins(REAL);
});

test('both roles can log in, also after a repetition and with awkward passwords', () => {
  for (const passwords of [REAL, REAL, AWKWARD]) {
    createRoles(passwords);
    checkLogins(passwords);
    assert.equal(leftovers(), '');
  }
});

test('a wrong password is refused, not shown, and leaves no file behind', () => {
  createRoles(REAL);
  for (const wrong of [
    ['not-the-migrator-password', REAL[1]],
    [REAL[0], 'not-the-app-password'],
  ]) {
    assert.throws(
      () => checkLogins(wrong),
      (error) => {
        assert.match(error.message, /password authentication failed/);
        for (const password of [...wrong, ...REAL]) {
          assert.ok(!error.message.includes(password));
        }
        return true;
      },
    );
    assert.equal(leftovers(), '');
  }
});

test('the password file is private, and is removed if the caller is interrupted', async () => {
  const script = readFileSync(new URL('./check-login.sh', import.meta.url), 'utf8');
  const caller = spawn('docker', [...COMPOSE, 'exec', '-T', 'postgres', 'sh', '-c', script], {
    cwd: ROOT,
    stdio: ['pipe', 'ignore', 'ignore'],
  });
  const ended = once(caller, 'exit');
  // The input stays open, so the script waits with its file in place.
  caller.stdin.write(passwordFile(REAL));
  await until(() => leftovers() !== '');
  assert.match(inContainer('stat -c "%a %U" /dev/shm/bullion-pgpass.*').output, /^600 root$/);
  assert.equal(caller.exitCode, null);
  caller.kill('SIGKILL');
  await ended;
  await until(() => leftovers() === '');
});

test('PostgreSQL stores verifiers, and its log has no password', () => {
  createRoles(AWKWARD);
  const stored = inContainer(
    `psql -X -At -U "$POSTGRES_USER" -d "$POSTGRES_DB" -c "SELECT rolpassword FROM pg_authid WHERE rolname LIKE 'bullion\\_%'"`,
  );
  assert.equal(stored.output.match(/^SCRAM-SHA-256\$4096:/gm).length, 2, stored.output);

  // A failing statement is what PostgreSQL logs in full.
  const broken = (command, input) => inContainer(command, `${input}\nSELECT broken;\n`);
  assert.throws(() => createRoles(AWKWARD, broken), /column "broken" does not exist/);
  const log = spawnSync('docker', [...COMPOSE, 'logs', 'postgres'], {
    cwd: ROOT,
    encoding: 'utf8',
  });
  const text = log.stdout + log.stderr;
  assert.match(text, /column "broken" does not exist/);
  for (const password of [...AWKWARD, ...REAL]) assert.ok(!text.includes(password));
});
