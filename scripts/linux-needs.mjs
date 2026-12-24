// What Linux programs and libraries need from the system they run on, read from their ELF version tables (`objdump -p`).
//   node scripts/linux-needs.mjs check <highest glibc> <file or folder>...   fails when anything needs a newer glibc
//   node scripts/linux-needs.mjs depends <tauri linux config> <file>...      prints a Tauri config whose .deb and .rpm ask for it
import { execFileSync } from 'node:child_process';
import { closeSync, openSync, readdirSync, readFileSync, readSync, statSync } from 'node:fs';
import { join } from 'node:path';

const ELF_MAGIC = '\x7fELF';
const OBJDUMP_BUFFER_BYTES = 256 * 1024 * 1024;
// A version the loader may miss without refusing the program.
const WEAK_FLAG = 0x02;
// glibc also has marks that are no numbers (GLIBC_ABI_DT_RELR, …); the first came with 2.36.
const NUMBER = /^\d+(\.\d+)*$/;
const RPM_LIBRARIES = ['libc.so.6', 'libm.so.6', 'libstdc++.so.6', 'libgcc_s.so.1'];
// `webkit_cookie_manager_get_all_cookies`, which Tauri's window library calls; Ubuntu 22.04 got it with an update.
const DEB_WEBKIT = 'libwebkit2gtk-4.1-0 (>= 2.42)';

const compare = (a, b) => {
  const [x, y] = [a, b].map((version) => version.split('.').map(Number));
  for (let i = 0; i < Math.max(x.length, y.length); i++) {
    const difference = (x[i] ?? 0) - (y[i] ?? 0);
    if (difference !== 0) return difference;
  }
  return 0;
};

const newest = (versions) => versions.reduce((best, version) => (compare(version, best) > 0 ? version : best));

const isElf = (file) => {
  const handle = openSync(file, 'r');
  try {
    const start = Buffer.alloc(ELF_MAGIC.length);
    readSync(handle, start, 0, start.length, 0);
    return start.toString('latin1') === ELF_MAGIC;
  } finally {
    closeSync(handle);
  }
};

const elfFiles = (path) => {
  const found = [];
  const visit = (entry, info) => {
    if (info.isDirectory()) {
      for (const child of readdirSync(entry, { withFileTypes: true })) {
        if (!child.isSymbolicLink()) visit(join(entry, child.name), child);
      }
    } else if (info.isFile() && isElf(entry)) found.push(entry);
  };
  visit(path, statSync(path));
  return found;
};

// [{ library: 'libc.so.6', family: 'GLIBC', version: '2.35' }, …] of what the loader insists on.
const needs = (file) => {
  const text = execFileSync('objdump', ['-p', file], { encoding: 'utf8', maxBuffer: OBJDUMP_BUFFER_BYTES });
  const table = text.split('Version References:')[1] ?? '';
  const result = [];
  let library = '';
  for (const line of table.split('\n')) {
    library = /required from (\S+):/.exec(line)?.[1] ?? library;
    const entry = /^\s+0x[0-9a-f]+ 0x([0-9a-f]+) \d+ ([A-Z]+)_(\S+)/.exec(line);
    if (entry && (parseInt(entry[1], 16) & WEAK_FLAG) === 0) result.push({ library, family: entry[2], version: entry[3] });
  }
  return result;
};

// The newest glibc version a file asks for, and the marks without a number.
const glibcOf = (file) => {
  const versions = needs(file)
    .filter(({ family }) => family === 'GLIBC')
    .map(({ version }) => version);
  const numbers = versions.filter((version) => NUMBER.test(version));
  return { newest: numbers.length > 0 ? newest(numbers) : undefined, marks: versions.filter((version) => !NUMBER.test(version)) };
};

const check = (highest, paths) => {
  let failed = false;
  for (const path of paths) {
    const files = elfFiles(path).map((file) => ({ file, glibc: glibcOf(file) }));
    if (files.length === 0) throw new Error(`no program or library in ${path}`);
    const numbers = files.flatMap(({ glibc }) => glibc.newest ?? []);
    console.log(`${path}: ${files.length} programs and libraries, highest glibc ${numbers.length > 0 ? newest(numbers) : 'none'}`);
    const tooNew = files.filter(({ glibc }) => glibc.marks.length > 0 || (glibc.newest && compare(glibc.newest, highest) > 0));
    for (const { file, glibc } of tooNew) console.log(`  needs glibc ${[glibc.newest, ...glibc.marks].join(', ')}: ${file}`);
    failed ||= tooNew.length > 0;
  }
  if (failed) {
    console.error(`Something needs a newer glibc than ${highest}.`);
    process.exit(1);
  }
};

const depends = (configPath, files) => {
  const { deb, rpm } = JSON.parse(readFileSync(configPath, 'utf8')).bundle.linux;
  const glibc = newest(files.flatMap((file) => glibcOf(file).newest ?? []));
  const all = files.flatMap(needs);
  const rpmLibraries = RPM_LIBRARIES.flatMap((library) => {
    const own = all.filter((need) => need.library === library);
    return [...new Set(own.map(({ family }) => family))].map((family) => {
      const versions = own.filter((need) => need.family === family && NUMBER.test(need.version)).map(({ version }) => version);
      return `${library}(${family}_${newest(versions)})(64bit)`;
    });
  });
  const linux = {
    deb: { depends: [...deb.depends, `libc6 (>= ${glibc})`, DEB_WEBKIT] },
    rpm: { depends: [...rpm.depends, ...rpmLibraries] },
  };
  console.log(JSON.stringify({ bundle: { linux } }, null, 2));
};

const [command, first, ...rest] = process.argv.slice(2);
if (command === 'check' && rest.length > 0) check(first, rest);
else if (command === 'depends' && rest.length > 0) depends(first, rest);
else {
  console.error('usage: node scripts/linux-needs.mjs check <highest glibc> <file or folder>... | depends <tauri linux config> <file>...');
  process.exit(2);
}
