#!/usr/bin/env node
// WP4 badge lint (#1845) — the fourth enforcement pattern of this repo.
// Rules (room ruling 2026-12-10):
//   1. badge frontmatter value is a CLOSED ENUM: Self-host | Cloud | Self-host+Cloud
//   2. badge values are validated against capability-map.json (ground truth:
//      routed() in crates/uteke-cli/src/commands/cloud.rs + the #1841 disclosure box)
//   3. a Cloud badge WITHOUT the inherited data-flow disclosure box fails the build
//   4. no exemption without a tracked counter in #1839
// Sequencing: until WP4 execution (post v0.24.3), pages WITHOUT a badge are a
// WARNING + counted (the counter). Flipping missing-badge to a build failure is
// the execution commit — same pattern as the dead-link gate flip in #1838.
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const here = path.dirname(fileURLToPath(import.meta.url));
const docsDir = path.resolve(here, '..');
const ENUM = new Set(['Self-host', 'Cloud', 'Self-host+Cloud']);
const BOX_MARKER = 'What cloud mode sends'; // inherited disclosure box title (#1841)
const EXEMPT = new Set(['api-reference.md']); // docgen output — only the generator changes it

const map = JSON.parse(fs.readFileSync(path.join(here, 'capability-map.json'), 'utf8'));
const errors = [];
const warnings = [];
let withoutBadge = 0;

const files = fs.readdirSync(docsDir).filter(f => f.endsWith('.md') && !EXEMPT.has(f));
const seenSlugs = new Set();

for (const f of files) {
  const slug = f.replace(/\.md$/, '');
  seenSlugs.add(slug);
  const txt = fs.readFileSync(path.join(docsDir, f), 'utf8');
  const fm = txt.match(/^---\n([\s\S]*?)\n---/);
  const badge = fm && fm[1].match(/^badge:\s*(.+)$/m);
  if (!badge) {
    withoutBadge++;
    warnings.push(`WARN ${f}: no badge frontmatter (counted; mandatory after WP4 execution)`);
    continue;
  }
  const value = badge[1].trim();
  if (!ENUM.has(value)) {
    errors.push(`ERR ${f}: badge "${value}" outside the closed enum (Self-host | Cloud | Self-host+Cloud)`);
    continue;
  }
  const mapped = map.pages[slug];
  if (mapped === undefined) {
    errors.push(`ERR ${f}: badge "${value}" but page missing from capability-map.json (map drift)`);
  } else if (mapped !== value) {
    errors.push(`ERR ${f}: badge "${value}" contradicts capability map "${mapped}"`);
  }
  if (value.includes('Cloud') && !txt.includes(BOX_MARKER)) {
    errors.push(`ERR ${f}: Cloud badge without the inherited data-flow disclosure box ("${BOX_MARKER}")`);
  }
}

for (const slug of Object.keys(map.pages)) {
  if (!seenSlugs.has(slug)) {
    errors.push(`ERR capability-map.json: page "${slug}" does not exist in docs/ (map drift)`);
  }
}

console.log(`badge lint: ${files.length} pages, enum OK ${files.length - withoutBadge - errors.length}, missing badges ${withoutBadge} (counter for #1839)`);
warnings.forEach(w => console.log(w));
errors.forEach(e => console.error(e));
if (errors.length) {
  console.error(`badge lint FAILED: ${errors.length} error(s)`);
  process.exit(1);
}
console.log('badge lint PASSED');
