# Aka

**基于 Rust + Tauri + SQLite 构建的轻量级、本地优先 AI 桌面伴侣。**

[English](README.md) · [Releases](../../releases) · [v0.6.2 发行说明](docs/releases/v0.6.2.md) · [UECA Frontier 架构文档](docs/UECA-Frontier.md)

![Rust](https://img.shields.io/badge/Rust-Core-orange) ![Tauri 2](https://img.shields.io/badge/Tauri-2-blue) ![SQLite](https://img.shields.io/badge/SQLite-本地优先-003B57) ![Windows x64](https://img.shields.io/badge/Windows%20x64-便携版-0078D6) ![11 Languages](https://img.shields.io/badge/界面-11%20种语言-2ea44f)

**Aka** 是面向 Windows x64 的独立便携式桌面伴侣（源码同时包含 macOS / Linux 的屏幕采集、桌面感知与 CUA 后端），内置默认形象**大肥鱼（蓝发鲸鱼娘）**。解压后双击 `Aka.exe` 即可离线体验桌宠互动与配置面板；接入任意 OpenAI 兼容 Chat Completions 接口后，即可开启自然对话、可审计长期记忆、按需授权的工具能力以及 **UECA Frontier** 持续自我成长。

---

## 核心优势

- **真正轻量，解压即用**：Rust 核心 + Tauri 2 桌面外壳 + SQLite，无 Electron 臃肿体积、无需注册云账号、无需安装，解压到任意可写目录即可运行。
- **模型自由，离线可用**：不绑定任何大模型厂商，支持任意 OpenAI 兼容接口（云端或本地回环服务），不连模型时也可完全离线当作桌宠把玩。
- **会成长、可审计的长期记忆（[UECA Frontier](docs/UECA-Frontier.md)）**：
  - 以 SQLite 为权威存储，保存跨会话对话、长期记忆、个人项目与定时提醒；
  - 持续维护情感场（效价 / 唤醒度 / 精力）、独立观点与好奇心演化，即使关闭所有外部工具仍能自主反思与回忆；
  - 每条推测偏好与记忆均支持查看带日期的依据、手动纠正或彻底遗忘，并提供可校验的快照备份与恢复。
- **自然不打扰的桌面交互**：
  - 自动分段气泡与头顶思考泡、任务栏边缘漫步、视线跟随、拖拽摆动与甩飞物理反弹；
  - 内置 24 款聊天表情并支持热加载自定义表情、剪贴板贴图（`Ctrl+V`）多模态识别、语音输入与选项卡片（`pet_ask`）；
  - 主动消息会自动避开打字、全屏应用和休息时段，重启后自动去重。
- **默认全关的安全边界**：
  - **内置多标签 WebView2 浏览器**、**屏幕视觉感知**、**桌面键鼠操控（CUA）**、**受控终端执行（`cua_terminal`）** 四项能力默认全部关闭，未开启时绝不向模型暴露对应工具；
  - 受控终端仅执行非交互命令（1–30 秒超时、输出限长），终端权限关闭时同时拦截 CUA 向终端窗口或 `Win+R` 运行框输入。
- **高度可定制与 11 种语言**：
  - 支持导入透明 PNG / WebP / GIF / JPEG 或兼容 Live2D 模型包，随时一键切回大肥鱼；
  - 多档案隔离、自由编辑人格、内置三套多语言种子人格（大肥鱼、冬栖 Winter、小鲸 Whale）以及 11 种界面语言。

---

## 快速开始

### 方式一：下载 Windows 便携包（推荐）

1. 从 [Releases](../../releases) 下载 `Aka-windows-x64.zip`，解压到可写的空目录（需系统已安装 Windows WebView2 Runtime，Windows 10/11 通常已内置）。
2. 双击 `Aka.exe` 即可离线运行。
3. 点击角色旁齿轮进入 **模型与连接**，填写完整的 Chat Completions 地址（例如 `https://api.example.com/v1/chat/completions`）、模型 ID 与 API Key，点击「保存并连接」。
   - 明文 HTTP 仅允许回环地址（`127.0.0.1` / `localhost`）。
   - 如不想保存凭据，可通过 `Start-Aka.ps1` 仅在本次会话临时注入。

<details>
<summary><strong>方式二：从源码编译与测试（Windows x64）</strong></summary>

需准备 Windows x64、稳定版 Rust（含 MSVC C++ 生成工具与 Windows SDK）、Node.js 20+ 和 WebView2 Runtime。在仓库根目录用 PowerShell 运行：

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

## 架构一览

- `aka-pet/`：Tauri 2 桌面外壳，负责角色渲染（内置 `web/dafeiyu.mjs` 及自定义 / Live2D 渲染）、桌面物理、对话气泡、设置面板、工具桥接与主动消息收件箱。
- `aka-core/`：独立 Rust 子进程，通过标准输入输出与外壳交换 JSON，负责 SQLite 存储、记忆检索、代理工具循环与 UECA Frontier 状态机。

---

## 进阶功能与使用细节

[桌面聊天](aka-core/src/conversation.rs) 根据最近六轮可见对话调整节奏，参考其中最近三轮的表情和提问次数。停顿半小时后，短期信号重置。开启学习后，还会参考当前场景适用的偏好和用户近期消息长度。[大肥鱼的 103 条虚构表达样例](aka-core/src/voice-examples.json) 只示范语气，用户指定的人格和说话方式优先。重复的明确表情会刷新 45 秒计时，自动拆分的气泡沿用现有表情。

本轮提示包含近期用词重合的轮次、连续短消息数量及最近一次非平静表情的位置。大肥鱼保留九组固定语气示范。对 120 字以内的消息，按匹配短语长度从独立样例库中选出至多一条，跳过最近三轮已匹配的话题和最近六轮说过的原句。模型结合语境决定是否参考。

桌面聊天中，模型可以把当前请求拆成 2 到 6 步，思考气泡显示当前步骤和工具状态。经授权并挂载浏览器工具后，同批相邻的公开网页读取每组最多并发 3 个，组内重复地址只读取一次。进度提示不会自动创建长期安排。

输入 `/tasks` 查看已保存的安排。用 `/tasks pause ID` 暂停，`/tasks resume ID` 恢复，`/tasks cancel ID` 取消。个人活动只允许等待、移动和切换姿势。活动记录会区分姿势采样和任务进度。

同一轮可以登记多个独立委托。桌面连接期间最多并行处理三个后台分析请求，聊天时也能继续。移动、姿态和消息逐项核验。重启后从已保存的步骤继续，未完成的分析可能重新请求并消耗预算。

检索无结果时，可尝试委托原文中的两个备用关键词。分析可以引用已授权的订阅笔记。计划中指定的必含文字或 JSON 格式校验连续三次失败后，任务暂停等待处理。

在 Windows 上同时授权屏幕查看和电脑操作后，聊天中可以按窗口标题查看控件，填写输入框、点击按钮、切换选项或展开列表。每次修改前会询问。窗口重名、控件失效或用户接管时停止。按钮执行后未观察到预期变化时，结果显示为未核实。后台任务不能使用这些操作。

开启学习时，规划会参考可见委托的完成、受阻、重试、改换方案和耗时记录。检索顺序可以调整时，当前关键词至少两次查空且备用词至少两次命中并完成任务，后续同类检索才会优先尝试表现更好的词。指定的检索顺序保持不变。撤回依据或关闭学习后，后续决策不再使用对应经验。

用 `/tasks done` 查看已完成的任务。输入 `/tasks export ID` 将分析结果另存为文本，或用 `/tasks csv ID` 导出等宽 JSON 二维数组。文件保存在当前用户的“文档”目录，写入后回读核对。

自动思考可以安排下次复查，重启后继续。到期委托可跳过普通思考间隔，仍受休息、安静时段与预算约束。主动分享两小时后过期，确认展示后扣除额度。

<details>
<summary><strong>自定义：形象、Live2D、人格、表情包与界面语言</strong></summary>

- **自定义人格**：默认自带大肥鱼人设并自动启用 UECA Frontier；连接后可在 **人格与数据** 中选择三套种子人格之一，或点击「编辑人格」编写专属人格。
- **自定义形象**：在 **桌宠与外观 → 角色形象** 中导入 PNG / WebP / GIF / JPEG，或导入包含 `.model3.json`、`.rig.json`、`.rig.bin` 与图集（PNG / WebP）的 Live2D 目录（普通 Cubism `.moc3` 无法直接加载）。
- **自定义表情包**：将 `.png` / `.webp` / `.gif` 放入可执行文件旁的 `local-data/stickers/`，文件名即表情触发词（如 `摸头.png` → `[摸头]`）。
- **界面语言**：支持简体中文、繁體中文、English、日本語、한국어、Français、Deutsch、Español (Latinoamérica)、Português (Brasil)、Italiano、Русский，默认跟随系统，可在 **桌宠与外观 → 界面语言** 切换。部分新增提示目前仅提供简体中文。

</details>

<details>
<summary><strong>陪伴、成长、证据审计与公开网页订阅</strong></summary>

- **偏好与证据管理**：在 **陪伴与成长** 中查看偏好、共同回忆、个人项目、订阅笔记与近七天记录。明确的选择立即生效，推测的兴趣、交流方式和习惯需三个不同日期的依据。支持按主题、场景或原话检索、撤回单条依据，以及确认、纠正或遗忘称呼、共同话题、经历、玩笑、习惯与个人观点（个人观点与用户原话分开保存）。移除偏好会停止学习该主题；清空聊天会同时清除关联的偏好和共同回忆，但保留独立记忆及其备份。
- **自动思考与主动节奏**：自动思考有独立预算（默认每天最多 64 次请求、40 万 Token，服务未报告用量时采用估算值），并可指定同一连接下的后台模型。自主思考与主动分享分开控制，日常搭话免复审，带来源的分享仍需核验依据。自适应模式每天最多主动送达五次，消息未获回应时延长间隔；安静模式下仍可聊天和接收闹钟。
- **自主探索**　大肥鱼可以继续探索兴趣，也可以保持沉默。沉默不会推迟下一次思考。对话和思考共享最近的触碰、键鼠空闲时长和距离上次切换窗口的时间。允许浏览器访问后，即使未订阅，也能在思考中读取公开 HTTPS 正文，摘录会发给配置的模型。读取成功后本轮关闭工具。依据网页分享时须核对引文，撤销浏览权限会拦截尚未送达的网页分享。
- **公开网页订阅（默认关闭）**：需同时开启浏览器权限、自动思考并填写不带查询参数的 HTTPS 地址。仅读取静态正文或订阅源首条，不登录、不跟随跳转、不执行脚本。开启学习后会将摘录发给配置的模型；关闭订阅会清除订阅笔记。可按「已授权网址 | 发布方」标注原创来源，转载不作独立证据。

</details>

<details>
<summary><strong>睡眠预约、对话控制与本地续读</strong></summary>

- **睡眠预约（`/sleep`）**：连接 Core 后，发送「今晚十一点半到明早八点保持上床睡觉」或 `/sleep 23:30 08:00`（以回执本地日期时间为准）。每个档案仅保留一次预约，新预约替换旧预约；`/sleep` 查看，`/sleep cancel` 取消，发送「起床」可提前结束。时段内重新打开 Aka 会恢复睡姿（床和被子仅用于内置形象），过期不补做，关闭状态不会自行启动；预约期间聊天、轻触和闹钟提醒不会叫醒大肥鱼。
- **翻页与中断控制**：长回复自动翻页，鼠标悬停暂停、移开继续。回复过程中可暂停或插话；手动操作可中断桌面控制，已执行的操作无法撤销；后台思考只能调用受限工具。
- **聊天检索与本地续读**：本地完整保留超出近期上下文的聊天原话，支持按来源、日期、发言者和文字检索。自动思考可续读本地资料并记录进度与摘录（离线时间不计作活动）。另包含档案检索、作息与关系控制、中断对话续接、异常退出恢复、阅读速度与桌面避让选项。

</details>

<details>
<summary><strong>备份、升级与旧版离线恢复</strong></summary>

- **升级须知**：升级时请保留整个 `local-data/` 目录。升级后内置形象会切换为大肥鱼，已选用的自定义形象和手动保存的人格会保留（已有档案可在「人格与数据」中选择「大肥鱼 · 鲸鱼娘」）。旧版单库快照仅包含 Memory。
- **成对备份与快照**：备份同时保存 Memory 和对话库，恢复前先校验并预览，结果写入独立目录；清空聊天前默认先备份。聊天记录、历史版本和快照均为未加密私人文件，请妥善保管。
- **离线合并旧版记忆 ZIP**：在程序目录用 PowerShell 运行以下命令（两个备份须来自同一档案，冲突时以 `CurrentZip` 为准，目标目录必须尚未创建）：
  ```powershell
  ./Recover-Memory.ps1 -BackupZip ./older.zip -CurrentZip ./latest.zip -NewProfile ./recovered
  ```

</details>

---

## 隐私与许可

程序仅在可执行文件旁创建 `local-data/`（档案、SQLite、设置、导入素材）和 `webview/`（浏览器缓存）。API Key 默认不落盘，可选使用 Windows DPAPI 本机加密保存。对话与自主反思会将相关上下文发送到你配置的模型服务。分发构建包时请仅分发干净的构建目录，勿包含运行后的 `local-data/`。

本项目按 [MIT + NO CLAUDE License (MITNC-1.0)](LICENSE)（`LicenseRef-MITNC-1.0`，含排除条款的自定义许可，不属于 OSI 标准开源协议）分发。此前已按 AGPL-3.0-or-later 发布的旧版本对既有接收者的许可权利不受追溯影响。第三方组件许可声明与 MPL-2.0 源码获取地址见 [THIRD_PARTY_LICENSES.md](THIRD_PARTY_LICENSES.md)。请仅导入你有权使用的第三方素材。
