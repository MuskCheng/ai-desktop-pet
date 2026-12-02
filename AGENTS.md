# AGENTS.md — 交给 AI 的部署约定

这份文件写给接手本项目的 AI 代理。目标是**无人值守地把它变成用户能用的桌面宠物**：
用户把仓库交给你，你只需要跑一条命令，最后报告结果。

项目形态：Windows 10/11 x64 的本地守护进程，把 AI Agent 的工作状态画到墨水瓶上，
同时提供一个只监听 `127.0.0.1` 的后台页面。不是 Web 服务，不需要部署到服务器。

---

## 一条命令

```powershell
powershell -ExecutionPolicy Bypass -File scripts\install.ps1 -Auto
```

`-Auto` 会依次完成：

1. 检查工具链；缺 Rust / CMake / Git / MSVC 时用 `winget` 静默安装（可能需要管理员权限）
2. 把官方 SDK 克隆到同级目录 `../zectrix-local-push-sdk`（`Cargo.toml` 用 path 依赖，**必须**同级）
3. `cargo build --locked --release` + `cargo test --locked --release`
4. 把 exe 复制到 `%LOCALAPPDATA%\zectrix-ai-desktop-pet\bin\`
5. 写登录自启项、注册计划任务、起看门狗
6. 等后台就绪并打开 `http://127.0.0.1:18765/`

**不要**在用户机器上手工拼 cargo 命令——脚本已经处理了 `CMAKE_POLICY_VERSION_MINIMUM=3.5`、
SDK 同级布局、副本覆盖时先停进程这些坑。

## 成功判定（三条同时成立）

```powershell
# 1. 后台在线
(Invoke-WebRequest http://127.0.0.1:18765/api/health -UseBasicParsing).StatusCode   # 200

# 2. 已安装 + 自启 + 守护在跑（四行都要有内容）
& "$env:LOCALAPPDATA\zectrix-ai-desktop-pet\bin\ai-desktop-pet.exe" autostart status
#   自启项：已启用
#   计划任务：已注册
#   看门狗：运行中
#   守护进程：运行中

# 3. 安装副本存在
Test-Path "$env:LOCALAPPDATA\zectrix-ai-desktop-pet\bin\ai-desktop-pet.exe"        # True
```

`-Auto` 会等到后台端口就绪才返回，`DONE` 之后第 1 条应当直接是 200；如果你只跑了不带
`-Auto` 的构建，`DONE` 只代表产物就绪，**必须再跑第 1 条**确认后台在线。

## 失败对照

| 退出码 | 含义 | 你该做什么 |
| --- | --- | --- |
| `1` | 工具链不完整 | 装 `App Installer`（winget）后重跑，或手动装 rustup / cmake / git / VS BuildTools |
| `2` | SDK 克隆失败 | 检查网络或代理；确认能访问 `github.com/itopinion/zectrix-local-push-sdk` |
| `3` | 构建失败 | 多半是 MSVC 缺 C++ 组件；看输出里的 `error:` |
| `4` | 测试失败 | 不要绕过。把失败用例原样报给用户 |
| `5` | 产物缺失 | 确认 `target\release\ai-desktop-pet.exe` 存在 |
| `6` | 设备连不上 | 同局域网？IP 对？设备开着「待机保持 Wi-Fi」？ |
| `7` | 安装/自启失败 | 看 `%LOCALAPPDATA%\zectrix-ai-desktop-pet\watch.log` |

常见现象：

- **`schtasks.exe` 被安全策略拦截**：任务注册可能已经在别处成功。用 `autostart status` 的
  「计划任务：已注册」为准，不要因为看到拦截就判定失败。
- **`/api/health` 连不上但进程在**：守护启动要几秒，轮询 20–30 秒再判断；
  仍不行就看 `watch.log` 尾部。
- **在沙箱里 `curl 127.0.0.1` 返回 000**：是沙箱限制，不是服务挂了。改用
  `Invoke-WebRequest` 或浏览器验证。

## 设备（可选）

默认不碰设备。用户给了设备 IP 才加参数：

```powershell
powershell -ExecutionPolicy Bypass -File scripts\install.ps1 -Auto -DeviceIp 192.168.1.100
```

**不要猜局域网 IP**，也不要把真实 IP / MAC 写进代码、测试、文档或提交信息。
设备的目标地址也可以之后在后台「设置」里填，不需要命令行。

## 卸载 / 回退

```powershell
& "$env:LOCALAPPDATA\zectrix-ai-desktop-pet\bin\ai-desktop-pet.exe" autostart off   # 停守护 + 摘自启
```

只关开机自启、保留当前进程用 `autostart off --keep-alive`（后台开关走的就是这个）。
运行数据全在 `%LOCALAPPDATA%\zectrix-ai-desktop-pet\`，不写注册表、不污染系统目录。

## 改代码时

- 提交前必须 `cargo test --release` 全绿；部署前必须 `cargo build --release`
  （只跑 `cargo test` 不会更新 `target\release\ai-desktop-pet.exe`，会部署到旧二进制）。
- 这个仓库是开源的：**提交前扫 diff**，不要带真实 MAC、局域网 IP、`wrk-` / `zt_` / `sk-`
  密钥、`SESSDATA`。测试夹具用 `AA:BB:CC:DD:EE:FF` / `192.168.1.50` 这类明显假值。
- 批量改文件时先断言替换命中次数再写；`find()` 返回 -1 写过一次文件损坏。
- 文档里的版本号、exe 文件名、体积要和实际产物一致。

## 版本与发布

- 版本在 `Cargo.toml` 的 `version`，同步改 `README.md` 里的版本号与下载文件名。
- 打 `vX.Y.Z` tag 会触发 `.github/workflows/release.yml`：构建、生成
  `SHA256SUMS.txt`、上传 `ai-desktop-pet-X.Y.Z-windows-x64.exe` 到 Release。
- 用户拿到 Release 里的 exe 后**双击即可**：无参数运行＝安装 + 开机自启 + 起守护 + 打开后台。
