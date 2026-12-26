#!/usr/bin/env node
// Looks into a Windows installer without running it: version, our own files, the pinned FFmpeg and PDFium, the licenses, and that
// the programs need nothing but Windows itself. With a second installer it shows what differs. When both are of the same version, every
// file but our own programs and NSIS' own must be the same in both (say, a cross-built one and one built on Windows).
// Usage: scripts/check-windows-installer.mjs <setup.exe> <version> [<other setup.exe>]   (needs 7z)
import { execFileSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import { existsSync, mkdtempSync, readdirSync, readFileSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join, relative, resolve, sep } from 'node:path';
import { fileURLToPath } from 'node:url';

const ROOT = join(dirname(fileURLToPath(import.meta.url)), '..');
const APP = 'lectrice.exe';
const WORKER = 'lectrice-pdf-worker.exe';
const VOICE = 'lectrice-voice.exe';
const OURS = [APP, WORKER, VOICE];
/** In the installer → its line in native/SHA256SUMS, or the file it was copied from. */
const PINNED = { 'native/ffmpeg.exe': 'bin/win-x64/ffmpeg.exe' };
const COPIED = { 'native/pdfium.dll': 'native/lib/win-x64/pdfium.dll' };
const LICENSES = [
  'LICENSE-MIT.txt', 'LICENSE-APACHE.txt', 'NOTICE.txt', 'GPL-3.0.txt', 'THIRD-PARTY-LICENSES.html', 'FFmpeg-COPYING.LGPLv2.1.txt', 'pdfium/LICENSE',
  'fonts/atkinson-hyperlegible.txt', 'fonts/opendyslexic.txt',
].map((name) => `licenses/${name}`);
/** Made by NSIS: what the installer needs while it runs, and the uninstaller, which only newer versions of 7-Zip show. Another NSIS, others. */
const isInstallerPart = (name) => name.startsWith('$') || name === 'uninstall.exe';
/** The C runtime is linked in: a computer without Visual C++ has none of these. And the page's loader is part of the app. */
const NOT_IN_WINDOWS = /^(vcruntime|msvcp|concrt|vcomp|webview2loader|onnxruntime|sherpa|libgcc|libwinpthread|libstdc)/i;

const [setup, version, other] = process.argv.slice(2);
if (!version) {
  console.error('usage: check-windows-installer.mjs <setup.exe> <version> [<other setup.exe>]');
  process.exit(2);
}
const faults = [];
const work = mkdtempSync(join(tmpdir(), 'lectrice-installer-'));
process.on('exit', () => rmSync(work, { recursive: true, force: true }));

const sha256 = (bytes) => createHash('sha256').update(bytes).digest('hex');

const unpack = (file, name) => {
  const folder = join(work, name);
  execFileSync('7z', ['x', '-y', `-o${folder}`, resolve(file)], { stdio: 'ignore' });
  const files = new Map();
  for (const entry of readdirSync(folder, { recursive: true, withFileTypes: true })) {
    if (!entry.isFile()) continue;
    const path = join(entry.parentPath, entry.name);
    const bytes = readFileSync(path);
    files.set(relative(folder, path).split(sep).join('/'), { bytes, sha256: sha256(bytes) });
  }
  return files;
};

/** The DLLs that a Windows program asks for at its start and later on (PE format, "import" and "delay import" tables). */
const importsOf = (bytes) => {
  const pe = bytes.readUInt32LE(0x3c);
  const sectionCount = bytes.readUInt16LE(pe + 6);
  const optional = pe + 24;
  const isPe32Plus = bytes.readUInt16LE(optional) === 0x20b;
  const directories = optional + (isPe32Plus ? 112 : 96);
  const sections = optional + bytes.readUInt16LE(pe + 20);
  const at = (address) => {
    for (let index = 0; index < sectionCount; index++) {
      const section = sections + index * 40;
      const start = bytes.readUInt32LE(section + 12);
      if (address >= start && address < start + bytes.readUInt32LE(section + 16)) return address - start + bytes.readUInt32LE(section + 20);
    }
    throw new Error(`no section holds ${address}`);
  };
  const names = new Set();
  const read = (directory, entryBytes, nameOffset) => {
    const table = bytes.readUInt32LE(directories + directory * 8);
    if (table === 0) return;
    for (let entry = at(table); bytes.readUInt32LE(entry + nameOffset) !== 0; entry += entryBytes) {
      const name = at(bytes.readUInt32LE(entry + nameOffset));
      names.add(bytes.toString('latin1', name, bytes.indexOf(0, name)).toLowerCase());
    }
  };
  read(1, 20, 12);
  read(13, 32, 4);
  return [...names].sort();
};

const productVersionOf = (bytes) => {
  const key = Buffer.from('ProductVersion\0', 'utf16le');
  for (let start = bytes.indexOf(key); start !== -1; start = bytes.indexOf(key, start + 1)) {
    const value = bytes.toString('utf16le', start + key.length, start + key.length + 40).replace(/^\0+/, '');
    const version = /^\d+(\.\d+)+/.exec(value);
    if (version) return version[0];
  }
  return null;
};

const files = unpack(setup, 'checked');
const has = (name) => files.has(name) || (faults.push(`${name} is missing`), false);

if (has(APP)) {
  const found = productVersionOf(files.get(APP).bytes);
  if (found !== version) faults.push(`${APP} says it is version ${found}, not ${version}`);
}
for (const name of OURS.filter(has)) {
  const strange = importsOf(files.get(name).bytes).filter((dll) => NOT_IN_WINDOWS.test(dll));
  if (strange.length > 0) faults.push(`${name} needs what Windows doesn't bring: ${strange.join(', ')}`);
}
const pins = readFileSync(join(ROOT, 'native/SHA256SUMS'), 'utf8');
for (const [name, pinned] of Object.entries(PINNED)) {
  if (has(name) && !pins.includes(`${files.get(name).sha256}  ${pinned}\n`)) faults.push(`${name} isn't the pinned one`);
}
for (const [name, source] of Object.entries(COPIED)) {
  if (!has(name)) continue;
  const path = join(ROOT, source);
  if (existsSync(path)) {
    if (sha256(readFileSync(path)) !== files.get(name).sha256) faults.push(`${name} isn't the one from the checked download`);
  } else console.log(`(${source} isn't here, so ${name} is only compared with the other installer)`);
}
LICENSES.forEach(has);
console.log(`${setup}: ${[...files.keys()].filter((name) => !isInstallerPart(name)).length} files to install`);
for (const name of OURS.filter((name) => files.has(name))) console.log(`  ${name}: ${files.get(name).bytes.length} bytes, needs ${importsOf(files.get(name).bytes).join(' ')}`);

if (other) {
  const others = unpack(other, 'other');
  const otherVersion = others.has(APP) ? productVersionOf(others.get(APP).bytes) : null;
  const isSameVersion = otherVersion === version;
  const mustMatch = (text) => (isSameVersion ? faults.push(text) : console.log(`  ${text}`));
  console.log(`Compared with ${other}, version ${otherVersion}:`);
  const all = [...new Set([...files.keys(), ...others.keys()])].sort();
  let same = 0;
  for (const name of all) {
    const [mine, theirs] = [files.get(name), others.get(name)];
    if (mine && theirs && mine.sha256 === theirs.sha256) same++;
    else if (isInstallerPart(name)) console.log(`  of the installer itself, ${!mine ? 'only there' : !theirs ? 'only here' : 'different'}: ${name}`);
    else if (!mine) mustMatch(`only in the other one: ${name}`);
    else if (!theirs) mustMatch(`not in the other one: ${name}`);
    else if (OURS.includes(name)) {
      console.log(`  different, as every build is: ${name} (${mine.bytes.length} and ${theirs.bytes.length} bytes)`);
      const [here, there] = [importsOf(mine.bytes), importsOf(theirs.bytes)];
      const added = here.filter((dll) => !there.includes(dll));
      const gone = there.filter((dll) => !here.includes(dll));
      if (added.length + gone.length > 0) console.log(`    asks Windows for more: ${added.join(' ') || '-'}; for less: ${gone.join(' ') || '-'}`);
    } else mustMatch(`different: ${name}`);
  }
  console.log(`  ${same} files are the same, byte for byte`);
}

if (faults.length > 0) {
  console.error(faults.map((fault) => `FAULT: ${fault}`).join('\n'));
  process.exit(1);
}
console.log('The installer is as it must be');
