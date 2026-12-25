import assert from 'node:assert/strict';
import { test } from 'node:test';

import {
  PROBES,
  batches,
  checkApi,
  findPortsInApi,
  findProblems,
  forbiddenInApi,
  insertProbes,
} from './check-ownership.mjs';

const probe = { rule: 'a rule', place: 'HERE', code: 'forbidden();', error: 'E0599' };
const expected = [{ ...probe, file: 'src/a.rs', line: 2 }];
const error = (changes) => ({ file: 'src/a.rs', line: 2, code: 'E0599', message: 'm', ...changes });

test('inserts probes at their marker and records the line', () => {
  const source = 'fn f() {\n    // PROBE HERE\n    // PROBE OTHER\n}\n';
  const result = insertProbes('src/a.rs', source, [probe]);
  assert.equal(result.source, 'fn f() {\nforbidden();\n}\n');
  assert.deepEqual(result.expected, expected);
});

test('accepts a probe that is refused as expected', () => {
  assert.deepEqual(findProblems(expected, [error()]), []);
});

test('reports a forbidden use that compiles', () => {
  assert.deepEqual(findProblems(expected, []), ['not refused: a rule']);
});

test('reports a probe that fails for another reason', () => {
  const problems = findProblems(expected, [error({ code: 'E0425' })]);
  assert.deepEqual(problems, ['refused with E0425 instead of E0599: a rule']);
});

test('reports an error anywhere else', () => {
  const problems = findProblems(expected, [error(), error({ line: 9 })]);
  assert.deepEqual(problems, ['unexpected error E0599 at src/a.rs:9: m']);
});

test('every probe is compiled once, and move and borrow errors on their own', () => {
  const groups = batches(PROBES);
  assert.equal(groups.flat().length, PROBES.length);
  for (const group of groups.filter((g) => g.some((p) => ['E0382', 'E0505'].includes(p.error)))) {
    assert.equal(group.length, 1);
  }
});

test('every rule has its own name', () => {
  assert.equal(new Set(PROBES.map((p) => p.rule)).size, PROBES.length);
});

test('api may not name a port, a repository, a transaction or the providers', () => {
  const forbidden = forbiddenInApi(['pub trait OrderUnitOfWork: Send {', '  pub trait Clock {']);
  const find = (code) => findPortsInApi('a.rs', code, forbidden);
  for (const [code, name] of [
    ['use application::ports;', 'ports'],
    ['use application::{ports::X, Feature};', 'ports'],
    ['fn f(tx: Box<dyn OrderUnitOfWork>) {}', 'OrderUnitOfWork'],
    ['providers: Arc<ApprovedProviders>,', 'ApprovedProviders'],
    ['fn f(access: SettlementAccess) {}', 'SettlementAccess'],
  ]) {
    assert.deepEqual(find(`\n${code}`), [`a.rs:2 names ${name}`]);
  }
  assert.deepEqual(find('use application::ReadinessService; // never ports'), []);
  assert.throws(() => forbiddenInApi(['struct NoPort;']));
});

test('the ports of the application are found, and api names none', () => {
  assert.deepEqual(checkApi(), []);
});
