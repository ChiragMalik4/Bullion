// Verifies that no program that could be deployed can write email codes to files (OQ-101).
//
//   npm run check:release
//
// 1. Cargo must refuse every such build, whichever safeguard is left.
// 2. The real release programs must not contain the adapter, and a debug build with the
//    feature must, or the search would prove nothing.
// 3. The release server must refuse the setting and leave no folder behind.
import { spawnSync } from 'node:child_process';
import { existsSync, readFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const BACKEND = join(dirname(fileURLToPath(import.meta.url)), '..');
const FOLDER = join(BACKEND, '..', 'dev-mail');
const MARKER = 'bullion-development-email';
const EXE = process.platform === 'win32' ? '.exe' : '';

const failures = [];
function expect(isTrue, what) {
  console.log(`${isTrue ? 'ok    ' : 'FAILED'} ${what}`);
  if (!isTrue) failures.push(what);
}

function run(program, args, env = {}) {
  const options = { cwd: BACKEND, env: { ...process.env, ...env }, encoding: 'utf8' };
  const { error, status, stdout, stderr } = spawnSync(program, args, options);
  if (error) throw error;
  return { status, output: stdout + stderr };
}

const FEATURE = ['--locked', '--package', 'infrastructure', '--features', 'dev-email'];
const BY_SCRIPT = 'the feature `dev-email` is only for debug builds';
const BY_COMPILER = 'the feature `dev-email` must never be part of a release build';

for (const [what, args, env, reason] of [
  ['a release build', ['--release'], {}, BY_SCRIPT],
  [
    'a release build with debug assertions',
    ['--release'],
    { CARGO_PROFILE_RELEASE_DEBUG_ASSERTIONS: 'true' },
    BY_SCRIPT,
  ],
  // The build script lets this pass, so it shows that the compiler refuses it too.
  [
    'a build without debug assertions',
    [],
    { CARGO_PROFILE_DEV_DEBUG_ASSERTIONS: 'false' },
    BY_COMPILER,
  ],
]) {
  const { status, output } = run('cargo', ['check', ...FEATURE, ...args], env);
  expect(status !== 0 && output.includes(reason), `${what} with the adapter is refused`);
}

const hasMarker = (profile, program) =>
  readFileSync(join(BACKEND, 'target', profile, program + EXE)).includes(MARKER);
const build = (...args) => {
  const { status, output } = run('cargo', ['build', '--locked', '--package', 'server', ...args]);
  if (status !== 0) throw new Error(output);
};

build('--features', 'dev-email', '--bin', 'server');
expect(hasMarker('debug', 'server'), 'a debug build with the feature contains the adapter');
build('--release');
for (const program of ['server', 'migrate']) {
  expect(!hasMarker('release', program), `the release program ${program} does not contain it`);
}

const existed = existsSync(FOLDER);
const { status, output } = run(join(BACKEND, 'target', 'release', 'server' + EXE), [], {
  EMAIL_SENDER: 'dev-file',
  DATABASE_PASSWORD: 'not-the-password',
});
expect(
  status === 1 && output.includes('- EMAIL_SENDER: unknown value. Accepted: none'),
  'the release server refuses EMAIL_SENDER=dev-file',
);
expect(existsSync(FOLDER) === existed, 'and creates no folder for emails');

if (failures.length > 0) {
  console.error('\nThe release build is not safe to deploy.');
  process.exitCode = 1;
}
