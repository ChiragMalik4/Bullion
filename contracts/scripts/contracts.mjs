// Generates the contracts from the Rust code, or checks that the committed ones are current.
//
//   node contracts/scripts/contracts.mjs generate
//   node contracts/scripts/contracts.mjs check
//
// `check` changes nothing. It compares the complete text, so it also finds edits by hand.
import { spawnSync } from 'node:child_process';
import { mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';

import openapiTS, { astToString } from 'openapi-typescript';
import ts from 'typescript';

const CONTRACTS = join(dirname(fileURLToPath(import.meta.url)), '..');
const BACKEND = join(CONTRACTS, '..', 'backend');

const HEADER = `// Generated from openapi.json by \`npm run contracts:generate\`. Do not edit.\n\n`;

/** Asks the Rust code for the OpenAPI document. */
function generateOpenApi() {
  const args = ['run', '--quiet', '--locked', '--package', 'api', '--example', 'openapi'];
  const run = spawnSync('cargo', args, {
    cwd: BACKEND,
    encoding: 'utf8',
    stdio: ['ignore', 'pipe', 'inherit'],
  });
  if (run.error) throw run.error;
  if (run.status !== 0) throw new Error('the OpenAPI document could not be generated');
  return run.stdout;
}

/**
 * An enum that can grow: the known values, for the editor to suggest, and any other string.
 * Written as `string & {}`, because TypeScript would merge the values into a plain `string`.
 */
function openEnum(schema) {
  const values = schema['x-extensible-enum'];
  if (!values) return undefined; // Everything else is left to openapi-typescript.
  const { factory } = ts;
  const known = values.map((v) => factory.createLiteralTypeNode(factory.createStringLiteral(v)));
  const anyString = factory.createIntersectionTypeNode([
    factory.createKeywordTypeNode(ts.SyntaxKind.StringKeyword),
    factory.createTypeLiteralNode([]),
  ]);
  return factory.createUnionTypeNode([...known, anyString]);
}

/** Turns an OpenAPI document into TypeScript. */
export async function generateTypes(openapi) {
  const ast = await openapiTS(JSON.parse(openapi), {
    rootTypes: true,
    rootTypesNoSchemaPrefix: true,
    transform: openEnum,
  });
  return HEADER + astToString(ast);
}

/** The generated files with their content, by path in `contracts`. */
export async function generateAll(openapi = generateOpenApi()) {
  return { 'openapi.json': openapi, 'generated/openapi.ts': await generateTypes(openapi) };
}

/** Writes the files. */
export function write(folder, files) {
  for (const [name, content] of Object.entries(files)) {
    const file = join(folder, name);
    mkdirSync(dirname(file), { recursive: true });
    writeFileSync(file, content);
  }
}

/** Compares the files with those in the folder; an empty list means they are current. */
export function findDrift(folder, files) {
  return Object.entries(files).flatMap(([name, expected]) => {
    let actual;
    try {
      actual = readFileSync(join(folder, name), 'utf8');
    } catch (error) {
      if (error.code === 'ENOENT') return [`${name} is missing`];
      throw error;
    }
    if (actual === expected) return [];
    const lines = actual.split('\n');
    const line = expected.split('\n').findIndex((text, index) => text !== lines[index]);
    return [
      `${name} is not what the code generates, from line ${line < 0 ? lines.length : line + 1}`,
    ];
  });
}

async function main(command) {
  if (command === 'generate') {
    write(CONTRACTS, await generateAll());
    console.log('Contracts written.');
  } else if (command === 'check') {
    const drift = findDrift(CONTRACTS, await generateAll());
    if (drift.length > 0) {
      console.error('The committed contracts do not match the code:');
      for (const problem of drift) console.error(`  - contracts/${problem}`);
      console.error('Run `npm run contracts:generate`, review the changes and commit them.');
      process.exit(1);
    }
    console.log('The committed contracts match the code.');
  } else {
    console.error('Usage: contracts.mjs generate | check');
    process.exit(2);
  }
}

if (import.meta.url === pathToFileURL(process.argv[1] ?? '').href) await main(process.argv[2]);
