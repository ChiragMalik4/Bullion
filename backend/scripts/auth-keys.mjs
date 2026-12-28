// Adds the keys for access tokens and email codes to .env, for local development only.
//
//   npm run auth:keys
//
// In production, keys come from the secret store of the platform, never from this command.
//
// - A key that is already there is never changed, and no value is ever printed.
// - .env is never opened for writing. The new content is written to another file, which then
//   takes its place in one step. Until the result has been checked, a backup of the original
//   exists. After an interruption, the next run cleans up, or stops if something is missing.
// - All three files can be read by the current user and the administrators only.
import { spawnSync } from 'node:child_process';
import { randomBytes } from 'node:crypto';
import {
  chmodSync,
  closeSync,
  existsSync,
  fsyncSync,
  lstatSync,
  openSync,
  readFileSync,
  renameSync,
  statSync,
  unlinkSync,
  writeSync,
} from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';

const ROOT = join(dirname(fileURLToPath(import.meta.url)), '..', '..');

/** Each is 32 random bytes in base64url. For the first, they are the Ed25519 private key. */
export const KEYS = ['ACCESS_TOKEN_SIGNING_KEY', 'EMAIL_CODE_HMAC_KEY'];

export const WARNING =
  'Close every editor that has .env open. Unsaved or simultaneous edits can be lost.';

export const ENV = '.env';
export const NEW = '.env.auth-keys.tmp';
export const BACKUP = '.env.auth-keys.backup';

const COMMENT = '# Made by `npm run auth:keys`, for local development only. Never commit them.';

/** The names from KEYS that the content sets, also to nothing. A comment sets nothing. */
export function namesIn(content) {
  const text = content.toString('utf8');
  return KEYS.filter((name) =>
    new RegExp(`^[ \\t]*(export[ \\t]+)?${name}[ \\t]*=`, 'm').test(text),
  );
}

/** The content with the missing keys at its end. Every byte that was there stays. */
export function withKeys(content, names, makeKey) {
  const isWindows = content.includes('\r\n');
  const lines = [COMMENT, ...names.map((name) => `${name}=${makeKey()}`)];
  const separator = content.length === 0 || content.at(-1) === 10 ? '' : '\n';
  const text = separator + '\n' + lines.join('\n') + '\n';
  return Buffer.concat([content, Buffer.from(isWindows ? text.replaceAll('\n', '\r\n') : text)]);
}

function windowsTool(name) {
  return join(process.env.SystemRoot ?? 'C:\\Windows', 'System32', name);
}

function runTool(program, args) {
  const { status, stdout } = spawnSync(program, args, { encoding: 'utf8', windowsHide: true });
  return status === 0 ? stdout : undefined;
}

let ownSid;
/** The current user, the system and the administrators, who can read every file anyway. */
function allowedSids() {
  ownSid ??= /S-1-[\d-]+/.exec(
    runTool(windowsTool('whoami.exe'), ['/user', '/fo', 'csv', '/nh']) ?? '',
  )?.[0];
  if (!ownSid) throw new Error('The current user cannot be determined.');
  return [ownSid, 'S-1-5-18', 'S-1-5-32-544'];
}

/** Lets nobody else read the file. Its content does not change. */
export function protect(path) {
  if (process.platform !== 'win32') {
    chmodSync(path, 0o600);
    if ((statSync(path).mode & 0o077) === 0) return;
  } else {
    const grants = allowedSids().map((sid) => `*${sid}:F`);
    // Removes what was inherited, then every other explicit entry.
    const icacls = windowsTool('icacls.exe');
    const isDone =
      runTool(icacls, [path, '/reset', '/q']) !== undefined &&
      runTool(icacls, [path, '/inheritance:r', '/grant:r', ...grants, '/q']) !== undefined;
    if (isDone) return;
  }
  throw new Error(`The permissions of ${path} cannot be restricted. Nothing was added.`);
}

/** Creates the file, and protects it before the first secret is in it. */
function writeNew(path, content, atStep, step) {
  const file = openSync(path, 'wx', 0o600);
  try {
    protect(path);
    const half = content.length >> 1;
    writeAll(file, content.subarray(0, half));
    atStep(`half ${step}`);
    writeAll(file, content.subarray(half));
    fsyncSync(file);
  } finally {
    closeSync(file);
  }
  if (!readFileSync(path).equals(content)) throw new Error(`${path} was not written correctly.`);
  atStep(step);
}

function writeAll(file, content) {
  for (let done = 0; done < content.length;) done += writeSync(file, content, done);
}

function removeIfThere(path) {
  if (existsSync(path)) unlinkSync(path);
}

/** Removes the files of an interrupted run, if .env still has everything that it had. */
function cleanUp(paths) {
  if (!existsSync(paths.backup) && !existsSync(paths.next)) return false;
  if (existsSync(paths.backup)) {
    const env = existsSync(paths.env) ? readFileSync(paths.env) : undefined;
    const backup = readFileSync(paths.backup);
    if (!env?.subarray(0, backup.length).equals(backup)) {
      throw new Error(
        `An earlier run was interrupted, and ${ENV} no longer has everything that is in ${BACKUP}.\n` +
          `Nothing was changed. Compare the two files. To restore the original, rename ${BACKUP} to ${ENV}.\n` +
          `If ${ENV} is right, delete ${BACKUP}. Then run this command again.`,
      );
    }
  }
  removeIfThere(paths.next);
  removeIfThere(paths.backup);
  return true;
}

/**
 * Adds the missing keys to .env in the folder. `atStep` is called after each step, so that a
 * test can interrupt it. Returns names only.
 */
export function addKeys(folder, { atStep = () => {}, makeKey } = {}) {
  makeKey ??= () => randomBytes(32).toString('base64url');
  const paths = { env: join(folder, ENV), next: join(folder, NEW), backup: join(folder, BACKUP) };
  const wasInterrupted = cleanUp(paths);
  if (!existsSync(paths.env)) {
    throw new Error(`There is no ${ENV}. Copy .env.example to ${ENV} and change its values first.`);
  }
  // Replacing a link would not change the file that it points to.
  if (!lstatSync(paths.env).isFile()) throw new Error(`${ENV} is not a normal file.`);

  protect(paths.env);
  const original = readFileSync(paths.env);
  const kept = namesIn(original);
  const added = KEYS.filter((name) => !kept.includes(name));
  if (added.length === 0) return { added, kept, wasInterrupted };

  const content = withKeys(original, added, makeKey);
  try {
    writeNew(paths.backup, original, atStep, 'backup');
    writeNew(paths.next, content, atStep, 'new file');
    if (!readFileSync(paths.env).equals(original)) {
      throw new Error(
        `${ENV} was changed at the same time. That change is kept, no key was added.`,
      );
    }
    atStep('before the swap');
    renameSync(paths.next, paths.env);
  } catch (error) {
    // .env has not been touched, so neither file is needed.
    removeIfThere(paths.next);
    removeIfThere(paths.backup);
    if (error.syscall !== 'rename') throw error;
    throw new Error(
      `${ENV} cannot be replaced (${error.code}). It is unchanged. Close the programs that use it and try again.`,
    );
  }
  atStep('swap');
  if (!readFileSync(paths.env).equals(content)) {
    throw new Error(
      `${ENV} is not what was written. The original is in ${BACKUP}. Rename it to ${ENV} to restore it.`,
    );
  }
  atStep('check');
  unlinkSync(paths.backup);
  return { added, kept, wasInterrupted };
}

/** Refuses to put secrets where Git could find them. */
export function checkGit(folder) {
  const git = (...args) => spawnSync('git', args, { cwd: folder, encoding: 'utf8' }).status;
  for (const name of [ENV, NEW, BACKUP]) {
    if (git('check-ignore', '--quiet', '--no-index', name) !== 0) {
      throw new Error(`Git does not ignore ${name}, or cannot be asked. Nothing was changed.`);
    }
    if (git('ls-files', '--error-unmatch', name) !== 1) {
      throw new Error(
        `Git tracks ${name}. Remove it from the repository first. Nothing was changed.`,
      );
    }
  }
}

if (import.meta.url === pathToFileURL(process.argv[1] ?? '').href) {
  console.log(`${WARNING}\n`);
  try {
    checkGit(ROOT);
    const { added, kept, wasInterrupted } = addKeys(ROOT);
    if (wasInterrupted) console.log('Removed the files of an interrupted run.');
    for (const name of kept) console.log(`${name}: already there, not changed.`);
    for (const name of added) console.log(`${name}: added.`);
    console.log('Only you and the administrators of this computer can read .env.');
  } catch (error) {
    console.error(error.message);
    process.exitCode = 1;
  }
}
