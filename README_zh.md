# Aka · 独立 AI 桌面伴侣

[English](README.md) · [v0.5.0 更新日志](docs/releases/v0.5.0.md)

**Aka** 是一个轻量的独立桌面伴侣（Rust + Tauri + SQLite），内置默认形象**大肥鱼（蓝发鲸鱼娘）**。当前提供 Windows x64 构建，源码同时包含 macOS / Linux 的屏幕采集、桌面感知与 CUA 适配。解压到任意可写目录双击 `Aka.exe` 即可离线运行桌宠互动与配置面板；接入任意 OpenAI 兼容模型后，开启对话、记忆、工具能力与 **UECA Frontier** 长期成长与自主反思。

升级后，内置形象会切换为大肥鱼。已选用的自定义形象和手动保存的人格会保留。已有档案可在「人格与数据」中选择「大肥鱼 · 鲸鱼娘」。

## 睡眠预约与自动翻页

连接 Core 后，直接发送「今晚十一点半到明早八点保持上床睡觉」或 `/sleep 23:30 08:00`。以回执列出的本地日期和时间为准。每个档案只保留一次预约，新预约替换旧预约。`/sleep` 查看，`/sleep cancel` 取消，发送「起床」可提前结束。

时段内重新打开 Aka 会恢复睡姿，结束后不补做。程序关闭时不会自行启动。预约期间聊天、轻触和闹钟提醒不会叫醒大肥鱼。床和被子仅用于内置形象。长回复自动翻页，鼠标停留时暂停，移开后继续。

## 陪伴与成长

打开「陪伴与成长」查看偏好、共同回忆、个人项目、订阅笔记和近七天记录。明确的选择立即生效，推测的兴趣、交流方式和习惯需要三个不同日期的依据。移除偏好会停止学习该主题，清空聊天会同时清除关联的偏好和共同回忆。

自动思考默认每天最多请求 15 次，预算 25 万 Token。服务未报告用量时使用估算值。可指定同一连接下的后台模型。自适应模式每天最多主动送达五次，消息未获回应时延长间隔。安静一小时期间仍能聊天和接收闹钟。

公开网页订阅默认关闭。需要浏览器权限、自动思考和指定的 HTTPS 地址，地址不能带查询参数。仅读取静态正文或订阅源首条，不登录、不跟随跳转、不执行脚本。开启学习后会将摘录发给配置的模型。关闭订阅会清除订阅笔记。升级时请保留整个 local-data，旧版单库快照只包含 Memory。

### 证据、阅读与备份

- 备份同时保存 Memory 和对话库，恢复前校验并预览，结果写入独立目录。清空聊天前默认先备份。备份为明文，请妥善保管。
- 按主题、场景或原话查找偏好，逐条查看日期、撤回证据或手动修正。推测按不同日期累计。
- 自动思考可续读本地资料，显示进度和摘录。重启后从上次记录继续，离线时间不计作活动。
- 可设置优先分享和不主动提及的话题。避开输入、全屏和休息时段，同一消息在重启后去重。
- 订阅笔记显示出处、语境和释义分歧。可按「已授权网址 | 发布方」标注原创来源。转载不作独立证据，自动判断可能有误。
- 称呼、共同话题、经历、玩笑、习惯和个人观点可确认、纠正或遗忘。个人观点与用户原话分开保存。

「打算与自主」可管理作息和关系。「人格与数据」可检索当前档案资料。新增中断对话续接、异常退出恢复、阅读速度与桌面避让选项。部分新增提示仅提供简体中文。

## 核心能力

- **离线可用的桌面本体与物理手感**：内置分层动画形象大肥鱼（`web/dafeiyu.mjs`），支持任务栏边缘自主漫步、鼠标悬停/视线跟随、拖拽摆动与甩飞物理反弹、睡眠模式与多分辨率图标。
- **UECA Frontier 持续自我与记忆系统**（接入模型后对默认人设及任意自定义人设自动生效）：
  - SQLite 作为关键状态的权威来源，保存跨会话对话、可检索/更正/撤回的长期记忆与定时提醒；
  - 持续维护情感场（效价/唤醒度/精力）、自我认知与独立审美观点、时间作用域用户边界、语义化经验纠正与彻底遗忘、个人打算与好奇心种子；
  - 即使关闭所有外部工具，仍支持空闲时的自主回忆、反思、兴趣演化与日记记录（详见 [docs/UECA-Frontier.md](docs/UECA-Frontier.md)）。
- **自然的桌面对话体验**：
  - 自动分段气泡回复、思考期间仅在头顶飘出思考泡（不弹回复框）、发送后自动收起紧凑多行输入框；
  - 内置 24 个聊天表情，支持在 `local-data/stickers/` 放入自定义 PNG/WebP/GIF 表情并热加载；
  - 支持图片粘贴（`Ctrl+V`）多模态识别、语音输入与选项卡片（`pet_ask`）。
- **11 种语言界面与预设人格**：
  - 支持简体中文、繁體中文、English、日本語、한국어、Français、Deutsch、Español (Latinoamérica)、Português (Brasil)、Italiano、Русский，默认跟随系统，也可在「桌宠与外观 → 界面语言」切换；
  - 内置 大肥鱼（鲸鱼娘）、Winter（冬栖）与 Whale（小鲸）三套多语言种子人格，可在「人格与数据」中一键应用并继续编辑。
- **默认关闭、按需授权的工具库**：
  - 在配置面板「工具库」中独立开关 **内置可收起浏览器（WebView2 多标签）**、**屏幕视觉感知**、**桌面键鼠操作（CUA）** 与 **受控终端执行（Terminal）**；四项默认关闭，未开启时不会向模型暴露对应工具；
  - 受控终端 `cua_terminal` 只执行非交互命令，带 1–30 秒超时与输出限长；未开启时同时拦截 CUA 向终端窗口或 Win+R 运行框输入。
- **自定义形象与人格**：
  - 支持导入自定义透明 PNG / WebP / GIF 图片，或导入兼容格式的 Live2D 模型包，随时可一键切回大肥鱼；
  - 支持多档案隔离与独立人格编辑。

## 架构

- `aka-pet/`：Tauri 桌面外壳，承载角色渲染、桌面物理与任务栏交互、气泡与配置面板、工具桥接及主动消息收件箱。
- `aka-core/`：独立 Rust 子进程，通过标准输入输出与外壳交换 JSON；内置 SQLite 存储、记忆检索、代理工具循环与 UECA Frontier 状态机。

## 快速开始

### 方式一：下载预编译包（推荐）

从 [Releases](../../releases) 下载 `Aka-windows-x64.zip`，解压到可写的空目录后双击 `Aka.exe`（需系统已安装 Windows WebView2 Runtime，Windows 10/11 通常已内置）。

### 方式二：从源码编译和测试

在 Windows x64 上准备稳定版 Rust（含 MSVC C++ 生成工具与 Windows SDK）、Node.js 20+ 和 WebView2 Runtime。在仓库根目录用 PowerShell 运行：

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

## 配置与扩展

1. **连接模型**：点击角色旁齿轮进入 **模型与连接**，填写完整的 Chat Completions 地址（例如 `https://api.example.com/v1/chat/completions`）、模型 ID 与 API Key，点击「保存并连接」。明文 HTTP 仅允许回环地址（`127.0.0.1` / `localhost`）。也可运行 `Start-Aka.ps1` 仅在本次会话临时注入凭据。
2. **自定义人格**：默认自带大肥鱼 人设并自动启用 UECA Frontier；连接后可在 **人格与数据** 中选择三套种子人格之一，或点「编辑人格」为当前档案编写专属人格。
3. **自定义形象**：在 **桌宠与外观 → 角色形象** 中导入 PNG / WebP / GIF / JPEG，或导入包含 `.model3.json`、`.rig.json`、`.rig.bin` 与图集（PNG/WebP）的 Live2D 目录（普通 Cubism `.moc3` 无法直接加载）。
4. **自定义表情包**：将 `.png` / `.webp` / `.gif` 放入可执行文件旁的 `local-data/stickers/`，文件名即表情触发词（如 `摸头.png` → `[摸头]`）。

## 对话与恢复

- 回复过程中可以暂停或继续插话。手动操作可中断桌面控制，已执行的操作无法撤销。后台思考只能调用受限工具。
- 聊天原话在本地保留，超出近期上下文后仍可按来源、日期、发言者和文字检索。升级只能接续旧版仍保留的内容。相关原话、未完话题和作息可能随请求发给配置的模型。
- 自主思考和主动分享可以分别设置。分享前核对依据可能增加一次模型请求。关闭分享后，定时思考仍可继续。
- 可以查看人格和记忆的历史版本、创建并校验记忆快照。恢复会生成独立目录，请保留原档用于校验。聊天、版本和快照均按未加密的私人文件保管。清空对话会保留独立记忆及其备份。
- 如需离线合并旧版记忆 ZIP，在程序目录用 PowerShell 运行 `./Recover-Memory.ps1 -BackupZip ./older.zip -CurrentZip ./latest.zip -NewProfile ./recovered`。两个备份须来自同一档案，冲突时采用 CurrentZip 中的内容，请指定最新备份。目标目录必须尚未创建。

## 隐私与许可

程序仅在可执行文件旁创建 `local-data/`（档案、SQLite、设置、导入素材）和 `webview/`（浏览器缓存）。API Key 默认不落盘，可选使用 Windows DPAPI 本机加密保存。对话与自主反思会将相关上下文发送到你配置的模型服务。分发构建包时请仅分发干净的构建目录，勿包含运行后的 `local-data/`。

本项目按 [MIT + NO CLAUDE License (MITNC-1.0)](LICENSE)（`LicenseRef-MITNC-1.0`，含排除条款的自定义许可，不属于 OSI 标准开源协议）分发。此前已按 AGPL-3.0-or-later 发布的旧版本对既有接收者的许可权利不受追溯影响。第三方组件许可声明与 MPL-2.0 源码获取地址见 [THIRD_PARTY_LICENSES.md](THIRD_PARTY_LICENSES.md)。请仅导入你有权使用的第三方素材。
