// Verifies the crate dependency rules in docs/ARCHITECTURE.md §16, using the
// dependency graph reported by `cargo metadata`.
//
// Changing the tables below changes the architecture and needs the owner's approval.
import { execFileSync } from 'node:child_process';
import { readFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';

/** Bullion crates that each crate may depend on. */
export const ALLOWED = {
  domain: [],
  application: ['domain'],
  simulator: ['domain'],
  infrastructure: ['application', 'domain', 'simulator'],
  api: ['application', 'domain'],
  server: ['api', 'application', 'domain', 'infrastructure', 'simulator'],
};

const DATABASE = ['sqlx', 'tokio-postgres', 'postgres', 'diesel', 'sea-orm'];
const HTTP = ['axum', 'hyper', 'reqwest', 'actix-web', 'tower-http'];

/** Third-party crates that must not be reachable from a crate, even indirectly. */
export const FORBIDDEN_EXTERNAL = {
  domain: [...DATABASE, ...HTTP, 'tokio'],
  application: [...DATABASE, ...HTTP],
  simulator: [...DATABASE, ...HTTP, 'tokio'],
  api: DATABASE,
};

/** Compiles the fakes and contract tests of `application`. Must stay out of the server. */
const TEST_FEATURE = 'test-support';

/** Finds every way in which the fakes could become part of a normal build. */
function findTestSupportLeaks(members) {
  const violations = [];
  for (const crate of members) {
    for (const dep of crate.dependencies) {
      const enables = dep.name === 'application' && (dep.features ?? []).includes(TEST_FEATURE);
      if (enables && dep.kind !== 'dev') {
        violations.push(`${crate.name} enables ${TEST_FEATURE} outside its dev-dependencies`);
      }
      // Its tests may use a runtime; its normal build may not.
      if (crate.name === 'application' && dep.name === 'tokio' && dep.kind !== 'dev') {
        if (!dep.optional) violations.push('application needs tokio without a feature');
      }
    }
    for (const [feature, enabled] of Object.entries(crate.features ?? {})) {
      const forwards = enabled.some((f) => f === TEST_FEATURE || f.endsWith(`/${TEST_FEATURE}`));
      const isTokio = (f) => /^(dep:)?tokio(\??\/.*)?$/.test(f);
      if (forwards) violations.push(`${crate.name} enables ${TEST_FEATURE} in feature ${feature}`);
      if (crate.name === 'application' && feature !== TEST_FEATURE && enabled.some(isTokio)) {
        violations.push(`application enables tokio in feature ${feature}`);
      }
    }
  }
  return violations;
}

/** Writes email codes to files. Must stay out of every build that could be deployed. */
const DEV_FEATURE = 'dev-email';
const DEV_FEATURE_IN = {
  infrastructure: [],
  server: [`infrastructure/${DEV_FEATURE}`],
};

/** Finds every way in which the development email adapter could be switched on unnoticed. */
function findDevEmailLeaks(members) {
  const violations = [];
  const mentions = (f) => f === DEV_FEATURE || f.endsWith(`/${DEV_FEATURE}`);
  for (const crate of members) {
    for (const dep of crate.dependencies) {
      if ((dep.features ?? []).includes(DEV_FEATURE)) {
        violations.push(`${crate.name} enables ${DEV_FEATURE} of ${dep.name}`);
      }
    }
    for (const [feature, enabled] of Object.entries(crate.features ?? {})) {
      const isTheFeature = feature === DEV_FEATURE;
      if (isTheFeature) {
        const expected = DEV_FEATURE_IN[crate.name];
        if (JSON.stringify(enabled) !== JSON.stringify(expected)) {
          violations.push(`${crate.name} has an unexpected feature ${DEV_FEATURE}`);
        }
      } else if (enabled.some(mentions)) {
        violations.push(`${crate.name} enables ${DEV_FEATURE} in feature ${feature}`);
      }
    }
  }
  return violations;
}

/** Finds settings that would make a release build look like a debug build. */
export function findProfileViolations(files) {
  const violations = [];
  for (const [name, text] of Object.entries(files)) {
    let section = '';
    for (const line of text.split('\n')) {
      section = /^\s*\[+([^\]]+)\]/.exec(line)?.[1].trim() ?? section;
      const code = line.replace(/#.*/, '');
      if (/debug-assertions|DEBUG_ASSERTIONS/.test(code)) {
        violations.push(`${name} changes debug-assertions`);
      }
      if (/dev-email/.test(code) && !/^features$/.test(section)) {
        violations.push(`${name} mentions ${DEV_FEATURE} outside [features]`);
      }
    }
  }
  return violations;
}

/** Returns a list of violations; an empty list means the rules hold. */
export function findViolations(metadata) {
  const violations = [];
  const packages = new Map(metadata.packages.map((p) => [p.id, p]));
  const members = metadata.workspace_members.map((id) => packages.get(id));
  const names = new Set(members.map((p) => p.name));

  for (const name of names) {
    if (!(name in ALLOWED)) violations.push(`unapproved crate in the workspace: ${name}`);
  }
  for (const name of Object.keys(ALLOWED)) {
    if (!names.has(name)) violations.push(`approved crate is missing: ${name}`);
  }

  // Declared dependencies cover normal, dev and build dependencies, optional ones
  // and every target platform. `name` is the real package name, even if renamed.
  for (const crate of members) {
    for (const dep of crate.dependencies) {
      const internal = names.has(dep.name) || dep.path != null;
      if (internal && !(ALLOWED[crate.name] ?? []).includes(dep.name)) {
        const kind = dep.kind ? ` (${dep.kind}-dependency)` : '';
        violations.push(`forbidden edge: ${crate.name} -> ${dep.name}${kind}`);
      }
    }
  }

  // Third-party crates are checked through the whole resolved graph. Dev-dependencies
  // are left out: a test may use an async runtime.
  const nodes = new Map(metadata.resolve.nodes.map((n) => [n.id, n]));
  for (const crate of members) {
    const forbidden = new Set(FORBIDDEN_EXTERNAL[crate.name] ?? []);
    const seen = new Set();
    const queue = [crate.id];
    while (queue.length > 0) {
      const id = queue.pop();
      if (seen.has(id)) continue;
      seen.add(id);
      const { name } = packages.get(id);
      if (forbidden.has(name)) violations.push(`${crate.name} must not reach ${name}`);
      for (const dep of nodes.get(id)?.deps ?? []) {
        if (dep.dep_kinds.some((k) => k.kind !== 'dev')) queue.push(dep.pkg);
      }
    }
  }
  return [...violations, ...findTestSupportLeaks(members), ...findDevEmailLeaks(members)];
}

function main() {
  const backend = join(dirname(fileURLToPath(import.meta.url)), '..');
  const output = execFileSync(
    'cargo',
    ['metadata', '--format-version', '1', '--locked', '--all-features'],
    { cwd: backend, encoding: 'utf8', maxBuffer: 256 * 1024 * 1024 },
  );
  const metadata = JSON.parse(output);
  const manifests = ['Cargo.toml', '.cargo/config.toml'];
  for (const name of Object.keys(ALLOWED)) manifests.push(`crates/${name}/Cargo.toml`);
  const files = manifests.map((name) => [name, readFileSync(join(backend, name), 'utf8')]);
  const violations = [
    ...findViolations(metadata),
    ...findProfileViolations(Object.fromEntries(files)),
  ];
  if (violations.length > 0) {
    console.error('Crate dependency rules violated (docs/ARCHITECTURE.md §16):');
    for (const v of violations) console.error(`  - ${v}`);
    process.exit(1);
  }
  console.log(
    'Crate dependency rules hold: 6 crates, only approved edges, no fakes and no development email in the server.',
  );
}

if (import.meta.url === pathToFileURL(process.argv[1] ?? '').href) main();
