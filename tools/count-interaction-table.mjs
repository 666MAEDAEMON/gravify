#!/usr/bin/env node
// Counts status states in docs/interaction-parity.md and checks (or updates) its Count table.
// Usage:
//   node tools/count-interaction-table.mjs [--check] [--update] [path/to/interaction-parity.md]

import { existsSync, readdirSync, readFileSync, writeFileSync } from 'node:fs';
import { dirname, join, resolve } from 'node:path';

const args = process.argv.slice(2);
const check = args.includes('--check');
const update = args.includes('--update');
const rootIdx = args.indexOf('--root');
const rootArg = rootIdx !== -1 ? args[rootIdx + 1] : null;
const fileArg = args.find((a, i) => !a.startsWith('--') && i !== rootIdx + 1);
const filePath = resolve(fileArg ?? 'docs/interaction-parity.md');

const text = readFileSync(filePath, 'utf8');
const lines = text.split(/\r?\n/);

const SKIP_SECTIONS = new Set(['How to read it', 'Count', 'To operate']);
const BUCKETS = ['walk', 'toWrite', 'differs', 'missing', 'unconfirmed'];

function classify(status) {
  if (status === 'matches (walk: to write)') return 'toWrite';
  if (/^matches \(walk: `[^`]+`(?:, `[^`]+`)*\)$/.test(status)) return 'walk';
  if (status.startsWith('differs:') || status === 'differs') return 'differs';
  if (status === 'missing') return 'missing';
  if (status.startsWith('official side unconfirmed') || status.startsWith('unconfirmed')) return 'unconfirmed';
  return null;
}

const surfaces = [];
const byName = new Map();
const namedTests = [];
const errors = [];
let section = null;

for (let i = 0; i < lines.length; i++) {
  const line = lines[i];
  if (line.startsWith('## ')) {
    section = line.slice(3).trim();
    if (!SKIP_SECTIONS.has(section) && !byName.has(section)) {
      const entry = { name: section, walk: 0, toWrite: 0, differs: 0, missing: 0, unconfirmed: 0 };
      surfaces.push(entry);
      byName.set(section, entry);
    }
    continue;
  }
  if (!section || SKIP_SECTIONS.has(section)) continue;
  if (!line.startsWith('| ')) continue;
  const cells = line.slice(1, -1).split('|').map((c) => c.trim());
  if (cells.length !== 7) continue;
  if (cells[0] === 'Control' || cells[0].startsWith('---')) continue;
  const bucket = classify(cells[6]);
  if (!bucket) {
    errors.push(`Line ${i + 1} (${cells[0]}): unrecognized status "${cells[6]}"`);
    continue;
  }
  byName.get(section)[bucket] += 1;
  if (bucket === 'walk') {
    for (const m of cells[6].matchAll(/`([^`]+)`/g)) {
      namedTests.push({ line: i + 1, control: cells[0], name: m[1] });
    }
  }
}

function collectTestNames(rootDir) {
  const found = new Set();
  // The frame of the window is part of the UI library.
  const dirs = [join(rootDir, 'crates'), join(rootDir, 'vendor', 'rust-glass', 'src')];
  if (!existsSync(dirs[0])) return null;
  const stack = dirs.filter((dir) => existsSync(dir));
  while (stack.length > 0) {
    const dir = stack.pop();
    for (const ent of readdirSync(dir, { withFileTypes: true })) {
      const full = join(dir, ent.name);
      if (ent.isDirectory()) {
        if (ent.name !== 'target') stack.push(full);
      } else if (ent.name.endsWith('.rs')) {
        const src = readFileSync(full, 'utf8');
        for (const m of src.matchAll(/#\[test\](?:\s*#\[[^\]]*\])*\s*(?:async\s+)?fn\s+([a-zA-Z0-9_]+)\s*\(/g)) {
          found.add(m[1]);
        }
      }
    }
  }
  return found;
}

if (check) {
  const repoRoot = rootArg ? resolve(rootArg) : resolve(dirname(filePath), '..');
  const existingTests = collectTestNames(repoRoot);
  if (existingTests) {
    for (const ref of namedTests) {
      if (!existingTests.has(ref.name)) {
        errors.push(`Line ${ref.line} (${ref.control}): test "${ref.name}" not found under crates/ or vendor/rust-glass/`);
      }
    }
  }
}

const totals = { walk: 0, toWrite: 0, differs: 0, missing: 0, unconfirmed: 0 };
for (const s of surfaces) {
  for (const b of BUCKETS) totals[b] += s[b];
}
const allRows = BUCKETS.reduce((acc, b) => acc + totals[b], 0);

const renderedRows = [
  '| Surface | Matches, walk | Matches, walk to write | Differs | Missing | Official side unconfirmed |',
  '| --- | --- | --- | --- | --- | --- |',
  ...surfaces.map(
    (s) => `| ${s.name} | ${s.walk} | ${s.toWrite} | ${s.differs} | ${s.missing} | ${s.unconfirmed} |`
  ),
  `| **All ${allRows} rows** | ${totals.walk} | ${totals.toWrite} | ${totals.differs} | ${totals.missing} | ${totals.unconfirmed} |`,
];

const countHeadingIdx = lines.findIndex((l) => l.trim() === '## Count');
if (countHeadingIdx === -1) {
  errors.push('Missing "## Count" section');
}
let tableStart = -1;
let tableEnd = -1;
if (countHeadingIdx !== -1) {
  for (let i = countHeadingIdx + 1; i < lines.length; i++) {
    if (lines[i].startsWith('## ')) break;
    if (lines[i].startsWith('| ')) {
      if (tableStart === -1) tableStart = i;
      tableEnd = i + 1;
    } else if (tableStart !== -1) {
      break;
    }
  }
}

if (errors.length > 0) {
  for (const e of errors) console.error(e);
  process.exit(1);
}

if (update) {
  if (tableStart === -1) {
    console.error('Could not locate Count table');
    process.exit(1);
  }
  const eol = text.includes('\r\n') ? '\r\n' : '\n';
  const next = [...lines.slice(0, tableStart), ...renderedRows, ...lines.slice(tableEnd)].join(eol);
  writeFileSync(filePath, next, 'utf8');
  console.log(`Updated Count table (${allRows} rows): walk=${totals.walk}, toWrite=${totals.toWrite}, differs=${totals.differs}, missing=${totals.missing}, unconfirmed=${totals.unconfirmed}`);
  process.exit(0);
}

if (check) {
  if (tableStart === -1) {
    console.error('Could not locate Count table');
    process.exit(1);
  }
  const current = lines.slice(tableStart, tableEnd);
  const diffs = [];
  const max = Math.max(current.length, renderedRows.length);
  for (let i = 0; i < max; i++) {
    if (current[i] !== renderedRows[i]) {
      diffs.push(`Row ${i + 1}:\n  file:     ${current[i] ?? '<missing>'}\n  expected: ${renderedRows[i] ?? '<extra>'}`);
    }
  }
  if (diffs.length > 0) {
    console.error('Count table in docs/interaction-parity.md does not match the rows:\n' + diffs.join('\n'));
    process.exit(1);
  }
  console.log(`OK (${allRows} rows): walk=${totals.walk}, toWrite=${totals.toWrite}, differs=${totals.differs}, missing=${totals.missing}, unconfirmed=${totals.unconfirmed}`);
  process.exit(0);
}

console.log(renderedRows.join('\n'));
