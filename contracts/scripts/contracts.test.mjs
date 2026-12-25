import assert from 'node:assert/strict';
import { appendFileSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { test } from 'node:test';

import { findDrift, generateAll, generateTypes, write } from './contracts.mjs';

const schemas = {
  Open: { type: 'string', 'x-extensible-enum': ['A', 'B'] },
  Closed: { type: 'string', enum: ['A', 'B'] },
  Item: {
    type: 'object',
    required: ['always', 'nullable'],
    properties: {
      always: { $ref: '#/components/schemas/Open' },
      nullable: { type: ['string', 'null'] },
      optional: { type: 'integer' },
    },
  },
};
const DOCUMENT = JSON.stringify({
  openapi: '3.1.0',
  info: { title: 'Test', version: '1' },
  paths: {},
  components: { schemas },
});

/** Runs with current files in a temporary folder. */
async function withFiles(work) {
  const folder = mkdtempSync(join(tmpdir(), 'bullion-contracts-'));
  try {
    const files = await generateAll(DOCUMENT);
    write(folder, files);
    work(folder, files);
  } finally {
    rmSync(folder, { recursive: true, force: true });
  }
}

test('an open enum keeps its values and accepts others, a closed one does not', async () => {
  const types = await generateTypes(DOCUMENT);
  assert.match(types, /^ +Open: "A" \| "B" \| \(string & \{\}\);$/m);
  assert.match(types, /^ +Closed: "A" \| "B";$/m);
});

test('optional and nullable stay different', async () => {
  const types = await generateTypes(DOCUMENT);
  assert.match(types, /^ +always: components\["schemas"\]\["Open"\];$/m);
  assert.match(types, /^ +nullable: string \| null;$/m);
  assert.match(types, /^ +optional\?: number;$/m);
});

test('the output says where it comes from and has the same line endings everywhere', async () => {
  const types = await generateTypes(DOCUMENT);
  assert.match(types, /^\/\/ Generated from openapi\.json .* Do not edit\.\n/);
  assert.ok(!types.includes('\r'));
  assert.equal(types, await generateTypes(DOCUMENT));
});

test('current files are accepted', async () => {
  await withFiles((folder, files) => assert.deepEqual(findDrift(folder, files), []));
});

test('a missing file is reported', async () => {
  await withFiles((folder, files) => {
    rmSync(join(folder, 'openapi.json'));
    assert.deepEqual(findDrift(folder, files), ['openapi.json is missing']);
  });
});

test('every edit is reported, even one without a meaning', async () => {
  for (const name of ['openapi.json', 'generated/openapi.ts']) {
    for (const edit of [
      (file) => appendFileSync(file, '\n'),
      (file) => appendFileSync(file, '// a comment'),
      (file) => writeFileSync(file, readFileSync(file, 'utf8').replace('A', 'C')),
      (file) => writeFileSync(file, readFileSync(file, 'utf8').slice(0, -1)),
      (file) => writeFileSync(file, `\uFEFF${readFileSync(file, 'utf8')}`),
      (file) => writeFileSync(file, ''),
    ]) {
      await withFiles((folder, files) => {
        edit(join(folder, name));
        const [problem, ...others] = findDrift(folder, files);
        assert.match(
          problem,
          new RegExp(`^${name} is not what the code generates, from line \\d+$`),
        );
        assert.deepEqual(others, []);
      });
    }
  }
});
