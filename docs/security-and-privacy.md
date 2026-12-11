# TokenPulse 安全与隐私透明说明

> 本文档向用户透明披露 **TokenPulse** 在 Windows 11 上的全部本地文件访问范围、网络行为、存储内容、系统集成边界与卸载方式。

---

## 一、核心安全承诺（编译期与架构硬约束）

1. **零遥测，按功能授权联网**：
   - TokenPulse 的完整 Rust 依赖树（`Cargo.lock`）中**不包含任何第三方 HTTP/HTTPS/WebSocket 客户端、异步网络运行时或遥测库**。
   - 新配置默认离线。用户可分别启用启动时检查更新及刷新价格，或手动检查软件更新。更新和价格功能通过 Windows 原生 `WinHTTP` 发起两类严格白名单的空请求体只读 HTTPS GET（运行期间绝不轮询或反复请求，绝不附带设备 ID、模型列表、用量、日志、Cookie 或凭据）：
     - **启动时公开 API 价格拉取（默认关闭）**：向 `https://openrouter.ai/api/v1/models`（禁跳转）拉取最新公开模型费率并缓存至 `%LOCALAPPDATA%\TokenPulse\pricing_cache.json`（12 小时有效；离线直接回退缓存与内置费率）。
     - **GitHub 版本检查与更新**（新配置默认关闭启动自动检查，也可通过设置面板或托盘菜单手动触发「检查更新」）：向 `https://api.github.com/repos/noice4seasons/TokenPulse/releases/latest` 检查稳定版 Release；有新版本且自动更新开启或用户手动确认更新时，仅从 `github.com` / `objects.githubusercontent.com` / `release-assets.githubusercontent.com` 下载便携 ZIP 及 `.sha256`，经 SHA-256 哈希、根目录单文件提取与 PE32+/AMD64 头校验后再安全替换重启。
   - 用户连接坚果云 WebDAV 后，应用只向 dav.jianguoyun.com 的 TokenPulse-WebDAV 目录发送 HTTPS 请求。连接向导验证应用密码、按需创建目录，后台通过 WinHTTP 枚举和读写设备快照。禁止重定向。凭据使用 Windows 当前用户的 DPAPI 加密，保存在用户配置目录内的 webdav-<连接标识>.bin 文件，不进入快照、项目缓存或日志。
   - 不内置崩溃自动上报、广告或第三方中转代理。
2. **不读取其他应用的账号凭据**：
   - 严禁读取、`stat`、监听、散列、修改或备份 `%CODEX_HOME%\auth.json`、Antigravity 登录令牌、浏览器 Cookie 或其他应用的凭据文件。
   - 日志扫描的路径校验层与 `ReadDirectoryChangesW` 文件监听层均对 `auth.json`、`state.vscdb`、`hub_*.json` 等凭据/状态文件名实施硬拒绝。
3. **零额外模型 Token 消耗**：
   - 绝不向任何模型发送提示词或探测请求，全生命周期额外推理 Token 恒为 `0`。
4. **绝不落盘用户对话正文**：
   - 对 Codex JSONL 与 Antigravity `transcript.jsonl` 均只做流式只读解析，仅抽取时间戳、模型标识、Token 数值维度、额度窗口与 Credits 状态；提示词、回答正文、思考过程与工具调用正文**绝不写入 SQLite 数据库、日志、导出文件或 WebView2 目录**。
5. **严格只读，绝不修改客户端文件**：
   - 不修改 Codex 或 Antigravity 的任何可执行文件、ASAR 包、配置或注册表，不注入进程，不 Hook API。

---

## 二、本地访问与存储范围清单

| 路径 | 访问方式 | 用途 |
|---|---|---|
| `%CODEX_HOME%\sessions`、`archived_sessions`、`session-cleanup-archive`（默认 `%USERPROFILE%\.codex\...`） | **只读**（共享读打开，拒绝 UNC/远程卷/重解析点） | 增量采集 Codex Token、离线 `rate_limits` 与 `credits` |
| 本机官方 `codex.exe app-server --stdio` | **本地只读 JSON-RPC**（仅调用 `account/rateLimits/read`，不读取 `auth.json`） | 当本地日志尚未产生新对话时，实时同步最新 Codex 套餐与额度（零模型 Token 消耗；仅在本地哈希账户标识用于区分快照，绝不落盘原始账户 ID 或邮箱） |
| `%CODEX_HOME%\.codex-global-state.json` | **只读**（体积上限 8 MiB） | 仅读取 `electron-persisted-atom-state.default-service-tier` |
| `%USERPROFILE%\.gemini\antigravity\brain\<cid>\.system_generated\logs\transcript.jsonl` | **只读**（仅反序列化 7 个数值/模型字段，跳过正文） | 增量采集 Antigravity 离线 Token、模型分布与缓存命中率 |
| `%LOCALAPPDATA%\TokenPulse\antigravity-statusline-quota.json` | 用户配置的 CLI 状态行脚本原子写入，TokenPulse 只读，文件上限 64 KiB | 保存客户端提供的额度分组、窗口数值与重置时间、单模型额度、上下文计数、观测时间，以及可用的本机账号与项目标签 |
| `%LOCALAPPDATA%\TokenPulse\usage.db`（WAL 模式） | 读写 | 持久化脱敏汇总指标、小时/天/月聚合桶、断点哈希、额度观测与隔离的远端同步投影表 |
| `%LOCALAPPDATA%\TokenPulse\config.json` | 读写 | 持久化主题、语言、悬浮窗位置/透明度/模式、通知阈值与可选目录同步配置（含本机随机 `device_id`） |
| 用户显式选择的本地同步目录（默认关闭，如坚果云同步文件夹内 `<sync_dir>\groups\<group_id>\devices\<device_id>\snapshot-v1.json`） | 仅在用户显式开启目录同步后读写 | 采用「分设备单写者」原子写模式，仅同步近 31 天 UTC 小时级脱敏统计、最新缓存命中候选、Codex 和 Antigravity 额度观测与可选的 Credits/套餐状态；绝不写入任何对话正文、本地文件路径、路径哈希、NTFS 文件指纹或账号凭据，也不发起任何直连外网请求（由坚果云等本地同步客户端负责传输） |
| `%LOCALAPPDATA%\TokenPulse\webview2\` | 读写（仅打开详情页时活跃） | 本应用独立专属 WebView2 `UserDataFolder`，关闭详情页即退出专属进程 |
| `HKCU\Software\Microsoft\Windows\CurrentVersion\Run` (`TokenPulse`) | 仅用户显式启用开机自启时写入 | 当前用户级自启动，无需管理员权限 |

---

## 三、Antigravity 额度的数据来源

- 启用 Antigravity 采集后，每 60 秒和检测到新回复时，通过 WinHTTP 向本机 IPv4 回环地址发送空 JSON 请求，仅调用 RetrieveUserQuotaSummary。手动刷新也会查询。禁用代理、重定向、Cookie 和自动身份验证。仅处理 Gemini Models 的周、5 小时额度与重置时间。此内部接口可能随版本变化。
- 本机查询核对监听 PID、标准安装路径下的 language_server.exe 和端口，读取对应的 %USERPROFILE%\.gemini\antigravity\daemon\hub_<端口>.json（最多 8 KiB）。其中的本地 CSRF 令牌仅在内存中用于该回环服务，不保存、不记录、不上传。日志扫描仍拒绝此类文件。TokenPulse 不读取 Antigravity 登录令牌。
- 本机接口不可用时，Windows 桌面采集通过 UI Automation 操作官方窗口的 View Usage 和上下文圆环。只提取 Gemini Models 组的窗口标签、百分比、重置倒计时。它不注入脚本、不开放调试端口、不读取凭据，也不会发送对话。控件可能短暂可见。
- 桌面观测时间代表本地读取时间。桌面快照只写入本机数据库，重启或切换窗口后可作为缓存展示，保留原始读取时间，无法据此确认当前账号，不进入文件夹同步。客户端未提供可核验的账号，无法识别所有不改变窗口或项目的静默换号。

- TokenPulse 从本地日志统计用量。用户在官方 CLI 配置状态行后，桥接脚本另从标准输入挑选显示额度需要的字段。读取、刷新和倒计时均在本地完成，CLI 桥接不调用回环 RPC 或云端额度接口，也不从进程或系统凭据库提取令牌。
- 如果 CLI 提供邮箱，桥接脚本仅在内存中结合本机身份和 CLI 提供的项目标识计算本机标签。邮箱、原始项目标识和完整状态行均不写入快照或日志。未提供邮箱时，账号无法确认。账号与项目标签仅保留在本机，不用于登录，也不写入同步目录。显式开启目录同步后，可导出协议允许的 Antigravity 分组和单模型额度数值、名称及时间。每台设备最多同步 32 条额度观测，优先保留 Codex 和已知窗口。超出同步限制的 Antigravity 条目仍可在本机查看。
- 默认每 90 秒检查本地快照。收到正在登录的状态时会清空展示，收到新快照时按新快照替换。CLI 尚未推送切换后的状态时，TokenPulse 无法独立获知账号变化。请以面板观测时间和 CLI 的 `/usage` 为准。

---

## 四、WebView2 详情面板安全边界与第三方说明

- 详情面板采用**按需创建、关闭即销毁**机制，常驻托盘与 Direct2D 悬浮窗期间 WebView2 进程数为 `0`。
- 详情页面全部静态资源在编译期内嵌到主程序，仅映射至虚拟 Origin `https://app.tokenpulse.local/`，并强制注入严格安全头：
  `Content-Security-Policy: default-src 'self'; script-src 'self'; style-src 'self'; img-src 'self' data:; connect-src 'none'; object-src 'none'; frame-ancestors 'none'`
- 全面拦截外部导航、新窗口、权限申请与路径遍历；所有动态文本（模型名、标签等）均按纯文本 `textContent` 渲染，杜绝 XSS。
- **第三方边界声明**：TokenPulse 新配置默认离线；启用的更新、价格和 Drive 同步功能可按上文所列范围联网，但无法代运行中的第三方应用（如 Antigravity IDE 或 Windows 系统级 WebView2 运行时内部行为）作出全机零出站承诺；在严格离线环境下，可仅使用纯 Rust 托盘与 Direct2D 悬浮窗（不打开 WebView2 详情页）。

---

## 五、完全卸载

1. 在托盘菜单中关闭「开机自启动」并选择「退出 TokenPulse」。
2. 删除便携目录中的 `tokenpulse.exe` 与随附文件。
3. 如需撤销坚果云授权，请在坚果云「第三方应用管理」移除对应应用密码。本地同步缓存、远端 TokenPulse-WebDAV 文件夹和旧客户端目录均独立保留。若决定清除数据，请先确认备份。
4. 如曾配置 Antigravity CLI 状态行，请从 CLI 设置中移除该命令或恢复此前的配置。
