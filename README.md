# AI桌搭（ai-desktop-pet）

**把四只 AI 的工作状态，放到桌角那块 400×300 的墨水屏上。**
WorkBuddy、豆包工作、opencode、DeepSeek Harness 各一只宠物，同屏不轮播——抬头就知道谁在干活、谁在等你、谁做完了。

`Windows 10 / 11 x64` · `v0.9.13` · `MIT` · 单文件 10.7 MB，无需 .NET / VC++ / Rust 运行时

<p align="center">
  <img src="docs/three-agents.png" width="480" alt="三只 Agent 同屏示例">
</p>

<p align="center"><sub>三只同时跑：谁在干活谁排上面，做完的立刻让位。本地渲染 400×300，不是设备截图</sub></p>

---

## 它能做什么

| 能力 | 说明 |
| --- | --- |
| **四 Agent 同屏** | 不轮播。在跑的排上面，超过三只折叠成「另有 N 个 Agent」，闲置 10 分钟自动退场。 |
| **状态自己会跟** | 正在工作 / 等你确认 / 任务完成 / 已停止，只认明确记录，超过 15 分钟无更新标「待确认」，绝不猜成成功。 |
| **双击就能装** | 下载 exe 双击：装到用户目录、开开机自启、起守护、打开后台，全程不碰命令行。 |
| **Web 管理后台** | 只监听 `127.0.0.1:18765`：设备画面实时镜像、按宠物挑皮肤、推送中心、深浅两套主题。 |
| **推送中心** | 待办 / 文本 / 图片卡片。图片有微信读书、B 站数据、时钟待办三种，本地生成 400×300 PNG 可预览。 |
| **语音输入** | 按住设备确认键说话，本机 whisper 转写，两次确认后发送；音频不出本机。 |
| **翻页看总结** | 完成后把 AI 最后那段结论推到设备，↑↓ 翻页读完，不用切回电脑。 |
| **十二套造型** | 一只 Agent 一套自己的形象，不复用：七只猫归 WorkBuddy（默认星芽喵），小豆归豆包，小码与码耳归 opencode，两套鲸鱼归 DSH。 |
| **双通道推送** | 默认本机局域网直连，不需要任何云端 Key；配了极趣云 API Key 才额外同时走云端，不用选通道。 |

每一项的细节（状态怎么推导、按键表、占用策略、卡片统计口径）都在 **[USAGE.md](USAGE.md)**。

---

## 适用设备与版本

| 项 | 要求 |
| --- | --- |
| **电脑** | Windows 10 / 11 x64（macOS、Linux 未验证） |
| **设备** | ZECTRIX Note 4（黑白墨水屏，画布 400×300）；**不适用于 Note 4C** |
| **固件** | 中文固件 **3.7.5**（与当前 SDK 0.2.0 配套；不自动升级固件，也不承诺其他版本兼容） |
| **本地推送 SDK** | [zectrix-local-push-sdk](https://github.com/itopinion/zectrix-local-push-sdk) **0.2.0**，以路径依赖放在本仓库同级目录 |
| **网络** | 电脑与设备在同一可互通局域网；设备端开启「联网保持」（旧固件叫「待机保持 Wi-Fi」） |
| **云端 Key** | 本地直连**不需要**极趣云 API Key；只有启用云端第二通道或推送中心的数据卡片（微信读书 / B 站）才需要各自配置 |

> 应用是电脑上持续运行的本地程序，不是固件。账号、Key、设备地址与个人数据只留在本机 `state.json` 与本机日志里，不写进仓库、共享任务或提交信息。

---

## 需要你在设备上手动做的事（程序与 AI 都替不了）

软件可以由 AI 装好，但下面几步只能在 **NOTE4 屏幕上**完成。安装前请先做第 1、2 项。

| # | 在设备上做什么 | 具体路径 / 操作 | 不做会怎样 |
| --- | --- | --- | --- |
| 1 | **打开「联网保持」** | `设置 → 网络同步 → 联网保持`（固件 3.7.2 叫「待机保持 Wi-Fi」） | 设备空闲约 2 分钟从 Wi-Fi 下线，之后推送必然失败 |
| 2 | **确认同一局域网、查看设备 IP** | 同一页能看到设备 IP；程序也能自动发现 | 电脑和设备不在同一 Wi-Fi 就连不上 |
| 3 | **退出其他占用设备的客户端** | 关掉手机 App 或其他电脑上正在连这台设备的程序 | 同一设备只允许一个程序管理，不抢占、不自动重连 |
| 4 | **确认首次推送画面** | `init` 引导会先生成 400×300 预览并问你确认；也可在后台点推送后看设备 | 未经你确认不会推第一帧 |
| 5 | **固件要升级时手动刷写** | 按官方固件说明用 USB 刷中文 3.7.5；完整烧录会清配置，需重新配网 | 本程序不自动升级固件，也不承诺其他固件兼容 |

### 设备按键（需要你按）

| 按键 | 作用 |
| --- | --- |
| `上 / 下` | 多任务翻页（≤4 个时选择任务）；总结页翻页；语音确认页换投递目标 |
| `确认` | 恢复首页与自动跟随；总结页退出；语音页先粘贴/选定、再按一次才发送 |
| `长按 上 / 下` | 在 WorkBuddy 的七只猫之间循环换造型（其余造型在 Web 后台选） |
| `长按 确认` | **仅在有任务占用设备时**：进录音，松手后本机转写，音频不出本机 |

**重要**：设备只显示提醒，**不能**批准或回答 Agent 的确认请求。看到「等你处理 / 请确认」时，
请回到电脑上对应的 Agent 窗口处理。右上角显示当前电量，充电时电量左侧有小闪电。

---

## 三种开始方式

| 你是 | 怎么做 | 大概耗时 |
| --- | --- | --- |
| **只想用** | [Releases](https://github.com/MuskCheng/ai-desktop-pet/releases/latest) 下载 `ai-desktop-pet-0.9.13-windows-x64.exe` 与 `SHA256SUMS.txt`，核对校验值后**双击** | 1 分钟 |
| **想从源码起** | `git clone` 后跑 `scripts\install.ps1 -Auto`（缺工具链会自己装） | 3–8 分钟 |
| **交给 AI** | 把下面[「交给 AI 的任务」](#交给-ai-的任务)整段复制给本机 AI，它会读 [AGENTS.md](AGENTS.md) 并跑同一条命令 | 同上 |

### 装之前：先在设备上打开「联网保持」

**这一步必须在设备上手动做，程序和 AI 都替不了**（完整清单见上面「需要你在设备上手动做的事」）：

> 设备 → 设置 → 网络同步 → **联网保持**（旧固件 3.7.2 显示为「待机保持 Wi-Fi」）
> 同一页能看到设备 IP，记不记都行——程序能自动发现。

### 双击之后发生了什么

1. 把程序装到 `%LOCALAPPDATA%\zectrix-ai-desktop-pet\bin\`（下载目录那份可以删）
2. 写开机自启 + 注册计划任务，立刻起看门狗
3. 等后台就绪，用默认浏览器打开 `http://127.0.0.1:18765/`

看到页面就是装好了，之后每次开机它自己起来。想先确认设备再装，跑 `ai-desktop-pet init`；
命令行参数一个没变，`ai-desktop-pet help` 看全部。

<details>
<summary>从源码构建的完整命令</summary>

```powershell
git clone https://github.com/MuskCheng/ai-desktop-pet.git
cd ai-desktop-pet
# SDK 必须与本仓库同级（Cargo.toml 用 path 依赖 ../zectrix-local-push-sdk）
git clone https://github.com/itopinion/zectrix-local-push-sdk.git ..\zectrix-local-push-sdk
# 可选：先核对 SDK 自身示例与测试（当前 0.2.0 配套固件 3.7.5）
cd ..\zectrix-local-push-sdk
cargo test --locked
cargo check --locked --examples
cd ..\ai-desktop-pet
powershell -ExecutionPolicy Bypass -File scripts\install.ps1 -Auto
```

`-Auto` = 检查/安装工具链 → 克隆同级 SDK → 构建 → 测试 → 安装 → 开自启 → 起守护 → 打开后台。
只构建不安装用不带 `-Auto` 的版本。成功判定：末尾 `DONE`、`target\release\ai-desktop-pet.exe` 存在、
测试全 `ok`、`%LOCALAPPDATA%\zectrix-ai-desktop-pet\bin\ai-desktop-pet.exe` 存在。

手动构建时若 CMake 对旧版 Opus 构建脚本报兼容性错误，先设 `$env:CMAKE_POLICY_VERSION_MINIMUM = '3.5'`。
失败时按退出码对照：[AGENTS.md](AGENTS.md)。
</details>

---

## 首次验证

装好或换机后，按下面几步确认，**演示状态不算真实任务进度**：

1. **核对设备与画面**：`ai-desktop-pet check --target <IP>` 读到电量/RSSI 后，再 `ai-desktop-pet push --target <IP>`（或后台点一次推送），等 9 秒以上看设备是否出现画面。
2. **核对跟随与按键**：在 WorkBuddy（或对应 Agent）里发一条**明确标注的测试任务**，例如「【桌宠测试】先问我一个问题，等我确认后再给出结论」，依次核对：
   - 设备显示「正在工作」，当前实施状态随工具调用变化；
   - 需要你处理时切到「等你处理 / 请确认」，并响提示音（设备上不能批准操作，确认仍需回电脑对应窗口）；
   - 你确认后任务继续，完成后显示「任务完成」并响完成提示音；
   - ↑↓ 翻页看总结，确认键回首页与自动跟随。
3. **核对上下文与释放**：上下文占用百分比与 Agent 自己界面的数字一致；任务结束超过宽限时间（默认 5 分钟）后设备被交还，日志出现释放记录。
4. **汇报口径**：分别说明构建结果、本地预览、设备显示完成回执（`push` / `watch.log` 的「已推送」）与实屏观察；只跑过 `preview --demo` 或后台 `demo` 卡片时，明确标注「仅演示，未验证真实任务」。

---

## Web 管理后台

内嵌在守护进程里，**不新增进程、不开控制台窗口**，只绑本机。

<p align="center">
  <img src="docs/web-overview.png" width="720" alt="Web 后台总览页">
</p>

<p align="center"><sub>总览页：左边是设备当前那一帧（每秒重画），右边是 Agent 状态与快捷入口；截图为示例数据</sub></p>

| 区域 | 做什么 |
| --- | --- |
| **总览** | 设备画面镜像（暂停 / 快照 / 放大）、四只 Agent 摘要、连接状态与「开机随启」开关。 |
| **推送中心** | 待办、文本、图片卡片；每张卡片独立设置，按自己的页号推到设备 1–5 页。 |
| **Agent 与外观** | 每只宠物只列自己那套造型，可改名字、状态文案、显示字段。 |
| **设置** | 极趣云 API Key / 设备 ID / 抖动算法，开机随启开关。 |

图片卡片三种：**微信读书**（周概览 / 最近 15 天 / 偏好 / 排行）、**B 站数据**（圆形头像 + 大粉数 + 获赞/投币/转发/评论）、
**时钟待办**。Key 与 Cookie 只存本机、页面不回显：留空保存＝保持原值，`__CLEAR__` 才清空。
未配置时显示带 `demo` 角标的示例数据，先看版式。

---

## 造型

<p align="center">
  <img src="docs/skin-sprout.png" width="240" alt="星芽喵">
  <img src="docs/skin-doubao.png" width="240" alt="小豆">
  <img src="docs/skin-opencode-bot.png" width="240" alt="码耳">
  <img src="docs/skin-whale.png" width="240" alt="鲸鱼娘">
</p>

<p align="center"><sub>星芽喵（WorkBuddy 默认） · 小豆（豆包） · 码耳（opencode） · 鲸鱼娘（DSH）</sub></p>

全部十二套在 [`docs/`](docs/) 里，文件名 `skin-<id>.png`：`sprout` `pixel` `abacus` `fortune` `astro` `lens` `latte`
（七只猫，WorkBuddy）、`doubao`、`opencode`、`opencode-bot`、`whale`、`pixel-whale`。
设备上长按上/下在七只猫之间循环，其它造型在后台改。

星芽喵与码耳在单 Agent 大图里**直接用墨水屏设计稿原图渲染**（纯线条、1-bit 零损失），
其余五种状态在原图上只改眼睛和嘴补画，所以六种表情画风统一。其余造型仍是代码点阵。

**一条规矩**：一只 Agent 一套自己的形象，新接 Agent 就照它的官方图标画，不凭空加耳朵或道具——
加了就都读成「又一只猫」，反而认不出是谁。

---

## 常用命令

| 命令 | 用途 |
| --- | --- |
| *(不带参数)* | 安装并打开后台——双击走的就是这条 |
| `init` | 首次引导：连设备（不填 IP 自动发现）→ 预览 → 确认推送 → 开自启 |
| `check [--target <IP>]` / `push [--target <IP>]` | 只核对设备 / 推一帧画面 |
| `preview [--demo <状态>] [--out <PNG>]` | 不连设备，本地渲染 400×300 预览 |
| `autostart on\|off\|status [--target <IP>]` | 开机自启与守护的开关、状态 |
| `skin list\|set <id>` | 查看 / 切换造型 |
| `summary on\|off\|show` | 任务完成后翻页看总结 |
| `sessions` / `quip` | 诊断：可跟随的会话 / 当前读到的花絮 |
| `web [--port N]` | 手动启动后台（守护默认已起） |

完整清单（语音、卡片、豆包推送、DSH 诊断等）见 [USAGE.md](USAGE.md#常用命令)。

---

## 启动 / 停止 / 卸载 / 更新

| 操作 | 做法 |
| --- | --- |
| **启动** | 双击 exe，或 `ai-desktop-pet`（不带参数）安装并打开后台；常驻跟随由看门狗/守护负责，临时前台调试用 `ai-desktop-pet watch` 或 `run`。 |
| **停止** | 后台：`ai-desktop-pet autostart off`（先停看门狗再停守护）；前台：`Ctrl+C`（发送 `close()` 后退出，不自动重连）。只关自启保留当前进程用 `autostart off --keep-alive`。 |
| **卸载** | `ai-desktop-pet autostart off` → 删除 `%LOCALAPPDATA%\zectrix-ai-desktop-pet` 目录；不触碰 Agent 数据与设备数据。 |
| **更新** | 用 Release 新 exe：`autostart off` → 覆盖 `%LOCALAPPDATA%\zectrix-ai-desktop-pet\bin\ai-desktop-pet.exe` → `autostart on --target <IP>` → `--version` 确认。或直接双击新 exe。**保留** `state.json` 里的设置与任务记录。 |

更细的计划任务机制与排障见 [USAGE.md](USAGE.md#启动--停止--卸载--更新)。

---

## 它读什么、不读什么

只读本机，**只取元数据，不读、不存、不上传对话正文、推理、工具参数与代码**：

| 来源 | 取什么 |
| --- | --- |
| `~/.workbuddy/` | 会话轮次、提问与确认卡、助手消息状态、工具名、侧边栏标题、上下文占用 |
| 豆包界面（UIA） | 计时按钮、阶段文案、确认卡按钮、窗口标题；不碰加密的 `messages.db` |
| `~/.local/share/opencode/opencode.db`（只读） | 会话与权限状态、token 统计、工具名与命令首段 |
| `~/.dsh/storages/.../sessions/*.json`（只读） | 会话标题、轮次与工具状态、上下文压力 |

**两处例外**，都只服务于屏幕：任务总结读最后一轮回复（压成纯文本、只放内存、`summary off` 就不读）；
实施状态取工具名与命令首段（一行摘要，不存盘）。

云端 API Key、微信读书 Key、B 站 SESSDATA、设备地址都只存本机 `state.json`，不进仓库、共享任务与提交信息；后台不下发明文。

---

## 排错

| 现象 | 先看这里 |
| --- | --- |
| 双击后浏览器没打开 | `%LOCALAPPDATA%\zectrix-ai-desktop-pet\watch.log`，再跑 `ai-desktop-pet autostart status` |
| 连不上设备 / 推送超时 | 同一 Wi-Fi？打开「联网保持」？IP 对吗？是否有别的客户端占着设备？ |
| 「计划任务：未注册」 | 重跑 `autostart on`；被安全策略拦住见 [USAGE 排障](USAGE.md#排障) |
| 设备停在旧画面 | 等 12 秒（系统通知会临时覆盖）；`push` 打印「已推送」即为设备确认 |
| 想在设备上点确认 | 不行：设备只显示提醒，确认/审批要回电脑对应 Agent 窗口；确认键只恢复首页与自动跟随 |

更多症状与处置见 [USAGE.md 排障](USAGE.md#排障)，部署坑与已知边界见 [USAGE.md 已知边界](USAGE.md#已知边界)。

---

## 交给 AI 的任务

把下面整段复制给本机 AI（Codex / WorkBuddy 等），它会按当前源码核对接口与版本后完成构建、接入和验证；**人工安装可跳过这一节**。

```text
请使用本地推送 SDK，在我的电脑上构建并接入「AI桌搭（ai-desktop-pet）」并验证。
项目仓库：https://github.com/MuskCheng/ai-desktop-pet
安装说明：https://github.com/MuskCheng/ai-desktop-pet/blob/main/README.md
部署约定：https://github.com/MuskCheng/ai-desktop-pet/blob/main/AGENTS.md
本地推送 SDK：https://github.com/itopinion/zectrix-local-push-sdk
SDK API 文档：https://github.com/itopinion/zectrix-local-push-sdk/blob/main/docs/API.md
SDK 兼容性清单：https://github.com/itopinion/zectrix-local-push-sdk/blob/main/compatibility.json

先读当前 README、AGENTS.md、SDK README / API 文档 / compatibility.json，核对本机操作系统、处理器与设备固件。
当前 SDK 0.2.0 配套 NOTE4 中文固件 3.7.5，画布 400×300，不适用于 NOTE4C；不要自动升级固件。
1. 检查本机已有 SDK 与本程序，兼容时复用；缺少时克隆公开 SDK 到本仓库同级目录（../zectrix-local-push-sdk），
   准备 Rust MSVC、C/C++ 编译器与 CMake（CMake 报旧 Opus 兼容错误时设 CMAKE_POLICY_VERSION_MINIMUM=3.5）。
2. 在 SDK 仓库先跑 cargo test --locked 与 cargo check --locked --examples；回本项目按 AGENTS.md 跑
   scripts\install.ps1 -Auto，或 cargo test --locked --release 与 cargo build --locked --release。
3. 连接前确认设备未被其他程序占用、与电脑在同一局域网、已开启「联网保持」；不抢占连接、不自动重连，
   ResultUnknown 不当作失败重刷；本地直连不需要极趣云 API Key。
4. 首次验证必须用明确标注的测试任务（如「【桌宠测试】先问我一个问题，等我确认后再给出结论」），
   核对工作、等待处理、完成状态、翻页、提示音与停止后的连接释放；不把演示状态当作真实任务进度。
5. 分别汇报构建结果、本地预览、设备显示完成回执（push / watch.log 的「已推送」）与实屏观察；
   交付启动、停止、卸载、更新方法，保留已有 state.json 设置与数据。
账号、密钥、设备地址和个人数据只在本机配置，不写入共享任务或日志；设备只能显示提醒，不能在设备上批准操作。
```

---

## 文档

| 文件 | 内容 |
| --- | --- |
| [USAGE.md](USAGE.md) | 完整命令、状态推导、按键、语音、卡片、隐私边界、卸载与更新 |
| [AGENTS.md](AGENTS.md) | 交给 AI 代理的部署剧本：一条命令、成功判定、退出码对照 |
| [CHANGELOG.md](docs/CHANGELOG.md) | 每个版本改了什么 |
| [docs/](docs/) | 造型图、后台截图、总结与语音版式 |

## 许可

MIT。造型与状态模型复用 [zectrix-agent-pet](https://github.com/itopinion/zectrix-agent-pet) 0.3.4（MIT），
设备通讯走 [zectrix-local-push-sdk](https://github.com/itopinion/zectrix-local-push-sdk)。

---

<p align="center"><sub>如果你也在用 WorkBuddy / 豆包 / opencode / DSH，欢迎提 issue 说想接哪只。</sub></p>
