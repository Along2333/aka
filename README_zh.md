# Aka Shell · Windows 独立桌宠

[English](README.md)

解压到可写的空目录，双击 `Aka.exe`。安装 WebView2 Runtime 后，无需 API 即可显示赤狐 Aka、拖动和打开配置面板。聊天与自主思考需要模型服务。

## 架构

- `aka-pet/` 用 Tauri 承载设置、形象、桌面交互和主动消息收件箱。内置赤狐 Aka 由 `web/fox.mjs` 绘制。
- `aka-core/` 是独立 Rust 子进程。外壳通过标准输入输出交换 JSON，内核用 SQLite 保存对话、可检索及更正或撤回的记忆、打算、自主策略与学习记录。

## 编译和测试

在 Windows x64 上准备稳定版 Rust、对应的 Windows 编译工具链（MSVC 需 C++ 生成工具和 Windows SDK）、Node.js 24 和 WebView2 Runtime。首次构建需要获取 Cargo 依赖。用 PowerShell 在仓库根目录运行，便携目录须尚未创建。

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

## 使用

1. 齿轮 → **模型与连接**。填写完整的 Chat Completions 地址、模型 ID 和所需密钥，然后选择“保存并连接”。地址示例为 `https://api.example.com/v1/chat/completions`。仅回环地址允许 HTTP。也可运行便携目录里的 `Start-Aka.ps1`，按提示输入本次启动的凭据。
2. 在“附加角色指令”中描述语气，例如“用简短的中文回答，不确定时说明原因”。连接后可在 **人格与数据 → 编辑人格** 中写入该档案的人格。默认没有预设关系。
3. 在 **桌宠与外观 → 角色形象** 中导入 PNG、WebP、GIF 或 JPEG，或选择“导入 Live2D”并指定自己的模型目录。需要一套匹配的 `.model3.json`、本渲染器格式的 `.rig.json`（含 canvas、params、drawables）、`.rig.bin` 和一张 PNG 或 WebP 图集。普通 Cubism 的 `.moc3` 无法直接加载。导入器只保存这四项，不会复制外部动作文件。可随时切回赤狐 Aka。

## 隐私与分发

程序在可执行文件旁创建 `local-data/`（档案、设置、导入素材）和 `webview/`（浏览器数据）。默认不保存密钥，可选 Windows 本机加密。聊天和自主请求会把相关消息、人格、记忆及事件发送到配置的服务。切换服务前检查档案。请只分发干净构建，勿分享运行过的目录。

源自 Coopanion 的独立组件，按 [AGPL-3.0-or-later](LICENSE) 分发。发布二进制时一并提供对应版本源码。仅导入你有权使用的素材。
