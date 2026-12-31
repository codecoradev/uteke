#!/usr/bin/env node
// Post-build sitemap generator (uteke#1845, tag-day item 6; owner decisions:
// docs.uteke.app dropped 2026-12-10; docs served at uteke.app/docs from
// 2026-12-15, with the Pages staging tree kept under /uteke/docs/ - the edge
// proxy maps /docs/* onto it).
// Why a generator: the fleet preset createConfig() whitelists options and does
// not forward VitePress's sitemap key, so config-level sitemap is ignored.
// Base is derived from the built index.html (theme-owned), not hardcoded.
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const here = path.dirname(fileURLToPath(import.meta.url));
const dist = path.resolve(here, '..', '.vitepress', 'dist');
const HOST = 'https://uteke.app'; // canonical promo host (edge proxy serves /docs)
// Public base on the canonical host. Pages keeps the theme base /uteke/docs/
// internally; the edge proxy maps uteke.app/docs/* onto it.
const PUBLIC_BASE = '/docs/';

const indexHtml = fs.readFileSync(path.join(dist, 'index.html'), 'utf8');
const asset = indexHtml.match(/href="([^"]*\/assets\/[^"]*)"/);
if (!asset) {
  console.error('gen-sitemap: could not derive base from dist/index.html');
  process.exit(1);
}
const base = asset[1].slice(0, asset[1].indexOf('/assets/') + 1); // e.g. /uteke/docs/

const urls = [];
const walk = dir => {
  for (const f of fs.readdirSync(dir, { withFileTypes: true })) {
    const p = path.join(dir, f.name);
    if (f.isDirectory()) walk(p);
    else if (f.name.endsWith('.html') && f.name !== '404.html') {
      let route = path.relative(dist, p).replace(/\\/g, '/');
      route = route.replace(/index\.html$/, '');
      route = route.replace(/\.html$/, '');
      urls.push(HOST + PUBLIC_BASE + route);
    }
  }
};
walk(dist);
urls.sort();

const xml = `<?xml version="1.0" encoding="UTF-8"?>\n<urlset xmlns="http://www.sitemaps.org/schemas/sitemap/0.9">\n${urls
  .map(u => `  <url><loc>${u}</loc></url>`)
  .join('\n')}\n</urlset>\n`;
fs.writeFileSync(path.join(dist, 'sitemap.xml'), xml);
console.log(`gen-sitemap: ${urls.length} URLs, build base ${base}, public ${PUBLIC_BASE}, first ${urls[0]}`);
