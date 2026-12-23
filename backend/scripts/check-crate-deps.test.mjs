import assert from 'node:assert/strict';
import { test } from 'node:test';
import { ALLOWED, findViolations } from './check-crate-deps.mjs';

/** Builds the part of `cargo metadata` output that the check reads. */
function metadata({ edges = ALLOWED, kinds = {}, external = {} } = {}) {
  const crates = Object.keys(edges);
  const externals = new Set(Object.values(external).flat());
  const kindOf = (from, to) => kinds[`${from}->${to}`] ?? null;
  const depsOf = (name) => [...(edges[name] ?? []), ...(external[name] ?? [])];
  const all = [...crates, ...externals];
  return {
    workspace_members: crates,
    packages: all.map((name) => ({
      id: name,
      name,
      dependencies: depsOf(name).map((to) => ({
        name: to,
        kind: kindOf(name, to),
        ...(externals.has(to) ? {} : { path: `/crates/${to}` }),
      })),
    })),
    resolve: {
      nodes: all.map((name) => ({
        id: name,
        deps: depsOf(name).map((to) => ({ pkg: to, dep_kinds: [{ kind: kindOf(name, to) }] })),
      })),
    },
  };
}

test('accepts the approved graph', () => {
  assert.deepEqual(findViolations(metadata()), []);
});

test('rejects every edge that is not approved', () => {
  const names = Object.keys(ALLOWED);
  let checked = 0;
  for (const from of names) {
    for (const to of names) {
      if (from === to || ALLOWED[from].includes(to)) continue;
      const edges = { ...ALLOWED, [from]: [...ALLOWED[from], to] };
      assert.ok(
        findViolations(metadata({ edges })).includes(`forbidden edge: ${from} -> ${to}`),
        `${from} -> ${to} was accepted`,
      );
      checked += 1;
    }
  }
  assert.equal(checked, 18);
});

test('rejects a forbidden edge hidden in dev- or build-dependencies', () => {
  const edges = { ...ALLOWED, domain: ['application'] };
  for (const kind of ['dev', 'build']) {
    const found = findViolations(metadata({ edges, kinds: { 'domain->application': kind } }));
    assert.deepEqual(found, [`forbidden edge: domain -> application (${kind}-dependency)`]);
  }
});

test('rejects a seventh crate and a missing crate', () => {
  assert.deepEqual(findViolations(metadata({ edges: { ...ALLOWED, extra: [] } })), [
    'unapproved crate in the workspace: extra',
  ]);
  const { server: _server, ...withoutServer } = ALLOWED;
  assert.deepEqual(findViolations(metadata({ edges: withoutServer })), [
    'approved crate is missing: server',
  ]);
});

test('rejects databases and HTTP frameworks in the inner crates, also indirectly', () => {
  assert.deepEqual(findViolations(metadata({ external: { application: ['sqlx'] } })), [
    'application must not reach sqlx',
  ]);
  const indirect = findViolations(metadata({ external: { domain: ['helper'], helper: ['axum'] } }));
  assert.ok(indirect.includes('domain must not reach axum'));
  assert.deepEqual(findViolations(metadata({ external: { api: ['axum'] } })), []);
});
