# Aka · Standalone AI Desktop Companion

[简体中文](README_zh.md) · [v0.5.0 release notes](docs/releases/v0.5.0.md)

**Aka** is a lightweight standalone desktop companion built with Rust, Tauri, and SQLite, featuring **Dafeiyu**, a blue-haired whale girl, as the default companion. A Windows x64 build is provided; the source also contains macOS/Linux screen-capture, desktop-sensing, and CUA backends. Extract into any writable folder and run `Aka.exe` to use the desktop pet and settings panel offline; connect any OpenAI-compatible Chat Completions API to enable conversation, long-term memory, optional tools, and **UECA Frontier** continuous self-growth.

Upgrading replaces the built-in figure with Dafeiyu. Imported figures and saved personas stay in place. To switch an existing profile, choose Dafeiyu under **Persona & Data**.

## Bedtime and automatic paging

With Core connected, send `/sleep 23:30 08:00` in desktop chat. Check the local dates and times in the confirmation. Each profile holds one interval. A new booking replaces the previous one. Use `/sleep` to check it or `/sleep cancel` to cancel or wake early.

Reopening Aka during the interval restores sleep. Expired intervals are skipped. A booking does not launch a closed app. Chat, taps and reminders leave scheduled sleep in place. The bed and quilt belong to the built-in figure. Long replies advance automatically. Hover to pause and move away to continue.

## Companionship & growth

Open **Companionship & growth** to review personal preferences, shared memories, projects, reading notes and the past seven days. Explicit choices take effect immediately. Repeated inferred interests, style and habits need evidence from three different days. Removing a preference stops learning that topic. Clearing chat removes the associated preferences and shared memories.

Automatic thinking has a separate request and token allowance (15 requests and 250,000 tokens per day by default). Usage is estimated when the service does not report it. The optional background model uses the current endpoint. Adaptive mode delivers up to five spontaneous messages per day and extends the interval after unanswered messages. Quiet mode leaves scheduled alarms and direct chat available.

Public subscriptions are off by default. They require browser permission, automatic thinking and explicit HTTPS URLs without query strings. Only public static text or the first feed entry is read. No sign-in, redirects or script execution. With learning enabled, excerpts are sent to the configured model. Disabling subscriptions clears subscription notes. Keep the whole local-data folder when upgrading. Older single-file snapshots contain Memory only.

### Evidence, reading and backups

- Preview paired Memory and dialogue backups. Restore to a separate directory. Clearing chat offers a backup by default. Protect these unencrypted files.
- Search quotes and contexts, review dated evidence, withdraw individual sources and correct inferred preferences.
- Resume local reading and see excerpts and progress. Offline time does not count as activity.
- Prioritize or mute topics. Proactive messages wait during input, full-screen use and rest. Delivery is deduplicated across restarts.
- Inspect sources, context and conflicting meanings. Label original sources with an approved URL and publisher separated by a vertical bar. Reposts do not count as independent support. Automated checks can misclassify sources.
- Confirm, correct and forget nicknames, shared topics, experiences, jokes, habits and opinions. Opinions stay separate from user quotes.

Also includes profile search, routine controls, interrupted chat recovery, crash recovery, reading speed and desktop avoidance. Some new controls and messages are in Simplified Chinese only.

## Features

- **Offline-Ready Desktop Pet & Physics**: Built-in layered whale girl (`web/dafeiyu.mjs`) with taskbar roaming, cursor gaze tracking, drag pendulum lag, throw/bounce physics, sleep posture, and multi-resolution app icon.
- **UECA Frontier Continuous Self & Memory** (activates automatically for both the default Aka persona and custom personas once a model is connected):
  - SQLite-authoritative state for cross-session dialogue, searchable/correctable/retractable long-term memories, and persistent reminders;
  - Continuous affect field (valence/arousal/energy), evolving self-model and independent viewpoints, time-scoped user boundaries, semantic lesson revision and hard forget, personal projects, and curiosity seeds;
  - Autonomous idle reflection, recall, interest evolution, and private journaling even with all external tools disabled (see [docs/UECA-Frontier.md](docs/UECA-Frontier.md)).
- **Natural Desktop Conversation**:
  - Auto-segmented speech bubbles, head-floating thought bubbles while thinking, and a compact auto-wrapping composer that folds after sending;
  - 24 built-in inline chat stickers plus hot-reloaded custom stickers from `local-data/stickers/`;
  - Clipboard image paste (`Ctrl+V`) for vision models, voice input, and structured option cards (`pet_ask`).
- **11-Language UI & Seed Personas**:
  - Simplified Chinese, Traditional Chinese, English, Japanese, Korean, French, German, Latin American Spanish, Brazilian Portuguese, Italian, and Russian; follows the system locale by default and can be changed under **Desktop Pet & Appearance → Language**;
  - Three multilingual seed personas — Dafeiyu, Winter, and Whale — can be applied in **Persona & Data** and edited afterwards.
- **Opt-In Tool Library (Off by Default)**:
  - Independent switches in Settings → Tool Library for **built-in collapsible browser (multi-tab WebView2)**, **screen visual perception**, **desktop input control (CUA)**, and **controlled terminal execution (Terminal)**. All four are off by default and disabled tools are not exposed to the model;
  - `cua_terminal` runs only non-interactive commands with a 1–30 second timeout and bounded output. While terminal permission is off, CUA typing into terminal windows and the Win+R Run box are blocked too.
- **Custom Avatars & Profiles**:
  - Import transparent PNG, WebP, GIF, or JPEG images, or compatible Live2D packs, and switch back to Dafeiyu anytime;
  - Isolated per-profile storage and custom persona editing.

## Architecture

- `aka-pet/`: Tauri desktop shell handling rendering, physics, taskbar interaction, speech bubbles, settings window, tool bridge, and proactive inbox.
- `aka-core/`: Standalone Rust child process communicating over stdio JSON, managing SQLite storage, memory retrieval, tool loop, and UECA Frontier state.

## Quick Start

### Option 1: Prebuilt Portable Zip

Download `Aka-windows-x64.zip` from [Releases](../../releases), extract to an empty writable folder, and run `Aka.exe` (requires Windows WebView2 Runtime, preinstalled on most Windows 10/11 systems).

### Option 2: Build & Test from Source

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

## Setup & Customization

1. **Connect a Model**: Open the gear → **模型与连接**, enter a full Chat Completions URL (e.g. `https://api.example.com/v1/chat/completions`), model ID, and API key, then choose **保存并连接**. Plain HTTP is restricted to loopback (`127.0.0.1` / `localhost`). You can also launch via `Start-Aka.ps1` to pass credentials for a single session without saving them.
2. **Persona**: Ships with the default Dafeiyu persona with UECA Frontier enabled automatically; choose one of the three seed personas or write a custom persona under **Persona & Data → Edit Persona**.
3. **Custom Avatars**: Import PNG, WebP, GIF, or JPEG images, or a Live2D folder containing `.model3.json`, renderer-specific `.rig.json`, `.rig.bin`, and a PNG/WebP atlas (standard Cubism `.moc3` files cannot be loaded directly).
4. **Custom Stickers**: Drop `.png`, `.webp`, or `.gif` files into `local-data/stickers/` next to `Aka.exe`. File basenames become `[name]` sticker tokens automatically.

## Conversation and recovery

- Pause an active reply or send a follow-up. Manual input can interrupt desktop control. Stopping cannot undo actions already performed. Background reflection has a restricted tool set.
- Search local messages by source, date, role or text. The transcript keeps messages beyond the recent context window. An upgrade can only recover messages the previous build retained. Relevant excerpts, open topics and routine information can enter model requests.
- Reflection and proactive sharing have separate controls. Reviewing evidence before sharing can use an additional model request. Disabling sharing still allows scheduled reflection.
- Review persona and memory versions or create a verified Memory snapshot. Restoring creates a separate directory. Keep the original profile for verification. Treat transcripts, versions and snapshots as unencrypted private files. Clearing a conversation does not erase separate memories or their backups.
- To combine two compatible legacy Memory ZIPs offline, run `./Recover-Memory.ps1 -BackupZip ./older.zip -CurrentZip ./latest.zip -NewProfile ./recovered` in PowerShell beside the executables. Use the latest backup from the same profile. Current documents win conflicts. The destination must be new.

## Privacy & License

The app stores all runtime data beside the executable in `local-data/` (profiles, SQLite, settings, imported assets) and `webview/` (browser cache). Saving API keys via Windows DPAPI is opt-in. Chat and autonomous reflection send relevant context to your configured model endpoint. Distribute clean builds only; never share a used `local-data/` directory.

Licensed under the [MIT + NO CLAUDE License (MITNC-1.0)](LICENSE) (`LicenseRef-MITNC-1.0`, a custom license with an exclusion clause rather than an OSI-approved open source license). Prior releases distributed under AGPL-3.0-or-later remain available under AGPL-3.0-or-later to their existing recipients. Third-party notices and MPL-2.0 source links are listed in [THIRD_PARTY_LICENSES.md](THIRD_PARTY_LICENSES.md). Only import third-party assets you have permission to use.
