# Contributing to Aka · 参与贡献

Start with a reproducible issue or a small pull request. English and Chinese are welcome. Discuss changes to storage, permissions or the host protocol before a large patch. Read the [conduct guidelines](CODE_OF_CONDUCT.md) and [security policy](SECURITY.md). Only submit material you can license under the [project terms](LICENSE). Identify third-party code and asset licenses separately.

## Run the Windows checks

Use Windows x64, Rust stable MSVC, Visual Studio C++ Build Tools with Windows SDK, WebView2 Runtime and a current Node 22.x (22.13+). From a fresh checkout in PowerShell, run the [CI checks](.github/workflows/ci.yml).

```powershell
$env:RUSTFLAGS = '-D warnings'
foreach ($crate in 'aka-core','aka-pet') {
    cargo test --locked --manifest-path "$crate/Cargo.toml"
    if ($LASTEXITCODE) { throw $crate }
}
node --test "aka-core/tests/*.test.mjs" "aka-pet/tests/*.test.mjs"
```

For a runnable local build, set `$env:CARGO_TARGET_DIR = Join-Path $PWD target` and set `$env:CARGO_HOME` to your Cargo home (normally `$HOME/.cargo`). Run `cargo build --locked --release --manifest-path` with each manifest above. Follow the staging steps in [release.yml](.github/workflows/release.yml) through package verification, before starting Aka.exe. Skip tagging and publication. Keep the staged folder separate from your normal profile. Launch without credentials, check the pet and settings, then quit from the tray. Use fictional profiles and local fixtures for model tests. Report skipped checks and distinguish scripted responses from live services.

请用新目录和虚构档案复现问题。提交时说明动机、复现方式、验证范围和未测项目。桌面改动请检查离线启动与退出。不要提交运行目录、密钥、个人资料、原始日志或未经授权的素材。涉及安全的报告请先看 [SECURITY.md](SECURITY.md)。
