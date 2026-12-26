# Aka

**A lightweight, local-first AI desktop companion built with Rust, Tauri, and SQLite.**

[简体中文](README_zh.md) · [Releases](../../releases) · [v0.6.2 Release Notes](docs/releases/v0.6.2.md) · [UECA Frontier Architecture](docs/UECA-Frontier.md)

![Rust](https://img.shields.io/badge/Rust-Core-orange) ![Tauri 2](https://img.shields.io/badge/Tauri-2-blue) ![SQLite](https://img.shields.io/badge/SQLite-Local--First-003B57) ![Windows x64](https://img.shields.io/badge/Windows%20x64-Portable-0078D6) ![11 Languages](https://img.shields.io/badge/UI-11%20Languages-2ea44f)

**Aka** runs as a standalone portable app on Windows x64 (with macOS/Linux screen-capture, desktop-sensing, and CUA backends in source) and ships with **Dafeiyu** (a blue-haired whale girl) as the default companion. Extract and run `Aka.exe` to interact with the desktop pet offline; connect any OpenAI-compatible Chat Completions API to unlock conversation, auditable long-term memory, opt-in desktop tools, and **UECA Frontier** continuous self-growth.

---

## Why Aka

- **Lightweight & Portable**: Rust core + Tauri 2 shell + SQLite. No Electron bloat, no cloud account, no installer required — unzip to any writable folder and run `Aka.exe`.
- **Model-Agnostic & Offline-Capable**: Works offline as an interactive desktop pet, or connects to any OpenAI-compatible Chat Completions endpoint (cloud or local loopback).
- **Auditable Long-Term Memory & Continuous Growth ([UECA Frontier](docs/UECA-Frontier.md))**:
  - SQLite-authoritative storage for cross-session dialogue, long-term memories, personal projects, and reminders;
  - Continuous affect field (valence, arousal, energy), evolving viewpoints, and autonomous idle reflection even with all external tools off;
  - Every inferred preference and memory can be inspected with dated evidence, corrected, retracted, or permanently forgotten, with verified snapshot backups.
- **Natural, Non-Intrusive Desktop Interaction**:
  - Auto-segmented speech bubbles, head-floating thought bubbles while thinking, taskbar roaming, cursor gaze tracking, drag pendulum lag, and throw/bounce physics;
  - 24 built-in inline stickers plus hot-reloaded custom stickers, clipboard image paste (`Ctrl+V`) for vision models, voice input, and structured option cards (`pet_ask`);
  - Proactive messages automatically wait while you are typing, in full-screen apps, or resting.
- **Opt-In Tool Library (Off by Default)**:
  - Independent switches for a **collapsible multi-tab WebView2 browser**, **screen visual perception**, **desktop input control (CUA)**, and **controlled terminal execution (`cua_terminal`)**;
  - Disabled tools are never exposed to the model; `cua_terminal` is non-interactive with 1–30 s timeouts and bounded output, and CUA typing into terminal windows or `Win+R` is blocked while terminal permission is off.
- **Highly Customizable & 11-Language UI**:
  - Import transparent PNG, WebP, GIF, or JPEG images, or compatible Live2D packs, and switch back to Dafeiyu anytime;
  - Isolated per-profile storage, editable personas, three multilingual seed personas (Dafeiyu, Winter, Whale), and 11 UI languages (`zh-CN`, `zh-TW`, `en`, `ja`, `ko`, `fr`, `de`, `es-419`, `pt-BR`, `it`, `ru`).

---

## Quick Start

### Option 1: Portable Windows Build (Recommended)

1. Download `Aka-windows-x64.zip` from [Releases](../../releases) and extract it to an empty writable folder (requires Windows WebView2 Runtime, preinstalled on most Windows 10/11 systems).
2. Double-click `Aka.exe` to start offline.
3. Click the gear icon → **Model & Connection**, enter a full Chat Completions URL (e.g. `https://api.example.com/v1/chat/completions`), model ID, and API key, then save and connect.
   - Plain HTTP is restricted to loopback (`127.0.0.1` / `localhost`).
   - To pass credentials for a single session without saving them, launch via `Start-Aka.ps1`.

<details>
<summary><strong>Option 2: Build & Test from Source (Windows x64)</strong></summary>

Requires Windows x64, stable Rust (MSVC C++ Build Tools + Windows SDK), Node.js 20+, and WebView2 Runtime. Run in PowerShell from the repository root:

```powershell
$ErrorActionPreference = 'Stop'
$env:CARGO_TARGET_DIR = Join-Path $PWD 'target'
$env:RUSTFLAGS = '-D warnings'
foreach ($crate in 'aka-core','aka-pet') {
    cargo test --locked --manifest-path "$crate/Cargo.toml"
    if ($LASTEXITCODE) { throw $crate }
    cargo build --locked --release --manifest-path "$crate/Cargo.toml"
    if ($LASTEXITCODE) { throw $crate }
}
node --test "aka-core/tests/*.test.mjs" "aka-pet/tests/*.test.mjs"
if ($LASTEXITCODE) { throw 'Node tests failed' }
New-Item -ItemType Directory -Force target/portable | Out-Null
Copy-Item target/release/aka-pet.exe target/portable/Aka.exe
Copy-Item target/release/aka-core.exe,target/release/WebView2Loader.dll,aka-pet/Start-Aka.ps1 target/portable/
Copy-Item LICENSE,THIRD_PARTY_LICENSES.md,README.md,README_zh.md target/portable/
New-Item -ItemType Directory -Force target/portable/docs | Out-Null
Copy-Item -Recurse -Force docs/releases target/portable/docs/
Start-Process ./target/portable/Aka.exe
```

</details>

---

## Architecture

- `aka-pet/`: Tauri 2 desktop shell handling character rendering (`web/dafeiyu.mjs` and custom/Live2D rigs), desktop physics, speech bubbles, settings UI, tool bridge, and proactive inbox.
- `aka-core/`: Standalone Rust child process communicating over stdio JSON, managing SQLite storage, memory retrieval, agent tool loop, and the UECA Frontier state machine.

---

## Advanced Guides & Reference

[Desktop chat](aka-core/src/conversation.rs) uses up to six visible turns for pacing and the last three for mood cues and questions. These signals reset after a half-hour pause. With learning enabled, the model can also reference relevant preferences and recent message lengths. [103 fictional examples](aka-core/src/voice-examples.json) illustrate Dafeiyu’s voice. Nine recurring scenes illustrate the core voice. For messages up to 120 characters, the longest matching phrase can supply one rhythm example. Recent matches and previously used lines are skipped. The model also sees the last expressive cue’s distance, word overlap and short-turn runs. Configured personas and explicit style requests take priority. Repeating an explicit expression renews its 45-second hold. Automatic bubble breaks keep the original timer.

During desktop chat, the model can outline two to six steps and show the current step alongside tool activity. With browser access enabled and mounted, consecutive public page reads run in groups of up to three. Duplicate URLs are fetched once per group. A progress update does not schedule future work.

Use `/tasks` to inspect saved plans and `/tasks pause ID`, `/tasks resume ID` or `/tasks cancel ID` to manage them. Personal activities can only wait, move or hold a pose. The activity log separates sampled poses from task progress.

Independent assignments can be scheduled together. Up to three background analyses can run during desktop chat. Movement, poses and messages are verified individually. After a restart, unfinished analysis can run again from the saved step and use additional budget.

Searches can retry with up to two alternate terms from the request. Analysis can use permitted subscription notes. Three consecutive failures to match required text or JSON format block the task for review.

On Windows, enable both screen access and computer control to inspect controls by exact window title during chat. The app asks before editing fields, invoking buttons, selecting items, toggling options or expanding lists. Ambiguous windows, stale controls and user takeover stop the operation. A button press without an observed expected change remains unverified. Background tasks cannot operate these controls.

With learning enabled, planning considers completion, blocks, retries, recovery and elapsed time from visible tasks. When search order is flexible, a better term can move ahead after at least two misses on the primary term and two completed tasks with successful alternative matches. Explicit order is preserved. Withdrawing source evidence or disabling learning removes its influence on future decisions.

Use `/tasks done` to list completed tasks. Use `/tasks export ID` for plain text or `/tasks csv ID` for a rectangular JSON array of rows. The desktop app creates a new file in Documents and reads it back to verify the contents.

Automatic reflection can schedule a follow-up across restarts. Due commitments may bypass the usual reflection interval while respecting rest, quiet hours and budgets. Proactive shares expire after two hours and count toward the daily quota on display confirmation.

<details>
<summary><strong>Customization: Avatars, Live2D, Personas & Stickers</strong></summary>

- **Personas**: Ships with Dafeiyu (UECA Frontier enabled automatically) plus Winter and Whale seed personas under **Persona & Data → Edit Persona**.
- **Custom Avatars**: Import PNG, WebP, GIF, or JPEG images, or a Live2D folder containing `.model3.json`, renderer-specific `.rig.json`, `.rig.bin`, and a PNG/WebP atlas (standard Cubism `.moc3` files cannot be loaded directly).
- **Custom Stickers**: Place `.png`, `.webp`, or `.gif` files in `local-data/stickers/` next to `Aka.exe`. File basenames automatically become `[name]` inline sticker tokens.
- **Language**: Follows the system locale by default and can be switched under **Desktop Pet & Appearance → Language**. Some recently added controls and messages are currently in Simplified Chinese only.

</details>

<details>
<summary><strong>Companionship, Growth, Evidence & Subscriptions</strong></summary>

- **Preference & Evidence Audit**: Open **Companionship & growth** to review personal preferences, shared memories, projects, reading notes, and the past seven days. Explicit choices apply immediately; inferred interests, style, and habits require evidence from three different days. You can search quotes/contexts, withdraw individual sources, correct or forget nicknames/topics/experiences/jokes/habits/opinions (opinions stay separate from user quotes), and stop learning removed topics. Clearing chat removes associated preferences and shared memories while keeping separate memories and backups intact.
- **Automatic Thinking & Proactive Pacing**: Uses a separate daily budget (64 requests and 400,000 tokens by default; estimated if the provider omits usage) and supports an optional background model on the same endpoint. Reflection and proactive sharing have separate controls; casual speech skips review and cited messages require an evidence check. Adaptive mode delivers up to five spontaneous messages per day and backs off after unanswered messages. Quiet mode keeps scheduled alarms and direct chat active. Delivery is deduplicated across restarts.
- **Private exploration** — Aka can follow an interest or stay silent without delaying the next scheduled reflection. Chat and reflection share recent contact, input idle time and elapsed time since a window switch. With browser permission, reflection can read public HTTPS text independently of subscriptions. Excerpts go to the configured model. A successful read closes tools for the turn. Page-based messages require a matching quote and are dropped if browser access is revoked.
- **Public Web Subscriptions (Off by Default)**: Requires browser permission, automatic thinking, and explicit HTTPS URLs without query strings. Reads only public static text or the first feed entry (no sign-in, redirects, or scripts). Excerpts enter model requests when learning is enabled; disabling subscriptions clears subscription notes. Original sources can be labeled as `approved URL | publisher`; reposts do not count as independent support.

</details>

<details>
<summary><strong>Bedtime Schedule, Conversation Controls & Local Reading</strong></summary>

- **Bedtime (`/sleep`)**: With Core connected, send `/sleep 23:30 08:00` in desktop chat (check local dates/times in the confirmation). Each profile holds one interval; a new booking replaces the previous one. Use `/sleep` to inspect or `/sleep cancel` to cancel/wake early. Reopening Aka during the interval restores sleep (bed and quilt apply to the built-in figure); expired intervals are skipped, and bookings never launch a closed app. Chat, taps, and reminders keep scheduled sleep in place.
- **Bubble Paging & Interruptions**: Long replies page automatically; hover to pause and move away to continue. You can pause an active reply, send follow-ups, or interrupt desktop control with manual input (actions already executed cannot be undone). Background reflection uses a restricted tool set.
- **Transcript & Local Reading**: Local transcripts retain messages beyond the recent context window and are searchable by source, date, role, or text. Local reading resumes with excerpts and progress across restarts (offline time does not count as activity). Also includes profile search, routine controls, interrupted chat recovery, crash recovery, reading speed, and desktop avoidance.

</details>

<details>
<summary><strong>Backups, Upgrades & Offline Recovery</strong></summary>

- **Upgrading**: Keep the entire `local-data/` folder when upgrading. Upgrading replaces the built-in figure with Dafeiyu while preserving imported figures and saved personas (switch existing profiles under **Persona & Data**). Older single-file snapshots contain Memory only.
- **Paired Backups & Snapshots**: Preview paired Memory + dialogue backups before restoring to a separate directory; clearing chat offers a backup by default. Treat transcripts, version history, and snapshots as unencrypted private files.
- **Offline Legacy Merge**: To merge two compatible legacy Memory ZIPs from the same profile offline, run in PowerShell beside the executables (the destination must be new; current documents win conflicts):
  ```powershell
  ./Recover-Memory.ps1 -BackupZip ./older.zip -CurrentZip ./latest.zip -NewProfile ./recovered
  ```

</details>

---

## Privacy & License

All runtime data is stored beside the executable in `local-data/` (profiles, SQLite databases, settings, imported assets) and `webview/` (browser cache). Saving API keys via Windows DPAPI is opt-in. Chat and autonomous reflection send relevant context to your configured model endpoint. Distribute clean builds only; never share a used `local-data/` directory.

Licensed under the [MIT + NO CLAUDE License (MITNC-1.0)](LICENSE) (`LicenseRef-MITNC-1.0`, a custom license with an exclusion clause rather than an OSI-approved open source license). Prior releases distributed under AGPL-3.0-or-later remain available under AGPL-3.0-or-later to their existing recipients. Third-party notices and MPL-2.0 source links are listed in [THIRD_PARTY_LICENSES.md](THIRD_PARTY_LICENSES.md). Only import third-party assets you have permission to use.
