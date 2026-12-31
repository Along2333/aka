# Aka · 大肥鱼

[English](README.md) · [下载便携版](https://github.com/Along2333/aka/releases/latest) · [Changelog](CHANGELOG.md) · [Roadmap](ROADMAP.md) · [Contributing](CONTRIBUTING.md) · [Security](SECURITY.md)

[![Windows CI](https://github.com/Along2333/aka/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/Along2333/aka/actions/workflows/ci.yml)
[![Latest release](https://img.shields.io/github/v/release/Along2333/aka)](https://github.com/Along2333/aka/releases/latest)
[![Release asset downloads](https://img.shields.io/github/downloads/Along2333/aka/total?label=asset%20downloads)](https://github.com/Along2333/aka/releases)
[![Custom license MITNC-1.0](https://img.shields.io/badge/custom%20license-MITNC--1.0-blue)](LICENSE)

**离线也能玩的 Windows 桌宠。** 大肥鱼会在任务栏散步，试试拖起她再松手。接上模型后可以聊天、查看和修正记忆，或让她在空闲时继续关心的事。Rust + Tauri 2 + SQLite，源码按自定义 MITNC-1.0 许可公开。

记忆可核对、可纠正，工具按需授权。想接入自己的界面？参看[标准输入输出协议测试](aka-core/tests/protocol.rs)与 [Rust](aka-core/hosts/rust.rs)、[Electron](aka-core/hosts/electron.cjs) 宿主示例。

## 第一次启动

1. 在 Windows x64 上准备 [WebView2 Runtime](https://developer.microsoft.com/microsoft-edge/webview2/)，从[最新发行页](https://github.com/Along2333/aka/releases/latest)下载 **Aka-windows-x64.zip**，完整解压到新的可写目录。Source code 压缩包需要自行构建。
2. 双击 **Aka.exe**，打开齿轮试试切换动作。离线互动无需账号、密钥或模型费用。macOS 与 Linux 的感知和操作后端在源码中，Windows 便携包不适用于这两个平台。
3. 想聊天时进入 **模型与连接**，填写兼容 Chat Completions 的完整地址（例如 `https://api.example.com/v1/chat/completions`）、模型 ID 和服务所需的密钥，保存并连接。可选本机回环服务。聊天和后台思考都会向所选服务发送相关上下文，可能计费。先检查自主间隔与预算，按需授权工具。离线体验不用打开屏幕或文件权限。

**[v0.6.4 便携版](https://github.com/Along2333/aka/releases/tag/v0.6.4)** 支持分条聊天、按场景沿用偏好和重启后追问委托结果。详见[版本说明](docs/releases/v0.6.4.md)和[更新日志](CHANGELOG.md)。

**升级或排错** 先从托盘退出，另存整个旧目录，包括 local-data。用新目录测试后退出，再迁移完整的 local-data。回退时用旧程序和配套备份。窗口空白先检查 WebView2、解压是否完整和写权限。只有聊天失败时，核对模型 ID、完整路径与服务额度，勿公开密钥。

左图是 v0.6.3 的招手、伸懒腰、吃饭、走路、跳舞和摇尾巴，中图是待机。两段动图均由内置渲染器离线生成。右图为同版「动作与表情」面板的离线预览。

<img src="docs/media/actions.gif" width="170" alt="Wave, stretch, eat, walk and dance · 招手、伸懒腰、吃饭、走路和跳舞"> <img src="docs/media/idle.gif" width="170" alt="大肥鱼"> <img src="docs/media/settings.png" width="420" alt="Aka actions · 动作与表情">

**素材致谢**　全身原画、动作序列和轮廓数据由 **YunYueSama** 提供，来自 [YunYueSama / codex-deepseek-pet](https://github.com/YunYueSama/codex-deepseek-pet)。Aka 适配了动作播放、移动和触摸，并制作了图标和预览。跑步使用加速的步行序列，部分指令共用近似姿势。[素材来源与完整许可](THIRD_PARTY_LICENSES.md#dafeiyu-animation)

[UECA Frontier 设计文档](docs/UECA-Frontier.md)包含研究方向。可核查的实现包括[认知状态](aka-core/src/mind.rs)、[自主选择](aka-core/src/life.rs)和[承诺](aka-core/src/commitments.rs)。宿主负责权限和数据隔离，第三方素材需另行授权。

## 架构一览

[源码构建和测试](CONTRIBUTING.md) · [社区规范](CODE_OF_CONDUCT.md) · 便携包只含发行文档，完整图文与源码链接请看 [GitHub](https://github.com/Along2333/aka/blob/main/README_zh.md)。

- `aka-pet/`：Tauri 2 桌面外壳，负责角色渲染（内置 `web/dafeiyu.mjs` 及自定义 / Live2D 渲染）、桌面物理、对话气泡、设置面板、工具桥接与主动消息收件箱。
- `aka-core/`：独立 Rust 子进程，通过标准输入输出与外壳交换 JSON，负责 SQLite 存储、记忆检索、代理工具循环与 UECA Frontier 状态机。

---

## 进阶功能与使用细节

[桌面聊天](aka-core/src/conversation.rs) 根据最近六轮可见对话调整节奏，参考其中最近三轮的表情和提问次数。停顿半小时后，短期信号重置。开启学习后，还会参考当前场景适用的偏好和用户近期消息长度。[大肥鱼的 106 条虚构表达样例](aka-core/src/voice-examples.json) 只示范语气，用户指定的人格和说话方式优先。重复的明确表情会刷新 45 秒计时，自动拆分的气泡沿用现有表情。

闲聊时，两三行短句可以分条显示，间隔为 450 至 900 毫秒。对话面板和气泡使用同一套计时规则，重新打开历史时直接展示整轮。暂停自动思考后，已排队的消息仍按主动分享权限送达。关闭主动分享会取消待发消息。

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

- **睡眠预约（`/sleep`）**：连接 Core 后，发送「今晚十一点半到明早八点保持上床睡觉」或 `/sleep 23:30 08:00`（以回执本地日期时间为准）。每个档案仅保留一次预约，新预约替换旧预约；`/sleep` 查看，`/sleep cancel` 取消，发送「起床」可提前结束。时段内重新打开 Aka 会恢复睡姿（内置形象会蜷身入睡），过期不补做，关闭状态不会自行启动；预约期间聊天、轻触和闹钟提醒不会叫醒大肥鱼。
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
