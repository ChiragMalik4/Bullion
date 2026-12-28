// Makes the list of passwords that Bullion refuses because many people would think of them.
//
//   npm run blocklist:generate
//
// The list contains only Bullion's own words, combined by the rules below. It is NOT a list
// of leaked passwords and catches only a small part of those (ADR-0010). Passwords
// from other collections may be added only with a clear right to redistribute them.
//
// The same words always give the same file. `npm run check:scripts` compares the committed
// file and its checksum with a new one.
import { createHash } from 'node:crypto';
import { readFileSync, writeFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';

const HERE = dirname(fileURLToPath(import.meta.url));
const FOLDER = join(HERE, '..', 'crates', 'domain', 'src', 'security');
export const LIST = join(FOLDER, 'blocklist.txt');
export const CHECKSUM = join(FOLDER, 'blocklist.sha256');

/** The accepted length of a password. Anything else would never be compared. */
const [MIN, MAX] = [15, 128];

export function readWords() {
  return JSON.parse(readFileSync(join(HERE, 'blocklist-words.json'), 'utf8'));
}

/** The entries in the form in which the backend compares: lower case, sorted by bytes. */
export function makeList({ words, phrases, runs, endings, years }) {
  const list = new Set();
  const add = (text) => {
    const entry = text.normalize('NFC').toLowerCase().normalize('NFC');
    const length = [...entry].length;
    if (length >= MIN && length <= MAX) list.add(entry);
  };
  const ends = [...endings];
  for (let year = years.from; year <= years.to; year += 1) ends.push(`${year}`, `@${year}`);

  for (const phrase of phrases) for (const end of ['', '1', '123', '!']) add(phrase + end);
  for (const run of runs) {
    for (let length = MIN; length <= 30; length += 1) add(run.repeat(MIN).slice(0, length));
  }
  for (const unit of [...words, ...'0123456789']) {
    for (let times = 2; times === 2 || unit.length * times <= 24; times += 1) {
      add(unit.repeat(times));
    }
  }
  for (const word of words) {
    for (const end of ends) add(word + end);
    for (const second of words) for (const end of ['', '1', '123']) add(word + second + end);
  }
  const bytes = (text) => Buffer.from(text, 'utf8');
  return [...list].sort((a, b) => Buffer.compare(bytes(a), bytes(b))).join('\n') + '\n';
}

/** One line, as `sha256sum --check` reads it. */
export function checksum(list) {
  return `${createHash('sha256').update(list).digest('hex')}  blocklist.txt\n`;
}

if (import.meta.url === pathToFileURL(process.argv[1] ?? '').href) {
  const list = makeList(readWords());
  writeFileSync(LIST, list);
  writeFileSync(CHECKSUM, checksum(list));
  console.log(`${list.split('\n').length - 1} entries`);
}
