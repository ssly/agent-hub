# AGENTS.md

Agent Hub 的项目上下文文档，供 AI Agent 和开发者快速了解项目。

## 项目概述

Agent Hub 是一个基于 Tauri 2.x 的桌面应用，用于统一管理本地多个 AI Agent 平台的插件（Skill、MCP Server、Claude Code 原生插件）、会话和账号。当前版本 **0.33.0**。

## 架构

```
用户界面 (Vue 3 + Vite + TailwindCSS v4 + Pinia)
    ↕ Tauri IPC (invoke commands)
Rust 后端 (模块化设计)
    ↕ 文件系统 / SQLite / 网络
```

前端基于 Vue 3 单文件组件，Vite 构建。入口 `index.html` → `src/main.ts` → `src/App.vue`。状态用 Pinia store 管理，Tauri 调用统一封装在 `src/lib/api.ts`。浏览器调试模式（`npm run dev:web`）走 `src/lib/mock-api.ts` 的 mock 数据。

## 目录结构

```
src/
  index.html              # Vite SPA 入口（根目录）
  main.ts                 # Vue 应用挂载：createApp + Pinia + vue-i18n
  App.vue                 # 根组件（布局 + 路由切换）
  assets/                 # 全局样式
    theme.css             # 明暗主题变量
    main.css              # 基础样式
  components/
    layout/               # AppSidebar, AppToolbar, AppToast
    ui/                   # AppModal, AppSelect, AppLoading（全局默认水波 loading，托盘与主应用共用）
    plugins/              # PluginView, ClaudePluginList, ZCodePluginList, QwenPluginList
    skills/               # SkillListView, SkillDetailView
    mcp/                  # McpListView
    sessions/             # SessionListView + 会话/监听共用组件（SessionCard、SessionMessagesModal、SessionResumeModal，仅组件共用、数据不共用）
    settings/             # SettingsModal（支持的 Agent 列表与全局文件夹检测、启停勾选、用量刷新与监控面板条数设置；Shared 为公共技能池而非独立 Agent，始终保持启用且不在设置列表中展示）
    switch/               # SwitchView（含各平台用量面板）
    search/               # SearchResults
  stores/                 # Pinia stores
    app.ts                # 全局/导航
    skills.ts             # Skill 与平台
    mcp.ts                # MCP Server
    plugins.ts            # 插件工作区与全局/项目范围
    claude-plugins.ts     # Claude Code 原生插件
    zcode-plugins.ts      # ZCode 插件市场（只读）
    qwen-plugins.ts       # Qwen Code 扩展（只读）
    sessions.ts           # 会话浏览与 HTML 导出
    switch.ts             # 账号切换 + 各平台用量（Codex/Claude/Kiro/DeepSeek）
  composables/
    useToast.ts           # 全局 toast
  directives/
    auto-resize.ts        # v-auto-resize：textarea 自适应高度
    tooltip.ts            # v-tooltip：替代原生 title 的主题化悬浮提示
  lib/
    api.ts                # Tauri invoke 封装（所有后端命令，含 getCodexUsage）
    mock-api.ts           # 浏览器调试 mock 数据
    utils.ts              # 工具函数
  locales/
    en.json / zh-CN.json  # 前端翻译

src-tauri/src/
  main.rs                 # 入口
  lib.rs                  # 应用初始化：状态、插件、命令注册
  commands.rs             # 所有 Tauri IPC 命令处理
  config.rs               # 配置加载/保存
  i18n.rs                 # 语言检测
  state.rs                # AppState（config, locale, platforms）
  trash.rs                # 回收站
  paths.rs                # 跨平台路径公共库：join_relative 分段拼接、home_dir、replace_file（屏蔽 Windows/Mac 差异）
  platform/               # 平台发现和注册
    registry.rs           # 内置平台定义（15 个平台，顺序即侧边栏顺序）
    discovery.rs          # 自动发现 + 自定义平台
  skill/                  # Skill 模型、解析、扫描
  sync/                   # Skill 同步服务（软链接 / 复制文件，支持 Windows Junction 免提权）
  mcp/                    # MCP Server 管理（12 个平台；mcp_key 支持点分嵌套路径，如 ZCode 的 mcp.servers；DSH 为 cordis.patch.yml 只读）
    parser.rs             # JSON/TOML 配置解析
    writer.rs             # 配置回写
  claude_plugin.rs        # Claude Code 原生插件读取与启停
  zcode_plugin.rs         # ZCode 插件市场只读扫描（marketplaces + cache + data 目录）
  qwen_plugin.rs          # Qwen Code 扩展只读扫描（~/.qwen/extensions/*/qwen-extension.json）
  session/                # 会话浏览器与批量 HTML 导出
    claude.rs             # Claude Code 会话适配
    codex.rs              # Codex CLI 会话适配（state_5.sqlite 过滤交互线程 + thread_history_1.sqlite thread_items 读 userMessage/reasoning/agentMessage）
    antigravity.rs        # Antigravity 会话适配（聚合读取 ~/.gemini/antigravity/ 与 antigravity-cli 等 conversation_summaries.db，过滤子 agent 行，消息读 brain/<id>/.../transcript.jsonl；恢复 `agy --conversation=<id>`）
    kiro.rs               # Kiro 会话适配
    grok.rs               # Grok CLI 会话适配（~/.grok/sessions/<编码cwd>/<uuid>/ 下 summary.json 优先 generated_title + chat_history.jsonl）
    kimi.rs               # Kimi Code 会话适配（~/.kimi-code/sessions/<wd目录>/session_<uuid>/ 下 state.json + agents/main/wire.jsonl，workDir 取自 session_index.jsonl）
    qwen.rs               # Qwen Code 会话适配（~/.qwen/projects/<sanitized-cwd>/chats/<sessionId>.jsonl 单文件单会话，cwd 非字母数字字符替换为 -，archive/ 子目录跳过；恢复 `qwen --resume <id>`）
    zcode.rs              # ZCode 会话适配（列表读 ~/.zcode/v2/tasks-index.sqlite 过滤 deleted=0 AND cli_deleted=0，标题优先 cli_title；消息读 ~/.zcode/cli/db/db.sqlite message+part 含 reasoning 思考链；Electron 桌面应用，不支持终端恢复）
    workbuddy.rs          # WorkBuddy 会话适配（列表读 ~/.workbuddy/workbuddy.db 过滤 deleted_at IS NULL AND transport='local'，消息读 ~/.workbuddy/projects/*/*.jsonl v5.11 reasoning/message 格式；恢复 `codebuddy -r <id>`）
    dsh.rs                # DeepSeek Harness 会话适配（~/.dsh/sessions/<项目>/<sessionId>/session.v4.jsonl.zstd：zstd 拼接帧容器，首行 session 头 + 事件信封行 + session/title；标题/统计读 storages/session_projcache/sessions/<id>.json v7；删除同步清理 workspace.json 与 projcache；无终端恢复命令）
    omp.rs                # Pi 与 Oh My Pi 会话适配（JSONL 全量节点 id/parentId 树结构，恢复 `omp -r <id>`）
    opencode.rs           # OpenCode 会话适配（~/.local/share/opencode/opencode.db v2 表 session_v2 + session_message，过滤 parent_id IS NULL，NULL 标题回退首条 user 消息；恢复 `opencode -s <id>`）
  session_monitor/        # 实时会话监听（聚合入 Sessions 视图：实时动态、单 Agent 置顶条与右上角 Hook 胶囊，以及托盘窗格）
    capture.rs            # Hook 事件捕获：--agent-hub-{codex,claude,cursor,grok,kimi,qwen,zcode,workbuddy,antigravity,kiro,omp}-hook stdin → inbox 文件
    hooks.rs              # 各平台 Hook 配置安装与卸载（预览 diff + hash 校验；Dsh/Omp/Opencode 转发专属插件模块）
    dsh_plugin.rs         # DeepSeek Harness 观察型 Cordis 插件：拷贝到各 profile node_modules + 外科式写入 cordis.patch.yml
    omp_plugin.rs         # Oh My Pi 观察型插件：~/.omp/agent/extensions/agent-hub-omp-monitor/
    opencode_plugin.rs    # OpenCode 观察型插件：~/.config/opencode/plugins/agent-hub-opencode-monitor/
    service.rs            # 多 Agent 事件聚合服务（inbox watcher）
    types.rs              # AgentKind、HookEvent、SessionState、MonitorSnapshot
  switch/                 # 账号切换 + 用量查询（Codex/Claude/Kiro/DeepSeek）
    model.rs              # AuthProfile, ProfileMeta
    commands.rs           # Profile CRUD + 切换 + get_codex_usage / get_claude_usage / get_kiro_usage
    kiro.rs               # Kiro 配额查询：自动读取本地 SQLite/JSON/环境变量凭证，调官方 Get-Usage-Limits（管理接口，0 消耗），支持托盘与账号页
    monitor_settings.rs   # 用量监听共享设置（写入 usage-monitor.json）：刷新间隔 1–10 分钟（默认 5）、监控面板消息监听个数 6–12 条（默认 6）、当前选中 Agent、按 Agent 监听启停；setter 发 usage-monitor-settings-changed 事件，主窗口与托盘双窗口同步
    deepseek.rs           # DeepSeek 余额查询：Key 自动读取 DeepSeek Harness 凭证（env DEEPSEEK_API_KEY → ~/.dsh/.credentials.yaml 的 refs.DEEPSEEK_API_KEY，兼容预发布扁平顶层键 → ~/.dsh/.env，无手动输入），调官方 /user/balance（管理接口，不消耗 token）；settings 仅上报 has_key；仅在账号页，不进托盘 provider
  monitor/                # Agent 监控（未启用）

locales/
  en.toml / zh-CN.toml    # 后端翻译（Rust i18n）
```

## 开发命令

```bash
npm install                # 前端依赖
npm run dev                # Vite 开发服务器（前端 only）
npm run dev:web            # 浏览器调试模式（mock 数据，无需 Tauri）
npm run build              # vue-tsc 类型检查 + vite 构建
cargo tauri dev            # 开发模式（自动启动 Vite）
cargo tauri build          # 生产构建
cargo test                 # Rust 测试（在 src-tauri/ 下）
npm run version [-- <ver>] # 从 git tag 同步版本号
```

## 前端约定

- Vue 3 SPA，通过 `src/App.vue` + Pinia `stores/app.ts` 切换视图
- 侧边栏顶部为纵向导航（图标 + 文字）：Plugins、Sessions（内含实时动态、统计信息与各 Agent 会话/监听管理）、Accounts；Plugins 内聚合 Skill、MCP 与 Claude Code 原生插件
- 数据流：组件 → `stores/*` → `lib/api.ts` → Tauri IPC → Rust 命令
- 国际化：vue-i18n 加载 `src/locales/*.json`
- 主题：`src/assets/theme.css` CSS 变量 + localStorage 持久化
- 新增 Tauri 命令需同时在 `src/lib/api.ts`（真实调用）和 `src/lib/mock-api.ts`（浏览器调试）加对应函数

## 关键模块

### 插件工作区

插件工作区按 Agent 聚合 Skill、MCP Server 与 Claude Code 原生插件，支持全局用户目录和项目目录两种范围。项目范围用于查看仓库内配置，当前保持只读；Claude Code 用户范围原生插件支持启用/停用。

平台顺序（`platform/registry.rs` 定义顺序即侧边栏顺序，会话/监听/账号子集保持同一相对顺序）：Codex → Claude Code → Grok Build IDE → Antigravity → Grok Build TUI → Kimi Code → Qwen Code → ZCode → WorkBuddy → Kiro → DeepSeek Harness → Pi → Oh My Pi → OpenCode。关键约定：

- **Codex**：官方用户级 skills 目录为 `~/.agents/skills`（项目级 `.agents/skills`）。Codex 拥有完整的技能与 MCP 管理工作区；头部展示兼容读取此目录技能的外部 Agent 胶囊列表（Grok Build IDE、Antigravity、Grok Build TUI、Kimi Code、Qwen Code、ZCode、DeepSeek Harness、Pi、OpenCode）。
- **外部技能兼容标记**：各 Agent 官方支持读取外部技能目录时，在技能卡片标题栏展示明确的外部 Agent 直达胶囊（如 OpenCode 同时展示 Codex 与 Claude Code，Oh My Pi 展示 Claude Code，Cursor/Grok/Kimi/Qwen/ZCode/DSH/Antigravity 展示 Codex），点击平滑跳转至对应 Agent 工作区。
- **全局插件搜索**：侧边栏搜索框同时覆盖各平台的 Skill 与 MCP Server；侧边栏实时在各 Agent 名字后显示匹配计数 Badge，无命中的 Agent 适度弱化置灰；右侧在原生 Agent 工作区就地过滤展示，并在无结果时自动切换聚焦到首个命中平台；进入技能详情后返回完整保持搜索词与过滤上下文。
- **Antigravity**（agy CLI / Antigravity 2.0）：共享 `~/.gemini/config/`（skills + mcp_config.json + plugins）；项目级为 `.agents/skills`、`.agents/mcp_config.json`（`workspace_skill_dir` 有特判，不走镜像）。
- **Grok Build IDE（原 Cursor）与 Grok Build TUI** 保留两个入口。IDE 沿用 `cursor` 和 `~/.cursor`，旧会话用 `cursor-agent --resume=<id>`。TUI 沿用插件 id `grok-build`、会话与监听 id `grok` 及 `~/.grok`，恢复用 `grok --resume <id>`。新版 `agent` 可能指向 TUI。
- **Grok Build TUI / Kimi Code / Antigravity / Codex 的插件体系**只在前端小字标注（`plugin.notes.*` i18n key），不管理；Claude Code 是唯一可启停管理的插件体系；ZCode 插件市场为只读列表（见下条）。
- **ZCode**（智谱 Z.ai 官方编程工具）：skills 为 `~/.zcode/skills`（项目级 `.zcode/skills`）并同时读 Shared；MCP 在 `~/.zcode/cli/config.json` 的 `mcp.servers`（嵌套 map，server schema 严格——未知键会被 ZCode 整个丢弃，读写必须经 serde_json::Value 保留未知字段；禁用写 `"enabled": false`）。插件为 Claude Code 风格的市场制，**只读列表**（`get_zcode_plugins`，`zcode_plugin.rs`）：`~/.zcode/cli/plugins/marketplaces/<id>/marketplace.json` 登记插件（`plugins[].cachePath` 为准，登记 version 可能与缓存目录不一致），实体在 `cache/<市场>/<插件>/<版本>/`（manifest 优先 `.zcode-plugin/plugin.json`，回退 `.claude-plugin/plugin.json`）；`installed` 按 `data/<plugin>@<marketplace>/` 目录存在性判定（**推测语义**，官方文档只说启停状态在 config.json 的 plugins 键、本机未见，未证实），不做启停，UI 小字引导去 ZCode 设置操作。
- **WorkBuddy**（腾讯官方 AI 编码助手，id `workbuddy`）：skills 为 `~/.workbuddy/skills`（项目级 `.workbuddy/skills`），官方不支持读取 Shared 目录（.agents/skills）；MCP 在 `~/.workbuddy/mcp.json` 顶层 `mcpServers`（JSON 格式，支持读写管理与启用/禁用）。会话扫描 `~/.workbuddy/sessions`、`~/.workbuddy/projects` 及 `~/.codebuddy/sessions` 下的 JSONL 格式会话，支持消息查看与终端恢复（`codebuddy -r <id>` 或 `workbuddy -r <id>`）；实时监听通过注入 `~/.workbuddy/settings.json` 的 `hooks`（`--agent-hub-workbuddy-hook`）。
- 各平台的小字标注（notes）全部在前端 i18n（`plugin.notes.<platform-id>`），后端不透传。
- **Qwen Code**（阿里通义千问编程工具，id `qwen`）：skills 为 `~/.qwen/skills`（项目级 `.qwen/skills`，走默认镜像无特判）；MCP 在 `~/.qwen/settings.json` 顶层 `mcpServers`（JSON，Gemini 风格；settings.json 还承载 hooks/auth 等其他配置，读写走 parser.rs 的外科式 JSON 路径保留未知字段）。扩展为**只读列表**（`get_qwen_plugins`，`qwen_plugin.rs`）：扫 `~/.qwen/extensions/<name>/qwen-extension.json`，统计 mcpServers 键数与 commands/skills/agents 数组长度；启停状态持久化位置未确认，不做启停。会话浏览与会话监听（hooks）已接入，见下文对应章节；账号切换不接入（无多账号概念、无远端用量接口，CLI `/stats` 仅为本地聚合）。
- **DeepSeek Harness**（dsh CLI / 浏览器界面，id `dsh`）：skills 为 `~/.dsh/skills`（项目级 `.dsh/skills`；同时读 Shared `~/.agents/skills`）。Skill 布局除 SKILL.md 目录外还支持**扁平单文件 Markdown**（`*.md` 直接放 skills 根，frontmatter name 缺省用文件名），扫描器对 dsh 平台启用 `scan_skills_ext(allow_flat_md=true)`。MCP 是 profile 的 cordis 插件实例（`~/.dsh/profiles/<profile>/cordis.patch.yml` 中 `name: '@deepseek-ai/dsh-mcp-client'` 条目，`serverName` 即服务器名，配置含 transport/command/args/url/env），**只读列表**（`McpFormat::DshCordisPatch`），增删改后端一律拒绝，UI 小字引导用 `dsh plugin`。插件体系即 profile 本身（`dsh plugin add`，基于 Koishi/Cordis），Plugins 页不管理；会话监听是例外——在 Sessions 对应页右上角状态胶囊一键安装观察型插件 `agent-hub-dsh-monitor`（见 session_monitor）。
- **Pi**（id `pi`）：全局技能在 `~/.pi/agent/skills`，项目技能在 `.pi/skills`，兼容 `.agents/skills`。会话位于 `~/.pi/agent/sessions`，与 Oh My Pi 复用 JSONL 树解析，支持 `session_info.name`，恢复用 `pi --session <id>`。监听扩展 `~/.pi/agent/extensions/agent-hub-pi-monitor.ts` 在 `agent_settled` 结算。
- **Oh My Pi**（omp，Can Bölük 对 Mario Zechner 的 Pi 的编码向分叉，id `omp`）：skills 为 `~/.omp/agent/skills`（项目级 `.omp/skills`，`workspace_skill_dir` 特判去掉 agent 段）；omp 还会自行发现 Claude/Cursor 等目录的 skills，Agent Hub 只管理 `~/.omp` 自己的文件。MCP 在 `~/.omp/agent/mcp.json`（标准 `mcpServers` map，`McpFormat::Json` 读写）。会话为 JSONL 树（256 字节 title 槽 + `type:"session"` 头 + 带 `id`/`parentId` 的 entry 树；leaf 由文件末 entry 派生，列表/消息只取 active branch，标题优先 title 槽）；扫描 `~/.omp/agent/sessions/<encoded-cwd>/<ts>_<id>.jsonl`，兼容 17.2.5–17.2.8 的 hashed bucket 目录名；恢复 `omp -r <id>`。账号切换/用量不接入（无配额接口）。
- **OpenCode**（SST / anomaly innovations 的开源 AI 编码助手，id `opencode`）：skills 为 `~/.config/opencode/skills`（项目级 `.opencode/skills`，`workspace_skill_dir` 特判去掉 config 段），并同时原生支持读取 Shared（`~/.agents/skills`）；MCP 在 `~/.config/opencode/opencode.json` 的顶层 `"mcp"` 对象（JSON 格式，支持读写管理，模板为 local/remote 模式）。会话读 `~/.local/share/opencode/opencode.db`（SQLite 3，解析 part.data 提取 text 与 reasoning 思考链；支持会话查看与终端恢复 `opencode -s <id>`）。实时监听通过官方插件系统（`~/.config/opencode/plugins/agent-hub-opencode-monitor/`）实现零副作用生命周期事件捕获。账号切换/用量不接入。

### Skill 系统

Skill 是包含 `SKILL.md` 的目录，SKILL.md 使用 YAML frontmatter（`name`、`version`、`description`）+ Markdown body。扫描器递归遍历平台目录，用 canonical path 集合防止符号链接循环。DeepSeek Harness 平台额外支持扁平单文件 Skill（见插件工作区条目）。

### Skill 复制系统

Skill 复制（`sync/service.rs`）支持“复制文件（推荐）”与“创建软链接”两种模式，默认复制文件，支持技能多选批量复制与多目标平台批量复制：
- **软链接跨平台实现**：Unix（macOS / Linux）系统使用标准符号链接（`std::os::unix::fs::symlink`）；Windows 环境下标准符号链接需要管理员权限或开发者模式，因此在 Windows 上专门使用 NTFS 目录联接（Directory Junction，经 `junction` crate 实现），免提权、普通用户开箱即用。
- **穿透追溯物理源头**：复制或创建软链接时，通过 `canonicalize()` 自动穿透多层嵌套的软链接或 Junction，直接追溯至源头物理目录进行操作，避免复制出软链接指针或软链接链式嵌套。UI 在检测到所选技能为软链接时提示将以源头物理目录进行操作。
- **多选与批量操作**：技能列表支持勾选多选，顶部出现浮动批量操作条（已选计数、全选/取消、批量复制、批量删除）；复制弹窗支持同时勾选多个目标平台，支持一键全选/清空目标；若目标平台已存在同名技能，展示冲突标记并支持一键跳过或覆盖冲突。
- **覆盖与清理**：覆盖同名技能或删除时，区分符号链接/Junction 与物理目录，移除链接不会误删源头物理文件；Windows Junction 严格通过 `remove_dir` 清理。

### MCP Server

每个平台有独立的配置格式（JSON 或 TOML），`parser.rs` 统一解析为内部模型，`writer.rs` 按原格式外科式回写。MCP 增删改直接保存或弹窗确认删除（已移除多余的 diff 预览），支持软删除至回收站。

### 会话浏览器

每个平台有独立的会话适配器（`claude.rs`、`codex.rs`、`kiro.rs`、`grok.rs`、`kimi.rs`、`qwen.rs`、`zcode.rs`、`workbuddy.rs`、`dsh.rs`、`omp.rs`、`opencode.rs`），读取各自的会话存储格式。支持分页浏览、消息查看、终端恢复（ZCode 是 Electron 桌面应用，无终端恢复命令，`build_resume_command` 对其返回明确错误，由恢复弹窗展示），以及将批量选中的会话导出为可搜索、自包含的 HTML 文件。**消息统计**：侧边栏 Sessions 列表首项「统计信息」（伪平台 id `all`，`STATS_PLATFORM_ID`）只展示统计——各 Agent 的会话数/消息数/AI/我 + 汇总（`SessionStatsView.vue`，环形图与堆叠条均为纯 CSS，不引图表库）；`get_session_stats(days, pathFilter)` 按会话最近活动时间圈定 近 1/7/31 天窗口（前端 range 存 localStorage，默认 7 天），逐平台列表→过滤→计数，计数按"面板渲染口径"折叠：每条 user 记录 1 条、连续 assistant 记录算 1 轮（`fold_role_counts`，与 `groupSessionMessages` 一致），结果按 `(platform, sessionId, updated_at)` 记忆化（`session/mod.rs` 的 `message_stats_cache`，仅在该平台当前列表内保留），计数用 6 线程分片，release 下 31 天窗口约 0.5s；单个会话的明细口径由 `get_session_message_stats` 提供，弹窗底部「关闭」行左侧显示「共 N 条 · AI x · 我 y」（面板通过 `stats` 事件上报，独占 footer 的宿主用 `meta-stats=false` 关掉 meta 行里的同一行数字）。DeepSeek Harness 会话（`dsh.rs`）：列表扫描 `~/.dsh/sessions/<项目>/<sessionId>/session.v4.jsonl.zstd`（兼容 `session*.jsonl*`，zstd 拼接帧容器：每批追加一个 frame，用 `ruzstd`（纯 Rust，无 C 依赖）流式解码；首行 `{"type":"session",…}` 头含 id/createdAt/cwd/origin，后续行为事件信封 `{type,seq,time,data,surfaceOp}` 或打包 chunk 行 text-chunks/reasoning-chunks/tool-call-chunks——chunk 行只存增量可跳过）；标题/轮数/Token 统计读逐会话 `~/.dsh/storages/session_projcache/sessions/<id>.json`（`record.rows.{title,sessionStats,tokenUsage,sessionListMetadata}`，标题回退日志 `session/title` 事件）；消息取 `user/message`（仅 `source.kind=="user"`，过滤 plugin 注入与 goal 轮）与 `assistant/message`（text 块为正文、reasoning 块为思维链；compaction 的 `surfaceOp: "replace"` / `{"op":"replace"}` 拷贝跳过，避免重复）；子 agent 会话（`origin:"subagent"`）跳过；删除会移除会话目录并同步清理 `workspace.json` 与逐会话 `session_projcache`；恢复命令：无终端恢复，提示用户前往 DeepSeek Harness 桌面端或 `dsh web` 会话列表继续。平台显示名用产品名（如 "Kiro"），具体客户端在会话卡片 badge 上按 `SessionSummary.source` 区分（Kiro 会话全部来自 `~/.kiro/sessions/cli`，只有 kiro-cli 写这里，故 source 固定 `terminal`、badge 标 "Kiro CLI"；Codex 按 `threads.source` 列映射，`vscode` / `custom:chatgpt`→ChatGPT 客户端）。

### 会话监听（session_monitor）

实时监听已并入 Sessions 视图（不再单独占用顶层标签页）：Sessions 侧边栏首项为「实时动态」（`LIVE_PLATFORM_ID`，跨 Agent 聚合实时与未读会话），各 Agent 行右侧在有进行中/等待/未读会话时展示红绿灯状态圆点；单个 Agent 会话页右上角提供紧凑的 Hook/插件监听状态胶囊（`MonitorHookPill` + `MonitorHookModal` 预览 diff 安装/重置/卸载，DSH 附带 Web 启停开关），列表顶部置顶去重展示进行中与未读会话，点击即标记已读并在右侧阅读面板或弹窗打开。独立托盘弹窗（`CodexTrayView`）继续沿用同一实时监听状态源（用户问题 + 助手回复）。状态来自官方 hook（DSH/OMP/OpenCode 为观察型插件写同一 inbox），统一为 4 种直观状态（默认灰色）：绿 = 进行中（思考/生成/执行），黄 = 被卡住中止（等待用户确认审批，或因错误/中断异常中止），红 = 结束未读（正常完成且未读），灰 = 结束已读（已查看或历史默认）。监听的 Agent 列表按"平台已安装"过滤：`list_available_monitor_agents` 命令遍历 `AgentKind::ALL`，按 `hooks.rs::agent_presence_path`（与 `platform/registry.rs` 的 presence_path 同目录语义）存在性判定，未安装的平台在实时动态、托盘监听区（含 dock 指示点）都不显示；前端探测失败时降级为全量显示，不误隐藏。各平台注册的 Hook 事件按最新官方 API 裁剪（`hooks.rs` 的 `managed_events`，已剔除高频无效的 `PostToolUse`、`PermissionDenied` 和 Cursor `afterAgentResponse`）：Codex 为 `UserPromptSubmit` + `Stop` + `PermissionRequest` + `Interrupt`，Claude Code 为 `UserPromptSubmit` + `Stop` + `StopFailure` + `PermissionRequest`，Grok Build 为 `UserPromptSubmit` + `Stop` + `StopFailure` + `Notification`（matcher `permission_prompt`）+ `StopCancelled`，Kimi Code 为 `UserPromptSubmit` + `Stop` + `Interrupt` + `StopFailure` + `SubagentStart` + `SubagentStop` + `PermissionRequest` + `PermissionResult`，Qwen Code 对齐 Claude，WorkBuddy 为 `UserPromptSubmit` + `Stop` + `PermissionRequest`，Cursor 为 `beforeSubmitPrompt` + `stop`，ZCode 为 `UserPromptSubmit` + `Stop` + `PermissionRequest`（含 `timeoutMs: 10000`），Antigravity 为 `PreInvocation` + `Stop`，Kiro 为 `UserPromptSubmit` + `Stop`。除 Antigravity（`hooks.md` 要求向 stdout 返回 `{}`）外，其余 Hook 进程 stdout 必须为空，避免 PermissionRequest 被当成自动允许/拒绝。旧版本安装（受管 handler 数或配置字段与当前期望不符）会在会话顶部提示条及状态胶囊提示更新，引导重置重装：

- **Codex**：向 `~/.codex/hooks.json` 注入 command Hook（`UserPromptSubmit`、`Stop`、`PermissionRequest`、`Interrupt`），调用自身二进制 `--agent-hub-codex-hook` 把 stdin JSON 原子写入 `~/.agent-hub/session-monitor/inbox/`。注意 Codex 有 Hook 信任门：用户级 hooks.json 的 handler 只有在 `~/.codex/config.toml` 的 `hooks.state."<hooks.json路径>:<event>:<组>:<序号>"` 里留下 `trusted_hash` 才会执行（TUI 启动审查 / 桌面端设置 → 钩子 里确认）；安装后未信任时 Hook 静默不触发，`get_hook_status` 会检测全部 4 个事件并在 `issue` 中提示。**Windows**：Codex 不是直接 spawn hook 命令，而是经**会话 shell** 执行，因此 Windows 上 Codex 的 hook 命令必须带 `cmd /c` 前缀（`cmd /c "<shim>" --arg`，见 `hooks.rs::windows_hook_command`）。来源标记约定：监听行按 Hook originator（`CODEX_INTERNAL_ORIGINATOR_OVERRIDE` 含 desktop/chatgpt）标记为 "ChatGPT 客户端"；会话浏览按 `threads.source` 列映射，从 `thread_history_1.sqlite` 的 `thread_items` 表读取消息。
- **Claude Code**：同一机制，写入 `~/.claude/settings.json` 的 `hooks` 字段（热加载无需重启），Hook 参数为 `--agent-hub-claude-hook`。capture 有来源校验：Claude 载荷必须是 snake_case（`hook_event_name`），纯 camelCase 载荷直接丢弃——因为 Grok CLI 会兼容执行 `~/.claude/settings.json` 里的 hook 并喂自己的 camelCase 载荷（实测），不拦截的话一次 Grok 运行会在 Claude 监听里种出幻影会话。
- **Grok Build TUI**：官方支持 hooks（`~/.grok/hooks/*.json` 全局免信任门，新会话生效），Agent Hub 使用独立受管文件 `~/.grok/hooks/agent-hub.json`，Hook 参数 `--agent-hub-grok-hook`。Grok 1.0+ 注册 5 个事件：`UserPromptSubmit`、`Stop`、`StopFailure`、`Notification`（matcher `permission_prompt`，黄灯）、`StopCancelled`（拒绝审批/中断，归一化为 Interrupted）。Grok 1.0+ 在子 agent 载荷上直接携带 `subagentType` 字段（capture 直接按该字段过滤，不再注册 `SubagentStart`/`SubagentStop`），并在同一对话轮次下携带 `promptId`（`resolve_turn_id` 兼容识别），会话关闭则同时识别 `reason: "shutdown" | "channel_closed"`。**Windows** 无空格时写裸路径（`cmd /C` 下避免双重转义）。
- **Grok Build IDE（原 Cursor）**：官方 hooks（`~/.cursor/hooks.json`，IDE 与旧版 Cursor CLI 共用；旧版 CLI 需 ≥2026-01-16 才有生命周期事件），注册 `beforeSubmitPrompt` + `stop`（载荷带 `status: completed|aborted|error`，分别对应正常完成/Interrupted/StopFailure）。会话关联用 `conversation_id`，轮次关联用 `generation_id`；capture 要求载荷含 `conversation_id`。
- **Kimi Code**：官方支持 hooks（`~/.kimi-code/config.toml` 的 `[[hooks]]` 表，新会话生效），Hook 参数 `--agent-hub-kimi-hook`。注册八个事件：`UserPromptSubmit`、`Stop`、`Interrupt`、`StopFailure`、`SubagentStart`、`SubagentStop`、`PermissionRequest` + `PermissionResult`。capture 用标记文件过滤子 agent `Stop`。
- **Qwen Code**：官方 hooks（`~/.qwen/settings.json` 顶层 `hooks` 键），Hook 参数 `--agent-hub-qwen-hook`。注册 `UserPromptSubmit` + `Stop` + `StopFailure` + `PermissionRequest`（`timeout` 单位毫秒，`10000`）。
- **Kiro**：V3 独立全局 hook（`~/.kiro/hooks/agent-hub.json`，`version: "v1"`，触发器 `UserPromptSubmit` + `Stop`），Hook 参数 `--agent-hub-kiro-hook`，command stdout 必须为空（Kiro 会把 stdout 注入上下文）。
- **ZCode**：官方 hooks（`~/.zcode/cli/config.json` `hooks.events.<事件>`，`type: "process"`，带 `"timeoutMs": 10000` 与 `hooks.enabled: true`），注册 `UserPromptSubmit` + `Stop` + `PermissionRequest`，Hook 参数 `--agent-hub-zcode-hook`。
- **WorkBuddy**：官方 hooks（`~/.workbuddy/settings.json`，对齐 Claude 结构），注册 `UserPromptSubmit` + `Stop` + `PermissionRequest`（WorkBuddy 5.11 未支持 `StopFailure`），Hook 参数 `--agent-hub-workbuddy-hook`。
- **Oh My Pi**：观察型扩展 `agent-hub-omp-monitor`（`src-tauri/resources/omp-monitor-plugin/`），拷入 `~/.omp/agent/extensions/`。事件映射：`before_agent_start` → UserPromptSubmit（覆盖 tui/rpc/print 全模式）、`message_end` → AssistantResponse、`agent_end`（跳过 `willContinue` 续跑轮，并按最后 assistant 消息 `stopReason` 映射 `aborted`→Interrupted、`error`→StopFailure、其余→Stop）、`tool_approval_requested`/`tool_approval_resolved`（优先读取 `event.sessionId`）→ PermissionRequest/PermissionResult。
- **Antigravity**：官方 hooks（`~/.gemini/config/hooks.json`，CLI/IDE/2.0 共用），Hook 参数 `--agent-hub-antigravity-hook`。注册 `PreInvocation` + `Stop`；capture 直接读取 `hookEventName`、从 `lastUserInput` 或 `transcriptPath` 提取用户提问（解包 `<USER_REQUEST>`）、在 `Stop` 时按 `terminationReason`（`ERROR` / 非空 `error` → `StopFailure`，`USER_CANCELED` → `Interrupted`），并按官方协议向 stdout 输出 `{}`。
- **DeepSeek Harness**：观察型 Cordis 插件 `agent-hub-dsh-monitor`（`src-tauri/resources/dsh-monitor-plugin/`），优先识别 `desktop` profile 再回退 `web` 并校验全部已存在 profile 状态。使用只读事件 `tools/result`（取代瀑布流 `tools/post-execute`）上报工具结果，配合 `agent/pre-step`、`agent/turn-stopping`、`agent/request-error`/`agent/error`、`tools/pre-execute`、`session/event`（`assistant/message`）。
- **OpenCode**：v2 观察型插件 `agent-hub-opencode-monitor`（`src-tauri/resources/opencode-monitor-plugin/`），拷入 `~/.config/opencode/plugins/`，通过 `context.event.subscribe({ signal })` 消费 v2 事件：`session.inbox.enqueued`（仅 `item.type === "user"`）→ `UserPromptSubmit`、`session.execution.started` → 补齐启动、`session.text.ended`/`session.message.content.updated` → `AssistantResponse`、`permission.asked`/`permission.replied` → `PermissionRequest`/`PermissionResult`、`session.execution.succeeded` → `Stop`、`session.execution.interrupted` → `Interrupted`、`session.execution.failed`/`session.error` → `StopFailure`、`session.idle` → 仅在未结算时兜底发 `Stop`。

安装/卸载统一走预览 diff + before-hash 双重校验 + 原子写，只移除自己管理的 handler。`SessionMonitorService` 按 agent 路由事件到各自快照（`{codex,claude,cursor,grok,kimi,qwen,zcode,antigravity,kiro,dsh}-state.json`），经 `session-monitor:{agent}-changed` Tauri event 推前端。调试 hook 载荷：debug 构建或设 `AGENT_HUB_HOOK_DEBUG=1` 时 capture 会把每个原始载荷追加到 `~/.agent-hub/session-monitor/hook-debug.jsonl`（含用户 prompt，仅本地调试用，release 构建默认不写）。旧的 `monitor/` 模块（FSEvents + 进程扫描）已停用，不要混淆。

### 账号切换

Profile 存储在 `~/.agent-hub/switch/<agent-type>/<uuid>/`，按平台稳定身份检测当前活跃账号（Codex 用 `account_id`，Claude Code 用 `env.ANTHROPIC_AUTH_TOKEN`）。切换时原子替换（tmp + rename）。Switch 视图还提供 Codex 用量查询（`get_codex_usage` 命令，调用 ChatGPT 内部 usage 接口返回 5h/7d 窗口配额）。

Claude Code 同时支持官方 `/login` OAuth 订阅账号（meta.json `kind` 为 `token`|`oauth`，老 profile 默认 `token`）：settings.json 无 env token 且凭证存在（macOS keychain `Claude Code-credentials` 或 `<CLAUDE_CONFIG_DIR|~/.claude>/.credentials.json`）即视为 oauth 模式，身份用 `~/.claude.json` 的 `oauthAccount.accountUuid`（回退 email）。oauth profile 的 config.json 存凭证 JSON 原文，切换时写回 keychain（`security add-generic-password -U`，失败回落原子写 `.credentials.json` 0600）并从 settings.json 移除 env token；清除/删除当前账号对 oauth 模式拒绝（须先在 Claude Code 中 /logout）。Token 策略只读不刷新，过期提示用户打开一次 Claude Code。`get_claude_usage` 命令用 OAuth access token 调 `https://api.anthropic.com/api/oauth/usage` 返回 5h/7d 窗口（`UsageProviderAvailability.claude_code` 标记凭证可用）。

Kiro 配额用量（`switch/kiro.rs`）：纯只读查询官方管理接口 `https://management.us-east-1.kiro.dev/Get-Usage-Limits?origin=KIRO_CLI`（0 token 消耗），自动读取本地凭证（优先 Kiro CLI SQLite `data.sqlite3`，备用 AWS SSO 缓存 JSON 或 Kiro IDE profile），对于 Social 登录过期 Token 支持通过 `refreshToken` 端点静默自动刷新（ODIC 需带 `TokenType: SSO_OIDC`，Social 绝对不带 `TokenType`）。后端缓存 10 分钟。接入账号页（展示计划类型、已用/总 Credits、重置时间及 Free Trial 状态）和托盘 Orb 监控（水波水位与圆环）。

**用量监听共享设置**（`switch/monitor_settings.rs`）：主窗口（账号页 + 侧栏版本号旁的设置弹窗）与托盘监控面板是两个独立 webview，共享状态放在后端并写入 `~/.agent-hub/usage-monitor.json`（重启保留）：刷新间隔（1–10 分钟，默认 5）、监控面板消息监听个数（6–12 条，默认 6）、当前选中 Agent、按 Agent 的监听启停（**缺省=停用**，只有用户在账号页手动打开才自动查询）。setter 返回完整快照、落盘并广播 `usage-monitor-settings-changed`，两端各自监听套用；选中 Agent 双向同步（托盘 tab 点击 ↔ 账号页 selectAgent，事件回环按相等值幂等终止）。启停按钮在账号页用量面板头部（刷新按钮旁，`ListeningToggle.vue`）；停用时面板内容收起为提示行，且账号页进入、托盘打开不再自动查询（手动刷新按钮仍可用）；托盘的 provider tab 直接隐藏被停用的 Agent（选中项被停用时回落到第一个仍启用的 tab，全部停用时显示固定空状态）。自动刷新只在"活跃面板"发生：账号页定时器要求主窗口可见（`document.visibilityState`），托盘定时器要求托盘窗口可见（浮动打开或吸附竖条均可），两侧间隔同为共享值。

## 测试

Rust 单元测试覆盖 `session`、`trash`、`mcp/parser` 模块。

```bash
cd src-tauri && cargo test
```

## CI/CD

`.github/workflows/release.yml` — 推送 `v*` tag 触发，构建 macOS（aarch64 + x86_64）和 Windows 产物，使用 minisign 签名，生成 updater manifest。**发布流程防竞态与小写命名规整**：三个 matrix job 统一上传到 **draft** release（`releaseDraft: true`，Windows 仅保留 NSIS 目标以节省耗时并移除多余 MSI）；全部完成后 publish job 下载资产将 `Agent.Hub_*` 统一重命名为小写规范的 `agent-hub_*`，同步修正 `latest.json` 中的 URL，最后 `gh release edit --draft=false` 公开（job 不 checkout，必须设 `GH_REPO`，否则 gh 找不到仓库，draft 永远不会公开）——构建窗口期 `releases/latest` 一直指向上一个正式版，检查更新不会拿到残缺的 latest.json。

## 应用名称统一约定

**macOS 主窗口与 Dock**：红灯/关闭主窗口时 `prevent_close` + `hide`（不销毁），进程由菜单栏托盘保活；点 Dock 图标走 `RunEvent::Reopen` → `show_main_window`（先 `app.show()` 解除 Cmd+H 级应用隐藏，再 show/unminimize/focus main；main 已销毁则按 `tauri.conf.json` 参数重建）。调度中心/App Exposé 在主窗口隐藏时看不到应用窗口属预期，重新打开后恢复。

软件底层路径与安装包命名统一为 **Agent Hub** / `agent-hub` 格式：可执行文件由 Cargo 包名天然产出（`agent-hub`）；release 资产统一归一化为全小写 `agent-hub_[version]_[arch][setup][ext]`（如 `agent-hub_0.30.0_aarch64.dmg`、`agent-hub_0.30.0_x64-setup.exe`）；macOS Bundle 目录及安装路径统一为 `/Applications/Agent Hub.app`（Hook 命令及内部路径坚决避免全大写 `AGENT HUB` 或中文路径）。

软件整体对外的包名、英文名、中文名、目录名等，全都统一叫 **Agent Hub**，不做任何调整（macOS Bundle Display Name、Finder 显示名、系统应用菜单、安装包、托盘悬浮提示及数据目录等对外统一为 **Agent Hub**）；仅在打开软件里面的名字，在中文环境下才显示为「**智能体中枢**」（主窗口标题、侧边栏品牌名、关于弹窗、导出 HTML 标题等经 UI 国际化在中文下显示为「智能体中枢」，英文下为「Agent Hub」）。
