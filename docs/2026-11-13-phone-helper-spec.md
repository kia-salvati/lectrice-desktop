# Lectrice Desktop: phone helper spec (2026-11-13)

Status: **decided by Opus 2026-11-13, for the user's review** (user request 2026-11-13: "Desktop helps the phone"; build
as recommended without waiting). Nothing is built. The full feature (protocol, pairing, security, the phone side, tests,
milestones) is in the main repo: **`../lectrice/docs/android-logic/24-desktop-helper.md`** ("file 24"). This file is the
desktop's part: what the desktop app runs, where it lives in this repo, its OS rules, its UI notes and its change list.
Words as in `2026-10-24-desktop-spec.md`. `UNVERIFIED` = checked in milestone H0 (file 24 §12).

## 1. What the desktop does

While the user has turned on **"Let my phone use this computer"** and Lectrice is open, the desktop:

1. advertises itself on the home Wi-Fi with mDNS (`_lectrice._tcp`, port 47878 by default),
2. accepts encrypted sessions (Noise IK) **only from paired phones**,
3. receives sentence items (`item_id`, `voice_id`, speech text) and makes them with the **same voice model the phone uses**,
4. sends each clip back as FLAC, and forgets the text and the audio as soon as it is sent.

It stores no book, no text and no clip from the phone, adds nothing to its library and logs only ids, counts, durations
and errors.

## 2. Architecture (clean, as the desktop spec §3)

```
src-tauri/ (shell)
  composition/   builds the helper server when the setting is on; gives it the EngineProvider + stores
  commands/      phone_helper_* commands (thin controllers)            ──event "phone-helper"──► web UI
crates/lectrice-desktop-infra/
  platform/      FirewallCheck, NetworkProfile (Windows: Private/Public), SleepInhibitor, ComputerName  (per OS)
  link/          FsPeerStore (paired phones), FsIdentityStore (key file 0600), MdnsAdvertiser (mdns-sd)
main repo core (by tag, v0.4.0):
  lectrice-link (feature "server")   protocol, Noise, SPAKE2 pairing, FLAC, server state machine     (file 24 C40, C41)
  lectrice-app  ServeSpeechHelper    sessions, priorities, CPU gate, EngineProvider port             (file 24 C48)
  lectrice-infra                     Kokoro engine (same adapter; revision() = front-end revision)   (file 24 C42)
```

- Only the composition root and `platform/` know the OS. The server use case sees ports only (`EngineProvider`,
  `PeerStore`, `IdentityStore`, `Advertiser`); nothing in the core knows about Tauri, mDNS or Windows.
- The server runs on Tauri's tokio runtime as one task that accepts connections and hands each to a blocking session
  thread from `lectrice-link` (the same code the tests use). No HTTP, no axum route, nothing reachable from the web view or
  the browser: the web UI only uses Tauri commands to control it.

### 2.1 Engines (changes the "two models are never in memory at once" rule, for the helper only)

| Phone asks for | Desktop has | What happens |
|---|---|---|
| the model the desktop UI uses now | loaded | **shared**: the same engine and the same `SpeechWorker`, with the new priorities `HelperUrgent` and `Helper` |
| another model | installed | a **helper engine** is loaded next to it, with its own worker; loaded on the first `Open`, unloaded after 5 min with no phone items. Allowed only when total RAM ≥ 8 GB (else the phone gets `Busy` while the desktop's own engine is a different model; UNVERIFIED RAM per engine, measured in H0) |
| any model | not installed | `Refused(HelperModelMissing, bundle_id)` + the download card (§6.3) |

- **One synthesis at a time on the machine** (CPU gate shared by both workers), so two engines never fight for the same
  cores. Threads per synthesis: the composition root's existing rule (half the logical CPUs, 2–8).
- **Priority order** (highest first): desktop `Now` > phone `HelperUrgent` > desktop `ReadAhead` > phone `Helper` (fill) >
  desktop `Export`. When the desktop's own listener is playing, each phone gets `Load { own_listener: true }`.
- An engine reload for the desktop's own model switch (desktop spec §3.4) sends `Bye(engine_switch)` to phones on the
  shared engine; they reconnect and `Open` again within seconds. A helper engine is not affected by the UI's switch.
- Engine ids and `revision` come from the same `BundleSpeechEngine` wrapper the desktop already uses (model contract §5):
  Full `kokoro-v1.0`, Fast `kokoro-v1.0-lectrice-fast-v1`, Small `kokoro-v1.0-lectrice-small-v1`.

## 3. Lifetime: when the helper runs

**Recommendation (followed): only while Lectrice is open** (the window may be minimized). No tray, no autostart, no
service in v1.

| Option | For | Against | Verdict |
|---|---|---|---|
| **While the app is open** | nothing hidden running; no tray libraries; matches desktop spec §11.6 ("no tray icon") | the user must leave Lectrice open (minimized) | **v1** |
| Tray icon ("keep helping in the background") | the window can be closed | Linux tray needs `libayatana-appindicator`, GNOME shows nothing without an extension; another lifecycle to test | later (H-later), opt-in |
| System service / autostart | always ready | a network listener that runs without the user knowing; installer and permissions work; against "nothing hidden" | no |

- **Closing the window while a phone is connected:** the native close dialog (desktop spec §11.6) gains a line: "Your
  phone is using this computer for speech. It will carry on by itself." [Quit] [Cancel]. Quit sends `Bye(quit)` to every
  phone first. The sentence being made for a phone is dropped, also when the helper is turned off: nobody waits for it,
  and the phone speaks it itself (order of closing: `src-tauri/src/closing.rs`).
- **Sleep:** while phone items are queued or being made, the desktop holds an **idle-sleep inhibitor** (`keepawake`,
  idle only, not the display), released 2 minutes after the queue empties. A user-requested sleep (lid, menu) is never
  blocked; on a suspend notice (logind `PrepareForSleep` / `WM_POWERBROADCAST`), the desktop sends `Bye(sleeping)` when it
  can. The phone copes either way (file 24 §3.9).

## 4. Files and folders

| What | Linux | Windows |
|---|---|---|
| Identity key (X25519 private key) | `~/.local/share/app.lectrice.desktop/link/identity.key` (mode `0600`) | `%LOCALAPPDATA%\app.lectrice.desktop\link\identity.key` (user-only ACL; wrapped with DPAPI, user scope, by the small `lectrice-desktop-dpapi` crate: `LKD1` + the blob. A plain key from an older build is wrapped on the next start; if Windows can't wrap it, it stays plain and the log says so. **Not run on Windows yet**: check in H5) |
| Paired phones | `…/link/peers.json` `[{ peer_id, name, static_pub, paired_at, last_seen_at }]` (≤ 8) | same |
| Settings | the desktop settings store: `phoneHelperEnabled` (default off), `computerName` (default: the OS host name), `downloadVoicesForPhone` (default off), `port` (default 47878) | same |
| Clips, text | **nothing on disk** | same |

## 5. Network, firewall, OS rules

### 5.1 Listening

- Bind `0.0.0.0:47878` and `[::]:47878` **only while the setting is on** (a free port if taken; mDNS tells the phone).
  Turning it off closes the socket and stops advertising at once (`Bye(helper_off)` to connected phones).
- Every accepted connection: peer address must be private / link-local (file 24 §3.3; CGNAT 100.64/10 refused); 5 s
  handshake timeout; ≤ 16 half-open connections; per-address back-off after 3 failed handshakes (60 s).
- mDNS with `mdns-sd` (Apache-2.0 OR MIT; pure Rust; Linux and Windows). TXT: `v=1`, `id=<16 hex of the key hash>`,
  `pair=0|1`. Instance name = `computerName`. Advertised on all non-loopback, non-virtual interfaces that have a private
  address (skip Docker/libvirt/WSL bridges by name prefix + address range, UNVERIFIED list in H0).

### 5.2 Windows

- Windows Defender Firewall shows its "allow this app" prompt the first time Lectrice listens. The NSIS installer is
  per-user (no admin), so it can't add a rule silently. **Plan:** before the first listen, the Phone tab shows one line:
  "Windows will ask whether Lectrice may use your network. Choose **Private networks**." Then the prompt appears.
- **Network profile check:** if the current network is **Public**, Windows blocks inbound connections even with the rule.
  The tab shows "Windows treats this Wi-Fi as a public network, so your phone can't reach this computer. Set it to Private
  in Settings → Network & internet → Wi-Fi → (your network)." with a button opening `ms-settings:network-wifi`. Read
  through `INetworkListManager` (the `windows` crate) in `platform/windows`. **Not built:** the Public / Private mark
  isn't read, so this notice never shows.
- **Network identity (built 2026-11-14):** as on Linux, a network is known by its default gateway's MAC address
  (`gw-<mac>`), and the helper listens only on the networks in `allowed_networks`, only on that adapter's home-range
  addresses. The small `lectrice-desktop-winnet` crate reads the adapters (`GetAdaptersAddresses`) and the gateway's
  MAC from Windows' neighbour table (`GetIpNetEntry2`; nothing is sent); the choice of adapter is plain code in
  `platform/adapters.rs`. No gateway MAC yet = no network = not listening. **Not run on Windows yet**: section 10 of
  the Windows test checklist.
- mDNS on Windows: Windows' own mDNS responder also uses UDP 5353; `mdns-sd` shares the port (UNVERIFIED on the user's
  PC; H0). If advertising fails, the phone can still pair by typed address (the tab always shows it).

### 5.3 Linux

- **Fedora Workstation** (`firewalld` zone `FedoraWorkstation`) allows inbound TCP/UDP 1025–65535 and mDNS by default: no
  action. **Ubuntu** (`ufw` off by default): no action. If `firewalld` is active with a stricter zone, or `ufw` is active,
  the tab shows the copy-paste command (no automatic changes, no root):
  - `sudo firewall-cmd --add-port=47878/tcp --add-service=mdns --permanent && sudo firewall-cmd --reload`
  - `sudo ufw allow 47878/tcp && sudo ufw allow 5353/udp`
  Detection: `FirewallCheck` asks `firewalld` over D-Bus (zone of the default interface) or reads `ufw status`; on any
  doubt it shows the hint only after a phone failed to connect (the phone's typed-address path is the test).
- Flatpak is not a target; `.deb`/`.rpm` run unsandboxed, so no portal is needed.

## 6. UX notes (input for the design brief; no mockups)

Design follows the desktop's picked patterns: the **settings dialog** (UX2 C) gets a new tab, toasts per S2 B, and the
"ready card" pattern (UX3 C) for one-off notices. The user picks from Fable's options as usual.

### 6.1 Settings dialog → new tab "Phone"

- Top: switch **"Let my phone use this computer"** + one sentence: "Your phone sends the sentences it is about to read;
  this computer turns them into speech and sends the audio back. Nothing leaves your home network, and nothing is saved
  here."
- Below the switch, only when on: **"This computer"** row: name (editable inline, default the host name), the address
  `192.168.1.20:47878` (copy button), and a status line ("Ready for your phone" / the firewall or Public-network notice of
  §5).
- **"Phones"** list: per paired phone: name, "Connected · making audio" / "Connected" / "Last seen yesterday", and
  "Forget". Empty: "No phones paired yet."
- Primary button **"Pair a phone"** → the pairing card (§6.2).
- Advanced (collapsed): "Download voices my phone needs" (off), port.

### 6.2 Pairing card (inside the tab, not a new window)

- Big 6-digit code (monospace, grouped `482 913`), a 2-minute countdown bar, the computer name, and the steps: "On your
  phone: Settings → Computer helper → Pair with a computer, then type this code." Cancel button.
- States: waiting · "Galaxy S10+ is pairing…" · success ("Paired with Galaxy S10+", card closes after 2 s) · "A wrong code
  was typed. Here is a new one." · expired ("The code expired." + "New code").
- Accessibility: the code is announced digit by digit; the countdown is not a live region.

### 6.3 Status while working

- **App header chip** (library and reader): a small `phone` icon + "Galaxy S10+" while a phone has items in flight;
  tooltip "Making audio for Galaxy S10+". Click → the Phone tab. Hidden when no phone is connected. No sounds, no
  notifications.
- **Model missing for the phone:** a ready-card (UX3 C pattern) on any screen: "Your phone uses the Fast voice. Download
  it here (111 MB) so this computer can help?" [Download] [Not now]. "Not now" hides it until the phone asks again in a
  later session.
- **Version mismatch:** a toast: "Your phone's Lectrice is newer. Update Lectrice on this computer to help it." (or the
  reverse).
- The desktop's own player is unchanged; when both play, the desktop simply has priority.

### 6.4 Close dialog

- One extra line in the existing native close dialog (§3).

## 7. Change list (desktop repo; core changes are file 24's C40–C48)

| Id | Change | Where |
|---|---|---|
| D20 | Pin core **v0.4.0** (with `lectrice-link` `server`, `ServeSpeechHelper`, the engine `revision()`) | `Cargo.toml` |
| D21 | `EngineProvider` adapter: lend the loaded engine/worker when ids match, else load a helper engine from an installed bundle (RAM rule §2.1); CPU gate shared with the UI's worker | `src-tauri/src/composition/` |
| D22 | Helper server lifecycle: start/stop on the setting, accept loop, sessions, `Bye` on quit/sleep/switch | `src-tauri/src/composition/` + a small `helper/` module |
| D23 | `FsPeerStore`, `FsIdentityStore` (0600 / user-only ACL), `MdnsAdvertiser` (`mdns-sd`), interface filter | `crates/lectrice-desktop-infra/src/link/` |
| D24 | Per-OS `FirewallCheck`, `NetworkProfile` (Windows), `SleepInhibitor` (`keepawake`), suspend notice, `ComputerName` | `crates/lectrice-desktop-infra/src/platform/` |
| D25 | Tauri commands: `phone_helper_status`, `phone_helper_set_enabled`, `phone_helper_pair_start` (→ code, expiry, addresses), `phone_helper_pair_cancel`, `phone_helper_forget(peerId)`, `phone_helper_rename(name)`, `phone_helper_download_model(bundleId)`; event `phone-helper` (≤ 2 per second) | `src-tauri/src/commands/` + capability file |
| D26 | Frontend (main repo `frontend/src/desktop/`): Phone tab, pairing card, header chip, model card, toasts; mock commands for Fable | main repo frontend, released with core v0.4.0 |
| D27 | Close dialog line; settings keys | `src-tauri/` |
| D28 | `THIRD-PARTY-LICENSES` regenerated (snow, spake2, postcard, flacenc, mdns-sd, keepawake, windows) | build scripts |

## 8. Tests (desktop side; the protocol and link-drop tests live in the core, file 24 §13)

- `lectrice-desktop-infra`: peer/identity stores (atomic writes, permissions 0600 on Linux), interface filter, firewall
  parsers (`ufw status` samples, firewalld D-Bus replies from fixtures), network-profile mapping (Windows, unit-tested with
  a fake).
- Composition: helper on/off starts/stops the listener and the advertiser; shared vs helper engine choice; the CPU gate;
  quit sends `Bye`.
- With the core's `FaultyLink` + a fake phone client (from `lectrice-link` `client`): a full session against the real
  desktop composition with a fake engine: pair, make 100 items, the desktop's own `Now` pre-empts, model switch mid-
  session, sleep notice.
- Manual (H5): Linux laptop + S10+; the user's Windows PC (firewall prompt, Public network notice, mDNS next to Windows'
  responder). Checklist added to `2026-10-25-windows-test-checklist.md` when built.

## 9. Done when

- [ ] The Phone tab turns the helper on/off; pairing by code works from the S10+; the address shown works for manual entry.
- [ ] Windows: the firewall prompt appears once with the explanation first; on a Public network the notice shows.
- [ ] Linux (Fedora): works with the default firewall; the hint appears under a strict zone.
- [ ] A phone session makes audio while the desktop plays its own book (desktop first, phone continues from its buffer).
- [ ] A different model on the phone → the download card → after download the phone connects by itself.
- [ ] No sentence text in `logs/lectrice.log`; nothing new under the cache or library folders after a session.
- [ ] Quit, lid close and helper off each reach the phone as the right `Bye` reason (or a 15 s timeout).

## 10. Open questions (recommended answer followed)

| # | Question | Recommendation |
|---|---|---|
| 1 | Run in the background when the window is closed? | **No in v1**; opt-in tray later. |
| 2 | Add a firewall rule automatically? | **No** (needs admin/root); explain the OS prompt (Windows) or show the command (Linux). |
| 3 | Two engines in RAM? | **Yes, only for the helper and only with ≥ 8 GB RAM**; one synthesis at a time. |
| 4 | Download the phone's model without asking? | **No**; one card, an opt-in setting for automatic. |
| 5 | Desktop GPU for the helper? | **Later**: the same `EngineProvider` would hand out a GPU engine with its own engine id; the phone would then need the same id, so a GPU engine helps the phone only if its output is accepted as the same voice (a later decision). |

Effort for the desktop part (H3): **4–5 days** of agent work plus the design pass, inside file 24's ~5–6 weeks total.
