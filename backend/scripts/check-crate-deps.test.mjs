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

test('rejects a database library in the interface', () => {
  const found = findViolations(metadata({ external: { api: ['sqlx'] } }));
  assert.deepEqual(found, ['api must not reach sqlx']);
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
    // Through `application`.
    'api must not reach sqlx',
  ]);
  const indirect = findViolations(metadata({ external: { domain: ['helper'], helper: ['axum'] } }));
  assert.ok(indirect.includes('domain must not reach axum'));
  assert.deepEqual(findViolations(metadata({ external: { api: ['axum'] } })), []);
});

test('keeps the fakes out of every normal build', () => {
  const found = (crate, change) => {
    const graph = metadata({ external: { application: ['tokio'] } });
    const find = (name) => graph.packages.find((p) => p.name === name);
    find('application').dependencies.find((d) => d.name === 'tokio').optional = true;
    change(find(crate));
    return findViolations(graph);
  };
  const enable = (kind) => (crate) => {
    const dependency = { name: 'application', kind, path: '/', features: ['test-support'] };
    crate.dependencies.push(dependency);
  };
  assert.deepEqual(
    found('infrastructure', () => {}),
    [],
  );
  assert.deepEqual(found('infrastructure', enable('dev')), []);
  for (const kind of [null, 'build']) {
    assert.deepEqual(found('server', enable(kind)), [
      'server enables test-support outside its dev-dependencies',
    ]);
  }
  for (const entry of ['application/test-support', 'application?/test-support']) {
    const forward = (crate) => (crate.features = { demo: [entry] });
    assert.deepEqual(found('server', forward), ['server enables test-support in feature demo']);
  }
  const byDefault = (crate) => (crate.features = { default: ['test-support'] });
  assert.deepEqual(found('application', byDefault), [
    'application enables test-support in feature default',
  ]);
});

test('keeps an async runtime out of the normal build of the application crate', () => {
  const graph = metadata({ external: { application: ['tokio'] } });
  assert.deepEqual(findViolations(graph), ['application needs tokio without a feature']);
  const application = graph.packages.find((p) => p.name === 'application');
  application.dependencies.find((d) => d.name === 'tokio').optional = true;
  application.features = { 'test-support': ['dep:tokio'] };
  assert.deepEqual(findViolations(graph), []);
  application.features.default = ['dep:tokio'];
  assert.deepEqual(findViolations(graph), ['application enables tokio in feature default']);
});
