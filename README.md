# AI桌搭（ai-desktop-pet）

**把四只 AI 的工作状态，放到桌角那块 400×300 的墨水屏上。**
WorkBuddy、豆包工作、opencode、DeepSeek Harness 各一只宠物，同屏不轮播——抬头就知道谁在干活、谁在等你、谁做完了。

`Windows 10 / 11 x64` · `v0.9.10` · `MIT` · 单文件 10.4 MB，无需 .NET / VC++ / Rust 运行时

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
| **双通道推送** | 本机直连设备；配了极趣云 API Key 就同时走云端，不用选通道。 |

每一项的细节（状态怎么推导、按键表、占用策略、卡片统计口径）都在 **[USAGE.md](USAGE.md)**。

---

## 三种开始方式

| 你是 | 怎么做 | 大概耗时 |
| --- | --- | --- |
| **只想用** | [Releases](https://github.com/MuskCheng/ai-desktop-pet/releases/latest) 下载 `ai-desktop-pet-0.9.10-windows-x64.exe`，**双击** | 1 分钟 |
| **想从源码起** | `git clone` 后跑 `scripts\install.ps1 -Auto`（缺工具链会自己装） | 3–8 分钟 |
| **交给 AI** | 让它读仓库根目录的 [AGENTS.md](AGENTS.md)，跑同一条命令 | 同上 |

### 装之前：设备上打开「待机保持 Wi-Fi」

这一步程序替不了。设备空闲约 2 分钟就会从 Wi-Fi 下线，之后推送一定失败。

> 设备 → 设置 → 网络同步 → **待机保持 Wi-Fi**（固件 3.7.5 显示为「联网保持」）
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
powershell -ExecutionPolicy Bypass -File scripts\install.ps1 -Auto
```

`-Auto` = 检查/安装工具链 → 克隆同级 SDK → 构建 → 测试 → 安装 → 开自启 → 起守护 → 打开后台。
只构建不安装用不带 `-Auto` 的版本。成功判定：末尾 `DONE`、`target\release\ai-desktop-pet.exe` 存在、
测试全 `ok`、`%LOCALAPPDATA%\zectrix-ai-desktop-pet\bin\ai-desktop-pet.exe` 存在。

前提：两个仓库必须同级（`Cargo.toml` 用 path 依赖 `../zectrix-local-push-sdk`），脚本会自己处理。
失败时按退出码对照：[AGENTS.md](AGENTS.md)。
</details>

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
| `check [--target <IP>]` / `push` | 只核对设备 / 推一帧画面 |
| `autostart on\|off\|status` | 开机自启与守护的开关、状态 |
| `skin list\|set <id>` | 查看 / 切换造型 |
| `summary on\|off\|show` | 任务完成后翻页看总结 |
| `sessions` / `quip` | 诊断：可跟随的会话 / 当前读到的花絮 |
| `web [--port N]` | 手动启动后台（守护默认已起） |

完整清单（语音、卡片、豆包推送、DSH 诊断等）见 [USAGE.md](USAGE.md#常用命令)。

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

云端 API Key、微信读书 Key、B 站 SESSDATA 都只存本机 `state.json`，不进日志、后台不下发明文。

---

## 排错

| 现象 | 先看这里 |
| --- | --- |
| 双击后浏览器没打开 | `%LOCALAPPDATA%\zectrix-ai-desktop-pet\watch.log`，再跑 `ai-desktop-pet autostart status` |
| 连不上设备 / 推送超时 | 同一 Wi-Fi？打开「待机保持 Wi-Fi」？IP 对吗？ |
| 「计划任务：未注册」 | 重跑 `autostart on`；被安全策略拦住见 [USAGE 排障](USAGE.md#排障) |
| 设备停在旧画面 | 等 12 秒（系统通知会临时覆盖）；`push` 打印「已推送」即为设备确认 |

更多症状与处置见 [USAGE.md 排障](USAGE.md#排障)，部署坑与已知边界见 [USAGE.md 已知边界](USAGE.md#已知边界)。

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
