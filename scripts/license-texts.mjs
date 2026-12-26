// The license texts behind the rows of Settings → About. The page lists the rows, `licenses/texts.json` names the files of each, and the
// bundle config says where a file comes from. So a row without a text is found while the app is built, not by its reader.
import { existsSync, mkdirSync, readFileSync, readdirSync, rmSync, writeFileSync } from 'node:fs';
import { join, resolve } from 'node:path';
import { pathToFileURL } from 'node:url';

const PAGE_FONTS = 'src/assets/fonts';
const PAGE_ROWS = 'src/desktop/components/SettingsDialog/licenses.ts';
const FONT_LICENSE = 'OFL.txt';
const BUNDLED = 'licenses/';

const readJson = (file) => JSON.parse(readFileSync(file, 'utf8'));

/** Beside the page's letters lie their licenses. They are copied at each build, so they are always those of the letters that are shipped. */
export const copyFontLicenses = (root, frontendDir) => {
  const from = join(frontendDir, PAGE_FONTS);
  const to = join(root, 'licenses/common/fonts');
  rmSync(to, { recursive: true, force: true });
  if (!existsSync(from)) return;
  mkdirSync(to, { recursive: true });
  const fonts = readdirSync(from, { withFileTypes: true }).filter((entry) => entry.isDirectory());
  for (const { name } of fonts) writeFileSync(join(to, `${name}.txt`), readFileSync(join(from, name, FONT_LICENSE)));
};

/** Where a file of the app's licenses folder comes from. */
const sourceOf = (file, resources) => {
  for (const [source, target] of resources) {
    if (target === BUNDLED + file) return source;
    if (target.endsWith('/') && (BUNDLED + file).startsWith(target)) {
      const inside = join(source, (BUNDLED + file).slice(target.length));
      if (existsSync(inside)) return inside;
    }
  }
  return null;
};

/** What is wrong with the rows that the page shows on this system, one line each. */
export const problemsOfRows = async (root, frontendDir, os) => {
  const { licensesFor } = await import(pathToFileURL(resolve(frontendDir, PAGE_ROWS)).href);
  const texts = readJson(join(root, 'licenses/texts.json'));
  const tauriDir = join(root, 'src-tauri');
  const resources = ['tauri.conf.json', `tauri.${os}.conf.json`]
    .flatMap((name) => Object.entries(readJson(join(tauriDir, name)).bundle.resources ?? {}))
    .map(([source, target]) => [join(tauriDir, source), target]);
  return licensesFor(os).flatMap(({ component, textId }) => {
    if (!texts[textId]) return [`${component}: licenses/texts.json doesn't know "${textId}"`];
    return texts[textId]
      .filter((file) => {
        const source = sourceOf(file, resources);
        return source === null || !existsSync(source) || readFileSync(source, 'utf8').trim() === '';
      })
      .map((file) => `${component}: ${BUNDLED}${file} is missing or empty`);
  });
};
