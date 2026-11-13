# Lectrice Desktop: UX brief for the phone helper (H3, 2026-11-13)

Status: **options + Opus's pick (followed until the user changes it); build instructions for Fable.** Opus wrote this
from the desktop spec `docs/2026-11-13-phone-helper-spec.md` §6 and file 24 (`../lectrice/docs/android-logic/24-desktop-helper.md`).
Fable builds (1) the options file, then (2) the picked option in `../lectrice/frontend/src/desktop/`. Fable doesn't add
options, states or copy: everything is here. Ask nothing; if something is truly missing, pick the simplest reading and
list it in the hand-back.

Reading guide for the user: §1 summary and pick, §2 options. §3 onwards is for Fable.

## 1. Summary

| Item | Options | Pick | Why, in one line |
|---|---|---|---|
| P1 Phone tab + pairing card | A inline card · B card takes the tab · C card on top | **A** | the list of phones stays in view while pairing, so the new phone visibly "arrives"; least movement |
| P2 "Making audio" status | A chip in the library header + a line in the reader popover · B a small floating chip on every screen | **A** | the reader stays calm (option D: text + pill only); the library header already holds the Settings button |

Same in all options: the "voice needed" ready-card (P3), the version toast (P4), copy, states.

**Picked (Opus, 2026-11-13, the user can change it): P1-A + P2-A.** Options file:
`design/2026-11-13-phone-helper-options.html`. P2-B also showed a flaw when built: the floating chip covers the
library header's Settings button. The options file predates security review S4/S5: its `wrong-code` and `checking`
states show the old behaviour (a new code after wrong tries); §3 and §4.2 below are the current rules and the app
follows them.

## 2. Options

### P1-A · "Inline card" (recommended)

Settings dialog → new tab **Phone** (between "Voice model" and "About"). One column:
1. Switch row: **"Let my phone use this computer"** + the one-sentence explanation under it.
2. Only when on: **"This computer"** section: name (inline edit), address + Copy, status line.
3. **"Phones"** section: the list (or "No phones paired yet.").
4. Primary button **"Pair a phone"**. Clicking it replaces the button (same place, under the list) with the **pairing
   card**; the list above stays visible. On success the new phone row appears in the list with a short `hl` highlight
   (1.5 s fade), and the card closes after 2 s.
5. **Advanced** (`<details>`, closed): "Download voices my phone needs" switch, Port field.

### P1-B · "Card takes the tab"

Same tab, but "Pair a phone" replaces the **whole tab body** with the pairing card (bigger code, 3rem), a "← Back"
text button at the top doing Cancel. Success shows the success state in the card for 2 s, then the tab body returns
with the new row highlighted.

### P1-C · "Card on top"

Same tab; "Pair a phone" stays at the bottom, but the pairing card opens **at the top of the tab** (above the switch
row, in a `bg2` box with a 2px `accent` left border), pushing the rest down; the tab body scrolls to the top.

### P2-A · "Header chip + popover line" (recommended)

- **Library:** in the library header, just before the Settings button: a chip (pill shape, 999px, 1px `line`, `bg2`,
  padding `.2rem .6rem`, .8125rem) with the `phone` icon (16px) + the phone name. Only while a phone has items in
  flight. `title` and `aria-label`: "Making audio for Galaxy S10+". Click → Settings on the Phone tab.
- **Reader:** in the pill popover, under the existing action buttons, one line with the `phone` icon + "Making audio for
  Galaxy S10+" (.8125rem `fg2`) as a text button → Settings on the Phone tab. Nothing in the pill itself.
- Two or more phones: "Galaxy S10+ and 1 more" (chip), "Making audio for 2 phones" (title / popover line).

### P2-B · "Floating chip"

The same chip, but fixed at the **top-right corner of the window** (1rem from the top and right) on every screen,
library and reader, above the page content (not over the pill, not over dialogs). Click → Phone tab.

## 3. The data the UI gets (contract; Opus writes the types, the mock and the Tauri adapter)

These are added to `frontend/src/desktop/commands/types.ts` by Opus **before** Fable builds the picked option; Fable
uses them as they are.

```ts
export type PhoneHelperListening = 'off' | 'starting' | 'ready' | 'failed';

/** Why a phone may not reach this computer; null when nothing is known to be wrong. */
export type PhoneHelperNotice =
  | { kind: 'windowsFirstListen' }                  // before the very first listen on Windows
  | { kind: 'windowsPublicNetwork' }                // the current Wi-Fi is "Public"
  | { kind: 'linuxFirewall'; commands: readonly string[] } // firewalld/ufw blocks it: copy-paste commands
  | { kind: 'noNetwork' }                           // no private LAN address
  | { kind: 'portInUse'; port: number };            // the chosen port is taken (another free port was not found)

export interface PairedPhone {
  peerId: string;            // 16 hex, stable
  name: string;              // "Galaxy S10+"
  state: 'making' | 'connected' | 'offline';
  /** ISO time of the last session; null if never connected since pairing. */
  lastSeenAt: string | null;
}

export type PhonePairing =
  | { kind: 'none' }
  | { kind: 'showing'; code: string /* 6 digits */; expiresAt: number /* Date.now() ms */; totalSeconds: number;
      wrongCodes: number /* 0–2 in this window */; trying: readonly string[] /* addresses with an attempt under way */ }
  | { kind: 'paired'; phoneName: string; peerId: string }
  | { kind: 'expired' }
  | { kind: 'tooManyWrongCodes'; lastFrom: string | null }   // the 3rd wrong code closed the window (security S4)
  | { kind: 'coolingDown'; until: number /* Date.now() ms */ }; // 10 wrong codes this hour: "Pair a phone" waits

/** Security S5: the helper only listens on networks the user allowed. */
export type PhoneHelperNetwork =
  | { kind: 'allowed'; name: string | null }   // Wi-Fi name when known
  | { kind: 'other'; name: string | null }     // on a network not allowed yet: not listening, not advertising
  | { kind: 'none' };                          // no private network

export interface PhoneModelRequest { bundleId: ModelBundleId; displayName: string; downloadBytes: number; phoneName: string; }

export interface PhoneHelperStatus {
  enabled: boolean;
  listening: PhoneHelperListening;
  computerName: string;
  /** "192.168.1.20:47878"; the first is the one to show. Empty while off. */
  addresses: readonly string[];
  notice: PhoneHelperNotice | null;
  network: PhoneHelperNetwork;
  phones: readonly PairedPhone[];
  pairing: PhonePairing;
  /** The ready-card: a phone asked for a voice this computer doesn't have. */
  modelRequest: PhoneModelRequest | null;
  /** The toast: which side should update. */
  versionMismatch: { update: 'computer' | 'phone'; phoneName: string } | null;
  downloadVoicesForPhone: boolean;
  port: number;
}

// DesktopCommands gains:
phoneHelperStatus(): Promise<PhoneHelperStatus>;
onPhoneHelperStatus(listener: (status: PhoneHelperStatus) => void): () => void;   // event "phone-helper", ≤ 2/s
phoneHelperSetEnabled(enabled: boolean): Promise<void>;
phoneHelperPairStart(): Promise<void>;     // also "New code"
phoneHelperPairCancel(): Promise<void>;
phoneHelperForget(peerId: string): Promise<void>;
phoneHelperRename(name: string): Promise<void>;          // this computer's name; 1–40 chars, trimmed
phoneHelperSetDownloadVoices(on: boolean): Promise<void>;
phoneHelperSetPort(port: number): Promise<void>;          // 1024–65535
phoneHelperDismissModelRequest(): Promise<void>;          // "Not now"
phoneHelperDismissVersionMismatch(): Promise<void>;
phoneHelperAllowThisNetwork(): Promise<void>;             // "Use on this network too"
openLink('windowsNetworkSettings')                         // new LinkId: opens ms-settings:network-wifi
```

The model card's **Download** calls the existing `modelDownloadStart(bundleId)`; its progress shows in the Voice model
tab as today (the card closes once the download starts).

## 4. Copy and states (all options)

### 4.1 Phone tab

- Tab label **"Phone"**.
- Switch row: label **"Let my phone use this computer"**; under it (.875rem `fg2`): "Your phone sends the sentences it is
  about to read; this computer turns them into speech and sends the audio back. Nothing leaves your home network, and
  nothing is saved here."
- **Windows, before the first listen** (`notice.kind === 'windowsFirstListen'`, shown under the switch row even while
  off, in a `NoticeBox` info): "Windows will ask whether Lectrice may use your network. Choose **Private networks**."
- **Network** (only when `enabled`, security S5): `network.kind === 'other'` → NoticeBox info instead of the "This
  computer" section's address and status: "Not on your home network, so your phone can't use this computer here."
  (+ " ({name})" after "network" when the name is known) and a button **"Use on this network too"**
  (`phoneHelperAllowThisNetwork`). `none` → the `noNetwork` line below. `allowed` with a name → meta under the switch:
  "On {name}".
- Section **"This computer"** (only when `enabled`):
  - Name: shows the name with a text button "Rename"; Rename turns it into an input (Enter saves, Esc cancels, max 40,
    empty refused silently = keeps the old name).
  - Address: the first address in mono + an icon button "Copy" (`useCopyFeedback` hook: "Copied" for 1.5 s). If there
    are more addresses, a meta line "Also: 10.0.0.5:47878".
  - Status line by `listening` / `notice`:
    - `starting`: spinner + "Starting…"
    - `ready`, no notice: check icon + "Ready for your phone"
    - `failed` or notice `portInUse`: err text "Port {port} is in use. Choose another port under Advanced."
    - notice `noNetwork`: "This computer isn't on a home network right now."
    - notice `windowsPublicNetwork`: NoticeBox warn: "Windows treats this Wi-Fi as a public network, so your phone can't
      reach this computer. Set it to Private in Settings → Network & internet → Wi-Fi → (your network)." + button
      **"Open network settings"** (`openLink('windowsNetworkSettings')`).
    - notice `linuxFirewall`: NoticeBox info: "Your firewall may block your phone. To allow it, run:" + each command
      in a mono block with a Copy icon button.
- Section **"Phones"**: rows `name` (1rem 600) + meta: `making` → "Connected · making audio", `connected` →
  "Connected", `offline` → "Last seen {relative}" ("just now" < 1 min, "5 min ago", "2 h ago", "yesterday", "3 days
  ago", else the date "12 Nov"), `lastSeenAt === null` → "Paired, not connected yet". Right end: text button
  **"Forget"** → a `ConfirmDialog`: title "Forget Galaxy S10+?", body "It will have to pair again to use this
  computer.", buttons [Forget] (danger) [Cancel]. Empty list: "No phones paired yet." (`fg2`). Shown also while off
  (so phones can be forgotten), but then the meta of every row is "Last seen …" style.
- **"Pair a phone"** primary button, shown only while `enabled` and no pairing card is open.
- **Advanced** `<details>` "Advanced": switch "Download voices my phone needs" + meta "Download without asking when your
  phone uses a voice this computer doesn't have."; field **Port** (number input, 5 chars wide, default 47878, Save
  button appears when changed; out of range → err text "Use a number from 1024 to 65535.").
- Help line at the bottom (meta): "On your phone: Settings → Computer helper. Both must be on the same Wi-Fi, not a guest
  network."

### 4.2 Pairing card

Security review S4 changed this part: a wrong code never brings a new code by itself; the third wrong code closes the
card's code, and only the user's click opens a new one.

- Container: `bg2`, radius 12px, padding 1.5rem, 1px `line`.
- **Showing:** heading "Pair a phone" (1rem 600); the code big in mono (2.25rem, 600, letter-spacing .08em) grouped
  `482 913` (a thin space between the groups); under it a 4px countdown bar (`line` track, `accent` fill) shrinking
  from full to empty over `totalSeconds` (computed from `expiresAt`, updated every 250 ms, **not** a live region) and
  the meta "Code for {computerName} · {m:ss} left"; then the steps (.875rem): "On your phone: Settings → Computer
  helper → Pair with a computer, then type this code." Button: **Cancel** (text button).
  - Accessibility: the code element has `aria-label="Pairing code 4 8 2 9 1 3"` (digits separated by spaces); the bar
    has `aria-hidden="true"`; the "left" meta is not live.
  - **Who's trying** (`trying` not empty): a line with a spinner under the steps: "A device at 192.168.1.34 is
    pairing…" (two or more: "Devices at 192.168.1.34 and 192.168.1.40 are pairing…"). If that isn't the user's phone,
    they see it at once.
  - `wrongCodes > 0`: err text above the code, `aria-live="polite"`: "A wrong code was typed (1 of 3)." / "(2 of 3)."
- **Paired:** check icon (24px, `accent`) + "Paired with {phoneName}" (1rem 600), `aria-live="polite"`; no buttons; the
  card closes after 2 s by itself (the UI hides it locally).
- **Expired:** "The code expired." + primary button **"New code"** (`phoneHelperPairStart`) + Cancel.
- **Too many wrong codes:** err icon + "Someone typed a wrong code 3 times, so pairing stopped." + meta "Last try from
  {lastFrom}." (when known) + primary **"Pair a phone"** (`phoneHelperPairStart`) + Cancel.
- **Cooling down:** "Too many wrong codes this hour. You can pair again in {n} min." (minutes rounded up, counted down
  locally from `until`) + Cancel. No button to start.

### 4.3 P3 · Voice-needed ready-card (any screen, same in all options)

The existing ready-card / toast pattern (`ExportToast` look: radius 12px, `bg2`, 1px `line`, bottom centre above the
pill; centred above the pill while the chapters rail is open as S3 A). Text: "Your phone uses the {displayName} voice.
Download it here ({MB} MB) so this computer can help?" Buttons: **Download** (primary) → `modelDownloadStart(bundleId)`
then the card hides; **Not now** (text) → `phoneHelperDismissModelRequest()`. If an export toast is showing too, the
export toast wins and this card waits until it is gone.

### 4.4 P4 · Version toast (any screen)

The S2 B error-title toast pattern. `update === 'computer'`: title "Update Lectrice on this computer", body "{phoneName}
has a newer Lectrice. Update this computer to help it." `update === 'phone'`: title "Update Lectrice on your phone",
body "{phoneName} has an older Lectrice. Update it to use this computer." ✕ → `phoneHelperDismissVersionMismatch()`.

## 5. Build instructions for Fable: the options file

- **One self-contained local file:** `design/2026-11-13-phone-helper-options.html` in this repo (lectrice-desktop).
  Never a published Artifact. No external assets, no CDN, no web fonts. All CSS and JS inline. No network calls.
- **Look:** copy the window frame, tokens, type, spacing, buttons, settings dialog (left tab list), NoticeBox,
  ConfirmDialog, toast and the library header from `design/2026-10-24-desktop-ux-options.html` (UX2 C = the settings
  dialog, UX3 C = the toast, UX4 A = About tab) and the real components in
  `../lectrice/frontend/src/desktop/components/` (`SettingsDialog`, `NoticeBox`, `ModalDialog`, `ExportToast`) and
  `../lectrice/frontend/src/styles/controls.module.css`. **No new colour tokens, no shadows.** Switch control: copy the
  one the app uses if any; else a 36×20 track (`line` off / `accent` on), 16px knob `bg`, real `<input type="checkbox"
  role="switch">`.
- **Icons:** `phone` (outline handset, 16/20px, stroke `currentColor`, 1.5px), `check`, `copy`, spinner: reuse the app's
  icon style (`frontend/src/components/icons/icons.tsx`, `src/desktop/components/icons.tsx`).
- **Prototype chrome:** top bar like the 2026-10-24 file: "Lectrice Desktop · Phone helper options" · item tabs
  **P1 · P2 · P3+P4** · option tabs **A · B · C** (P1), **A · B** (P2), none for P3+P4; the recommended option has a
  small "Recommended" tag · **State** select · **Size** 1280×800 / 900×700 · **Theme** System/Light/Dark · **System**
  Linux/Windows · **Fit** checkbox. A `<details>` note per option with its text from §2 and, for the recommended one,
  the one-line reason from §1. Deep links in the hash (`#item=p1&opt=a&state=showing&size=1280&theme=dark&os=windows&fit=0&shot=1`),
  `shot=1` hides the chrome.
- **States per item:**
  - P1 (each option): `off` · `off-windows-first` (Windows only) · `on-empty` (no phones, ready) · `on-phones` (3
    phones: "Galaxy S10+" making, "Pixel 8" connected, "Old tablet" offline 2 days ago) · `starting` · `showing` ·
    `wrong-code` · `checking` · `paired` · `expired` · `public-network` (Windows) · `linux-firewall` (Linux, two
    commands from desktop spec §5.3) · `port-in-use` · `no-network` · `rename` (name field in edit mode) ·
    `forget-confirm` · `advanced-open`.
  - P2 (each option): `library-one` · `library-two` · `reader-one` (reader with the popover open for option A; closed
    pill + chip for B) · `none` (no phone).
  - P3+P4: `model-card-library` · `model-card-reader` · `model-card-rail` (chapters rail open) · `toast-update-computer`
    · `toast-update-phone`.
- The countdown really runs in `showing` (2:00 → 0:00, then switch to `expired` on its own); "Copy" shows "Copied".
- Placeholder content: computer "Kia's laptop", address `192.168.1.20:47878`, extra address `10.0.0.5:47878`, code
  `482913` (wrong-code: `705 218`), library and reader text invented (gardens or software; **never text from the user's
  books**).
- **No visible scrollbars anywhere** (`scrollbar-width: none` + `::-webkit-scrollbar { display: none }`); scrolling
  still works.
- After building: screenshots of the recommended option's key states (P1-A `on-phones`, `showing`, `paired`,
  `public-network`; P2-A `library-one`, `reader-one`; P3 `model-card-library`) in light + dark, 1280×800, with headless
  Chrome (`google-chrome --headless --screenshot --window-size=1280,800 "file:///…#…&shot=1"`), saved to
  `design/screens/phone-helper-<item>-<opt>-<state>-<theme>.png`.

## 6. Build instructions for Fable: the app (the picked options P1-A, P2-A, P3, P4)

Opus has already added the §3 types, the mock (`createMockDesktopCommands` simulates the flows below) and the Tauri
adapter. Fable writes only components, CSS modules and their wiring:

- `src/desktop/components/SettingsDialog/PhoneTab.tsx` (+ styles in `SettingsDialog.module.css` or a new
  `PhoneTab.module.css`); `SettingsTab` gains `'phone'` (order: Voice model, Phone, About; label "Phone").
- `src/desktop/components/PairingCard/PairingCard.tsx` + `.module.css`.
- `src/desktop/components/PhoneChip/PhoneChip.tsx` + `.module.css` (library header chip) and the reader popover line
  (through the existing `readerShell.extraActions`, next to "Settings…").
- `src/desktop/components/PhoneVoiceCard/PhoneVoiceCard.tsx` (P3, reuse `ExportToast` styles where possible) and the P4
  toast (reuse the existing error-title toast component if there is one; else a small `PhoneVersionToast`).
- A hook `src/desktop/hooks/usePhoneHelper.ts`: subscribes to `onPhoneHelperStatus`, loads `phoneHelperStatus()` once,
  exposes the status + the commands; errors are logged with `console.error` like the other hooks.
- Pure helpers (relative "last seen" text, code grouping, digits aria label, countdown m:ss, chip text) in
  `src/desktop/utils/phoneHelper.ts`, with `node --test` tests in `tests/desktop.test.ts` (add to it).
- Wire it into `DesktopApp.tsx`: the Phone tab, the chip in `headerActions` before `SettingsButton`, the popover line,
  P3/P4 on any screen. Opening the chip/line → `setSettingsTab('phone')`.
- Follow `../lectrice/rules/CLAUDE_FRONTEND_RULES.md` (universal parts), the existing code style (named exports, CSS
  modules, no new dependencies, no antd), minimal comments. Run `npm run build`, `npm run lint`, `npm test` in
  `../lectrice/frontend` (all green) and check the mock app with `npm run dev:mock` (screenshots of the Phone tab
  states to `../lectrice/design/screens/phone-helper-app-*.png`). **Keep the uncommitted model changes in the
  frontend intact** (don't revert or reformat files you don't need to touch).
