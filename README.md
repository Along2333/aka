# Aka Shell for Windows

[简体中文](README_zh.md)

Extract into an empty writable folder and run `Aka.exe`. With WebView2 Runtime installed, the crimson fox Aka, dragging and settings work without an API. Chat and autonomous reflection require a model.

## Architecture

- `aka-pet/` hosts the settings panel, desktop interaction, avatars and proactive inbox in Tauri. The built-in fox is drawn by `web/fox.mjs`.
- `aka-core/` runs as a Rust child process, exchanging JSON over standard I/O. SQLite stores conversations, searchable memories with corrections and withdrawals, intentions, autonomy policies and learning records.

## Build and test

Use Windows x64, stable Rust with a matching Windows toolchain (C++ Build Tools and Windows SDK for MSVC), Node.js 24 and WebView2 Runtime. The first build downloads Cargo dependencies. Run PowerShell at the repository root with a fresh portable directory.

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
New-Item -ItemType Directory target/portable
Copy-Item target/release/aka-pet.exe target/portable/Aka.exe
Copy-Item target/release/aka-core.exe,target/release/WebView2Loader.dll,aka-pet/Start-Aka.ps1 target/portable/
Start-Process ./target/portable/Aka.exe
```

## Setup

1. Open the gear → **模型与连接**. Enter a full Chat Completions endpoint such as `https://api.example.com/v1/chat/completions`, model ID and any required key. Choose **保存并连接**. HTTP is allowed only on loopback. Alternatively, run the portable folder's `Start-Aka.ps1` to enter credentials at launch.
2. Use **附加角色指令** for style, e.g. “Keep answers short and flag uncertainty.” Once connected, use **人格与数据 → 编辑人格** to write a profile-specific persona. No relationship is predefined.
3. In **桌宠与外观 → 角色形象**, import a PNG, WebP, GIF or JPEG, or select **导入 Live2D** and choose your model folder. Supply matching `.model3.json`, renderer-specific `.rig.json` (canvas, params, drawables), `.rig.bin` and one PNG or WebP atlas. Standard Cubism `.moc3` files cannot be loaded directly. Only these four inputs are stored. External motion files are omitted. Select **赤狐 Aka** to return to the fox.

## Privacy and distribution

The app creates `local-data/` (profiles, settings and imported assets) and `webview/` (browser data) next to the executable. Saving keys with Windows encryption is opt-in. Chat and autonomous requests send relevant messages, persona, memories and events to the configured service. Review your profile before changing services. Distribute clean builds only. Keep used folders private.

Derived from standalone Coopanion components under [AGPL-3.0-or-later](LICENSE). Provide matching source with binary releases. Use only assets you have permission to use.
