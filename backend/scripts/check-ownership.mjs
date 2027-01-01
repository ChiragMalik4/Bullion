// Verifies the ownership rules of ADR-0008 that the compiler is supposed to enforce.
//
// Copies the backend sources to a temporary folder, adds stand-ins for the services to
// the `application` crate, and inserts calls that must not be possible. The check fails
// if a forbidden call compiles, if it is refused for another reason than expected, or if
// the valid stand-ins do not compile. The working tree is never changed.
//
// The probes must sit inside `application`, because the services will: tests outside the
// crate cannot show what code within it may do.
//
// Also verifies that `api` receives services only: its sources may not name a port, the
// approved providers or the access to a transaction (ARCHITECTURE §7.2). The compiler cannot
// refuse this, because the server needs the same types to be public.
import { spawnSync } from 'node:child_process';
import { cpSync, mkdtempSync, readFileSync, readdirSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { basename, dirname, join, relative } from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';

const BACKEND = join(dirname(fileURLToPath(import.meta.url)), '..');

const NO_METHOD = 'E0599';
const WRONG_TYPE = 'E0308';
const PRIVATE = 'E0624';
const MOVED = 'E0382';
const BORROWED = 'E0505';
const ABSENT = 'E0433';

/** `[rule, place, forbidden code, expected compiler error]` */
export const PROBES = [
  // OrderService: no trades, no account data for writing, no account management.
  ['OrderService opens the settlement handle', 'ORDER', 'tx.settlement().into_store();', PRIVATE],
  ['OrderService writes a trade', 'ORDER', 'tx.trade_history().insert(trade);', NO_METHOD],
  ['OrderService reaches the trade repository', 'ORDER', 'tx.trades();', NO_METHOD],
  ['OrderService writes the ledger', 'ORDER', 'tx.account().ledger();', NO_METHOD],
  ['OrderService writes a holding', 'ORDER', 'tx.account().holdings();', NO_METHOD],
  ['OrderService writes a portfolio', 'ORDER', 'tx.account().portfolios();', NO_METHOD],
  ['OrderService reaches the account store', 'ORDER', 'tx.store();', NO_METHOD],
  [
    'OrderService converts its transaction to SettlementStore',
    'ORDER',
    'let _: &mut dyn SettlementStore = &mut *tx;',
    WRONG_TYPE,
  ],
  [
    'OrderService converts its transaction to AccountStore',
    'ORDER',
    'let _: &mut dyn AccountStore = &mut *tx;',
    WRONG_TYPE,
  ],
  [
    'OrderService converts its reader to AccountStore',
    'ORDER',
    'let _: &mut dyn AccountStore = tx.account();',
    WRONG_TYPE,
  ],
  [
    'OrderService obtains an AccountUnitOfWork',
    'ORDER',
    'self.accounts.lock_for_management(id);',
    NO_METHOD,
  ],
  ['OrderService opens an account', 'ORDER', 'self.accounts.open_account();', NO_METHOD],
  ['OrderService resets a portfolio', 'ORDER', 'self.accounts.reset_portfolio();', NO_METHOD],
  [
    'OrderService converts its access to AccountManagement',
    'ORDER',
    'let _: Arc<dyn AccountManagement> = self.accounts.clone();',
    WRONG_TYPE,
  ],
  [
    'OrderService converts its access to AccountProvider',
    'ORDER',
    'let _: Arc<dyn AccountProvider> = self.accounts.clone();',
    WRONG_TYPE,
  ],

  // Handing over a transaction leaves no second way to use it, and no downcasting.
  [
    'A transaction is duplicated',
    'ORDER',
    'let _: Box<dyn OrderUnitOfWork> = tx.clone();',
    NO_METHOD,
  ],
  [
    'A transaction is prepared for downcasting',
    'ORDER',
    'let _: &mut dyn std::any::Any = &mut *tx;',
    WRONG_TYPE,
  ],
  [
    'Commit while settlement still has its handle',
    'BEFORE_COMMIT',
    'let access = tx.settlement(); let _ = tx.commit().await; pass_on(access); return Ok(());',
    BORROWED,
  ],
  [
    'Commit while a repository is in use',
    'BEFORE_COMMIT',
    'let orders = tx.orders(); let _ = tx.commit().await; let _ = orders.record_transition(order, event).await; return Ok(());',
    BORROWED,
  ],
  ['A repository is used after the commit', 'AFTER_COMMIT', 'tx.orders();', MOVED],
  ['Settlement starts after the commit', 'AFTER_COMMIT', 'tx.settlement();', MOVED],
  ['A transaction is committed twice', 'AFTER_COMMIT', 'let _ = tx.commit().await;', MOVED],
  ['Rollback after the commit', 'AFTER_COMMIT', 'let _ = tx.rollback().await;', MOVED],

  // SettlementService: no way to end the transaction, no orders.
  ['SettlementService commits', 'SETTLEMENT', 'store.commit();', NO_METHOD],
  ['SettlementService rolls back', 'SETTLEMENT', 'store.rollback();', NO_METHOD],
  ['SettlementService reaches orders', 'SETTLEMENT', 'store.orders();', NO_METHOD],
  ['Code outside the module opens a handle', 'HANDLE', 'access.into_store();', PRIVATE],

  // AccountProvider: only the account data it borrows.
  ['AccountProvider reaches trades', 'PROVIDER', 'store.trades();', NO_METHOD],
  ['AccountProvider reaches orders', 'PROVIDER', 'store.orders();', NO_METHOD],
  ['AccountProvider commits', 'PROVIDER', 'store.commit();', NO_METHOD],
  ['An order check writes the ledger', 'PROVIDER', 'reader.ledger();', NO_METHOD],
  ['A new account is committed by the provider', 'PROVIDER', 'new_account.commit();', NO_METHOD],
  ['The ledger is used before the account exists', 'PROVIDER', 'new_account.ledger();', NO_METHOD],

  // Account management and registration: no orders or trades.
  ['A reset reaches orders', 'RESET', 'tx.orders();', NO_METHOD],
  ['A reset settles', 'RESET', 'tx.settlement();', NO_METHOD],
  ['A reset reaches trades', 'RESET', 'tx.store().trades();', NO_METHOD],
  ['Registration reaches existing accounts', 'REGISTRATION', 'tx.store();', NO_METHOD],
  ['Registration reaches orders', 'REGISTRATION', 'tx.orders();', NO_METHOD],
  [
    'Registration creates a session before its user',
    'REGISTRATION',
    'tx.new_user().insert_session(session);',
    NO_METHOD,
  ],
  [
    'Registration creates a watchlist before its user',
    'REGISTRATION',
    'tx.new_user().insert_watchlist(watchlist);',
    NO_METHOD,
  ],
  [
    'Registration reads users in its transaction',
    'REGISTRATION',
    'tx.new_user().find_profile(user.id);',
    NO_METHOD,
  ],
  ['The account provider creates a user', 'PROVIDER', 'new_account.insert_user(user);', NO_METHOD],

  // Sessions: one locked session and nothing of an account. Only the login and the deletion see a
  // password hash.
  ['A refresh reaches an account', 'REFRESH', 'tx.store();', NO_METHOD],
  ['A refresh opens an account', 'REFRESH', 'tx.new_account();', NO_METHOD],
  ['A refresh reaches orders', 'REFRESH', 'tx.orders();', NO_METHOD],
  ['A refresh settles', 'REFRESH', 'tx.settlement();', NO_METHOD],
  ['A refresh ends another session', 'REFRESH', 'tx.end();', NO_METHOD],
  ['A refresh starts a session', 'REFRESH', 'tx.start();', NO_METHOD],
  ['A refresh stores a token after its commit', 'AFTER_REFRESH', 'tx.rotate(rotation);', MOVED],
  [
    'The session service reads a password hash',
    'SESSIONS',
    'self.store.find_credentials();',
    NO_METHOD,
  ],
  [
    'The session service converts its reader to CredentialReader',
    'SESSIONS',
    'let _: Arc<dyn CredentialReader> = self.reader.clone();',
    WRONG_TYPE,
  ],
  ['The reader of the list ends a session', 'SESSIONS', 'self.reader.end();', NO_METHOD],
  ['A login ends a session while it reads', 'LOGIN', 'self.credentials.end();', NO_METHOD],
  ['A login opens an account', 'LOGIN', 'self.sessions.open_account();', NO_METHOD],
  [
    'A login converts its store to AccountManagement',
    'LOGIN',
    'let _: Arc<dyn AccountManagement> = self.sessions.clone();',
    WRONG_TYPE,
  ],

  // Codes: each service can do the one thing its code is for, and nothing of an account.
  ['A verification replaces a password', 'VERIFICATION', 'tx.replace_password();', NO_METHOD],
  ['A verification ends a session', 'VERIFICATION', 'tx.end();', NO_METHOD],
  ['A verification reaches an account', 'VERIFICATION', 'tx.store();', NO_METHOD],
  [
    'A verification converts its store to ResetStore',
    'VERIFICATION_STORE',
    'let _: Arc<dyn ResetStore> = self.store.clone();',
    WRONG_TYPE,
  ],
  [
    'A verification reads a password hash',
    'VERIFICATION_STORE',
    'self.store.find_credentials();',
    NO_METHOD,
  ],
  ['A password reset verifies an address', 'PASSWORD_RESET', 'tx.confirm_address();', NO_METHOD],
  ['A password reset starts a session', 'PASSWORD_RESET', 'tx.start();', NO_METHOD],
  ['A password reset opens an account', 'PASSWORD_RESET', 'tx.new_account();', NO_METHOD],
  [
    'A password reset converts its store to SessionStore',
    'PASSWORD_RESET_STORE',
    'let _: Arc<dyn SessionStore> = self.store.clone();',
    WRONG_TYPE,
  ],
  // The task owns the transaction, the email and the place (M6-6).
  ['A request commits what it handed over', 'AFTER_HANDOVER', 'let _ = tx.commit().await;', MOVED],
  [
    'A request sends the email that it handed over',
    'AFTER_HANDOVER',
    'let _ = email.await;',
    MOVED,
  ],
  ['A request uses its place twice', 'AFTER_HANDOVER', 'drop(place);', MOVED],

  // Deletion and clean-up: each does one thing, and nobody else can do it (M7-1, M7-7).
  [
    'A deletion finds a user by address',
    'DELETION',
    'self.credentials.find_credentials();',
    NO_METHOD,
  ],
  [
    'A deletion converts its reader to CredentialReader',
    'DELETION',
    'let _: Arc<dyn CredentialReader> = self.credentials.clone();',
    WRONG_TYPE,
  ],
  ['A deletion starts a session', 'DELETION', 'self.users.start();', NO_METHOD],
  [
    'A deletion converts its port to SessionStore',
    'DELETION',
    'let _: Arc<dyn SessionStore> = self.users.clone();',
    WRONG_TYPE,
  ],
  ['A deletion locks an account', 'DELETION', 'self.users.lock_for_management(id);', NO_METHOD],
  [
    'A deletion converts its port to AccountManagement',
    'DELETION',
    'let _: Arc<dyn AccountManagement> = self.users.clone();',
    WRONG_TYPE,
  ],
  ['A deletion removes old records', 'DELETION', 'self.users.remove_batch();', NO_METHOD],
  [
    'A deletion converts its port to CleanUp',
    'DELETION',
    'let _: Arc<dyn CleanUp> = self.users.clone();',
    WRONG_TYPE,
  ],
  ['A login deletes a user', 'LOGIN', 'self.sessions.delete();', NO_METHOD],
  [
    'A login converts its store to UserDeletion',
    'LOGIN',
    'let _: Arc<dyn UserDeletion> = self.sessions.clone();',
    WRONG_TYPE,
  ],
  ['A login finds a hash by user', 'LOGIN', 'self.credentials.find_own();', NO_METHOD],
  ['The clean-up deletes a user', 'CLEAN_UP', 'self.records.delete();', NO_METHOD],
  [
    'The clean-up converts its port to UserDeletion',
    'CLEAN_UP',
    'let _: Arc<dyn UserDeletion> = self.records.clone();',
    WRONG_TYPE,
  ],
].map(([rule, place, code, error]) => ({ rule, place, code, error }));

/**
 * The contract tests need a way to open the settlement handle. It must not exist in a
 * normal build, so this probe is left out when `test-support` is enabled.
 */
export const NORMAL_BUILD_PROBES = [
  {
    rule: 'OrderService opens the handle with the access of the contract tests',
    place: 'ORDER',
    code: 'crate::settlement::contract::open(tx.settlement());',
    error: ABSENT,
  },
];

/**
 * Groups probes that one compilation can judge. The compiler looks for types only once every
 * name is known, and for moved and borrowed values only once everything else is right. It also
 * reports a moved value just once. So each of those probes needs a compilation of its own.
 */
export function batches(probes) {
  const alone = (p) => [MOVED, BORROWED, ABSENT].includes(p.error);
  return [probes.filter((p) => !alone(p)), ...probes.filter(alone).map((p) => [p])];
}

/** Replaces every marker with the probes for that place, and records where they went. */
export function insertProbes(file, source, probes) {
  const expected = [];
  const lines = [];
  for (const line of source.split(/\r?\n/)) {
    const place = /^\s*\/\/ PROBE (\w+)$/.exec(line)?.[1];
    if (!place) {
      lines.push(line);
      continue;
    }
    for (const probe of probes.filter((p) => p.place === place)) {
      lines.push(probe.code);
      expected.push({ ...probe, file, line: lines.length });
    }
  }
  return { source: lines.join('\n'), expected };
}

/** Compares the errors the compiler should report with those it did report. */
export function findProblems(expected, errors) {
  const problems = [];
  const at = (e) => `${e.file}:${e.line}`;
  for (const probe of expected) {
    const codes = errors.filter((e) => at(e) === at(probe)).map((e) => e.code);
    if (codes.length === 0) {
      problems.push(`not refused: ${probe.rule}`);
    } else if (codes.some((code) => code !== probe.error)) {
      problems.push(`refused with ${codes.join(', ')} instead of ${probe.error}: ${probe.rule}`);
    }
  }
  const places = new Set(expected.map(at));
  for (const error of errors.filter((e) => !places.has(at(e)))) {
    problems.push(`unexpected error ${error.code} at ${at(error)}: ${error.message}`);
  }
  return problems;
}

/** Type-checks the copy and returns the errors by position. */
function compile(copy, features) {
  const run = spawnSync(
    'cargo',
    ['check', '--package', 'application', '--locked', '--message-format', 'json', ...features],
    {
      cwd: copy,
      encoding: 'utf8',
      maxBuffer: 256 * 1024 * 1024,
      env: { ...process.env, CARGO_TARGET_DIR: join(BACKEND, 'target', 'ownership-check') },
    },
  );
  if (run.error) throw run.error;
  const errors = run.stdout
    .split('\n')
    .filter((line) => line.startsWith('{'))
    .map((line) => JSON.parse(line))
    .filter((m) => m.reason === 'compiler-message' && m.message.level === 'error')
    .map(({ message }) => ({ message, span: message.spans.find((s) => s.is_primary) }))
    .filter(({ span }) => span) // Leaves out the closing "aborting due to ..." line.
    .map(({ message, span }) => ({
      file:
        basename(dirname(span.file_name.replaceAll('\\', '/'))) + '/' + basename(span.file_name),
      line: span.line_start,
      code: message.code?.code ?? 'no code',
      message: message.message,
    }));
  if (run.status !== 0 && errors.length === 0) {
    throw new Error(`cargo check failed without a compiler error:\n${run.stderr}`);
  }
  return errors;
}

/** Runs all probes against the sources in `backend` and returns the problems found. */
export function checkOwnership(backend = BACKEND) {
  const copy = mkdtempSync(join(tmpdir(), 'bullion-ownership-'));
  try {
    for (const name of ['Cargo.toml', 'Cargo.lock', 'rust-toolchain.toml', 'crates']) {
      cpSync(join(backend, name), join(copy, name), { recursive: true });
    }
    const source = join(copy, 'crates', 'application', 'src');
    const standIns = [
      { from: 'services.rs', to: ['ownership_probe.rs'], parent: ['lib.rs'], declare: 'mod' },
      {
        from: 'settlement.rs',
        to: ['settlement', 'ownership_probe.rs'],
        parent: ['settlement', 'mod.rs'],
        declare: 'pub(crate) mod',
      },
    ];
    for (const { parent, declare } of standIns) {
      const file = join(source, ...parent);
      writeFileSync(file, `${readFileSync(file, 'utf8')}\n${declare} ownership_probe;\n`);
    }
    const run = (probes, features = []) => {
      const expected = [];
      for (const { from, to } of standIns) {
        const name = to.length === 1 ? 'src/ownership_probe.rs' : to.join('/');
        const text = readFileSync(join(BACKEND, 'scripts', 'ownership', from), 'utf8');
        const inserted = insertProbes(name, text, probes);
        writeFileSync(join(source, ...to), inserted.source);
        expected.push(...inserted.expected);
      }
      if (expected.length !== probes.length) throw new Error('a probe names an unknown place');
      return findProblems(expected, compile(copy, features));
    };

    const valid = run([]);
    if (valid.length > 0) return valid.map((p) => `the valid example does not compile: ${p}`);
    const normal = batches([...PROBES, ...NORMAL_BUILD_PROBES]).flatMap((b) => run(b));
    const forTests = batches(PROBES).flatMap((b) => run(b, ['--features', 'test-support']));
    return [...normal, ...forTests.map((p) => `with test-support: ${p}`)];
  } finally {
    rmSync(copy, { recursive: true, force: true });
  }
}

/** Public types outside `ports` that hold ports or give access to a transaction. */
const HOLDS_PORTS = ['ApprovedProviders', 'Providers', 'SettlementAccess'];

const rustFiles = (folder) =>
  readdirSync(folder, { recursive: true, withFileTypes: true })
    .filter((entry) => entry.isFile() && entry.name.endsWith('.rs'))
    .map((entry) => join(entry.parentPath, entry.name));

/** Everything an interface crate may not name: the module `ports` and all it defines. */
export function forbiddenInApi(portSources) {
  const defined = portSources.flatMap((source) =>
    [...source.matchAll(/^\s*pub trait (\w+)/gm)].map(([, name]) => name),
  );
  if (defined.length === 0) throw new Error('found no port');
  return ['ports', ...defined, ...HOLDS_PORTS];
}

/** Finds forbidden names in the code of a file, but not in its comments. */
export function findPortsInApi(file, source, forbidden) {
  const names = new RegExp(`\\b(${forbidden.join('|')})\\b`, 'g');
  return source.split(/\r?\n/).flatMap((line, index) => {
    const code = line.replace(/\/\/.*$/, '');
    return [...code.matchAll(names)].map(([name]) => `${file}:${index + 1} names ${name}`);
  });
}

/** Reads the real sources of `api`. Its tests build services from fakes, so they are left out. */
export function checkApi(backend = BACKEND) {
  const ports = join(backend, 'crates', 'application', 'src', 'ports');
  const forbidden = forbiddenInApi(rustFiles(ports).map((file) => readFileSync(file, 'utf8')));
  const api = join(backend, 'crates', 'api', 'src');
  const problems = [];
  if (!/^#\[cfg\(test\)\]\r?\nmod tests;$/m.test(readFileSync(join(api, 'lib.rs'), 'utf8'))) {
    problems.push('src/tests of api is not limited to tests');
  }
  for (const file of rustFiles(api)) {
    const name = relative(api, file).replaceAll('\\', '/');
    if (name.startsWith('tests/')) continue;
    problems.push(...findPortsInApi(`api/src/${name}`, readFileSync(file, 'utf8'), forbidden));
  }
  return problems;
}

function main() {
  const problems = [...checkApi(), ...checkOwnership()];
  if (problems.length > 0) {
    console.error('Ownership rules violated (ADR-0008, ARCHITECTURE §7.2):');
    for (const p of problems) console.error(`  - ${p}`);
    process.exit(1);
  }
  const count = PROBES.length + NORMAL_BUILD_PROBES.length;
  console.log(
    `Ownership rules hold: ${count} forbidden uses are refused, ${PROBES.length} of them also with test-support. The api crate names no port.`,
  );
}

if (import.meta.url === pathToFileURL(process.argv[1] ?? '').href) main();
