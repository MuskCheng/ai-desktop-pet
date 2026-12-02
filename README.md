# AI桌搭（ai-desktop-pet）

**把 WorkBuddy、豆包工作、opencode、DeepSeek Harness（简称 DSH）的实时状态放到桌角那块墨水屏上——多只宠物同屏，抬头就知道谁在干活、谁做完了。**

Windows 本机小工具，只读本机会话文件、豆包界面读数与 opencode 本地会话库，既可局域网直连设备，也可通过极趣云开放 API 推送。云端 API Key 只存本机，不上传数据，不写系统目录。
豆包状态优先按界面读数自动跟随（计时按钮、阶段文案、确认卡），也可以由脚本/Web 后台显式推送；
opencode 只读本地 `opencode.db`，CLI 与桌面端一起跟；DeepSeek Harness 只读本地会话投影缓存，桌面端与 CLI 都跟；
全程不碰豆包加密数据库。

`Windows 10 / 11 x64` · `v0.8.0` · `MIT` · 单文件 10.4 MB，无 .NET / VC++ / Rust 运行时依赖

<p align="center">
  <img src="docs/three-agents.png" width="460" alt="三只 Agent 同屏示例（DeepSeek Harness 同规则上屏）">
</p>

<p align="center"><sub>三只同时跑的示例：opencode 排最上，豆包、WorkBuddy 在下；DeepSeek Harness 也按同一套排序规则上屏。本地渲染 400×300，不是设备截图</sub></p>

- **四 Agent 同屏，不轮播**——WorkBuddy、豆包工作、opencode、DeepSeek Harness 各一只宠物，谁有任务在跑谁排上面；结束的另一只立即让位，完成记录只在闲置屏兜底 10 分钟。超过三只同时活跃时屏幕上最多三行，其余折叠为「另有 N 个 Agent」。
- **双击就能装**——从 Releases 下载 exe 后直接双击：装到用户目录、开开机自启、起守护、打开后台，全程不用命令行；命令行参数照旧可用（`help` 看全部）。
- **Web 管理后台**——四区布局（总览 / 推送中心 / Agent 与外观 / 设置）。对着缩略图给每只宠物挑皮肤，改名字、状态文案和显示字段；页面顶栏使用 ZECTRIX 官方 logo。
- **双通道推送**——本机直连设备，配了极趣云 `open/v1` API Key 就同时走云端，**不用选通道**；任务完成或需要你操作时可自动推云端摘要（指纹去重）。
- **闲置自动退场**：某个 Agent 十分钟没动静就从同屏撤掉，把版面还给还在干活的那只。
- **十套造型，每只 Agent 一套形象**——WorkBuddy 的六只猫（像素喵 / 金算喵 / 暴富喵 / 星际喵 / 镜头喵 / 拿铁喵），
  豆包的小豆，opencode 的小码（照着它的应用图标画的方块码灵），DeepSeek Harness 的两套鲸鱼：「鲸鱼娘」（蓝发女仆、白围裙、鲸尾）与「像素鲸」（照 dsh-TUI 的像素 logo 精确复刻的横向胖鲸鱼）。
  造型有归属，后台按宠物只列它能用的那套。
- **按住确认键说话，再按一次发送**——两次确认：先粘进输入框，再回车发出，全程不碰键盘。音频不出本机。
- **完成后翻页看总结**——WorkBuddy 与 opencode 的最后一轮结论都能推到设备，↑↓ 翻页读完，不用切回电脑。
- **状态自己会跟**——正在工作、等你确认、任务完成、空闲待命，不用切窗口，也不用刷手机。
- **四只 Agent 都会叫**——任务完成是三连音、需要你确认是两声短嘀；四只 Agent 共用同一套音量与开关，同一张卡只响一次。

---

## 目录

- [快速开始](#快速开始) — 装一次就能跑，含验收清单
- [语音输入](#语音输入) — 按住确认键说话，再按一次发送
- [任务总结](#任务总结) — 完成后翻页看 AI 的结论
- [四 Agent 同屏](#四-agent-同屏)
- [Web 管理后台](#web-管理后台) — 含推送中心的图片卡片与统计口径
- [十套造型](#十套造型)
- [设备按键](#设备按键)
- [命令速查](#命令速查)
- [屏幕什么时候亮](#屏幕什么时候亮) — 设备占用规则
- [它读什么、不读什么](#它读什么不读什么) — 隐私边界
- [完整部署](#完整部署) — 双击 / 一条命令 / 从源码构建
- [前置条件与常见坑](#前置条件与常见坑) — 部署前先看
- [排错](#排错)
- [数据与卸载](#数据与卸载)
- [开发](#开发)

## 四 Agent 同屏

v0.6.0 起 WorkBuddy 与豆包工作同屏；v0.6.19 起 **opencode** 成为第三只；DeepSeek Harness 是第四只：只读本地会话投影缓存，桌面端与 CLI 一起跟，同样不轮播、不分页。

- **排序只有一条规则**：哪个 Agent 有任务在跑（正在工作 / 等你处理），它就排上面；和 OS 窗口焦点无关。另一只已经结束的 Agent 立即让位，不占行。
- **豆包只认界面上看得见的那个会话**：豆包多个会话共用一棵可访问性树，切走后只剩侧边栏一行名字，读不到状态。这类记录会标成「后台运行 · 未确认」，最多保留 30 分钟，不会替一个看不见的会话继续声称「正在工作」。
- **opencode 认库不认窗口**：会话记录就写在本机 `opencode.db` 里（包含开始/结束时间与待批权限），CLI 和桌面端共用这一份，所以切窗口、最小化都不影响读数。
- **完成记录只在闲置时兜底**：没有任何 Agent 在跑时，屏幕留上一次的完成 / 打断状态供回看；超过 10 分钟自动退场。只要还有一只在干活，结束记录就不再占位。
- **稳定重绘**：设备只在状态、标题等可见内容变化时刷新，不因为无关的活动文字抖动反复点亮。
- **极端情况也全显示**：同一 Agent 的 2-3 个任务逐行显示，靠行高压缩腾地方，不靠翻页藏任务。
- **按行数缩放**：只剩一只 Agent 时用最初的「AI 工作搭子」单任务版式（大标题、状态、
  任务标题加粗、当前实施状态，右侧 4 倍点阵宠物）；两只及以上用错开布局（宠物左右错开、细分隔线、
  运行摘要）；多只同时跑时行高只剩 60 来像素，宠物自动降到 1 倍点阵、标题降一号字，
  谁也不叠谁。顶栏底栏共用同一套最新样式。
- **当前实施状态**：工作态读工具调用，显示「正在执行命令 / 修改文件 …」等具体内容；
  一行写不下最多折两行，文字宽度收在宠物左侧，不会被形象盖住。左下角是该会话的
  Context 用量与百分比（口径与 opencode 界面一致），不是整场累计 token。

本地预览多 Agent 版式：

```powershell
.\ai-desktop-pet.exe preview --demo-multi --out out/multi-preview.png
```

`--demo-multi` 只注入三条**虚构**示例任务（三只 Agent 各一条），用来调版式、生成上面的样张；三行同屏按真实任务走，
或改 `state.json` 里的任务记录后 `preview --out` 看（见 [USAGE](USAGE.md#本地预览)）。
三只都在跑的样子就是上面首页那张图。

### 豆包状态怎么来

豆包工作版的会话库（`messages.db`）是加密的，日志只有底层调用与遥测事件，都拿不到正文，
所以**全程不碰数据库**。状态与进度都从界面（UIA）读：

- **在不在干活**：以界面自己写的话为准——每轮回答头部的计时按钮
  （`已处理 4 分 27 秒` = 本轮在跑，`共用时 1 分 31 秒` = 本轮结束）和阶段文案
  （`继续处理任务中` 等）。节点数增长只在读不到这些文字时作退路。
  切标签会让节点数跳动，所以会话一变就重置基线，不拿另一棵树的数量比大小。
- **要不要你出手**：界面上同时出现「允许」「拒绝」按钮就是一张确认卡，判为「等你处理」；
  它优先于计时按钮，确认卡弹出来时不会被当成还在跑。
- **任务名**：取窗口标题 `xxx - 豆包工作`，就是当前打开的那个会话。
- **用时文案**：计时按钮压成分钟级显示在标题下面；完成行保留任务名和本次用时。
- **读不到的后台会话**：豆包所有会话共用一个窗口、一棵可访问性树，切走的会话只剩
  侧边栏一行名字。这类记录标成「后台运行 · 未确认」，最多保留 30 分钟就退场，
  不会替一个看不见的会话继续声称「正在工作」。读到的记录里若已写着 `共用时…`，
  直接补完成。

脚本想精确指定会话名/状态时，仍可显式推送：

```powershell
.\ai-desktop-pet.exe doubao push --session "当前会话" --status working --title "整理资料"
.\ai-desktop-pet.exe doubao push --session "当前会话" --status done --title "整理资料"
.\ai-desktop-pet.exe doubao push --session "当前会话" --status interrupted --title "整理资料"
```

后台不提供手动改状态的入口——这个工具是拿来展示的，不该让人操心。
脚本集成仍可用 `POST http://127.0.0.1:18765/api/doubao`。

`.\ai-desktop-pet.exe doubao status` 看队列、界面快照（计时/阶段/确认卡）与当前判定；
`uia fg` 可看前台标题、节点数与进度快照。

### opencode 状态怎么来

opencode（CLI 与桌面端）把会话写在 `%USERPROFILE%\.local\share\opencode\opencode.db`，所以**读库就能同时覆盖两端**：

- **在不在干活**：顶层会话的 `session_v2.time_busy > time_idle` 就是这一轮在跑，显示「已处理 X 分」；
  `time_idle >= time_busy` 表示本轮结束，按 `idle_outcome` 分成完成 / 出错 / 被打断，显示「共用时 X 分」。
- **在干什么**：从 `session_part` 读最近一次工具调用，翻成「正在执行命令 / 修改文件 / 读取文件 …」；
  优先取运行中的工具，没有就退回最近一次调用，避免两次工具之间的思考空档让文案退回干巴巴的用时。
- **要不要你出手**：`permission` 表里还有属于该项目的行 → 「等你处理」（`等待权限：<动作> <对象>`），优先级高于计时。
- **左下角百分比**：取最近一条有 token 统计的助手消息，按
  `input + output + reasoning + cache.read + cache.write ÷ limit.context` 计算——和 opencode 侧栏
  的 Context / % used 同口径；**不是**整场会话的累计 token。窗口大小读库里的模型目录（如 1048576）。
- **只看顶层会话**：`parent_id` 不为空的是主会话派出去的小工，不单独占屏；只取最近 24 小时有更新的，
  完成态超过 `idle-grace`（默认 300 秒）就不再上屏，跟豆包同一套退场规则。
- **采样**：每 10 秒读一次库（库有几百 MB，不值当跟豆包一样 2 秒一拍）；只读、不改库，直连失败才复制副本兜底。
- **何时算「在跑」**：优先认进程（CLI / serve / 桌面端 / pty 都以 `opencode` 开头），库文件时间只作兜底。
  长思考或跑慢命令时库可能几十秒不写，旧口径会误判「已退出」并结束待命，导致任务早开始却迟迟不占设备。

```powershell
.\ai-desktop-pet.exe opencode status     # 库路径、最近 24 小时的会话判定与待批权限
```

**桌面端**与 CLI 共用同一份本地库；如果哪天发现桌面端另写一份数据，`opencode status` 里会显示库路径与最新会话，届时按同一套判定另加一路即可。

### DeepSeek Harness 状态怎么来

DeepSeek Harness 把每个会话的当前状态写在 `~/.dsh/storages/session_projcache/sessions/<会话 id>.json`（投影缓存，约 7 KB）。
程序每 6 秒读一次这份 JSON，只读、不写 DeepSeek Harness 任何目录；不读压缩的事件日志，也不需要 DeepSeek Harness 在前台。

- **在不在干活**：`approvalState.turnOpen` / `turnBoundary` 表示这一轮还开着；配合
  `sessionStats.openStep`、`pendingCalls` 和缓存写入时间判断是真的在跑，还是崩溃后残留的「永远开着」。
  两种都不成立时标「状态待确认」，不替它撒谎。
- **要不要你出手**：`userQuestions` 里有活跃提问 → 「等你处理」；待命期间看到这一档会主动占用设备并响铃。
- **在干什么**：把 pendingCalls / openStep 翻成「正在执行 2 个工具」「等待模型响应」「生成回复中」；
  这一行最多两行、不会盖住宠物。
- **左下角百分比**：`contextPressure.surfaceTokens / contextWindow`，和 DeepSeek Harness 自己界面上的占比同口径。
- **完成总结**：取 `turnOutline` 里最近一轮的助手正文，跟 WorkBuddy / opencode 共用清理与翻页逻辑。

支持用 `DSH_HOME` 指向另一套安装目录。诊断命令：

```powershell
.\ai-desktop-pet.exe dsh status     # 缓存目录、最近 24 小时会话判定、进程/缓存是否活跃
```

## Web 管理后台

守护进程内嵌一个只监听 `127.0.0.1:18765` 的本地服务，**不新增进程、不开控制台窗口**。
打开 <http://127.0.0.1:18765/> 即可：

<p align="center">
  <img src="docs/web-overview.png" width="680" alt="Web 后台总览页：设备屏幕镜像、当前 Agent 状态、功能概览、设备按键说明与连接状态">
</p>

<p align="center"><sub>总览页：左边是设备当前那一帧（每秒重画）、右边是 Agent 状态与快捷入口；截图为示例数据</sub></p>

- **设备屏幕镜像**：左边按 `state.json` 每秒重画设备当前那一帧，改设置立刻跟着变；点图放大便于截图定位问题，也能暂停或下载快照。
- **Agent 外观**：四只宠物各选皮肤（直接看缩略图挑）、改显示名称、单独开关。每只 Agent 只列自己那套：
  六只猫归 WorkBuddy，小豆归豆包，小码归 opencode，两套鲸鱼归 DeepSeek Harness。
- **推送中心**：待办 / 文本 / 图片卡片三块。图片卡片有微信读书、时钟待办、**B 站数据**三种，
  各自独立设置，本地生成 400×300 PNG 可预览、**按卡片自己的页号**推到设备 1–5 页
  （没有全局「默认页」）；未配 Key 时显示带 `demo` 角标的示例数据。Key / Cookie 填一次即可：
  面板不回显，留空保存＝保持原值，输入 `__CLEAR__` 才清空。
- **B 站数据卡片**：填 Cookie 里的 `SESSDATA` 即可，只读自己的账号（`/x/web-interface/nav` 取
  昵称与头像、`member.bilibili.com/x/web/index/stat` 取五项统计，不需要 WBI 签名）。
  版式是「头像圆形 + 昵称 + 大号粉丝数 + 获赞/投币/转发/评论」，右下角写这次拉取的时间；
  **默认每小时更新一次**。接口 `code != 0` 时直接报错（Cookie 过期不会伪装成 0 粉丝）。
- **卡片统计口径**：样式决定周期，**没有单独的「统计周期」设置项**——周概览=本周、
  月度统计=**最近 15 天**（网关只支持自然月，程序自动拉本月 + 上月按天拼接，月初也不会只剩 1 天）、
  偏好画像与读书排行=**全周期**（本周通常没有偏好/排行数据）。周期不再写到卡片上（样式自明），
  月度柱状图 15 根柱子下面是**真实日号**，隔一根标一个（跨月时是 17、19…31、1）。
- **显示字段**：花絮短语、上下文与 token、看总结提示，各自开关（进度条开关已移除）。
- **状态文案**：正在工作 / 等你处理 / 完成 / 打断等状态改成你自己的说法。
- **其他**：跟随开关、动画、提示音、音量、闲置退场分钟数、总结开关。
- **设置**：极趣云的 API Key / 设备 ID / 抖动算法，自动推送规则在推送中心。
  **开机随启是一个开关**（总览的「开机随启」状态卡也能点）：开了就写登录启动项 + 计划任务，
  重启电脑后后台自动在线；关掉只影响下次开机，当前进程继续跑——不用去命令行敲 `autostart on`。填好 Key 点「拉取设备列表」
  可直接「选用」云端设备（拉到的 `deviceId` 一键写进本机配置，不用手抄 MAC）。
  **API Key 只存本机 `state.json`、
  不进日志；后台页面与 `/api/cloud` 都不下发 Key 明文**——输入框留空保存即保持原值，
  输入 `__CLEAR__` 才清空；页面只显示「已配置 / 未配置」。
- **深浅两套主题**：角落的图标切换，偏好存在本机浏览器里；页面带品牌标识、分色 Agent 标记与选中态反馈。

保存后写进 `state.json`，守护下一帧读回，**不用重启**。手动启动后台：

```powershell
.\ai-desktop-pet.exe web                 # 默认 18765 端口
.\ai-desktop-pet.exe web --port 18766    # 换端口
```

守护默认自动启动后台；`watch --web-port 0` 可关闭。端口被占用只警告，不影响跟随。

---

## 快速开始

**先在设备上确认两件事**（这两步程序替不了）：

1. 设备与电脑连**同一个 Wi-Fi**。
2. 打开「设置 → 网络同步 → **待机保持 Wi-Fi**」。不开时设备空闲约 2 分钟就掉线，推送一定失败。
   同一页面能看到**设备 IP**，可以先记下来（不记也行，程序能自动发现）。

**下载**：从 [Releases](https://github.com/MuskCheng/ai-desktop-pet/releases/latest)
下载 `ai-desktop-pet-0.8.0-windows-x64.exe`。Releases 页还没有这个文件名时，说明该版本尚未打 tag
（推送 `v0.8.0` 标签后由 CI 自动构建并上传），可以先走[方式 B](#完整部署)的一条命令。

首次运行 Windows 可能弹「已保护你的电脑」，点「更多信息 → 仍要运行」（exe 没有代码签名，属正常）。

### 最简单：双击

下载完**直接双击**。程序会：

1. 把自己装到 `%LOCALAPPDATA%\zectrix-ai-desktop-pet\bin\`（下载目录里那份可以删掉）
2. 写好开机自启、注册计划任务，并立刻起看门狗
3. 等后台就绪，用默认浏览器打开 `http://127.0.0.1:18765/`

看到页面就是装好了，之后每次开机它自己起来。改名与否都不影响双击；
下文命令里写作 `ai-desktop-pet.exe` 只是为了好念。

### 想在装之前先确认设备：`init`

```powershell
cd "$env:USERPROFILE\Downloads"     # 下载到别的目录就换成那个目录
.\ai-desktop-pet.exe init            # 没改名就把这里换成你下载的文件名
```

`init` 会依次打印配置现状、连设备（**不写 IP 也会自动发现，最多 5 秒**）、电量与信号、渲染预览图，
然后只用你答两个问题（提前把 WorkBuddy 打开一次，它要读会话目录）：

```
先打开上面的预览确认版式，然后把它推到设备？ [y/N]
登录 Windows 时自动在后台运行？ [y/N]
```

都答 `y` 即可。预览图存在 `%LOCALAPPDATA%\zectrix-ai-desktop-pet\out\pet-init.png`，
想先看一眼再决定就答 `n`，看完重跑 `init`。

### 或者分三步手动来

```powershell
cd "$env:USERPROFILE\Downloads"

# 1. 只核对设备（电量、信号、灰阶），不推画面
.\ai-desktop-pet.exe check --target <设备IP>

# 2. 推一帧看看版式（check 刚断开，固件要 8 秒才释放连接）
Start-Sleep 9
.\ai-desktop-pet.exe push --target <设备IP>

# 3. 交给它自己跑：装副本、写自启、注册计划任务、立刻起看门狗
.\ai-desktop-pet.exe autostart on --target <设备IP>
```

`--target` 可以省略：`check` / `push` / `init` 不带地址时会用 mDNS 自动发现，局域网里只有一台设备时最省事；
发现成功后地址写进 `state.json`，之后连 `--target` 都不用写。

看到设备刷出宠物就算装好了。`autostart on` 会把程序复制到 `%LOCALAPPDATA%\zectrix-ai-desktop-pet\bin\`，
写入开机自启、注册计划任务并立刻拉起看门狗——关掉终端也会继续工作。

### 验收：四行关键项都要对上

```powershell
cd "$env:LOCALAPPDATA\zectrix-ai-desktop-pet\bin"
.\ai-desktop-pet.exe autostart status
```

```
自启项：已启用（C:\Users\你\AppData\Roaming\Microsoft\Windows\Start Menu\Programs\Startup\zectrix-ai-desktop-pet.vbs）
计划任务：已注册（zectrix-ai-desktop-pet，每分钟检查一次，由任务计划服务托管）
守护程序：C:\Users\你\AppData\Local\zectrix-ai-desktop-pet\bin\ai-desktop-pet.exe
看门狗：运行中（pid 19100，心跳 4 秒前）
守护进程：运行中（pid 37124，心跳 5 秒前）
保存的目标：192.168.1.100
当前造型：像素喵（pixel）
WorkBuddy 进程：正在运行
```

| 行 | 应为 | 不对怎么办 |
| --- | --- | --- |
| 自启项 | 已启用 | 重跑 `autostart on` |
| 计划任务 | **已注册** | 重跑 `autostart on` 看报错；被策略拦住见[前置条件](#前置条件与常见坑)第 4 条 |
| 看门狗 | 运行中，心跳 < 20 秒 | `autostart off` → `autostart on` |
| 守护进程 | 运行中，心跳 < 20 秒 | 等 20 秒让看门狗补；仍不在就 `autostart off` → `autostart on` |

**「计划任务」这行最容易被当成可选项，其实不是**：缺了它守护仍能开机自启，但被 WorkBuddy hook
拉起来的那几份活不过一个回合，表现是日志每隔几分钟一条「守护进程启动」、设备间歇性掉线。

### 装完之后：四条自检

下面的命令都在安装副本所在目录执行（新开终端时先 `cd` 过去）：

```powershell
cd "$env:LOCALAPPDATA\zectrix-ai-desktop-pet\bin"
# ① 只有一个 watch、一个 supervise（出现两个 watch 就是旧版双开）
tasklist | findstr ai-desktop-pet

# ② 日志里没有成串的「设备忙碌」（-Encoding UTF8 不能省，否则中文全是乱码）
Get-Content "$env:LOCALAPPDATA\zectrix-ai-desktop-pet\watch.log" -Tail 20 -Encoding UTF8

# ③ 能列出正在跑的会话，推导状态与侧边栏一致
.\ai-desktop-pet.exe sessions

# ④ opencode 通道：能读到库路径与最近 24 小时会话（没用 opencode 可跳过）
.\ai-desktop-pet.exe opencode status
```

四条都正常，就可以放着不用管了：之后只在有任务时占设备，任务结束 5 分钟自动交还。

## 语音输入

设备麦克风只负责采集，**没有语音识别**；WorkBuddy 输入框也只收文字。所以音频传到电脑后
由本机 whisper 转写——**音频不出本机，不走云端**。转写后的文字按目标会话分两种投递：
WorkBuddy 粘进界面输入框；**opencode 走本地 CLI 直接送进同一个会话**（不需要窗口在前台）。

**两步确认，全程不用键盘**：第一次按确认键只准备好（WorkBuddy 粘贴 / opencode 选定会话），
看一眼没错再按一次才发送。

```
长按确认键 1 秒 → 设备开始录音（顶部「正在聆听 / 松开结束」）
   ↓ 松开
「正在识别…」→ 本机转写
   ↓
确认页：识别文本 + 目标会话
   确认短按 = 粘贴（WorkBuddy）或选定会话（opencode），这一刻还没发出去
   多个会话时 ↑/↓ 短按切换（最多 8 个近期会话，含 opencode）
   ↓ 再按一次确认
回车发送（WorkBuddy）／ CLI 投递（opencode） → 回到主界面
   45 秒内没按第二次 = 放弃发送；WorkBuddy 的文字仍在输入框里
```

<table>
  <tr>
    <td align="center"><img src="docs/voice.png" width="300" alt="单会话确认页"><br><b>① 识别完：确认键粘贴</b><br>文字先只进输入框</td>
    <td align="center"><img src="docs/voice-multi.png" width="300" alt="多会话确认页"><br><b>多会话：上下键切换</b><br>底部显示当前是第几个</td>
    <td align="center"><img src="docs/voice-send.png" width="300" alt="已粘贴待发送"><br><b>② 已粘贴：再按一次发送</b><br>黑条只剩一件事</td>
  </tr>
</table>

*图中为本地渲染的真实版式（`voice preview`、`voice preview --pasted`），不是示意稿。
没有可选会话时标题显示「→ 当前窗口」，文字直接贴到当前输入框。*

四件事先说清楚：

1. **只在设备被占用时可用**（有任务在跑）。录音只能由设备发起、且必须连着；任务结束交还设备后，按键到不了程序。
2. **两次确认**：第一次粘贴、第二次发送。中间可以抬头看电脑、改错字——第二次只按回车，**不会重新粘贴**，改过的内容保留。
3. **需要一次性装 Python + whisper**（见[前置条件](#前置条件与常见坑)第 9 条）。没装也能用宠物，只是转不出字。
4. 模型会在设备亮起后自动预热，**松手到出字通常 1 秒内**；只有第一次安装（要下载约 1.5 GB）才会明显等。纯噪声或误触不会插入任何文字。

## 任务总结

任务完成时，设备不只知道「完成了」，还能把 AI 最后那段结论带到手边：

- 完成页把**总结的第一行**直接显示在任务名下面，不按键也能看到结论开头；
- 右下角提示「↓ 看总结」，短按下键进入总结页；
- 总结页用 **↑/↓ 翻页**（最多 8 页，每页 7 行），**确认键退出**；末页再按下也退出；
- 只取**最后一轮**的助手回复，压成纯文本（去掉标题符号、加粗、行内代码、代码块、链接地址，
  表格竖线换成「 · 」），按 400px 宽度折行。WorkBuddy 从会话记录取，opencode 从库的
  `session_message` 取最后一条助手正文，两边走同一套清理与翻页逻辑。

<p align="center"><img src="docs/summary.png" width="420" alt="任务总结页"></p>

<p align="center"><sub>本地渲染的真实版式：<code>preview --demo done --summary 0</code></sub></p>

正文**只在内存里**：不写 `state.json`、不落日志，关掉开关后连读取都不做。

```powershell
.\ai-desktop-pet.exe summary off    # 关闭；完成页只显示「任务完成」
.\ai-desktop-pet.exe summary on     # 重新开启（默认就是开的）
.\ai-desktop-pet.exe summary show   # 本地预览当前任务的总结分页，调版式用
```

## 十套造型

下面挑四套代表造型各展示一张（每类 Agent 一张）：

<table>
  <tr>
    <td align="center"><img src="docs/skin-pixel.png" width="270" alt="像素喵"><br><b>像素喵</b> <code>pixel</code>（WorkBuddy 默认）<br>针织尖帽 · 光剑与圆盾</td>
    <td align="center"><img src="docs/skin-doubao.png" width="270" alt="小豆"><br><b>小豆</b> <code>doubao</code>（豆包）<br>齐肩棕发 · 小芽发夹 · 黑外套与绿领带</td>
  </tr>
  <tr>
    <td align="center"><img src="docs/skin-opencode.png" width="270" alt="小码"><br><b>小码</b> <code>opencode</code><br>黑方块 · 白框 · 屏幕里跑着 <code>&gt;</code> 与光标</td>
    <td align="center"><img src="docs/skin-whale.png" width="270" alt="鲸鱼娘"><br><b>鲸鱼娘</b> <code>whale</code>（DeepSeek Harness）<br>蓝发女仆 · 白围裙鲸鱼 · 呆毛环与鲸尾</td>
  </tr>
</table>

**想看全部十套造型的图？** 都放在 [`docs/`](docs/) 文件夹里，文件名是 `skin-<造型id>.png`：
六只猫 `pixel` / `abacus` / `fortune` / `astro` / `lens` / `latte`，加上 `doubao`、`opencode`、`whale`、`pixel-whale`。
也可以在 Web 后台「Agent 外观」区直接点着看每只宠物的缩略图。

*前六套是同一只机器猫的不同打扮（共用骨架与六种状态表情，只换帽子、服装与道具），属于 WorkBuddy；
`doubao`「小豆」是照豆包官方形象画的拟人助手，单独一套脸（浅色皮肤上的深色眼睛）；
`opencode`「小码」照的是 opencode 的应用图标——黑色圆角方块、两像素粗的白框、框内一块黑屏。
`whale`「鲸鱼娘」是 DeepSeek Harness 专属的蓝发女仆；`pixel-whale`「像素鲸」取自
[dsh-TUI](https://github.com/ccch1mneyyy/dsh-TUI) 官方 logo 的横向像素鲸。两套都只分配给 DeepSeek Harness。*

**造型规则：一只 Agent 一套自己的形象，不复用别人的。** 新接一只 Agent 时，先找它已有的官方
标识/应用图标/人物形象，照那个画，不凭空加耳朵、天线或道具——加装饰就会读成「又一只猫」，
反而认不出是谁。六只猫归 WorkBuddy、小豆归豆包、小码归 opencode、两套鲸鱼归 DeepSeek Harness，`fits()` 在代码里守住这条线：
Web 后台每只 Agent 只列自己那套，`skin set doubao` / `skin set opencode` / `skin set whale` / `skin set pixel-whale` 会被拒。

*图中均为 `preview` 的本地渲染（原尺寸 400×300，多为 `--demo working` 的演示数据），不是设备截图。
设备上长按上/下键在**六只猫之间**循环切换并立即存盘，也可以用 `skin set` 指定；豆包与 opencode
的造型在 Web 后台改，长按不会把 WorkBuddy 换成别的形象，`skin set doubao` / `skin set opencode` / `skin set whale` / `skin set pixel-whale` 都会被拒。*

## 设备按键

设备连着时有效（任务在跑、设备被占用）：

| 手势 | 作用 |
| --- | --- |
| 短按 上 / 下 | 诊断用翻任务（同屏后日常不需要）；**总结页里翻页**；语音确认页里换目标会话 |
| 短按 确认 | 回首页并恢复自动跟随；**总结页里退出**；语音确认页里粘贴，**已粘贴时再按一次发送** |
| **长按 上 / 下** | 换 WorkBuddy 宠物造型（六只猫循环，立即存盘）；豆包、opencode 与 DeepSeek Harness 的造型请在 Web 后台改 |
| **长按 确认** | 开始录音，松开结束（固件行为） |

任务交还设备后按键到不了程序，属正常。屏幕上正显示「待办通知」时，长按确认会被固件解释成
「完成待办」而不是录音。

## 命令速查

| 命令 | 用途 |
| --- | --- |
| *(不带参数)* | 安装并打开后台——双击 exe 走的就是这条 |
| `init` | 首次使用引导：检查配置 → 连设备（不填 IP 自动发现）→ 预览 → 确认推送 → 自启 |
| `check [--target <IP>]` | 只核对设备（电量、信号、灰阶），不推画面；省 IP 自动发现 |
| `push [--demo <状态>] [--skin <id>] [--target <IP>]` | 推一帧当前画面；`--demo` 用演示数据 |
| `preview [--demo <状态>] [--skin <id>] [--summary 页码] [--out 路径]` | 本地渲染 PNG，不连设备 |
| `autostart on [--target <IP>]` / `off` / `status` | 开启 / 关闭跟随、查看状态 |
| `web [--port <端口>]` | 启动 Web 管理后台（守护默认自动启动，127.0.0.1:18765） |
| `doubao push --session <id> --status <状态> [--title 标题]` | 推一条豆包状态（working/done/interrupted…） |
| `doubao status` | 看豆包推送队列、界面快照与会话识别结果 |
| `opencode status` | 看 opencode 库路径、最近 24 小时会话的判定与待批权限 |
| `dsh status` | 看 DeepSeek Harness 缓存目录、最近 24 小时会话判定与是否活跃 |
| `preview --demo-multi` | 本地渲染多 Agent 同屏预览 |
| `skin list` / `skin set <id>` / `skin current` | 查看 / 切换 WorkBuddy 造型（守护下一帧生效） |
| `summary on` / `off` / `show` | 开关「完成后翻页看总结」；`show` 预览分页结果 |
| `voice doctor [--wav 路径]` | 检查语音环境，可顺带试转一段音频 |
| `voice preview [--text 文本] [--pasted] [--out 路径]` | 本地渲染语音确认页（`--pasted` 出「已粘贴待发送」那版） |
| `voice targets` | 查看当前能投给哪些会话、顺序如何 |
| `sessions` | 列出可跟随的会话及推导状态（诊断） |
| `ensure [--verbose]` | 看门狗入口：守护不在就拉起，幂等 |
| `run` / `watch` / `supervise` | 调试用：常驻推图 / 守护 / 看门狗 |
| `where` / `forget` | 显示数据路径 / 清空本机状态缓存 |

**造型 id**：`pixel` 像素喵（默认）｜`abacus` 金算喵｜`fortune` 暴富喵｜`astro` 星际喵｜
`lens` 镜头喵｜`latte` 拿铁喵｜`doubao` 小豆（豆包）｜`opencode` 小码（opencode）｜
`whale` 鲸鱼娘、`pixel-whale` 像素鲸（均为 DeepSeek Harness）。
`skin set` 写进 `state.json`，不用重启；`--skin` 只是临时试看，不落盘。

完整参数与行为细节见 [USAGE.md](USAGE.md)。

## 屏幕什么时候亮

一台设备同一时刻只允许一个连接，所以守护按任务开关设备，而不是一直占着：

| 阶段 | 守护在做什么 | 设备 |
| --- | --- | --- |
| 四只 Agent 都没开 | 每 5 秒看一眼进程/窗口/缓存，不碰设备 | 完全空闲 |
| 待命（已开、无任务） | 只读会话文件 + 读豆包界面 + 读 opencode 库推断状态，**不连接** | 完全空闲，停在最后一帧 |
| 有任务在跑 | 连接、推送、翻页、响铃 | 被占用 |
| 等你确认 / 等你回答 | 保持连接，画面停在等待页，响一次提示音 | 被占用（直到处理完） |
| 一轮答完 | 再守 5 分钟（可调），没有新会话就交还 | 期内占用，期满交还 |

几点容易误会的地方：

- **待命时也在跟豆包与 opencode**。豆包的任务不写会话库、opencode 的库也可能一时读不到，
  只跟 WorkBuddy 的话，设备交还后从它们起任务永远等不到「该占用」的信号。所以待命循环
  同样采样豆包界面与 opencode 库；只开其中任意一只也能正常占用设备。opencode 是否活着
  以进程名优先判断，长思考期间库不写也不会误判退出、漏掉占用。
- **交还设备不会清屏**。墨水屏断电保留最后一帧，完成画面会一直停在那里。
- **「等你确认」一直占用**。确认卡、提问都是在等人回电脑，设备就是这条通知的出口。
- 释放前还会确认「正在跟随的会话文件 30 秒内没再增长」，避免对方还在写日志时把连接撤掉。
- `--idle-grace 120` 改宽限秒数，`0` 表示任务一结束就交还。值存进 `state.json`。
- 定时任务（后台自动化）不上屏、不算任务，否则设备会被长期占住交还不了。

## 它读什么、不读什么

只读本机这几处，**只取元数据，不读取、不保存、不上传对话正文、推理、工具参数或代码**：

| 来源 | 取什么 |
| --- | --- |
| `~/.workbuddy/projects/<项目>/<会话>.jsonl` | 轮次开始、提问/计划确认、助手消息状态、工具名（用于「正在干什么」） |
| `~/.workbuddy/logs/main.log` | `[TaskNotify] pending/completed`：提问与权限确认卡的权威信号 |
| `~/.workbuddy/workbuddy.db` | 侧边栏会话名、上下文占用 |
| 豆包界面（UIA） | 计时按钮（`已处理…` / `共用时…`）、阶段文案、确认卡的「允许/拒绝」按钮、窗口标题里的会话名；**不抓对话正文**，**不碰加密的 `messages.db`** |
| 本机豆包推送（CLI / Web 后台写 `doubao-inbox.json`） | 你显式提供的会话名、状态、标题 |
| `~/.local/share/opencode/opencode.db`（只读） | `session_v2` 的标题/目录/开始与结束时间/结果、`permission` 未处理的权限请求、`session_message` 的 token 统计与最后一条助手正文、`session_part` 的工具名与命令/路径首段（只作一行摘要）；**不读工具输出与完整对话** |
| `~/.dsh/storages/session_projcache/sessions/*.json`（只读） | 会话标题、目录、提问与最近一句回复（总结用）、轮次与工具状态、活跃提问数、`contextPressure` 用量；**不读压缩事件日志、不写 DeepSeek Harness 目录**。可用 `DSH_HOME` 改路径 |

**正文例外只有两处**，都只服务于屏幕展示：

1. **任务总结**（`summary on` 时，默认开）：任务完成后读**最后一轮**助手回复的正文，压成纯文本、
   截断到 1200 字，**只放在内存里**给设备翻页看——不写 `state.json`、不进日志、不上传；
   下一轮开始即清空，`summary off` 后连读取都不做。WorkBuddy 与 opencode 共用这套处理。
2. **当前实施状态**：从最近一次工具调用里取工具名与极短的目标（命令首段或文件名），
   「正在执行命令 cd ai-desktop-pet」这类，只显示摘要，不存盘、不上传。

状态只认明确记录，不做推测：新轮次 → 正在工作；有未答复的提问或确认卡 → 等你处理；会话尾部是
已完成的助手消息且静默 8 秒 → 任务完成；被中断 → 已停止；超过 15 分钟无更新 → 状态待确认（绝不自动判成功）。

## 完整部署

### 方式 A：直接下载，双击安装（最快）

到 [Releases](https://github.com/MuskCheng/ai-desktop-pet/releases/latest) 下载
`ai-desktop-pet-0.8.0-windows-x64.exe`，约 10.4 MB，静态链接单文件——**不需要 Rust、CMake、
Visual Studio，也不需要克隆 SDK**。双击即安装（见[快速开始](#快速开始)）；
想核对完整性可以先跑：

```powershell
(Get-FileHash .\ai-desktop-pet-0.8.0-windows-x64.exe -Algorithm SHA256).Hash
```

与同页 `SHA256SUMS.txt` 里的值对比。Release 由 CI 在推送 `vX.Y.Z` 标签时自动构建上传，
不再依赖本机手工打包。

程序不写注册表；运行时文件只在 `%LOCALAPPDATA%\zectrix-ai-desktop-pet\`。

### 方式 B：一条命令从源码构建并部署

```powershell
git clone https://github.com/MuskCheng/ai-desktop-pet.git
cd ai-desktop-pet
powershell -ExecutionPolicy Bypass -File scripts\install.ps1 -Auto
```

`-Auto` 是全自动模式：缺 Rust / CMake / Git / MSVC 时先用 `winget` 装上，再把官方 SDK
克隆到同级目录、构建、测试、装到 `%LOCALAPPDATA%`、开开机自启、起守护，最后打开后台。
全程不需要再敲第二条命令。

想先只构建、不装到系统里：

```powershell
powershell -ExecutionPolicy Bypass -File scripts\install.ps1                  # 只构建与测试
powershell -ExecutionPolicy Bypass -File scripts\install.ps1 -Auto -DeviceIp <IP>   # 顺带验设备、推一帧
```

成功判定（三条同时成立）：末尾打印 `DONE`；`target\release\ai-desktop-pet.exe` 存在（约 10.4 MB）；
测试全部 `ok`、`0 failed`（另有 1 项 `ignored` 需要设备在线，通过数随版本增长）。
`-Auto` 另外还要满足：`%LOCALAPPDATA%\zectrix-ai-desktop-pet\bin\ai-desktop-pet.exe` 存在，
且 `http://127.0.0.1:18765/api/health` 返回 200。

交给 AI 代理部署时，直接让它读仓库根目录的 [`AGENTS.md`](AGENTS.md)。

<details>
<summary>脚本失败时怎么定位（退出码对照）</summary>

| 退出码 | 含义 |
| --- | --- |
| `1` | 工具链缺失；`-Auto` 会自动装，仍失败时按脚本列出的命令手装 |
| `2` | SDK 克隆失败（网络或代理） |
| `3` | 构建失败，多为 MSVC 缺 C++ 组件 |
| `4` | 测试失败 |
| `5` | 产物缺失 |
| `6` | 连不上设备 |
| `7` | 安装 / 自启失败，看 `watch.log` |

</details>

### 方式 C：手动编译

`Cargo.toml` 用 path 依赖 `../zectrix-local-push-sdk`，**两个仓库必须并排**，只克隆本仓库会编译失败。

```powershell
winget install --id Rustlang.Rustup -e
winget install --id Kitware.CMake -e
winget install --id Git.Git -e
winget install --id Microsoft.VisualStudio.2022.BuildTools -e --override "--wait --passive --add Microsoft.VisualStudio.Workload.VCTools --includeRecommended"

git clone https://github.com/MuskCheng/ai-desktop-pet.git
git clone https://github.com/itopinion/zectrix-local-push-sdk.git   # 必须与上个仓库同级
cd ai-desktop-pet
$env:CMAKE_POLICY_VERSION_MINIMUM = '3.5'
cargo test  --locked --release
cargo build --locked --release      # 产物 target\release\ai-desktop-pet.exe
```

首次构建需联网拉依赖并编译 SDK 内置的 Opus，约 3–8 分钟。CMake 4.x 必须设
`CMAKE_POLICY_VERSION_MINIMUM=3.5`，否则旧版 Opus 脚本直接报错。

## 前置条件与常见坑

这几件事程序替不了，**部署前先确认**，否则表现为「装好了但设备没画面」。

1. **在设备上打开「待机保持 Wi-Fi」**：设置 → 网络同步 → 待机保持 Wi-Fi（固件 3.7.5 显示为「联网保持」）。
   不开时设备空闲约 2 分钟就从 Wi-Fi 下线，`ping` 和 `arp` 都找不到它。若坚持不开，只能在设备上点
   「连接管理端」主动连过来；本程序暂未监听该请求。
2. **设备 IP 在同一页面显示**，`<IP>` 一律替换成它；不带 `--target` 时程序会自动发现（mDNS，最多 5 秒），
   只有一台设备时可以不填。IP 变了要重跑 `autostart on --target <新IP>`。
3. **设备同时只允许一个连接**：断开后固件约 8 秒才释放租约。两条命令连着跑会报「设备忙碌」，隔 8 秒重试即可。
   守护运行期间手动 `check` / `push` 必然报忙碌，这是正常的（连接被守护占着），不是故障。
4. **守护只允许一份，而且得由计划任务托管**。0.4.3 起用命名互斥体保证单实例，重复执行 `autostart on`
   或 `ensure` 不会多起进程。0.4.4 起 `autostart on` 会额外注册计划任务 `zectrix-ai-desktop-pet`
   （每分钟触发一次 `supervise`，已在跑则忽略）。少了这个任务，被 WorkBuddy hook 拉起来的守护
   活不过一个回合——它会跟着 hook 的作业对象一起被清理，日志里没有任何收尾。
   任务通过 `wscript.exe` 拉一个隐藏启动器，**全程不弹任何窗口**；它的输出写在 `supervise.log`。
   **装完务必用 `autostart status` 确认「计划任务：已注册」**；若那行显示未注册且重跑仍失败，
   程序会退回直接后台拉起（依然无窗口），只是守护被杀后要等下次发消息才恢复。
5. **exe 要在终端里跑，双击没反应**：不带参数启动只会打印用法。用 PowerShell / cmd 进入所在目录后
   `.\ai-desktop-pet.exe init`（PowerShell）或 `ai-desktop-pet.exe init`（cmd）。
6. **升级要先停再换**：`autostart off` → 覆盖 exe → `autostart on`。直接 `autostart on` 也会尝试热替换，
   但旧进程仍占用副本文件时会**静默沿用旧版**，看起来升级成功其实没换。换完用
   `.\ai-desktop-pet.exe --version` 确认版本号变了。
7. **支持范围**：Windows 10/11 **x64**；设备仅 Note 4（`zectrix-s3-epaper-4.2`，400×300），**不支持 Note 4C**；
   固件 3.7.5（`zectrix-sdk` 0.2.0 配套），3.7.2 实测可连。不需要管理员权限，不需要极趣云 API Key。
8. **PowerShell 里带空格的路径要 `&`**：`& "C:\路径\ai-desktop-pet.exe" check`，直接写路径会被当成字符串。
   用 `%LOCALAPPDATA%` 这类 cmd 变量也会报「无法加载模块」，PowerShell 里写 `$env:LOCALAPPDATA`。
9. **语音输入要自己装 Python（可选）**：设备录音只是音频，转文字发生在本机，需要 Python 3.12 +
   `faster-whisper`（装不上时自动回退 `openai-whisper`）。不装也能正常用，只是长按确认键录音后转不出字。

   ```powershell
   winget install --id Python.Python.3.12 -e
   $py = "$env:LOCALAPPDATA\Programs\Python\Python312\python.exe"
   & $py -m pip install faster-whisper     # 推荐：快 4～8 倍，自带 VAD
   & $py -m pip install openai-whisper     # 可选：faster-whisper 缺失时的回退
   .\ai-desktop-pet.exe voice doctor        # 首次会下载 large-v3-turbo（约 1.5 GB）
   ```

   模型默认 `large-v3-turbo`（中文明显好于 small）。GPU 走 CUDA fp16，显存不够或 cuDNN 不匹配时
   自动退 CPU int8，短句仍能在 1 秒内出字。`voice doctor` 会把解释器、脚本、模型逐项打出来，
   哪一步缺了直接说清楚。

## 排错

| 现象 | 处理 |
| --- | --- |
| 日志反复「没有发现可用设备」，IP 没变 | 设备已从 Wi-Fi 下线：`ping <IP>` 与 `arp -a` 都查不到就确认了，去开「待机保持 Wi-Fi」 |
| 「设备忙碌」，且只出现一次、重连即成功 | 正常：固件释放租约要 8 秒。要手动推图先 `autostart off` |
| 「设备忙碌」连续多次、间隔 15→30→45→60 秒递增 | 旧版可能同时跑了两份守护。`tasklist \| findstr ai-desktop-pet` 看到两个 `watch` 就是它，升级到最新版 |
| 守护在跑、看门狗「已停止」 | 重跑 `autostart on`；hook 触发时也会补 |
| 升级后功能没变 | 副本被旧进程占用导致沿用旧版：`autostart off` → 覆盖 exe → `autostart on`，再比对 SHA256 |
| PowerShell 报「意外的标记」 | 带空格/引号的路径不能当命令，用 `& "完整路径\ai-desktop-pet.exe"` 或先 `cd` |
| 长按确认没反应 | 设备未被占用（任务已结束、已交还），或当前画面是待办通知（固件会当成完成待办） |
| 按 ↓ 进不了总结 | 只有「完成」态且这一轮有回复才可翻页；`summary off` 也会关掉。用 `summary show` 看本地能不能取到
| 第二次按确认没发送 | 多半是焦点被别的窗口抢了：屏幕上会显示「发送失败：…」，点一下 WorkBuddy 再按一次；文字仍在输入框
| 语音粘贴后过一会儿屏幕回到主界面 | 45 秒没按第二次，草稿弃了但**文字还在输入框**，去电脑上补一下回车即可 |
| 录音后转不出字 | 跑 `voice doctor`：没装 Python / whisper 会直接报；首次录音需等约 6 秒载模型 |
| 文字粘到了别的窗口 | 投递要求 WorkBuddy 在前台，抢不到前台会放弃而不是硬粘。点一下 WorkBuddy 再按确认 |
| 屏幕停在一条侧边栏已经删掉的任务上 | 0.4.5 起已按 `sessions.deleted_at` 过滤；旧版升级后重启守护即退场（日志会打印「会话已删除，退场」） |
| 日志每隔几分钟就「守护进程启动」，且没有「已断开并保存状态」 | 进程被 WorkBuddy 的 hook 作业对象清理了。看 `autostart status` 的「计划任务」是否为已注册，未注册就重跑 `autostart on` |
| 设备停在旧画面 | 系统通知会临时覆盖约 12 秒；`push` 打印「已推送」即设备报告显示完成 |
| opencode 在跑，屏上没出现第三行 | 先 `opencode status`：库路径对不对、最近 24 小时有没有顶层会话；再看 `watch.log` 有没有 `[opencode]` 行。刚结束超过 `idle-grace`（300 秒）不上屏，属正常 |
| opencode 任务早开始了，设备却迟迟不占用 | 确认 `tasklist \| findstr opencode` 能看到进程。旧版只看库文件 90 秒内是否写过，长思考/慢命令期间会误判「已退出」；新版已改为进程优先 |
| 设备上的 Context 百分比和 opencode 侧栏对不上 | 两边都应取「最近一条助手消息的五项 token ÷ 模型窗口」。若仍不一致，先看是不是两个不同的会话，或侧栏还没刷新（它是按消息更新的，设备每 10 秒读库） |

## 数据与卸载

设置、任务记录、录音与日志都在 `%LOCALAPPDATA%\zectrix-ai-desktop-pet\`（含 `state.json`、
`watch.log`、`out\recordings\`）。程序不写注册表、不装服务，删掉这个目录就等于卸干净。

```powershell
cd "$env:LOCALAPPDATA\zectrix-ai-desktop-pet\bin"
.\ai-desktop-pet.exe autostart off   # 停看门狗与守护、删自启项与计划任务
```

`off` 的顺序是先停看门狗再停守护（反了会被 10 秒内补回来），0.4.4 起还会 `schtasks /end` +
`/delete` 掉计划任务。跑完删掉 `%LOCALAPPDATA%\zectrix-ai-desktop-pet` 即完全清干净。
升级则不用卸载：设置与任务记录都在 `state.json` 里保留。

极趣云 API Key 和微信读书 Key 也只在这份本机文件里，不写日志、不上传、不进仓库；
`state.json` 被 `.gitignore` 排除，本地 Web 后台的读取接口也不返回 Key 明文。

## 开发

```powershell
$env:CMAKE_POLICY_VERSION_MINIMUM = '3.5'
cargo test --release        # 单元 + 集成测试（另有 1 项需真机，ignored）
cargo clippy --all-targets
cargo build --release
```

- 同屏布局在 `src/layout.rs`（400×300，灰阶 16 级），造型与骨架在 `src/sprite.rs`。
  宠物默认全分辨率，`sprite::draw_compact` 只在整帧元素超预算时兜底；空闲行固定用它。
- 多 Agent 聚合与排序在 `src/model.rs::agent_lines()`：有任务在跑的 Agent 在前，不轮播。
- 会话状态推导在 `src/workbuddy.rs`，只读 `~/.workbuddy` 下的元数据。
- 豆包自动跟随在 `src/main.rs::track_doubao`（界面读数、确认卡判定、后台未确认收尾）
  与 `src/uia.rs`（快照采集）；纯推送适配器在 `src/doubao.rs`，不碰加密数据库。
- DeepSeek Harness 读缓存判定在 `src/dsh.rs`（`recent_sessions` / `parse_session` / `classify` / `activity`，纯函数带单测）；
  主循环的 6 秒采样与状态指纹在 `main.rs::track_dsh`，进程判定在 `dsh_running`。
- opencode 读库判定在 `src/opencode.rs`（`recent_sessions` / `pending_permissions` / `classify`，
  纯函数带单测）；`context_used` 取最后一条助手消息的 token 口径，`last_activity` 取最近工具调用，
  `last_assistant_text` 取总结正文；主循环里的 10 秒采样、状态指纹与进程存活判定在
  `main.rs::track_opencode` / `opencode_running`。
- Web 后台在 `src/web.rs`（零第三方 HTTP 依赖、内嵌守护、只绑 127.0.0.1），页面样式与交互在
  `src/web_page.html`（两列按键说明、深浅主题、四只 Agent 分色）。
- 语音链路在 `src/voice.rs`，转写进程脚本见 `scripts/asr_worker.py`。
- 发版：改 `Cargo.toml` 的 `version` 与 `description`，**同时改 README 里三处**（元信息行的
  `vX.Y.Z`、快速开始与完整部署里的下载文件名）→ 提交 → `git tag vX.Y.Z` →
  上传 exe 与 `SHA256SUMS.txt`。漏改文件名会让新用户照着文档去下载一个不存在的文件。

### 接入一只新 Agent

以 opencode 这次为例，按顺序动这几处（每处都有对应的测试或后台字段，漏一处就会出现
「状态读到了但屏上没有」）：

1. **采集**：`src/<agent>.rs` 只读数据源（会话文件、界面快照或本地库），把「在工作 / 等确认 /
   完成 / 出错 / 打断」判成 `Status`，纯函数 + 单测（时间戳单位最容易翻车）。
2. **接主循环**：`main.rs` 里加 `track_<agent>`：状态指纹（`状态|detail|是否有总结`）、采样间隔
   （库大就 10 秒，别跟豆包 2 秒一拍）、待命循环也要调、退出条件加 `*_running()`；
   长时间不写库的通道要按**进程名**判存活，别只看文件 mtime。
3. **模型与排序**：`model.rs::default_agent_profile` 给默认名字与皮肤，`agent_lines` 的
   source 列表与排序里加它。
4. **布局**：`layout.rs` 三行档位已经压到 1 倍点阵；第四只起要重新量行高与字号。
5. **造型**：`sprite.rs` 新增 `Skin` 变体，`fits` / `owner` 只放它自己；**照官方图标或既有
   形象新画，不复用已有造型**（理由见[十套造型](#十套造型)）。
6. **后台与接口**：`web_page.html` 的 `AGENTS`、`web.rs` 的 `/api/agents` 与
   `/api/skins` 的 `agents` 字段。
7. **文档与版本**：README 的多 Agent 段与读什么表、USAGE 的状态来源与命令表、
   `docs/CHANGELOG.md`，再升版本号。
8. **测试**：判定单测、`every_skin_and_state_stays_within_element_budget`（元素上限 150）、
   造型归属断言；四只同屏再用 `preview` 看一次有没有叠图。

## 许可

MIT。设备通道使用 [zectrix-local-push-sdk](https://github.com/itopinion/zectrix-local-push-sdk) 0.2.0（MIT）。
本仓库不复制、不修改、不携带 SDK 与固件；固件升级请按官方指引自行操作。
