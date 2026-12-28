import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { test } from 'node:test';

import { CHECKSUM, LIST, checksum, makeList, readWords } from './blocklist.mjs';

const committed = readFileSync(LIST, 'utf8');
const entries = committed.trimEnd().split('\n');

test('the committed list and its checksum are what the words give', () => {
  // Not assert.equal, which would print the whole list.
  assert.ok(committed === makeList(readWords()), 'run `npm run blocklist:generate`');
  assert.equal(readFileSync(CHECKSUM, 'utf8'), checksum(committed));
});

test('a changed list or word is noticed', () => {
  const words = readWords();
  assert.notEqual(checksum(committed), checksum(committed.replace('1', '2')));
  words.words.push('another');
  assert.ok(makeList(words) !== committed);
});

test('every entry could be a password, once', () => {
  assert.ok(entries.every((entry) => entry.length >= 15 && entry.length <= 128));
  assert.ok(entries.every((entry) => /^[ -~]+$/.test(entry) && entry === entry.toLowerCase()));
  assert.equal(new Set(entries).size, entries.length);
});

test('the obvious ones are in the list, and an own sentence is not', () => {
  for (const expected of [
    'passwordpassword',
    'password12345678',
    '111111111111111',
    '123456789012345',
    'qwertyuiopasdfghjkl',
    'iloveyousomuch1',
    'bullionpassword',
  ]) {
    assert.ok(entries.includes(expected), expected);
  }
  assert.ok(!entries.includes('my cat eats blue shoes'));
});
