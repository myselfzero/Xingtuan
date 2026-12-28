# 星团

星团是独立的 Windows x64 本机用量统计工具，使用 Rust、Tauri 2 和 SQLite。旧版灵芽的修改版源码不可用，这个工程按原来的深色面板和已确认的功能范围重新实现。安装目录、应用标识、统计库与旧版分开。旧版不会被卸载或自动迁移。

## 使用

安装版为 `dist/0.5.1/星团_0.5.1_x64-setup.exe`，单文件版为 `dist/0.5.1/星团.exe`。两者均需系统安装 WebView2 运行时，不需要 Python、Node.js 或 MCP。安装器使用当前用户权限，生成桌面和开始菜单快捷方式。安装前请退出正在运行的星团。要固定到任务栏，请固定新版星团。

1. 启动时默认只显示右侧的置顶悬浮窗。拖动顶部星团图标旁的空白处可以移动浮窗。点右上角的 X 收为贴边侧栏，点头像再展开。按住侧栏任意位置拖动，松手后吸附至最近的工作区边缘。上下横排，左右竖排。下次启动会记住边缘和位置。首次打开主面板时展示已找到的数据源。
2. 「用量概览」默认显示过去 7 天，另可选 24 小时和 30 天。日期按滚动时间段计算，柱状图悬停可看起止时间。在侧栏点头像筛选应用，再点「会话记录」查看各会话的用量和估价。会话编号取本机摘要前七位。
3. 关闭主面板时悬浮窗继续工作。需要完全隐藏时，使用设置或托盘里的「隐藏悬浮窗」。主面板侧栏「额度悬浮窗」和托盘右键菜单均可找回。隐藏模式下再次启动会打开主面板。开机启动需手动启用，右键托盘选择「退出星团」完全退出。
4. 启动时自动识别当前用户的默认会话目录。使用「数据设置 → 自动识别」可重新查找，保留已设置的目录和停用项。每个来源可手动选择其他盘上的专用目录或单个日志，避免选择整个磁盘或通用文档目录。在「数据设置」中切换或停用来源，确认后会清除星团里该来源的统计缓存，原始文件保留。卸载保留用户本地配置及统计库，重装会沿用。

## 侧栏头像

在主面板「数据设置 → 侧栏头像」勾选需要显示的应用。至少保留一个头像。只选一个时默认使用「经典数字」，可切换为「紧凑双环」。多选时显示紧凑头像组。头像选择不影响统计和主面板显示。

在「数据设置 → 侧栏大小」选择小、中、大，分别为原尺寸的 75%、87.5%、100%，默认小号。悬浮窗顶部的「侧栏」按钮可循环切换。大小只影响贴边侧栏。点击头像或按回车、空格可展开对应应用，在悬浮窗内也能直接点其他应用切换。点 X 收起，头像依次出现，遵循系统的减少动态效果偏好。

外圈橙色代表 5 小时剩余，内圈绿色代表每周剩余。低于 20% 的一项变红。没有可用额度的应用显示当前时间范围的 Token 和调用状态。订阅额度与 24 小时、7 天、30 天统计范围相互独立。

## 额度与刷新

- Codex 取本机日志中的 `rate_limits`，忽略专项额度。选择旧版数据库只能读取历史用量。
- Antigravity 在「数据设置 → 订阅额度」手动开启后，每 5 分钟通过官方客户端 `agy.exe usage --json` 查询一次。客户端使用自己的登录态联网，星团不读取密钥。可手动刷新，10 秒内不重复调用。Gemini 和 Claude 模型组单独列出，悬浮窗切换后侧栏显示所选组。缺少重置时间时样本最多展示 15 分钟。查询失败时标注上次采样。停用来源或关闭查询后停止自动调用。
- Claude 桌面版会在本机 `plan-usage-history.json` 保存订阅采样。星团自动查找当前用户的 `%LOCALAPPDATA%/Claude-Data/claude_*` 以及本地和漫游应用数据下的 Claude 目录。只读取最新采样的时间、5 小时和每周已用百分比，换算为剩余比例。桌面版不需要终端状态栏。界面显示采样时间，不能从该文件确定重置时间。文件变化时刷新，客户端没有写入时手动刷新只能重读已有记录，超过 1 小时标为过期。同时接入终端时选取较新的有效来源。
- Claude Code 终端可选用[官方状态栏](https://code.claude.com/docs/en/statusline)提供的 `rate_limits.five_hour` 和 `seven_day`。选择「接入状态栏」会备份并替换用户设置中的 `statusLine`。原配置和独立接收程序保存在 `%LOCALAPPDATA%/app.xingtuan.usage/claude`，无需其他状态栏软件。重新打开 Claude Code 后，等待正常使用时客户端返回订阅额度。若桌面版和终端均没有提供有效额度，星团展示本地用量。状态栏输入不会转发，磁盘只记录额度、采样和重置时间。停用用量来源只会停止展示。如需解除接入，在卸载前点击「还原配置」或运行 `Xingtuan.exe --restore-claude`。如原状态栏依赖的软件已卸载，恢复原配置后它可能无法运行。
- Grok 的本机会话记录提供 Token 和调用次数，账户额度可在客户端输入 `/usage` 查看。DeepSeek Harness 的本机会话记录未提供两档订阅额度。星团不会用会话用量推算剩余百分比。

在同一重置周期内，最近一小时有变化时会显示变化的百分点。重置倒计时每分钟刷新。已到重置时间的旧额度不再显示，等待客户端提供新样本。

## 能读取什么

|应用|输入|限制|
|---|---|---|
|Codex|用户目录下的 `.codex/sessions`，支持 CODEX_HOME|取会话日志的单次用量并去重。剩余额度取尚未到重置时间的日志采样。|
|Claude Code|用户目录下的 `.claude/projects`，支持 CLAUDE_CONFIG_DIR|同一会话的相同消息 ID 合并，输入、输出、缓存读取和写入分开。|
|DeepSeek Harness|用户目录下的 `.dsh/sessions`，支持 DSH_HOME|读取 JSONL、.jsonl.zstd 或 .jsonl.zst，包含有用量的上下文压缩记录。按实际模型和渠道分组。|
|Antigravity|默认在 `.gemini` 下合并 `antigravity/conversations` 和 `antigravity-cli/conversations`，也能选其中一个目录、单个 .db 或 JSON 用量文件|只读 steps 表中的步骤序号和 metadata，提取时间、模型编号及用量，输出已包含推理。不会查询聊天内容。|
|Grok|用户目录下的 `.grok/sessions`，支持 GROK_HOME，也可选择响应记录文件|从 updates.jsonl 提取按轮汇总的 usage，按 modelCalls 统计调用数，避免重复加上推理和缓存。长上下文计价按轮近似。|

Antigravity 解析依据本机已有记录校对，客户端格式变化可能影响统计。将多个推理档位归入同一基础模型，无法识别的模型保留编号。使用原生会话日志时，以仍然存在的会话和有明确用量的步骤为准，和旧版统计库的历史覆盖范围可能不同。若旧版误选通用文档目录且没有任何 Antigravity 用量，升级会优先改用找到的原生会话目录。

按应用可选本机旧版 `app.agenthud.windows/ingestion.sqlite` 中的 usage_meter_event 记录。旧库以只读方式打开。每个应用同时只使用一个来源，切换会重建该来源的统计。旧版留存的会话、压缩记录及统计口径可能与现有日志不同。若旧软件已停用，旧库里的数字也不会继续增加。

Grok 和 Antigravity 记录可包含 Unix 秒、毫秒或 RFC 3339 格式的 timestamp，模型字段为 model，建议保留 session_id 与响应 id。Grok 的 usage 支持 prompt_tokens、completion_tokens、total_tokens 和 prompt_tokens_details.cached_tokens。Gemini 支持 modelVersion、createTime、usageMetadata.promptTokenCount、cachedContentTokenCount、totalTokenCount。缺少时间或用量的记录跳过。没有会话 ID 时按所在文件分组。

## 隐私与刷新

按当前 Windows 用户查找常用目录，不读取登录凭据，不向外部服务发送用量或对话。导入只读本机授权的记录文件，解析时需在内存处理含正文的日志行。统计库保留必要的来源路径、文件检查点、摘要编号、时间、模型、渠道、Token、额度快照及用户设置，不写入对话正文。路径位于 `%LOCALAPPDATA%/app.xingtuan.usage/statistics.sqlite`。目录发现会跳过符号链接、隐藏子目录及 31 天前未改动的文件。单个 JSON 或一行 JSONL 的读取上限为 16 MiB。

后台串行监听文件变化，普通 JSONL 从上次完整记录继续读取。压缩日志、被覆盖的文件和旧库发生变化时重新解析。每 5 分钟核对目录，页面可见时每分钟推进时间窗口，也可以手动刷新。用量依赖客户端落盘，无法保证与服务端账单实时同步。缓存仅统计滚动近 30 天。程序不提供局域网服务、自动更新或代理插件。

## 价格

按每百万 Token 计价。已内置一部分常用模型的公开基础价，来源见 [OpenAI](https://developers.openai.com/api/docs/pricing/)、[Claude](https://platform.claude.com/docs/en/about-claude/pricing)、[DeepSeek](https://api-docs.deepseek.com/zh-cn/quick_start/pricing/)、[Gemini](https://ai.google.dev/gemini-api/docs/pricing) 和 [xAI](https://docs.grok.com/developers/pricing)。具体模型范围及规则以 `src/prices.rs` 为准，不联网自动更新。

美元与人民币分列。基础价没有纳入订阅、工具费用、合同折扣、渠道加价或历史调价。部分模型按长上下文档位估算，Claude 写缓存按短时档，DeepSeek 高峰按北京时间周一至周五 9–12 点和 14–18 点近似，不识别调休。手动单价覆盖内置阶梯或时段规则，应用于当前统计窗口内的历史记录。未定价记录计入 Token，不计入已知费用。未知模型需由客户端补充模型信息。

## 构建与验证

在 Windows x64 上安装 Rust MSVC 工具链、C++ 构建工具、WebView2 和 NSIS 3。使用 PowerShell 7 从项目根目录运行以下命令。

```powershell
cargo fmt --check
cargo clippy --release --locked --all-targets -- -D warnings
cargo test --release --locked
./tools/package.ps1
./tools/verify.ps1
```

真实数据测试 local 和 local_legacy 默认跳过。仅在获准读取本机对应目录和旧库时运行。这两项测试使用临时统计库，默认只输出合计。local_desktop 读取本机星团来源设置和 Claude 桌面版采样，验证终端未接入或来源停用时的结果。另有可选的 local_approved_agy 测试，显式设置 XINGTUAN_AGY_QA 后运行该忽略项会调用已登录的官方客户端，并在 target 下保存用于界面检查的额度和时间数据。安装包与单文件程序未签名。verify.ps1 核对产品名、图形子系统、十档 ICO 数据，再使用独立临时目录启动单文件版，检查置顶、悬浮与贴边尺寸和两个窗口加载。它不会执行安装或卸载。
