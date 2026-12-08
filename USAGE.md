# AI桌搭（ai-desktop-pet）— 使用说明

[ZECTRIX Note 4](https://wiki.zectrix.com/) 400×300 墨水屏像素宠物，WorkBuddy、豆包工作、opencode、DeepSeek Harness 四只 Agent 同屏。

**第一次安装先按 [README 的快速开始](README.md#快速开始) 走一遍**（下载 → 双击，或 `init` → 验收四行），
装不上时看 [README 的前置条件与排错](README.md#前置条件与常见坑)。这份文档是完整命令与行为细节，供查阅。

## 与上游的差异

复用 [zectrix-agent-pet](https://github.com/itopinion/zectrix-agent-pet) 0.3.4（MIT）的
状态模型、400×300 布局与提示音逻辑，做了几处本机化替换：

| 上游（Hub 版） | 本机版（ai-desktop-pet） |
|---|---|
| ZECTRIX Hub 负责渲染/连接/音频 | 直接用 [zectrix-local-push-sdk](https://github.com/itopinion/zectrix-local-push-sdk) 局域网直连 |
| 读取 `~/.codex/sessions` 跟随 Codex | 读取 `~/.workbuddy` 跟随 **WorkBuddy**；豆包工作按界面读数自动跟随，也可显式推送；**opencode** 只读本地库，CLI 与桌面端一起跟 |
| macOS aarch64 | Windows x64（本机验证） |
| 单宠物轮播 | 四 Agent 同屏，在跑的在上，结束的让位；多只同时跑时宠物压到 1 倍点阵 |
| 无配置界面 | 内嵌 Web 管理后台（127.0.0.1:18765） |

## 状态来源（WorkBuddy）

WorkBuddy 只读三处本机数据，全部只取元数据，**不读取、不保存、不上传对话正文、推理、工具参数或代码**：

| 来源 | 取什么 |
|---|---|
| `%USERPROFILE%\.workbuddy\projects\<项目>\<会话>.jsonl` | 轮次开始、`AskUserQuestion`/`ExitPlanMode`、助手消息状态、工具名（用于「正在干什么」） |
| `%USERPROFILE%\.workbuddy\logs\main.log` | `[TaskNotify] pending/completed`：提问与**权限确认卡**的权威信号 |
| `%USERPROFILE%\.workbuddy\workbuddy.db` | `sessions`（侧边栏会话名）、`session_usage`（上下文占用） |

豆包工作另走一条独立通道（详见 [四 Agent 同屏](#四-agent-同屏) 与
[豆包状态来源](#豆包状态来源)）：自动跟随靠读豆包界面（计时按钮、阶段文案、确认卡按钮），
另可显式推送会话名/状态/标题。界面读不到的后台会话标「未确认」并限时退场。
**不读加密的 `messages.db`，不读对话正文。**
opencode 只读本地会话库（`session_v2` / `permission` / `session_message` / `session_part`），判据见
[opencode 状态来源](#opencode-状态来源)，CLI 与桌面端同跟，不读界面；只在总结与活动摘要两处读极短正文片段。
DeepSeek Harness 只读本地投影缓存（会话 JSON），判据见 [DeepSeek Harness 状态来源](#dsh-状态来源)，桌面端与 CLI 同跟，
不读事件日志、不写 DeepSeek Harness 目录；同样只在总结与活动摘要两处读极短正文片段。

状态映射（只认明确记录，不做推测）：

- 用户新轮次 → `正在工作`；普通文本提问、失败的工具调用都不会被猜成等待或失败
- 有未答复的 `AskUserQuestion` / `ExitPlanMode` → `等你处理`
- 主进程登记 pending（question / permission）→ `等你处理`，与侧边栏「待确认」徽章同源
- 会话尾部是已完成（completed）的助手消息、且静默 8 秒 → `任务完成`
- 助手消息被中断 → `已停止`
- 超过 15 分钟无更新 → `状态待确认`（绝不自动判成功）

## 四 Agent 同屏

### 画面规则

- WorkBuddy、豆包工作与 opencode 同屏，**不轮播、不分页**。只剩一只时用「AI 工作搭子」
  单任务版式（大标题、状态、任务标题、当前实施状态）；两只及以上用错开布局；
  多只同时跑时宠物降到 1 倍点阵、标题降一号字，行高压到 60 来像素仍不互相压。
- **排序**：有任务在跑（`working` / `waiting`）的 Agent 在上；和 OS 窗口焦点无关。
  多个都在跑时按最近更新时间；都不跑时固定 WorkBuddy → 豆包 → opencode。
- **结束的另一只立即让位**：只要有任意 Agent 在干活，已经完成的那个不占行。
  都没有活跃任务时才留最近一条终态兜底（总结入口还要靠它），超过 10 分钟退场。
- **抗闪烁**：活动文字（`detail`）只有在内容真的变化时才引起重绘；状态、标题、
  Agent 名和自定义角标也会触发。工作态「当前实施状态」最多两行、宽度收在宠物左侧，
  左下角是该会话的 Context 用量与百分比（与 opencode 侧栏同口径）。
- **极端情况**：同一 Agent 的多个活跃任务逐行压缩显示（豆包最多 2 行：当前 + 后台未确认），
  屏幕上最多 3 行，其余折叠为"另有 N 个 Agent"。

### 豆包状态来源

豆包工作的 `messages.db` 是加密的（有 `db-newkey-mark`，文件头不是 SQLite），
底层日志只有 SDK 调用记录，**都拿不到任务状态**。但对话正文其实在 UIA 树里
（实测 300+ 节点），只有窗口最小化时整棵树会塌缩到只剩边框（14 个节点）。
所以状态全从界面读，挑的是**长期稳定**的几类节点：

- **计时按钮**：每轮回答头部的 `已处理 4 分 27 秒`（本轮在跑）/ `共用时 1 分 31 秒`
  （本轮已结束），压成分钟级当用时文案。
- **阶段文案**：`继续处理任务中`、`正在思考`、`正在执行` 等白名单。
- **确认卡**：界面上同时出现「允许」「拒绝」两个按钮 → 判为等你确认。
  比阶段词可靠，且优先于计时按钮（确认卡挂着时计时还停在「已处理」）。

判定优先级是**界面读数优先于节点数涨落**。切标签会让节点数跳变，所以会话名一变就重置基线。
节点数只在快照读不到（窗口最小化）时作退路：涨 5 个以上记 working，不再涨记 done。
**不看你有没有动键鼠**：开着豆包打字没发、翻历史都不算任务。

**后台会话的边界**：豆包所有会话共用一个窗口、一棵树，切走的会话只剩侧边栏一行名字，
读不到状态。这类记录标成「后台运行 · 未确认」，最多保留 30 分钟，超过退场；
角标文案改成「后台运行」，多任务行标「（后台）」。读数里若已经是 `共用时…`，直接补完成。

- **待命也跟**：守护交还设备后的待命循环同样采样豆包界面，否则从豆包起任务
  永远等不到「该占用」的信号。只开豆包、不开 WorkBuddy 也能占用设备。
- **手动推送**：写入 `%LOCALAPPDATA%\zectrix-ai-desktop-pet\doubao-inbox.json`，
  优先级与自动跟随相同——谁后写谁生效。适合脚本化场景。

推送方式一（CLI）：

```bat
ai-desktop-pet doubao push --session chat-1 --status working --title "整理资料"
ai-desktop-pet doubao push --session chat-1 --status done --title "整理资料"
ai-desktop-pet doubao push --session chat-1 --status interrupted --title "整理资料"
ai-desktop-pet doubao status
```

推送方式二（HTTP）：

```bat
curl -X POST http://127.0.0.1:18765/api/doubao -H "Content-Type: application/json" -d "{"session":"chat-1","status":"working","title":"整理资料"}"
```

`status` 可用值：`working` / `waiting` / `done` / `error` / `stopped` / `interrupted` / `unknown`
（部分别名也接受：`completed`、`canceled`、`aborted` 等，见 `Status::parse`）。
`seq` 省略时用当前 Unix 毫秒；守护只处理 `seq > last_seq` 的推送，重启不重放。

### opencode 状态来源

opencode 的会话库就在本机，CLI 与桌面端写同一份：
`%USERPROFILE%\.local\share\opencode\opencode.db`（SQLite，时间戳是毫秒）。这里不读界面，直接读表：

| 判据 | 结论 | 屏幕文案 |
| --- | --- | --- |
| `permission` 里有该 `project_id` 未处理的行 | 等你处理（优先级最高） | `等待权限：<动作> <对象>` |
| `session_part` 里有没跑完的 `question` 工具（弹选择题等你选） | 等你处理 | 题干原文 + `请回到电脑确认` |
| `session_v2.time_busy > time_idle` | 正在工作 | `已处理 X 分` |
| `time_idle >= time_busy` 且 `idle_outcome=succeeded` | 任务完成 | `共用时 X 分` |
| 同上但 `idle_outcome=failed` | 遇到问题 | `共用时 X 分` |
| 同上但 `idle_outcome=cancelled` / `canceled` | 已打断 | `共用时 X 分` |

`question` 是 opencode 的「问你一句」（选项式确认），它**不写 `permission` 表**，只在
`session_part` 里留一条 `name = "question"` 的 tool part；`status` 不是 `completed`／没有
`time.completed` 就是还挂在那儿。等你选完（`status=completed` + `metadata.answers`）就自动回到工作态。

工作态还会读出**具体在干什么**：从 `session_part` 取最近一次工具调用，翻成「正在执行命令 /
修改文件 / 读取文件 …」，优先取运行中的工具，没有就退回最近一次调用。左下角的 Context 用量
取最近一条有 token 统计的助手消息，按五项 token 之和 ÷ `limit.context` 计算，与 opencode 侧栏一致。
会话完成后取该消息正文作总结，走 WorkBuddy 同一套清理与翻页逻辑。

- **只跟顶层会话**：`parent_id` 非空的是主会话派出去的小工，不单独占屏。
- **窗口**：最近 24 小时有更新的才进来；完成态超过 `idle-grace`（默认 300 秒）不上屏。
- **采样**：10 秒一次（库有几百 MB），只读直连；打不开才复制副本兜底，绝不写这个库。
- **待命也跟**：交还设备后的待命循环同样读库，从 opencode 起任务能被及时抢占。
  「是否还在用」优先看进程（`opencode*`），库文件 90 秒内有写入只作兜底——长思考或慢命令
  期间库不写也不会误判退出。
- **诊断**：`opencode status` 打印库路径、最近 24 小时会话的判定与待批权限。

**桌面端**与 CLI 共用同一个库，因此不需要单独通道；若将来桌面端改成另写一份数据，
按同一套判据加一路即可。

### DeepSeek Harness 状态来源

DeepSeek Harness（DeepSeek Harness）把每个会话的当前状态写在投影缓存里：
`~/.dsh/storages/session_projcache/sessions/<会话 id>.json`（约 7 KB，DeepSeek Harness 来一条事件就重写一次）。
程序每 6 秒读一次，只读 JSON，不读压缩事件日志、不写 DeepSeek Harness 任何目录。可用 `DSH_HOME` 指向另一套安装。

| 判据 | 结论 | 屏幕文案 |
| --- | --- | --- |
| `userQuestions` 有活跃提问 | 等你处理（优先级最高） | `等待你的回答` |
| `approvalState.turnOpen` / `turnBoundary` 成立，且有 `openStep` / `pendingCalls` 或缓存很新 | 正在工作 | `已处理 X 分` + 活动摘要 |
| `turnOpen` 成立但缓存已旧、又没有在飞的调用 | 状态待确认 | `上一轮没有收尾` |
| 一轮已收尾，`ending` 含 abort/cancel | 已打断 | `共用时 X 分` |
| 一轮已收尾，`ending` 含 error/fail 或 `goal.failure` | 遇到问题 | `共用时 X 分` |
| 一轮正常收尾 | 任务完成 | `共用时 X 分` + 总结 |

- **活动摘要**：`pendingCalls` / `openStep` 翻成「正在执行 2 个工具」「等待模型响应」「生成回复中」。
- **左下角**：`contextPressure.surfaceTokens / contextWindow`，与 DeepSeek Harness 界面占比同口径。
- **总结**：取 `turnOutline` 最近一轮的助手正文，走 WorkBuddy 同一套清理与翻页。
- **进程**：桌面端叫 `DeepSeek Harness.exe`，认不到时退回缓存 90 秒内有写入。
- **诊断**：`dsh status` 打印缓存目录、最近 24 小时会话判定与是否活跃。

### 本地预览

```bat
ai-desktop-pet preview --demo-multi --out out/multi-preview.png
ai-desktop-pet preview --demo-multi --scene
```

`--demo-multi` 只在内存里注入三条**虚构**示例任务（三只 Agent 各一条），
不碰真实会话、不写 state.json；它是三行版式的固定样张，用来生成 README 里的 `docs/three-agents.png`。
`preview --summary <页码>` 直出总结页，`preview --skin <id>` 临时换造型（不落盘）。

## Web 管理后台

守护进程内嵌一个只监听 `127.0.0.1:18765` 的 HTTP 服务：不新增进程、不开控制台窗口，
和守护同生共死。端口被占用只警告，不影响跟随。

```bat
ai-desktop-pet web                     :: 单独启动（默认 18765）
ai-desktop-pet web --port 18766        :: 换端口
ai-desktop-pet watch --web-port 0      :: 守护里关闭后台
```

浏览器打开 `http://127.0.0.1:18765/`，页面分四区（顶栏使用 ZECTRIX 官方 logo）：

| 分区 | 内容 |
| --- | --- |
| 总览 | 设备屏幕镜像（每秒刷新、暂停、快照、放大）、本地服务 / 云端 API / 目标设备 / 自动推送状态、四只 Agent 摘要、快速推当前画面 |
| 推送中心 | 标题+正文 / 纯文本 / 当前画面三种即时推送；图片卡片（微信读书 / B 站数据 / 时钟待办）；自动推送规则（完成 / 等你处理）；页面管理（pageId 1–5 或全部删除）；最近 30 条推送历史 |
| Agent 与外观 | 每只宠物独立选皮肤、改名称、单独开关显示。皮肤带缩略图，且**按归属过滤**：WorkBuddy 七只猫（默认 `sprout` 星芽喵），豆包 `doubao`，opencode `opencode` / `opencode-bot` 码耳，DeepSeek Harness 两套鲸鱼 |
| 设置 | 极趣云 API Key / 设备 ID / 抖动算法、**开机随启开关**；可从云端拉取设备列表直接选用。**不设「推送通道」「默认页」**——通道按是否配了 Key 自动走，页号由每张卡片自己带 |

显示字段（在 Agent 与外观区）：花絮短语、上下文与 token、看总结提示；状态文案可覆盖七种状态；其他含跟随 / 动画 / 提示音 / 总结开关、音量、闲置隐藏。主题深浅切换，偏好存浏览器本地。

### 图片卡片

在总览区点开对应卡片，设置就在卡片面板里；两张卡片各自保存一套配置，互不干扰。

**微信读书卡片**

- 在 `weread.qq.com/r/weread-skills` 获取 `wrk-` 开头的 API Key，填入「微信读书 Key」。
- 程序每 `every_minutes` 分钟调 `POST https://i.weread.qq.com/api/agent/gateway`（`api_name=/readdata/detail`, `mode=weekly|monthly|overall|annually`, 带 `skill_version`）拉取数据，本地生成 400×300 PNG 并推送。
- **统计周期由样式决定，没有单独的「统计周期」设置项**：周概览=`weekly`、月度统计=`monthly`（最近 15 天）、偏好画像与统计汇总=`overall`（全周期，本周通常没数据）。
- 时长字段按**秒**处理：`totalReadTime` → 周期总分钟，`readTimes` 分桶 → 柱状图，`readLongest` → 在读进度条，`compare` → 环比百分比。
- 四种样式：**周概览**（今日/本周时长 + 一周柱状图 + 最近正在读的两本书进度）、**月度统计**（累计/天数/日均/环比 + 最近 15 天日桶）、**偏好画像**（分类条形 + 偏好时段，全周期）、**统计汇总**（总时长 + 读过/读完/阅读天数/笔记/字数，全周期）。
- 月度统计的「最近 15 天」：网关只支持自然月，程序会连拉本月 + 上月（`baseTime`），按 `readTimes` 的天时间戳切出最近 15 天，总量/天数/日均都按这 15 天重算——月初也不会只剩 1 天；上月拉取失败则退回本月数据补 0 桶。
- **未配置 Key 时也能用**：自动生成该样式的示例数据，卡片角落有黑底白字圆角胶囊「demo」角标，切换样式会立即换一套示例内容，不会误当成真实数据。填好 Key 后再生成就是真实数据。
- 月度统计的柱状图有 15 根柱子，下方隔一根标一个**真实日号**（跨月时如 17、19…31、1），数字落在柱子正中间；卡片上不再写「最近 15 天 / 全周期」这类周期说明，样式本身已说明口径。
- **预览只读上次数据**：打开卡片、切换页面、切样式都不会重新拉上游 API，显示的是定时任务上次生成并推到设备的那张图，时间和设备一致；下方会注明「显示 <时间> 拉取的数据」。
- 填好 Key / SESSDATA 后点「手动刷新数据」才会重新拉取并更新预览（30 秒内连点会被节流，防止频繁请求被上游封 IP）；手动刷新**不会**推设备，要同步请再点「推送到设备」。
- **Key 只需填一次**：卡片面板不回显已保存的 Key（和云端 API Key 同一套脱敏），输入框留空＝保持原值，输入 `__CLEAR__` 才清空；面板上会显示「Key 已保存」。生成结果里服务端会带回 `demo` 标记，不会再因为输入框是空的就误报「示例数据」。
- 也可切换「本地 JSON 文件 / HTTP URL」用自定义数据。

**B 站数据卡片**

- 只需要 Cookie 里的 `SESSDATA`：浏览器登录 B 站后，开发者工具 → Application → Cookies → `bilibili.com` → `SESSDATA`。
- 两个接口，都只带这个 Cookie、不需要 WBI 签名：`GET https://api.bilibili.com/x/web-interface/nav`（`data.uname` 昵称、`data.face` 头像）、`GET https://member.bilibili.com/x/web/index/stat`（`data.total_fans/like/coin/share/reply`）。
- 版式：左上**圆形头像**（跟网站一致，位图抖动成 1-bit）+ 昵称 + 「B 站」；中间「粉丝数」标签与 56px 粗体大数字，右侧写「较前日 ▲N / ▼N」；下半部分播放 / 获赞 / 投币 / 转发 / 评论五项平分宽度（一万以上用「万 / 亿」缩写），每项上方各有一行较前日增减；右下角写这次拉取的时间。
- **默认每小时更新一次**（更新频率填 60）；卡片上的时间就是最近一次拉取时间。
- 增减分两个节奏，跟 B 站自己的更新方式一致：
  - **粉丝数**是实时的，每次拉取都和上一个自然日比，涨了立刻能在卡上看到；
  - **五项累计**（播放/获赞/投币/转发/评论）在 B 站是**按天结算**的，每天 12 点才把前一天的终值
    写进 `total_*`。所以这五项的上方增减只在**结算后**变一次，中午之前一直沿用上一次结算的数字，
    不会中午前后乱跳。
- 增量优先用接口自己的 `incr_click / inc_like / inc_coin / inc_share / incr_reply`（就是 B 站后台那个
  昨日增量）；接口没给时才退回两天快照相减。两者都是 0 才显示「持平」，否则一定是 ▲ / ▼。
- 每张卡片保存最近 7 天的六项数据（含累计播放），同一天多次刷新只覆盖当天值；
  还没攒到前日时退化为「较上次」。
- 头像下载失败不会让整张卡失败：退化成浅灰圆底，头像位仍然对齐。
- `code != 0` 时直接报错（例如 `-101 账号未登录` / SESSDATA 过期），不会静默显示 0 粉丝。
- **SESSDATA 只存本机**，面板不回显；留空保存＝保持原值、输入 `__CLEAR__` 才清空。
- 未配置时显示带 `demo` 角标的示例数据，方便先看版式。

**时钟与待办卡片**

- 独立渲染大字时间、日期和今日待办，不读取也不显示微信读书 Key / 样式 / 周期 / 数据源。
- 待办数据来自云端 API；未配置时显示中性占位项，卡片角落同样标「demo」。
- 面板里只有「定时自动更新 / 更新频率 / 目标页」这几项，与微信读书卡片完全隔离。

### 极趣云开放 API

在设置里填 API Key（`zt_...`）和设备 ID 后即可走云端通道；Key 只写本机 `state.json`，不进日志。API Key 在 cloud.zectrix.com → 开放 API → 创建。

**脱敏**：后台不回填 Key（输入框留空），`GET /api/cloud` 只返回 `api_key_configured`、不含 Key 明文；页面只显示「已配置 / 未配置」。保存时留空＝保持原 Key，输入 `__CLEAR__` 才清空。

- **通道**：没有「仅局域网 / 仅云端 / 双发」这种设置项。本机直连始终可用；配了 API Key 就同时走云端，两个通道各自独立，互不排斥。
- **页号**：没有全局「默认页」。推送中心每次推送可临时填 1–5，卡片在推送中心里单独设自己的页号，自动摘要用临时页。
- **即时推送**：推送中心填标题正文 / 文本 / 选当前画面；pageId 1–5 会持久化到设备。
- **自动推送**：任务完成、需要你操作时把摘要推到云端；用 `announced` 指纹去重，同一状态只推一次。
- **接口**：`/api/cloud`（GET/POST 配置）、`/api/cloud/devices`（列设备）、`/api/cloud/push`（POST 推送）、`/api/cloud/page`（POST 删页面）。

接口（均为本机）：

| 方法 | 路径 | 用途 |
| --- | --- | --- |
| `GET` | `/api/config` | 读当前 Settings |
| `POST` | `/api/config` | 局部更新配置（只提交要改的字段） |
| `GET` | `/api/agents` | 看四只 Agent 的当前展示配置与字段开关 |
| `GET` | `/api/skins` | 全部造型（含 `owner`：属于哪个 Agent；`agents`：哪几只 Agent 能用） |
| `GET` | `/screen.png` | 按 `state.json` 现画设备当前画面，用于后台预览 |
| `POST` | `/api/doubao` | 推一条豆包状态（脚本集成用；后台不提供手动入口） |
| `GET` / `POST` | `/api/cloud` | 读 / 写极趣云配置（本机 state.json） |
| `GET` | `/api/cloud/devices` | 从云端拉取设备列表 |
| `POST` | `/api/cloud/push` | 云端推送（kind: structured / text / screen） |
| `POST` | `/api/cloud/page` | 删除云端页面 |
| `GET` | `/logo.png` | ZECTRIX 官方 logo |
| `GET` | `/api/health` | 健康检查 |

配置写进 `state.json`，守护每帧读回（见 `main.rs::disk_settings`），**无需重启**。
`skin set` 与设备长按换肤只改 WorkBuddy 的皮肤，豆包与 opencode 的皮肤在后台改。

## 构建

只在想改代码或自己出包时才需要；**只想用的话直接下 Release 的 exe，跳过本节**。

```powershell
cd ai-desktop-pet
$env:CMAKE_POLICY_VERSION_MINIMUM = '3.5'
cargo test  --locked --release      # 单元 + 集成；1 项需真机，ignored
cargo build --locked --release
```

依赖：Rust（MSVC）、CMake、VS C++ Build Tools（SDK 的原生 Opus 需要）；系统字体
`C:\Windows\Fonts\msyh.ttc` / `msyhbd.ttc`（渲染中文）。SDK 以路径依赖引用同级的
官方克隆（`../zectrix-local-push-sdk`），本项目不复制、不修改它——两个仓库必须并排，
只克隆本仓库会编译失败。

## 常用命令

```bat
ai-desktop-pet                                    不带参数＝安装并打开后台（双击 exe 走这条）
ai-desktop-pet help                               打印完整命令列表
ai-desktop-pet init                               首次引导：检查配置 → 连设备 → 预览 → 确认推送 → 自启
ai-desktop-pet sessions                           列出本机会话及推导状态（诊断）
ai-desktop-pet skin list|set <id>|current         查看/切换 WorkBuddy 造型（守护下一帧生效）
                                                 设备上长按上/下键也能换：短按诊断用翻任务、长按换造型
                                                 豆包、opencode 造型在 Web 后台单独选
ai-desktop-pet web [--port 18766]                 启动 Web 管理后台（守护默认自动启动，只绑 127.0.0.1:18765）
ai-desktop-pet doubao push --session <id>         推一条豆包状态：--status working|done|interrupted
                      --status <状态> [--title 标题]
ai-desktop-pet doubao status                      看豆包推送队列、界面快照与会话识别结果
ai-desktop-pet opencode status                    看 opencode 库路径、24 小时内会话判定与待批权限
ai-desktop-pet dsh status                         看 DeepSeek Harness 缓存目录、24 小时内会话判定与是否活跃
ai-desktop-pet preview --demo-multi               本地渲染三 Agent 同屏预览（三条虚构示例任务）
ai-desktop-pet summary on|off|show                任务完成后翻页看总结（默认开）；off 不读正文
                                                 show 重新扫一次会话并打印分页结果
ai-desktop-pet voice doctor [--wav 路径]          语音自检：解释器/脚本/模型就绪耗时，可试转一段
ai-desktop-pet voice say --wav 路径               只转写一段 WAV，看识别结果与耗时
ai-desktop-pet voice paste --text "..." [--send]  只测投递：粘到输入框（默认不回车）
ai-desktop-pet voice targets|windows|focus        诊断：候选投递会话 / 可见的 WorkBuddy 窗口 / 能否抢到前台
ai-desktop-pet voice preview [--two] [--out 路径] 本地渲染语音确认页，不连设备（调版式/出文档图）
ai-desktop-pet preview [--demo waiting] [--session <会话ID>] [--skin <id>] [--summary <页码>] [--out 路径]
                                                 渲染 400×300 预览 PNG，不连设备；
                                                 --session 只看指定会话（不落盘）
ai-desktop-pet scene [--demo 状态]                打印布局 JSON（调试版式）
ai-desktop-pet check  --target 192.168.1.100      核对设备（型号/电量/信号），不推画面
ai-desktop-pet sound  --status waiting|done       只播一次提示音（--volume 0-100）
ai-desktop-pet push   [--demo 状态] [--format gray16|gray4|mono]
                                                 单次推送后立即断开
ai-desktop-pet run    [--standby] [--volume 0-100] [--no-sound] [--no-animation]
                                                 常驻：跟随状态、按键翻页、提示音
ai-desktop-pet watch  [--idle-grace 300]          守护：待命不占设备，有任务才占用（推荐日常）
ai-desktop-pet supervise                          看门狗：常驻，守护不在就补一份（登录自启跑的就是它）
ai-desktop-pet ensure  [--verbose]                一次性检查：守护不在就拉起（幂等）
ai-desktop-pet autostart on|off|status            登录自启；on 会装副本、起看门狗、立即生效
ai-desktop-pet where                              配置与输出路径
ai-desktop-pet forget                             删除本机状态缓存
```

- 设备与电脑需同一局域网，设备上开启「设置 → 网络同步 → **待机保持 Wi-Fi**」。
- `--demo` 的演示画面右上角标注「演示」、底栏显示「演示数据」，不写入任务历史，
  也不代表真实任务进度。
- `--format` 默认 `gray16`（16 级灰阶）；`gray4`、`mono` 刷新更快但细节更少。

## 换造型

十二套造型，一只 Agent 一套形象。WorkBuddy 的七只猫共用表情与状态符，只换帽子/服装/道具：`sprout` 星芽喵（默认，星星耳 + 头顶小芽 + 圆手）、`pixel` 像素喵（针织帽 + 光剑圆盾）、
`abacus` 金算喵（兜帽 + 算盘账本）、`fortune` 暴富喵（黑金外套 + 金条公文包）、
`astro` 星际喵（白色宇航服 + 猫爪旗）、`lens` 镜头喵（毛线帽 + 条纹衫背带裤 + 旁轴相机）、
`latte` 拿铁喵（针织帽 + 围巾马甲 + 一杯手冲）；`doubao` 小豆（齐肩棕发 + 小芽发夹 + 黑外套与绿领带）是豆包专属；
`opencode` 小码是 opencode 专属，照它的应用图标画的方块码灵——黑色圆角方块、两像素粗的白框、
框内黑屏跑 `>` 与光标，胸口缩印同款白框。后两套都不在猫的循环里。`skin list` 看全部，`skin set astro` 或
`skin set 星际喵` 切换，`skin current` 查当前。`skin set doubao` / `skin set opencode` 会被拒绝——
那是各自 Agent 的造型，只能去 Web 后台按 Agent 给它选。

选中值存在 `state.json` 的 `model.settings.pet_skin`，并同步到
`model.settings.agents["workbuddy"].skin`（同屏布局读的是后者）。守护每帧从磁盘读一次，
所以换肤**不用重启守护、不用重新 `autostart on`**。旧配置没有这个字段时默认 `pixel`。

v0.6.0 起豆包有独立造型「小豆」（`doubao`）：照官方形象画的拟人助手——齐肩棕发、
小芽发夹、黑色连帽外套、白衬衫领口与绿领带、百褶裙和黑白球鞋。CLI 与设备按键只改 WorkBuddy 的皮肤；
给豆包换装请打开 Web 后台 → Agent 外观 → doubao → 皮肤。四套皮肤（WorkBuddy 的六只猫、
豆包、opencode、DeepSeek Harness）互不影响，也都不会被对方的操作覆盖。

v0.6.19 起 opencode 有独立造型「小码」（`opencode`）：不借猫、不加装饰，直接按它的应用图标
（黑方块 + 白框 + 深色屏）画；状态全靠屏幕里的符号表达——工作时 `>` 与闪动的光标、
等待时问号、完成时一个勾、被打断时熄成一条线。同样在 Web 后台 → Agent 外观 → opencode 里选。
v0.6.20 把白框与胸标加粗到两像素，屏幕里补了底部代码行、完成星光、出错汗滴和胸口指示灯，
多只同屏缩到 1 倍点阵时轮廓也不再丢。

DeepSeek Harness 有独立造型「鲸鱼娘」（`whale`）：蓝发女仆，白色荷叶头箍与侧蝴蝶结，
白围裙上画鲸鱼标志、裙后露出分叉鲸尾，头顶是中空呆毛环，六种状态各有表情。
它不借用猫骨架，也不在设备长按循环里；换装走 Web 后台 → Agent 外观 → dsh。

DeepSeek Harness 还有第二套「像素鲸」（`pixel-whale`）：照 [dsh-TUI](https://github.com/ccch1mneyyy/dsh-TUI) 官方
`plugin-icon.svg` 逐格复刻的横向胖鲸鱼，深蓝描边、亮蓝身体、白肚皮、右端上翘的分叉双柱尾、左上三颗气泡，
六种状态只改眼睛和嘴角。两套都只归 dsh，`skin set whale` / `skin set pixel-whale` 会被归属校验拒绝，请在 Web 后台选择。

想临时试看而不改设置：`preview --demo working --skin fortune --out .\fortune.png`，
`push` / `run` 同样接受 `--skin`。

## 设备占用策略

一台设备同一时刻只允许一个连接，所以守护按任务开关设备：

- **守护本身也只能有一份**。Windows 用命名互斥体（`Local\zectrix-ai-desktop-pet-daemon`）
  抢占，第二份启动即退出并打印「已有守护在跑」。以前是「读锁文件 → 写锁文件」两步，
  没有原子性：`ensure` 拉起守护的同一秒，看门狗的第一拍也会拉一份，两份都读到空锁、
  都继续跑——两份守护共用一台设备只能互相抢连接，屏幕上就是「连上又断开」，
  日志里刷满「设备忙碌，稍后重试」。

| 阶段 | 守护在做什么 | 设备 |
|---|---|---|
| 四只 Agent 都没开 | 每 5 秒看一眼进程/窗口/缓存，不碰设备 | 完全空闲 |
| 待命（已开、无任务） | 只读会话文件 + 采样豆包界面与 opencode 库推断状态，**不连接** | 完全空闲 |
| 有任务在跑（工作） | 连接、推送、翻页、响铃 | 被占用 |
| 等你确认 / 等你回答 | 保持连接，画面停在等待页，响一次提示音 | 被占用（直到处理完） |
| 一轮答完（完成） | 再守 `idle_grace` 秒（默认 300） | 期内占用，期满交还 |

- **待命也采样豆包与 opencode**：它们的任务不写 WorkBuddy 会话文件，只跟 WorkBuddy
  的话，设备交还后从这两只起任务永远等不到「该占用」的信号。待命循环同样跟随它们，
  只开其中任意一只也能占用；opencode 的存活判定以进程名为准。
- **「等你确认」一直占用**：确认卡、提问都是在等人回电脑，设备就是这条通知的出口。
  旧版把它当「等下一句」，5 分钟就交还，结果确认还挂着、屏幕却断了，新记录又把它
  拉回来，反复连接/断开。
- 一轮答完（完成）后 5 分钟内没有新会话才交还，给连续追问留无缝衔接；
  墨水屏断电后保留最后一帧，所以交还设备不会让完成画面消失。
- 释放前还会确认「正在跟随的会话文件 30 秒内没再增长」，避免在对方还写着日志时
  把连接撤掉；释放后只有真的出现新记录才重连。
- `--idle-grace 120` 改宽限；`0` 表示任务一结束就交还。值存进 `state.json`。
- 还在跑（工作）的任务连续占用；这类任务静默超过 15 分钟按「状态待确认」同样交还。
  等待确认的任务不参与「状态待确认」降级——它不会自己往前走，但一直有效。
- 设备休眠导致的 `Timeout` 断开，只在任务仍活跃时按 15 秒步长退避重连，连续失败 5 次停下，
  等下一个任务再试，不与别的程序抢设备。
- 手动 `run` 默认一直占着（便于调试），加 `--standby` 才有交还行为。
- **定时任务（后台自动化）不占设备**：调度器发起的会话（`sessions.is_background_automation = 1`）
  整条不上屏、不算任务，已上屏的会在下一拍退场。它们按计划反复运行，若当普通任务跟随，
  设备会被长期占着交还不了；代价是这类会话的确认卡同样不提醒，定时任务要写成无人值守能自己跑完。

## 自动跟随

**首次部署的最后一步就是它**：不执行 `autostart on`，程序只在手动 `push` / `run` 时才有画面，
关掉终端就停了，设备不会跟着 WorkBuddy 更新。

```bat
ai-desktop-pet autostart on --target 192.168.1.100
```

它做五件事：

1. 把当前 exe 复制到 `%LOCALAPPDATA%\zectrix-ai-desktop-pet\bin\ai-desktop-pet.exe`，
   自启项指向这份**副本**而不是构建目录（`cargo clean` 不会把它弄丢）
2. 在 `%APPDATA%\...\Startup\zectrix-ai-desktop-pet.vbs` 放自启项，隐藏窗口启动 `supervise`
3. 注册计划任务 `zectrix-ai-desktop-pet`（每分钟跑一次 `supervise`，已在跑则忽略），
   让常驻进程由任务计划服务创建——这样它不属于 WorkBuddy 给 hook 建的作业对象，
   不会随回合结束被一起清掉。注册失败会明确打印，见下文
4. 立刻拉起看门狗（不必等下次登录），看门狗再拉起守护，有任务就开始推送
5. 把目标 IP 存进 `state.json`；`--target` 可省略，第一次连接时自动发现并记住地址

**为什么登录项拉起的是看门狗、不是守护本身**：启动文件夹每次登录只执行一次。守护被
任务管理器结束、被新版本覆盖、或者登录项装好之后根本没重新登录过，都会出现「WorkBuddy
在跑、设备却没人推」——而且没有任何东西会把它补回来。所以常驻的是看门狗：

- 看门狗每 10 秒看一眼守护的心跳（`daemon.hb`，守护每 5 秒写一次）
- 心跳过期就重新拉起守护，实测**杀掉守护后约 20 秒自动恢复**
- 守护自己写 `daemon.lock`（PID）做单实例，两份同时被拉起时后来者退出

`autostart status` 会分别报看门狗与守护的 PID 和心跳年龄；`autostart off` 先停看门狗
再停守护（顺序反了会被立刻补回来），并移除登录项。

装好之后，想用副本再调命令，PowerShell 里这样调（cmd 也能用 `cd /d` 后同上写法）：

```powershell
cd "$env:LOCALAPPDATA\zectrix-ai-desktop-pet\bin"
.\ai-desktop-pet.exe autostart status
```

不切目录就得加调用运算符：`& "$env:LOCALAPPDATA\zectrix-ai-desktop-pet\bin\ai-desktop-pet.exe" autostart on`。
`"%LOCALAPPDATA%\...\ai-desktop-pet.exe" autostart on` 这种 cmd 写法在 PowerShell 里会报
「表达式或语句中包含意外的标记」——PowerShell 把带引号的路径当字符串，不是命令。

推送节流：每 2 秒扫一次会话，只有状态、标题、进度或选中项真的变了才刷屏；
没有变化一帧都不发。`animation` 关闭时画面完全静止，仅状态变化或手动翻页才更新。

## 按键

- `上/下`：多任务时翻页（每页 4 个，末页循环回首页）；≤4 个时选择任务
- `确认`：恢复首页与自动跟随（**不会**批准 Agent 的任何操作）
- 总结页里：`上/下` 翻页，`确认` 退出（末页再按 `下` 也退出）
- 语音确认页里：`上/下` 换投递目标，`确认` 粘贴；**已粘贴时再按 `确认` = 发送**

列表顺序按会话标识固定，心跳和状态更新不会换位；同一会话只显示最新一轮。

## 语音输入

**只在设备被占用时可用**（有任务在跑）：录音必须由设备发起、且全程要持有连接，
空闲时设备已经交还、按键根本到不了程序。所以它不额外抢设备，任务结束就一起消失。

```
长按确认键说话（固件进录音，顶部显示「正在聆听 / 松开结束」）
   ↓ 松手
设备显示「正在识别…」→ 本机转写
   ↓
设备显示：识别文本 + 「→ 会话标题」
   短按确认 = 粘贴（WorkBuddy）或选定会话（opencode），都不发送
   多个会话时短按上/下 = 换投递目标（含 opencode，最多 8 个）
   20 秒无操作 = 丢弃
   ↓ 再短按一次确认
回车发送（WorkBuddy）／ CLI 投递（opencode） → 回到主界面
   45 秒没按第二次 = 放弃发送；WorkBuddy 的文字仍在输入框里
```

- **两步确认，按来源分流**：WorkBuddy 第一次只粘贴，第二次才发送——识别错了还能在电脑上改，
  第二次按确认只发回车、不重新粘贴，所以两段之间改过的字不会被覆盖。opencode 没有可粘贴的
  界面输入框，第一次只锁定目标会话，第二次调用本地 `opencode run --session <会话 id> <文本>`
  直接投递，**不需要窗口在前台、也不会抢焦点**。页面黑条会相应显示「确认键 选定」→「确认键 发送这条消息」。
- **发送的焦点校验**：回车是无差别按键，焦点跑到别的窗口就可能替你在别处确认一个
  对话框。所以发送前要求输入框仍持有键盘焦点（`CurrentHasKeyboardFocus`），
  拿不到就如实报「发送失败：输入框没拿到键盘焦点」而不发。失败不丢草稿，
  点一下 WorkBuddy 再按一次即可。
- **已粘贴后 `上/下` 不再换会话**：文字已经在那个会话的输入框里，换目标只会
  让人以为投到了别处。这时按上下会提示「已粘贴，按确认键发送」。

- **可选会话怎么来的**：正在工作 / 等你确认的排最前，其余按最近活动补，最多 8 个
  （范围是 Watcher 的 12 小时扫描窗口，已答完的会话也能选）。设备上短按上/下切换，
  确认键粘贴。一个都没有才显示「→ 当前窗口」，直接贴到当前输入框。
  查看当前候选：`voice targets`。
- **投递到别的会话**：切会话走 `workbuddy://chat/<基础会话 id>`，等 1.2 秒再粘贴。
  注意 id 必须是基础 UUID——带轮次后缀（`…-u1794204456`）的深链不生效，文字会落回
  原来那个会话。

- **为什么必须在本机转**：设备只提供 16 kHz 单声道 PCM，SDK 没有语音识别，也没有
  「发语音消息」的接口；WorkBuddy 的输入框只接受文字，它自带的语音按钮是渲染进程
  内部功能，外部调不到。所以链路只能是「设备录音 → 本机 whisper → 文字 → 粘贴」。
- **只粘贴不发送、第二次才发**：识别错字还有机会在电脑上改。第一次按确认时先用
  `workbuddy://chat/<id>` 把目标会话切到前台，再写剪贴板 + `Ctrl+V`；第二次只回车。
- **投递不依赖前台**：窗口在副屏、焦点在别的程序时，Windows 会拒绝后台进程抢焦点。
  现在的顺序是「UIA `SetFocus` → 模拟 Alt 解除前台锁定 → 附加输入队列 →
  `SwitchToThisWindow`」，仍失败才退到「直接写输入框的 Value」（仅当框为空，
  不覆盖草稿）。所以副屏也能投。
- **焦点要等，不能只看返回值**：`SetFocus()` 成功只代表请求被接受，Electron 在渲染
  进程里异步接管，紧接着查 `CurrentHasKeyboardFocus` 往往还是 false。现在每 80 ms
  重按一次并复查，最多 1.6 秒——以前第一次按键必然报「输入框没拿到键盘焦点」，
  要按三次才行。
- **识别引擎**：优先 faster-whisper（CTranslate2），模型 `large-v3-turbo`，开 VAD（切掉首尾静音）。
  项目术语用 `initial_prompt` 做弱提示——**不用 faster-whisper 的 hotwords**：实测它会把词表
  硬塞进结果，没说的词也会冒出来；`initial_prompt` 只影响解码倾向，不会凭空造词。
  没装 faster-whisper 时自动回退 openai-whisper。GPU 不可用就退 CPU int8。
- 录音短于 0.4 秒按误触处理；纯噪声会被判成「没语音」而不是回显提示词。
  识别为空且电平很低时按「没听清」处理，提示靠近设备。
- 模型在设备亮起（首次上屏成功）后就后台预热，实测加载 6～7 秒、推理约 1 秒；
  预热完成前松手会等它加载完，之后每段 0.3～1.5 秒出字。首次安装还要下载约 1.5 GB。
  转写进程随守护生命周期存在，不单独常驻。
- 环境自检：`voice doctor [--wav 路径]` —— 打印解释器、脚本、模型、引擎与耗时，
  可顺带试转一段音频。`voice paste --text "..."` 只测投递链路，不录音；
  `voice focus` 只验证能否把窗口抢到前台（不写字）；
  `voice preview --pasted` 渲染「已粘贴待发送」那一版，用于调版式。

## 任务总结

任务完成后可以把 AI 最后那段结论带到设备上翻看。

```
任务完成 → 完成页显示总结的第一行（任务名下面），右下角提示「↓ 看总结」
   ↓ 短按下键
总结页：标题 + 正文 7 行 + 页码
   ↑/↓ 翻页（最多 8 页）
   确认键退出（末页再按 ↓ 也退出）
```

- **取哪一段**：当前轮最后一条 `status=completed` 的助手消息，把 `content` 里的
  `output_text` 块按顺序拼起来。
- **怎么清洗**：去掉标题井号、`**`/`__`/反引号、链接地址（保留链接文字），
  整段丢弃代码块，表格分隔线整行跳过、数据行的竖线换成「 · 」。最后按 1200 字截断——
  400×300 一页 7 行，五页也就 700 字，再长没人翻。
- **不落盘**：`Event.summary` 标了 `#[serde(skip)]`，`state.json` 里没有正文，下一轮开始即清空。
  守护重启后一度不显示（没有缓存），下一次扫描会用新读到的正文刷新一次——同序号事件
  允许用总结刷新，否则升级后旧任务的完成页永远只有「任务已结束」。
- **关闭**：`ai-desktop-pet summary off`。关掉后不读正文，完成页只显示「任务完成」，
  右下角也不提示。`summary show` 可本地预览当前任务的分页结果（会重新扫一次会话）。
- **定时任务不参与**：它们整条不上屏，自然也没有总结页。

## 等待处理时的画面

Agent 提问或权限确认卡在等时，设备显示**题干 + 一条框起来的指引**
「请回到电脑确认」，底部提示变为「设备仅作提示」，并播放提示音。
**不显示选项列表、也没有上下键选择**——设备无法替你点击电脑上的选项
（实测模拟键盘与 UI Automation 都不可行），列出选项只会让人误以为能在设备上选。

### 信号源

1. **`main.log` 的 `[TaskNotify] pending: session=<uuid> kind=permission|question`（唯一可靠）**：
   只在真弹确认卡时写，卡挂着时大约每分钟重发一次。会话在通知之后没有再写记录，
   就说明还停在卡上等人点；写了新记录就是已经放行（WorkBuddy 不写「已解除」，
   只能这样反推）。超过 3 分钟没有再重发，视为卡已散。
2. **会话记录**：写入类工具（`Write`/`Edit`/`mcp__*`）发起后 10 秒还没有结果，
   或 `AskUserQuestion`，直接算等待。
3. **WorkBuddy 的确认卡读不到界面**：实测确认卡不在 Chromium 暴露的可访问性树里——
   同一时刻树里 271 个节点，没有任何卡上的文案（「允许写入」「拒绝」都不出现），所以
   「看界面有没有允许/拒绝按钮」这条路对 WorkBuddy 走不通，只会把真确认压掉。
   豆包相反：它的确认卡按钮就在 UIA 树里，识别方式见上文「豆包状态来源」。
4. **文件写入确认挂在 `Bash` 上**，不是 `Write` 工具：命令会写某个文件时弹
   「允许写入 / 本次会话内始终允许 / 拒绝」。只认写入工具会把这整类确认漏掉。

提示音与「等你处理」一致；确认完成后下一拍（≤2 秒）恢复。

### 为什么设备不能替你「点」电脑上的选项

- 选项卡片只接受鼠标点击。模拟键盘（`keybd_event` 发 Down/Enter）能送达 WorkBuddy 窗口，
  卡片毫无反应（2026-10-22 实测）；
- UI Automation 直接点按控件不可行：本机执行策略禁止 `Add-Type` / 反射加载 UIAutomation；
- 写会话文件「替用户回答」是伪造输入、会污染记录，不做。

## 提示音

- 「等你处理」= 双短音 200 ms，「任务完成」= 上行三连音 220 ms，默认音量 90%。
- **两种 Agent 都响**：WorkBuddy 和豆包走同一个 `announce`。豆包这轮跑完会响完成音，
  弹出允许/拒绝确认卡会响等待音；音量、总开关与提示音指纹都共用一套。
- **单条流上限约 360 ms（固件行为）**：本机 NOTE4（固件 3.7.2）单条播放流只能收 6 帧，
  实测超过 5 帧就返回「处理失败」，与音量、连接延时、发送节奏都无关；SDK 官方
  `examples/play.rs` 的 1 秒正弦同样失败。所以提示音压到 200 ms 左右。想更长只能拆流，
  但流之间设备要 2～6 秒才接受下一条，不划算。
- 只在状态真的变化时响；启动/重连的首扫静默，但若此刻正停在「等你处理」会补响一次。
- 同一条提醒只响一次（指纹存 `state.json` 的 `announced`），设备反复重连不重复吵人。
  豆包的完成指纹用记录序号、等待指纹用确认文案，同一张卡反复上报不会反复响。
- 待命阶段设备还没连上，只把「完成 / 等你确认」用于判定要不要占用，不尝试发声。
- 只想单独测一次：`ai-desktop-pet sound --status waiting|done --volume 0-100`。

## 底部状态栏

- **左下角**：按屏上有几件事切换。两个以上 Agent/任务时显示「前台 · 豆包工作」——就是
  排在最上面那只；只剩一个任务时改成这一轮的 token 消耗「已用 119K tokens」，
  读 `session_usage.used`。设置页的「积分余额」是云端数据、本地无缓存，不显示。
- **右下角**：花絮短语，直接镜像 WorkBuddy 界面此刻显示的那条——准备阶段是状态行的
  「准备中 你在思考大局，我在打磨细节」，出字之后搬到状态气泡里（`已消耗 1.42` 与
  `不再显示` 之间），几秒换一条。这条文案随请求流式下发、只在渲染进程内存里，磁盘上
  没有任何副本，守护用 UI Automation 读主窗口取它：**每次确定要刷新页面时**采一次，
  和这一帧一起推上屏；没有独立的定时轮询——界面自己换了十几条而任务状态没变时，
  设备不跟着闪屏。读不到（窗口最小化、气泡被关掉）时回退到内置 20 条同风格短语轮换。
  注意那个位置偶尔也会显示产品提示（「按需开启连接器…」），设备照实显示——它跟随的
  就是界面文字，不做内容筛选。`ai-desktop-pet quip` 可随时打印当前读到的这一条。

## 数据

`%LOCALAPPDATA%\zectrix-ai-desktop-pet\`：

- `state.json`：设置、最近 100 条任务、设备地址、已提醒指纹；升级保留。
  **不含任何助手回复正文**——总结带 `serde(skip)`，只活在内存里。
- `out\pet-*.png`：`preview` / `init` 渲染的预览图。
- `out\recordings\*.wav`：设备长按确认键录制的音频（16 kHz 单声道 PCM16），只在录音成功时写入。
- `watch.log`：守护进程的输出，**只追加、不自动清理**。长期运行会到几 MB，属正常；
- `supervise.log`：看门狗的输出（由计划任务的隐藏启动器重定向）。两个文件分开是因为
  `cmd >> watch.log` 会独占那个文件，看门狗自己再追加会拿到「另一个程序正在使用」。
  排查完想清空直接删掉，下次启动会自动重建。
- `asr_worker.py`：首次转写时从 exe 释放出来的转写脚本，删掉也会重新释放。
- `bin\ai-desktop-pet.exe`：自启用的副本，`autostart on` 时复制。
- `daemon.hb` / `watchdog.hb` / `daemon.lock`：心跳与单实例锁，用于判断谁在运行；可随时删除。

`state.json` 含设备地址，不要分享。`ai-desktop-pet forget` 只删这一个文件（设置、任务记录、
提醒指纹），不动 exe、日志与录音；要彻底清干净见下一节的卸载步骤。

## 启动 / 停止 / 卸载 / 更新

### 计划任务（v0.4.4 起）

`autostart on` 除了写启动文件夹，还会注册一个计划任务 `zectrix-ai-desktop-pet`：

| 项 | 值 |
|---|---|
| 动作 | `<安装目录>\bin\ai-desktop-pet.exe supervise` |
| 触发 | 每分钟一次 |
| 多实例策略 | 默认 `IgnoreNew`——看门狗已经在跑时，这次触发直接被丢弃，不创建进程 |

**为什么要多这一个任务**：WorkBuddy 执行 UserPromptSubmit hook 时会把它派生的进程放进
一个作业对象（job object），回合结束就整组终止。hook 里跑的 `ensure` 如果直接拉起看门狗，
这份看门狗就活不过一个回合——日志里没有收尾、没有 panic、没有崩溃转储，只有「守护每隔
几分钟消失一次」。由任务计划服务创建进程则不会：父进程是 `svchost`，不属于那个 job。
恢复窗口因此是 1 分钟（触发间隔），而平时不产生任何额外进程。

`ensure` 在被 job 包住时会主动让位，不再拉一份短命的看门狗去占位。判断依据是两个：
`task.installed` 标记文件（注册成功才写）、以及 `IsProcessInJob` 的返回值。

停止与卸载时 `autostart off` 会 `schtasks /end` + `/delete` 并删掉标记；手工清也可以：

```powershell
schtasks /delete /tn zectrix-ai-desktop-pet /f
```

`autostart on` 里的这条 `schtasks` 调用是唯一需要外部程序的一步。如果所在环境禁止调用
`schtasks`（企业策略、或某些终端沙箱），会打印注册失败，此时仍能用，只是回到旧行为：
守护会被 WorkBuddy 的回合清理，由下一次 hook 补。

- **启动**：`ai-desktop-pet watch`（前台跟随，可配 `autostart on` 常驻）；临时用一次就
  `ai-desktop-pet run`。
- **停止**：前台 `Ctrl+C`——向设备发送 `close()`、保存状态后退出，不自动重连。
  后台用 `ai-desktop-pet autostart off`（先停看门狗再停守护，否则 10 秒内会被补回来）。
  在任务管理器里强行结束守护也可以，看门狗约 20 秒后会再拉起一份——要真正停就得用 `off`。
- **卸载**：`ai-desktop-pet autostart off` → 删除 `%LOCALAPPDATA%\zectrix-ai-desktop-pet`
  （`forget` 只是删 `state.json`，可省）；不触碰 WorkBuddy 与设备上的任何数据。
- **更新**（用 Release 的 exe）：
  1. `ai-desktop-pet autostart off`
  2. 用新 exe 覆盖 `%LOCALAPPDATA%\zectrix-ai-desktop-pet\bin\ai-desktop-pet.exe`
  3. `ai-desktop-pet autostart on --target <IP>`，再 `--version` 确认版本号变了

  直接 `autostart on` 也会尝试热替换，但旧进程仍占着副本时可能**静默沿用旧版**，所以先 `off` 更稳。
- **更新**（自己编译）：`cd ..\zectrix-local-push-sdk && git pull`，再回本项目
  `cargo build --locked --release`，然后用新 exe 跑 `autostart on`（会把副本换成新版本并重启看门狗）；
  状态缓存保留。

## 已知边界

- WorkBuddy 会话文件与库表格式是逆向适配，不是官方稳定 API；格式变化会失效
  （表现为「状态待确认」，不会显示错误状态）。
- 墨水屏只在真实变化时刷新；连续变化会在 2 秒扫描间隔内合并成一次刷新。
- SDK 不含语音识别 / TTS / 大模型；录音由设备长按确认键触发，存成 WAV。
- `ResultUnknown` 视为「可能已刷新」，不重发同一帧、不重播音频。
- 进度条已移除（数字无法准确反映工作量）；工作态只显示从工具调用读出的「当前实施状态」。
- opencode 的 Context 百分比取最近一条助手消息的 token 统计，页面/库刚更新而侧栏还没刷新时，
  两边会有几秒的先后差；以库为准的设备读数会更早变化。
- opencode 的库表（`session_v2` / `permission`）同样是本地适配，不是官方 API；版本升级改了
  表结构就会读不到（表现为这只不出现，不是显示错状态）。先用 `opencode status` 看库路径与
  最近会话，能读到再查判定。
- `permission` 那一档（等你处理）目前只有单测和合成数据验证过，还没遇到真实的权限弹窗；
  第一次真弹一次，才算现场验过。
- 桌面端与 CLI 共用同一份库是当前实测结论；若哪天桌面端另写一份数据，按同一套判据加一路。
- 实测守护常驻内存约 350 MB（开着 489 MB 的 opencode 库只读连接时观察到的），CPU 约 4%；
  不用 opencode 时这部分开销不会出现。
- 同一设备只允许一个程序管理，切换前先退出旧的；强杀后需等约 15 秒。

## 排障

先看日志，比猜快得多（**`-Encoding UTF8` 不能省**，PowerShell 5.1 默认按 ANSI 读，中文会变乱码）：

```powershell
Get-Content "$env:LOCALAPPDATA\zectrix-ai-desktop-pet\watch.log" -Tail 40 -Encoding UTF8
```

| 现象 | 处理 |
|---|---|
| 双击 exe 后窗口一闪就没、浏览器没打开 | 看 `%LOCALAPPDATA%\zectrix-ai-desktop-pet\watch.log`；手动跑一次 `ai-desktop-pet autostart status` 看四行状态。需要帮助用 `ai-desktop-pet help`（不带参数现在是「安装并打开后台」，不再打印用法） |
| PowerShell 报「无法加载模块 %LOCALAPPDATA%」 | 那是 cmd 的变量写法。PowerShell 用 `$env:LOCALAPPDATA`，且带空格/引号的路径前要加 `&` |
| 首次运行弹「Windows 已保护你的电脑」 | exe 没有代码签名：点「更多信息 → 仍要运行」 |
| `autostart status` 里「计划任务：未注册」 | 重跑 `autostart on` 看报错；退出码非 0 多为 `schtasks` 被策略拦住，见[计划任务](#计划任务v044-起)一节 |
| 连不上 / 超时 | 同局域网、IP 正确、设备开启「待机保持 Wi-Fi」、无其他程序占用 |
| 刚强杀过进程 | 等 15 秒让固件释放租约 |
| 中文显示为方块 | 确认 `msyh.ttc` / `msyhbd.ttc` 存在 |
| 设备停在旧画面 | 系统通知会临时覆盖约 12 秒；`push` 打印「已推送」即设备报告显示完成 |
| 等待不响铃 | 检查 `--no-sound`、`settings.sound_enabled`；重连后的同一条提醒不会重复响 |
| 名字不跟着改 | 侧边栏改名写数据库，最多 15 秒后同步；仍不变用 `sessions` 看读取结果 |
| `watch.log` 越变越大 | 只追加不自动清理，几 MB 无妨；删掉即可，下次启动自动重建 |
| 按 ↓ 进不了总结 | 只有「完成」态且这一轮有回复才可翻页；`summary off` 会关掉；用 `summary show` 确认能否取到 |
| 第二次按确认没发送 | 焦点被别的窗口抢了：屏幕显示「发送失败：…」，点一下 WorkBuddy 再按；文字仍在输入框 |
| 语音粘贴后屏幕自己回了主界面 | 45 秒没按第二次，草稿弃了但文字还在输入框，去电脑上补个回车 |
| 屏上没有 opencode 那只 | 跑 `opencode status`：库路径、24 小时内顶层会话、库 90 秒内有没有动过。库为空、只有超过 `idle-grace` 的旧会话，或桌面端另写一份库时都不会出现；再看 `watch.log` 有没有 `[opencode]` 行 |
| 设备「连一下又断开」、日志反复「设备忙碌」 | 旧版可能同时跑了两份守护。`tasklist \| findstr ai-desktop-pet` 看到两个 `watch` 就是它，升级到最新版后互斥体会挡住第二份 |
