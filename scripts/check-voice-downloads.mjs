#!/usr/bin/env node
// Checks every voice file that the app offers to download, at the address and with the size and checksum of the app's own list.
// GitHub's API tells the checksum of a file in a release; --full loads the files and computes it. GITHUB_TOKEN is optional (more
// requests to the API). Prints every fault and ends with 1 when there is one.
// Usage: scripts/check-voice-downloads.mjs [--full] [another list]
import { createHash } from 'node:crypto';
import { readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';

const APP_LIST = fileURLToPath(new URL('../crates/lectrice-desktop-infra/src/models/manifest.json', import.meta.url));
const RELEASE_FILE = /^https:\/\/github\.com\/([^/]+\/[^/]+)\/releases\/download\/([^/]+)\/([^/]+)$/;
const TRIES = 4;
const FIRST_WAIT_MS = 5_000;
const ANSWER_LIMIT_MS = 60_000;
const FULL_LIMIT_MS = 30 * 60_000;

const args = process.argv.slice(2);
const full = args.includes('--full');
const list = args.find((arg) => !arg.startsWith('--')) ?? APP_LIST;

const wait = (ms) => new Promise((done) => setTimeout(done, ms));

/** A busy server or a lost connection gets more tries; a wrong answer is a fault at once. */
const patiently = async (work) => {
  for (let attempt = 1, pause = FIRST_WAIT_MS; ; attempt += 1, pause *= 2) {
    try {
      return await work();
    } catch (error) {
      if (attempt === TRIES) throw error;
      console.log(`  try ${attempt}: ${error.message}; again in ${pause / 1000} s`);
      await wait(pause);
    }
  }
};

const request = async (url, headers, limitMs) => {
  const answer = await fetch(url, { headers: { 'User-Agent': 'lectrice-link-check', ...headers }, signal: AbortSignal.timeout(limitMs) });
  if (answer.status >= 500 || answer.status === 429) throw new Error(`HTTP status ${answer.status}`);
  return answer;
};

/** The size the server has, asked for the way the app goes on with a download: a part of the file. */
const sizeAtAddress = (url) => patiently(async () => {
  const answer = await request(url, { Range: 'bytes=0-0' }, ANSWER_LIMIT_MS);
  await answer.body?.cancel();
  if (answer.status !== 206) return { fault: `HTTP status ${answer.status} instead of 206` };
  return { bytes: Number(answer.headers.get('content-range')?.split('/')[1]) };
});

const checksumOfGitHub = (url) => patiently(async () => {
  const [, repo, tag, file] = RELEASE_FILE.exec(url) ?? [];
  if (!repo) return { fault: 'the address is not a file of a GitHub release' };
  const token = process.env.GITHUB_TOKEN;
  const answer = await request(`https://api.github.com/repos/${repo}/releases/tags/${tag}`, token ? { Authorization: `Bearer ${token}` } : {}, ANSWER_LIMIT_MS);
  if (!answer.ok) return { fault: `GitHub's API answers for release ${tag} with status ${answer.status}` };
  const asset = (await answer.json()).assets.find(({ name }) => name === file);
  return asset?.digest ? { sha256: asset.digest.replace(/^sha256:/, '') } : { fault: `GitHub shows no checksum for ${file} in ${tag}` };
});

const checksumOfDownload = (url) => patiently(async () => {
  const answer = await request(url, {}, FULL_LIMIT_MS);
  if (answer.status !== 200) return { fault: `HTTP status ${answer.status} for the whole file` };
  const hash = createHash('sha256');
  for await (const chunk of answer.body) hash.update(chunk);
  return { sha256: hash.digest('hex') };
});

const faultsOf = async ({ url, archiveBytes, archiveSha256 }) => {
  const size = await sizeAtAddress(url);
  if (size.fault) return [size.fault];
  const faults = size.bytes === archiveBytes ? [] : [`the server has ${size.bytes} bytes, the app wants ${archiveBytes}`];
  const checksums = [['GitHub says', await checksumOfGitHub(url)]];
  if (full) checksums.push(['the download has', await checksumOfDownload(url)]);
  for (const [source, { fault, sha256 }] of checksums) {
    if (fault) faults.push(fault);
    else if (sha256 !== archiveSha256) faults.push(`${source} sha256 ${sha256}, the app wants ${archiveSha256}`);
  }
  return faults;
};

const offered = JSON.parse(readFileSync(list, 'utf8')).bundles.filter(({ url }) => url);
if (offered.length === 0) throw new Error(`${list} offers no download`);
let broken = 0;
for (const bundle of offered) {
  console.log(`${bundle.name}: ${bundle.url}`);
  const faults = await faultsOf(bundle).catch((error) => [`no answer after ${TRIES} tries: ${error.message}`]);
  if (faults.length > 0) broken += 1;
  for (const fault of faults) console.log(`${process.env.GITHUB_ACTIONS ? '::error::' : '  WRONG: '}${bundle.name}: ${fault}`);
  if (faults.length === 0) console.log(`  right: ${bundle.archiveBytes} bytes, sha256 ${bundle.archiveSha256} (${full ? 'GitHub and a full download' : 'GitHub'})`);
}
console.log(broken === 0 ? `All ${offered.length} voices can be downloaded.` : `${broken} of ${offered.length} voices can't be downloaded in the app.`);
process.exitCode = broken === 0 ? 0 : 1;
