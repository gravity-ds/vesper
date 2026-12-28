#!/usr/bin/env node
// Replaces the `OWNER/vesper` placeholder in GitHub-facing files with your own
// GitHub owner/repository before pushing the public repository.
//
// Usage:
//   node scripts/set-github-repo.mjs <owner/repo>
//   node scripts/set-github-repo.mjs https://github.com/<owner>/<repo>
//
// Only tracked text files with GitHub-facing extensions are touched; lockfiles
// and binary files are skipped.

import { execFileSync } from 'node:child_process';
import { readFileSync, writeFileSync } from 'node:fs';
import { extname } from 'node:path';

const arg = (process.argv[2] || '').trim();
if (!arg) {
  console.error('Usage: node scripts/set-github-repo.mjs <owner/repo>');
  process.exit(1);
}
const slug = arg
  .replace(/^https?:\/\/github\.com\//i, '')
  .replace(/\.git$/i, '')
  .replace(/^\/+|\/+$/g, '');
if (!/^[A-Za-z0-9_.-]+\/[A-Za-z0-9_.-]+$/.test(slug)) {
  console.error(`Invalid owner/repo: ${arg}`);
  process.exit(1);
}

const files = execFileSync('git', ['ls-files', '-z'], { encoding: 'utf8' })
  .split('\0')
  .filter(Boolean);
const allowed = new Set(['.md', '.yml', '.yaml', '.json', '.toml']);
const skip = new Set(['docs/GITHUB_PUBLISH.md']);
let changed = 0;

for (const file of files) {
  const ext = extname(file).toLowerCase();
  if (!allowed.has(ext) || /lock/i.test(file) || skip.has(file)) continue;
  const text = readFileSync(file, 'utf8');
  if (!text.includes('OWNER/vesper')) continue;
  writeFileSync(file, text.split('OWNER/vesper').join(slug), 'utf8');
  changed += 1;
  console.log(`updated ${file}`);
}

if (!changed) {
  console.log('No OWNER/vesper placeholders found (already configured?).');
} else {
  console.log(`Replaced OWNER/vesper -> ${slug} in ${changed} file(s).`);
}
