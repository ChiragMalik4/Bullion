// Uses folders of its own with invented values, never the real .env.
import assert from 'node:assert/strict';
import { spawn, spawnSync } from 'node:child_process';
import {
  appendFileSync,
  chmodSync,
  existsSync,
  mkdtempSync,
  readFileSync,
  readdirSync,
  rmSync,
  statSync,
  symlinkSync,
  unlinkSync,
  writeFileSync,
} from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { after, test } from 'node:test';

import { BACKUP, ENV, KEYS, NEW, WARNING, addKeys, checkGit, namesIn } from './auth-keys.mjs';

const SCRIPT = join(import.meta.dirname, 'auth-keys.mjs');
const IS_WINDOWS = process.platform === 'win32';
const ORIGINAL = Buffer.from('# mine é\nPOSTGRES_PORT=5432\nDATABASE_PASSWORD=a b#c\n');

const folders = [];
after(() => folders.forEach((folder) => rmSync(folder, { recursive: true, force: true })));

function folder(content = ORIGINAL) {
  const path = mkdtempSync(join(tmpdir(), 'bullion-auth-keys-'));
  folders.push(path);
  if (content !== undefined) writeFileSync(join(path, ENV), content);
  return path;
}

const read = (path, name = ENV) => readFileSync(join(path, name));
const files = (path) => readdirSync(path).sort();

/** The values of the keys, as Node reads the file for the server. */
function keysOf(path) {
  const print = `console.log(JSON.stringify(${JSON.stringify(KEYS)}.map((k) => process.env[k])))`;
  const env = Object.fromEntries(Object.entries(process.env).filter(([k]) => !KEYS.includes(k)));
  const args = [`--env-file=${join(path, ENV)}`, '-e', print];
  return JSON.parse(spawnSync(process.execPath, args, { env, encoding: 'utf8' }).stdout);
}

/** Runs addKeys in another process, which kills itself after a step. */
function interrupt(path, step) {
  const code = `
    const { addKeys } = await import(${JSON.stringify(new URL('./auth-keys.mjs', import.meta.url))});
    addKeys(${JSON.stringify(path)}, {
      atStep: (step) => step === ${JSON.stringify(step)} && process.kill(process.pid, 'SIGKILL'),
    });
    process.exit(99);`;
  const { status } = spawnSync(process.execPath, ['--input-type=module', '-e', code]);
  assert.notEqual(status, 99, `it did not stop at: ${step}`);
  assert.notEqual(status, 0);
}

function assertProtected(path) {
  if (!IS_WINDOWS) {
    assert.equal(statSync(path).mode & 0o777, 0o600, path);
    return;
  }
  const script = '(Get-Acl -LiteralPath $env:FILE).Sddl';
  const env = { ...process.env, FILE: path };
  const args = ['-NoProfile', '-NonInteractive', '-Command', script];
  const { stdout } = spawnSync('powershell.exe', args, { env, encoding: 'utf8' });
  // Protected against inheritance, and exactly three entries with full access.
  assert.match(stdout, /D:P/, path);
  const entries = [...stdout.matchAll(/\((A|D);([^;]*);([^;]*);;;([^)]*)\)/g)];
  assert.equal(entries.length, 3, stdout);
  assert.ok(
    entries.every(([, kind, , rights]) => kind === 'A' && rights === 'FA'),
    stdout,
  );
  const who = entries.map(([, , , , sid]) => sid);
  assert.ok(who.includes('SY') && who.includes('BA'), stdout);
}

test('adds both keys and keeps every byte', () => {
  const path = folder();
  assert.deepEqual(addKeys(path), { added: KEYS, kept: [], wasInterrupted: false });
  assert.deepEqual(read(path).subarray(0, ORIGINAL.length), ORIGINAL);
  const keys = keysOf(path);
  for (const key of keys) assert.equal(Buffer.from(key, 'base64url').length, 32);
  assert.notEqual(keys[0], keys[1]);
  assert.deepEqual(files(path), [ENV]);
  assertProtected(join(path, ENV));
});

test('a second run changes nothing', () => {
  const path = folder();
  addKeys(path);
  const first = read(path);
  assert.deepEqual(addKeys(path), { added: [], kept: KEYS, wasInterrupted: false });
  assert.deepEqual(read(path), first);
});

test('an existing key is kept, also an empty one, and only the other is added', () => {
  for (const line of [
    'ACCESS_TOKEN_SIGNING_KEY=mine',
    'ACCESS_TOKEN_SIGNING_KEY=',
    '  export ACCESS_TOKEN_SIGNING_KEY = "mine"',
  ]) {
    const content = Buffer.from(`A=1\r\n${line}\r\nB=2`);
    const path = folder(content);
    assert.deepEqual(addKeys(path).added, ['EMAIL_CODE_HMAC_KEY']);
    const after = read(path);
    assert.deepEqual(after.subarray(0, content.length), content);
    assert.equal(after.toString().match(/ACCESS_TOKEN_SIGNING_KEY/g).length, 1);
    // The file keeps its kind of line endings, and the last line stays a line of its own.
    assert.ok(!after.toString().replaceAll('\r\n', '').includes('\n'));
    assert.match(after.toString(), /\r\nB=2\r\n/);
  }
});

test('a comment and another name are not the key', () => {
  assert.deepEqual(namesIn('# ACCESS_TOKEN_SIGNING_KEY=x\nMY_EMAIL_CODE_HMAC_KEY=y\n'), []);
  const path = folder(Buffer.from('# ACCESS_TOKEN_SIGNING_KEY=\n# EMAIL_CODE_HMAC_KEY=\n'));
  assert.deepEqual(addKeys(path).added, KEYS);
});

test('an interruption at any step before the swap leaves the original', () => {
  for (const step of ['half backup', 'backup', 'half new file', 'new file', 'before the swap']) {
    const path = folder();
    interrupt(path, step);
    assert.deepEqual(read(path), ORIGINAL, step);
    const left = files(path).filter((name) => name !== ENV);
    assert.ok(left.length > 0, step);
    for (const name of left) assertProtected(join(path, name));
    const { added, wasInterrupted } = addKeys(path);
    assert.deepEqual([added, wasInterrupted], [KEYS, true], step);
    assert.deepEqual(files(path), [ENV], step);
  }
});

test('an interruption after the swap leaves the complete new file', () => {
  for (const step of ['swap', 'check']) {
    const path = folder();
    interrupt(path, step);
    const keys = keysOf(path);
    assert.deepEqual(read(path, BACKUP), ORIGINAL);
    appendFileSync(join(path, ENV), 'LATER=1\n');
    assert.deepEqual(addKeys(path), { added: [], kept: KEYS, wasInterrupted: true });
    assert.deepEqual(keysOf(path), keys);
    assert.ok(read(path).toString().endsWith('LATER=1\n'));
    assert.deepEqual(files(path), [ENV]);
  }
});

test('the backup is kept if .env was damaged or is gone', () => {
  const path = folder();
  const atStep = (step) => step === 'swap' && writeFileSync(join(path, ENV), 'damaged');
  assert.throws(() => addKeys(path, { atStep }), /original is in \.env\.auth-keys\.backup/);
  assert.deepEqual(read(path, BACKUP), ORIGINAL);
  assert.throws(() => addKeys(path), /interrupted/);
  assert.equal(read(path).toString(), 'damaged');
  unlinkSync(join(path, ENV));
  assert.throws(() => addKeys(path), /interrupted/);
  assert.deepEqual(files(path), [BACKUP]);
  assert.deepEqual(read(path, BACKUP), ORIGINAL);
});

test('a simultaneous edit is kept', () => {
  const path = folder();
  const atStep = (step) => step === 'new file' && appendFileSync(join(path, ENV), 'EDIT=1\n');
  assert.throws(() => addKeys(path, { atStep }), /changed at the same time/);
  assert.equal(read(path).toString(), `${ORIGINAL}EDIT=1\n`);
  assert.deepEqual(files(path), [ENV]);
});

test('a missing file and a link are refused', () => {
  const path = folder();
  unlinkSync(join(path, ENV));
  assert.throws(() => addKeys(path), /There is no \.env/);
  assert.deepEqual(files(path), []);
  // Making a link needs a special right on Windows.
  if (IS_WINDOWS) return;
  const target = join(folder(), ENV);
  symlinkSync(target, join(path, ENV));
  assert.throws(() => addKeys(path), /not a normal file/);
  assert.deepEqual(readFileSync(target), ORIGINAL);
});

test('on Windows, a read-only file is not replaced', { skip: !IS_WINDOWS }, () => {
  const path = folder();
  chmodSync(join(path, ENV), 0o444);
  assert.throws(() => addKeys(path), /cannot be replaced|cannot be restricted/);
  assert.deepEqual(read(path), ORIGINAL);
  assert.deepEqual(files(path), [ENV]);
  chmodSync(join(path, ENV), 0o666);
});

test(
  'on Windows, a file that a program holds open is not replaced',
  { skip: !IS_WINDOWS },
  async () => {
    const path = folder();
    const script =
      "$f = [IO.File]::Open($env:FILE, 'Open', 'Read', 'Read'); 'open'; [Console]::In.ReadLine(); $f.Close()";
    const env = { ...process.env, FILE: join(path, ENV) };
    const holder = spawn('powershell.exe', ['-NoProfile', '-Command', script], { env });
    await new Promise((resolve) => holder.stdout.once('data', resolve));
    try {
      assert.throws(() => addKeys(path), /cannot be replaced \(E/);
      assert.deepEqual(read(path), ORIGINAL);
      assert.deepEqual(files(path), [ENV]);
    } finally {
      const closed = new Promise((resolve) => holder.once('exit', resolve));
      holder.stdin.end('\n');
      await closed;
    }
    assert.deepEqual(addKeys(path).added, KEYS);
  },
);

test('a reader sees the old or the new file, never a part', async () => {
  const path = folder(Buffer.concat([ORIGINAL, Buffer.alloc(200_000, 'x')]));
  const code = `
    const { readFileSync } = require('node:fs');
    const seen = new Set(); let reads = 0;
    process.stdout.write('ready');
    const end = Date.now() + 2500;
    while (Date.now() < end) {
      seen.add(readFileSync(process.env.FILE).length); reads += 1;
    }
    process.stdout.write(JSON.stringify([reads, ...seen]));`;
  const env = { ...process.env, FILE: join(path, ENV) };
  const reader = spawn(process.execPath, ['-e', code], { env });
  let output = '';
  reader.stdout.on('data', (data) => (output += data));
  while (!output.startsWith('ready')) await new Promise((resolve) => setTimeout(resolve, 5));
  const before = read(path).length;
  // On Windows, a reader can make the swap fail. The original then stays.
  for (let tries = 0; tries < 200 && namesIn(read(path)).length === 0; tries += 1) {
    try {
      addKeys(path);
    } catch (error) {
      assert.match(error.message, /cannot be replaced/);
    }
  }
  const [code_] = await new Promise((resolve) => reader.once('exit', (...all) => resolve(all)));
  assert.equal(code_, 0, 'the file was missing for a moment');
  const [reads, ...lengths] = JSON.parse(output.slice('ready'.length));
  assert.ok(reads > 100);
  assert.ok(
    lengths.every((length) => [before, read(path).length].includes(length)),
    `${lengths}`,
  );
  assert.deepEqual(namesIn(read(path)), KEYS);
});

test('secrets need a repository that ignores all three files', () => {
  const path = folder();
  const git = (...args) => assert.equal(spawnSync('git', args, { cwd: path }).status, 0, args[0]);
  assert.throws(() => checkGit(path), /Git does not ignore \.env/);
  git('init', '--quiet');
  assert.throws(() => checkGit(path), /Git does not ignore \.env,/);
  writeFileSync(join(path, '.gitignore'), '.env\n');
  assert.throws(() => checkGit(path), /does not ignore \.env\.auth-keys\.tmp/);
  writeFileSync(join(path, '.gitignore'), '.env\n.env.*\n!.env.example\n');
  checkGit(path);
  git('add', '--force', ENV);
  assert.throws(() => checkGit(path), /Git tracks \.env/);
});

test('this repository ignores all three files', () => {
  checkGit(join(import.meta.dirname, '..', '..'));
});

test('the source prints a warning first and never a value', () => {
  const source = readFileSync(SCRIPT, 'utf8');
  const main = source.slice(source.indexOf('if (import.meta.url'));
  assert.ok(main.indexOf('WARNING') < main.indexOf('addKeys('));
  assert.match(WARNING, /Close every editor/);
  const result = addKeys(folder());
  assert.deepEqual(Object.keys(result), ['added', 'kept', 'wasInterrupted']);
  assert.ok(result.added.every((name) => KEYS.includes(name)));
  assert.ok(!existsSync(join(tmpdir(), NEW)));
});
