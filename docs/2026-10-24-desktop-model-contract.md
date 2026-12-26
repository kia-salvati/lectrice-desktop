# Lectrice Desktop: voice-model commands and events (D4 contract, 2026-10-24; models updated 2026-10-25, D12)

The contract between the desktop shell (Rust, `src-tauri/src/commands/`) and the page (main repo `frontend/`,
`src/platform/desktop`). The UI for it comes from the user-picked designs UX1 (first run) and UX2 (voice model
settings); this file only fixes the data. Spec: `2026-10-24-desktop-spec.md` §4.4, §9. Logic mirrored from the main
repo's `docs/android-logic/01-first-run-and-model-download.md`.

Calls use `invoke` from `@tauri-apps/api/core`; arguments are camelCase (`{ bundleId }`). Every command is granted to
the main window in `src-tauri/capabilities/main.json`; the page can't open dialogs or touch files itself.

## 1. Types (TypeScript)

```ts
// D12: fast, fp32 and small are offered; int8 (the official Smaller) is retired and listed only while it is installed,
// partly downloaded or the subject of the current download/import.
type BundleId = 'kokoro-en-v1_0-fast' | 'kokoro-en-v1_0-fp32' | 'kokoro-en-v1_0-small' | 'kokoro-en-v1_0-int8';

/** The registry's error, same as the HTTP API's `{ error: … }` body. */
interface AppErrorBody { name: string; code: number; message: string }

interface ExportUse { exportId: string; title: string }

interface BundleStatus {
  id: BundleId;
  variant: 'fast' | 'fp32' | 'small' | 'int8';
  name: string;                 // "Fast" | "Full quality" | "Small" | "Smaller (old)"
  modelName: string;            // the model itself: "Kokoro 82M v1.0"
  buildName: string;            // which build of it: "original, 32-bit"
  archiveName: string;          // the file to pick for "Import from file…"
  downloadBytes: number;        // 140 395 500 | 349 906 910 | 140 366 606 | 132 303 094
  installedBytes: number;       // 169 233 154 | 384 089 462 | 169 078 421 | 172 732 662 (on disk once installed)
  installed: boolean;
  active: boolean;              // the bundle the app reads with
  partialBytes: number;         // already downloaded (a paused download), else 0
  neededBytes: number;          // free space a download needs now: left to fetch + installed + 200 MB
  usedByExports: ExportUse[];   // unfinished exports made with this bundle's engine
  voiceCount: number;           // how many voices the bundle offers
  folderName: string;           // the folder an unpacked bundle has ("Import a folder")
}

type EngineStatus =
  | { state: 'missing' }                                         // nothing installed / chosen
  | { state: 'loading'; bundleId: BundleId | null }
  | { state: 'ready'; bundleId: BundleId | null }                // null: debug-only LECTRICE_DEV_MODEL_DIR
  | { state: 'failed'; bundleId: BundleId | null; error: AppErrorBody;
      reason: 'memory' | 'voiceFiles' | 'program' | 'unknown';    // program: it is missing or of another build; unknown: it breaks again and again
      memory: MemoryShortage | null };                           // the numbers when the shell refused to load it; null when the system ended the voice while it worked

interface MemoryShortage { neededBytes: number; availableBytes: number }

/** The last switch didn't work; the engine used before is in use again. */
interface FailedSwitch { bundleId: BundleId; memory: MemoryShortage | null }

type InstallSource = 'download' | 'import';

type DownloadState =
  | { state: 'idle' }
  | { state: 'starting'; bundleId: BundleId; bytesDone: number; bytesTotal: number }
  | { state: 'downloading'; bundleId: BundleId; bytesDone: number; bytesTotal: number;
      bytesPerSecond: number | null; secondsLeft: number | null;  // null for the first 3 s
      retrying: boolean }                                         // true after the first damaged copy
  | { state: 'paused'; bundleId: BundleId; bytesDone: number; bytesTotal: number }
  | { state: 'waitingForNetwork'; bundleId: BundleId; bytesDone: number; bytesTotal: number;
      retryInSeconds: number;                                     // 1, 2, 4, 8, 16, 30, 30
      reason: 'unreachable' | 'stalled' | 'cut' | 'server' }      // no connection | open but silent | ended early | a 5xx
  | { state: 'checking'; bundleId: BundleId | null; source: InstallSource }  // the last byte is here / identifying an import
  | { state: 'unpacking'; bundleId: BundleId; source: InstallSource }
  | { state: 'failed'; bundleId: BundleId | null; source: InstallSource; error: AppErrorBody;
      step: 'request' | 'connection' | 'download' | 'check' | 'unpack' | 'install' } // the part that failed; request: a 4xx answer;
                                                                  // connection: every try failed, the bytes are kept
                                                                  // (import + check + a bundleId: a broken copy of it)
  | { state: 'noSpace'; bundleId: BundleId; source: InstallSource; neededBytes: number; freeBytes: number };

interface ModelStatus {
  bundles: BundleStatus[];      // manifest order: fast, fp32, small (then int8 when listed)
  activeBundleId: BundleId | null;
  engine: EngineStatus;
  failedSwitch: FailedSwitch | null; // until the next switch, or the bundle is deleted
  download: DownloadState;      // one job at a time (download or import)
  freeBytes: number | null;     // on the drive of the models folder; null if unknown
  setupDismissed: boolean;      // "Not now, just read" was chosen
}

interface ModelDeleteResult {
  deleted: boolean;
  blockingExports: ExportUse[]; // when not deleted: the exports that use it
  status: ModelStatus;
}

interface AppInfo {
  version: string;              // the desktop app, "0.1.0"
  coreVersion: string;          // core + UI, "0.3.0"
  os: 'linux' | 'windows';
  arch: string;                 // "x64", "arm64" (D5e)
}

// D6: export availability moved out of AppInfo into its own command, so "Check again" can look again.
interface ExportAvailability {
  available: boolean;
  problem: 'notFound' | 'notRunnable' | 'missingComponents' | null;
}

type SaveAsResult = { outcome: 'saved'; path: string } | { outcome: 'cancelled' };

type LinkId = 'releases' | 'source' | 'modelDownloads' | 'thirdPartyLicenses';

// D7: the license texts the app ships, for About's rows. A text whose files aren't in this bundle is missing
// (ffmpeg on Linux).
type LicenseTextId = 'lectrice' | 'kokoro' | 'sherpaOnnx' | 'espeakNg' | 'onnxruntime' | 'pdfium' | 'ffmpeg' | 'tauri' | 'react';
interface Licenses {
  texts: Partial<Record<LicenseTextId, string>>;
  otherPackages: number | null; // Rust crates + npm packages in THIRD-PARTY-LICENSES.html; null when not generated
}

// 2026-12-20: what the question before "Remove from library" says.
interface BookRemovalFacts {
  freedBytes: number;           // the book's folder + its cached audio
  hasUnfinishedExport: boolean; // it is cancelled by the purge
  exportFiles: number;          // finished audiobooks still inside Lectrice (saved ones are never touched)
  exportBytes: number;
}
```

## 2. Commands

All are async; a failure rejects with `{ error: AppErrorBody }` (same names and codes as the HTTP API).

| Command | Args | Returns | Notes |
|---|---|---|---|
| `model_status` | – | `ModelStatus` | the first-run gate: on start, show UX1 unless `engine.state` is `ready`/`loading` or `setupDismissed` |
| `model_download_start` | `{ bundleId }` | `ModelStatus` | starts, **resumes** (paused), **tries now** (waiting for network) or **tries again** (failed / no space). `RequestInvalid` while another job runs, or for the bundle that is in use with a ready engine |
| `model_download_pause` | – | `ModelStatus` | keeps the bytes; no-op unless downloading |
| `model_download_cancel` | – | `ModelStatus` | stops and deletes the partial file; after a refused import it only clears the refusal (a download paused before it shows again); no-op while an import runs |
| `model_import` | `{ kind: 'archive' \| 'folder' }` | `ModelStatus \| null` | opens the native dialog (filter `*.tar.bz2`, or a folder: an unpacked bundle like `kokoro-multi-lang-v1_0/`); `null` = cancelled. Then runs like a download (`checking` → `unpacking` → idle). `RequestInvalid` while a job runs |
| `model_activate` | `{ bundleId }` | `ModelStatus` | switch, or "Try again" after `engine.state = failed`; resolves after the engine load (seconds). `ModelMissing` if not installed. A switch that fails resolves, too: `failedSwitch` says so and the old engine is back |
| `model_delete` | `{ bundleId }` | `ModelDeleteResult` | refused (`deleted: false`) while unfinished exports use it; the active bundle → `RequestInvalid` (UX2 never offers it) |
| `model_setup_dismiss` | – | `ModelStatus` | "Not now, just read" (kept across restarts) |
| `app_info` | – | `AppInfo` | About page |
| `open_link` | `{ linkId: LinkId }` | – | opens one of the fixed pages in the browser (D5e); never a free-form URL. `thirdPartyLicenses` opens the bundled `licenses/THIRD-PARTY-LICENSES.html` (D7); `Internal` when it isn't bundled |
| `licenses` | – | `Licenses` | About's license rows and the package count (D7) |
| `book_removal_facts` | `{ documentId }` | `BookRemovalFacts` | measured when the question opens; `DocumentNotFound` |
| `book_remove` | `{ documentId, deleteExports }` | – | hides the book and pauses its unfinished export; nothing is deleted yet. Several removed books can wait together for `book_purge` |
| `book_restore` | `{ documentId }` | – | "Undo"; `DocumentNotFound` once it was purged. A paused export stays paused |
| `book_purge` | – | – | the undo time (8 s, the page's) is over: deletes the removed books. Quitting does it too, else the next start (then its exports are kept) |
| `export_list` | – | `AudioExport[]` | every book's exports, newest first, in the HTTP API's export shape (D6; the "ready" toast) |
| `export_save_as` | `{ exportId }` | `SaveAsResult` | native save dialog, in the folder of the last audiobook or in Music, with `{Title} - {Voice}.m4b`, then **moves** the file (rename, or copy + delete across disks) and marks the export saved (`location: { kind: 'shared', uri: <path> }`). `ExportNotReady` / `ExportNotFound` (not done, or already saved), `StorageFull` / `StorageFailed` (the move; the file stays in Lectrice) |
| `export_reveal` | `{ exportId }` | – | shows the file in the file manager, in Lectrice or where it was saved; `ExportNotFound` when the file was moved or deleted |
| `export_availability` | – | `ExportAvailability` | while ffmpeg is missing or unfit, each call looks for it again and, once found, puts a working exporter in place without a restart ("Check again") |

## 3. Event

`model-status`, payload `ModelStatus` (always the whole status, never a diff), from `@tauri-apps/api/event`
`listen('model-status', …)`. Sent on every change: download progress at most every 250 ms, every state change, the
engine going `loading` → `ready`/`failed`, deletes, "Not now". The page can drive all model UI from this event plus
one `model_status` call at start.

## 4. How the UX states map (UX brief §3–§4)

| UX state | From the status |
|---|---|
| Choosing / Selected | `download.state = idle`, no bundle `installed` (the selection itself is page state) |
| Starting… | `starting` |
| Downloading "142 MB of 350 MB · 41 %" · "2.1 MB/s · about 2 min left" | `downloading` (`bytesDone`, `bytesTotal`, `bytesPerSecond`, `secondsLeft`) |
| Paused | `paused` (also after a restart: a partial download found on disk shows as paused; it never resumes by itself) |
| "The connection got stuck." + "Trying again in 4 s" + "Try now" | `waitingForNetwork` (`reason`, `retryInSeconds`, counted down by the page); "Try now" = `model_download_start` |
| "The download stopped: the connection … failed several times" | `failed`, `step = connection`; "Try again" goes on from the bytes that are kept |
| Retrying (1st damaged part) | `downloading` with `retrying: true` (the archive is fetched again from 0) |
| Failed checksum (damaged twice) | `failed`, `error.name = ModelChecksumMismatch`, `source = download` |
| Failed (HTTP) | `failed`, `step = download`, `error.name = ModelDownloadFailed` (a 4xx, or a 5xx eight times) |
| Downloaded, but not installed | `failed`, `step = unpack` or `install` (usually `StorageFailed`): "The download is complete, but installing it failed…"; trying again doesn't download again |
| Disk full / no space | `noSpace` (`neededBytes`, `freeBytes`); "Fast needs … and fits" = the recommended (fast) bundle's `neededBytes` ≤ `freeBytes`, offered only when it needs less than the bundle that didn't fit |
| Verifying: "Checking the download…" / "Unpacking…" | `checking` / `unpacking` |
| Engine loading "Starting the voice…" | `engine.state = loading` |
| Engine failed + "Try again" / "Download again" | `engine.state = failed`; Try again = `model_activate`, Download again = `model_download_start` (allowed because the engine isn't ready; not offered when `memory` is set) |
| The voice stops working while it reads | the same `engine.state = failed`, sent as an event without a command before it. Nothing is tried again before `model_activate` ("Try again", or Play) |
| Ready | `engine.state = ready` and `download.state = idle` |
| Import: checking / unpacking | `checking` / `unpacking` with `source = import` |
| Import: wrong file | `failed`, `source = import`, `ModelChecksumMismatch` |
| Import: unreadable | `failed`, `source = import`, `FileUnreadable` |
| Import during a download | disable the button while `download.state` is not `idle`/`paused`/`failed`/`noSpace` |
| UX2 "In use · 384 MB on disk" | `active` |
| UX2 "Installed · 173 MB" + Use this / Delete… | `installed && !active` |
| UX2 "Switch to Small?" dialog | the active bundle's `usedByExports` is not empty (those exports wait until it is active again) |
| UX2 "An export uses this model" | `model_delete` → `deleted: false`, `blockingExports` |
| UX2 Switching… | `engine.state = loading` after `model_activate` |

## 5. Rules behind it

- **Bundles (D12):** pinned by size and SHA-256 in `crates/lectrice-desktop-infra/src/models/manifest.json`, in this
  order:

  | id | name | archive | from | engine id |
  |---|---|---|---|---|
  | `kokoro-en-v1_0-fast` | Fast (recommended) | `kokoro-lectrice-q8-multi-lang-v1_0.tar.bz2` | main repo release `model-kokoro-lectrice-fast-v1` | `kokoro-v1.0-lectrice-fast-v1` |
  | `kokoro-en-v1_0-fp32` | Full quality | `kokoro-multi-lang-v1_0.tar.bz2` | main repo release `model-kokoro-full-quality-v1` (an unchanged copy) | `kokoro-v1.0` |
  | `kokoro-en-v1_0-small` | Small | `kokoro-lectrice-w8-multi-lang-v1_0.tar.bz2` | main repo release `model-kokoro-lectrice-small-v1` | `kokoro-v1.0-lectrice-small-v1` |
  | `kokoro-en-v1_0-int8` | Smaller (old), **retired** | `kokoro-int8-multi-lang-v1_0.tar.bz2` | nowhere any more (sherpa-onnx replaced it on 2026-10-26) | `kokoro-v1.0-int8` |

  Only the model file (`model.onnx`, or `model.int8.onnx` for all the others), `voices.bin`, `tokens.txt`,
  `lexicon-us-en.txt`, `lexicon-gb-en.txt`, `LICENSE`, `README.md`, `espeak-ng-data/` and a bundle's `extraFiles`
  (our bundles' `NOTICE`, required by Apache-2.0 for a modified file) are kept.
- **Engine ids:** each bundle's `engineId` is what the loaded engine reports (the shell wraps the core's Kokoro engine),
  so the sentence-audio cache, voice samples and exports never mix models. The two official bundles keep the core's
  ids, so clips and exports made with desktop 0.1.0 stay valid. The Android app should use the same ids for the same
  bundles.
- **Retired bundles** stay in the manifest so existing installs keep working: listed while installed or
  named by the current job; still usable, deletable and importable. They have no `url`: a download ends as `failed`, `step =
  request`, and a partial one from an older version is removed at the start.
- **Download:** `<models>/<id>.download/archive.part`, `Range: bytes=<size>-` on resume (206 → append, 200 → start
  over), SHA-256 while streaming (the bytes already on disk are hashed first), 15 s connect / 10 s read timeout,
  a new connection for every try. At the pinned size the download is complete, whatever the connection does. Network
  errors and 5xx → `waitingForNetwork` with backoff 1 s → 30 s; 8 tries in a row without a new byte → `failed`, and the
  bytes are kept. Free space is checked before each attempt.
  A server whose file ends early (416, or no new bytes after the offset) counts as a damaged copy.
  A server that announces another size than the list's (`Content-Length`, or `Content-Range` on resume) has another file:
  nothing is loaded, `failed` with `step = request`, "the server doesn't have this file".
  `url.json` beside the part notes its address. When the list has another address, the part is removed at the start. Versions up to 0.3.0
  noted nothing: `previousUrl` in the list is where they loaded from.
  Headers sent: `User-Agent: Lectrice/<version>` and nothing about the user.
- **Install:** unpack into `<id>.unpack/` (an entry that is a link or leaves the folder refuses the archive), rename
  to `<id>/`, write `installed.json` last. Files another program holds (a virus scanner on Windows) are waited for, up
  to 30 s. Once `installed.json` is written the bundle is installed: an archive or older copy that can't be deleted yet
  is only logged and removed at the next start, and so are the leftovers of a crash.
- **Import:** an archive must have a manifest size and SHA-256; a folder must have a bundle's required files and kept
  files whose digest equals the manifest's `filesSha256` (bundles sharing `model.int8.onnx` are tried in manifest
  order).
- **Engine:** the first installed bundle becomes active and loads; installing another one doesn't switch. At start the
  saved active bundle loads; if it is gone, the first installed one in manifest order. A switch
  asks first whether memory is enough (what is free plus what the old engine holds) and changes nothing when it isn't.
  Then it pauses all exports (`EngineSwitch`), drops the old services and engine, loads the new one, rebuilds the router and
  resumes the exports that can run. When the new one doesn't load, the old one is loaded again. The active bundle is
  saved after the load. A load is marked in `prefs.json` (`interruptedLoads`); after two runs in a row that ended during
  one, the app starts without the engine and offers "Try again". The page's HTTP requests wait during the swap (a few seconds) instead of failing.
