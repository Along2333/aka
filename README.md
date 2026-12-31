# Aka · 大肥鱼

[简体中文](README_zh.md) · [Download for Windows](https://github.com/Along2333/aka/releases/latest) · [Changelog](CHANGELOG.md) · [Roadmap](ROADMAP.md) · [Contributing](CONTRIBUTING.md) · [Security](SECURITY.md)

[![Windows CI](https://github.com/Along2333/aka/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/Along2333/aka/actions/workflows/ci.yml)
[![Latest release](https://img.shields.io/github/v/release/Along2333/aka)](https://github.com/Along2333/aka/releases/latest)
[![Release asset downloads](https://img.shields.io/github/downloads/Along2333/aka/total?label=asset%20downloads)](https://github.com/Along2333/aka/releases)
[![Custom license MITNC-1.0](https://img.shields.io/badge/custom%20license-MITNC--1.0-blue)](LICENSE)

**A Windows desktop pet you can try offline.** Drag 大肥鱼 off the taskbar and let go. Connect a model for conversation, inspectable memories and follow-ups on unfinished interests. Built with Rust, Tauri 2 and SQLite. Source available under the custom MITNC-1.0 license.

Review and correct memories, then choose which tools to enable. Building a different interface? See the [stdio protocol tests](aka-core/tests/protocol.rs) and host examples for [Rust](aka-core/hosts/rust.rs) and [Electron](aka-core/hosts/electron.cjs).

## First run

1. On Windows x64 with [WebView2 Runtime](https://developer.microsoft.com/microsoft-edge/webview2/), download **Aka-windows-x64.zip** from [the latest release](https://github.com/Along2333/aka/releases/latest). Extract the entire archive to a new writable folder. GitHub’s source archives require a build.
2. Run **Aka.exe** and use the gear to explore actions. Offline play needs no account, API key or paid model. macOS and Linux sensing and control backends are in source only for this distribution.
3. For chat, open **Model & Connection**. Enter a full compatible Chat Completions URL (e.g. `https://api.example.com/v1/chat/completions`), model ID and any required API key. Save and connect. A local loopback endpoint also works. Both chat and background reflection send context to the chosen provider and may incur charges. Review intervals and budgets first. Screen and file permissions are optional.

**[Download v0.6.4](https://github.com/Along2333/aka/releases/tag/v0.6.4)** for short chat bubbles, contextual preferences and follow-up questions about completed tasks after a restart. See the [release notes](docs/releases/v0.6.4.md) and [changelog](CHANGELOG.md).

**Upgrades and troubleshooting** Exit from the tray and back up the entire old folder including local-data. Try a clean extraction, quit, then migrate local-data as a unit. Roll back with the matching old program and backup. For a blank window, check WebView2, missing files and write access. If only chat fails, check endpoint path, model ID and quota without sharing credentials.

The v0.6.3 offline renderer shows Dafeiyu waving, stretching, eating, walking, dancing and swishing her tail (left) and idling (center). The right image previews the actions panel in Chinese.

<img src="docs/media/actions.gif" width="170" alt="Wave, stretch, eat, walk and dance · 招手、伸懒腰、吃饭、走路和跳舞"> <img src="docs/media/idle.gif" width="170" alt="大肥鱼"> <img src="docs/media/settings.png" width="420" alt="Aka actions · 动作与表情">

**Artwork credits**　Full-body artwork, animation sequences and hit masks by **YunYueSama** from [YunYueSama / codex-deepseek-pet](https://github.com/YunYueSama/codex-deepseek-pet). Aka adapted playback, movement and touch interactions and created the icon and previews. Running uses faster walking frames. Some cues share poses. [Source and full license](THIRD_PARTY_LICENSES.md#dafeiyu-animation)

[UECA Frontier](docs/UECA-Frontier.md) includes design goals. Inspect [state](aka-core/src/mind.rs), [autonomous choices](aka-core/src/life.rs) and [commitments](aka-core/src/commitments.rs) for implementation. Hosts must enforce permissions and data isolation. Third-party assets require separate rights.

## Architecture

[Source builds and tests](CONTRIBUTING.md) · [Community conduct](CODE_OF_CONDUCT.md) · The ZIP includes release docs only. See [GitHub](https://github.com/Along2333/aka) for images and source links.

- `aka-pet/`: Tauri 2 desktop shell handling character rendering (`web/dafeiyu.mjs` and custom/Live2D rigs), desktop physics, speech bubbles, settings UI, tool bridge, and proactive inbox.
- `aka-core/`: Standalone Rust child process communicating over stdio JSON, managing SQLite storage, memory retrieval, agent tool loop, and the UECA Frontier state machine.

---

## Advanced Guides & Reference

[Desktop chat](aka-core/src/conversation.rs) uses up to six visible turns for pacing and the last three for mood cues and questions. These signals reset after a half-hour pause. With learning enabled, the model can also reference relevant preferences and recent message lengths. [106 fictional examples](aka-core/src/voice-examples.json) illustrate 大肥鱼’s voice. For messages up to 120 characters, the longest matching phrase can supply one rhythm example. Recent matches and previously used lines are skipped. The model also sees the last expressive cue’s distance, word overlap and short-turn runs. Configured personas and explicit style requests take priority. Repeating an explicit expression renews its 45-second hold. Automatic bubble breaks keep the original timer.

Two or three short lines can appear 450–900 ms apart in desktop chat and the conversation panel. Reopening history shows the full turn immediately. Pausing automatic reflection keeps queued messages eligible for delivery. Turning off proactive sharing cancels them.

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

- **Personas**: Ships with 大肥鱼 (UECA Frontier enabled automatically) plus Winter and Whale seed personas under **Persona & Data → Edit Persona**.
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

- **Bedtime (`/sleep`)**: With Core connected, send `/sleep 23:30 08:00` in desktop chat (check local dates/times in the confirmation). Each profile holds one interval; a new booking replaces the previous one. Use `/sleep` to inspect or `/sleep cancel` to cancel/wake early. Reopening Aka during the interval restores sleep (the built-in character curls up); expired intervals are skipped, and bookings never launch a closed app. Chat, taps, and reminders keep scheduled sleep in place.
- **Bubble Paging & Interruptions**: Long replies page automatically; hover to pause and move away to continue. You can pause an active reply, send follow-ups, or interrupt desktop control with manual input (actions already executed cannot be undone). Background reflection uses a restricted tool set.
- **Transcript & Local Reading**: Local transcripts retain messages beyond the recent context window and are searchable by source, date, role, or text. Local reading resumes with excerpts and progress across restarts (offline time does not count as activity). Also includes profile search, routine controls, interrupted chat recovery, crash recovery, reading speed, and desktop avoidance.

</details>

<details>
<summary><strong>Backups, Upgrades & Offline Recovery</strong></summary>

- **Upgrading**: Keep the entire `local-data/` folder when upgrading. Upgrading replaces the built-in figure with 大肥鱼 while preserving imported figures and saved personas (switch existing profiles under **Persona & Data**). Older single-file snapshots contain Memory only.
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
