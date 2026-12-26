// Writes licenses/common/THIRD-PARTY-LICENSES.html and third-party.json: every Rust crate the app is built from
// (the normal dependencies of lectrice-desktop and of the programs beside it on one target) and every npm package in the web UI's production
// dependencies, with the license files each one ships. No timestamps, so the same locks give the same files. It also takes over the licenses
// of the page's letters, and fails when a row of Settings → About would have no text.
// Usage: node scripts/licenses.mjs <frontend dir> [target triple]   (default target: the host's)
import { execFileSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import { existsSync, readdirSync, readFileSync, writeFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { copyFontLicenses, problemsOfRows } from './license-texts.mjs';

const ROOT = join(dirname(fileURLToPath(import.meta.url)), '..');
const OUT_DIR = join(ROOT, 'licenses', 'common');
const OUR_PROGRAMS = ['lectrice-desktop', 'lectrice-desktop-pdf-worker', 'lectrice-desktop-voice'];
const OUR_GIT_SOURCE = 'github.com/kia-salvati/lectrice';
const LICENSE_FILE = /^(licen[cs]e|copying|notice|copyright)([-_.].*)?$/i;
const METADATA_BUFFER_BYTES = 512 * 1024 * 1024;

const [frontendDir, targetArg] = process.argv.slice(2);
if (!frontendDir) {
  console.error('usage: node scripts/licenses.mjs <frontend dir> [target triple]');
  process.exit(2);
}

const hostTarget = () => /^host: (\S+)$/m.exec(execFileSync('rustc', ['-vV'], { encoding: 'utf8' }))[1];

const licenseTexts = (dir, extraFile) => {
  const names = readdirSync(dir).filter((name) => LICENSE_FILE.test(name)).sort();
  if (extraFile && !names.includes(extraFile)) names.push(extraFile);
  return names.map((name) => readFileSync(join(dir, name), 'utf8').replace(/^﻿/, '').trimEnd());
};

const rustPackages = (target) => {
  const metadata = JSON.parse(
    execFileSync('cargo', ['metadata', '--format-version', '1', '--locked', '--filter-platform', target], {
      cwd: ROOT,
      encoding: 'utf8',
      maxBuffer: METADATA_BUFFER_BYTES,
    }),
  );
  const packages = new Map(metadata.packages.map((pkg) => [pkg.id, pkg]));
  const nodes = new Map(metadata.resolve.nodes.map((node) => [node.id, node]));
  const programs = metadata.packages.filter((pkg) => OUR_PROGRAMS.includes(pkg.name) && pkg.source === null).map((pkg) => pkg.id);
  const seen = new Set(programs);
  const queue = [...programs];
  while (queue.length > 0) {
    for (const dep of nodes.get(queue.shift()).deps) {
      const normal = dep.dep_kinds.some((kind) => kind.kind === null);
      if (normal && !seen.has(dep.pkg)) {
        seen.add(dep.pkg);
        queue.push(dep.pkg);
      }
    }
  }
  return [...seen]
    .map((id) => packages.get(id))
    .filter((pkg) => pkg.source !== null && !pkg.source.includes(OUR_GIT_SOURCE))
    .map((pkg) => ({
      kind: 'Rust crate',
      name: pkg.name,
      version: pkg.version,
      license: pkg.license ?? null,
      url: pkg.repository ?? `https://crates.io/crates/${pkg.name}`,
      texts: licenseTexts(dirname(pkg.manifest_path), pkg.license_file),
    }));
};

const npmPackages = (dir) => {
  const lock = JSON.parse(readFileSync(join(dir, 'package-lock.json'), 'utf8'));
  return Object.entries(lock.packages)
    .filter(([key, entry]) => key !== '' && !entry.dev && !entry.devOptional)
    .map(([key]) => {
      const packageDir = join(dir, key);
      if (!existsSync(packageDir)) throw new Error(`${key} is not installed: run npm ci in ${dir}`);
      const manifest = JSON.parse(readFileSync(join(packageDir, 'package.json'), 'utf8'));
      const repository = typeof manifest.repository === 'string' ? manifest.repository : manifest.repository?.url;
      return {
        kind: 'npm package',
        name: manifest.name,
        version: manifest.version,
        license: manifest.license ?? null,
        url: repository ?? `https://www.npmjs.com/package/${manifest.name}`,
        texts: licenseTexts(packageDir),
      };
    });
};

const escapeHtml = (text) => text.replace(/[&<>"]/g, (char) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;' })[char]);
const webUrl = (url) => url.replace(/^git\+/, '').replace(/^git:\/\//, 'https://').replace(/\.git$/, '');
const textId = (text) => `t-${createHash('sha256').update(text).digest('hex').slice(0, 12)}`;

const render = (all) => {
  const texts = new Map();
  for (const pkg of all) {
    for (const text of pkg.texts) {
      const id = textId(text);
      if (!texts.has(id)) texts.set(id, { text, users: [] });
      texts.get(id).users.push(`${pkg.name} ${pkg.version}`);
    }
  }
  const rows = all
    .map((pkg) => {
      const links = pkg.texts.map((text, index) => `<a href="#${textId(text)}">text ${index + 1}</a>`).join(' ');
      const spdx = `<a href="https://spdx.org/licenses/">SPDX</a> (the package ships no license file)`;
      return `<tr><td><a href="${escapeHtml(webUrl(pkg.url))}">${escapeHtml(pkg.name)}</a></td><td>${escapeHtml(pkg.version)}</td><td>${pkg.kind}</td><td>${escapeHtml(pkg.license ?? 'see its text')}</td><td>${links || spdx}</td></tr>`;
    })
    .join('\n');
  const sections = [...texts]
    .map(([id, { text, users }]) => `<section id="${id}"><h3>Used by ${escapeHtml(users.join(', '))}</h3><pre>${escapeHtml(text)}</pre></section>`)
    .join('\n');
  return `<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>Lectrice third-party licenses</title>
<style>
:root { color-scheme: light dark; --bg: #ffffff; --fg: #1c1c1e; --muted: #5f6368; --line: #e3e3e6; --link: #1d5fae; }
@media (prefers-color-scheme: dark) { :root { --bg: #161618; --fg: #ececee; --muted: #a1a1a8; --line: #333338; --link: #8ab8ff; } }
body { margin: 0 auto; max-width: 960px; padding: 24px 16px; background: var(--bg); color: var(--fg); font: 15px/1.5 system-ui, sans-serif; }
a { color: var(--link); }
p { color: var(--muted); }
table { width: 100%; border-collapse: collapse; font-size: 14px; }
th, td { text-align: left; padding: 4px 8px; border-bottom: 1px solid var(--line); vertical-align: top; overflow-wrap: anywhere; }
h3 { font-size: 14px; margin: 32px 0 8px; overflow-wrap: anywhere; }
pre { white-space: pre-wrap; font-size: 13px; padding: 12px; border: 1px solid var(--line); border-radius: 6px; }
</style>
</head>
<body>
<h1>Third-party licenses</h1>
<p>The ${all.length} Rust crates and npm packages Lectrice for desktop is built from, and the license files they ship. The
licenses of the speech engine, PDFium, the voice model and the app itself are in NOTICE.txt in the same folder.</p>
<table>
<thead><tr><th>Package</th><th>Version</th><th>Kind</th><th>License</th><th>License text</th></tr></thead>
<tbody>
${rows}
</tbody>
</table>
<h2>License texts</h2>
${sections}
</body>
</html>
`;
};

const byNameAndVersion = (a, b) => a.name.localeCompare(b.name) || a.version.localeCompare(b.version);
const target = targetArg ?? hostTarget();
const rust = rustPackages(target).sort(byNameAndVersion);
const npm = npmPackages(frontendDir).sort(byNameAndVersion);
const all = [...rust, ...npm];

const unlicensed = all.filter((pkg) => pkg.license === null && pkg.texts.length === 0);
if (unlicensed.length > 0) {
  console.error(`no license given: ${unlicensed.map((pkg) => `${pkg.name} ${pkg.version}`).join(', ')}`);
  process.exit(1);
}

copyFontLicenses(ROOT, frontendDir);
const problems = await problemsOfRows(ROOT, frontendDir, target.includes('windows') ? 'windows' : 'linux');
if (problems.length > 0) {
  console.error(`licenses without a text in Settings → About:\n  ${problems.join('\n  ')}`);
  process.exit(1);
}

writeFileSync(join(OUT_DIR, 'THIRD-PARTY-LICENSES.html'), render(all));
writeFileSync(join(OUT_DIR, 'third-party.json'), `${JSON.stringify({ packages: all.length, rust: rust.length, npm: npm.length })}\n`);
console.log(`third-party licenses: ${rust.length} Rust crates, ${npm.length} npm packages`);
